//! Evaluation CLI for generating labeled real (held-out) and decoy password vaults
//! under either the Entry-Level DTE or the Vault-Level DTE.
//!
//! Usage:
//!   honey_eval generate --dte <entry|vault> --domains <path> --passwords <path> \
//!       --count <N> --seed <u64> --out <json_path> [--kdf <fast|default|none>]

use latchkey::crypto::{self, KEY_LEN, KdfParams, NONCE_LEN, SALT_LEN};
use latchkey::dte::entry::{self, ENTRY_SEED_BYTES};
use latchkey::dte::tables::{RngSource, SeededRng, decode_idx, tables};
use latchkey::dte::vault::{self, VAULT_SEED_BYTES};
use latchkey::dte::{MAX_SLOTS, PlainEntry, PlainVault, validate_field};
use latchkey::SecretBuf;
use std::env;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DteKind {
    Entry,
    Vault,
}

impl DteKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Entry => "entry",
            Self::Vault => "vault",
        }
    }

    fn seed_bytes(self) -> usize {
        match self {
            Self::Entry => ENTRY_SEED_BYTES,
            Self::Vault => VAULT_SEED_BYTES,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KdfMode {
    Fast,
    Default,
    None,
}

impl KdfMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Default => "default",
            Self::None => "none",
        }
    }
}

struct GenerateConfig {
    dte: DteKind,
    domains_path: PathBuf,
    passwords_path: PathBuf,
    count: usize,
    seed: u64,
    out_path: PathBuf,
    kdf: KdfMode,
}

struct WeightedPool {
    items: Vec<String>,
    cum_weights: Vec<f64>,
    total_weight: f64,
}

impl WeightedPool {
    fn from_weighted(entries: Vec<(String, f64)>) -> Result<Self, String> {
        if entries.is_empty() {
            return Err("weighted pool is empty after filtering".to_owned());
        }
        let mut items = Vec::with_capacity(entries.len());
        let mut cum_weights = Vec::with_capacity(entries.len());
        let mut total = 0.0f64;
        for (item, w) in entries {
            if w > 0.0 && w.is_finite() {
                total += w;
                items.push(item);
                cum_weights.push(total);
            }
        }
        if items.is_empty() || total <= 0.0 {
            return Err("weighted pool has no positive weights".to_owned());
        }
        Ok(Self {
            items,
            cum_weights,
            total_weight: total,
        })
    }

    fn sample<'a>(&'a self, rng: &mut SeededRng) -> &'a str {
        let u = next_f64(rng) * self.total_weight;
        let idx = self
            .cum_weights
            .partition_point(|&cw| cw < u)
            .min(self.items.len() - 1);
        &self.items[idx]
    }
}

struct LabeledVault {
    id: usize,
    label: u8,
    vault: PlainVault,
}

const FAST_KDF: KdfParams = KdfParams {
    m_kib: 8 * 1024,
    t: 1,
    p: 1,
};

// Realistic name, handle, and email-domain pools for held-out persona synthesis.
// Includes both common providers and out-of-vocabulary corporate/regional domains.
const SYNTH_FIRST_NAMES: &[&str] = &[
    "alex", "sam", "jordan", "taylor", "morgan", "casey", "riley", "jamie", "chris", "pat",
    "david", "sarah", "michael", "emily", "james", "emma", "daniel", "olivia", "matthew", "sophia",
    "ryan", "hannah", "kevin", "rachel", "jason", "lauren", "brian", "megan", "eric", "ashley",
    "justin", "nicole", "brandon", "amanda", "nathan", "jessica", "tyler", "stephanie", "adam",
    "rebecca", "dylan", "natalie", "ethan", "chloe", "lucas", "grace", "noah", "zoe", "liam",
    "maya", "aaron", "claire", "benjamin", "elena", "owen", "nora", "caleb", "iris", "felix",
    "nadia", "omar", "priya", "kenji", "sofia",
];

