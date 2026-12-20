//! Measures what the user actually waits for. Run with
//! `cargo run --release --example bench`, or cross-compile it and run it on Windows.

use apocra::{AccountDraft, Settings, Vault};
use std::time::{Duration, Instant};

fn main() {
    let dir = std::env::temp_dir().join(format!("apocra-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vault.db");
    let master = b"benchmark master password";

    let started = Instant::now();
    let mut vault = Vault::create(&path, master).unwrap();
    println!("create vault:            {:?}", started.elapsed());

    let started = Instant::now();
    let ids: Vec<_> = (0..1000)
        .map(|i| {
            let platform = format!("account {i}");
            vault
                .add_account(AccountDraft {
                    platform: &platform,
                    email: "user@example.com",
                    username: "user",
                    password: Some(b"correct-horse-battery-staple"),
                    tags: &[],
                })
                .unwrap()
        })
        .collect();
    println!("add one account (avg):   {:?}", started.elapsed() / 1000);

    vault
        .set_settings(Settings {
            plaintext_cache_secs: 0,
            ..Settings::default()
        })
        .unwrap();
    let mut total = Duration::ZERO;
    let mut worst = Duration::ZERO;
    for (i, id) in ids.iter().enumerate() {
        let started = Instant::now();
        vault
            .with_password(id, i as u64, |p| assert!(!p.is_empty()))
            .unwrap();
        let took = started.elapsed();
        total += took;
        worst = worst.max(took);
    }
    println!(
        "decrypt, read row (avg): {:?} (worst {worst:?})",
        total / 1000
    );

    vault
        .set_settings(Settings {
            plaintext_cache_secs: 60,
            ..Settings::default()
        })
        .unwrap();
    vault.with_password(&ids[0], 0, |_| ()).unwrap();
    let started = Instant::now();
    for i in 0..1000u64 {
        vault
            .with_password(&ids[0], i, |p| assert!(!p.is_empty()))
            .unwrap();
    }
    println!("cache hit (avg):         {:?}", started.elapsed() / 1000);

    vault.lock();
    let started = Instant::now();
    vault.unlock(master).unwrap();
    println!("unlock, 1000 accounts:   {:?}", started.elapsed());

    drop(vault);
    std::fs::remove_dir_all(&dir).unwrap();
}
