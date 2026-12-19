//! Runs a whole vault session with an observer attached and checks two things:
//! the log tells the story of what happened, and no secret is anywhere in it.
//!
//! The sink is process-wide, which is why this is its own test binary with one
//! test in it.

use latchkey::observe::{self, Event, Sink};
use latchkey::vault::VAULT_FILE_BYTES;
use latchkey::{Settings, Vault};
use std::sync::{Arc, Mutex};

const MASTER: &str = "CANARY-master-password";
const WRONG_MASTER: &str = "CANARY-wrong-password";
const NEW_MASTER: &str = "CANARY-second-master";
const NAME: &str = "CANARY-account-name";
const USERNAME: &str = "CANARY-username";
const PASSWORD: &str = "CANARY-stored-password";
const NEW_PASSWORD: &str = "CANARY-changed-password";

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<Event>>>);

impl Sink for Capture {
    fn record(&self, event: &Event) {
        self.0.lock().unwrap().push(event.clone());
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn a_full_session_is_observable_and_leaks_no_secrets() {
    let capture = Capture::default();
    assert!(observe::install(Box::new(capture.clone())));

    let dir = std::env::temp_dir().join(format!("latchkey-observe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vault.lkhv");

    let mut vault = Vault::create(&path, MASTER.as_bytes()).unwrap();
    vault
        .set_settings(Settings {
            plaintext_cache_secs: 10,
            ..Settings::default()
        })
        .unwrap();
    let id = vault
        .add_account(NAME, USERNAME, PASSWORD.as_bytes())
        .unwrap();

    // Press twice within the window, then once after it has expired.
    let read = |p: &[u8]| assert_eq!(p, PASSWORD.as_bytes());
    vault.with_password(&id, 0, read).unwrap();
    vault.with_password(&id, 1_000, read).unwrap();
    assert!(!vault.purge_cache(11_000));
    vault.with_password(&id, 12_000, read).unwrap();

    vault
        .update_account(&id, NAME, USERNAME, Some(NEW_PASSWORD.as_bytes()))
        .unwrap();
    vault.lock();

    // Under Honey Encryption, a wrong password unlocks cleanly to a decoy vault.
    vault.unlock(WRONG_MASTER.as_bytes()).unwrap();
    assert!(!vault.is_locked());
    vault.lock();

    // Re-unlock with the real master password and continue.
    vault.unlock(MASTER.as_bytes()).unwrap();
    assert_eq!(vault.accounts().len(), 1);
    let reopened_id = vault.accounts()[0].id;
    vault
        .change_master(MASTER.as_bytes(), NEW_MASTER.as_bytes())
        .unwrap();
    vault.delete_account(&reopened_id).unwrap();
    drop(vault);
    std::fs::remove_dir_all(&dir).unwrap();

    let events = capture.0.lock().unwrap().clone();
    let text: String = events.iter().map(|e| format!("{e}\n{e:?}\n")).collect();

    // No secret, in the clear or as hex, in either rendering of any event.
    for secret in [
        MASTER,
        WRONG_MASTER,
        NEW_MASTER,
        NAME,
        USERNAME,
        PASSWORD,
        NEW_PASSWORD,
    ] {
        assert!(!text.contains(secret), "{secret} leaked into the log");
        assert!(
            !text.contains(&hex(secret.as_bytes())),
            "{secret} leaked as hex"
        );
    }
    assert!(!text.contains("CANARY"), "a canary leaked into the log");

    let count = |matches: fn(&Event) -> bool| events.iter().filter(|e| matches(e)).count();
    let decrypted_password = |e: &Event| {
        matches!(
            e,
            Event::Decrypted {
                field: "password",
                ..
            }
        )
    };

    // The debounce is visible: three presses, two decryptions, one cache hit.
    assert_eq!(count(decrypted_password), 2);
    assert_eq!(count(|e| matches!(e, Event::CacheHit { .. })), 1);
    assert_eq!(count(|e| matches!(e, Event::CacheStored { .. })), 2);
    assert!(events.contains(&Event::CacheWiped {
        reason: "window expired"
    }));
    assert!(events.contains(&Event::CacheWiped {
        reason: "account edited"
    }));

    // Each password decryption was preceded by reading the stored vault seed.
    let at = events.iter().position(decrypted_password).unwrap();
    assert!(matches!(
        events[at - 1],
        Event::VaultRead {
            target: "vault.seed",
            value: Some(_),
            ..
        }
    ));

    // The rest of the lifecycle is there too.
    assert_eq!(count(|e| matches!(e, Event::VaultCreated)), 1);
    assert_eq!(count(|e| matches!(e, Event::Unlocked { .. })), 3);
    assert_eq!(count(|e| matches!(e, Event::Locked { .. })), 2);
    assert_eq!(count(|e| matches!(e, Event::MasterPasswordChanged)), 1);
    assert_eq!(
        count(|e| matches!(
            e,
            Event::VaultWrite {
                operation: "INSERT",
                bytes,
                ..
            } if *bytes == VAULT_FILE_BYTES
        )),
        1
    );
    assert_eq!(
        count(|e| matches!(
            e,
            Event::VaultWrite {
                operation: "DELETE",
                bytes,
                ..
            } if *bytes == VAULT_FILE_BYTES
        )),
        1
    );
}
