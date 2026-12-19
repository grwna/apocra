//! Performance and size benchmarks for Entry-Level and Vault-Level Honey Encryption DTEs.
//!
//! Run from `password-manager/` with:
//! `cargo run --release --example bench [-- --out <path>]`

use latchkey::Vault;
use latchkey::crypto::{self, KdfParams, NONCE_LEN};
use latchkey::dte::entry::{self as entry_dte, ENTRY_SEED_BYTES};
use latchkey::dte::tables::{SeededRng, tables};
use latchkey::dte::vault::{self as vault_dte, VAULT_SEED_BYTES};
use latchkey::dte::{PlainEntry, PlainVault};
use latchkey::vault::VAULT_FILE_BYTES;
use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::Instant;

const DTE_ITERS: usize = 1_000;
const UNLOCK_ITERS: usize = 10;
const HEADER_BYTES: usize = 64;
const DTE_TABLES_BYTES: usize = include_bytes!("../assets/dte_tables.bin").len();

#[derive(Clone, Copy, Debug)]
struct Stats {
    iterations: usize,
    mean: f64,
    median: f64,
    p95: f64,
    p99: f64,
    std_dev: f64,
}

fn compute_stats(samples: &[f64]) -> Stats {
    assert!(!samples.is_empty());
    let n = samples.len();
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));

    let sum: f64 = sorted.iter().sum();
    let mean = sum / (n as f64);
    let median = if n.is_multiple_of(2) {
        0.5 * (sorted[n / 2 - 1] + sorted[n / 2])
    } else {
        sorted[n / 2]
    };
    let p95_idx = (n * 95).div_ceil(100).saturating_sub(1).min(n - 1);
    let p99_idx = (n * 99).div_ceil(100).saturating_sub(1).min(n - 1);
    let variance = if n > 1 {
        sorted.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / ((n - 1) as f64)
    } else {
        0.0
    };

    Stats {
        iterations: n,
        mean,
        median,
        p95: sorted[p95_idx],
        p99: sorted[p99_idx],
        std_dev: variance.sqrt(),
    }
}

fn build_realistic_16_entry_vault() -> PlainVault {
    let t = tables();
    let persona_primary = format!(
        "{}.{}@{}",
        t.first_names.items[0], t.last_names.items[0], t.email_domains.items[0]
    );
    let persona_work = format!(
        "{}_{}88@{}",
        t.first_names.items[3], t.last_names.items[4], t.email_domains.items[1]
    );
    let persona_handle = format!("{}42@{}", t.handles.items[1], t.email_domains.items[2]);
    let persona_oov = "dev.ops+vault@internal.acme.local".to_owned();

    let reused_vocab_pw = t.passwords.items[7].clone();
    let reused_rand_pw = "Kx9!mQ2#vL7$pR4@".to_owned();

    let entries = vec![
        PlainEntry {
            domain: t.domains.items[0].clone(),
            username: persona_primary.clone(),
            password: reused_rand_pw.clone(),
        },
        PlainEntry {
            domain: t.domains.items[1].clone(),
            username: persona_primary.clone(),
            password: t.passwords.items[12].clone(),
        },
        PlainEntry {
            domain: t.domains.items[2].clone(),
            username: persona_primary.clone(),
            password: reused_vocab_pw.clone(),
        },
        PlainEntry {
            domain: t.domains.items[3].clone(),
            username: persona_primary.clone(),
            password: "vT5$nB8#qW2!zL9&kM4%".to_owned(),
        },
        PlainEntry {
            domain: t.domains.items[4].clone(),
            username: persona_primary.clone(),
            password: reused_vocab_pw.clone(),
        },
        PlainEntry {
            domain: t.domains.items[5].clone(),
            username: persona_work.clone(),
            password: "Hq8@rF3!cX6#pN1$".to_owned(),
        },
        PlainEntry {
            domain: t.domains.items[6].clone(),
            username: persona_work.clone(),
            password: reused_rand_pw.clone(),
        },
        PlainEntry {
            domain: t.domains.items[7].clone(),
            username: persona_work.clone(),
            password: "pass phrase with spaces 2026".to_owned(),
        },
        PlainEntry {
            domain: t.domains.items[8].clone(),
            username: persona_handle.clone(),
            password: t.passwords.items[25].clone(),
        },
        PlainEntry {
            domain: t.domains.items[9].clone(),
            username: persona_handle.clone(),
            password: "shortpw".to_owned(),
        },
        PlainEntry {
            domain: t.domains.items[10].clone(),
            username: t.handles.items[5].clone(),
            password: "Jm7&wP4!sK9#dR2@xV6$".to_owned(),
        },
        PlainEntry {
            domain: t.domains.items[11].clone(),
            username: format!("{}07", t.handles.items[8]),
            password: reused_vocab_pw,
        },
        PlainEntry {
            domain: "git.internal.acme.local".to_owned(),
            username: persona_oov.clone(),
            password: "Gn4#tY7!mL2$bQ8@vC5^".to_owned(),
        },
        PlainEntry {
            domain: "vpn.corp.example.net".to_owned(),
            username: persona_oov,
            password: "Correct Horse Battery Staple 42!".to_owned(),
        },
        PlainEntry {
            domain: "lab-portal.university.edu".to_owned(),
            username: persona_primary,
            password: t.passwords.items[40].clone(),
        },
        PlainEntry {
            domain: "billing.cloud-vendor.io".to_owned(),
            username: persona_work,
            password: "Zx2!cV5#bN8$mK1@pL9&".to_owned(),
        },
    ];
    assert_eq!(entries.len(), 16);
    PlainVault { entries }
}

