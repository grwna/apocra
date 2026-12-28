//! A new password that was copied and is not saved yet.
//!
//! Someone pastes it into a website, and a lock before Save would lose the only
//! copy. So it is sealed in the vault before it reaches the clipboard, and
//! offered again after the next unlock.

use crate::vault::AccountId;
use crate::{Error, Result, SecretBuf};
use std::fmt;
use zeroize::Zeroizing;

/// For each of the four fields, in bytes of UTF-8.
pub const MAX_PENDING_FIELD: usize = 128 * 1024;

const FORMAT: u8 = 1;
const KIND_NEW: u8 = 0;
const KIND_EXISTING: u8 = 1;
const ID_LEN: usize = 16;
const HEAD_LEN: usize = 2 + ID_LEN;
const LEN_BYTES: usize = 4;
/// A nonce and a tag.
const SEAL_OVERHEAD: usize = 24 + 16;
/// Anything longer can't be genuine, and isn't even read.
pub(crate) const MAX_SEALED: usize = SEAL_OVERHEAD + HEAD_LEN + 4 * (LEN_BYTES + MAX_PENDING_FIELD);

/// What the password was meant for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingTarget {
    New,
    Existing(AccountId),
}

/// What Copy new seals.
#[derive(Clone, Copy)]
pub struct PendingDraft<'a> {
    pub target: PendingTarget,
    pub platform: &'a str,
    pub email: &'a str,
    pub username: &'a str,
    pub password: &'a [u8],
}

/// What is offered after unlock. The password is never displayed.
pub struct Pending {
    pub target: PendingTarget,
    pub platform: Zeroizing<String>,
    pub email: Zeroizing<String>,
    pub username: Zeroizing<String>,
    pub password: SecretBuf,
}

/// The platform, email and username are as private as the password.
impl fmt::Debug for Pending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pending(<redacted>)")
    }
}

impl PendingDraft<'_> {
    pub(crate) fn encode(&self) -> Result<SecretBuf> {
        if self.password.is_empty() {
            return Err(Error::Invalid("Enter a password."));
        }
        if std::str::from_utf8(self.password).is_err() {
            return Err(Error::Invalid("The password could not be read."));
        }
        let fields = [
            self.platform.as_bytes(),
            self.email.as_bytes(),
            self.username.as_bytes(),
            self.password,
        ];
        if fields.iter().any(|field| field.len() > MAX_PENDING_FIELD) {
            return Err(Error::Invalid(
                "This is too long to keep safe, so it was not copied.",
            ));
        }
        let total = HEAD_LEN + fields.iter().map(|f| LEN_BYTES + f.len()).sum::<usize>();
        let mut out = SecretBuf::zeroed(total);
        let bytes = out.as_mut_slice();
        bytes[0] = FORMAT;
        match self.target {
            PendingTarget::New => bytes[1] = KIND_NEW,
            PendingTarget::Existing(id) => {
                bytes[1] = KIND_EXISTING;
                bytes[2..HEAD_LEN].copy_from_slice(&id);
            }
        }
        let mut at = HEAD_LEN;
        for field in fields {
            let len =
                u32::try_from(field.len()).map_err(|_| Error::Invalid("This is too long."))?;
            bytes[at..at + LEN_BYTES].copy_from_slice(&len.to_le_bytes());
            at += LEN_BYTES;
            bytes[at..at + field.len()].copy_from_slice(field);
            at += field.len();
        }
        Ok(out)
    }
}

impl Pending {
    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let (head, mut rest) = bytes.split_first_chunk::<HEAD_LEN>()?;
        let id: AccountId = head[2..].try_into().ok()?;
        let target = match (head[0], head[1]) {
            (FORMAT, KIND_NEW) if id == [0; ID_LEN] => PendingTarget::New,
            (FORMAT, KIND_EXISTING) => PendingTarget::Existing(id),
            _ => return None,
        };
        // Each length is checked before anything is allocated for it.
        let mut fields: [&str; 4] = [""; 4];
        for field in &mut fields {
            let (len, after) = rest.split_first_chunk::<LEN_BYTES>()?;
            let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;
            if len > MAX_PENDING_FIELD {
                return None;
            }
            let (value, after) = after.split_at_checked(len)?;
            *field = std::str::from_utf8(value).ok()?;
            rest = after;
        }
        let [platform, email, username, password] = fields;
        if !rest.is_empty() || password.is_empty() {
            return None;
        }
        Some(Self {
            target,
            platform: Zeroizing::new(platform.to_owned()),
            email: Zeroizing::new(email.to_owned()),
            username: Zeroizing::new(username.to_owned()),
            password: SecretBuf::from_slice(password.as_bytes()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_raw(format: u8, kind: u8, id: AccountId, fields: [&[u8]; 4]) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEAD_LEN + 4 * LEN_BYTES + 16);
        out.push(format);
        out.push(kind);
        out.extend_from_slice(&id);
        for field in fields {
            out.extend_from_slice(&(field.len() as u32).to_le_bytes());
            out.extend_from_slice(field);
        }
        out
    }

    #[test]
    fn decode_rejects_unknown_format_for_existing_target() {
        let id = [7u8; ID_LEN];
        let valid = encode_raw(FORMAT, KIND_EXISTING, id, [b"p", b"e", b"u", b"pw"]);
        let decoded = Pending::decode(&valid).expect("valid existing record decodes");
        assert_eq!(decoded.target, PendingTarget::Existing(id));

        let bad_format = encode_raw(2, KIND_EXISTING, id, [b"p", b"e", b"u", b"pw"]);
        assert!(
            Pending::decode(&bad_format).is_none(),
            "format 2 with KIND_EXISTING must be rejected"
        );
    }
}
