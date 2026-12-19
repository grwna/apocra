//! Vault-Level DTE: models cross-entry correlations (shared username personas and password reuse).
//!
//! Layout (`VAULT_SEED_BYTES = 8,192` bytes):
//! - Header (256 bytes):
//!   - `0..8`: `count_u64` via `vault_count_cdf` (`0..=32`)
//!   - `8`: `persona_count_byte` (`<102 => 1`, `<204 => 2`, `else => 3`)
//!   - `9`: `hygiene_byte` (`<115 => 0`, `<205 => 1`, `else => 2`)
//!   - `10..250`: 3 persona username seeds (`3 * 80 = 240` bytes)
//!   - `250..256`: 6 bytes uniform random padding
//! - Slots (`32 * 248 = 7,936` bytes):
//!   - `0..80`: `domain_seed` (80B)
//!   - `80`: `username_choice_byte` (`<205` reuses persona `choice % P`, else fresh)
//!   - `81..161`: `username_seed` (80B)
//!   - `161`: `password_choice_byte` (if `i > 0 && choice < REUSE_THRESH[H]`, reuses `entries[reuse_idx % i].password`, else fresh)
//!   - `162`: `password_reuse_idx_byte` (1B)
//!   - `163..243`: `password_seed` (80B)
//!   - `243..248`: 5 bytes uniform random padding

use super::tables::{
    RngSource, decode_idx, encode_idx, sample_u8_in_range, sample_u8_lt_with_mod,
    sample_u8_with_mod, tables,
};
use super::{
    FIELD_SEED_BYTES, MAX_SLOTS, PlainEntry, PlainVault, decode_domain, decode_password,
    decode_username, encode_domain, encode_password, encode_username, is_random_style_password,
    validate_vault,
};
use crate::Result;
use std::collections::HashMap;

const HEADER_BYTES: usize = 256;
const SLOT_BYTES: usize = 248;
pub const VAULT_SEED_BYTES: usize = HEADER_BYTES + MAX_SLOTS * SLOT_BYTES;

const MAX_PERSONAS: usize = 3;
const PERSONA_REUSE_BOUND: u8 = 205;
const REUSE_THRESH: [u8; 3] = [64, 31, 8];

fn decode_persona_count(b: u8) -> usize {
    if b < 102 {
        1
    } else if b < 204 {
        2
    } else {
        3
    }
}

fn encode_persona_count(p: usize, rng: &mut impl RngSource) -> Result<u8> {
    match p {
        1 => sample_u8_in_range(0, 101, rng),
        2 => sample_u8_in_range(102, 203, rng),
        3 => sample_u8_in_range(204, 255, rng),
        _ => unreachable!("persona count must be in 1..=3"),
    }
}

fn decode_hygiene(b: u8) -> usize {
    if b < 115 {
        0
    } else if b < 205 {
        1
    } else {
        2
    }
}

fn encode_hygiene(h: usize, rng: &mut impl RngSource) -> Result<u8> {
    match h {
        0 => sample_u8_in_range(0, 114, rng),
        1 => sample_u8_in_range(115, 204, rng),
        2 => sample_u8_in_range(205, 255, rng),
        _ => unreachable!("hygiene tier must be in 0..=2"),
    }
}

/// Extracts up to 3 most frequent usernames from `entries`, breaking ties by earliest occurrence.
fn extract_personas(entries: &[PlainEntry]) -> Vec<&str> {
    let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
    for (idx, e) in entries.iter().enumerate() {
        counts
            .entry(e.username.as_str())
            .and_modify(|(c, _)| *c += 1)
            .or_insert((1, idx));
    }
    let mut ranked: Vec<(&str, usize, usize)> = counts
        .into_iter()
        .map(|(u, (c, earliest))| (u, c, earliest))
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));
    ranked
        .into_iter()
        .take(MAX_PERSONAS)
        .map(|(u, _, _)| u)
        .collect()
}

/// Selects hygiene tier `0..=2` using exact integer thresholds on random-style password fraction.
fn infer_hygiene(entries: &[PlainEntry]) -> usize {
    let n = entries.len();
    if n == 0 {
        return 1;
    }
    let n_rand = entries
        .iter()
        .filter(|e| is_random_style_password(&e.password))
        .count();
    if n_rand * 3 >= n * 2 {
        2
    } else if n_rand * 3 >= n {
        1
    } else {
        0
    }
}

