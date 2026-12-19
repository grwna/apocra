//! Distribution-Transforming Encoders (DTEs) for Honey Encryption.
//!
//! Provides exact-integer, total field-level DTEs (domain, username, password)
//! as well as Entry-Level ([`entry`]) and Vault-Level ([`vault`]) vault DTEs.

pub mod entry;
pub mod tables;
pub mod vault;

use crate::{Error, Result};
use tables::{RngSource, decode_idx, encode_idx, sample_u8_with_mod, tables};

pub const MAX_SLOTS: usize = 32;
pub const MAX_FIELD_LEN: usize = 64;
pub const FIELD_SEED_BYTES: usize = 80;

const AUX_LEN: usize = FIELD_SEED_BYTES - 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlainEntry {
    pub domain: String,
    pub username: String,
    pub password: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PlainVault {
    pub entries: Vec<PlainEntry>,
}

/// Validates that a field contains `1..=MAX_FIELD_LEN` printable ASCII bytes (`0x20..=0x7E`).
pub fn validate_field(s: &str) -> Result<()> {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return Err(Error::Invalid("Field must not be empty."));
    }
    if bytes.len() > MAX_FIELD_LEN {
        return Err(Error::Invalid("Field exceeds 64-byte maximum length."));
    }
    if !bytes.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
        return Err(Error::Invalid("Field must contain only printable ASCII."));
    }
    Ok(())
}

/// Validates that a vault fits within `MAX_SLOTS` and all fields are valid printable ASCII.
pub fn validate_vault(vault: &PlainVault) -> Result<()> {
    if vault.entries.len() > MAX_SLOTS {
        return Err(Error::Invalid("Vault exceeds 32-entry capacity."));
    }
    for entry in &vault.entries {
        validate_field(&entry.domain)?;
        validate_field(&entry.username)?;
        validate_field(&entry.password)?;
    }
    Ok(())
}

/// Returns `true` if `s` matches the random-generator password profile:
/// 12..=24 non-space printable ASCII characters (`0x21..=0x7E`).
pub(crate) fn is_random_style_password(s: &str) -> bool {
    let bytes = s.as_bytes();
    (12..=24).contains(&bytes.len()) && bytes.iter().all(|&b| (0x21..=0x7E).contains(&b))
}

fn decode_oov_ascii(aux: &[u8; AUX_LEN]) -> String {
    let len = (aux[0] % 64) as usize + 1;
    let mut out = Vec::with_capacity(len);
    for &b in &aux[1..=len] {
        out.push(0x20 + (b % 95));
    }
    // Every pushed byte is in 0x20..=0x7E (valid ASCII / UTF-8).
    String::from_utf8(out).expect("printable ASCII is valid UTF-8")
}

fn encode_oov_ascii(s: &str, aux: &mut [u8; AUX_LEN], rng: &mut impl RngSource) -> Result<()> {
    let bytes = s.as_bytes();
    debug_assert!((1..=MAX_FIELD_LEN).contains(&bytes.len()));
    aux[0] = sample_u8_with_mod((bytes.len() - 1) as u8, 64, rng)?;
    for (j, &ch) in bytes.iter().enumerate() {
        aux[1 + j] = sample_u8_with_mod(ch - 0x20, 95, rng)?;
    }
    Ok(())
}

/// Encodes a domain string into a fixed 80-byte seed.
pub fn encode_domain(domain: &str, rng: &mut impl RngSource) -> Result<[u8; FIELD_SEED_BYTES]> {
    validate_field(domain)?;
    let t = tables();
    let mut seed = [0u8; FIELD_SEED_BYTES];
    rng.fill_bytes(&mut seed[8..])?;

    let tag = if let Some(idx) = t.domains.lookup(domain) {
        encode_idx(&t.domains.cdf_hi, idx, rng)?
    } else {
        let aux: &mut [u8; AUX_LEN] = (&mut seed[8..]).try_into().unwrap();
        encode_oov_ascii(domain, aux, rng)?;
        encode_idx(&t.domains.cdf_hi, t.domain_oov_idx(), rng)?
    };
    seed[0..8].copy_from_slice(&tag.to_le_bytes());
    Ok(seed)
}

