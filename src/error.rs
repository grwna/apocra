use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    /// An operation that needs the vault key ran while locked.
    Locked,
    /// The file is not a vault this version understands.
    UnsupportedFormat,
    AlreadyExists,
    NotFound,
    /// Rejected user input; the message is safe to display.
    Invalid(&'static str),
    Crypto(&'static str),
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Locked => f.write_str("The vault is locked."),
            Error::UnsupportedFormat => f.write_str("This file is not a supported vault."),
            Error::AlreadyExists => f.write_str("A vault already exists at this location."),
            Error::NotFound => f.write_str("That account no longer exists."),
            Error::Invalid(msg) => f.write_str(msg),
            Error::Crypto(msg) => write!(f, "Cryptography error: {msg}."),
            Error::Io(e) => write!(f, "File error: {e}."),
        }
    }
}

impl Error {
    /// A fixed description of the kind of error, for logs. Unlike the `Display`
    /// text, this can never carry details from the underlying error.
    pub fn kind(&self) -> &'static str {
        match self {
            Error::Locked => "locked",
            Error::UnsupportedFormat => "unsupported format",
            Error::AlreadyExists => "already exists",
            Error::NotFound => "not found",
            Error::Invalid(_) => "invalid input",
            Error::Crypto(_) => "cryptography error",
            Error::Io(_) => "file error",
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
