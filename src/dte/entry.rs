//! Entry-Level DTE (baseline): encodes each vault entry independently.
//!
//! Layout (`ENTRY_SEED_BYTES = 7,688` bytes):
//! - `0..8`: `count_u64` via `vault_count_cdf` (`0..=32`)
//! - `32` fixed slots of `240` bytes (`80B domain + 80B username + 80B password`)
//! - Inactive slots `len..32` are filled with uniform random bytes.

use super::tables::{RngSource, decode_idx, encode_idx, tables};
use super::{
    FIELD_SEED_BYTES, MAX_SLOTS, PlainEntry, PlainVault, decode_domain, decode_password,
    decode_username, encode_domain, encode_password, encode_username, validate_vault,
};
use crate::Result;

const SLOT_BYTES: usize = 3 * FIELD_SEED_BYTES;
pub const ENTRY_SEED_BYTES: usize = 8 + MAX_SLOTS * SLOT_BYTES;

/// Encodes a [`PlainVault`] into a constant-size `ENTRY_SEED_BYTES` seed.
pub fn encode(vault: &PlainVault, rng: &mut impl RngSource) -> Result<[u8; ENTRY_SEED_BYTES]> {
    validate_vault(vault)?;
    let t = tables();
    let mut seed = [0u8; ENTRY_SEED_BYTES];

    let count_tag = encode_idx(&t.vault_count_cdf, vault.entries.len(), rng)?;
    seed[0..8].copy_from_slice(&count_tag.to_le_bytes());

    for (i, entry) in vault.entries.iter().enumerate() {
        let base = 8 + i * SLOT_BYTES;
        let dom = encode_domain(&entry.domain, rng)?;
        let usr = encode_username(&entry.username, rng)?;
        let pwd = encode_password(&entry.password, rng)?;

        seed[base..base + FIELD_SEED_BYTES].copy_from_slice(&dom);
        seed[base + FIELD_SEED_BYTES..base + 2 * FIELD_SEED_BYTES].copy_from_slice(&usr);
        seed[base + 2 * FIELD_SEED_BYTES..base + 3 * FIELD_SEED_BYTES].copy_from_slice(&pwd);
    }

    let inactive_start = 8 + vault.entries.len() * SLOT_BYTES;
    if inactive_start < ENTRY_SEED_BYTES {
        rng.fill_bytes(&mut seed[inactive_start..])?;
    }

    Ok(seed)
}

/// Decodes any `ENTRY_SEED_BYTES` seed into a [`PlainVault`] (total function).
pub fn decode(seed: &[u8; ENTRY_SEED_BYTES]) -> PlainVault {
    let t = tables();
    let count_tag = u64::from_le_bytes(seed[0..8].try_into().unwrap());
    let count = decode_idx(&t.vault_count_cdf, count_tag);

    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let base = 8 + i * SLOT_BYTES;
        let dom_seed: &[u8; FIELD_SEED_BYTES] =
            seed[base..base + FIELD_SEED_BYTES].try_into().unwrap();
        let usr_seed: &[u8; FIELD_SEED_BYTES] = seed
            [base + FIELD_SEED_BYTES..base + 2 * FIELD_SEED_BYTES]
            .try_into()
            .unwrap();
        let pwd_seed: &[u8; FIELD_SEED_BYTES] = seed
            [base + 2 * FIELD_SEED_BYTES..base + 3 * FIELD_SEED_BYTES]
            .try_into()
            .unwrap();

        entries.push(PlainEntry {
            domain: decode_domain(dom_seed),
            username: decode_username(usr_seed),
            password: decode_password(pwd_seed),
        });
    }

    PlainVault { entries }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dte::tables::SeededRng;

    #[test]
    fn entry_seed_size_matches_spec() {
        assert_eq!(ENTRY_SEED_BYTES, 7688);
    }

    #[test]
    fn entry_dte_roundtrips_empty_mixed_duplicate_and_full_vaults() {
        let mut rng = SeededRng::from_seed(2026);
        let t = tables();

        // Empty vault
        let empty = PlainVault::default();
        let seed = encode(&empty, &mut rng).unwrap();
        assert_eq!(decode(&seed), empty);

        // Mixed in-vocab, OOV, random-style passwords, and duplicate usernames/passwords
        let mixed = PlainVault {
            entries: vec![
                PlainEntry {
                    domain: t.domains.items[0].clone(),
                    username: format!("{}.{}@{}", t.first_names.items[0], t.last_names.items[0], t.email_domains.items[0]),
                    password: t.passwords.items[0].clone(),
                },
                PlainEntry {
                    domain: "oov.internal.local".to_owned(),
                    username: format!("{}.{}@{}", t.first_names.items[0], t.last_names.items[0], t.email_domains.items[0]),
                    password: t.passwords.items[0].clone(),
                },
                PlainEntry {
                    domain: t.domains.items[10].clone(),
                    username: "custom_oov_user@weird.tld".to_owned(),
                    password: "Zx8!pQ3#mN6$vB9@".to_owned(),
                },
                PlainEntry {
                    domain: "another-oov.test".to_owned(),
                    username: format!("{}42", t.handles.items[3]),
                    password: "short oov pw".to_owned(),
                },
            ],
        };
        let seed = encode(&mixed, &mut rng).unwrap();
        assert_eq!(decode(&seed), mixed);

        // Full 32-entry vault
        let mut full_entries = Vec::with_capacity(MAX_SLOTS);
        for i in 0..MAX_SLOTS {
            full_entries.push(PlainEntry {
                domain: t.domains.items[i % 100].clone(),
                username: format!("user_{i}@example.test"),
                password: format!("P@ssword_{i:02}_Rand!"),
            });
        }
        let full = PlainVault {
            entries: full_entries,
        };
        let seed = encode(&full, &mut rng).unwrap();
        assert_eq!(decode(&seed), full);

        // Reject > 32 entries
        let mut overfull = full;
        overfull.entries.push(PlainEntry {
            domain: "extra.com".to_owned(),
            username: "extra".to_owned(),
            password: "extra".to_owned(),
        });
        assert!(encode(&overfull, &mut rng).is_err());
    }

    #[test]
    fn entry_dte_is_total_over_random_seeds() {
        let mut rng = SeededRng::from_seed(9999);
        let mut seed = [0u8; ENTRY_SEED_BYTES];
        for _ in 0..1000 {
            rng.fill_bytes(&mut seed).unwrap();
            let vault = decode(&seed);
            assert!(vault.entries.len() <= MAX_SLOTS);
            for e in &vault.entries {
                assert!(crate::dte::validate_field(&e.domain).is_ok());
                assert!(crate::dte::validate_field(&e.username).is_ok());
                assert!(crate::dte::validate_field(&e.password).is_ok());
            }
        }
    }
}