/// Decodes any 80-byte seed into a valid domain string (total function).
pub fn decode_domain(seed: &[u8; FIELD_SEED_BYTES]) -> String {
    let t = tables();
    let tag = u64::from_le_bytes(seed[0..8].try_into().unwrap());
    let idx = decode_idx(&t.domains.cdf_hi, tag);
    if idx == t.domain_oov_idx() {
        let aux: &[u8; AUX_LEN] = seed[8..].try_into().unwrap();
        decode_oov_ascii(aux)
    } else {
        t.domains.items[idx].clone()
    }
}

/// Encodes a password string into a fixed 80-byte seed.
pub fn encode_password(password: &str, rng: &mut impl RngSource) -> Result<[u8; FIELD_SEED_BYTES]> {
    validate_field(password)?;
    let t = tables();
    let mut seed = [0u8; FIELD_SEED_BYTES];
    rng.fill_bytes(&mut seed[8..])?;

    let tag = if let Some(idx) = t.passwords.lookup(password) {
        encode_idx(&t.passwords.cdf_hi, idx, rng)?
    } else if is_random_style_password(password) {
        let bytes = password.as_bytes();
        seed[8] = sample_u8_with_mod((bytes.len() - 12) as u8, 13, rng)?;
        for (j, &ch) in bytes.iter().enumerate() {
            seed[9 + j] = sample_u8_with_mod(ch - 0x21, 94, rng)?;
        }
        encode_idx(&t.passwords.cdf_hi, t.password_random_idx(), rng)?
    } else {
        let aux: &mut [u8; AUX_LEN] = (&mut seed[8..]).try_into().unwrap();
        encode_oov_ascii(password, aux, rng)?;
        encode_idx(&t.passwords.cdf_hi, t.password_oov_idx(), rng)?
    };
    seed[0..8].copy_from_slice(&tag.to_le_bytes());
    Ok(seed)
}

/// Decodes any 80-byte seed into a valid password string (total function).
pub fn decode_password(seed: &[u8; FIELD_SEED_BYTES]) -> String {
    let t = tables();
    let tag = u64::from_le_bytes(seed[0..8].try_into().unwrap());
    let idx = decode_idx(&t.passwords.cdf_hi, tag);
    if idx == t.password_random_idx() {
        let aux = &seed[8..];
        let len = 12 + (aux[0] % 13) as usize;
        let mut out = Vec::with_capacity(len);
        for &b in &aux[1..=len] {
            out.push(0x21 + (b % 94));
        }
        String::from_utf8(out).expect("non-space printable ASCII is valid UTF-8")
    } else if idx == t.password_oov_idx() {
        let aux: &[u8; AUX_LEN] = seed[8..].try_into().unwrap();
        decode_oov_ascii(aux)
    } else {
        t.passwords.items[idx].clone()
    }
}

/// Splits an optional trailing 2-digit ASCII suffix from `s`.
fn split_trailing_two_digits(s: &str) -> Option<(&str, u8)> {
    let bytes = s.as_bytes();
    if bytes.len() < 2 {
        return None;
    }
    let d1 = bytes[bytes.len() - 2];
    let d0 = bytes[bytes.len() - 1];
    if d1.is_ascii_digit() && d0.is_ascii_digit() {
        let val = (d1 - b'0') * 10 + (d0 - b'0');
        Some((&s[..bytes.len() - 2], val))
    } else {
        None
    }
}

