//! Apocra core: everything that touches secrets, with no UI in it.
//!
//! This crate builds and is tested on any platform. The Win32 front end in
//! `crates/win/src/ui` (Windows only) talks to it through [`vault::Vault`].

pub mod crypto;
pub mod error;
pub mod import;
pub mod observe;
pub mod profiles;
pub mod query;
pub mod secret;
pub mod settings;
pub mod vault;

pub use error::{DuplicateReason, Error, Result};
pub use import::{ImportRow, MAX_IMPORT_BYTES, MAX_IMPORT_ROWS, Problem, ProblemKind};
pub use profiles::{Profile, ProfileId, Profiles};
pub use query::{Filter, normalise, suggest};
pub use secret::SecretBuf;
pub use settings::{CloseAction, Settings, ThemeChoice, UiPrefs};
pub use vault::{
    Account, AccountDraft, AccountId, Field, ImportPlan, ImportSummary, Rename, Scope, SecretDraft,
    SecretEntry, SecretId, SecretLevel, SkippedAccount, Tag, TagId, Vault,
};