const SYNTH_LAST_NAMES: &[&str] = &[
    "smith", "johnson", "williams", "brown", "jones", "garcia", "miller", "davis", "rodriguez",
    "martinez", "hernandez", "lopez", "gonzalez", "wilson", "anderson", "thomas", "taylor",
    "moore", "jackson", "martin", "lee", "perez", "thompson", "white", "harris", "sanchez",
    "clark", "ramirez", "lewis", "robinson", "walker", "young", "allen", "king", "wright", "scott",
    "torres", "nguyen", "hill", "flores", "green", "adams", "nelson", "baker", "hall", "rivera",
    "campbell", "mitchell", "carter", "roberts", "kim", "patel", "chen", "wang", "singh", "tanaka",
    "muller", "schmidt", "novak", "kovacs", "fischer", "weber", "rossi", "conti",
];

const SYNTH_HANDLES: &[&str] = &[
    "shadow", "phoenix", "cyber", "nova", "pixel", "delta", "echo", "falcon", "ghost", "hawk",
    "iron", "jade", "knight", "lunar", "matrix", "neon", "omega", "pulse", "quantum", "raven",
    "silver", "spark", "storm", "titan", "ultra", "vortex", "wolf", "zenith", "cobalt", "drift",
    "ember", "frost", "glacier", "horizon", "indigo", "kestrel", "lynx", "mirage", "nebula",
    "onyx", "prism", "quartz", "ridge", "sable", "tempo", "umbra", "vector", "zephyr", "atlas",
    "beacon", "cipher", "dune", "flint", "grove", "haven", "ivory", "juniper", "kite", "lumen",
    "mesa", "north", "orbit", "pine", "quest",
];

const SYNTH_EMAIL_DOMAINS: &[&str] = &[
    "gmail.com",
    "outlook.com",
    "yahoo.com",
    "icloud.com",
    "hotmail.com",
    "proton.me",
    "protonmail.com",
    "live.com",
    "aol.com",
    "mail.com",
    "fastmail.com",
    "hey.com",
    "zoho.com",
    "gmx.com",
    "tutanota.com",
    "me.com",
    "workmail.io",
    "acme-corp.net",
    "alumni.edu",
    "posteo.de",
];

