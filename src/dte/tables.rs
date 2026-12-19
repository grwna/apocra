//! Exact-integer quantized CDF tables and uniform RNG helpers for Honey Encryption DTEs.
//!
//! All CDF boundaries are `u64` inclusive upper bounds partitioning `[0, u64::MAX]`
//! with zero gaps, zero overlaps, and no floating-point arithmetic at runtime.

use crate::{Error, Result};
use std::collections::HashMap;
use std::sync::OnceLock;

const RAW_TABLES: &[u8] = include_bytes!("../../assets/dte_tables.bin");
const MAGIC: &[u8; 8] = b"LKDTE001";

/// Source of uniform random bytes for DTE encoding.
pub trait RngSource {
    fn fill_bytes(&mut self, dest: &mut [u8]) -> Result<()>;

    fn next_u64(&mut self) -> Result<u64> {
        let mut buf = [0u8; 8];
        self.fill_bytes(&mut buf)?;
        Ok(u64::from_le_bytes(buf))
    }

    fn next_u8(&mut self) -> Result<u8> {
        let mut buf = [0u8; 1];
        self.fill_bytes(&mut buf)?;
        Ok(buf[0])
    }
}

/// Cryptographically secure OS randomness via `getrandom`.
#[derive(Default, Clone, Copy, Debug)]
pub struct OsRng;

impl RngSource for OsRng {
    fn fill_bytes(&mut self, dest: &mut [u8]) -> Result<()> {
        getrandom::fill(dest).map_err(|_| Error::Crypto("no OS randomness"))
    }
}

/// Deterministic Xoshiro256++ PRNG seeded via SplitMix64 for reproducible tests and benchmarks.
#[derive(Clone, Debug)]
pub struct SeededRng {
    state: [u64; 4],
}

impl SeededRng {
    pub fn from_seed(seed: u64) -> Self {
        let mut z = seed;
        let mut state = [0u64; 4];
        for slot in &mut state {
            z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut x = z;
            x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            *slot = x ^ (x >> 31);
        }
        Self { state }
    }

    fn step(&mut self) -> u64 {
        let result = self.state[0]
            .wrapping_add(self.state[3])
            .rotate_left(23)
            .wrapping_add(self.state[0]);
        let t = self.state[1] << 17;

        self.state[2] ^= self.state[0];
        self.state[3] ^= self.state[1];
        self.state[1] ^= self.state[2];
        self.state[0] ^= self.state[3];

        self.state[2] ^= t;
        self.state[3] = self.state[3].rotate_left(45);
        result
    }
}

impl RngSource for SeededRng {
    fn fill_bytes(&mut self, dest: &mut [u8]) -> Result<()> {
        let (chunks, rem) = dest.as_chunks_mut::<8>();
        for chunk in chunks {
            *chunk = self.step().to_le_bytes();
        }
        if !rem.is_empty() {
            let bytes = self.step().to_le_bytes();
            rem.copy_from_slice(&bytes[..rem.len()]);
        }
        Ok(())
    }

    fn next_u64(&mut self) -> Result<u64> {
        Ok(self.step())
    }
}

/// Quantized string vocabulary table with exact-integer CDF upper bounds.
#[derive(Debug)]
pub struct StringCdfTable {
    pub cdf_hi: Vec<u64>,
    pub items: Vec<String>,
    index: HashMap<String, usize>,
}

impl StringCdfTable {
    pub fn lookup(&self, key: &str) -> Option<usize> {
        self.index.get(key).copied()
    }
}

/// All quantized CDF tables embedded in `assets/dte_tables.bin`.
#[derive(Debug)]
pub struct DteTables {
    pub domains: StringCdfTable,
    pub passwords: StringCdfTable,
    pub first_names: StringCdfTable,
    pub last_names: StringCdfTable,
    pub handles: StringCdfTable,
    pub email_domains: StringCdfTable,
    pub username_mode_cdf: [u64; 4],
    pub vault_count_cdf: [u64; 33],
}

