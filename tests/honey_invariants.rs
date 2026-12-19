//! Property and integration tests verifying the core Honey Encryption invariants:
//! - Exact roundtrip invertibility for Entry-Level and Vault-Level DTEs.
//! - Seed-space totality over arbitrary and adversarial bitstrings.
//! - Constant on-disk vault file size and non-destructive decoy unlocks.

use latchkey::crypto::KdfParams;
use latchkey::dte::entry::{self as entry_dte, ENTRY_SEED_BYTES};
use latchkey::dte::tables::{DteTables, RngSource, SeededRng, tables};
use latchkey::dte::vault::{self as vault_dte, VAULT_SEED_BYTES};
use latchkey::dte::{MAX_FIELD_LEN, MAX_SLOTS, PlainEntry, PlainVault, validate_field};
use latchkey::vault::{VAULT_FILE_BYTES, Vault};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const FAST_KDF: KdfParams = KdfParams {
    m_kib: 8 * 1024,
    t: 1,
    p: 1,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "latchkey-invariants-{label}-{}-{seq}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn assert_valid_printable_ascii(s: &str) {
    let bytes = s.as_bytes();
    assert!(
        (1..=MAX_FIELD_LEN).contains(&bytes.len()),
        "field length {} out of bounds 1..={MAX_FIELD_LEN}",
        bytes.len()
    );
    assert!(
        bytes.iter().all(|&b| (0x20..=0x7E).contains(&b)),
        "field contains non-printable-ASCII bytes: {bytes:?}"
    );
    assert!(std::str::from_utf8(bytes).is_ok());
    assert!(validate_field(s).is_ok());
}

fn assert_valid_plain_vault(vault: &PlainVault) {
    assert!(
        vault.entries.len() <= MAX_SLOTS,
        "decoded entry count {} exceeds MAX_SLOTS ({MAX_SLOTS})",
        vault.entries.len()
    );
    for entry in &vault.entries {
        assert_valid_printable_ascii(&entry.domain);
        assert_valid_printable_ascii(&entry.username);
        assert_valid_printable_ascii(&entry.password);
    }
}

fn random_ascii_string(
    rng: &mut SeededRng,
    min_len: usize,
    max_len: usize,
    allow_space: bool,
) -> String {
    let span = (max_len - min_len + 1) as u64;
    let len = min_len + (rng.next_u64().unwrap() % span) as usize;
    let (base, range) = if allow_space { (0x20u8, 95u64) } else { (0x21u8, 94u64) };
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        let b = base + (rng.next_u64().unwrap() % range) as u8;
        out.push(b);
    }
    String::from_utf8(out).unwrap()
}

fn random_domain(rng: &mut SeededRng, t: &DteTables) -> String {
    let mode = rng.next_u64().unwrap() % 4;
    match mode {
        0..=2 => {
            let idx = (rng.next_u64().unwrap() as usize) % t.domain_oov_idx();
            t.domains.items[idx].clone()
        }
        _ => random_ascii_string(rng, 1, MAX_FIELD_LEN, true),
    }
}

fn random_username(rng: &mut SeededRng, t: &DteTables) -> String {
    let mode = rng.next_u64().unwrap() % 5;
    match mode {
        0 => {
            let f = &t.first_names.items[(rng.next_u64().unwrap() as usize) % t.first_names.items.len()];
            let l = &t.last_names.items[(rng.next_u64().unwrap() as usize) % t.last_names.items.len()];
            let e = &t.email_domains.items[(rng.next_u64().unwrap() as usize) % t.email_domains.items.len()];
            let sep = match rng.next_u64().unwrap() % 3 {
                0 => ".",
                1 => "_",
                _ => "",
            };
            if rng.next_u64().unwrap().is_multiple_of(2) {
                format!("{f}{sep}{l}@{e}")
            } else {
                let d = rng.next_u64().unwrap() % 100;
                format!("{f}{sep}{l}{d:02}@{e}")
            }
        }
        1 => {
            let h = &t.handles.items[(rng.next_u64().unwrap() as usize) % t.handles.items.len()];
            let e = &t.email_domains.items[(rng.next_u64().unwrap() as usize) % t.email_domains.items.len()];
            if rng.next_u64().unwrap().is_multiple_of(2) {
                format!("{h}@{e}")
            } else {
                let d = rng.next_u64().unwrap() % 100;
                format!("{h}{d:02}@{e}")
            }
        }
        2 => {
            let h = &t.handles.items[(rng.next_u64().unwrap() as usize) % t.handles.items.len()];
            if rng.next_u64().unwrap().is_multiple_of(2) {
                h.clone()
            } else {
                let d = rng.next_u64().unwrap() % 100;
                format!("{h}{d:02}")
            }
        }
        3 => random_ascii_string(rng, 1, 16, true),
        _ => random_ascii_string(rng, 1, MAX_FIELD_LEN, true),
    }
}

