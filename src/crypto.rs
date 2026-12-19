//! Cryptographic primitives.
//!
//! * Argon2id turns the master password into a 256-bit symmetric key. It is
//!   deliberately slow and runs only when unlocking or changing the master
//!   password.
//! * Unauthenticated XChaCha20 encrypts and decrypts the constant-size DTE
//!   vault seed. Because there is no authentication tag, decrypting under any
//!   wrong master password succeeds without error and decodes into a plausible
//!   decoy vault.
//!
//! Plaintext is only ever decrypted into a [`SecretBuf`], never the normal heap.

use crate::{Error, Result, SecretBuf};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20::XChaCha20;
use chacha20::cipher::{KeyIvInit, StreamCipher};

pub const KEY_LEN: usize = 32;
pub const SALT_LEN: usize = 16;
pub const NONCE_LEN: usize = 24;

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

    /// Rejects values that could only come from a hostile or unsupported file:
    /// too weak to be real, or big enough to exhaust memory.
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

/// Applies the unauthenticated XChaCha20 keystream in place.
///
/// Decryption with any key succeeds without returning an authentication error,
/// which is required for honey encryption plausible deniability.
pub fn xchacha20_xor(key: &SecretBuf, nonce: &[u8; NONCE_LEN], data: &mut [u8]) -> Result<()> {
    let mut stream = XChaCha20::new_from_slices(key.as_slice(), nonce)
        .map_err(|_| Error::Crypto("bad key length"))?;
    stream.apply_keystream(data);
    Ok(())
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

    #[test]
    fn xchacha20_roundtrip() {
        let k = key();
        let nonce: [u8; NONCE_LEN] = random_bytes().unwrap();
        let original = b"honey-encryption-seed-payload-spanning-more-than-one-64-byte-chacha-block-for-coverage";
        let mut buf = original.to_vec();

        xchacha20_xor(&k, &nonce, &mut buf).unwrap();
        assert_ne!(buf.as_slice(), original);

        xchacha20_xor(&k, &nonce, &mut buf).unwrap();
        assert_eq!(buf.as_slice(), original);

        let mut empty = [];
        xchacha20_xor(&k, &nonce, &mut empty).unwrap();
    }

    #[test]
    fn xchacha20_wrong_key_produces_different_plaintext_without_error() {
        let k1 = key();
        let k2 = key();
        let nonce: [u8; NONCE_LEN] = random_bytes().unwrap();
        let original = b"plausibly deniable seed bytes";
        let mut buf = original.to_vec();

        xchacha20_xor(&k1, &nonce, &mut buf).unwrap();
        xchacha20_xor(&k2, &nonce, &mut buf).unwrap();
        assert_ne!(buf.as_slice(), original);
    }

    #[test]
    fn xchacha20_different_nonces_produce_different_ciphertexts() {
        let k = key();
        let n1 = [1u8; NONCE_LEN];
        let n2 = [2u8; NONCE_LEN];
        let original = b"same plaintext under distinct nonces";
        let mut c1 = original.to_vec();
        let mut c2 = original.to_vec();

        xchacha20_xor(&k, &n1, &mut c1).unwrap();
        xchacha20_xor(&k, &n2, &mut c2).unwrap();
        assert_ne!(c1, c2);
    }

    #[test]
    fn xchacha20_rejects_bad_key_length() {
        let short_key = SecretBuf::zeroed(16);
        let nonce = [0u8; NONCE_LEN];
        let mut buf = [0u8; 32];
        assert!(matches!(
            xchacha20_xor(&short_key, &nonce, &mut buf),
            Err(Error::Crypto(_))
        ));
    }
}