impl DteTables {
    /// Sentinel index for out-of-vocabulary domains.
    pub fn domain_oov_idx(&self) -> usize {
        self.domains.cdf_hi.len() - 1
    }

    /// Sentinel index for random-generator-style passwords (12..=24 non-space printable ASCII).
    pub fn password_random_idx(&self) -> usize {
        self.passwords.cdf_hi.len() - 2
    }

    /// Sentinel index for general out-of-vocabulary passwords.
    pub fn password_oov_idx(&self) -> usize {
        self.passwords.cdf_hi.len() - 1
    }
}

static TABLES: OnceLock<DteTables> = OnceLock::new();

/// Returns the lazily parsed and validated global DTE tables.
pub fn tables() -> &'static DteTables {
    TABLES.get_or_init(|| parse_tables(RAW_TABLES))
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn read_bytes(&mut self, n: usize) -> &'a [u8] {
        let end = self.pos.checked_add(n).expect("dte_tables.bin truncated");
        assert!(end <= self.buf.len(), "dte_tables.bin truncated");
        let slice = &self.buf[self.pos..end];
        self.pos = end;
        slice
    }

    fn read_u16(&mut self) -> u16 {
        u16::from_le_bytes(self.read_bytes(2).try_into().unwrap())
    }

    fn read_u32(&mut self) -> u32 {
        u32::from_le_bytes(self.read_bytes(4).try_into().unwrap())
    }

    fn read_u64(&mut self) -> u64 {
        u64::from_le_bytes(self.read_bytes(8).try_into().unwrap())
    }

    fn read_string_table(&mut self, name: &str) -> StringCdfTable {
        let count = self.read_u32() as usize;
        assert!(count > 0, "{name}: empty CDF table");
        let mut cdf_hi = Vec::with_capacity(count);
        let mut items = Vec::with_capacity(count);
        let mut index = HashMap::with_capacity(count);

        for i in 0..count {
            let hi = self.read_u64();
            let len = self.read_u16() as usize;
            let raw = self.read_bytes(len);
            let s = std::str::from_utf8(raw)
                .expect("dte_tables.bin contains non-UTF-8 entry")
                .to_owned();
            cdf_hi.push(hi);
            if !s.is_empty() {
                index.entry(s.clone()).or_insert(i);
            }
            items.push(s);
        }

        assert_valid_cdf(name, &cdf_hi);
        StringCdfTable {
            cdf_hi,
            items,
            index,
        }
    }

    fn read_fixed_cdf<const N: usize>(&mut self, name: &str) -> [u64; N] {
        let count = self.read_u32() as usize;
        assert_eq!(count, N, "{name}: unexpected CDF length");
        let mut out = [0u64; N];
        for slot in &mut out {
            *slot = self.read_u64();
        }
        assert_valid_cdf(name, &out);
        out
    }
}

fn assert_valid_cdf(name: &str, cdf_hi: &[u64]) {
    assert!(!cdf_hi.is_empty(), "{name}: empty CDF");
    for w in cdf_hi.windows(2) {
        assert!(
            w[1] > w[0],
            "{name}: CDF must be strictly monotonic ({} >= {})",
            w[0],
            w[1]
        );
    }
    assert_eq!(
        *cdf_hi.last().unwrap(),
        u64::MAX,
        "{name}: CDF must end at u64::MAX"
    );
}

