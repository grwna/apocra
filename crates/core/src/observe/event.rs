//! Everything that can be observed.
//!
//! This vocabulary is the safety boundary of the debug log, so it is built to
//! have nowhere to put a secret. A field can only be:
//!
//! * a number, duration or enum;
//! * a `&'static str`, which is a label fixed at compile time, so it cannot hold
//!   a password typed or decrypted at runtime;
//! * an [`AccountRef`] or [`ProfileRef`], derived from a random id and not a name;
//! * a [`Blob`], a summary of bytes as stored in the database, which only this
//!   crate can create and only from data already on disk in the clear.
//!
//! Account names, platforms, emails, usernames and tag names are absent too:
//! they are encrypted at rest, and a terminal's scrollback is not.
//!
//! Adding a `String` or `Vec<u8>` field here would undo this. Don't.

use crate::crypto::KdfParams;
use crate::settings::{Settings, UiPrefs};
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

/// A part of the system that data moves between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Actor {
    User,
    /// The operating system.
    System,
    App,
    Screen,
    Vault,
    Crypto,
    Cache,
    Database,
    Clipboard,
    Timer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Main,
    Popup,
}

/// The first bytes of an account's random id: enough to follow one account
/// through the log, while saying nothing about which account it is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AccountRef([u8; 4]);

impl AccountRef {
    pub fn new(id: &[u8; 16]) -> Self {
        Self([id[0], id[1], id[2], id[3]])
    }
}

impl fmt::Display for AccountRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for AccountRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// The first bytes of a profile's random folder id. Never its name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ProfileRef([u8; 4]);

impl ProfileRef {
    pub(crate) fn new(id: &[u8; 8]) -> Self {
        Self([id[0], id[1], id[2], id[3]])
    }
}

impl fmt::Display for ProfileRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for ProfileRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// The size and outer bytes of a value stored in the database, so the log can
/// show ciphertext actually moving around. For ciphertext the outer bytes are
/// part of the random nonce and the authentication tag.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Blob {
    len: usize,
    head: [u8; 4],
    tail: [u8; 4],
}

impl Blob {
    /// Only for bytes that are stored in the vault file as they are. Crate-private
    /// so that code outside the core has no way to summarise a secret.
    pub(crate) fn of_stored(bytes: &[u8]) -> Self {
        let mut head = [0; 4];
        let mut tail = [0; 4];
        if bytes.len() >= 8 {
            head.copy_from_slice(&bytes[..4]);
            tail.copy_from_slice(&bytes[bytes.len() - 4..]);
        }
        Self {
            len: bytes.len(),
            head,
            tail,
        }
    }
}

impl fmt::Display for Blob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} B", self.len)?;
        if self.len >= 8 {
            f.write_str(" [")?;
            for byte in self.head {
                write!(f, "{byte:02x}")?;
            }
            f.write_str("..")?;
            for byte in self.tail {
                write!(f, "{byte:02x}")?;
            }
            f.write_str("]")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Blob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    // The app and its windows.
    AppStarted {
        vault: PathBuf,
        vault_exists: bool,
    },
    AppStopping,
    WindowShown {
        window: Window,
    },
    WindowHidden {
        window: Window,
    },
    PageShown {
        window: Window,
        page: &'static str,
    },
    ThemeApplied {
        dark: bool,
    },
    Failed {
        during: &'static str,
        error: &'static str,
    },

    // What the user did.
    ButtonPressed {
        window: Window,
        button: &'static str,
        account: Option<AccountRef>,
    },
    TrayInput {
        input: &'static str,
    },

    // Timers.
    TimerArmed {
        timer: &'static str,
        after: Duration,
    },
    TimerFired {
        timer: &'static str,
    },
    AutoLockPostponed {
        remaining: Duration,
    },

    // The operating system.
    OsLock {
        cause: &'static str,
        result: &'static str,
    },
    OsNotifications {
        kind: &'static str,
        state: &'static str,
    },
    StartupEntry {
        state: &'static str,
    },

    // Updates (fixed labels only; never URLs, filenames, or bodies).
    UpdateCheckStarted,
    UpdateCheckResult {
        status: &'static str,
    },
    UpdateApplyResult {
        status: &'static str,
    },

    // Vault lifecycle.
    VaultCreated,
    VaultOpened {
        prefs: UiPrefs,
    },
    VaultRejected {
        reason: &'static str,
    },
    VaultSetAside,
    Unlocked {
        accounts: usize,
        damaged: usize,
    },
    MalformedRows {
        count: usize,
    },
    UnlockRejected,
    Locked {
        accounts_wiped: usize,
        cached_plaintext_wiped: bool,
    },
    SettingsChanged {
        settings: Settings,
    },
    PrefsChanged {
        prefs: UiPrefs,
    },
    OsLockChanged {
        on: bool,
    },
    // The generator. Lengths only, never which characters.
    GeneratorOptionsChanged {
        length: u8,
    },
    PasswordGenerated {
        length: usize,
    },
    MasterPasswordChanged,
    ImportFinished {
        added: usize,
        skipped: usize,
    },
    ImportRejected {
        problems: usize,
    },

    // Profiles.
    ProfileSelected {
        profile: ProfileRef,
    },
    ProfileCreated {
        profile: ProfileRef,
    },
    ProfileRenamed {
        profile: ProfileRef,
    },
    ProfileDeleted {
        profile: ProfileRef,
    },
    ProfileRemoved {
        profile: ProfileRef,
    },
    ProfileAdopted {
        profile: ProfileRef,
    },

    // Cryptography.
    KeyDerivationStarted {
        kdf: KdfParams,
    },
    KeyDerived {
        took: Duration,
    },
    Encrypted {
        field: &'static str,
        account: Option<AccountRef>,
        ciphertext: Blob,
        took: Duration,
    },
    Decrypted {
        field: &'static str,
        account: Option<AccountRef>,
        ciphertext: Blob,
        took: Duration,
    },
    AuthenticationFailed {
        field: &'static str,
        account: Option<AccountRef>,
        ciphertext: Blob,
    },

    // The database.
    DbRead {
        target: &'static str,
        account: Option<AccountRef>,
        value: Option<Blob>,
    },
    DbWrite {
        operation: &'static str,
        target: &'static str,
        account: Option<AccountRef>,
        bytes: usize,
    },

    // The plaintext cache.
    CacheHit {
        account: AccountRef,
        restarted_for: Duration,
    },
    CacheMiss {
        account: AccountRef,
    },
    CacheStored {
        account: AccountRef,
        valid_for: Duration,
    },
    CacheWiped {
        reason: &'static str,
    },

    // The clipboard.
    ClipboardWritten {
        what: &'static str,
        bytes: usize,
    },
    ClipboardCleared,
    ClipboardLeftAlone,
    ClipboardBusy,
}

