//! Apocra core: everything that touches secrets, with no UI in it.
//!
//! This crate builds and is tested on any platform. The Win32 front end in
//! `crates/win/src/ui` (Windows only) talks to it through [`vault::Vault`].

pub mod crypto;
pub mod error;
pub mod observe;
pub mod query;
pub mod secret;
pub mod settings;
pub mod vault;

pub use error::{DuplicateReason, Error, Result};
pub use query::{Filter, normalise, suggest};
pub use secret::SecretBuf;
pub use settings::{CloseAction, Settings, ThemeChoice, UiPrefs};
pub use vault::{Account, AccountDraft, AccountId, Field, Rename, Scope, Tag, TagId, Vault};