fn random_password(rng: &mut SeededRng, t: &DteTables) -> String {
    let mode = rng.next_u64().unwrap() % 4;
    match mode {
        0 => {
            let idx = (rng.next_u64().unwrap() as usize) % t.password_random_idx();
            t.passwords.items[idx].clone()
        }
        1 => random_ascii_string(rng, 12, 24, false),
        2 => random_ascii_string(rng, 1, 11, true),
        _ => random_ascii_string(rng, 25, MAX_FIELD_LEN, true),
    }
}

fn generate_random_vault(rng: &mut SeededRng, t: &DteTables, count: usize) -> PlainVault {
    let persona_pool: Vec<String> = (0..4).map(|_| random_username(rng, t)).collect();
    let pw_pool: Vec<String> = (0..4).map(|_| random_password(rng, t)).collect();

    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let domain = random_domain(rng, t);
        let username = if !rng.next_u64().unwrap().is_multiple_of(3) {
            persona_pool[(rng.next_u64().unwrap() as usize) % persona_pool.len()].clone()
        } else {
            random_username(rng, t)
        };
        let password = if rng.next_u64().unwrap().is_multiple_of(3) {
            pw_pool[(rng.next_u64().unwrap() as usize) % pw_pool.len()].clone()
        } else {
            random_password(rng, t)
        };
        entries.push(PlainEntry {
            domain,
            username,
            password,
        });
    }
    PlainVault { entries }
}

fn assert_both_dtes_roundtrip(vault: &PlainVault, rng: &mut SeededRng) {
    let entry_seed = entry_dte::encode(vault, rng).expect("entry DTE encode");
    assert_eq!(entry_dte::decode(&entry_seed), *vault, "entry DTE roundtrip mismatch");

    let vault_seed = vault_dte::encode(vault, rng).expect("vault DTE encode");
    assert_eq!(vault_dte::decode(&vault_seed), *vault, "vault DTE roundtrip mismatch");
}

#[test]
fn dte_exact_roundtrip_invertibility_structured_and_randomized() {
    let t = tables();
    let mut rng = SeededRng::from_seed(0xD7E0_CAFE_2026);

    // Empty vault (0 entries)
    assert_both_dtes_roundtrip(&PlainVault::default(), &mut rng);

    // Single-entry vaults covering boundary lengths and field classes
    let single_cases = [
        PlainEntry {
            domain: t.domains.items[0].clone(),
            username: format!(
                "{}.{}@{}",
                t.first_names.items[0], t.last_names.items[0], t.email_domains.items[0]
            ),
            password: t.passwords.items[0].clone(),
        },
        PlainEntry {
            domain: "x".to_owned(),
            username: "u".to_owned(),
            password: "p".to_owned(),
        },
        PlainEntry {
            domain: "d".repeat(MAX_FIELD_LEN),
            username: format!("{} {}", "user!@#".repeat(4), "a".repeat(35)),
            password: format!("pass with spaces {}", "Z".repeat(47)),
        },
        PlainEntry {
            domain: "oov.internal.corp.local".to_owned(),
            username: "special+tag!#$%&*()@weird.example".to_owned(),
            password: "Kx9!mQ2#vL7$pR4@nT8^".to_owned(),
        },
    ];
    for entry in single_cases {
        assert_both_dtes_roundtrip(&PlainVault { entries: vec![entry] }, &mut rng);
    }

    // Partial vaults (8 and 16 entries) with mixed vocab, random, OOV, and heavy reuse
    for count in [8usize, 16usize] {
        let v = generate_random_vault(&mut rng, t, count);
        assert_both_dtes_roundtrip(&v, &mut rng);
    }

    // Full 32-entry vault with heavy username and password reuse plus edge OOV entries
    let mut full_entries = Vec::with_capacity(MAX_SLOTS);
    let shared_users = [
        format!(
            "{}_{}42@{}",
            t.first_names.items[1], t.last_names.items[1], t.email_domains.items[0]
        ),
        format!("{}@{}", t.handles.items[2], t.email_domains.items[1]),
        format!("{}99", t.handles.items[5]),
        "oov user with spaces & symbols!".to_owned(),
    ];
    let shared_pws = [
        t.passwords.items[5].clone(),
        "Tr0ub4dor&3!Qx9#".to_owned(),
        "tiny".to_owned(),
        "a".repeat(MAX_FIELD_LEN),
    ];
    for i in 0..MAX_SLOTS {
        let domain = if i % 4 == 0 {
            format!("oov-service-{i:02}.internal.test")
        } else {
            t.domains.items[i].clone()
        };
        full_entries.push(PlainEntry {
            domain,
            username: shared_users[i % shared_users.len()].clone(),
            password: shared_pws[i % shared_pws.len()].clone(),
        });
    }
    assert_both_dtes_roundtrip(&PlainVault { entries: full_entries }, &mut rng);

    // Randomized roundtrip trials across Entry-Level and Vault-Level DTEs
    const TRIALS: usize = 120;
    for trial in 0..TRIALS {
        let count = match trial % 5 {
            0 => 0,
            1 => 1,
            2 => 8,
            3 => 16,
            _ => (rng.next_u64().unwrap() as usize) % (MAX_SLOTS + 1),
        };
        let v = generate_random_vault(&mut rng, t, count);
        assert_both_dtes_roundtrip(&v, &mut rng);
    }
}

