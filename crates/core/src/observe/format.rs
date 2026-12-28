//! Turns events into log lines. All of the log's wording lives here.

use super::event::{AccountRef, Actor, Event, Window};
use crate::settings::{CloseAction, ThemeChoice};
use std::fmt;
use std::time::Duration;

fn seconds_or_never(secs: u32) -> String {
    if secs == 0 {
        "off".to_owned()
    } else {
        format!("{secs} s")
    }
}

struct ForAccount(Option<AccountRef>);

impl fmt::Display for ForAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(account) => write!(f, " of account {account}"),
            None => Ok(()),
        }
    }
}

impl fmt::Display for Window {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Window::Main => "main window",
            Window::Popup => "tray popup",
        })
    }
}

impl fmt::Display for Actor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(match self {
            Actor::User => "user",
            Actor::System => "system",
            Actor::App => "app",
            Actor::Screen => "screen",
            Actor::Vault => "vault",
            Actor::Crypto => "crypto",
            Actor::Cache => "cache",
            Actor::Database => "db",
            Actor::Clipboard => "clipboard",
            Actor::Timer => "timer",
        })
    }
}

impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Event::AppStarted {
                vault,
                vault_exists,
            } => {
                let state = if *vault_exists {
                    "existing"
                } else {
                    "no vault yet at"
                };
                write!(f, "started, {state} {}", vault.display())
            }
            Event::AppStopping => f.write_str("stopping"),
            Event::WindowShown { window } => write!(f, "{window} shown"),
            Event::WindowHidden { window } => write!(f, "{window} hidden"),
            Event::PageShown { window, page } => write!(f, "{window}: {page} page"),
            Event::ThemeApplied { dark } => {
                write!(f, "theme applied: {}", if *dark { "dark" } else { "light" })
            }
            Event::Failed { during, error } => write!(f, "FAILED {during}: {error}"),

            Event::ButtonPressed {
                window,
                button,
                account,
            } => match account {
                Some(account) => write!(f, "pressed {button} for account {account} ({window})"),
                None => write!(f, "pressed {button} ({window})"),
            },
            Event::TrayInput { input } => write!(f, "tray icon: {input}"),

            Event::TimerArmed { timer, after } => write!(f, "{timer} in {after:.1?}"),
            Event::TimerFired { timer } => write!(f, "{timer} fired"),
            Event::AutoLockPostponed { remaining } => {
                write!(
                    f,
                    "activity since it was set: auto-lock moved to {remaining:.1?} from now"
                )
            }

            Event::VaultCreated => f.write_str("vault created"),
            Event::VaultOpened { prefs } => {
                let theme = match prefs.theme {
                    ThemeChoice::System => "system",
                    ThemeChoice::Light => "light",
                    ThemeChoice::Dark => "dark",
                };
                let close = match prefs.close_action {
                    CloseAction::Tray => "tray",
                    CloseAction::Quit => "quit",
                };
                let rows = if prefs.compact { "compact" } else { "normal" };
                write!(
                    f,
                    "vault opened, locked (theme {theme}, X button {close}, rows {rows})"
                )
            }
            Event::VaultRejected { reason } => write!(f, "vault rejected: {reason}"),
            Event::VaultSetAside => f.write_str("invalid vault moved aside"),
            Event::Unlocked { accounts, damaged } => {
                write!(f, "unlocked: {accounts} accounts, {damaged} damaged")
            }
            Event::MalformedRows { count } => {
                write!(f, "{count} rows skipped (malformed id)")
            }
            Event::UnlockRejected => f.write_str("unlock rejected: wrong master password"),
            Event::Locked {
                accounts_wiped,
                cached_plaintext_wiped,
            } => {
                let cached = if *cached_plaintext_wiped {
                    ", cached password"
                } else {
                    ""
                };
                write!(
                    f,
                    "locked: wiped vault key, {accounts_wiped} accounts' details{cached}"
                )
            }
            Event::SettingsChanged { settings } => write!(
                f,
                "settings saved: auto-lock {}, plaintext cache {}, clipboard clear {}",
                seconds_or_never(settings.auto_lock_secs),
                seconds_or_never(settings.plaintext_cache_secs),
                seconds_or_never(settings.clipboard_clear_secs),
            ),
            Event::PrefsChanged { prefs } => {
                write!(
                    f,
                    "preferences saved: {:?}, X button {:?}, rows {}",
                    prefs.theme,
                    prefs.close_action,
                    if prefs.compact { "compact" } else { "normal" },
                )
            }
            Event::OsLockChanged { on } => write!(
                f,
                "setting saved: lock when the system locks or sleeps {}",
                if *on { "on" } else { "off" }
            ),
            Event::GeneratorOptionsChanged { length } => {
                write!(f, "generator options saved: length {length}")
            }
            Event::PasswordGenerated { length } => {
                write!(f, "password generated: {length} characters")
            }
            Event::OsLock { cause, result } => write!(f, "{cause}: {result}"),
            Event::OsNotifications { kind, state } => write!(f, "{kind} notifications: {state}"),
            Event::StartupEntry { state } => write!(f, "start with Windows: {state}"),
            Event::UpdateCheckStarted => f.write_str("update check started"),
            Event::UpdateCheckResult { status } => write!(f, "update check: {status}"),
            Event::UpdateApplyResult { status } => write!(f, "update apply: {status}"),
            Event::MasterPasswordChanged => {
                f.write_str("master password changed: vault key re-wrapped")
            }
            Event::ImportFinished { added, skipped } => {
                write!(f, "import finished: added {added}, skipped {skipped}")
            }
            Event::ImportRejected { problems } => {
                write!(f, "import rejected: {problems} problems")
            }

            Event::ProfileSelected { profile } => write!(f, "profile {profile} selected"),
            Event::ProfileCreated { profile } => write!(f, "profile {profile} created"),
            Event::ProfileRenamed { profile } => write!(f, "profile {profile} renamed"),
            Event::ProfileDeleted { profile } => write!(f, "profile {profile} deleted"),
            Event::ProfileRemoved { profile } => write!(f, "profile {profile} moved aside"),
            Event::ProfileAdopted { profile } => {
                write!(f, "single vault moved into profile {profile}")
            }

            Event::KeyDerivationStarted { kdf } => write!(
                f,
                "Argon2id started ({} MiB, {} passes, {} lane)",
                kdf.m_kib / 1024,
                kdf.t,
                kdf.p,
            ),
            Event::KeyDerived { took } => write!(f, "Argon2id finished in {took:.1?}"),
            Event::Encrypted {
                field,
                account,
                ciphertext,
                took,
            } => write!(
                f,
                "encrypted {field}{} to {ciphertext} in {took:.1?}",
                ForAccount(*account),
            ),
            Event::Decrypted {
                field,
                account,
                ciphertext,
                took,
            } => write!(
                f,
                "decrypted {field}{} from {ciphertext} in {took:.1?}",
                ForAccount(*account),
            ),
            Event::AuthenticationFailed {
                field,
                account,
                ciphertext,
            } => write!(
                f,
                "REJECTED {field}{}: {ciphertext} failed authentication",
                ForAccount(*account),
            ),

            Event::DbRead {
                target,
                account,
                value,
            } => {
                write!(f, "SELECT {target}{}: ", ForAccount(*account))?;
                match value {
                    Some(value) => write!(f, "{value}"),
                    None => f.write_str("no row"),
                }
            }
            Event::DbWrite {
                operation,
                target,
                account,
                bytes,
            } => {
                write!(f, "{operation} {target}{}: {bytes} B", ForAccount(*account))
            }

            Event::CacheHit {
                account,
                restarted_for,
            } => write!(
                f,
                "hit for account {account}, no decryption needed; window restarted for {restarted_for:.1?}"
            ),
            Event::CacheMiss { account } => write!(f, "miss for account {account}"),
            Event::CacheStored { account, valid_for } => {
                write!(
                    f,
                    "holding password of account {account} for {valid_for:.1?}"
                )
            }
            Event::CacheWiped { reason } => write!(f, "plaintext wiped: {reason}"),

            Event::ClipboardWritten { what, bytes } => write!(
                f,
                "{what} written, {bytes} B, excluded from history and cloud sync"
            ),
            Event::ClipboardCleared => f.write_str("emptied"),
            Event::ClipboardLeftAlone => f.write_str("left alone: something else was copied since"),
            Event::ClipboardBusy => f.write_str("busy, will retry"),
        }
    }
}