impl Event {
    /// Where the data or control in this event is coming from and going to.
    pub fn route(&self) -> (Actor, Actor) {
        use Actor::*;
        match self {
            Event::AppStarted { .. }
            | Event::AppStopping
            | Event::Failed { .. }
            | Event::OsNotifications { .. }
            | Event::StartupEntry { .. }
            | Event::UpdateCheckStarted
            | Event::UpdateCheckResult { .. }
            | Event::UpdateApplyResult { .. } => (App, App),
            Event::OsLock { .. } => (System, App),
            Event::WindowShown { .. }
            | Event::WindowHidden { .. }
            | Event::PageShown { .. }
            | Event::ThemeApplied { .. } => (App, Screen),
            Event::ButtonPressed { .. } | Event::TrayInput { .. } => (User, App),
            Event::TimerArmed { .. } => (App, Timer),
            Event::TimerFired { .. } => (Timer, App),
            Event::AutoLockPostponed { .. } => (App, Timer),
            Event::VaultCreated
            | Event::VaultOpened { .. }
            | Event::VaultRejected { .. }
            | Event::VaultSetAside
            | Event::Unlocked { .. }
            | Event::MalformedRows { .. }
            | Event::UnlockRejected
            | Event::Locked { .. }
            | Event::MasterPasswordChanged
            | Event::ImportFinished { .. }
            | Event::ImportRejected { .. } => (Vault, App),
            Event::SettingsChanged { .. }
            | Event::PrefsChanged { .. }
            | Event::OsLockChanged { .. }
            | Event::GeneratorOptionsChanged { .. } => (App, Vault),
            Event::PasswordGenerated { .. } => (Crypto, App),
            Event::ProfileSelected { .. } => (User, App),
            Event::ProfileCreated { .. }
            | Event::ProfileRenamed { .. }
            | Event::ProfileDeleted { .. }
            | Event::ProfileRemoved { .. }
            | Event::ProfileAdopted { .. } => (App, Vault),
            Event::KeyDerivationStarted { .. } => (Vault, Crypto),
            Event::KeyDerived { .. }
            | Event::Encrypted { .. }
            | Event::Decrypted { .. }
            | Event::AuthenticationFailed { .. } => (Crypto, Vault),
            Event::DbRead { .. } => (Database, Vault),
            Event::DbWrite { .. } => (Vault, Database),
            Event::CacheHit { .. } | Event::CacheMiss { .. } => (Cache, Vault),
            Event::CacheStored { .. } => (Vault, Cache),
            Event::CacheWiped { .. } => (Cache, Cache),
            Event::ClipboardWritten { .. } | Event::ClipboardCleared => (App, Clipboard),
            Event::ClipboardLeftAlone | Event::ClipboardBusy => (Clipboard, App),
        }
    }
}