fn next_f64(rng: &mut SeededRng) -> f64 {
    let raw = rng.next_u64().expect("seeded rng never fails");
    // Top 53 bits give a uniform f64 in [0.0, 1.0).
    ((raw >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
}

fn next_usize(rng: &mut SeededRng, bound: usize) -> usize {
    debug_assert!(bound > 0);
    let bound_u64 = bound as u64;
    let limit = u64::MAX - (u64::MAX % bound_u64);
    loop {
        let r = rng.next_u64().expect("seeded rng never fails");
        if r < limit {
            return (r % bound_u64) as usize;
        }
    }
}

fn load_domains_pool(path: &Path) -> Result<WeightedPool, String> {
    let file = File::open(path)
        .map_err(|e| format!("failed to open domains file '{}': {e}", path.display()))?;
    let reader = BufReader::new(file);
    let mut weighted = Vec::new();
    let mut fallback_rank = 0usize;

    for line_res in reader.lines() {
        let line = line_res.map_err(|e| format!("error reading domains file: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((rank_str, dom_str)) = trimmed.split_once(',') else {
            continue;
        };
        let Ok(rank_val) = rank_str.trim().parse::<f64>() else {
            // Skip any header row.
            continue;
        };
        let domain = dom_str.trim();
        if validate_field(domain).is_err() {
            continue;
        }
        fallback_rank += 1;
        let rank = if rank_val >= 1.0 {
            rank_val
        } else {
            fallback_rank as f64
        };
        let weight = 1.0 / rank.powf(0.85);
        weighted.push((domain.to_owned(), weight));
    }

    WeightedPool::from_weighted(weighted)
}

fn load_passwords_pool(path: &Path) -> Result<WeightedPool, String> {
    let file = File::open(path)
        .map_err(|e| format!("failed to open passwords file '{}': {e}", path.display()))?;
    let reader = BufReader::new(file);
    let mut weighted = Vec::new();
    let mut rank = 0usize;

    for line_res in reader.lines() {
        let line = line_res.map_err(|e| format!("error reading passwords file: {e}"))?;
        let pw = line.trim_end_matches('\r');
        if validate_field(pw).is_err() {
            continue;
        }
        rank += 1;
        let weight = 1.0 / (rank as f64).powf(0.85);
        weighted.push((pw.to_owned(), weight));
    }

    WeightedPool::from_weighted(weighted)
}

fn generate_realistic_username(rng: &mut SeededRng) -> String {
    let u = next_f64(rng);
    // Email domain selection favors major providers while retaining tail diversity.
    let edom = if next_f64(rng) < 0.72 {
        SYNTH_EMAIL_DOMAINS[next_usize(rng, 6)]
    } else {
        SYNTH_EMAIL_DOMAINS[next_usize(rng, SYNTH_EMAIL_DOMAINS.len())]
    };

    if u < 0.45 {
        let first = SYNTH_FIRST_NAMES[next_usize(rng, SYNTH_FIRST_NAMES.len())];
        let last = SYNTH_LAST_NAMES[next_usize(rng, SYNTH_LAST_NAMES.len())];
        let sep = match next_usize(rng, 3) {
            0 => ".",
            1 => "_",
            _ => "",
        };
        if next_f64(rng) < 0.40 {
            let digits = next_usize(rng, 100);
            format!("{first}{sep}{last}{digits:02}@{edom}")
        } else {
            format!("{first}{sep}{last}@{edom}")
        }
    } else if u < 0.78 {
        let handle = SYNTH_HANDLES[next_usize(rng, SYNTH_HANDLES.len())];
        if next_f64(rng) < 0.50 {
            let digits = next_usize(rng, 100);
            format!("{handle}{digits:02}@{edom}")
        } else {
            format!("{handle}@{edom}")
        }
    } else if u < 0.94 {
        let handle = SYNTH_HANDLES[next_usize(rng, SYNTH_HANDLES.len())];
        if next_f64(rng) < 0.50 {
            let digits = next_usize(rng, 100);
            format!("{handle}{digits:02}")
        } else {
            handle.to_owned()
        }
    } else {
        // Custom pattern (e.g., initial + last name + year).
        let first = SYNTH_FIRST_NAMES[next_usize(rng, SYNTH_FIRST_NAMES.len())];
        let last = SYNTH_LAST_NAMES[next_usize(rng, SYNTH_LAST_NAMES.len())];
        let yr = 1975 + next_usize(rng, 30);
        let init = &first[..1];
        format!("{init}{last}{yr}@{edom}")
    }
}

fn generate_random_password(rng: &mut SeededRng) -> String {
    let len = 12 + next_usize(rng, 13); // 12..=24
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        let ch = 0x21u8 + (next_usize(rng, 94) as u8);
        out.push(ch);
    }
    String::from_utf8(out).expect("non-space printable ASCII is valid UTF-8")
}

fn generate_real_vault(
    domains: &WeightedPool,
    passwords: &WeightedPool,
    rng: &mut SeededRng,
) -> PlainVault {
    let t = tables();
    let raw_count = decode_idx(
        &t.vault_count_cdf,
        rng.next_u64().expect("seeded rng never fails"),
    );
    let k = raw_count.clamp(1, MAX_SLOTS);

    // Persona count P in 1..=3 (40% 1, 40% 2, 20% 3).
    let p_draw = next_f64(rng);
    let persona_count = if p_draw < 0.40 {
        1
    } else if p_draw < 0.80 {
        2
    } else {
        3
    };
    let mut personas = Vec::with_capacity(persona_count);
    for _ in 0..persona_count {
        personas.push(generate_realistic_username(rng));
    }

    // Hygiene tier H: 0 = human-leaning (45%), 1 = mixed (35%), 2 = strong/random (20%).
    let h_draw = next_f64(rng);
    let hygiene = if h_draw < 0.45 {
        0usize
    } else if h_draw < 0.80 {
        1usize
    } else {
        2usize
    };

    let reuse_prob = match hygiene {
        0 => 0.25,
        1 => 0.12,
        _ => 0.03,
    };
    let human_pw_prob = match hygiene {
        0 => 0.85,
        1 => 0.50,
        _ => 0.15,
    };

    let mut entries: Vec<PlainEntry> = Vec::with_capacity(k);
    for j in 0..k {
        let domain = domains.sample(rng).to_owned();

        let username = if next_f64(rng) < 0.80 {
            personas[next_usize(rng, persona_count)].clone()
        } else {
            generate_realistic_username(rng)
        };

        let password = if j > 0 && next_f64(rng) < reuse_prob {
            entries[next_usize(rng, j)].password.clone()
        } else if next_f64(rng) < human_pw_prob {
            passwords.sample(rng).to_owned()
        } else {
            generate_random_password(rng)
        };

        entries.push(PlainEntry {
            domain,
            username,
            password,
        });
    }

    PlainVault { entries }
}

fn derive_eval_key(password: &[u8], salt: &[u8; SALT_LEN], mode: KdfMode) -> Result<SecretBuf, String> {
    match mode {
        KdfMode::Fast => crypto::derive_key(password, salt, FAST_KDF)
            .map_err(|e| format!("fast Argon2id failed: {e}")),
        KdfMode::Default => crypto::derive_key(password, salt, KdfParams::DEFAULT)
            .map_err(|e| format!("default Argon2id failed: {e}")),
        KdfMode::None => {
            // Fast deterministic key derivation using XChaCha20 keystream directly.
            let mut base_key_bytes = [0u8; KEY_LEN];
            for (i, &b) in password.iter().enumerate() {
                base_key_bytes[i % KEY_LEN] ^= b.wrapping_add((i as u8).wrapping_mul(31));
            }
            for (i, &s) in salt.iter().enumerate() {
                base_key_bytes[16 + i] ^= s;
            }
            let base_key = SecretBuf::from_slice(&base_key_bytes);
            let mut kdf_nonce = [0u8; NONCE_LEN];
            kdf_nonce[..SALT_LEN].copy_from_slice(salt);
            kdf_nonce[SALT_LEN..].copy_from_slice(b"LKEVAL01");

            let mut out = SecretBuf::zeroed(KEY_LEN);
            crypto::xchacha20_xor(&base_key, &kdf_nonce, out.as_mut_slice())
                .map_err(|e| format!("xchacha20 kdf failed: {e}"))?;
            Ok(out)
        }
    }
}

fn random_master_password(rng: &mut SeededRng) -> [u8; 16] {
    let mut pw = [0u8; 16];
    rng.fill_bytes(&mut pw).expect("seeded rng never fails");
    for b in &mut pw {
        *b = 0x21 + (*b % 94);
    }
    pw
}

fn encrypt_and_decoy(
    real_vault: &PlainVault,
    dte: DteKind,
    kdf: KdfMode,
    rng: &mut SeededRng,
) -> Result<PlainVault, String> {
    let mut salt = [0u8; SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    rng.fill_bytes(&mut salt).expect("seeded rng never fails");
    rng.fill_bytes(&mut nonce).expect("seeded rng never fails");

    let real_pw = random_master_password(rng);
    let mut wrong_pw = random_master_password(rng);
    while wrong_pw == real_pw {
        wrong_pw = random_master_password(rng);
    }

    let real_key = derive_eval_key(&real_pw, &salt, kdf)?;
    let wrong_key = derive_eval_key(&wrong_pw, &salt, kdf)?;

    match dte {
        DteKind::Entry => {
            let mut buf = entry::encode(real_vault, rng)
                .map_err(|e| format!("entry DTE encode failed: {e}"))?;

            // Encrypt in place with unauthenticated XChaCha20.
            crypto::xchacha20_xor(&real_key, &nonce, &mut buf)
                .map_err(|e| format!("encrypt failed: {e}"))?;

            // Verify exact roundtrip under the real master password.
            let mut real_dec = buf;
            crypto::xchacha20_xor(&real_key, &nonce, &mut real_dec)
                .map_err(|e| format!("real decrypt failed: {e}"))?;
            let decoded_real = entry::decode(&real_dec);
            assert_eq!(
                decoded_real, *real_vault,
                "Entry-Level DTE roundtrip mismatch under real master password"
            );

            // Decrypt the same ciphertext under the wrong master password to obtain the decoy vault.
            let mut decoy_dec = buf;
            crypto::xchacha20_xor(&wrong_key, &nonce, &mut decoy_dec)
                .map_err(|e| format!("decoy decrypt failed: {e}"))?;
            Ok(entry::decode(&decoy_dec))
        }
        DteKind::Vault => {
            let mut buf = vault::encode(real_vault, rng)
                .map_err(|e| format!("vault DTE encode failed: {e}"))?;

            // Encrypt in place with unauthenticated XChaCha20.
            crypto::xchacha20_xor(&real_key, &nonce, &mut buf)
                .map_err(|e| format!("encrypt failed: {e}"))?;

            // Verify exact roundtrip under the real master password.
            let mut real_dec = buf;
            crypto::xchacha20_xor(&real_key, &nonce, &mut real_dec)
                .map_err(|e| format!("real decrypt failed: {e}"))?;
            let decoded_real = vault::decode(&real_dec);
            assert_eq!(
                decoded_real, *real_vault,
                "Vault-Level DTE roundtrip mismatch under real master password"
            );

            // Decrypt the same ciphertext under the wrong master password to obtain the decoy vault.
            let mut decoy_dec = buf;
            crypto::xchacha20_xor(&wrong_key, &nonce, &mut decoy_dec)
                .map_err(|e| format!("decoy decrypt failed: {e}"))?;
            Ok(vault::decode(&decoy_dec))
        }
    }
}

fn write_json_str(w: &mut impl Write, s: &str) -> std::io::Result<()> {
    w.write_all(b"\"")?;
    for b in s.bytes() {
        match b {
            b'"' => w.write_all(b"\\\"")?,
            b'\\' => w.write_all(b"\\\\")?,
            0x08 => w.write_all(b"\\b")?,
            0x0c => w.write_all(b"\\f")?,
            b'\n' => w.write_all(b"\\n")?,
            b'\r' => w.write_all(b"\\r")?,
            b'\t' => w.write_all(b"\\t")?,
            c if c < 0x20 => write!(w, "\\u{:04x}", c)?,
            c => w.write_all(&[c])?,
        }
    }
    w.write_all(b"\"")
}

fn write_output_json(
    cfg: &GenerateConfig,
    vaults: &[LabeledVault],
) -> Result<(), String> {
    if let Some(parent) = cfg.out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create output directory '{}': {e}", parent.display()))?;
    }

    let file = File::create(&cfg.out_path)
        .map_err(|e| format!("failed to create output file '{}': {e}", cfg.out_path.display()))?;
    let mut w = BufWriter::new(file);

    let write_res: std::io::Result<()> = (|| {
        writeln!(w, "{{")?;
        writeln!(w, "  \"dte\": \"{}\",", cfg.dte.as_str())?;
        writeln!(w, "  \"seed\": {},", cfg.seed)?;
        writeln!(w, "  \"count_per_class\": {},", cfg.count)?;
        writeln!(w, "  \"seed_bytes\": {},", cfg.dte.seed_bytes())?;
        writeln!(w, "  \"kdf\": \"{}\",", cfg.kdf.as_str())?;
        writeln!(w, "  \"vaults\": [")?;

        for (v_idx, lv) in vaults.iter().enumerate() {
            writeln!(w, "    {{")?;
            writeln!(w, "      \"id\": {},", lv.id)?;
            writeln!(w, "      \"label\": {},", lv.label)?;
            writeln!(w, "      \"entries\": [")?;

            for (e_idx, entry) in lv.vault.entries.iter().enumerate() {
                w.write_all(b"        {\"domain\": ")?;
                write_json_str(&mut w, &entry.domain)?;
                w.write_all(b", \"username\": ")?;
                write_json_str(&mut w, &entry.username)?;
                w.write_all(b", \"password\": ")?;
                write_json_str(&mut w, &entry.password)?;
                if e_idx + 1 < lv.vault.entries.len() {
                    writeln!(w, "}},")?;
                } else {
                    writeln!(w, "}}")?;
                }
            }

            writeln!(w, "      ]")?;
            if v_idx + 1 < vaults.len() {
                writeln!(w, "    }},")?;
            } else {
                writeln!(w, "    }}")?;
            }
        }

        writeln!(w, "  ]")?;
        writeln!(w, "}}")?;
        w.flush()
    })();

    write_res.map_err(|e| format!("failed writing JSON output: {e}"))
}

fn print_usage() {
    eprintln!(
        "Usage:\n  \
         honey_eval generate --dte <entry|vault> --domains <path> --passwords <path> \
         --count <N> --seed <u64> --out <json_path> [--kdf <fast|default|none>]"
    );
}

fn parse_args() -> Result<GenerateConfig, String> {
    let mut args = env::args().skip(1);
    let Some(subcmd) = args.next() else {
        print_usage();
        return Err("missing subcommand (expected 'generate')".to_owned());
    };
    if subcmd == "-h" || subcmd == "--help" {
        print_usage();
        process::exit(0);
    }
    if subcmd != "generate" {
        return Err(format!("unknown subcommand '{subcmd}' (expected 'generate')"));
    }

    let mut dte: Option<DteKind> = None;
    let mut domains_path: Option<PathBuf> = None;
    let mut passwords_path: Option<PathBuf> = None;
    let mut count: Option<usize> = None;
    let mut seed: Option<u64> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut kdf = KdfMode::Fast;

    while let Some(flag) = args.next() {
        match flag.as_str() {
            "-h" | "--help" => {
                print_usage();
                process::exit(0);
            }
            "--dte" => {
                let val = args.next().ok_or("--dte requires a value (entry|vault)")?;
                dte = Some(match val.as_str() {
                    "entry" => DteKind::Entry,
                    "vault" => DteKind::Vault,
                    other => return Err(format!("invalid --dte value '{other}' (expected entry|vault)")),
                });
            }
            "--domains" => {
                let val = args.next().ok_or("--domains requires a file path")?;
                domains_path = Some(PathBuf::from(val));
            }
            "--passwords" => {
                let val = args.next().ok_or("--passwords requires a file path")?;
                passwords_path = Some(PathBuf::from(val));
            }
            "--count" => {
                let val = args.next().ok_or("--count requires an integer")?;
                count = Some(
                    val.parse::<usize>()
                        .map_err(|_| format!("invalid --count value '{val}'"))?,
                );
            }
            "--seed" => {
                let val = args.next().ok_or("--seed requires a u64")?;
                seed = Some(
                    val.parse::<u64>()
                        .map_err(|_| format!("invalid --seed value '{val}'"))?,
                );
            }
            "--out" => {
                let val = args.next().ok_or("--out requires a file path")?;
                out_path = Some(PathBuf::from(val));
            }
            "--kdf" => {
                let val = args.next().ok_or("--kdf requires a value (fast|default|none)")?;
                kdf = match val.as_str() {
                    "fast" => KdfMode::Fast,
                    "default" => KdfMode::Default,
                    "none" => KdfMode::None,
                    other => {
                        return Err(format!(
                            "invalid --kdf value '{other}' (expected fast|default|none)"
                        ));
                    }
                };
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
    }

    Ok(GenerateConfig {
        dte: dte.ok_or("missing required flag --dte")?,
        domains_path: domains_path.ok_or("missing required flag --domains")?,
        passwords_path: passwords_path.ok_or("missing required flag --passwords")?,
        count: count.ok_or("missing required flag --count")?,
        seed: seed.ok_or("missing required flag --seed")?,
        out_path: out_path.ok_or("missing required flag --out")?,
        kdf,
    })
}

fn run(cfg: GenerateConfig) -> Result<(), String> {
    let domains = load_domains_pool(&cfg.domains_path)?;
    let passwords = load_passwords_pool(&cfg.passwords_path)?;

    let mut rng = SeededRng::from_seed(cfg.seed);
    let mut vaults = Vec::with_capacity(cfg.count * 2);

    for i in 0..cfg.count {
        let real_vault = generate_real_vault(&domains, &passwords, &mut rng);
        let decoy_vault = encrypt_and_decoy(&real_vault, cfg.dte, cfg.kdf, &mut rng)?;

        vaults.push(LabeledVault {
            id: 2 * i,
            label: 1,
            vault: real_vault,
        });
        vaults.push(LabeledVault {
            id: 2 * i + 1,
            label: 0,
            vault: decoy_vault,
        });
    }

    write_output_json(&cfg, &vaults)?;
    eprintln!(
        "Generated {} real + {} decoy vaults (dte={}, seed_bytes={}, kdf={}, seed={}) -> {}",
        cfg.count,
        cfg.count,
        cfg.dte.as_str(),
        cfg.dte.seed_bytes(),
        cfg.kdf.as_str(),
        cfg.seed,
        cfg.out_path.display()
    );
    Ok(())
}

fn main() {
    let cfg = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            process::exit(2);
        }
    };
    if let Err(e) = run(cfg) {
        eprintln!("error: {e}");
        process::exit(1);
    }
}