/// Encodes a [`PlainVault`] into a constant-size `VAULT_SEED_BYTES` (8,192-byte) seed.
pub fn encode(vault: &PlainVault, rng: &mut impl RngSource) -> Result<[u8; VAULT_SEED_BYTES]> {
    validate_vault(vault)?;
    let t = tables();

    // Fill the entire buffer with uniform random bytes so all padding, inactive slots,
    // and unused seed regions are indistinguishable from random.
    let mut seed = [0u8; VAULT_SEED_BYTES];
    rng.fill_bytes(&mut seed)?;

    let count_tag = encode_idx(&t.vault_count_cdf, vault.entries.len(), rng)?;
    seed[0..8].copy_from_slice(&count_tag.to_le_bytes());

    let personas = extract_personas(&vault.entries);
    let persona_count = personas.len().max(1);
    seed[8] = encode_persona_count(persona_count, rng)?;

    let hygiene = infer_hygiene(&vault.entries);
    seed[9] = encode_hygiene(hygiene, rng)?;

    for (k, &persona) in personas.iter().enumerate() {
        let off = 10 + k * FIELD_SEED_BYTES;
        let p_seed = encode_username(persona, rng)?;
        seed[off..off + FIELD_SEED_BYTES].copy_from_slice(&p_seed);
    }

    let reuse_thresh = REUSE_THRESH[hygiene];

    for (i, entry) in vault.entries.iter().enumerate() {
        let base = HEADER_BYTES + i * SLOT_BYTES;

        // Domain (offset 0..80)
        let dom_seed = encode_domain(&entry.domain, rng)?;
        seed[base..base + FIELD_SEED_BYTES].copy_from_slice(&dom_seed);

        // Username (choice at 80, seed at 81..161)
        if let Some(p_idx) = personas.iter().position(|&p| p == entry.username) {
            seed[base + 80] =
                sample_u8_lt_with_mod(PERSONA_REUSE_BOUND, p_idx as u8, persona_count as u8, rng)?;
        } else {
            seed[base + 80] = sample_u8_in_range(PERSONA_REUSE_BOUND, 255, rng)?;
            let usr_seed = encode_username(&entry.username, rng)?;
            seed[base + 81..base + 161].copy_from_slice(&usr_seed);
        }

        // Password (choice at 161, reuse_idx at 162, seed at 163..243)
        let prior_match = vault.entries[..i]
            .iter()
            .position(|prev| prev.password == entry.password);

        if let Some(prev_idx) = prior_match {
            seed[base + 161] = sample_u8_in_range(0, reuse_thresh - 1, rng)?;
            seed[base + 162] = sample_u8_with_mod(prev_idx as u8, i as u8, rng)?;
        } else {
            if i > 0 {
                seed[base + 161] = sample_u8_in_range(reuse_thresh, 255, rng)?;
            }
            let pwd_seed = encode_password(&entry.password, rng)?;
            seed[base + 163..base + 243].copy_from_slice(&pwd_seed);
        }
    }

    Ok(seed)
}