fn color(actor: Actor) -> &'static str {
    match actor {
        Actor::User => "\x1b[97m",
        Actor::System => "\x1b[97m",
        Actor::App | Actor::Screen => "\x1b[36m",
        Actor::Vault => "\x1b[35m",
        Actor::Crypto => "\x1b[32m",
        Actor::Cache => "\x1b[33m",
        Actor::Database => "\x1b[34m",
        Actor::Clipboard => "\x1b[91m",
        Actor::Timer => "\x1b[90m",
    }
}

/// One complete line: when, from where to where, and what.
pub(super) fn line(elapsed: Duration, event: &Event, use_color: bool) -> String {
    let (from, to) = event.route();
    let time = elapsed.as_secs_f64();
    if use_color {
        let on = color(from);
        format!("{time:>9.3}  {on}{from:>9} \u{2192} {to:<9}\x1b[0m  {event}\n")
    } else {
        format!("{time:>9.3}  {from:>9} \u{2192} {to:<9}  {event}\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observe::Blob;

    #[test]
    fn line_shows_time_route_and_description() {
        let event = Event::DbRead {
            target: "accounts.password",
            account: Some(AccountRef::new(&[0xAB; 16])),
            value: Some(Blob::of_stored(&[1, 2, 3, 4, 0, 0, 0, 0, 5, 6, 7, 8])),
        };
        let text = line(Duration::from_millis(1500), &event, false);
        assert_eq!(
            text,
            "    1.500         db \u{2192} vault      SELECT accounts.password of account abababab: 12 B [01020304..05060708]\n"
        );
    }

    #[test]
    fn plain_output_has_no_escape_codes_and_colored_output_does() {
        let event = Event::AppStopping;
        assert!(!line(Duration::ZERO, &event, false).contains('\x1b'));
        assert!(line(Duration::ZERO, &event, true).contains('\x1b'));
    }

    #[test]
    fn short_blobs_show_only_their_length() {
        assert_eq!(Blob::of_stored(&[1, 2, 3]).to_string(), "3 B");
    }
}