fn read_vm_hwm_kib() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            let num = rest.split_whitespace().next()?;
            return num.parse::<u64>().ok();
        }
    }
    None
}

fn file_size_if_exists(path: &Path) -> Option<u64> {
    fs::metadata(path).ok().map(|m| m.len())
}

fn parse_out_path() -> PathBuf {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--out"
            && let Some(val) = args.next()
        {
            return PathBuf::from(val);
        }
    }
    PathBuf::from("../paper/tests/bench_results.json")
}

fn format_stats_us_json(s: &Stats, indent: &str) -> String {
    format!(
        "{{\n\
         {indent}  \"iterations\": {},\n\
         {indent}  \"mean_us\": {:.3},\n\
         {indent}  \"median_us\": {:.3},\n\
         {indent}  \"p95_us\": {:.3},\n\
         {indent}  \"p99_us\": {:.3},\n\
         {indent}  \"std_dev_us\": {:.3}\n\
         {indent}}}",
        s.iterations, s.mean, s.median, s.p95, s.p99, s.std_dev
    )
}

fn format_stats_ms_json(s: &Stats, indent: &str) -> String {
    format!(
        "{{\n\
         {indent}  \"iterations\": {},\n\
         {indent}  \"mean_ms\": {:.3},\n\
         {indent}  \"median_ms\": {:.3},\n\
         {indent}  \"p95_ms\": {:.3},\n\
         {indent}  \"p99_ms\": {:.3},\n\
         {indent}  \"std_dev_ms\": {:.3}\n\
         {indent}}}",
        s.iterations, s.mean, s.median, s.p95, s.p99, s.std_dev
    )
}

fn opt_u64_json(v: Option<u64>) -> String {
    match v {
        Some(n) => n.to_string(),
        None => "null".to_owned(),
    }
}

fn opt_f64_json(v: Option<f64>) -> String {
    match v {
        Some(n) => format!("{n:.3}"),
        None => "null".to_owned(),
    }
}