/// Encodes a username string into a fixed 80-byte seed across modes 0..=3.
pub fn encode_username(username: &str, rng: &mut impl RngSource) -> Result<[u8; FIELD_SEED_BYTES]> {
    validate_field(username)?;
    let t = tables();
    let mut seed = [0u8; FIELD_SEED_BYTES];
    rng.fill_bytes(&mut seed[8..])?;

    if let Some((local, edom)) = username.split_once('@')
        && let Some(edom_idx) = t.email_domains.lookup(edom)
    {
        let mut candidates: [Option<(&str, Option<u8>)>; 2] = [None, None];
        let mut n_cand = 0;
        if let Some((base, digits)) = split_trailing_two_digits(local) {
            candidates[n_cand] = Some((base, Some(digits)));
            n_cand += 1;
        }
        candidates[n_cand] = Some((local, None));
        n_cand += 1;

        // Try mode 0: first_name + sep + last_name + optional_2digits + "@" + email_domain
        for &(base, opt_digits) in candidates[..n_cand].iter().flatten() {
            if let Some((f_idx, l_idx, sep_code)) = match_first_last(base, t) {
                let tag = encode_idx(&t.username_mode_cdf, 0, rng)?;
                let f_tag = encode_idx(&t.first_names.cdf_hi, f_idx, rng)?;
                let l_tag = encode_idx(&t.last_names.cdf_hi, l_idx, rng)?;
                let e_tag = encode_idx(&t.email_domains.cdf_hi, edom_idx, rng)?;

                seed[0..8].copy_from_slice(&tag.to_le_bytes());
                seed[8..16].copy_from_slice(&f_tag.to_le_bytes());
                seed[16..24].copy_from_slice(&l_tag.to_le_bytes());
                seed[24..32].copy_from_slice(&e_tag.to_le_bytes());
                seed[32] = sample_u8_with_mod(sep_code, 3, rng)?;
                match opt_digits {
                    Some(d) => {
                        seed[33] = sample_u8_with_mod(1, 2, rng)?;
                        seed[34] = sample_u8_with_mod(d, 100, rng)?;
                    }
                    None => {
                        seed[33] = sample_u8_with_mod(0, 2, rng)?;
                    }
                }
                if decode_username(&seed) == username {
                    return Ok(seed);
                }
                rng.fill_bytes(&mut seed[8..])?;
            }
        }

        // Try mode 1: handle + optional_2digits + "@" + email_domain
        for &(base, opt_digits) in candidates[..n_cand].iter().flatten() {
            if let Some(h_idx) = t.handles.lookup(base) {
                let tag = encode_idx(&t.username_mode_cdf, 1, rng)?;
                let h_tag = encode_idx(&t.handles.cdf_hi, h_idx, rng)?;
                let e_tag = encode_idx(&t.email_domains.cdf_hi, edom_idx, rng)?;

                seed[0..8].copy_from_slice(&tag.to_le_bytes());
                seed[8..16].copy_from_slice(&h_tag.to_le_bytes());
                seed[16..24].copy_from_slice(&e_tag.to_le_bytes());
                match opt_digits {
                    Some(d) => {
                        seed[24] = sample_u8_with_mod(1, 2, rng)?;
                        seed[25] = sample_u8_with_mod(d, 100, rng)?;
                    }
                    None => {
                        seed[24] = sample_u8_with_mod(0, 2, rng)?;
                    }
                }
                if decode_username(&seed) == username {
                    return Ok(seed);
                }
                rng.fill_bytes(&mut seed[8..])?;
            }
        }
    } else if !username.contains('@') {
        let mut candidates: [Option<(&str, Option<u8>)>; 2] = [None, None];
        let mut n_cand = 0;
        if let Some((base, digits)) = split_trailing_two_digits(username) {
            candidates[n_cand] = Some((base, Some(digits)));
            n_cand += 1;
        }
        candidates[n_cand] = Some((username, None));
        n_cand += 1;

        // Try mode 2: handle + optional_2digits
        for &(base, opt_digits) in candidates[..n_cand].iter().flatten() {
            if let Some(h_idx) = t.handles.lookup(base) {
                let tag = encode_idx(&t.username_mode_cdf, 2, rng)?;
                let h_tag = encode_idx(&t.handles.cdf_hi, h_idx, rng)?;

                seed[0..8].copy_from_slice(&tag.to_le_bytes());
                seed[8..16].copy_from_slice(&h_tag.to_le_bytes());
                match opt_digits {
                    Some(d) => {
                        seed[16] = sample_u8_with_mod(1, 2, rng)?;
                        seed[17] = sample_u8_with_mod(d, 100, rng)?;
                    }
                    None => {
                        seed[16] = sample_u8_with_mod(0, 2, rng)?;
                    }
                }
                if decode_username(&seed) == username {
                    return Ok(seed);
                }
                rng.fill_bytes(&mut seed[8..])?;
            }
        }
    }

    // Fallback mode 3: OOV printable ASCII
    let aux: &mut [u8; AUX_LEN] = (&mut seed[8..]).try_into().unwrap();
    encode_oov_ascii(username, aux, rng)?;
    let tag = encode_idx(&t.username_mode_cdf, 3, rng)?;
    seed[0..8].copy_from_slice(&tag.to_le_bytes());
    debug_assert_eq!(decode_username(&seed), username);
    Ok(seed)
}

