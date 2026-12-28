use crate::vault::AccountId;
use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

/// Why saving an account conflicted with an existing one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DuplicateReason {
    /// Another account on the same platform already uses this email.
    SameEmail,
    /// Neither account has an email and both share the same username.
    SameUsername,
    /// Neither account has an email or a username.
    NoIdentifier,
}

#[derive(Debug)]
pub enum Error {
    /// The master password did not open the vault.
    WrongPassword,
    /// A derived key was offered to a vault other than the one it came from.
    KeyMismatch,
    /// An operation that needs the vault key ran while locked.
    Locked,
    /// Ciphertext failed authentication: damaged or tampered with.
    Corrupt,
    /// The file is not a vault this version understands.
    UnsupportedFormat,
    /// The vault was written by a newer version of Apocra.
    NewerVersion,
    /// Saving would duplicate another account on the same platform.
    Duplicate {
        existing: AccountId,
        reason: DuplicateReason,
    },
    AlreadyExists,
    NotFound,
    /// Rejected user input; the message is safe to display.
    Invalid(&'static str),
    Crypto(&'static str),
    Db(rusqlite::Error),
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::WrongPassword => f.write_str("Wrong master password."),
            Error::KeyMismatch => f.write_str("The vault changed while unlocking. Try again."),
            Error::Locked => f.write_str("The vault is locked."),
            Error::Corrupt => f.write_str("This entry is damaged or has been tampered with."),
            Error::UnsupportedFormat => f.write_str("This file is not a supported vault."),
            Error::NewerVersion => {
                f.write_str("This vault was made by a newer version. Update Apocra.")
            }
            Error::Duplicate { reason, .. } => f.write_str(match reason {
                DuplicateReason::SameEmail => {
                    "Another account on this platform already uses this email."
                }
                DuplicateReason::SameUsername => {
                    "Another account on this platform without an email already uses this username."
                }
                DuplicateReason::NoIdentifier => {
                    "Another account on this platform already has no email or username."
                }
            }),
            Error::AlreadyExists => f.write_str("A vault already exists at this location."),
            Error::NotFound => f.write_str("That account no longer exists."),
            Error::Invalid(msg) => f.write_str(msg),
            Error::Crypto(msg) => write!(f, "Cryptography error: {msg}."),
            Error::Db(e) => write!(f, "Database error: {e}."),
            Error::Io(e) => write!(f, "File error: {e}."),
        }
    }
}

impl Error {
    /// A fixed description of the kind of error, for logs. Unlike the `Display`
    /// text, this can never carry details from the underlying error.
    pub fn kind(&self) -> &'static str {
        match self {
            Error::WrongPassword => "wrong password",
            Error::KeyMismatch => "key from another vault",
            Error::Locked => "locked",
            Error::Corrupt => "failed authentication",
            Error::UnsupportedFormat => "unsupported format",
            Error::NewerVersion => "newer version",
            Error::Duplicate { .. } => "duplicate account",
            Error::AlreadyExists => "already exists",
            Error::NotFound => "not found",
            Error::Invalid(_) => "invalid input",
            Error::Crypto(_) => "cryptography error",
            Error::Db(_) => "database error",
            Error::Io(_) => "file error",
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Db(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