fn main() {
    let out_path = parse_out_path();

    // Warm up embedded CDF tables so one-time parsing is excluded from per-iteration latency.
    let _ = black_box(tables());
    let plain = build_realistic_16_entry_vault();

    // Entry-Level DTE encode/decode benchmarks
    let mut rng = SeededRng::from_seed(0xBEEF_0001);
    let mut entry_enc_us = Vec::with_capacity(DTE_ITERS);
    let mut last_entry_seed = [0u8; ENTRY_SEED_BYTES];
    for _ in 0..DTE_ITERS {
        let start = Instant::now();
        let seed = entry_dte::encode(black_box(&plain), &mut rng).unwrap();
        let elapsed_us = start.elapsed().as_secs_f64() * 1e6;
        last_entry_seed = black_box(seed);
        entry_enc_us.push(elapsed_us);
    }
    let entry_enc_stats = compute_stats(&entry_enc_us);

    let mut entry_dec_us = Vec::with_capacity(DTE_ITERS);
    for _ in 0..DTE_ITERS {
        let start = Instant::now();
        let decoded = entry_dte::decode(black_box(&last_entry_seed));
        let elapsed_us = start.elapsed().as_secs_f64() * 1e6;
        black_box(&decoded);
        entry_dec_us.push(elapsed_us);
    }
    let entry_dec_stats = compute_stats(&entry_dec_us);

    // Vault-Level DTE encode/decode benchmarks
    let mut rng = SeededRng::from_seed(0xBEEF_0002);
    let mut vault_enc_us = Vec::with_capacity(DTE_ITERS);
    let mut last_vault_seed = [0u8; VAULT_SEED_BYTES];
    for _ in 0..DTE_ITERS {
        let start = Instant::now();
        let seed = vault_dte::encode(black_box(&plain), &mut rng).unwrap();
        let elapsed_us = start.elapsed().as_secs_f64() * 1e6;
        last_vault_seed = black_box(seed);
        vault_enc_us.push(elapsed_us);
    }
    let vault_enc_stats = compute_stats(&vault_enc_us);

    let mut vault_dec_us = Vec::with_capacity(DTE_ITERS);
    for _ in 0..DTE_ITERS {
        let start = Instant::now();
        let decoded = vault_dte::decode(black_box(&last_vault_seed));
        let elapsed_us = start.elapsed().as_secs_f64() * 1e6;
        black_box(&decoded);
        vault_dec_us.push(elapsed_us);
    }
    let vault_dec_stats = compute_stats(&vault_dec_us);

    // XChaCha20 keystream XOR benchmarks
    let key = crypto::random_key().unwrap();
    let nonce: [u8; NONCE_LEN] = crypto::random_bytes().unwrap();

    let mut entry_buf = last_entry_seed;
    let mut xor_entry_us = Vec::with_capacity(DTE_ITERS);
    for _ in 0..DTE_ITERS {
        let start = Instant::now();
        crypto::xchacha20_xor(&key, &nonce, black_box(&mut entry_buf)).unwrap();
        let elapsed_us = start.elapsed().as_secs_f64() * 1e6;
        xor_entry_us.push(elapsed_us);
    }
    let xor_entry_stats = compute_stats(&xor_entry_us);

    let mut vault_buf = last_vault_seed;
    let mut xor_vault_us = Vec::with_capacity(DTE_ITERS);
    for _ in 0..DTE_ITERS {
        let start = Instant::now();
        crypto::xchacha20_xor(&key, &nonce, black_box(&mut vault_buf)).unwrap();
        let elapsed_us = start.elapsed().as_secs_f64() * 1e6;
        xor_vault_us.push(elapsed_us);
    }
    let xor_vault_stats = compute_stats(&xor_vault_us);

    // Full vault unlock benchmarks (Argon2id at KdfParams::DEFAULT + XChaCha20 + Vault-Level DTE)
    let tmp_dir = std::env::temp_dir().join(format!("latchkey-bench-{}", std::process::id()));
    fs::create_dir_all(&tmp_dir).unwrap();
    let vault_path = tmp_dir.join("bench.vault");
    let real_master = b"benchmark-master-password-2026";
    let decoy_master = b"wrong-coerced-master-pass-2026";

    let mut vault = Vault::create_with_kdf(&vault_path, real_master, KdfParams::DEFAULT).unwrap();
    for entry in &plain.entries {
        vault
            .add_account(&entry.domain, &entry.username, entry.password.as_bytes())
            .unwrap();
    }
    vault.lock();
    drop(vault);

    let mut real_unlock_ms = Vec::with_capacity(UNLOCK_ITERS);
    for _ in 0..UNLOCK_ITERS {
        let mut v = Vault::open(&vault_path).unwrap();
        let start = Instant::now();
        v.unlock(real_master).unwrap();
        let elapsed_ms = start.elapsed().as_secs_f64() * 1e3;
        assert_eq!(v.accounts().len(), plain.entries.len());
        real_unlock_ms.push(elapsed_ms);
    }
    let real_unlock_stats = compute_stats(&real_unlock_ms);

    let mut decoy_unlock_ms = Vec::with_capacity(UNLOCK_ITERS);
    for _ in 0..UNLOCK_ITERS {
        let mut v = Vault::open(&vault_path).unwrap();
        let start = Instant::now();
        v.unlock(decoy_master).unwrap();
        let elapsed_ms = start.elapsed().as_secs_f64() * 1e3;
        black_box(v.accounts().len());
        decoy_unlock_ms.push(elapsed_ms);
    }
    let decoy_unlock_stats = compute_stats(&decoy_unlock_ms);

    let _ = fs::remove_dir_all(&tmp_dir);

    // Peak memory usage after Argon2id benchmark
    let vm_hwm_kib = read_vm_hwm_kib();
    let vm_hwm_mib = vm_hwm_kib.map(|k| k as f64 / 1024.0);

    // Binary and artifact sizes
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let honey_eval_bytes = file_size_if_exists(&manifest_dir.join("target/release/honey_eval"));
    let latchkey_exe_bytes = file_size_if_exists(
        &manifest_dir.join("target/x86_64-pc-windows-gnu/release/latchkey.exe"),
    );
    let entry_vault_file_bytes = HEADER_BYTES + ENTRY_SEED_BYTES;

    // Print summary table
    println!("=== Honey Vault Benchmark (16-entry realistic vault) ===");
    println!(
        "{:<32} {:>10} {:>10} {:>10} {:>10} {:>10}",
        "Operation", "Mean", "Median", "P95", "P99", "StdDev"
    );
    println!("{}", "-".repeat(87));
    println!(
        "{:<32} {:>8.2}us {:>8.2}us {:>8.2}us {:>8.2}us {:>8.2}us",
        "Entry-Level DTE encode",
        entry_enc_stats.mean,
        entry_enc_stats.median,
        entry_enc_stats.p95,
        entry_enc_stats.p99,
        entry_enc_stats.std_dev
    );
    println!(
        "{:<32} {:>8.2}us {:>8.2}us {:>8.2}us {:>8.2}us {:>8.2}us",
        "Entry-Level DTE decode",
        entry_dec_stats.mean,
        entry_dec_stats.median,
        entry_dec_stats.p95,
        entry_dec_stats.p99,
        entry_dec_stats.std_dev
    );
    println!(
        "{:<32} {:>8.2}us {:>8.2}us {:>8.2}us {:>8.2}us {:>8.2}us",
        "Vault-Level DTE encode",
        vault_enc_stats.mean,
        vault_enc_stats.median,
        vault_enc_stats.p95,
        vault_enc_stats.p99,
        vault_enc_stats.std_dev
    );
    println!(
        "{:<32} {:>8.2}us {:>8.2}us {:>8.2}us {:>8.2}us {:>8.2}us",
        "Vault-Level DTE decode",
        vault_dec_stats.mean,
        vault_dec_stats.median,
        vault_dec_stats.p95,
        vault_dec_stats.p99,
        vault_dec_stats.std_dev
    );
    println!(
        "{:<32} {:>8.2}us {:>8.2}us {:>8.2}us {:>8.2}us {:>8.2}us",
        "XChaCha20 XOR (7,688 B)",
        xor_entry_stats.mean,
        xor_entry_stats.median,
        xor_entry_stats.p95,
        xor_entry_stats.p99,
        xor_entry_stats.std_dev
    );
    println!(
        "{:<32} {:>8.2}us {:>8.2}us {:>8.2}us {:>8.2}us {:>8.2}us",
        "XChaCha20 XOR (8,192 B)",
        xor_vault_stats.mean,
        xor_vault_stats.median,
        xor_vault_stats.p95,
        xor_vault_stats.p99,
        xor_vault_stats.std_dev
    );
    println!(
        "{:<32} {:>8.2}ms {:>8.2}ms {:>8.2}ms {:>8.2}ms {:>8.2}ms",
        "Full unlock real (Argon2id)",
        real_unlock_stats.mean,
        real_unlock_stats.median,
        real_unlock_stats.p95,
        real_unlock_stats.p99,
        real_unlock_stats.std_dev
    );
    println!(
        "{:<32} {:>8.2}ms {:>8.2}ms {:>8.2}ms {:>8.2}ms {:>8.2}ms",
        "Full unlock decoy (Argon2id)",
        decoy_unlock_stats.mean,
        decoy_unlock_stats.median,
        decoy_unlock_stats.p95,
        decoy_unlock_stats.p99,
        decoy_unlock_stats.std_dev
    );
    println!();
    println!("=== Sizes & Memory ===");
    println!("dte_tables_bytes:       {DTE_TABLES_BYTES}");
    println!("entry_seed_bytes:       {ENTRY_SEED_BYTES}");
    println!("entry_vault_file_bytes: {entry_vault_file_bytes}");
    println!("vault_seed_bytes:       {VAULT_SEED_BYTES}");
    println!("vault_file_bytes:       {VAULT_FILE_BYTES}");
    println!("honey_eval_bytes:       {honey_eval_bytes:?}");
    println!("latchkey_exe_bytes:     {latchkey_exe_bytes:?}");
    println!("peak_memory_kib:        {vm_hwm_kib:?}");
    println!("peak_memory_mib:        {vm_hwm_mib:?}");

    // Write structured JSON report
    let json = format!(
        "{{\n\
         \x20 \"workload\": {{\n\
         \x20   \"entries\": {},\n\
         \x20   \"kdf_params\": {{\n\
         \x20     \"m_kib\": {},\n\
         \x20     \"t\": {},\n\
         \x20     \"p\": {}\n\
         \x20   }}\n\
         \x20 }},\n\
         \x20 \"entry_dte\": {{\n\
         \x20   \"encode\": {},\n\
         \x20   \"decode\": {}\n\
         \x20 }},\n\
         \x20 \"vault_dte\": {{\n\
         \x20   \"encode\": {},\n\
         \x20   \"decode\": {}\n\
         \x20 }},\n\
         \x20 \"xchacha20_xor\": {{\n\
         \x20   \"entry_seed_bytes\": {},\n\
         \x20   \"vault_seed_bytes\": {}\n\
         \x20 }},\n\
         \x20 \"full_unlock\": {{\n\
         \x20   \"real\": {},\n\
         \x20   \"decoy\": {}\n\
         \x20 }},\n\
         \x20 \"memory\": {{\n\
         \x20   \"peak_vm_hwm_kib\": {},\n\
         \x20   \"peak_vm_hwm_mib\": {}\n\
         \x20 }},\n\
         \x20 \"sizes_bytes\": {{\n\
         \x20   \"dte_tables_bytes\": {},\n\
         \x20   \"entry_seed_bytes\": {},\n\
         \x20   \"entry_vault_file_bytes\": {},\n\
         \x20   \"vault_seed_bytes\": {},\n\
         \x20   \"vault_file_bytes\": {},\n\
         \x20   \"honey_eval_release_bytes\": {},\n\
         \x20   \"latchkey_windows_release_bytes\": {}\n\
         \x20 }}\n\
         }}\n",
        plain.entries.len(),
        KdfParams::DEFAULT.m_kib,
        KdfParams::DEFAULT.t,
        KdfParams::DEFAULT.p,
        format_stats_us_json(&entry_enc_stats, "    "),
        format_stats_us_json(&entry_dec_stats, "    "),
        format_stats_us_json(&vault_enc_stats, "    "),
        format_stats_us_json(&vault_dec_stats, "    "),
        format_stats_us_json(&xor_entry_stats, "    "),
        format_stats_us_json(&xor_vault_stats, "    "),
        format_stats_ms_json(&real_unlock_stats, "    "),
        format_stats_ms_json(&decoy_unlock_stats, "    "),
        opt_u64_json(vm_hwm_kib),
        opt_f64_json(vm_hwm_mib),
        DTE_TABLES_BYTES,
        ENTRY_SEED_BYTES,
        entry_vault_file_bytes,
        VAULT_SEED_BYTES,
        VAULT_FILE_BYTES,
        opt_u64_json(honey_eval_bytes),
        opt_u64_json(latchkey_exe_bytes),
    );

    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&out_path, json).unwrap();
    println!("\nWrote benchmark JSON to {}", out_path.display());
}
