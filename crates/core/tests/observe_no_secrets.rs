//! Runs a whole vault session with an observer attached and checks two things:
//! the log tells the story of what happened, and no secret is anywhere in it.
//!
//! The sink is process-wide, which is why this is its own test binary with one
//! test in it.

use apocra::observe::{self, Event, Sink};
use apocra::{AccountDraft, Rename, SecretDraft, SecretLevel, Settings, Vault};
use std::sync::{Arc, Mutex};

const PROFILE_NAME: &str = "CANARY-profile-name";
const PROFILE_RENAMED: &str = "CANARY-profile-renamed";
const MASTER: &str = "CANARY-master-password";
const NEW_MASTER: &str = "CANARY-second-master";
const PLATFORM: &str = "CANARY-platform";
const EMAIL: &str = "CANARY-email@example.com";
const USERNAME: &str = "CANARY-username";
const TAG_NAME: &str = "CANARY-tag-name";
const PASSWORD: &str = "CANARY-stored-password";
const NEW_PASSWORD: &str = "CANARY-changed-password";
const CSV_PLATFORM: &str = "CANARY-csv-platform";
const CSV_EMAIL: &str = "CANARY-csv-email@example.com";
const CSV_USERNAME: &str = "CANARY-csv-username";
const CSV_PASSWORD: &str = "CANARY-csv-password";
const SECRET_NAME: &str = "CANARY-secret-name";
const SECRET_KEY: &str = "CANARY-secret-key";
const SECRET_VALUE: &str = "CANARY-secret-value";
const SECRET_NEW_VALUE: &str = "CANARY-secret-new-value";