fn match_first_last(base: &str, t: &tables::DteTables) -> Option<(usize, usize, u8)> {
    if let Some((f, l)) = base.split_once('.')
        && let (Some(fi), Some(li)) = (t.first_names.lookup(f), t.last_names.lookup(l))
    {
        return Some((fi, li, 0));
    }
    if let Some((f, l)) = base.split_once('_')
        && let (Some(fi), Some(li)) = (t.first_names.lookup(f), t.last_names.lookup(l))
    {
        return Some((fi, li, 1));
    }
    for split in 1..base.len() {
        let (f, l) = base.split_at(split);
        if let (Some(fi), Some(li)) = (t.first_names.lookup(f), t.last_names.lookup(l)) {
            return Some((fi, li, 2));
        }
    }
    None
}

/// Decodes any 80-byte seed into a valid username string (total function).
pub fn decode_username(seed: &[u8; FIELD_SEED_BYTES]) -> String {
    let t = tables();
    let tag = u64::from_le_bytes(seed[0..8].try_into().unwrap());
    let mode = decode_idx(&t.username_mode_cdf, tag);
    let aux = &seed[8..];

    match mode {
        0 => {
            let f_idx = decode_idx(
                &t.first_names.cdf_hi,
                u64::from_le_bytes(aux[0..8].try_into().unwrap()),
            );
            let l_idx = decode_idx(
                &t.last_names.cdf_hi,
                u64::from_le_bytes(aux[8..16].try_into().unwrap()),
            );
            let e_idx = decode_idx(
                &t.email_domains.cdf_hi,
                u64::from_le_bytes(aux[16..24].try_into().unwrap()),
            );
            let sep = match aux[24] % 3 {
                0 => ".",
                1 => "_",
                _ => "",
            };
            let first = &t.first_names.items[f_idx];
            let last = &t.last_names.items[l_idx];
            let edom = &t.email_domains.items[e_idx];
            if (aux[25] & 1) == 1 {
                let d = aux[26] % 100;
                format!("{first}{sep}{last}{d:02}@{edom}")
            } else {
                format!("{first}{sep}{last}@{edom}")
            }
        }
        1 => {
            let h_idx = decode_idx(
                &t.handles.cdf_hi,
                u64::from_le_bytes(aux[0..8].try_into().unwrap()),
            );
            let e_idx = decode_idx(
                &t.email_domains.cdf_hi,
                u64::from_le_bytes(aux[8..16].try_into().unwrap()),
            );
            let handle = &t.handles.items[h_idx];
            let edom = &t.email_domains.items[e_idx];
            if (aux[16] & 1) == 1 {
                let d = aux[17] % 100;
                format!("{handle}{d:02}@{edom}")
            } else {
                format!("{handle}@{edom}")
            }
        }
        2 => {
            let h_idx = decode_idx(
                &t.handles.cdf_hi,
                u64::from_le_bytes(aux[0..8].try_into().unwrap()),
            );
            let handle = &t.handles.items[h_idx];
            if (aux[8] & 1) == 1 {
                let d = aux[9] % 100;
                format!("{handle}{d:02}")
            } else {
                handle.clone()
            }
        }
        _ => {
            let aux_arr: &[u8; AUX_LEN] = aux.try_into().unwrap();
            decode_oov_ascii(aux_arr)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tables::SeededRng;

    #[test]
    fn field_validation_rejects_invalid_inputs() {
        assert!(validate_field("").is_err());
        assert!(validate_field(&"a".repeat(65)).is_err());
        assert!(validate_field("bad\nnewline").is_err());
        assert!(validate_field("non-ascii-\u{00e9}").is_err());
        assert!(validate_field("a").is_ok());
        assert!(validate_field(&"~".repeat(64)).is_ok());
    }

    #[test]
    fn domain_dte_roundtrips_in_vocab_and_oov() {
        let mut rng = SeededRng::from_seed(1001);
        let t = tables();
        let samples = [
            t.domains.items[0].as_str(),
            t.domains.items[t.domain_oov_idx() - 1].as_str(),
            "internal.corp.example.local",
            "x",
            "a-very-long-out-of-vocabulary-domain-name-exactly-64-bytes-long!",
        ];
        for s in samples {
            let seed = encode_domain(s, &mut rng).unwrap();
            assert_eq!(decode_domain(&seed), s);
        }
    }

    #[test]
    fn password_dte_roundtrips_vocab_random_and_oov() {
        let mut rng = SeededRng::from_seed(1002);
        let t = tables();
        let samples = [
            t.passwords.items[0].as_str(),
            t.passwords.items[t.password_random_idx() - 1].as_str(),
            "Kx9!mQ2#vL7$pR4@",
            "short",
            "pass phrase with spaces 123",
            "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ!@",
        ];
        for s in samples {
            let seed = encode_password(s, &mut rng).unwrap();
            assert_eq!(decode_password(&seed), s);
        }
    }

    #[test]
    fn username_dte_roundtrips_all_modes() {
        let mut rng = SeededRng::from_seed(1003);
        let t = tables();
        let f = &t.first_names.items[0];
        let l = &t.last_names.items[0];
        let h = &t.handles.items[0];
        let e = &t.email_domains.items[0];

        let samples = [
            format!("{f}.{l}@{e}"),
            format!("{f}_{l}07@{e}"),
            format!("{f}{l}99@{e}"),
            format!("{h}@{e}"),
            format!("{h}42@{e}"),
            h.clone(),
            format!("{h}00"),
            "custom.user+tag@nonstandard.org".to_owned(),
            "u".to_owned(),
        ];

        for s in &samples {
            let seed = encode_username(s, &mut rng).unwrap();
            assert_eq!(decode_username(&seed), *s);
        }

        // Verify structured modes actually select modes 0, 1, 2 rather than falling back to OOV.
        let s0 = encode_username(&samples[0], &mut rng).unwrap();
        assert_eq!(
            decode_idx(&t.username_mode_cdf, u64::from_le_bytes(s0[0..8].try_into().unwrap())),
            0
        );
        let s1 = encode_username(&samples[3], &mut rng).unwrap();
        assert_eq!(
            decode_idx(&t.username_mode_cdf, u64::from_le_bytes(s1[0..8].try_into().unwrap())),
            1
        );
        let s2 = encode_username(&samples[5], &mut rng).unwrap();
        assert_eq!(
            decode_idx(&t.username_mode_cdf, u64::from_le_bytes(s2[0..8].try_into().unwrap())),
            2
        );
        let s3 = encode_username(&samples[7], &mut rng).unwrap();
        assert_eq!(
            decode_idx(&t.username_mode_cdf, u64::from_le_bytes(s3[0..8].try_into().unwrap())),
            3
        );
    }
}
