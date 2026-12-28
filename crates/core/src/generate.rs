//! The password generator.

use crate::observe::{self, Event};
use crate::{Error, Result, SecretBuf};

pub const MIN_LENGTH: u8 = 8;
pub const MAX_LENGTH: u8 = 64;
const DEFAULT_LENGTH: u8 = 20;

const LOWERCASE: &str = "abcdefghijklmnopqrstuvwxyz";
const UPPERCASE: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
/// These 23 are accepted by more websites than all of ASCII punctuation (D7).
pub const SYMBOLS: &str = "!@#$%^&*()-_=+[]{};:,.?";
const LOOKALIKES: &[u8] = b"0O1lI";
const SETS: usize = 4;

/// How much randomness is fetched at a time, and how many times before giving
/// up: a working source needs one or two, a broken one must not hang the app.
const POOL: usize = 128;
const MAX_FILLS: usize = 4096;

const FORMAT: u8 = 1;
const ENCODED_LEN: usize = 3;
const AVOID_LOOKALIKES: u8 = 1 << SETS;

/// What to generate. Remembered per profile, sealed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GeneratorOptions {
    pub length: u8,
    pub lowercase: bool,
    pub uppercase: bool,
    pub digits: bool,
    pub symbols: bool,
    /// Leaves out `0 O 1 l I`.
    pub avoid_lookalikes: bool,
}

impl Default for GeneratorOptions {
    fn default() -> Self {
        Self {
            length: DEFAULT_LENGTH,
            lowercase: true,
            uppercase: true,
            digits: true,
            symbols: true,
            avoid_lookalikes: false,
        }
    }
}

impl GeneratorOptions {
    fn chosen(&self) -> [bool; SETS] {
        [self.lowercase, self.uppercase, self.digits, self.symbols]
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if !(MIN_LENGTH..=MAX_LENGTH).contains(&self.length) {
            return Err(Error::Invalid("Enter a length from 8 to 64."));
        }
        if !self.chosen().contains(&true) {
            return Err(Error::Invalid("Keep at least one kind of character."));
        }
        Ok(())
    }

    /// Every character that may be used, each with the number of its set.
    fn alphabet(&self) -> Vec<(u8, usize)> {
        [LOWERCASE, UPPERCASE, DIGITS, SYMBOLS]
            .into_iter()
            .zip(self.chosen())
            .enumerate()
            .filter(|(_, (_, chosen))| *chosen)
            .flat_map(|(set, (chars, _))| chars.bytes().map(move |c| (c, set)))
            .filter(|(c, _)| !(self.avoid_lookalikes && LOOKALIKES.contains(c)))
            .collect()
    }

    /// A new password from the operating system's randomness.
    pub fn generate(&self) -> Result<SecretBuf> {
        let out = self.generate_with(|bytes: &mut [u8]| {
            getrandom::fill(bytes).map_err(|_| Error::Crypto("no OS randomness"))
        })?;
        observe::emit(|| Event::PasswordGenerated { length: out.len() });
        Ok(out)
    }

    /// As [`Self::generate`], from `fill`, so that tests can choose the bytes.
    ///
    /// Bytes that would favour some characters are thrown away. A draw lacking
    /// one of the sets is thrown away whole: patching it would favour some
    /// places.
    pub fn generate_with(
        &self,
        mut fill: impl FnMut(&mut [u8]) -> Result<()>,
    ) -> Result<SecretBuf> {
        self.validate()?;
        let alphabet = self.alphabet();
        let limit = 256 - 256 % alphabet.len();
        let wanted = self.chosen();
        let mut pool = SecretBuf::zeroed(POOL);
        let mut out = SecretBuf::zeroed(usize::from(self.length));
        let mut filled = 0;
        let mut found = [false; SETS];
        for _ in 0..MAX_FILLS {
            fill(pool.as_mut_slice())?;
            for &byte in pool.as_slice() {
                let byte = usize::from(byte);
                if byte >= limit {
                    continue;
                }
                let (character, set) = alphabet[byte % alphabet.len()];
                out.as_mut_slice()[filled] = character;
                filled += 1;
                found[set] = true;
                if filled == out.len() {
                    if found == wanted {
                        return Ok(out);
                    }
                    filled = 0;
                    found = [false; SETS];
                }
            }
        }
        Err(Error::Crypto("unusable randomness"))
    }

    pub(crate) fn encode(&self) -> [u8; ENCODED_LEN] {
        let mut flags = if self.avoid_lookalikes {
            AVOID_LOOKALIKES
        } else {
            0
        };
        for (set, chosen) in self.chosen().into_iter().enumerate() {
            flags |= u8::from(chosen) << set;
        }
        [FORMAT, self.length, flags]
    }

    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let &[FORMAT, length, flags] = bytes else {
            return None;
        };
        if flags & !(AVOID_LOOKALIKES | (AVOID_LOOKALIKES - 1)) != 0 {
            return None;
        }
        let has = |bit: u8| flags & (1 << bit) != 0;
        let options = Self {
            length,
            lowercase: has(0),
            uppercase: has(1),
            digits: has(2),
            symbols: has(3),
            avoid_lookalikes: flags & AVOID_LOOKALIKES != 0,
        };
        options.validate().ok().map(|()| options)
    }
}