fn parse_tables(raw: &[u8]) -> DteTables {
    let mut r = Reader::new(raw);
    assert_eq!(r.read_bytes(8), MAGIC, "dte_tables.bin bad magic");

    let domains = r.read_string_table("domains");
    let passwords = r.read_string_table("passwords");
    let first_names = r.read_string_table("first_names");
    let last_names = r.read_string_table("last_names");
    let handles = r.read_string_table("handles");
    let email_domains = r.read_string_table("email_domains");
    let username_mode_cdf = r.read_fixed_cdf::<4>("username_mode_cdf");
    let vault_count_cdf = r.read_fixed_cdf::<33>("vault_count_cdf");

    assert_eq!(
        r.pos,
        raw.len(),
        "dte_tables.bin has unexpected trailing bytes"
    );
    assert!(
        domains.items.len() >= 2 && domains.items.last().unwrap().is_empty(),
        "domains table must end with OOV sentinel"
    );
    assert!(
        passwords.items.len() >= 3
            && passwords.items[passwords.items.len() - 2].is_empty()
            && passwords.items[passwords.items.len() - 1].is_empty(),
        "passwords table must end with random and OOV sentinels"
    );

    DteTables {
        domains,
        passwords,
        first_names,
        last_names,
        handles,
        email_domains,
        username_mode_cdf,
        vault_count_cdf,
    }
}

/// Decodes a `u64` seed value into its exact CDF bin index.
pub fn decode_idx(cdf_hi: &[u64], x: u64) -> usize {
    cdf_hi.partition_point(|&hi| hi < x)
}

/// Samples a `u64` uniformly at random from the inclusive interval `[lo, hi]` for `idx`
/// using exact `u128` width arithmetic and rejection sampling (zero modulo bias, zero overflow).
pub fn encode_idx(cdf_hi: &[u64], idx: usize, rng: &mut impl RngSource) -> Result<u64> {
    let lo: u64 = if idx == 0 {
        0
    } else {
        cdf_hi[idx - 1]
            .checked_add(1)
            .expect("cdf_hi must be strictly monotonic")
    };
    let hi: u64 = cdf_hi[idx];
    debug_assert!(lo <= hi);

    let width: u128 = (hi as u128) - (lo as u128) + 1;
    if width == 1 {
        return Ok(lo);
    }
    if width == (1u128 << 64) {
        return rng.next_u64();
    }

    let space: u128 = 1u128 << 64;
    let limit: u128 = space - (space % width);
    loop {
        let r = rng.next_u64()? as u128;
        if r < limit {
            return Ok(lo + (r % width) as u64);
        }
    }
}

/// Samples a byte uniformly in the inclusive range `[lo, hi]` using rejection sampling.
pub fn sample_u8_in_range(lo: u8, hi: u8, rng: &mut impl RngSource) -> Result<u8> {
    debug_assert!(lo <= hi);
    let width = (hi as u16) - (lo as u16) + 1;
    if width == 1 {
        return Ok(lo);
    }
    if width == 256 {
        return rng.next_u8();
    }
    let limit = 256u16 - (256u16 % width);
    loop {
        let r = rng.next_u8()? as u16;
        if r < limit {
            return Ok(lo + (r % width) as u8);
        }
    }
}

/// Samples a byte uniformly among all `b in 0..=255` satisfying `b % modulus == rem`.
pub fn sample_u8_with_mod(rem: u8, modulus: u8, rng: &mut impl RngSource) -> Result<u8> {
    debug_assert!(modulus > 0 && rem < modulus);
    let k_max = (255u8 - rem) / modulus;
    let k = sample_u8_in_range(0, k_max, rng)?;
    Ok(rem + k * modulus)
}