#[test]
fn dte_seed_space_totality_random_and_edge_bitstrings() {
    assert_eq!(ENTRY_SEED_BYTES, 7_688);
    assert_eq!(VAULT_SEED_BYTES, 8_192);

    // Edge-case bitstring patterns for Entry-Level DTE
    let mut entry_inc = [0u8; ENTRY_SEED_BYTES];
    for (i, b) in entry_inc.iter_mut().enumerate() {
        *b = (i & 0xFF) as u8;
    }
    let entry_edges = [
        [0x00u8; ENTRY_SEED_BYTES],
        [0xFFu8; ENTRY_SEED_BYTES],
        [0xAAu8; ENTRY_SEED_BYTES],
        [0x55u8; ENTRY_SEED_BYTES],
        entry_inc,
    ];
    for seed in &entry_edges {
        let decoded = entry_dte::decode(seed);
        assert_valid_plain_vault(&decoded);
    }

    // Edge-case bitstring patterns for Vault-Level DTE
    let mut vault_inc = [0u8; VAULT_SEED_BYTES];
    for (i, b) in vault_inc.iter_mut().enumerate() {
        *b = (i & 0xFF) as u8;
    }
    let vault_edges = [
        [0x00u8; VAULT_SEED_BYTES],
        [0xFFu8; VAULT_SEED_BYTES],
        [0xAAu8; VAULT_SEED_BYTES],
        [0x55u8; VAULT_SEED_BYTES],
        vault_inc,
    ];
    for seed in &vault_edges {
        let decoded = vault_dte::decode(seed);
        assert_valid_plain_vault(&decoded);
    }

    // Random seed-space totality trials for both DTEs
    const RANDOM_TRIALS: usize = 2_000;
    let mut rng = SeededRng::from_seed(0x5EED_707A_1171);

    let mut entry_seed = [0u8; ENTRY_SEED_BYTES];
    for _ in 0..RANDOM_TRIALS {
        rng.fill_bytes(&mut entry_seed).unwrap();
        let decoded = entry_dte::decode(&entry_seed);
        assert_valid_plain_vault(&decoded);
    }

    let mut vault_seed = [0u8; VAULT_SEED_BYTES];
    for _ in 0..RANDOM_TRIALS {
        rng.fill_bytes(&mut vault_seed).unwrap();
        let decoded = vault_dte::decode(&vault_seed);
        assert_valid_plain_vault(&decoded);
    }
}