/// Decodes any `VAULT_SEED_BYTES` (8,192-byte) seed into a [`PlainVault`] (total function).
pub fn decode(seed: &[u8; VAULT_SEED_BYTES]) -> PlainVault {
    let t = tables();
    let count_tag = u64::from_le_bytes(seed[0..8].try_into().unwrap());
    let count = decode_idx(&t.vault_count_cdf, count_tag);

    let persona_count = decode_persona_count(seed[8]);
    let hygiene = decode_hygiene(seed[9]);
    let reuse_thresh = REUSE_THRESH[hygiene];

    let mut personas = Vec::with_capacity(persona_count);
    for k in 0..persona_count {
        let off = 10 + k * FIELD_SEED_BYTES;
        let p_seed: &[u8; FIELD_SEED_BYTES] = seed[off..off + FIELD_SEED_BYTES].try_into().unwrap();
        personas.push(decode_username(p_seed));
    }

    let mut entries: Vec<PlainEntry> = Vec::with_capacity(count);
    for i in 0..count {
        let base = HEADER_BYTES + i * SLOT_BYTES;

        let dom_seed: &[u8; FIELD_SEED_BYTES] =
            seed[base..base + FIELD_SEED_BYTES].try_into().unwrap();
        let domain = decode_domain(dom_seed);

        let u_choice = seed[base + 80];
        let username = if u_choice < PERSONA_REUSE_BOUND {
            personas[(u_choice as usize) % persona_count].clone()
        } else {
            let usr_seed: &[u8; FIELD_SEED_BYTES] = seed[base + 81..base + 161].try_into().unwrap();
            decode_username(usr_seed)
        };

        let pw_choice = seed[base + 161];
        let pw_reuse_idx = seed[base + 162];
        let password = if i > 0 && pw_choice < reuse_thresh {
            entries[(pw_reuse_idx as usize) % i].password.clone()
        } else {
            let pwd_seed: &[u8; FIELD_SEED_BYTES] =
                seed[base + 163..base + 243].try_into().unwrap();
            decode_password(pwd_seed)
        };

        entries.push(PlainEntry {
            domain,
            username,
            password,
        });
    }

    PlainVault { entries }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dte::entry::{ENTRY_SEED_BYTES, decode as decode_entry_vault};
    use crate::dte::tables::SeededRng;
    use std::collections::HashSet;

    #[test]
    fn vault_seed_size_matches_spec() {
        assert_eq!(VAULT_SEED_BYTES, 8192);
    }

    #[test]
    fn vault_dte_roundtrips_empty_mixed_duplicate_and_full_vaults() {
        let mut rng = SeededRng::from_seed(3030);
        let t = tables();

        // Empty vault
        let empty = PlainVault::default();
        let seed = encode(&empty, &mut rng).unwrap();
        assert_eq!(decode(&seed), empty);

        // Vault with >3 distinct usernames, persona reuse, password reuse, in-vocab, random, and OOV
        let u1 = format!(
            "{}.{}@{}",
            t.first_names.items[0], t.last_names.items[0], t.email_domains.items[0]
        );
        let u2 = format!("{}99@{}", t.handles.items[1], t.email_domains.items[1]);
        let u3 = "corp.oov.user@internal.local".to_owned();
        let u4 = "rare_non_persona_user".to_owned();
        let u5 = "another_non_persona@example.net".to_owned();

        let mixed = PlainVault {
            entries: vec![
                PlainEntry {
                    domain: t.domains.items[0].clone(),
                    username: u1.clone(),
                    password: t.passwords.items[0].clone(),
                },
                PlainEntry {
                    domain: t.domains.items[1].clone(),
                    username: u1.clone(),
                    password: t.passwords.items[0].clone(),
                },
                PlainEntry {
                    domain: "oov.example.internal".to_owned(),
                    username: u2.clone(),
                    password: "Zx9!kL2#mQ5$vR8@".to_owned(),
                },
                PlainEntry {
                    domain: t.domains.items[5].clone(),
                    username: u2.clone(),
                    password: "Zx9!kL2#mQ5$vR8@".to_owned(),
                },
                PlainEntry {
                    domain: t.domains.items[8].clone(),
                    username: u3.clone(),
                    password: "short oov pw".to_owned(),
                },
                PlainEntry {
                    domain: t.domains.items[9].clone(),
                    username: u3.clone(),
                    password: "short oov pw".to_owned(),
                },
                PlainEntry {
                    domain: t.domains.items[12].clone(),
                    username: u4,
                    password: t.passwords.items[42].clone(),
                },
                PlainEntry {
                    domain: "custom.site.dev".to_owned(),
                    username: u5,
                    password: t.passwords.items[0].clone(),
                },
            ],
        };
        let seed = encode(&mixed, &mut rng).unwrap();
        assert_eq!(decode(&seed), mixed);

        // Full 32-entry vault with shared personas and repeated passwords
        let mut full_entries = Vec::with_capacity(MAX_SLOTS);
        for (i, domain) in t.domains.items.iter().enumerate().take(MAX_SLOTS) {
            full_entries.push(PlainEntry {
                domain: domain.clone(),
                username: format!("persona_{}@gmail.com", i % 4),
                password: format!("ReusedP@ss_{:02}!", i % 6),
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
    fn vault_dte_is_total_over_random_seeds() {
        let mut rng = SeededRng::from_seed(7777);
        let mut seed = [0u8; VAULT_SEED_BYTES];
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

    #[test]
    fn decoy_vault_level_exhibits_higher_username_reuse_than_entry_level() {
        let mut rng = SeededRng::from_seed(55555);
        let trials = 300;

        let mut vault_reuse_sum = 0usize;
        let mut vault_multi_count = 0usize;
        let mut vault_seed = [0u8; VAULT_SEED_BYTES];
        for _ in 0..trials {
            rng.fill_bytes(&mut vault_seed).unwrap();
            let v = decode(&vault_seed);
            if v.entries.len() >= 2 {
                let unique: HashSet<&str> = v.entries.iter().map(|e| e.username.as_str()).collect();
                vault_reuse_sum += v.entries.len() - unique.len();
                vault_multi_count += v.entries.len();
            }
        }

        let mut entry_reuse_sum = 0usize;
        let mut entry_multi_count = 0usize;
        let mut entry_seed = [0u8; ENTRY_SEED_BYTES];
        for _ in 0..trials {
            rng.fill_bytes(&mut entry_seed).unwrap();
            let v = decode_entry_vault(&entry_seed);
            if v.entries.len() >= 2 {
                let unique: HashSet<&str> = v.entries.iter().map(|e| e.username.as_str()).collect();
                entry_reuse_sum += v.entries.len() - unique.len();
                entry_multi_count += v.entries.len();
            }
        }

        assert!(vault_multi_count > 0 && entry_multi_count > 0);
        // Compare reuse rates without floating point: vault_reuse/vault_total > entry_reuse/entry_total * 5
        assert!(
            vault_reuse_sum * entry_multi_count > entry_reuse_sum * vault_multi_count * 5,
            "expected Vault-Level decoy username reuse ({vault_reuse_sum}/{vault_multi_count}) \
             to be substantially higher than Entry-Level ({entry_reuse_sum}/{entry_multi_count})"
        );
    }
}