/// Samples a byte uniformly among all `b in 0..bound` satisfying `b % modulus == rem`.
pub fn sample_u8_lt_with_mod(
    bound: u8,
    rem: u8,
    modulus: u8,
    rng: &mut impl RngSource,
) -> Result<u8> {
    debug_assert!(bound > 0 && modulus > 0 && rem < modulus && rem < bound);
    let k_max = ((bound - 1) - rem) / modulus;
    let k = sample_u8_in_range(0, k_max, rng)?;
    Ok(rem + k * modulus)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verify_partition(cdf_hi: &[u64]) {
        assert!(!cdf_hi.is_empty());
        assert_eq!(decode_idx(cdf_hi, 0), 0);
        assert_eq!(decode_idx(cdf_hi, u64::MAX), cdf_hi.len() - 1);

        let mut prev_hi: Option<u64> = None;
        for (i, &hi) in cdf_hi.iter().enumerate() {
            let lo = match prev_hi {
                None => 0,
                Some(p) => {
                    assert!(hi > p, "not strictly monotonic at {i}");
                    p + 1
                }
            };
            assert_eq!(decode_idx(cdf_hi, lo), i);
            assert_eq!(decode_idx(cdf_hi, hi), i);
            let mid = lo + (hi - lo) / 2;
            assert_eq!(decode_idx(cdf_hi, mid), i);
            prev_hi = Some(hi);
        }
        assert_eq!(prev_hi, Some(u64::MAX));
    }

    #[test]
    fn all_embedded_cdfs_are_exact_partitions() {
        let t = tables();
        assert_eq!(t.domains.items.len(), 8000);
        assert_eq!(t.passwords.items.len(), 16386);
        assert_eq!(t.first_names.items.len(), 128);
        assert_eq!(t.last_names.items.len(), 128);
        assert_eq!(t.handles.items.len(), 128);
        assert_eq!(t.email_domains.items.len(), 16);
        assert_eq!(t.username_mode_cdf.len(), 4);
        assert_eq!(t.vault_count_cdf.len(), 33);

        verify_partition(&t.domains.cdf_hi);
        verify_partition(&t.passwords.cdf_hi);
        verify_partition(&t.first_names.cdf_hi);
        verify_partition(&t.last_names.cdf_hi);
        verify_partition(&t.handles.cdf_hi);
        verify_partition(&t.email_domains.cdf_hi);
        verify_partition(&t.username_mode_cdf);
        verify_partition(&t.vault_count_cdf);
    }

    #[test]
    fn encode_decode_idx_roundtrips_all_bins() {
        let t = tables();
        let mut rng = SeededRng::from_seed(0xdead_beef_cafe_babe);

        for cdf in [
            t.username_mode_cdf.as_slice(),
            t.vault_count_cdf.as_slice(),
            t.email_domains.cdf_hi.as_slice(),
            t.first_names.cdf_hi.as_slice(),
        ] {
            for idx in 0..cdf.len() {
                for _ in 0..8 {
                    let x = encode_idx(cdf, idx, &mut rng).unwrap();
                    assert_eq!(decode_idx(cdf, x), idx);
                }
            }
        }

        // Edge case: single-bin CDF covering the full 2^64 space.
        let full = [u64::MAX];
        for _ in 0..16 {
            let x = encode_idx(&full, 0, &mut rng).unwrap();
            assert_eq!(decode_idx(&full, x), 0);
        }

        // Edge case: width-1 bins at 0 and u64::MAX.
        let tight = [0u64, u64::MAX - 1, u64::MAX];
        assert_eq!(encode_idx(&tight, 0, &mut rng).unwrap(), 0);
        assert_eq!(encode_idx(&tight, 2, &mut rng).unwrap(), u64::MAX);
        for _ in 0..16 {
            let x = encode_idx(&tight, 1, &mut rng).unwrap();
            assert_eq!(decode_idx(&tight, x), 1);
        }
    }

    #[test]
    fn byte_sampling_helpers_match_congruence_and_bounds() {
        let mut rng = SeededRng::from_seed(42);
        for modulus in [2u8, 3, 13, 64, 94, 95, 100] {
            for rem in 0..modulus {
                let b = sample_u8_with_mod(rem, modulus, &mut rng).unwrap();
                assert_eq!(b % modulus, rem);
            }
        }
        for p in 1u8..=3 {
            for rem in 0..p {
                for _ in 0..32 {
                    let b = sample_u8_lt_with_mod(205, rem, p, &mut rng).unwrap();
                    assert!(b < 205);
                    assert_eq!(b % p, rem);
                }
            }
        }
    }
}
