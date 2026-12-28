//! The password generator, through its public interface and an injected source
//! of randomness.

use apocra::generate::{MAX_LENGTH, MIN_LENGTH, SYMBOLS};
use apocra::{Error, GeneratorOptions};
use std::collections::{BTreeMap, BTreeSet};

const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
/// Written out again on purpose: the owner agreed exactly these (D7).
const AGREED_SYMBOLS: &str = "!@#$%^&*()-_=+[]{};:,.?";
const LOOKALIKES: &str = "0O1lI";

/// Every combination of sets with at least one, and look-alikes either way.
fn every_choice() -> Vec<(GeneratorOptions, Vec<String>)> {
    let mut all = Vec::new();
    for bits in 1..16u8 {
        for avoid_lookalikes in [false, true] {
            let options = GeneratorOptions {
                length: 20,
                lowercase: bits & 1 != 0,
                uppercase: bits & 2 != 0,
                digits: bits & 4 != 0,
                symbols: bits & 8 != 0,
                avoid_lookalikes,
            };
            let sets = [LOWER, UPPER, DIGITS, AGREED_SYMBOLS]
                .into_iter()
                .enumerate()
                .filter(|(i, _)| bits >> i & 1 == 1)
                .map(|(_, set)| {
                    set.chars()
                        .filter(|c| !(avoid_lookalikes && LOOKALIKES.contains(*c)))
                        .collect()
                })
                .collect();
            all.push((options, sets));
        }
    }
    all
}

#[test]
fn the_defaults_are_twenty_with_every_set() {
    assert_eq!(
        GeneratorOptions::default(),
        GeneratorOptions {
            length: 20,
            lowercase: true,
            uppercase: true,
            digits: true,
            symbols: true,
            avoid_lookalikes: false,
        }
    );
    assert_eq!((MIN_LENGTH, MAX_LENGTH), (8, 64));
}

#[test]
fn every_length_and_set_combination_has_only_and_all_of_its_sets() {
    for (base, sets) in every_choice() {
        for length in MIN_LENGTH..=MAX_LENGTH {
            let options = GeneratorOptions { length, ..base };
            for _ in 0..6 {
                let out = options.generate().unwrap();
                let text = std::str::from_utf8(out.as_slice()).unwrap();
                assert_eq!(text.len(), usize::from(length), "{options:?}");
                for set in &sets {
                    assert!(
                        text.contains(|c| set.contains(c)),
                        "{options:?} lacks a set"
                    );
                }
                for c in text.chars() {
                    assert!(sets.iter().any(|s| s.contains(c)), "{options:?} has {c}");
                }
            }
        }
    }
}

#[test]
fn exactly_the_agreed_characters_can_come_out() {
    assert_eq!(SYMBOLS, AGREED_SYMBOLS);
    assert_eq!(AGREED_SYMBOLS.len(), 23);
    for (base, sets) in every_choice() {
        let options = GeneratorOptions {
            length: MAX_LENGTH,
            ..base
        };
        let wanted: BTreeSet<char> = sets.concat().chars().collect();
        let mut seen = BTreeSet::new();
        // 85 characters at most: missing one in 12,800 draws has odds below 1 in 10^60.
        for _ in 0..200 {
            let out = options.generate().unwrap();
            seen.extend(out.as_slice().iter().map(|&b| char::from(b)));
        }
        assert_eq!(seen, wanted, "{options:?}");
    }
    let count = |avoid_lookalikes| {
        every_choice()
            .into_iter()
            .find(|(o, _)| {
                o.lowercase
                    && o.uppercase
                    && o.digits
                    && o.symbols
                    && o.avoid_lookalikes == avoid_lookalikes
            })
            .map(|(_, sets)| sets.concat().len())
    };
    assert_eq!((count(false), count(true)), (Some(85), Some(80)));
}

#[test]
fn characters_are_uniform_over_many_draws() {
    // One set, so that requiring each set can't skew the counts.
    for (base, sets) in every_choice() {
        if sets.len() != 1 {
            continue;
        }
        let options = GeneratorOptions {
            length: MAX_LENGTH,
            ..base
        };
        let mut counts = BTreeMap::<u8, f64>::new();
        let rounds = 3000;
        for _ in 0..rounds {
            for &b in options.generate().unwrap().as_slice() {
                *counts.entry(b).or_default() += 1.0;
            }
        }
        let n = sets[0].len();
        let expected = f64::from(rounds) * f64::from(MAX_LENGTH) / n as f64;
        let chi: f64 = counts
            .values()
            .map(|seen| (seen - expected).powi(2) / expected)
            .sum();
        assert_eq!(counts.len(), n);
        // Far out in the tail for at most 25 degrees of freedom, so it never
        // fails by chance. A modulo bias over this many draws scores far above it.
        assert!(chi < 95.0, "{options:?}: chi squared {chi}");
    }
}

/// Hands out `bytes` in order, then repeats the last.
fn source(bytes: Vec<u8>) -> impl FnMut(&mut [u8]) -> apocra::Result<()> {
    let mut at = 0;
    move |out: &mut [u8]| {
        for slot in out.iter_mut() {
            *slot = bytes[at.min(bytes.len() - 1)];
            at += 1;
        }
        Ok(())
    }
}

#[test]
fn bytes_that_would_bias_the_choice_are_rejected() {
    let digits = GeneratorOptions {
        length: 8,
        lowercase: false,
        uppercase: false,
        digits: true,
        symbols: false,
        avoid_lookalikes: false,
    };
    // 250..=255 are past the largest multiple of 10. 249 is the last one taken.
    let out = digits
        .generate_with(source(vec![250, 251, 249, 252, 253, 254, 255, 1]))
        .unwrap();
    assert_eq!(out.as_slice(), b"91111111");
}

#[test]
fn a_missing_set_redraws_the_whole_password() {
    let options = GeneratorOptions {
        length: 8,
        lowercase: true,
        uppercase: false,
        digits: true,
        symbols: false,
        avoid_lookalikes: false,
    };
    let mut bytes = vec![0; 8]; // aaaaaaaa: no digit
    bytes.extend([1; 7]); // bbbbbbb
    bytes.push(26); // 0
    let out = options.generate_with(source(bytes)).unwrap();
    assert_eq!(out.as_slice(), b"bbbbbbb0", "not one patched character");
}

#[test]
fn invalid_options_are_refused() {
    let ok = GeneratorOptions::default();
    let none = GeneratorOptions {
        lowercase: false,
        uppercase: false,
        digits: false,
        symbols: false,
        ..ok
    };
    let mut bad = vec![none];
    for length in [0, 7, 65, 255] {
        bad.push(GeneratorOptions { length, ..ok });
    }
    for options in bad {
        assert!(
            matches!(options.generate(), Err(Error::Invalid(_))),
            "{options:?}"
        );
    }
}

#[test]
fn a_failing_or_broken_source_is_an_error() {
    let options = GeneratorOptions::default();
    let failing = |_: &mut [u8]| Err(Error::Crypto("no OS randomness"));
    assert!(matches!(
        options.generate_with(failing),
        Err(Error::Crypto(_))
    ));
    // Always rejected, and never satisfies every set: neither may hang.
    for stuck in [255u8, 0] {
        assert!(
            matches!(
                options.generate_with(source(vec![stuck])),
                Err(Error::Crypto(_))
            ),
            "stuck at {stuck}"
        );
    }
}
