//! Cryptographic primitives.
//!
//! * Argon2id turns the master password into a key-encryption key. It is
//!   deliberately slow and runs only when unlocking.
//! * XChaCha20-Poly1305 protects everything stored. It is fast (microseconds
//!   per password), so decrypting on every copy costs nothing noticeable. Its
//!   24-byte nonce is large enough to pick at random for every encryption, and
//!   it runs in constant time without needing AES hardware.
//!
//! Plaintext is only ever decrypted into a [`SecretBuf`], never the normal heap.

use crate::{Error, Result, SecretBuf};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::inout::InOutBuf;
use chacha20poly1305::aead::{AeadInOut, KeyInit};
use chacha20poly1305::{Tag, XChaCha20Poly1305, XNonce};
use zeroize::Zeroize;

pub const KEY_LEN: usize = 32;
pub const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;

/// Argon2id cost, stored with the vault so it can be raised later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

impl KdfParams {
    /// 64 MiB, 3 passes. Meets OWASP's Argon2id minimums with room to spare
    /// while staying well under a second to unlock. One lane because this build
    /// has no threads to use more, and extra lanes would only slow the user.
    pub const DEFAULT: Self = Self {
        m_kib: 64 * 1024,
        t: 3,
        p: 1,
    };

    /// Rejects values that could only come from a damaged or hostile file:
    /// too weak to be real, or big enough to exhaust memory before any
    /// authentication has been possible.
    pub fn validate(self) -> Result<Self> {
        let ok = (8 * 1024..=4 * 1024 * 1024).contains(&self.m_kib)
            && (1..=64).contains(&self.t)
            && (1..=16).contains(&self.p);
        if ok {
            Ok(self)
        } else {
            Err(Error::UnsupportedFormat)
        }
    }
}

pub fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0u8; N];
    getrandom::fill(&mut out).map_err(|_| Error::Crypto("no OS randomness"))?;
    Ok(out)
}

pub fn random_key() -> Result<SecretBuf> {
    let mut key = SecretBuf::zeroed(KEY_LEN);
    getrandom::fill(key.as_mut_slice()).map_err(|_| Error::Crypto("no OS randomness"))?;
    Ok(key)
}

pub fn derive_key(password: &[u8], salt: &[u8], params: KdfParams) -> Result<SecretBuf> {
    let params = params.validate()?;
    let argon_params = Params::new(params.m_kib, params.t, params.p, Some(KEY_LEN))
        .map_err(|_| Error::Crypto("invalid KDF parameters"))?;
    let mut key = SecretBuf::zeroed(KEY_LEN);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params)
        .hash_password_into(password, salt, key.as_mut_slice())
        .map_err(|_| Error::Crypto("key derivation failed"))?;
    Ok(key)
}

fn cipher(key: &SecretBuf) -> Result<XChaCha20Poly1305> {
    XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(|_| Error::Crypto("bad key length"))
}

/// Encrypts to `nonce || ciphertext || tag`. `aad` binds the blob to its
/// context, so it cannot be moved to another row, field or vault.
pub fn seal(key: &SecretBuf, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
    let aead = cipher(key)?;
    let nonce: [u8; NONCE_LEN] = random_bytes()?;
    let ct_end = NONCE_LEN + plaintext.len();
    let mut blob = vec![0u8; ct_end + TAG_LEN];
    blob[..NONCE_LEN].copy_from_slice(&nonce);
    let buf = InOutBuf::new(plaintext, &mut blob[NONCE_LEN..ct_end])
        .map_err(|_| Error::Crypto("encryption failed"))?;
    let tag = match aead.encrypt_inout_detached(&XNonce::from(nonce), aad, buf) {
        Ok(tag) => tag,
        Err(_) => {
            blob.zeroize();
            return Err(Error::Crypto("encryption failed"));
        }
    };
    blob[ct_end..].copy_from_slice(&tag);
    Ok(blob)
}