const PENDING_PLATFORM: &str = "CANARY-pending-platform";
const PENDING_EMAIL: &str = "CANARY-pending-email@example.com";
const PENDING_USERNAME: &str = "CANARY-pending-username";
const PENDING_PASSWORD: &str = "CANARY-pending-password";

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

    let dir = std::env::temp_dir().join(format!("apocra-observe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vault.db");

    let mut vault = Vault::create(&path, MASTER.as_bytes()).unwrap();
    vault
        .set_settings(Settings {
            plaintext_cache_secs: 10,
            ..Settings::default()
        })
        .unwrap();
    let id = vault
        .add_account(AccountDraft {
            platform: PLATFORM,
            email: EMAIL,
            username: USERNAME,
            password: Some(PASSWORD.as_bytes()),
            tags: &[TAG_NAME],
        })
        .unwrap();

    // Press twice within the window, then once after it has expired.
    let read = |p: &[u8]| assert_eq!(p, PASSWORD.as_bytes());
    vault.with_password(&id, 0, read).unwrap();
    vault.with_password(&id, 1_000, read).unwrap();
    assert!(!vault.purge_cache(11_000));
    vault.with_password(&id, 12_000, read).unwrap();

    vault
        .update_account(
            &id,
            AccountDraft {
                platform: PLATFORM,
                email: EMAIL,
                username: USERNAME,
                password: Some(NEW_PASSWORD.as_bytes()),
                tags: &[TAG_NAME],
            },
            Rename::default(),
        )
        .unwrap();
    vault.lock();
    assert!(vault.unlock(b"CANARY-wrong-password").is_err());
    vault.unlock(MASTER.as_bytes()).unwrap();
    vault
        .change_master(MASTER.as_bytes(), NEW_MASTER.as_bytes())
        .unwrap();
    vault.delete_account(&id).unwrap();

    // Import valid CSV rows (including one duplicate) and also emit a rejection.
    let csv = format!(
        "platform,email,username,password\n{CSV_PLATFORM},{CSV_EMAIL},{CSV_USERNAME},{CSV_PASSWORD}\n{CSV_PLATFORM},{CSV_EMAIL},{CSV_USERNAME},CANARY-dup-password\n"
    );
    let rows = apocra::import::parse(csv.as_bytes()).unwrap();
    let summary = vault.import(rows).unwrap();
    assert_eq!(summary.added, 1);
    assert_eq!(summary.skipped, 1);
    observe::emit(|| Event::ImportRejected { problems: 2 });

    // Secret lifecycle: add, copy, edit, reveal, delete.
    let sec_id = vault
        .add_secret(SecretDraft {
            name: SECRET_NAME,
            key: SECRET_KEY,
            value: Some(SECRET_VALUE.as_bytes()),
            level: SecretLevel::Secret,
            tags: &[TAG_NAME],
        })
        .unwrap();
    vault
        .with_secret(&sec_id, 20_000, |v| assert_eq!(v, SECRET_VALUE.as_bytes()))
        .unwrap();
    vault
        .update_secret(
            &sec_id,
            SecretDraft {
                name: SECRET_NAME,
                key: SECRET_KEY,
                value: Some(SECRET_NEW_VALUE.as_bytes()),
                level: SecretLevel::Hidden,
                tags: &[TAG_NAME],
            },
        )
        .unwrap();
    assert_eq!(
        vault.reveal_secret(&sec_id).unwrap().as_slice(),
        SECRET_NEW_VALUE.as_bytes()
    );
    vault.delete_secret(&sec_id).unwrap();

    vault.set_os_lock(false).unwrap();
    let mut prefs = vault.ui_prefs();
    prefs.compact = true;
    vault.set_ui_prefs(prefs).unwrap();
    observe::emit(|| Event::OsLock {
        cause: "session lock",
        result: "locking",
    });
    observe::emit(|| Event::StartupEntry { state: "on" });

    // The generator: a made value and a sealed one, and neither shows.
    vault
        .set_generator_options(apocra::GeneratorOptions {
            length: 33,
            ..Default::default()
        })
        .unwrap();
    let made = vault.generator_options().unwrap().generate().unwrap();
    vault
        .set_pending_password(apocra::PendingDraft {
            target: apocra::PendingTarget::New,
            platform: PENDING_PLATFORM,
            email: PENDING_EMAIL,
            username: PENDING_USERNAME,
            password: PENDING_PASSWORD.as_bytes(),
        })
        .unwrap();
    let pending = vault.pending_password().unwrap().unwrap();
    assert_eq!(pending.password.as_slice(), PENDING_PASSWORD.as_bytes());
    assert!(!format!("{pending:?}").contains("CANARY"));
    vault
        .add_account_clearing_pending(AccountDraft {
            platform: PENDING_PLATFORM,
            email: PENDING_EMAIL,
            username: PENDING_USERNAME,
            password: Some(made.as_slice()),
            tags: &[],
        })
        .unwrap();

    drop(vault);

    // Every profile event: only random ids may appear.
    let store = apocra::Profiles::new(dir.join("data"));
    let (first, unlocked) = store.create(PROFILE_NAME, MASTER.as_bytes(), None).unwrap();
    drop(unlocked);
    store.report_selected(first.id);
    store.rename(first.id, PROFILE_RENAMED).unwrap();
    store.remove_aside(first.id, "20260101-000000").unwrap();
    let stray = dir.join("data").join("vault.db");
    std::fs::copy(&path, &stray).unwrap();
    let adopted = store.adopt_single_vault().unwrap().unwrap();
    store.delete(adopted.id).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();

    let events = capture.0.lock().unwrap().clone();
    let text: String = events.iter().map(|e| format!("{e}\n{e:?}\n")).collect();

    // No secret, in the clear or as hex, in either rendering of any event.
    for secret in [
        PROFILE_NAME,
        PROFILE_RENAMED,
        MASTER,
        NEW_MASTER,
        PLATFORM,
        EMAIL,
        USERNAME,
        TAG_NAME,
        PASSWORD,
        NEW_PASSWORD,
        CSV_PLATFORM,
        CSV_EMAIL,
        CSV_USERNAME,
        CSV_PASSWORD,
        "CANARY-dup-password",
        SECRET_NAME,
        SECRET_KEY,
        SECRET_VALUE,
        SECRET_NEW_VALUE,
        PENDING_PLATFORM,
        PENDING_EMAIL,
        PENDING_USERNAME,
        PENDING_PASSWORD,
    ] {
        assert!(!text.contains(secret), "{secret} leaked into the log");
        assert!(
            !text.contains(&hex(secret.as_bytes())),
            "{secret} leaked as hex"
        );
    }
    assert!(!text.contains("CANARY"), "a canary leaked into the log");

    let made_text = std::str::from_utf8(made.as_slice()).unwrap();
    assert!(!text.contains(made_text), "a generated password leaked");
    assert!(!text.contains(&hex(made.as_slice())), "and as hex");
    for line in [
        "password generated: 33 characters",
        "generator options saved: length 33",
        "encrypted generator-pending",
        "DELETE generator_pending",
    ] {
        assert!(text.contains(line), "missing from the log: {line}");
    }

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

    // The debounce is visible: three account presses (two decryptions, one hit)
    // plus one secret read stored in the shared cache.
    assert_eq!(count(decrypted_password), 2);
    assert_eq!(count(|e| matches!(e, Event::CacheHit { .. })), 1);
    assert_eq!(count(|e| matches!(e, Event::CacheStored { .. })), 3);
    assert!(events.contains(&Event::CacheWiped {
        reason: "window expired"
    }));
    assert!(events.contains(&Event::CacheWiped {
        reason: "account edited"
    }));

    // Each decryption was preceded by the ciphertext coming from the database.
    let at = events.iter().position(decrypted_password).unwrap();
    assert!(matches!(
        events[at - 1],
        Event::DbRead {
            target: "accounts.password",
            value: Some(_),
            ..
        }
    ));

    for line in [
        "setting saved: lock when the system locks or sleeps off",
        "rows compact",
        "session lock: locking",
        "start with Windows: on",
        "encrypted os-lock",
    ] {
        assert!(text.contains(line), "missing from the log: {line}");
    }

    // The rest of the lifecycle is there too.
    assert_eq!(count(|e| matches!(e, Event::VaultCreated)), 2);
    for happened in [
        count(|e| matches!(e, Event::ProfileSelected { .. })),
        count(|e| matches!(e, Event::ProfileCreated { .. })),
        count(|e| matches!(e, Event::ProfileRenamed { .. })),
        count(|e| matches!(e, Event::ProfileRemoved { .. })),
        count(|e| matches!(e, Event::ProfileAdopted { .. })),
        count(|e| matches!(e, Event::ProfileDeleted { .. })),
    ] {
        assert_eq!(happened, 1);
    }
    assert_eq!(count(|e| matches!(e, Event::UnlockRejected)), 1);
    assert_eq!(count(|e| matches!(e, Event::Locked { .. })), 1);
    assert_eq!(count(|e| matches!(e, Event::MasterPasswordChanged)), 1);
    assert_eq!(
        count(|e| matches!(
            e,
            Event::DbWrite {
                operation: "INSERT",
                target: "accounts",
                ..
            }
        )),
        3,
        "typed, imported, and saved from Copy new"
    );
    assert_eq!(
        count(|e| matches!(
            e,
            Event::DbWrite {
                operation: "DELETE",
                target: "accounts",
                ..
            }
        )),
        1
    );
    assert!(count(|e| matches!(e, Event::AuthenticationFailed { .. })) >= 1);
    assert_eq!(
        count(|e| matches!(
            e,
            Event::ImportFinished {
                added: 1,
                skipped: 1
            }
        )),
        1
    );
    assert_eq!(
        count(|e| matches!(e, Event::ImportRejected { problems: 2 })),
        1
    );
    assert!(
        count(|e| matches!(
            e,
            Event::Decrypted {
                field: "secrets.value",
                ..
            }
        )) >= 2
    );
    assert_eq!(
        count(|e| matches!(
            e,
            Event::DbWrite {
                operation: "INSERT",
                target: "secrets",
                ..
            }
        )),
        1
    );
    assert_eq!(
        count(|e| matches!(
            e,
            Event::DbWrite {
                operation: "DELETE",
                target: "secrets",
                ..
            }
        )),
        1
    );
}