#[test]
fn vault_constant_file_size_and_non_destructive_decoy_unlocks() {
    assert_eq!(VAULT_FILE_BYTES, 8_256);

    let tmp = TempDir::new("constant-size");
    let master_initial = b"correct-horse-battery-staple";
    let master_updated = b"rotated-master-passphrase-99";
    let t = tables();

    let assert_disk_size = |path: &Path| {
        let len = std::fs::metadata(path).expect("stat vault file").len() as usize;
        assert_eq!(len, VAULT_FILE_BYTES, "vault file size drifted from {VAULT_FILE_BYTES}");
    };

    // Empty vault (0 entries)
    let empty_path = tmp.path().join("empty.vault");
    let _empty = Vault::create_with_kdf(&empty_path, master_initial, FAST_KDF).unwrap();
    assert_disk_size(&empty_path);

    // Single-entry vault with 1-char fields
    let single_path = tmp.path().join("single.vault");
    let mut single = Vault::create_with_kdf(&single_path, master_initial, FAST_KDF).unwrap();
    single.add_account("a", "b", b"c").unwrap();
    assert_disk_size(&single_path);

    // Partial 16-entry mixed vault
    let mixed_path = tmp.path().join("mixed.vault");
    let mut mixed = Vault::create_with_kdf(&mixed_path, master_initial, FAST_KDF).unwrap();
    let mut rng = SeededRng::from_seed(0xABCD_1234);
    let mixed_plain = generate_random_vault(&mut rng, t, 16);
    for entry in &mixed_plain.entries {
        let dom = entry.domain.trim();
        let usr = entry.username.trim();
        let dom = if dom.is_empty() { "a.com" } else { dom };
        let usr = if usr.is_empty() { "user" } else { usr };
        mixed
            .add_account(dom, usr, entry.password.as_bytes())
            .unwrap();
    }
    assert_disk_size(&mixed_path);

    // Full 32-entry vault with max 64-char fields, then CRUD mutations and master rotation
    let full_path = tmp.path().join("full.vault");
    let mut full = Vault::create_with_kdf(&full_path, master_initial, FAST_KDF).unwrap();
    assert_disk_size(&full_path);

    let mut ids = Vec::with_capacity(MAX_SLOTS);
    for i in 0..MAX_SLOTS {
        let domain = format!("d{i:02}-{}", "x".repeat(MAX_FIELD_LEN - 4));
        let username = format!("u{i:02}-{}", "y".repeat(MAX_FIELD_LEN - 4));
        let password = format!("p{i:02}-{}", "z".repeat(MAX_FIELD_LEN - 4));
        assert_eq!(domain.len(), MAX_FIELD_LEN);
        assert_eq!(username.len(), MAX_FIELD_LEN);
        assert_eq!(password.len(), MAX_FIELD_LEN);
        let id = full
            .add_account(&domain, &username, password.as_bytes())
            .unwrap();
        ids.push(id);
    }
    assert_eq!(full.accounts().len(), MAX_SLOTS);
    assert_disk_size(&full_path);

    // Update an account
    full.update_account(
        &ids[0],
        "updated.example.com",
        "updated.user@example.com",
        Some(b"UpdatedP@ssw0rd!2026"),
    )
    .unwrap();
    assert_disk_size(&full_path);

    // Delete an account
    full.delete_account(&ids[MAX_SLOTS - 1]).unwrap();
    assert_eq!(full.accounts().len(), MAX_SLOTS - 1);
    assert_disk_size(&full_path);

    // Change master password
    full.change_master(master_initial, master_updated).unwrap();
    assert_disk_size(&full_path);
    full.lock();
    drop(full);

    // Snapshot on-disk bytes and test wrong-password decoy unlocks
    let on_disk_before = std::fs::read(&full_path).unwrap();
    assert_eq!(on_disk_before.len(), VAULT_FILE_BYTES);

    let wrong_passwords: [&[u8]; 4] = [
        b"wrong-password-alpha",
        b"coerced-decoy-pass-01",
        b"another-guess-12345",
        master_initial,
    ];
    for wrong in wrong_passwords {
        let mut decoy = Vault::open(&full_path).unwrap();
        decoy
            .unlock(wrong)
            .expect("wrong password must unlock to decoy without error");
        let decoy_accounts: Vec<_> = decoy.accounts().to_vec();
        assert!(decoy_accounts.len() <= MAX_SLOTS);
        for (idx, acc) in decoy_accounts.iter().enumerate() {
            assert_valid_printable_ascii(&acc.name);
            assert_valid_printable_ascii(&acc.username);
            decoy
                .with_password(&acc.id, idx as u64, |pw| {
                    let s = std::str::from_utf8(pw).expect("decoy password valid UTF-8");
                    assert_valid_printable_ascii(s);
                })
                .unwrap();
        }
        assert_eq!(
            std::fs::read(&full_path).unwrap(),
            on_disk_before,
            "decoy unlock must not alter on-disk vault file"
        );
    }

    // Verify real vault still unlocks cleanly under the rotated master password
    let mut real = Vault::open(&full_path).unwrap();
    real.unlock(master_updated).unwrap();
    assert_eq!(real.accounts().len(), MAX_SLOTS - 1);
    assert!(
        real.accounts()
            .iter()
            .any(|a| a.name.as_str() == "updated.example.com")
    );
}