/// Decrypts a [`seal`]ed blob, returning [`Error::Corrupt`] if anything about
/// it, including `aad`, does not authenticate.
pub fn open(key: &SecretBuf, aad: &[u8], blob: &[u8]) -> Result<SecretBuf> {
    if blob.len() < NONCE_LEN + TAG_LEN {
        return Err(Error::Corrupt);
    }
    let (nonce, rest) = blob.split_at(NONCE_LEN);
    let (ciphertext, tag) = rest.split_at(rest.len() - TAG_LEN);
    let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| Error::Corrupt)?;
    let tag: [u8; TAG_LEN] = tag.try_into().map_err(|_| Error::Corrupt)?;

    let mut plain = SecretBuf::from_slice(ciphertext);
    let result = cipher(key)?.decrypt_inout_detached(
        &XNonce::from(nonce),
        aad,
        plain.as_mut_slice().into(),
        &Tag::from(tag),
    );
    match result {
        Ok(()) => Ok(plain),
        Err(_) => {
            plain.as_mut_slice().zeroize();
            Err(Error::Corrupt)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: KdfParams = KdfParams {
        m_kib: 8 * 1024,
        t: 1,
        p: 1,
    };

    fn key() -> SecretBuf {
        random_key().unwrap()
    }

    #[test]
    fn seal_open_roundtrip() {
        let k = key();
        let blob = seal(&k, b"ctx", b"hunter2").unwrap();
        assert_eq!(open(&k, b"ctx", &blob).unwrap().as_slice(), b"hunter2");
    }

    #[test]
    fn empty_plaintext_roundtrips() {
        let k = key();
        let blob = seal(&k, b"", b"").unwrap();
        assert!(open(&k, b"", &blob).unwrap().is_empty());
    }

    #[test]
    fn ciphertext_hides_plaintext_and_nonces_never_repeat() {
        let k = key();
        let a = seal(&k, b"", b"hunter2-hunter2").unwrap();
        let b = seal(&k, b"", b"hunter2-hunter2").unwrap();
        assert_ne!(a, b);
        assert!(!a.windows(7).any(|w| w == b"hunter2"));
    }

    #[test]
    fn any_tampering_is_rejected() {
        let k = key();
        let blob = seal(&k, b"ctx", b"secret").unwrap();
        for i in 0..blob.len() {
            let mut bad = blob.clone();
            bad[i] ^= 1;
            assert!(
                matches!(open(&k, b"ctx", &bad), Err(Error::Corrupt)),
                "byte {i}"
            );
        }
        assert!(matches!(open(&k, b"ctx", &blob[..10]), Err(Error::Corrupt)));
    }

    #[test]
    fn wrong_key_or_context_is_rejected() {
        let k = key();
        let blob = seal(&k, b"row-1", b"secret").unwrap();
        assert!(matches!(open(&k, b"row-2", &blob), Err(Error::Corrupt)));
        assert!(matches!(open(&key(), b"row-1", &blob), Err(Error::Corrupt)));
    }

    #[test]
    fn kdf_depends_on_password_and_salt() {
        let a = derive_key(b"pw", &[1; SALT_LEN], FAST).unwrap();
        assert_eq!(
            a.as_slice(),
            derive_key(b"pw", &[1; SALT_LEN], FAST).unwrap().as_slice()
        );
        assert_ne!(
            a.as_slice(),
            derive_key(b"px", &[1; SALT_LEN], FAST).unwrap().as_slice()
        );
        assert_ne!(
            a.as_slice(),
            derive_key(b"pw", &[2; SALT_LEN], FAST).unwrap().as_slice()
        );
    }

    #[test]
    fn kdf_params_are_bounded() {
        assert!(KdfParams::DEFAULT.validate().is_ok());
        assert!(
            KdfParams {
                m_kib: 1024,
                t: 1,
                p: 1
            }
            .validate()
            .is_err()
        );
        assert!(
            KdfParams {
                m_kib: u32::MAX,
                t: 1,
                p: 1
            }
            .validate()
            .is_err()
        );
        assert!(
            KdfParams {
                m_kib: 65536,
                t: 0,
                p: 1
            }
            .validate()
            .is_err()
        );
    }
}
