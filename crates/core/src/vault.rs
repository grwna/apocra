//! The encrypted store and the unlocked session.
//!
//! Key hierarchy: master password -> (Argon2id) -> wrapping key -> unwraps a
//! random 256-bit vault key -> encrypts every field. Changing the master
//! password therefore only rewrites one small blob, atomically.
//!
//! Every ciphertext's AAD names its vault, row and field, so ciphertexts cannot
//! be swapped between accounts or vaults. Account fields and tag names are
//! encrypted too.

use crate::crypto::{self, KdfParams, SALT_LEN};
use crate::generate::GeneratorOptions;
use crate::import::ImportRow;
use crate::observe::{self, AccountRef, Blob, Event};
use crate::pending::{self, Pending, PendingDraft, PendingTarget};
use crate::query::normalise;
use crate::settings::{self, Settings, UiPrefs};
use crate::{DuplicateReason, Error, Result, SecretBuf};
use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const APPLICATION_ID: i32 = 0x4C4B_4559; // "LKEY"
const SCHEMA_VERSION: i32 = 2;

/// The whole schema. [`Vault::open`] accepts exactly these definitions (ignoring
/// whitespace) and nothing else: a trigger, or a clause such as a cascading
/// foreign key, in a file someone else edited could silently change what our
/// statements do. So any edit here, even of one word, needs a schema migration.
const SCHEMA: [(&str, &str); 5] = [
    (
        "meta",
        "CREATE TABLE meta (key TEXT PRIMARY KEY, value BLOB NOT NULL) WITHOUT ROWID",
    ),
    (
        "accounts",
        "CREATE TABLE accounts (
             id       BLOB PRIMARY KEY,
             platform BLOB NOT NULL,
             email    BLOB NOT NULL,
             username BLOB NOT NULL,
             password BLOB NOT NULL,
             tags     BLOB NOT NULL,
             history  BLOB NOT NULL
         ) WITHOUT ROWID",
    ),
    (
        "deleted",
        "CREATE TABLE deleted (
             id      BLOB PRIMARY KEY,
             history BLOB NOT NULL
         ) WITHOUT ROWID",
    ),
    (
        "secrets",
        "CREATE TABLE secrets (
             id      BLOB PRIMARY KEY,
             name    BLOB NOT NULL,
             key     BLOB NOT NULL,
             value   BLOB NOT NULL,
             tags    BLOB NOT NULL,
             history BLOB NOT NULL
         ) WITHOUT ROWID",
    ),
    (
        "deleted_secrets",
        "CREATE TABLE deleted_secrets (
             id      BLOB PRIMARY KEY,
             history BLOB NOT NULL
         ) WITHOUT ROWID",
    ),
];
const MIN_MASTER_CHARS: usize = 8;

const MAX_TAGS_PER_ACCOUNT: usize = 10;
const MAX_TAGS_TOTAL: usize = 100;
const MAX_TAG_CHARS: usize = 32;
const TAGS_PLAIN_LEN: usize = 1 + MAX_TAGS_PER_ACCOUNT * 16;

const MAX_SECRET_NAME_CHARS: usize = 100;
const MAX_SECRET_KEY_CHARS: usize = 100;
const MAX_SECRET_VALUE_CHARS: usize = 4096;

const REV_LEN: usize = 8;
const HISTORY_PREV_MAX: usize = 15;
const HISTORY_LEN: usize = REV_LEN + 1 + HISTORY_PREV_MAX * REV_LEN;
const SURVIVED_MAX: usize = 4;
const HISTORY_FORMAT: u8 = 1;
const ACCOUNT_HISTORY_LEN: usize = 1 + 5 * HISTORY_LEN + 1 + SURVIVED_MAX * REV_LEN;
const DELETED_HISTORY_LEN: usize = 1 + 5 * HISTORY_LEN + REV_LEN;
const SECRET_HISTORY_LEN: usize = 1 + 4 * HISTORY_LEN + 1 + SURVIVED_MAX * REV_LEN;
const DELETED_SECRET_HISTORY_LEN: usize = 1 + 4 * HISTORY_LEN + REV_LEN;
const TAG_REGISTRY_FORMAT: u8 = 1;
const KEY_HISTORY_FORMAT: u8 = 1;
const KEY_HISTORY_LEN: usize = 1 + HISTORY_LEN;

const DAMAGED_PLACEHOLDER: &str = "(damaged entry)";

pub type AccountId = [u8; 16];
pub type SecretId = [u8; 16];
pub type TagId = [u8; 16];

/// Visibility level for a stored secret entry. Stored sealed with the value so
/// editing the database file cannot downgrade a secret to visible.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum SecretLevel {
    Visible = 0,
    Hidden = 1,
    #[default]
    Secret = 2,
}

impl SecretLevel {
    pub fn from_byte(b: u8) -> Self {
        match b {
            0 => SecretLevel::Visible,
            1 => SecretLevel::Hidden,
            _ => SecretLevel::Secret,
        }
    }

    pub fn as_byte(self) -> u8 {
        self as u8
    }
}

/// Secret entry metadata, decrypted while unlocked. Only `Visible` entries
/// keep their value in memory; `Hidden` and `Secret` values are decrypted on
/// demand for show or copy.
#[derive(Clone)]
pub struct SecretEntry {
    pub id: SecretId,
    pub name: Zeroizing<String>,
    pub key: Zeroizing<String>,
    pub level: SecretLevel,
    pub visible_value: Option<Zeroizing<String>>,
    pub tags: Vec<TagId>,
    /// Name, key, value or tags failed authentication, so they are placeholders.
    pub damaged: bool,
}

/// Values supplied when adding or updating a secret entry.
pub struct SecretDraft<'a> {
    pub name: &'a str,
    pub key: &'a str,
    /// Required when adding or downgrading away from `Secret`; `None` keeps the
    /// current value when updating otherwise.
    pub value: Option<&'a [u8]>,
    pub level: SecretLevel,
    /// Tag names; unknown names are created inside the same save transaction.
    pub tags: &'a [&'a str],
}

/// A tag stored in the vault's encrypted tag registry.
#[derive(Clone)]
pub struct Tag {
    pub id: TagId,
    pub name: Zeroizing<String>,
}

/// Account metadata, decrypted while unlocked. Deliberately has no password
/// field: the only way to reach a password is [`Vault::with_password`].
#[derive(Clone)]
pub struct Account {
    pub id: AccountId,
    pub platform: Zeroizing<String>,
    pub email: Zeroizing<String>,
    pub username: Zeroizing<String>,
    pub tags: Vec<TagId>,
    /// Platform, email, username or tags failed authentication, so they are placeholders.
    pub damaged: bool,
}

/// Values supplied when adding or updating an account.
pub struct AccountDraft<'a> {
    pub platform: &'a str,
    pub email: &'a str,
    pub username: &'a str,
    /// Required when adding; `None` keeps the current password when updating.
    pub password: Option<&'a [u8]>,
    /// Tag names; unknown names are created inside the same save transaction.
    pub tags: &'a [&'a str],
}

/// Whether a rename applies only to this account or to every account sharing the old value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    This,
    All,
}

/// Rename scopes for platform and email during an update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rename {
    pub platform: Scope,
    pub email: Scope,
}

impl Default for Rename {
    fn default() -> Self {
        Self {
            platform: Scope::This,
            email: Scope::This,
        }
    }
}

/// Connected account field that can be shared across multiple accounts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Platform,
    Email,
}

/// Identifying metadata for an account skipped during CSV import.
/// Deliberately carries no password.
#[derive(Clone)]
pub struct SkippedAccount {
    pub platform: Zeroizing<String>,
    pub email: Zeroizing<String>,
    pub username: Zeroizing<String>,
}

/// Preview of what [`Vault::import`] would do for a parsed CSV file.
#[derive(Clone)]
pub struct ImportPlan {
    pub to_add: usize,
    pub skipped: Vec<SkippedAccount>,
}

/// Outcome of a completed [`Vault::import`] transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportSummary {
    pub added: usize,
    pub skipped: usize,
}

/// Everything needed to derive the vault key, without holding the database.
/// It is `Send`, so the slow derivation can run away from the UI thread.
#[derive(Clone)]
pub struct UnlockRequest {
    vault_id: [u8; 16],
    salt: [u8; SALT_LEN],
    kdf: KdfParams,
    wrapped_key: Vec<u8>,
}

impl UnlockRequest {
    /// Runs Argon2id and unwraps the vault key.
    pub fn derive(&self, master: &[u8]) -> Result<VaultKey> {
        let wrapping = derive_key(master, &self.salt, self.kdf)?;
        let aad = wrap_aad(&self.vault_id, &self.salt, self.kdf);
        match open(&wrapping, &aad, "vault key", None, &self.wrapped_key) {
            Ok(key) if key.len() == crypto::KEY_LEN => Ok(VaultKey {
                key,
                vault_id: self.vault_id,
                wrapped_key: self.wrapped_key.clone(),
            }),
            _ => {
                observe::emit(|| Event::UnlockRejected);
                Err(Error::WrongPassword)
            }
        }
    }
}

/// An unwrapped vault key, passed from [`UnlockRequest::derive`] to
/// [`Vault::finish_unlock`]. It remembers where it came from, so it cannot be
/// applied to another vault, or to a copy with another master password.
pub struct VaultKey {
    key: SecretBuf,
    vault_id: [u8; 16],
    wrapped_key: Vec<u8>,
}

/// Random revision history for a single value: current revision plus up to 15
/// earlier revisions, newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
struct History {
    current: [u8; REV_LEN],
    prev: Vec<[u8; REV_LEN]>,
}

impl History {
    fn fresh() -> Result<Self> {
        Ok(Self {
            current: crypto::random_bytes()?,
            prev: Vec::new(),
        })
    }

    fn bump(&mut self) -> Result<()> {
        let old = self.current;
        self.prev.insert(0, old);
        self.prev.truncate(HISTORY_PREV_MAX);
        self.current = crypto::random_bytes()?;
        Ok(())
    }

    fn encode(&self) -> [u8; HISTORY_LEN] {
        let mut out = [0u8; HISTORY_LEN];
        out[0..REV_LEN].copy_from_slice(&self.current);
        let count = self.prev.len().min(HISTORY_PREV_MAX);
        out[REV_LEN] = count as u8;
        for (i, rev) in self.prev.iter().take(count).enumerate() {
            let start = REV_LEN + 1 + i * REV_LEN;
            out[start..start + REV_LEN].copy_from_slice(rev);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != HISTORY_LEN {
            return None;
        }
        let current: [u8; REV_LEN] = bytes[0..REV_LEN].try_into().ok()?;
        let count = bytes[REV_LEN] as usize;
        if count > HISTORY_PREV_MAX {
            return None;
        }
        let mut prev = Vec::with_capacity(count);
        for i in 0..count {
            let start = REV_LEN + 1 + i * REV_LEN;
            let rev: [u8; REV_LEN] = bytes[start..start + REV_LEN].try_into().ok()?;
            prev.push(rev);
        }
        Some(Self { current, prev })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AccountHistory {
    platform: History,
    email: History,
    username: History,
    password: History,
    tags: History,
    survived: Vec<[u8; REV_LEN]>,
}

impl AccountHistory {
    fn fresh() -> Result<Self> {
        Ok(Self {
            platform: History::fresh()?,
            email: History::fresh()?,
            username: History::fresh()?,
            password: History::fresh()?,
            tags: History::fresh()?,
            survived: Vec::new(),
        })
    }

    fn encode(&self) -> [u8; ACCOUNT_HISTORY_LEN] {
        let mut out = [0u8; ACCOUNT_HISTORY_LEN];
        let mut at = 0;
        out[at] = HISTORY_FORMAT;
        at += 1;
        for h in [
            &self.platform,
            &self.email,
            &self.username,
            &self.password,
            &self.tags,
        ] {
            out[at..at + HISTORY_LEN].copy_from_slice(&h.encode());
            at += HISTORY_LEN;
        }
        let count = self.survived.len().min(SURVIVED_MAX);
        out[at] = count as u8;
        at += 1;
        for (i, rev) in self.survived.iter().take(count).enumerate() {
            let start = at + i * REV_LEN;
            out[start..start + REV_LEN].copy_from_slice(rev);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != ACCOUNT_HISTORY_LEN || bytes[0] != HISTORY_FORMAT {
            return None;
        }
        let mut at = 1;
        let platform = History::decode(&bytes[at..at + HISTORY_LEN])?;
        at += HISTORY_LEN;
        let email = History::decode(&bytes[at..at + HISTORY_LEN])?;
        at += HISTORY_LEN;
        let username = History::decode(&bytes[at..at + HISTORY_LEN])?;
        at += HISTORY_LEN;
        let password = History::decode(&bytes[at..at + HISTORY_LEN])?;
        at += HISTORY_LEN;
        let tags = History::decode(&bytes[at..at + HISTORY_LEN])?;
        at += HISTORY_LEN;
        let count = bytes[at] as usize;
        at += 1;
        if count > SURVIVED_MAX {
            return None;
        }
        let mut survived = Vec::with_capacity(count);
        for i in 0..count {
            let start = at + i * REV_LEN;
            let rev: [u8; REV_LEN] = bytes[start..start + REV_LEN].try_into().ok()?;
            survived.push(rev);
        }
        Some(Self {
            platform,
            email,
            username,
            password,
            tags,
            survived,
        })
    }

    fn encode_deleted(&self, delete_rev: [u8; REV_LEN]) -> [u8; DELETED_HISTORY_LEN] {
        let mut out = [0u8; DELETED_HISTORY_LEN];
        let mut at = 0;
        out[at] = HISTORY_FORMAT;
        at += 1;
        for h in [
            &self.platform,
            &self.email,
            &self.username,
            &self.password,
            &self.tags,
        ] {
            out[at..at + HISTORY_LEN].copy_from_slice(&h.encode());
            at += HISTORY_LEN;
        }
        out[at..at + REV_LEN].copy_from_slice(&delete_rev);
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SecretHistory {
    name: History,
    key: History,
    value: History,
    tags: History,
    survived: Vec<[u8; REV_LEN]>,
}

impl SecretHistory {
    fn fresh() -> Result<Self> {
        Ok(Self {
            name: History::fresh()?,
            key: History::fresh()?,
            value: History::fresh()?,
            tags: History::fresh()?,
            survived: Vec::new(),
        })
    }

    fn encode(&self) -> [u8; SECRET_HISTORY_LEN] {
        let mut out = [0u8; SECRET_HISTORY_LEN];
        let mut at = 0;
        out[at] = HISTORY_FORMAT;
        at += 1;
        for h in [&self.name, &self.key, &self.value, &self.tags] {
            out[at..at + HISTORY_LEN].copy_from_slice(&h.encode());
            at += HISTORY_LEN;
        }
        let count = self.survived.len().min(SURVIVED_MAX);
        out[at] = count as u8;
        at += 1;
        for (i, rev) in self.survived.iter().take(count).enumerate() {
            let start = at + i * REV_LEN;
            out[start..start + REV_LEN].copy_from_slice(rev);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != SECRET_HISTORY_LEN || bytes[0] != HISTORY_FORMAT {
            return None;
        }
        let mut at = 1;
        let name = History::decode(&bytes[at..at + HISTORY_LEN])?;
        at += HISTORY_LEN;
        let key = History::decode(&bytes[at..at + HISTORY_LEN])?;
        at += HISTORY_LEN;
        let value = History::decode(&bytes[at..at + HISTORY_LEN])?;
        at += HISTORY_LEN;
        let tags = History::decode(&bytes[at..at + HISTORY_LEN])?;
        at += HISTORY_LEN;
        let count = bytes[at] as usize;
        at += 1;
        if count > SURVIVED_MAX {
            return None;
        }
        let mut survived = Vec::with_capacity(count);
        for i in 0..count {
            let start = at + i * REV_LEN;
            let rev: [u8; REV_LEN] = bytes[start..start + REV_LEN].try_into().ok()?;
            survived.push(rev);
        }
        Some(Self {
            name,
            key,
            value,
            tags,
            survived,
        })
    }

    fn encode_deleted(&self, delete_rev: [u8; REV_LEN]) -> [u8; DELETED_SECRET_HISTORY_LEN] {
        let mut out = [0u8; DELETED_SECRET_HISTORY_LEN];
        let mut at = 0;
        out[at] = HISTORY_FORMAT;
        at += 1;
        for h in [&self.name, &self.key, &self.value, &self.tags] {
            out[at..at + HISTORY_LEN].copy_from_slice(&h.encode());
            at += HISTORY_LEN;
        }
        out[at..at + REV_LEN].copy_from_slice(&delete_rev);
        out
    }
}

#[derive(Clone)]
struct TagEntry {
    id: TagId,
    name: Zeroizing<String>,
    history: History,
}

#[derive(Clone)]
struct DeletedTag {
    id: TagId,
    delete_rev: [u8; REV_LEN],
}

#[derive(Clone, Default)]
struct TagRegistry {
    entries: Vec<TagEntry>,
    deleted: Vec<DeletedTag>,
}

impl TagRegistry {
    fn encode(&self) -> Result<Zeroizing<Vec<u8>>> {
        let mut out = Zeroizing::new(Vec::new());
        out.push(TAG_REGISTRY_FORMAT);
        let count: u32 = self
            .entries
            .len()
            .try_into()
            .map_err(|_| Error::Invalid("Too many tags."))?;
        out.extend_from_slice(&count.to_le_bytes());
        for entry in &self.entries {
            let name_bytes = entry.name.as_bytes();
            let name_len: u16 = name_bytes
                .len()
                .try_into()
                .map_err(|_| Error::Invalid("Tag name is too long."))?;
            out.extend_from_slice(&entry.id);
            out.extend_from_slice(&entry.history.encode());
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(name_bytes);
        }
        let deleted_count: u32 = self
            .deleted
            .len()
            .try_into()
            .map_err(|_| Error::Invalid("Too many deleted tags."))?;
        out.extend_from_slice(&deleted_count.to_le_bytes());
        for del in &self.deleted {
            out.extend_from_slice(&del.id);
            out.extend_from_slice(&del.delete_rev);
        }
        Ok(out)
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let mut at = 0;
        if *bytes.get(at)? != TAG_REGISTRY_FORMAT {
            return None;
        }
        at += 1;
        let count = u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
        at += 4;
        if count > MAX_TAGS_TOTAL {
            return None;
        }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let id: TagId = bytes.get(at..at + 16)?.try_into().ok()?;
            at += 16;
            let history = History::decode(bytes.get(at..at + HISTORY_LEN)?)?;
            at += HISTORY_LEN;
            let name_len = u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as usize;
            at += 2;
            let name_bytes = bytes.get(at..at + name_len)?;
            at += name_len;
            let name = std::str::from_utf8(name_bytes).ok()?;
            entries.push(TagEntry {
                id,
                name: Zeroizing::new(name.to_owned()),
                history,
            });
        }
        let deleted_count = u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
        at += 4;
        if deleted_count.checked_mul(16 + REV_LEN) != Some(bytes.len() - at) {
            return None;
        }
        let mut deleted = Vec::with_capacity(deleted_count);
        for _ in 0..deleted_count {
            let id: TagId = bytes.get(at..at + 16)?.try_into().ok()?;
            at += 16;
            let delete_rev: [u8; REV_LEN] = bytes.get(at..at + REV_LEN)?.try_into().ok()?;
            at += REV_LEN;
            deleted.push(DeletedTag { id, delete_rev });
        }
        if at != bytes.len() {
            return None;
        }
        Some(Self { entries, deleted })
    }

    fn public_tags(&self) -> Vec<Tag> {
        let mut tags: Vec<Tag> = self
            .entries
            .iter()
            .map(|e| Tag {
                id: e.id,
                name: e.name.clone(),
            })
            .collect();
        tags.sort_by_cached_key(|t| normalise(&t.name));
        tags
    }

    fn find_by_name(&self, name: &str) -> Option<&TagEntry> {
        let needle = normalise(name);
        self.entries.iter().find(|e| normalise(&e.name) == needle)
    }

    fn find_by_id_mut(&mut self, id: &TagId) -> Option<&mut TagEntry> {
        self.entries.iter_mut().find(|e| &e.id == id)
    }
}

fn encode_tags(ids: &[TagId]) -> Result<[u8; TAGS_PLAIN_LEN]> {
    if ids.len() > MAX_TAGS_PER_ACCOUNT {
        return Err(Error::Invalid("An account can have at most 10 tags."));
    }
    let mut out = [0u8; TAGS_PLAIN_LEN];
    out[0] = ids.len() as u8;
    for (i, id) in ids.iter().enumerate() {
        let start = 1 + i * 16;
        out[start..start + 16].copy_from_slice(id);
    }
    Ok(out)
}

fn decode_tags(bytes: &[u8]) -> Option<Vec<TagId>> {
    if bytes.len() != TAGS_PLAIN_LEN {
        return None;
    }
    let count = bytes[0] as usize;
    if count > MAX_TAGS_PER_ACCOUNT {
        return None;
    }
    let mut ids = Vec::with_capacity(count);
    for i in 0..count {
        let start = 1 + i * 16;
        let id: TagId = bytes[start..start + 16].try_into().ok()?;
        ids.push(id);
    }
    Some(ids)
}

fn encode_key_history(history: &History) -> [u8; KEY_HISTORY_LEN] {
    let mut out = [0u8; KEY_HISTORY_LEN];
    out[0] = KEY_HISTORY_FORMAT;
    out[1..KEY_HISTORY_LEN].copy_from_slice(&history.encode());
    out
}

fn decode_key_history(bytes: &[u8]) -> Option<History> {
    if bytes.len() != KEY_HISTORY_LEN || bytes[0] != KEY_HISTORY_FORMAT {
        return None;
    }
    History::decode(&bytes[1..KEY_HISTORY_LEN])
}

fn validate_tag_name(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let chars = trimmed.chars().count();
    if chars == 0 {
        return Err(Error::Invalid("Enter a tag name."));
    }
    if chars > MAX_TAG_CHARS {
        return Err(Error::Invalid("Tag names must be 32 characters or fewer."));
    }
    Ok(trimmed.to_owned())
}

fn tags_set_eq(a: &[TagId], b: &[TagId]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().all(|id| b.contains(id))
}

fn validate_secret_name(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let chars = trimmed.chars().count();
    if chars == 0 {
        return Err(Error::Invalid("Enter a name."));
    }
    if chars > MAX_SECRET_NAME_CHARS {
        return Err(Error::Invalid("Names must be 100 characters or fewer."));
    }
    Ok(trimmed.to_owned())
}

fn validate_secret_key(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > MAX_SECRET_KEY_CHARS {
        return Err(Error::Invalid("Keys must be 100 characters or fewer."));
    }
    Ok(trimmed.to_owned())
}

fn validate_secret_value(raw: &[u8]) -> Result<&str> {
    if raw.is_empty() {
        return Err(Error::Invalid("Enter a value."));
    }
    let text =
        std::str::from_utf8(raw).map_err(|_| Error::Invalid("Value must be valid UTF-8."))?;
    if text.contains('\r') || text.contains('\n') {
        return Err(Error::Invalid("Values must be a single line."));
    }
    if text.chars().count() > MAX_SECRET_VALUE_CHARS {
        return Err(Error::Invalid("Values must be 4096 characters or fewer."));
    }
    Ok(text)
}

fn encode_secret_value(level: SecretLevel, value: &[u8]) -> SecretBuf {
    let mut out = SecretBuf::zeroed(1 + value.len());
    let slice = out.as_mut_slice();
    slice[0] = level.as_byte();
    slice[1..].copy_from_slice(value);
    out
}

fn decode_secret_value(plain: &SecretBuf) -> Result<(SecretLevel, &[u8])> {
    let bytes = plain.as_slice();
    let (&level_byte, rest) = bytes.split_first().ok_or(Error::Corrupt)?;
    let _ = std::str::from_utf8(rest).map_err(|_| Error::Corrupt)?;
    Ok((SecretLevel::from_byte(level_byte), rest))
}

fn sort_secrets(secrets: &mut [SecretEntry]) {
    secrets.sort_by_cached_key(|s| (normalise(&s.name), normalise(&s.key)));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CacheKind {
    Password,
    Secret,
}

/// At most one plaintext at a time, wiped when it expires or is replaced.
struct PlaintextCache {
    kind: CacheKind,
    id: [u8; 16],
    plaintext: SecretBuf,
    expires_ms: u64,
}

struct Unlocked {
    key: SecretBuf,
    accounts: Vec<Account>,
    secrets: Vec<SecretEntry>,
    malformed_rows: usize,
    registry: TagRegistry,
    tags_sorted: Vec<Tag>,
    settings: Settings,
    os_lock: bool,
    generator: GeneratorOptions,
    cache: Option<PlaintextCache>,
    decryptions: u64,
}

pub struct Vault {
    conn: Connection,
    header: UnlockRequest,
    ui_prefs: UiPrefs,
    unlocked: Option<Unlocked>,
}

fn aad(vault_id: &[u8; 16], field: &str, id: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(32 + field.len() + id.len());
    out.extend_from_slice(b"apocra/v1/");
    out.extend_from_slice(field.as_bytes());
    out.push(0);
    out.extend_from_slice(vault_id);
    out.extend_from_slice(id);
    out
}

fn wrap_aad(vault_id: &[u8; 16], salt: &[u8; SALT_LEN], kdf: KdfParams) -> Vec<u8> {
    let mut id = salt.to_vec();
    for v in [kdf.m_kib, kdf.t, kdf.p] {
        id.extend_from_slice(&v.to_le_bytes());
    }
    aad(vault_id, "wrapped-key", &id)
}

fn account_ref(id: &AccountId) -> AccountRef {
    AccountRef::new(id)
}

fn derive_key(master: &[u8], salt: &[u8], kdf: KdfParams) -> Result<SecretBuf> {
    observe::emit(|| Event::KeyDerivationStarted { kdf });
    let started = Instant::now();
    let key = crypto::derive_key(master, salt, kdf)?;
    observe::emit(|| Event::KeyDerived {
        took: started.elapsed(),
    });
    Ok(key)
}

/// [`crypto::seal`], reported to any observer.
fn seal(
    key: &SecretBuf,
    aad: &[u8],
    field: &'static str,
    account: Option<&AccountId>,
    plaintext: &[u8],
) -> Result<Vec<u8>> {
    let started = Instant::now();
    let blob = crypto::seal(key, aad, plaintext)?;
    observe::emit(|| Event::Encrypted {
        field,
        account: account.map(account_ref),
        ciphertext: Blob::of_stored(&blob),
        took: started.elapsed(),
    });
    Ok(blob)
}

/// [`crypto::open`], reported to any observer.
fn open(
    key: &SecretBuf,
    aad: &[u8],
    field: &'static str,
    account: Option<&AccountId>,
    blob: &[u8],
) -> Result<SecretBuf> {
    let started = Instant::now();
    let result = crypto::open(key, aad, blob);
    observe::emit(|| {
        let account = account.map(account_ref);
        let ciphertext = Blob::of_stored(blob);
        if result.is_ok() {
            Event::Decrypted {
                field,
                account,
                ciphertext,
                took: started.elapsed(),
            }
        } else {
            Event::AuthenticationFailed {
                field,
                account,
                ciphertext,
            }
        }
    });
    result
}

fn wipe_cache(state: &mut Unlocked, reason: &'static str) {
    if state.cache.take().is_some() {
        observe::emit(|| Event::CacheWiped { reason });
    }
}

pub(crate) fn check_master(master: &[u8]) -> Result<()> {
    let chars = std::str::from_utf8(master)
        .map(|s| s.chars().count())
        .unwrap_or(master.len());
    if chars < MIN_MASTER_CHARS {
        return Err(Error::Invalid(
            "The master password must be at least 8 characters.",
        ));
    }
    Ok(())
}

pub(crate) fn open_connection(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    // secure_delete zeroes freed pages, so removed ciphertext does not linger.
    // trusted_schema keeps a tampered schema from running functions.
    conn.execute_batch(
        "PRAGMA trusted_schema = OFF;
         PRAGMA secure_delete = ON;
         PRAGMA synchronous = FULL;
         PRAGMA temp_store = MEMORY;",
    )?;
    Ok(conn)
}

fn reject_vault(reason: &'static str, err: Error) -> Error {
    observe::emit(|| Event::VaultRejected { reason });
    err
}

/// Maps corruption and unreadable-database errors to `UnsupportedFormat`.
/// Other errors (such as busy or I/O failures) keep their real cause.
pub(crate) fn classify_db_error(e: Error) -> Error {
    match e {
        Error::Db(rusqlite::Error::SqliteFailure(f, _))
            if matches!(f.code, ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) =>
        {
            reject_vault("not a database or corrupt", Error::UnsupportedFormat)
        }
        other => other,
    }
}

/// Collapses runs of ASCII whitespace. None of [`SCHEMA`] has string literals,
/// so text that matches it afterwards means the same thing.
fn squash(sql: &str) -> String {
    sql.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
}

/// Requires exactly [`SCHEMA`]. Runs before anything reads a table.
fn verify_schema(conn: &Connection) -> Result<()> {
    let read = || -> rusqlite::Result<Vec<(String, String, Option<String>)>> {
        let mut stmt = conn.prepare("SELECT type, name, sql FROM sqlite_master")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        // One more than expected is enough to refuse, however many there are.
        rows.take(SCHEMA.len() + 1).collect()
    };
    let unexpected = || reject_vault("unexpected schema", Error::UnsupportedFormat);
    let found = match read() {
        Ok(found) => found,
        // Text that isn't UTF-8, or a value of the wrong type.
        Err(
            rusqlite::Error::FromSqlConversionFailure(..)
            | rusqlite::Error::InvalidColumnType(..)
            | rusqlite::Error::Utf8Error(..),
        ) => return Err(unexpected()),
        Err(e) => return Err(classify_db_error(e.into())),
    };
    let matches = found.len() == SCHEMA.len()
        && SCHEMA.iter().all(|(table, sql)| {
            found.iter().any(|(kind, name, stored)| {
                kind == "table"
                    && name == table
                    && stored.as_deref().is_some_and(|s| squash(s) == squash(sql))
            })
        });
    if matches { Ok(()) } else { Err(unexpected()) }
}

const MAX_WRAPPED_KEY_LEN: i64 = 1024;
const SIDECARS: [&str; 3] = ["-journal", "-wal", "-shm"];

fn sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn path_present(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn value_as_blob(value: rusqlite::types::Value) -> Option<Vec<u8>> {
    match value {
        rusqlite::types::Value::Blob(bytes) => Some(bytes),
        _ => None,
    }
}

/// Renames an invalid vault file (and its rollback journal, WAL, and SHM
/// sidecars if present) aside without overwriting any existing file or symlink.
pub fn set_aside(path: &Path, stamp: &str) -> Result<PathBuf> {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(Error::Invalid("Invalid vault path."))?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let src_sidecars: Vec<PathBuf> = SIDECARS
        .iter()
        .map(|s| parent.join(format!("{file_name}{s}")))
        .collect();

    let mut suffix = 1u32;
    let (dest, dest_sidecars) = loop {
        let name = if suffix == 1 {
            format!("{file_name}.invalid-{stamp}")
        } else {
            format!("{file_name}.invalid-{stamp}-{suffix}")
        };
        let candidate = parent.join(&name);
        let candidates: Vec<PathBuf> = SIDECARS
            .iter()
            .map(|s| parent.join(format!("{name}{s}")))
            .collect();
        let mut occupied = path_present(&candidate)?;
        if !occupied {
            for c in &candidates {
                if path_present(c)? {
                    occupied = true;
                    break;
                }
            }
        }
        if !occupied {
            break (candidate, candidates);
        }
        suffix = suffix
            .checked_add(1)
            .ok_or(Error::Invalid("Too many set-aside vaults."))?;
    };

    std::fs::rename(path, &dest)?;
    let mut moved: Vec<(PathBuf, PathBuf)> = vec![(path.to_path_buf(), dest.clone())];
    for (src, dst) in src_sidecars.iter().zip(dest_sidecars.iter()) {
        if path_present(src)? {
            if let Err(err) = std::fs::rename(src, dst) {
                for (orig, target) in moved.into_iter().rev() {
                    let _ = std::fs::rename(target, orig);
                }
                return Err(err.into());
            }
            moved.push((src.clone(), dst.clone()));
        }
    }
    observe::emit(|| Event::VaultSetAside);
    Ok(dest)
}

fn put_meta(conn: &Connection, key: &'static str, value: &[u8]) -> Result<()> {
    put_meta_logged(conn, key, key, value)
}

fn put_meta_logged(
    conn: &Connection,
    key: &'static str,
    target: &'static str,
    value: &[u8],
) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    observe::emit(|| Event::DbWrite {
        operation: "UPSERT",
        target,
        account: None,
        bytes: value.len(),
    });
    Ok(())
}

fn get_meta(conn: &Connection, key: &'static str) -> Result<Option<Vec<u8>>> {
    get_meta_logged(conn, key, key)
}

fn get_meta_logged(
    conn: &Connection,
    key: &'static str,
    target: &'static str,
) -> Result<Option<Vec<u8>>> {
    let value: Option<Vec<u8>> = conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?;
    observe::emit(|| Event::DbRead {
        target,
        account: None,
        value: value.as_deref().map(Blob::of_stored),
    });
    Ok(value)
}

/// For records that have a default. Of the wrong type is damaged, so the
/// default applies: it must not stop the vault opening.
fn get_optional_meta(conn: &Connection, key: &'static str) -> Result<Option<Vec<u8>>> {
    match get_meta(conn, key) {
        Err(Error::Db(rusqlite::Error::InvalidColumnType(..))) => Ok(None),
        other => other,
    }
}

/// What [`Vault::set_pending_password`] replaced, still sealed, so that a copy
/// that failed can put it back.
#[derive(Debug)]
pub struct Replaced(Option<Vec<u8>>);

const PENDING_KEY: &str = "generator_pending";

/// The sealed pending record, unless it is too large or of the wrong type to be
/// genuine: then `Some(None)`, without reading it.
fn get_sealed_pending(conn: &Connection) -> Result<Option<Option<Vec<u8>>>> {
    let found: Option<Option<Vec<u8>>> = conn
        .query_row(
            "SELECT CASE WHEN typeof(value) = 'blob' AND length(value) <= ?2 THEN value END
             FROM meta WHERE key = ?1",
            params![PENDING_KEY, pending::MAX_SEALED as i64],
            |r| r.get(0),
        )
        .optional()?;
    observe::emit(|| Event::DbRead {
        target: PENDING_KEY,
        account: None,
        value: found
            .as_ref()
            .and_then(Option::as_deref)
            .map(Blob::of_stored),
    });
    Ok(found)
}

fn clear_pending(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM meta WHERE key = ?1", [PENDING_KEY])?;
    observe::emit(|| Event::DbWrite {
        operation: "DELETE",
        target: PENDING_KEY,
        account: None,
        bytes: 0,
    });
    Ok(())
}

fn require_meta<const N: usize>(conn: &Connection, key: &'static str) -> Result<[u8; N]> {
    match get_meta(conn, key) {
        Ok(Some(v)) => v
            .try_into()
            .ok()
            .ok_or_else(|| reject_vault("missing or invalid header", Error::UnsupportedFormat)),
        Ok(None) | Err(Error::Db(rusqlite::Error::InvalidColumnType(..))) => Err(reject_vault(
            "missing or invalid header",
            Error::UnsupportedFormat,
        )),
        Err(e) => Err(e),
    }
}

fn kdf_bytes(kdf: KdfParams) -> [u8; 12] {
    let mut out = [0u8; 12];
    out[0..4].copy_from_slice(&kdf.m_kib.to_le_bytes());
    out[4..8].copy_from_slice(&kdf.t.to_le_bytes());
    out[8..12].copy_from_slice(&kdf.p.to_le_bytes());
    out
}

fn kdf_from_bytes(b: [u8; 12]) -> KdfParams {
    let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    KdfParams {
        m_kib: word(0),
        t: word(4),
        p: word(8),
    }
}

fn sort_accounts(accounts: &mut [Account]) {
    accounts.sort_by_cached_key(|a| {
        (
            normalise(&a.platform),
            normalise(&a.email),
            normalise(&a.username),
        )
    });
}

fn check_duplicates(accounts: &[Account], preferred_id: Option<&AccountId>) -> Result<()> {
    let mut by_email: HashMap<(String, String), AccountId> = HashMap::new();
    let mut by_user: HashMap<(String, String), AccountId> = HashMap::new();

    for acct in accounts {
        if acct.damaged {
            continue;
        }
        let platform = normalise(&acct.platform);
        let email = normalise(&acct.email);
        if !email.is_empty() {
            let key = (platform, email);
            if let Some(&prev) = by_email.get(&key) {
                let existing = if preferred_id == Some(&prev) {
                    acct.id
                } else {
                    prev
                };
                return Err(Error::Duplicate {
                    existing,
                    reason: DuplicateReason::SameEmail,
                });
            }
            by_email.insert(key, acct.id);
        } else {
            let username = normalise(&acct.username);
            let reason = if username.is_empty() {
                DuplicateReason::NoIdentifier
            } else {
                DuplicateReason::SameUsername
            };
            let key = (platform, username);
            if let Some(&prev) = by_user.get(&key) {
                let existing = if preferred_id == Some(&prev) {
                    acct.id
                } else {
                    prev
                };
                return Err(Error::Duplicate { existing, reason });
            }
            by_user.insert(key, acct.id);
        }
    }
    Ok(())
}

fn find_existing_spelling<'a>(
    accounts: &'a [Account],
    field: Field,
    value: &str,
    exclude: Option<&AccountId>,
) -> Option<&'a str> {
    let needle = normalise(value);
    if needle.is_empty() {
        return None;
    }
    accounts
        .iter()
        .filter(|a| !a.damaged && exclude != Some(&a.id))
        .find_map(|a| {
            let candidate = match field {
                Field::Platform => a.platform.as_str(),
                Field::Email => a.email.as_str(),
            };
            (normalise(candidate) == needle).then_some(candidate)
        })
}

fn resolve_tags_for_save(
    registry: &TagRegistry,
    raw_names: &[&str],
) -> Result<(Vec<TagId>, TagRegistry, bool)> {
    let mut next_registry = registry.clone();
    let mut registry_changed = false;
    let mut ids: Vec<TagId> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for raw in raw_names {
        let name = validate_tag_name(raw)?;
        let key = normalise(&name);
        if !seen.insert(key) {
            continue;
        }
        if let Some(existing) = next_registry.find_by_name(&name) {
            ids.push(existing.id);
        } else {
            if next_registry.entries.len() >= MAX_TAGS_TOTAL {
                return Err(Error::Invalid("You can have at most 100 tags."));
            }
            let id: TagId = crypto::random_bytes()?;
            next_registry.entries.push(TagEntry {
                id,
                name: Zeroizing::new(name),
                history: History::fresh()?,
            });
            ids.push(id);
            registry_changed = true;
        }
    }

    if ids.len() > MAX_TAGS_PER_ACCOUNT {
        return Err(Error::Invalid("An account can have at most 10 tags."));
    }
    Ok((ids, next_registry, registry_changed))
}

impl Vault {
    pub fn exists(path: &Path) -> bool {
        path.is_file()
    }

    /// Creates a new vault and leaves it unlocked.
    pub fn create(path: &Path, master: &[u8]) -> Result<Self> {
        Self::create_with_kdf(path, master, KdfParams::DEFAULT)
    }

    /// As [`Vault::create`] with explicit KDF costs, so tests can run quickly.
    pub fn create_with_kdf(path: &Path, master: &[u8], kdf: KdfParams) -> Result<Self> {
        check_master(master)?;
        match std::fs::symlink_metadata(path) {
            Ok(_) => return Err(Error::AlreadyExists),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }

        let vault_id: [u8; 16] = crypto::random_bytes()?;
        let salt: [u8; SALT_LEN] = crypto::random_bytes()?;
        let key = crypto::random_key()?;
        let wrapping = derive_key(master, &salt, kdf)?;
        let wrapped_key = seal(
            &wrapping,
            &wrap_aad(&vault_id, &salt, kdf),
            "vault key",
            None,
            key.as_slice(),
        )?;
        let key_history = History::fresh()?;
        let key_history_ct = seal(
            &key,
            &aad(&vault_id, "key-history", &[]),
            "key-history",
            None,
            &encode_key_history(&key_history),
        )?;

        // Built under a temporary name and renamed once complete, so a crash
        // here can never leave a half-made file that blocks initial setup.
        let tmp = sidecar_path(path, ".creating");
        let remove_tmp = |tmp: &Path| {
            let _ = std::fs::remove_file(tmp);
            for s in SIDECARS {
                let _ = std::fs::remove_file(sidecar_path(tmp, s));
            }
        };
        remove_tmp(&tmp);
        let write_result = (|| -> Result<()> {
            let mut conn = open_connection(&tmp)?;
            let tx = conn.transaction()?;
            tx.execute_batch(&format!(
                "PRAGMA application_id = {APPLICATION_ID};
                 PRAGMA user_version = {SCHEMA_VERSION};"
            ))?;
            for (_, sql) in SCHEMA {
                tx.execute_batch(sql)?;
            }
            put_meta(&tx, "vault_id", &vault_id)?;
            put_meta(&tx, "salt", &salt)?;
            put_meta(&tx, "kdf", &kdf_bytes(kdf))?;
            put_meta(&tx, "wrapped_key", &wrapped_key)?;
            put_meta(&tx, "key_history", &key_history_ct)?;
            tx.commit()?;
            drop(conn);
            Ok(())
        })();
        if let Err(err) = write_result {
            remove_tmp(&tmp);
            return Err(err);
        }
        std::fs::rename(&tmp, path)?;

        let conn = open_connection(path)?;
        let key = VaultKey {
            key,
            vault_id,
            wrapped_key: wrapped_key.clone(),
        };
        let header = UnlockRequest {
            vault_id,
            salt,
            kdf,
            wrapped_key,
        };
        let mut vault = Self {
            conn,
            header,
            ui_prefs: UiPrefs::default(),
            unlocked: None,
        };
        observe::emit(|| Event::VaultCreated);
        vault.finish_unlock(key)?;
        Ok(vault)
    }

    /// Opens an existing vault, locked.
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Err(Error::NotFound);
        }
        let conn = open_connection(path).map_err(classify_db_error)?;
        let application_id: i32 = conn
            .query_row("PRAGMA application_id", [], |r| r.get(0))
            .map_err(|e| classify_db_error(e.into()))?;
        let version: i32 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| classify_db_error(e.into()))?;
        if application_id != APPLICATION_ID {
            return Err(reject_vault(
                "wrong application id",
                Error::UnsupportedFormat,
            ));
        }
        if version > SCHEMA_VERSION {
            return Err(reject_vault("newer schema version", Error::NewerVersion));
        }
        if version < SCHEMA_VERSION {
            return Err(reject_vault(
                "older schema version",
                Error::UnsupportedFormat,
            ));
        }
        verify_schema(&conn)?;
        let wrapped_key: Vec<u8> = conn
            .query_row(
                "SELECT CASE WHEN typeof(value) = 'blob' AND length(value) <= ?2 THEN value END
                 FROM meta WHERE key = ?1",
                params!["wrapped_key", MAX_WRAPPED_KEY_LEN],
                |r| r.get::<_, Option<Vec<u8>>>(0),
            )
            .optional()?
            .flatten()
            .ok_or_else(|| {
                reject_vault("missing or invalid wrapped key", Error::UnsupportedFormat)
            })?;
        observe::emit(|| Event::DbRead {
            target: "wrapped_key",
            account: None,
            value: Some(Blob::of_stored(&wrapped_key)),
        });
        let header = UnlockRequest {
            vault_id: require_meta(&conn, "vault_id")?,
            salt: require_meta(&conn, "salt")?,
            kdf: kdf_from_bytes(require_meta(&conn, "kdf")?)
                .validate()
                .map_err(|e| reject_vault("invalid kdf params", e))?,
            wrapped_key,
        };
        // Vaults made before these preferences existed have no row: defaults apply.
        let ui_prefs = get_optional_meta(&conn, "ui_prefs")?
            .and_then(|bytes| UiPrefs::decode(&bytes))
            .unwrap_or_default();
        observe::emit(|| Event::VaultOpened { prefs: ui_prefs });
        Ok(Self {
            conn,
            header,
            ui_prefs,
            unlocked: None,
        })
    }

    pub fn is_locked(&self) -> bool {
        self.unlocked.is_none()
    }

    pub fn unlock_request(&self) -> UnlockRequest {
        self.header.clone()
    }

    /// Unlocks on the calling thread. The UI splits this into
    /// [`UnlockRequest::derive`] on a worker and [`Vault::finish_unlock`].
    pub fn unlock(&mut self, master: &[u8]) -> Result<()> {
        let key = self.header.derive(master)?;
        self.finish_unlock(key)
    }

    pub fn finish_unlock(&mut self, key: VaultKey) -> Result<()> {
        if key.vault_id != self.header.vault_id || key.wrapped_key != self.header.wrapped_key {
            return Err(Error::KeyMismatch);
        }
        let key = key.key;
        let registry = self.load_tag_registry(&key)?;
        let known_ids: HashSet<TagId> = registry.entries.iter().map(|e| e.id).collect();
        let (accounts, malformed_accounts) = self.load_accounts(&key, &known_ids)?;
        let (secrets, malformed_secrets) = self.load_secrets(&key, &known_ids)?;
        let malformed_rows = malformed_accounts + malformed_secrets;
        // Damaged settings fall back to the defaults, which are the safe ones.
        let settings = get_optional_meta(&self.conn, "settings")?
            .and_then(|blob| open(&key, &self.settings_aad(), "settings", None, &blob).ok())
            .and_then(|plain| Settings::decode(plain.as_slice()))
            .unwrap_or_default();
        let os_lock = get_optional_meta(&self.conn, "os_lock")?
            .and_then(|blob| open(&key, &self.os_lock_aad(), "os-lock", None, &blob).ok())
            .is_none_or(|plain| settings::decode_os_lock(plain.as_slice()));
        let generator = get_optional_meta(&self.conn, "generator")?
            .and_then(|blob| open(&key, &self.generator_aad(), "generator", None, &blob).ok())
            .and_then(|plain| GeneratorOptions::decode(plain.as_slice()))
            .unwrap_or_default();
        let tags_sorted = registry.public_tags();
        observe::emit(|| Event::Unlocked {
            accounts: accounts.len(),
            damaged: accounts.iter().filter(|a| a.damaged).count(),
        });
        if malformed_rows > 0 {
            observe::emit(|| Event::MalformedRows {
                count: malformed_rows,
            });
        }
        self.unlocked = Some(Unlocked {
            key,
            accounts,
            secrets,
            malformed_rows,
            registry,
            tags_sorted,
            settings,
            os_lock,
            generator,
            cache: None,
            decryptions: 0,
        });
        Ok(())
    }

    /// Drops the key, the decrypted metadata and any cached plaintext. All are
    /// wiped by their destructors.
    pub fn lock(&mut self) {
        if let Some(state) = self.unlocked.take() {
            observe::emit(|| Event::Locked {
                accounts_wiped: state.accounts.len(),
                cached_plaintext_wiped: state.cache.is_some(),
            });
        }
    }

    fn state(&self) -> Result<&Unlocked> {
        self.unlocked.as_ref().ok_or(Error::Locked)
    }

    fn state_mut(&mut self) -> Result<&mut Unlocked> {
        self.unlocked.as_mut().ok_or(Error::Locked)
    }

    fn settings_aad(&self) -> Vec<u8> {
        aad(&self.header.vault_id, "settings", &[])
    }

    fn os_lock_aad(&self) -> Vec<u8> {
        aad(&self.header.vault_id, "os-lock", &[])
    }

    fn generator_aad(&self) -> Vec<u8> {
        aad(&self.header.vault_id, "generator", &[])
    }

    fn pending_aad(&self) -> Vec<u8> {
        aad(&self.header.vault_id, "generator-pending", &[])
    }

    fn tag_registry_aad(&self) -> Vec<u8> {
        aad(&self.header.vault_id, "tag-registry", &[])
    }

    fn key_history_aad(&self) -> Vec<u8> {
        aad(&self.header.vault_id, "key-history", &[])
    }

    fn field_aad(&self, field: &str, id: &AccountId) -> Vec<u8> {
        aad(&self.header.vault_id, field, id)
    }

    fn seal_field(
        &self,
        key: &SecretBuf,
        field: &'static str,
        id: &AccountId,
        plaintext: &[u8],
    ) -> Result<Vec<u8>> {
        seal(key, &self.field_aad(field, id), field, Some(id), plaintext)
    }

    fn seal_secret_field(
        &self,
        key: &SecretBuf,
        aad_field: &'static str,
        log_field: &'static str,
        id: &SecretId,
        plaintext: &[u8],
    ) -> Result<Vec<u8>> {
        seal(
            key,
            &self.field_aad(aad_field, id),
            log_field,
            Some(id),
            plaintext,
        )
    }

    fn open_secret_text(
        &self,
        key: &SecretBuf,
        aad_field: &'static str,
        log_field: &'static str,
        id: &SecretId,
        blob: &[u8],
    ) -> Result<Zeroizing<String>> {
        let plain = open(
            key,
            &self.field_aad(aad_field, id),
            log_field,
            Some(id),
            blob,
        )?;
        let text = std::str::from_utf8(plain.as_slice()).map_err(|_| Error::Corrupt)?;
        Ok(Zeroizing::new(text.to_owned()))
    }

    fn open_secret_tags(
        &self,
        key: &SecretBuf,
        id: &SecretId,
        blob: &[u8],
        known_ids: &HashSet<TagId>,
    ) -> Result<Vec<TagId>> {
        let plain = open(
            key,
            &self.field_aad("secret.tags", id),
            "secrets.tags",
            Some(id),
            blob,
        )?;
        let ids = decode_tags(plain.as_slice()).ok_or(Error::Corrupt)?;
        Ok(ids.into_iter().filter(|t| known_ids.contains(t)).collect())
    }

    fn open_text(
        &self,
        key: &SecretBuf,
        field: &'static str,
        id: &AccountId,
        blob: &[u8],
    ) -> Result<Zeroizing<String>> {
        let plain = open(key, &self.field_aad(field, id), field, Some(id), blob)?;
        let text = std::str::from_utf8(plain.as_slice()).map_err(|_| Error::Corrupt)?;
        Ok(Zeroizing::new(text.to_owned()))
    }

    fn open_tags(
        &self,
        key: &SecretBuf,
        id: &AccountId,
        blob: &[u8],
        known_ids: &HashSet<TagId>,
    ) -> Result<Vec<TagId>> {
        let plain = open(key, &self.field_aad("tags", id), "tags", Some(id), blob)?;
        let ids = decode_tags(plain.as_slice()).ok_or(Error::Corrupt)?;
        Ok(ids.into_iter().filter(|t| known_ids.contains(t)).collect())
    }

    fn load_tag_registry(&self, key: &SecretBuf) -> Result<TagRegistry> {
        let blob = match get_meta_logged(&self.conn, "tags", "meta.tags") {
            Ok(Some(blob)) => blob,
            Ok(None) | Err(Error::Db(rusqlite::Error::InvalidColumnType(..))) => {
                return Ok(TagRegistry::default());
            }
            Err(e) => return Err(e),
        };
        let Ok(plain) = open(key, &self.tag_registry_aad(), "tag-registry", None, &blob) else {
            return Ok(TagRegistry::default());
        };
        match TagRegistry::decode(plain.as_slice()) {
            Some(registry) => Ok(registry),
            None => {
                observe::emit(|| Event::AuthenticationFailed {
                    field: "tag-registry",
                    account: None,
                    ciphertext: Blob::of_stored(&blob),
                });
                Ok(TagRegistry::default())
            }
        }
    }

    fn seal_tag_registry(&self, key: &SecretBuf, registry: &TagRegistry) -> Result<Vec<u8>> {
        let plain = registry.encode()?;
        seal(key, &self.tag_registry_aad(), "tag-registry", None, &plain)
    }

    fn load_account_history(&self, key: &SecretBuf, id: &AccountId) -> Result<AccountHistory> {
        let blob: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT history FROM accounts WHERE id = ?1",
                [&id[..]],
                |r| r.get(0),
            )
            .optional()?;
        let Some(blob) = blob else {
            return AccountHistory::fresh();
        };
        observe::emit(|| Event::DbRead {
            target: "accounts.history",
            account: Some(account_ref(id)),
            value: Some(Blob::of_stored(&blob)),
        });
        match open(
            key,
            &self.field_aad("history", id),
            "history",
            Some(id),
            &blob,
        )
        .ok()
        .and_then(|plain| AccountHistory::decode(plain.as_slice()))
        {
            Some(h) => Ok(h),
            None => AccountHistory::fresh(),
        }
    }

    fn load_key_history(&self, key: &SecretBuf) -> Result<History> {
        let Some(blob) = get_meta(&self.conn, "key_history")? else {
            return History::fresh();
        };
        match open(key, &self.key_history_aad(), "key-history", None, &blob)
            .ok()
            .and_then(|plain| decode_key_history(plain.as_slice()))
        {
            Some(h) => Ok(h),
            None => History::fresh(),
        }
    }

    fn load_secret_history(&self, key: &SecretBuf, id: &SecretId) -> Result<SecretHistory> {
        let blob: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT history FROM secrets WHERE id = ?1",
                [&id[..]],
                |r| r.get(0),
            )
            .optional()?;
        let Some(blob) = blob else {
            return SecretHistory::fresh();
        };
        observe::emit(|| Event::DbRead {
            target: "secrets.history",
            account: Some(account_ref(id)),
            value: Some(Blob::of_stored(&blob)),
        });
        match open(
            key,
            &self.field_aad("secret.history", id),
            "secrets.history",
            Some(id),
            &blob,
        )
        .ok()
        .and_then(|plain| SecretHistory::decode(plain.as_slice()))
        {
            Some(h) => Ok(h),
            None => SecretHistory::fresh(),
        }
    }

    fn load_secrets(
        &self,
        key: &SecretBuf,
        known_tags: &HashSet<TagId>,
    ) -> Result<(Vec<SecretEntry>, usize)> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, key, value, tags FROM secrets")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, rusqlite::types::Value>(0)?,
                r.get::<_, rusqlite::types::Value>(1)?,
                r.get::<_, rusqlite::types::Value>(2)?,
                r.get::<_, rusqlite::types::Value>(3)?,
                r.get::<_, rusqlite::types::Value>(4)?,
            ))
        })?;
        let mut secrets = Vec::new();
        let mut malformed = 0;
        for row in rows {
            let (id, name, secret_key, value, tags) = row?;
            let Some(id) = value_as_blob(id).and_then(|b| SecretId::try_from(b).ok()) else {
                malformed += 1;
                continue;
            };
            let name = value_as_blob(name);
            let secret_key = value_as_blob(secret_key);
            let value = value_as_blob(value);
            let tags = value_as_blob(tags);
            observe::emit(|| Event::DbRead {
                target: "secrets.name",
                account: Some(account_ref(&id)),
                value: name.as_deref().map(Blob::of_stored),
            });
            observe::emit(|| Event::DbRead {
                target: "secrets.key",
                account: Some(account_ref(&id)),
                value: secret_key.as_deref().map(Blob::of_stored),
            });
            observe::emit(|| Event::DbRead {
                target: "secrets.value",
                account: Some(account_ref(&id)),
                value: value.as_deref().map(Blob::of_stored),
            });
            observe::emit(|| Event::DbRead {
                target: "secrets.tags",
                account: Some(account_ref(&id)),
                value: tags.as_deref().map(Blob::of_stored),
            });
            let damaged = || SecretEntry {
                id,
                name: Zeroizing::new(DAMAGED_PLACEHOLDER.to_owned()),
                key: Zeroizing::new(String::new()),
                level: SecretLevel::Secret,
                visible_value: None,
                tags: Vec::new(),
                damaged: true,
            };
            let entry = match (name, secret_key, value, tags) {
                (Some(name), Some(secret_key), Some(value), Some(tags)) => {
                    // Decrypt value into a SecretBuf only to read its level; wipe immediately
                    // when the entry is Hidden or Secret.
                    let opened_value = open(
                        key,
                        &self.field_aad("secret.value", &id),
                        "secrets.value",
                        Some(&id),
                        &value,
                    )
                    .and_then(|plain| {
                        let (level, rest) = decode_secret_value(&plain)?;
                        let visible = if level == SecretLevel::Visible {
                            let text = std::str::from_utf8(rest).map_err(|_| Error::Corrupt)?;
                            Some(Zeroizing::new(text.to_owned()))
                        } else {
                            None
                        };
                        Ok((level, visible))
                    });
                    match (
                        self.open_secret_text(key, "secret.name", "secrets.name", &id, &name),
                        self.open_secret_text(key, "secret.key", "secrets.key", &id, &secret_key),
                        opened_value,
                        self.open_secret_tags(key, &id, &tags, known_tags),
                    ) {
                        (Ok(name), Ok(secret_key), Ok((level, visible_value)), Ok(tags)) => {
                            SecretEntry {
                                id,
                                name,
                                key: secret_key,
                                level,
                                visible_value,
                                tags,
                                damaged: false,
                            }
                        }
                        _ => damaged(),
                    }
                }
                _ => damaged(),
            };
            secrets.push(entry);
        }
        sort_secrets(&mut secrets);
        Ok((secrets, malformed))
    }

    fn load_accounts(
        &self,
        key: &SecretBuf,
        known_tags: &HashSet<TagId>,
    ) -> Result<(Vec<Account>, usize)> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, platform, email, username, tags FROM accounts")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, rusqlite::types::Value>(0)?,
                r.get::<_, rusqlite::types::Value>(1)?,
                r.get::<_, rusqlite::types::Value>(2)?,
                r.get::<_, rusqlite::types::Value>(3)?,
                r.get::<_, rusqlite::types::Value>(4)?,
            ))
        })?;
        let mut accounts = Vec::new();
        let mut malformed = 0;
        for row in rows {
            let (id, platform, email, username, tags) = row?;
            let Some(id) = value_as_blob(id).and_then(|b| AccountId::try_from(b).ok()) else {
                malformed += 1;
                continue;
            };
            let platform = value_as_blob(platform);
            let email = value_as_blob(email);
            let username = value_as_blob(username);
            let tags = value_as_blob(tags);
            observe::emit(|| Event::DbRead {
                target: "accounts.platform",
                account: Some(account_ref(&id)),
                value: platform.as_deref().map(Blob::of_stored),
            });
            observe::emit(|| Event::DbRead {
                target: "accounts.email",
                account: Some(account_ref(&id)),
                value: email.as_deref().map(Blob::of_stored),
            });
            observe::emit(|| Event::DbRead {
                target: "accounts.username",
                account: Some(account_ref(&id)),
                value: username.as_deref().map(Blob::of_stored),
            });
            observe::emit(|| Event::DbRead {
                target: "accounts.tags",
                account: Some(account_ref(&id)),
                value: tags.as_deref().map(Blob::of_stored),
            });
            let damaged = || Account {
                id,
                platform: Zeroizing::new(DAMAGED_PLACEHOLDER.to_owned()),
                email: Zeroizing::new(String::new()),
                username: Zeroizing::new(String::new()),
                tags: Vec::new(),
                damaged: true,
            };
            // One damaged row must not lock the user out of all the others.
            let account = match (platform, email, username, tags) {
                (Some(platform), Some(email), Some(username), Some(tags)) => match (
                    self.open_text(key, "platform", &id, &platform),
                    self.open_text(key, "email", &id, &email),
                    self.open_text(key, "username", &id, &username),
                    self.open_tags(key, &id, &tags, known_tags),
                ) {
                    (Ok(platform), Ok(email), Ok(username), Ok(tags)) => Account {
                        id,
                        platform,
                        email,
                        username,
                        tags,
                        damaged: false,
                    },
                    _ => damaged(),
                },
                _ => damaged(),
            };
            accounts.push(account);
        }
        sort_accounts(&mut accounts);
        Ok((accounts, malformed))
    }

    /// Number of rows skipped during unlock because their id was not a 16-byte BLOB.
    /// Returns `0` while locked.
    pub fn malformed_row_count(&self) -> usize {
        self.unlocked.as_ref().map_or(0, |u| u.malformed_rows)
    }

    /// Accounts sorted by platform, email and username, ignoring case.
    pub fn accounts(&self) -> &[Account] {
        self.unlocked.as_ref().map_or(&[], |u| &u.accounts)
    }

    pub fn account(&self, id: &AccountId) -> Option<&Account> {
        self.accounts().iter().find(|a| &a.id == id)
    }

    /// Secret entries sorted by name and key, ignoring case.
    pub fn secrets(&self) -> &[SecretEntry] {
        self.unlocked.as_ref().map_or(&[], |u| &u.secrets)
    }

    pub fn secret(&self, id: &SecretId) -> Option<&SecretEntry> {
        self.secrets().iter().find(|s| &s.id == id)
    }

    /// Distinct non-empty platforms in use, sorted ignoring case.
    pub fn platforms(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for a in self.accounts().iter().filter(|a| !a.damaged) {
            let key = normalise(&a.platform);
            if !key.is_empty() && seen.insert(key) {
                out.push(a.platform.as_str().to_owned());
            }
        }
        out.sort_by_cached_key(|s| normalise(s));
        out
    }

    /// Distinct non-empty emails in use, sorted ignoring case.
    pub fn emails(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for a in self.accounts().iter().filter(|a| !a.damaged) {
            let key = normalise(&a.email);
            if !key.is_empty() && seen.insert(key) {
                out.push(a.email.as_str().to_owned());
            }
        }
        out.sort_by_cached_key(|s| normalise(s));
        out
    }

    /// All tags in the registry, sorted by name ignoring case.
    pub fn tags(&self) -> &[Tag] {
        self.unlocked.as_ref().map_or(&[], |u| &u.tags_sorted)
    }

    /// Number of other non-damaged accounts sharing this account's platform or email.
    pub fn others_sharing(&self, id: &AccountId, field: Field) -> usize {
        let Some(target) = self.account(id) else {
            return 0;
        };
        if target.damaged {
            return 0;
        }
        let needle = match field {
            Field::Platform => normalise(&target.platform),
            Field::Email => normalise(&target.email),
        };
        if needle.is_empty() {
            return 0;
        }
        self.accounts()
            .iter()
            .filter(|a| {
                !a.damaged
                    && &a.id != id
                    && match field {
                        Field::Platform => normalise(&a.platform) == needle,
                        Field::Email => normalise(&a.email) == needle,
                    }
            })
            .count()
    }

    pub fn add_tag(&mut self, name: &str) -> Result<TagId> {
        let name = validate_tag_name(name)?;
        let state = self.state()?;
        if state.registry.find_by_name(&name).is_some() {
            return Err(Error::Invalid("A tag with that name already exists."));
        }
        if state.registry.entries.len() >= MAX_TAGS_TOTAL {
            return Err(Error::Invalid("You can have at most 100 tags."));
        }
        let id: TagId = crypto::random_bytes()?;
        let mut next_registry = state.registry.clone();
        next_registry.entries.push(TagEntry {
            id,
            name: Zeroizing::new(name),
            history: History::fresh()?,
        });
        let reg_ct = self.seal_tag_registry(&state.key, &next_registry)?;
        put_meta_logged(&self.conn, "tags", "meta.tags", &reg_ct)?;

        let state = self.state_mut()?;
        state.tags_sorted = next_registry.public_tags();
        state.registry = next_registry;
        Ok(id)
    }

    pub fn rename_tag(&mut self, id: &TagId, name: &str) -> Result<()> {
        let name = validate_tag_name(name)?;
        let state = self.state()?;
        let Some(existing) = state.registry.entries.iter().find(|e| &e.id == id) else {
            return Err(Error::NotFound);
        };
        let key = normalise(&name);
        if state
            .registry
            .entries
            .iter()
            .any(|e| &e.id != id && normalise(&e.name) == key)
        {
            return Err(Error::Invalid("A tag with that name already exists."));
        }
        let mut next_registry = state.registry.clone();
        if let Some(entry) = next_registry.find_by_id_mut(id) {
            if entry.name.as_str() != name {
                entry.name = Zeroizing::new(name);
                entry.history.bump()?;
            } else if existing.name.as_str() == name {
                return Ok(());
            }
        }
        let reg_ct = self.seal_tag_registry(&state.key, &next_registry)?;
        put_meta_logged(&self.conn, "tags", "meta.tags", &reg_ct)?;

        let state = self.state_mut()?;
        state.tags_sorted = next_registry.public_tags();
        state.registry = next_registry;
        Ok(())
    }

    /// Removes a tag from the registry and from all accounts and secrets without
    /// adding new field revisions, in one transaction.
    pub fn delete_tag(&mut self, id: &TagId) -> Result<()> {
        let state = self.state()?;
        if !state.registry.entries.iter().any(|e| &e.id == id) {
            return Err(Error::NotFound);
        }
        let mut next_registry = state.registry.clone();
        next_registry.entries.retain(|e| &e.id != id);
        next_registry.deleted.push(DeletedTag {
            id: *id,
            delete_rev: crypto::random_bytes()?,
        });

        let mut next_accounts = state.accounts.clone();
        let mut tag_updates: Vec<(AccountId, Vec<u8>)> = Vec::new();
        for acct in &mut next_accounts {
            if acct.tags.contains(id) {
                acct.tags.retain(|t| t != id);
                let plain = encode_tags(&acct.tags)?;
                let ct = self.seal_field(&state.key, "tags", &acct.id, &plain)?;
                tag_updates.push((acct.id, ct));
            }
        }
        let mut next_secrets = state.secrets.clone();
        let mut secret_tag_updates: Vec<(SecretId, Vec<u8>)> = Vec::new();
        for sec in &mut next_secrets {
            if sec.tags.contains(id) {
                sec.tags.retain(|t| t != id);
                let plain = encode_tags(&sec.tags)?;
                let ct = self.seal_secret_field(
                    &state.key,
                    "secret.tags",
                    "secrets.tags",
                    &sec.id,
                    &plain,
                )?;
                secret_tag_updates.push((sec.id, ct));
            }
        }
        let reg_ct = self.seal_tag_registry(&state.key, &next_registry)?;

        let tx = self.conn.transaction()?;
        for (acct_id, ct) in &tag_updates {
            tx.execute(
                "UPDATE accounts SET tags = ?2 WHERE id = ?1",
                params![&acct_id[..], ct],
            )?;
            observe::emit(|| Event::DbWrite {
                operation: "UPDATE",
                target: "accounts.tags",
                account: Some(account_ref(acct_id)),
                bytes: ct.len(),
            });
        }
        for (sec_id, ct) in &secret_tag_updates {
            tx.execute(
                "UPDATE secrets SET tags = ?2 WHERE id = ?1",
                params![&sec_id[..], ct],
            )?;
            observe::emit(|| Event::DbWrite {
                operation: "UPDATE",
                target: "secrets.tags",
                account: Some(account_ref(sec_id)),
                bytes: ct.len(),
            });
        }
        put_meta_logged(&tx, "tags", "meta.tags", &reg_ct)?;
        tx.commit()?;

        let state = self.state_mut()?;
        state.accounts = next_accounts;
        state.secrets = next_secrets;
        state.tags_sorted = next_registry.public_tags();
        state.registry = next_registry;
        Ok(())
    }

    pub fn add_account(&mut self, draft: AccountDraft<'_>) -> Result<AccountId> {
        self.add_account_inner(draft, false)
    }

    /// [`Self::add_account`], clearing the pending password in the same
    /// transaction. Only for the edit that the pending password belongs to.
    pub fn add_account_clearing_pending(&mut self, draft: AccountDraft<'_>) -> Result<AccountId> {
        self.add_account_inner(draft, true)
    }

    fn add_account_inner(
        &mut self,
        draft: AccountDraft<'_>,
        clears_pending: bool,
    ) -> Result<AccountId> {
        let raw_platform = draft.platform.trim();
        let raw_email = draft.email.trim();
        let username = draft.username.trim();
        let password = draft.password.unwrap_or(&[]);
        if raw_platform.is_empty() {
            return Err(Error::Invalid("Enter a platform."));
        }
        if password.is_empty() {
            return Err(Error::Invalid("Enter a password."));
        }

        let state = self.state()?;
        let platform = find_existing_spelling(&state.accounts, Field::Platform, raw_platform, None)
            .unwrap_or(raw_platform)
            .to_owned();
        let email = find_existing_spelling(&state.accounts, Field::Email, raw_email, None)
            .unwrap_or(raw_email)
            .to_owned();

        let (tag_ids, next_registry, registry_changed) =
            resolve_tags_for_save(&state.registry, draft.tags)?;

        let id: AccountId = crypto::random_bytes()?;
        let mut next_accounts = state.accounts.clone();
        next_accounts.push(Account {
            id,
            platform: Zeroizing::new(platform.clone()),
            email: Zeroizing::new(email.clone()),
            username: Zeroizing::new(username.to_owned()),
            tags: tag_ids.clone(),
            damaged: false,
        });
        check_duplicates(&next_accounts, Some(&id))?;

        let history = AccountHistory::fresh()?;
        let key = &state.key;
        let plat_ct = self.seal_field(key, "platform", &id, platform.as_bytes())?;
        let email_ct = self.seal_field(key, "email", &id, email.as_bytes())?;
        let user_ct = self.seal_field(key, "username", &id, username.as_bytes())?;
        let pass_ct = self.seal_field(key, "password", &id, password)?;
        let tags_plain = encode_tags(&tag_ids)?;
        let tags_ct = self.seal_field(key, "tags", &id, &tags_plain)?;
        let hist_ct = self.seal_field(key, "history", &id, &history.encode())?;
        let reg_ct = if registry_changed {
            Some(self.seal_tag_registry(key, &next_registry)?)
        } else {
            None
        };

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO accounts (id, platform, email, username, password, tags, history)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                &id[..],
                plat_ct,
                email_ct,
                user_ct,
                pass_ct,
                tags_ct,
                hist_ct
            ],
        )?;
        observe::emit(|| Event::DbWrite {
            operation: "INSERT",
            target: "accounts",
            account: Some(account_ref(&id)),
            bytes: plat_ct.len()
                + email_ct.len()
                + user_ct.len()
                + pass_ct.len()
                + tags_ct.len()
                + hist_ct.len(),
        });
        if let Some(ref ct) = reg_ct {
            put_meta_logged(&tx, "tags", "meta.tags", ct)?;
        }
        if clears_pending {
            clear_pending(&tx)?;
        }
        tx.commit()?;

        sort_accounts(&mut next_accounts);
        let state = self.state_mut()?;
        state.accounts = next_accounts;
        if registry_changed {
            state.tags_sorted = next_registry.public_tags();
            state.registry = next_registry;
        }
        Ok(id)
    }

    /// Computes how many parsed CSV rows would be added and which would be
    /// skipped as duplicates against the vault or earlier rows in `rows`.
    /// Never compares passwords.
    pub fn plan_import(&self, rows: &[ImportRow]) -> Result<ImportPlan> {
        let state = self.state()?;
        let mut by_email: HashSet<(String, String)> = HashSet::new();
        let mut by_user: HashSet<(String, String)> = HashSet::new();
        for acct in state.accounts.iter().filter(|a| !a.damaged) {
            let p = normalise(&acct.platform);
            let e = normalise(&acct.email);
            if !e.is_empty() {
                by_email.insert((p, e));
            } else {
                by_user.insert((p, normalise(&acct.username)));
            }
        }

        let mut to_add = 0usize;
        let mut skipped = Vec::new();
        for row in rows {
            let platform = row.platform.trim();
            let email = row.email.trim();
            let username = row.username.trim();
            let p_norm = normalise(platform);
            let e_norm = normalise(email);
            let is_dup = if !e_norm.is_empty() {
                !by_email.insert((p_norm, e_norm))
            } else {
                !by_user.insert((p_norm, normalise(username)))
            };
            if is_dup {
                skipped.push(SkippedAccount {
                    platform: Zeroizing::new(platform.to_owned()),
                    email: Zeroizing::new(email.to_owned()),
                    username: Zeroizing::new(username.to_owned()),
                });
            } else {
                to_add += 1;
            }
        }
        Ok(ImportPlan { to_add, skipped })
    }

    /// Adds all non-duplicate rows from a parsed CSV import in one transaction,
    /// adopting existing platform/email spellings (or the first in the file).
    /// Rechecks duplicates against the vault and earlier rows inside the batch.
    pub fn import(&mut self, rows: Vec<ImportRow>) -> Result<ImportSummary> {
        let state = self.state()?;
        let mut by_email: HashSet<(String, String)> = HashSet::new();
        let mut by_user: HashSet<(String, String)> = HashSet::new();
        let mut platform_spellings: HashMap<String, String> = HashMap::new();
        let mut email_spellings: HashMap<String, String> = HashMap::new();

        for acct in state.accounts.iter().filter(|a| !a.damaged) {
            let p_norm = normalise(&acct.platform);
            if !p_norm.is_empty() {
                platform_spellings
                    .entry(p_norm.clone())
                    .or_insert_with(|| acct.platform.as_str().to_owned());
            }
            let e_norm = normalise(&acct.email);
            if !e_norm.is_empty() {
                email_spellings
                    .entry(e_norm.clone())
                    .or_insert_with(|| acct.email.as_str().to_owned());
                by_email.insert((p_norm, e_norm));
            } else {
                by_user.insert((p_norm, normalise(&acct.username)));
            }
        }

        // Validate every row before encrypting or opening a transaction.
        for row in &rows {
            if row.platform.trim().is_empty() {
                return Err(Error::Invalid("Enter a platform."));
            }
            if row.password.is_empty() {
                return Err(Error::Invalid("Enter a password."));
            }
        }

        struct PendingInsert {
            account: Account,
            plat_ct: Vec<u8>,
            email_ct: Vec<u8>,
            user_ct: Vec<u8>,
            pass_ct: Vec<u8>,
            tags_ct: Vec<u8>,
            hist_ct: Vec<u8>,
        }

        let key = &state.key;
        let mut pending: Vec<PendingInsert> = Vec::new();
        let mut skipped = 0usize;

        for row in rows {
            let raw_platform = row.platform.trim();
            let raw_email = row.email.trim();
            let username = row.username.trim();
            let p_norm = normalise(raw_platform);
            let e_norm = normalise(raw_email);

            let is_dup = if !e_norm.is_empty() {
                !by_email.insert((p_norm.clone(), e_norm.clone()))
            } else {
                !by_user.insert((p_norm.clone(), normalise(username)))
            };
            if is_dup {
                skipped += 1;
                continue;
            }

            let platform = platform_spellings
                .entry(p_norm)
                .or_insert_with(|| raw_platform.to_owned())
                .clone();
            let email = if e_norm.is_empty() {
                String::new()
            } else {
                email_spellings
                    .entry(e_norm)
                    .or_insert_with(|| raw_email.to_owned())
                    .clone()
            };

            let id: AccountId = crypto::random_bytes()?;
            let history = AccountHistory::fresh()?;
            let tags_plain = encode_tags(&[])?;
            let plat_ct = self.seal_field(key, "platform", &id, platform.as_bytes())?;
            let email_ct = self.seal_field(key, "email", &id, email.as_bytes())?;
            let user_ct = self.seal_field(key, "username", &id, username.as_bytes())?;
            let pass_ct = self.seal_field(key, "password", &id, row.password.as_slice())?;
            let tags_ct = self.seal_field(key, "tags", &id, &tags_plain)?;
            let hist_ct = self.seal_field(key, "history", &id, &history.encode())?;

            pending.push(PendingInsert {
                account: Account {
                    id,
                    platform: Zeroizing::new(platform),
                    email: Zeroizing::new(email),
                    username: Zeroizing::new(username.to_owned()),
                    tags: Vec::new(),
                    damaged: false,
                },
                plat_ct,
                email_ct,
                user_ct,
                pass_ct,
                tags_ct,
                hist_ct,
            });
        }

        let added = pending.len();
        if added > 0 {
            let tx = self.conn.transaction()?;
            for item in &pending {
                tx.execute(
                    "INSERT INTO accounts (id, platform, email, username, password, tags, history)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        &item.account.id[..],
                        item.plat_ct,
                        item.email_ct,
                        item.user_ct,
                        item.pass_ct,
                        item.tags_ct,
                        item.hist_ct
                    ],
                )?;
                observe::emit(|| Event::DbWrite {
                    operation: "INSERT",
                    target: "accounts",
                    account: Some(account_ref(&item.account.id)),
                    bytes: item.plat_ct.len()
                        + item.email_ct.len()
                        + item.user_ct.len()
                        + item.pass_ct.len()
                        + item.tags_ct.len()
                        + item.hist_ct.len(),
                });
            }
            tx.commit()?;
        }

        let state = self.state_mut()?;
        if added > 0 {
            for item in pending {
                state.accounts.push(item.account);
            }
            sort_accounts(&mut state.accounts);
            wipe_cache(state, "accounts imported");
        }
        observe::emit(|| Event::ImportFinished { added, skipped });
        Ok(ImportSummary { added, skipped })
    }

    /// Updates an account (and optionally other accounts sharing the old
    /// platform or email). `draft.password` of `None` keeps the current one.
    pub fn update_account(
        &mut self,
        id: &AccountId,
        draft: AccountDraft<'_>,
        rename: Rename,
    ) -> Result<()> {
        self.update_account_inner(id, draft, rename, false)
    }

    /// [`Self::update_account`], clearing the pending password in the same
    /// transaction. Only for the edit that the pending password belongs to.
    pub fn update_account_clearing_pending(
        &mut self,
        id: &AccountId,
        draft: AccountDraft<'_>,
        rename: Rename,
    ) -> Result<()> {
        self.update_account_inner(id, draft, rename, true)
    }

    fn update_account_inner(
        &mut self,
        id: &AccountId,
        draft: AccountDraft<'_>,
        rename: Rename,
        clears_pending: bool,
    ) -> Result<()> {
        let raw_platform = draft.platform.trim();
        let raw_email = draft.email.trim();
        let new_username = draft.username.trim();
        if raw_platform.is_empty() {
            return Err(Error::Invalid("Enter a platform."));
        }
        if draft.password.is_some_and(<[u8]>::is_empty) {
            return Err(Error::Invalid("Enter a password."));
        }

        let state = self.state()?;
        let Some(orig_idx) = state.accounts.iter().position(|a| &a.id == id) else {
            return Err(Error::NotFound);
        };
        let orig = &state.accounts[orig_idx];
        let old_platform = orig.platform.as_str().to_owned();
        let old_email = orig.email.as_str().to_owned();
        let old_platform_norm = normalise(&old_platform);
        let old_email_norm = normalise(&old_email);

        let bulk_platform = rename.platform == Scope::All
            && !orig.damaged
            && !old_platform_norm.is_empty()
            && old_platform != raw_platform;
        let bulk_email = rename.email == Scope::All
            && !orig.damaged
            && !old_email_norm.is_empty()
            && !raw_email.is_empty()
            && old_email != raw_email;

        let new_platform = if !bulk_platform && normalise(raw_platform) != old_platform_norm {
            find_existing_spelling(&state.accounts, Field::Platform, raw_platform, Some(id))
                .unwrap_or(raw_platform)
                .to_owned()
        } else {
            raw_platform.to_owned()
        };
        let new_email = if !bulk_email && normalise(raw_email) != old_email_norm {
            find_existing_spelling(&state.accounts, Field::Email, raw_email, Some(id))
                .unwrap_or(raw_email)
                .to_owned()
        } else {
            raw_email.to_owned()
        };

        let (tag_ids, next_registry, registry_changed) =
            resolve_tags_for_save(&state.registry, draft.tags)?;

        let mut next_accounts = state.accounts.clone();
        struct RowPatch {
            id: AccountId,
            platform: Option<Vec<u8>>,
            email: Option<Vec<u8>>,
            username: Option<Vec<u8>>,
            password: Option<Vec<u8>>,
            tags: Option<Vec<u8>>,
            history: Vec<u8>,
        }
        let mut patches: Vec<RowPatch> = Vec::new();
        let mut changed_meta: Vec<(usize, bool, bool)> = Vec::new();

        for (idx, acct) in next_accounts.iter_mut().enumerate() {
            if &acct.id == id {
                acct.platform = Zeroizing::new(new_platform.clone());
                acct.email = Zeroizing::new(new_email.clone());
                acct.username = Zeroizing::new(new_username.to_owned());
                acct.tags = tag_ids.clone();
                acct.damaged = false;
                continue;
            }
            if acct.damaged {
                continue;
            }
            let mut plat_ch = false;
            let mut email_ch = false;
            if bulk_platform && normalise(&acct.platform) == old_platform_norm {
                acct.platform = Zeroizing::new(new_platform.clone());
                plat_ch = true;
            }
            if bulk_email && normalise(&acct.email) == old_email_norm {
                acct.email = Zeroizing::new(new_email.clone());
                email_ch = true;
            }
            if plat_ch || email_ch {
                changed_meta.push((idx, plat_ch, email_ch));
            }
        }

        // Validate duplicates across the entire resulting account set before writing.
        check_duplicates(&next_accounts, Some(id))?;

        let key = &state.key;
        {
            let mut history = self.load_account_history(key, id)?;
            let plat_changed = orig.damaged || orig.platform.as_str() != new_platform;
            let email_changed = orig.damaged || orig.email.as_str() != new_email;
            let user_changed = orig.damaged || orig.username.as_str() != new_username;
            let pass_changed = draft.password.is_some();
            let tags_changed = orig.damaged || !tags_set_eq(&orig.tags, &tag_ids);

            if plat_changed {
                history.platform.bump()?;
            }
            if email_changed {
                history.email.bump()?;
            }
            if user_changed {
                history.username.bump()?;
            }
            if pass_changed {
                history.password.bump()?;
            }
            if tags_changed {
                history.tags.bump()?;
            }

            patches.push(RowPatch {
                id: *id,
                platform: if plat_changed {
                    Some(self.seal_field(key, "platform", id, new_platform.as_bytes())?)
                } else {
                    None
                },
                email: if email_changed {
                    Some(self.seal_field(key, "email", id, new_email.as_bytes())?)
                } else {
                    None
                },
                username: if user_changed {
                    Some(self.seal_field(key, "username", id, new_username.as_bytes())?)
                } else {
                    None
                },
                password: draft
                    .password
                    .map(|p| self.seal_field(key, "password", id, p))
                    .transpose()?,
                tags: if tags_changed {
                    let plain = encode_tags(&tag_ids)?;
                    Some(self.seal_field(key, "tags", id, &plain)?)
                } else {
                    None
                },
                history: self.seal_field(key, "history", id, &history.encode())?,
            });
        }

        for (idx, plat_ch, email_ch) in changed_meta {
            let acct = &next_accounts[idx];
            let mut history = self.load_account_history(key, &acct.id)?;
            if plat_ch {
                history.platform.bump()?;
            }
            if email_ch {
                history.email.bump()?;
            }
            patches.push(RowPatch {
                id: acct.id,
                platform: if plat_ch {
                    Some(self.seal_field(key, "platform", &acct.id, acct.platform.as_bytes())?)
                } else {
                    None
                },
                email: if email_ch {
                    Some(self.seal_field(key, "email", &acct.id, acct.email.as_bytes())?)
                } else {
                    None
                },
                username: None,
                password: None,
                tags: None,
                history: self.seal_field(key, "history", &acct.id, &history.encode())?,
            });
        }

        let reg_ct = if registry_changed {
            Some(self.seal_tag_registry(key, &next_registry)?)
        } else {
            None
        };

        let tx = self.conn.transaction()?;
        for p in &patches {
            let changed = tx.execute(
                "UPDATE accounts
                 SET platform = COALESCE(?2, platform),
                     email    = COALESCE(?3, email),
                     username = COALESCE(?4, username),
                     password = COALESCE(?5, password),
                     tags     = COALESCE(?6, tags),
                     history  = ?7
                 WHERE id = ?1",
                params![
                    &p.id[..],
                    p.platform,
                    p.email,
                    p.username,
                    p.password,
                    p.tags,
                    p.history,
                ],
            )?;
            if changed == 0 {
                return Err(Error::NotFound);
            }
            let bytes = p.platform.as_ref().map_or(0, Vec::len)
                + p.email.as_ref().map_or(0, Vec::len)
                + p.username.as_ref().map_or(0, Vec::len)
                + p.password.as_ref().map_or(0, Vec::len)
                + p.tags.as_ref().map_or(0, Vec::len)
                + p.history.len();
            observe::emit(|| Event::DbWrite {
                operation: "UPDATE",
                target: "accounts",
                account: Some(account_ref(&p.id)),
                bytes,
            });
        }
        if let Some(ref ct) = reg_ct {
            put_meta_logged(&tx, "tags", "meta.tags", ct)?;
        }
        if clears_pending {
            clear_pending(&tx)?;
        }
        tx.commit()?;

        sort_accounts(&mut next_accounts);
        let state = self.state_mut()?;
        wipe_cache(state, "account edited");
        state.accounts = next_accounts;
        if registry_changed {
            state.tags_sorted = next_registry.public_tags();
            state.registry = next_registry;
        }
        Ok(())
    }

    pub fn delete_account(&mut self, id: &AccountId) -> Result<()> {
        let key = &self.state()?.key;
        if self.account(id).is_none() {
            return Err(Error::NotFound);
        }
        let history = self.load_account_history(key, id)?;
        let delete_rev: [u8; REV_LEN] = crypto::random_bytes()?;
        let deleted_plain = history.encode_deleted(delete_rev);
        let tombstone_ct = self.seal_field(key, "deleted", id, &deleted_plain)?;

        let tx = self.conn.transaction()?;
        let removed = tx.execute("DELETE FROM accounts WHERE id = ?1", [&id[..]])?;
        observe::emit(|| Event::DbWrite {
            operation: "DELETE",
            target: "accounts",
            account: Some(account_ref(id)),
            bytes: 0,
        });
        if removed > 0 {
            tx.execute(
                "INSERT INTO deleted (id, history) VALUES (?1, ?2)
                 ON CONFLICT (id) DO UPDATE SET history = excluded.history",
                params![&id[..], tombstone_ct],
            )?;
            observe::emit(|| Event::DbWrite {
                operation: "INSERT",
                target: "deleted",
                account: Some(account_ref(id)),
                bytes: tombstone_ct.len(),
            });
        }
        tx.commit()?;

        let state = self.state_mut()?;
        wipe_cache(state, "account deleted");
        state.accounts.retain(|a| &a.id != id);
        Ok(())
    }

    /// Hands the plaintext password to `use_password`, decrypting it first
    /// unless a press within the cache window already did. Each press restarts
    /// that window (debounce), and caching a different account replaces, and
    /// wipes, the previous plaintext.
    ///
    /// The callback shape is deliberate: no owned copy of the password leaves
    /// this module.
    pub fn with_password<R>(
        &mut self,
        id: &AccountId,
        now_ms: u64,
        use_password: impl FnOnce(&[u8]) -> R,
    ) -> Result<R> {
        let ttl_ms = u64::from(self.state()?.settings.plaintext_cache_secs) * 1000;
        let state = self.state_mut()?;
        if let Some(cache) = &mut state.cache {
            if cache.kind == CacheKind::Password && &cache.id == id && now_ms < cache.expires_ms {
                cache.expires_ms = now_ms.saturating_add(ttl_ms);
                observe::emit(|| Event::CacheHit {
                    account: account_ref(id),
                    restarted_for: Duration::from_millis(ttl_ms),
                });
                return Ok(use_password(cache.plaintext.as_slice()));
            }
            wipe_cache(state, "replaced by another account's password");
        }
        observe::emit(|| Event::CacheMiss {
            account: account_ref(id),
        });

        let blob: Vec<u8> = self
            .conn
            .query_row(
                "SELECT password FROM accounts WHERE id = ?1",
                [&id[..]],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::NotFound)?;
        observe::emit(|| Event::DbRead {
            target: "accounts.password",
            account: Some(account_ref(id)),
            value: Some(Blob::of_stored(&blob)),
        });
        let aad = self.field_aad("password", id);
        let state = self.state_mut()?;
        let plaintext = open(&state.key, &aad, "password", Some(id), &blob)?;
        state.decryptions += 1;
        let result = use_password(plaintext.as_slice());
        if ttl_ms > 0 {
            observe::emit(|| Event::CacheStored {
                account: account_ref(id),
                valid_for: Duration::from_millis(ttl_ms),
            });
            state.cache = Some(PlaintextCache {
                kind: CacheKind::Password,
                id: *id,
                plaintext,
                expires_ms: now_ms.saturating_add(ttl_ms),
            });
        }
        Ok(result)
    }

    pub fn add_secret(&mut self, draft: SecretDraft<'_>) -> Result<SecretId> {
        let name = validate_secret_name(draft.name)?;
        let secret_key = validate_secret_key(draft.key)?;
        let raw_value = draft.value.ok_or(Error::Invalid("Enter a value."))?;
        let value_str = validate_secret_value(raw_value)?;

        let state = self.state()?;
        let (tag_ids, next_registry, registry_changed) =
            resolve_tags_for_save(&state.registry, draft.tags)?;

        let id: SecretId = crypto::random_bytes()?;
        let history = SecretHistory::fresh()?;
        let key = &state.key;
        let name_ct =
            self.seal_secret_field(key, "secret.name", "secrets.name", &id, name.as_bytes())?;
        let key_ct =
            self.seal_secret_field(key, "secret.key", "secrets.key", &id, secret_key.as_bytes())?;
        let value_plain = encode_secret_value(draft.level, value_str.as_bytes());
        let value_ct = self.seal_secret_field(
            key,
            "secret.value",
            "secrets.value",
            &id,
            value_plain.as_slice(),
        )?;
        drop(value_plain);
        let tags_plain = encode_tags(&tag_ids)?;
        let tags_ct =
            self.seal_secret_field(key, "secret.tags", "secrets.tags", &id, &tags_plain)?;
        let hist_ct = self.seal_secret_field(
            key,
            "secret.history",
            "secrets.history",
            &id,
            &history.encode(),
        )?;
        let reg_ct = if registry_changed {
            Some(self.seal_tag_registry(key, &next_registry)?)
        } else {
            None
        };

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO secrets (id, name, key, value, tags, history)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![&id[..], name_ct, key_ct, value_ct, tags_ct, hist_ct],
        )?;
        observe::emit(|| Event::DbWrite {
            operation: "INSERT",
            target: "secrets",
            account: Some(account_ref(&id)),
            bytes: name_ct.len() + key_ct.len() + value_ct.len() + tags_ct.len() + hist_ct.len(),
        });
        if let Some(ref ct) = reg_ct {
            put_meta_logged(&tx, "tags", "meta.tags", ct)?;
        }
        tx.commit()?;

        let visible_value =
            (draft.level == SecretLevel::Visible).then(|| Zeroizing::new(value_str.to_owned()));
        let state = self.state_mut()?;
        state.secrets.push(SecretEntry {
            id,
            name: Zeroizing::new(name),
            key: Zeroizing::new(secret_key),
            level: draft.level,
            visible_value,
            tags: tag_ids,
            damaged: false,
        });
        sort_secrets(&mut state.secrets);
        if registry_changed {
            state.tags_sorted = next_registry.public_tags();
            state.registry = next_registry;
        }
        Ok(id)
    }

    pub fn update_secret(&mut self, id: &SecretId, draft: SecretDraft<'_>) -> Result<()> {
        let name = validate_secret_name(draft.name)?;
        let secret_key = validate_secret_key(draft.key)?;

        let state = self.state()?;
        let orig = state
            .secrets
            .iter()
            .find(|s| &s.id == id)
            .ok_or(Error::NotFound)?;

        if draft.value.is_none() {
            if orig.damaged {
                return Err(Error::Invalid("Enter a value."));
            }
            if orig.level == SecretLevel::Secret && draft.level != SecretLevel::Secret {
                return Err(Error::Invalid(
                    "Enter a new value when changing away from Secret.",
                ));
            }
        }
        let new_value_str = draft.value.map(validate_secret_value).transpose()?;

        let (tag_ids, next_registry, registry_changed) =
            resolve_tags_for_save(&state.registry, draft.tags)?;

        let key = &state.key;
        let mut history = self.load_secret_history(key, id)?;
        let name_changed = orig.damaged || orig.name.as_str() != name;
        let key_changed = orig.damaged || orig.key.as_str() != secret_key;
        let level_changed = orig.damaged || orig.level != draft.level;
        let value_changed = new_value_str.is_some() || level_changed;
        let tags_changed = orig.damaged || !tags_set_eq(&orig.tags, &tag_ids);

        if name_changed {
            history.name.bump()?;
        }
        if key_changed {
            history.key.bump()?;
        }
        if value_changed {
            history.value.bump()?;
        }
        if tags_changed {
            history.tags.bump()?;
        }

        let name_ct = if name_changed {
            Some(self.seal_secret_field(key, "secret.name", "secrets.name", id, name.as_bytes())?)
        } else {
            None
        };
        let key_ct = if key_changed {
            Some(self.seal_secret_field(
                key,
                "secret.key",
                "secrets.key",
                id,
                secret_key.as_bytes(),
            )?)
        } else {
            None
        };
        let (value_ct, next_visible_value) = if let Some(val) = new_value_str {
            let value_plain = encode_secret_value(draft.level, val.as_bytes());
            let ct = self.seal_secret_field(
                key,
                "secret.value",
                "secrets.value",
                id,
                value_plain.as_slice(),
            )?;
            let vis = (draft.level == SecretLevel::Visible).then(|| Zeroizing::new(val.to_owned()));
            (Some(ct), vis)
        } else if level_changed {
            // Re-seal existing value under the new level with a fresh nonce.
            let blob: Vec<u8> = self
                .conn
                .query_row("SELECT value FROM secrets WHERE id = ?1", [&id[..]], |r| {
                    r.get(0)
                })
                .optional()?
                .ok_or(Error::NotFound)?;
            observe::emit(|| Event::DbRead {
                target: "secrets.value",
                account: Some(account_ref(id)),
                value: Some(Blob::of_stored(&blob)),
            });
            let plain = open(
                key,
                &self.field_aad("secret.value", id),
                "secrets.value",
                Some(id),
                &blob,
            )?;
            let (stored_level, existing_bytes) = decode_secret_value(&plain)?;
            if stored_level == SecretLevel::Secret && draft.level != SecretLevel::Secret {
                return Err(Error::Invalid(
                    "Enter a new value when changing away from Secret.",
                ));
            }
            let reencoded = encode_secret_value(draft.level, existing_bytes);
            let ct = self.seal_secret_field(
                key,
                "secret.value",
                "secrets.value",
                id,
                reencoded.as_slice(),
            )?;
            let vis = if draft.level == SecretLevel::Visible {
                let text = std::str::from_utf8(existing_bytes).map_err(|_| Error::Corrupt)?;
                Some(Zeroizing::new(text.to_owned()))
            } else {
                None
            };
            (Some(ct), vis)
        } else {
            (None, orig.visible_value.clone())
        };
        let tags_ct = if tags_changed {
            let plain = encode_tags(&tag_ids)?;
            Some(self.seal_secret_field(key, "secret.tags", "secrets.tags", id, &plain)?)
        } else {
            None
        };
        let hist_ct = self.seal_secret_field(
            key,
            "secret.history",
            "secrets.history",
            id,
            &history.encode(),
        )?;
        let reg_ct = if registry_changed {
            Some(self.seal_tag_registry(key, &next_registry)?)
        } else {
            None
        };

        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE secrets
             SET name    = COALESCE(?2, name),
                 key     = COALESCE(?3, key),
                 value   = COALESCE(?4, value),
                 tags    = COALESCE(?5, tags),
                 history = ?6
             WHERE id = ?1",
            params![&id[..], name_ct, key_ct, value_ct, tags_ct, hist_ct],
        )?;
        if changed == 0 {
            return Err(Error::NotFound);
        }
        let bytes = name_ct.as_ref().map_or(0, Vec::len)
            + key_ct.as_ref().map_or(0, Vec::len)
            + value_ct.as_ref().map_or(0, Vec::len)
            + tags_ct.as_ref().map_or(0, Vec::len)
            + hist_ct.len();
        observe::emit(|| Event::DbWrite {
            operation: "UPDATE",
            target: "secrets",
            account: Some(account_ref(id)),
            bytes,
        });
        if let Some(ref ct) = reg_ct {
            put_meta_logged(&tx, "tags", "meta.tags", ct)?;
        }
        tx.commit()?;

        let state = self.state_mut()?;
        wipe_cache(state, "secret edited");
        if let Some(entry) = state.secrets.iter_mut().find(|s| &s.id == id) {
            entry.name = Zeroizing::new(name);
            entry.key = Zeroizing::new(secret_key);
            entry.level = draft.level;
            entry.visible_value = next_visible_value;
            entry.tags = tag_ids;
            entry.damaged = false;
        }
        sort_secrets(&mut state.secrets);
        if registry_changed {
            state.tags_sorted = next_registry.public_tags();
            state.registry = next_registry;
        }
        Ok(())
    }

    pub fn delete_secret(&mut self, id: &SecretId) -> Result<()> {
        let key = &self.state()?.key;
        let existed = self.secret(id).is_some();
        let tombstone_ct = if existed {
            let history = self.load_secret_history(key, id)?;
            let delete_rev: [u8; REV_LEN] = crypto::random_bytes()?;
            let deleted_plain = history.encode_deleted(delete_rev);
            Some(self.seal_secret_field(
                key,
                "secret.deleted",
                "secrets.deleted",
                id,
                &deleted_plain,
            )?)
        } else {
            None
        };

        let tx = self.conn.transaction()?;
        let removed = tx.execute("DELETE FROM secrets WHERE id = ?1", [&id[..]])?;
        observe::emit(|| Event::DbWrite {
            operation: "DELETE",
            target: "secrets",
            account: Some(account_ref(id)),
            bytes: 0,
        });
        if removed > 0
            && let Some(ref ct) = tombstone_ct
        {
            tx.execute(
                "INSERT INTO deleted_secrets (id, history) VALUES (?1, ?2)
                 ON CONFLICT (id) DO UPDATE SET history = excluded.history",
                params![&id[..], ct],
            )?;
            observe::emit(|| Event::DbWrite {
                operation: "INSERT",
                target: "deleted_secrets",
                account: Some(account_ref(id)),
                bytes: ct.len(),
            });
        }
        tx.commit()?;

        let state = self.state_mut()?;
        wipe_cache(state, "secret deleted");
        state.secrets.retain(|s| &s.id != id);
        Ok(())
    }

    /// Hands the plaintext value of a secret entry to `use_value`, sharing the
    /// single plaintext cache with [`Vault::with_password`].
    pub fn with_secret<R>(
        &mut self,
        id: &SecretId,
        now_ms: u64,
        use_value: impl FnOnce(&[u8]) -> R,
    ) -> Result<R> {
        let ttl_ms = u64::from(self.state()?.settings.plaintext_cache_secs) * 1000;
        let state = self.state_mut()?;
        if let Some(cache) = &mut state.cache {
            if cache.kind == CacheKind::Secret && &cache.id == id && now_ms < cache.expires_ms {
                cache.expires_ms = now_ms.saturating_add(ttl_ms);
                observe::emit(|| Event::CacheHit {
                    account: account_ref(id),
                    restarted_for: Duration::from_millis(ttl_ms),
                });
                return Ok(use_value(cache.plaintext.as_slice()));
            }
            wipe_cache(state, "replaced by another entry's plaintext");
        }
        observe::emit(|| Event::CacheMiss {
            account: account_ref(id),
        });

        let blob: Vec<u8> = self
            .conn
            .query_row("SELECT value FROM secrets WHERE id = ?1", [&id[..]], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or(Error::NotFound)?;
        observe::emit(|| Event::DbRead {
            target: "secrets.value",
            account: Some(account_ref(id)),
            value: Some(Blob::of_stored(&blob)),
        });
        let aad = self.field_aad("secret.value", id);
        let state = self.state_mut()?;
        let plain = open(&state.key, &aad, "secrets.value", Some(id), &blob)?;
        let (_, value_bytes) = decode_secret_value(&plain)?;
        let mut plaintext = SecretBuf::zeroed(value_bytes.len());
        plaintext.as_mut_slice().copy_from_slice(value_bytes);
        drop(plain);
        state.decryptions += 1;
        let result = use_value(plaintext.as_slice());
        if ttl_ms > 0 {
            observe::emit(|| Event::CacheStored {
                account: account_ref(id),
                valid_for: Duration::from_millis(ttl_ms),
            });
            state.cache = Some(PlaintextCache {
                kind: CacheKind::Secret,
                id: *id,
                plaintext,
                expires_ms: now_ms.saturating_add(ttl_ms),
            });
        }
        Ok(result)
    }

    /// Decrypts a `Visible` or `Hidden` secret entry for display without
    /// touching the plaintext cache. Refuses `Secret` entries.
    pub fn reveal_secret(&self, id: &SecretId) -> Result<SecretBuf> {
        let state = self.state()?;
        let entry = state
            .secrets
            .iter()
            .find(|s| &s.id == id)
            .ok_or(Error::NotFound)?;
        if entry.damaged {
            return Err(Error::Corrupt);
        }
        if entry.level == SecretLevel::Secret {
            return Err(Error::Invalid("Secret values cannot be shown."));
        }
        let blob: Vec<u8> = self
            .conn
            .query_row("SELECT value FROM secrets WHERE id = ?1", [&id[..]], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or(Error::NotFound)?;
        observe::emit(|| Event::DbRead {
            target: "secrets.value",
            account: Some(account_ref(id)),
            value: Some(Blob::of_stored(&blob)),
        });
        let plain = open(
            &state.key,
            &self.field_aad("secret.value", id),
            "secrets.value",
            Some(id),
            &blob,
        )?;
        let (level, value_bytes) = decode_secret_value(&plain)?;
        if level == SecretLevel::Secret {
            return Err(Error::Invalid("Secret values cannot be shown."));
        }
        let mut out = SecretBuf::zeroed(value_bytes.len());
        out.as_mut_slice().copy_from_slice(value_bytes);
        Ok(out)
    }

    /// When the cached plaintext expires, if one is held.
    pub fn cache_deadline(&self) -> Option<u64> {
        self.unlocked.as_ref()?.cache.as_ref().map(|c| c.expires_ms)
    }

    /// Wipes the cached plaintext if its time is up. Returns whether one is
    /// still held.
    pub fn purge_cache(&mut self, now_ms: u64) -> bool {
        let Some(state) = self.unlocked.as_mut() else {
            return false;
        };
        if state.cache.as_ref().is_some_and(|c| now_ms >= c.expires_ms) {
            wipe_cache(state, "window expired");
        }
        state.cache.is_some()
    }

    /// Passwords decrypted since unlocking. Cache hits do not count.
    pub fn decryption_count(&self) -> u64 {
        self.unlocked.as_ref().map_or(0, |u| u.decryptions)
    }

    /// Available while locked, since the lock screen needs them.
    pub fn ui_prefs(&self) -> UiPrefs {
        self.ui_prefs
    }

    /// Changing preferences requires being unlocked, even though reading doesn't.
    pub fn set_ui_prefs(&mut self, prefs: UiPrefs) -> Result<()> {
        self.state()?;
        put_meta(&self.conn, "ui_prefs", &prefs.encode())?;
        self.ui_prefs = prefs;
        observe::emit(|| Event::PrefsChanged { prefs });
        Ok(())
    }

    pub fn settings(&self) -> Result<Settings> {
        Ok(self.state()?.settings)
    }

    pub fn set_settings(&mut self, settings: Settings) -> Result<()> {
        let blob = seal(
            &self.state()?.key,
            &self.settings_aad(),
            "settings",
            None,
            &settings.encode(),
        )?;
        put_meta(&self.conn, "settings", &blob)?;
        let state = self.state_mut()?;
        state.settings = settings;
        // The cached plaintext was admitted under the old TTL.
        wipe_cache(state, "settings changed");
        observe::emit(|| Event::SettingsChanged { settings });
        Ok(())
    }

    /// Whether to lock when the operating system locks or sleeps. It is
    /// encrypted, so it can't be known while locked.
    pub fn os_lock(&self) -> Result<bool> {
        Ok(self.state()?.os_lock)
    }

    pub fn set_os_lock(&mut self, on: bool) -> Result<()> {
        let blob = seal(
            &self.state()?.key,
            &self.os_lock_aad(),
            "os-lock",
            None,
            &settings::encode_os_lock(on),
        )?;
        put_meta(&self.conn, "os_lock", &blob)?;
        self.state_mut()?.os_lock = on;
        observe::emit(|| Event::OsLockChanged { on });
        Ok(())
    }

    pub fn generator_options(&self) -> Result<GeneratorOptions> {
        Ok(self.state()?.generator)
    }

    pub fn set_generator_options(&mut self, options: GeneratorOptions) -> Result<()> {
        let key = &self.state()?.key;
        options.validate()?;
        let blob = seal(
            key,
            &self.generator_aad(),
            "generator",
            None,
            &options.encode(),
        )?;
        put_meta(&self.conn, "generator", &blob)?;
        self.state_mut()?.generator = options;
        observe::emit(|| Event::GeneratorOptionsChanged {
            length: options.length,
        });
        Ok(())
    }

    /// The copied password that was never saved. Damaged, oversized or unknown
    /// data is not offered.
    pub fn pending_password(&self) -> Result<Option<Pending>> {
        let key = &self.state()?.key;
        let Some(sealed) = get_sealed_pending(&self.conn)? else {
            return Ok(None);
        };
        let refused = |ciphertext: Blob| {
            observe::emit(|| Event::AuthenticationFailed {
                field: "generator-pending",
                account: None,
                ciphertext,
            });
            Ok(None)
        };
        let Some(blob) = sealed else {
            return refused(Blob::of_stored(&[]));
        };
        let Ok(plain) = open(key, &self.pending_aad(), "generator-pending", None, &blob) else {
            return Ok(None); // open reported it
        };
        match Pending::decode(plain.as_slice()) {
            Some(pending) => Ok(Some(pending)),
            None => refused(Blob::of_stored(&blob)),
        }
    }

    /// Seals `draft` as the one pending password. Do this before the password
    /// reaches the clipboard.
    pub fn set_pending_password(&mut self, draft: PendingDraft<'_>) -> Result<Replaced> {
        let key = &self.state()?.key;
        let plain = draft.encode()?;
        let blob = seal(
            key,
            &self.pending_aad(),
            "generator-pending",
            None,
            plain.as_slice(),
        )?;
        let replaced = Replaced(get_sealed_pending(&self.conn)?.flatten());
        put_meta(&self.conn, PENDING_KEY, &blob)?;
        Ok(replaced)
    }

    /// Puts back what [`Self::set_pending_password`] replaced.
    pub fn undo_pending_password(&mut self, replaced: Replaced) -> Result<()> {
        self.state()?;
        match replaced.0 {
            Some(blob) => put_meta(&self.conn, PENDING_KEY, &blob),
            None => clear_pending(&self.conn),
        }
    }

    pub fn discard_pending_password(&mut self) -> Result<()> {
        self.state()?;
        clear_pending(&self.conn)
    }

    /// Replaces only the password of the pending password's account, and clears
    /// it, as one transaction.
    pub fn save_pending_password(&mut self) -> Result<()> {
        let pending = self.pending_password()?.ok_or(Error::NotFound)?;
        let PendingTarget::Existing(id) = pending.target else {
            return Err(Error::Invalid("This password is for a new account."));
        };
        if self.account(&id).is_none() {
            return Err(Error::NotFound);
        }
        let key = &self.state()?.key;
        let mut history = self.load_account_history(key, &id)?;
        history.password.bump()?;
        let password_ct = self.seal_field(key, "password", &id, pending.password.as_slice())?;
        let history_ct = self.seal_field(key, "history", &id, &history.encode())?;

        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE accounts SET password = ?2, history = ?3 WHERE id = ?1",
            params![&id[..], password_ct, history_ct],
        )?;
        if changed == 0 {
            return Err(Error::NotFound);
        }
        observe::emit(|| Event::DbWrite {
            operation: "UPDATE",
            target: "accounts",
            account: Some(account_ref(&id)),
            bytes: password_ct.len() + history_ct.len(),
        });
        clear_pending(&tx)?;
        tx.commit()?;
        wipe_cache(self.state_mut()?, "account edited");
        Ok(())
    }

    /// Re-wraps the vault key under a new master password and updates `key_history`.
    pub fn change_master(&mut self, current: &[u8], new: &[u8]) -> Result<()> {
        self.state()?;
        check_master(new)?;
        // Proves knowledge of the current password, not just an unlocked screen.
        self.header.derive(current)?;

        let vault_id = self.header.vault_id;
        let kdf = KdfParams::DEFAULT;
        let salt: [u8; SALT_LEN] = crypto::random_bytes()?;
        let wrapping = derive_key(new, &salt, kdf)?;
        let key = &self.state()?.key;
        let wrapped_key = seal(
            &wrapping,
            &wrap_aad(&vault_id, &salt, kdf),
            "vault key",
            None,
            key.as_slice(),
        )?;
        let mut key_history = self.load_key_history(key)?;
        key_history.bump()?;
        let key_history_ct = seal(
            key,
            &self.key_history_aad(),
            "key-history",
            None,
            &encode_key_history(&key_history),
        )?;

        let tx = self.conn.transaction()?;
        put_meta(&tx, "salt", &salt)?;
        put_meta(&tx, "kdf", &kdf_bytes(kdf))?;
        put_meta(&tx, "wrapped_key", &wrapped_key)?;
        put_meta(&tx, "key_history", &key_history_ct)?;
        tx.commit()?;
        self.header = UnlockRequest {
            vault_id,
            salt,
            kdf,
            wrapped_key,
        };
        observe::emit(|| Event::MasterPasswordChanged);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pending::MAX_PENDING_FIELD;
    use crate::settings::{CloseAction, ThemeChoice};

    const FAST: KdfParams = KdfParams {
        m_kib: 8 * 1024,
        t: 1,
        p: 1,
    };
    const MASTER: &[u8] = b"correct horse battery";

    struct TempVault {
        dir: PathBuf,
        path: PathBuf,
    }

    impl TempVault {
        fn new() -> Self {
            let tag: [u8; 8] = crypto::random_bytes().unwrap();
            let name: String = tag.iter().map(|b| format!("{b:02x}")).collect();
            let dir = std::env::temp_dir().join(format!("apocra-test-{name}"));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("vault.db");
            Self { dir, path }
        }

        fn create(&self) -> Vault {
            Vault::create_with_kdf(&self.path, MASTER, FAST).unwrap()
        }

        fn raw(&self) -> Connection {
            Connection::open(&self.path).unwrap()
        }
    }

    impl Drop for TempVault {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn draft<'a>(
        platform: &'a str,
        email: &'a str,
        username: &'a str,
        password: Option<&'a [u8]>,
        tags: &'a [&'a str],
    ) -> AccountDraft<'a> {
        AccountDraft {
            platform,
            email,
            username,
            password,
            tags,
        }
    }

    fn password_of(v: &mut Vault, id: &AccountId, now: u64) -> Result<Vec<u8>> {
        v.with_password(id, now, |p| p.to_vec())
    }

    fn read_account_history(v: &Vault, id: &AccountId) -> AccountHistory {
        let key = &v.state().unwrap().key;
        v.load_account_history(key, id).unwrap()
    }

    #[test]
    fn wrong_password_rejected_and_right_one_opens() {
        let t = TempVault::new();
        drop(t.create());
        let mut v = Vault::open(&t.path).unwrap();
        assert!(v.is_locked());
        assert!(matches!(
            v.unlock(b"not the password"),
            Err(Error::WrongPassword)
        ));
        assert!(v.is_locked());
        v.unlock(MASTER).unwrap();
        assert!(!v.is_locked());
    }

    #[test]
    fn data_survives_reopen_and_sorts_by_platform_email_username() {
        let t = TempVault::new();
        let mut v = t.create();
        let id1 = v
            .add_account(draft("GitHub", "b@x.com", "me", Some(b"s3cret"), &["work"]))
            .unwrap();
        let id2 = v
            .add_account(draft("github", "a@x.com", "z", Some(b"pw2"), &[]))
            .unwrap();
        let id3 = v
            .add_account(draft("Alpha", "", "user", Some(b"pw3"), &[]))
            .unwrap();
        drop(v);

        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert_eq!(v.accounts().len(), 3);
        assert_eq!(v.accounts()[0].id, id3);
        assert_eq!(v.accounts()[1].id, id2);
        assert_eq!(v.accounts()[2].id, id1);
        assert_eq!(v.accounts()[2].platform.as_str(), "GitHub");
        assert_eq!(v.accounts()[2].email.as_str(), "b@x.com");
        assert_eq!(v.accounts()[2].username.as_str(), "me");
        assert_eq!(v.accounts()[2].tags.len(), 1);
        assert_eq!(password_of(&mut v, &id1, 0).unwrap(), b"s3cret");
    }

    #[test]
    fn nothing_sensitive_reaches_the_file() {
        let t = TempVault::new();
        let mut v = t.create();
        let keep = v
            .add_account(draft(
                "VisiblePlatform",
                "VisibleEmail@example.com",
                "VisibleUser",
                Some(b"PlainPassword123"),
                &["VisibleTag"],
            ))
            .unwrap();
        let gone = v
            .add_account(draft(
                "RemovedPlatform",
                "RemovedEmail@example.com",
                "RemovedUser",
                Some(b"RemovedPassword456"),
                &[],
            ))
            .unwrap();
        v.delete_account(&gone).unwrap();
        v.update_account(
            &keep,
            draft(
                "VisiblePlatform",
                "VisibleEmail@example.com",
                "VisibleUser",
                Some(b"NewPassword789"),
                &["VisibleTag"],
            ),
            Rename::default(),
        )
        .unwrap();
        drop(v);

        let bytes = std::fs::read(&t.path).unwrap();
        for needle in [
            &b"VisiblePlatform"[..],
            b"VisibleEmail@example.com",
            b"VisibleUser",
            b"VisibleTag",
            b"PlainPassword123",
            b"RemovedPlatform",
            b"RemovedEmail@example.com",
            b"RemovedPassword456",
            b"NewPassword789",
            MASTER,
        ] {
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle),
                "{} found in the vault file",
                String::from_utf8_lossy(needle)
            );
        }
    }

    #[test]
    fn secure_delete_removes_old_ciphertext_from_the_file() {
        let t = TempVault::new();
        let mut v = t.create();
        let id = v.add_account(draft("a", "", "", Some(b"pw"), &[])).unwrap();
        let old: Vec<u8> = t
            .raw()
            .query_row("SELECT password FROM accounts", [], |r| r.get(0))
            .unwrap();
        v.delete_account(&id).unwrap();
        drop(v);
        let bytes = std::fs::read(&t.path).unwrap();
        assert!(!bytes.windows(old.len()).any(|w| w == old));
    }

    #[test]
    fn locked_vault_refuses_everything_and_forgets_accounts() {
        let t = TempVault::new();
        let mut v = t.create();
        let id = v.add_account(draft("a", "", "", Some(b"pw"), &[])).unwrap();
        password_of(&mut v, &id, 0).unwrap();
        v.lock();
        assert!(v.accounts().is_empty());
        assert!(v.tags().is_empty());
        assert!(v.cache_deadline().is_none());
        assert!(matches!(password_of(&mut v, &id, 0), Err(Error::Locked)));
        assert!(matches!(
            v.add_account(draft("b", "", "", Some(b"p"), &[])),
            Err(Error::Locked)
        ));
        assert!(matches!(v.delete_account(&id), Err(Error::Locked)));
        assert!(matches!(v.add_tag("work"), Err(Error::Locked)));
        assert!(matches!(v.settings(), Err(Error::Locked)));
        assert!(matches!(
            v.change_master(MASTER, b"another-password"),
            Err(Error::Locked)
        ));
    }

    #[test]
    fn swapping_ciphertext_between_rows_or_columns_is_detected() {
        let t = TempVault::new();
        let mut v = t.create();
        let a = v
            .add_account(draft("a", "ea@x.com", "ua", Some(b"password-a"), &[]))
            .unwrap();
        let b = v
            .add_account(draft("b", "eb@x.com", "ub", Some(b"password-b"), &[]))
            .unwrap();
        drop(v);

        let raw = t.raw();
        let ct: Vec<u8> = raw
            .query_row(
                "SELECT password FROM accounts WHERE id = ?1",
                [&a[..]],
                |r| r.get(0),
            )
            .unwrap();
        raw.execute(
            "UPDATE accounts SET password = ?1 WHERE id = ?2",
            params![ct, &b[..]],
        )
        .unwrap();

        // Swap email and username ciphertexts inside row a.
        let (email_ct, user_ct): (Vec<u8>, Vec<u8>) = raw
            .query_row(
                "SELECT email, username FROM accounts WHERE id = ?1",
                [&a[..]],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        raw.execute(
            "UPDATE accounts SET email = ?1, username = ?2 WHERE id = ?3",
            params![user_ct, email_ct, &a[..]],
        )
        .unwrap();
        drop(raw);

        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert!(v.account(&a).unwrap().damaged);
        assert_eq!(
            v.account(&a).unwrap().platform.as_str(),
            DAMAGED_PLACEHOLDER
        );
        assert!(v.account(&a).unwrap().email.is_empty());
        assert!(matches!(password_of(&mut v, &b, 0), Err(Error::Corrupt)));
    }

    #[test]
    fn duplicate_rules_cover_add_edit_clearing_and_ignore_passwords() {
        let t = TempVault::new();
        let mut v = t.create();

        // Rule 1: same platform and non-empty email blocked; different email allowed.
        let first = v
            .add_account(draft("GitHub", "a@x.com", "alice", Some(b"same"), &[]))
            .unwrap();
        assert!(matches!(
            v.add_account(draft("  github ", " A@X.COM ", "bob", Some(b"same"), &[])),
            Err(Error::Duplicate {
                existing,
                reason: DuplicateReason::SameEmail
            }) if existing == first
        ));
        let second = v
            .add_account(draft("GitHub", "b@x.com", "alice", Some(b"same"), &[]))
            .unwrap();
        // Same email on a different platform is allowed.
        v.add_account(draft("GitLab", "a@x.com", "alice", Some(b"same"), &[]))
            .unwrap();

        // Rule 2: neither has email, same username blocked; different username allowed.
        let no_email = v
            .add_account(draft("GitHub", "", "alice", Some(b"same"), &[]))
            .unwrap();
        assert!(matches!(
            v.add_account(draft("GitHub", "", "  ALICE  ", Some(b"diff"), &[])),
            Err(Error::Duplicate {
                existing,
                reason: DuplicateReason::SameUsername
            }) if existing == no_email
        ));
        let bob = v
            .add_account(draft("GitHub", "", "bob", Some(b"same"), &[]))
            .unwrap();

        // Clearing email can trigger rule 2.
        assert!(matches!(
            v.update_account(
                &second,
                draft("GitHub", "", "alice", None, &[]),
                Rename::default()
            ),
            Err(Error::Duplicate {
                existing,
                reason: DuplicateReason::SameUsername
            }) if existing == no_email
        ));

        // No email and no username blocked with NoIdentifier.
        let empty = v
            .add_account(draft("GitHub", "", "", Some(b"p1"), &[]))
            .unwrap();
        assert!(matches!(
            v.add_account(draft("GitHub", "", "  ", Some(b"p2"), &[])),
            Err(Error::Duplicate {
                existing,
                reason: DuplicateReason::NoIdentifier
            }) if existing == empty
        ));

        // Editing bob to clear username conflicts with empty.
        assert!(matches!(
            v.update_account(
                &bob,
                draft("GitHub", "", "", None, &[]),
                Rename::default()
            ),
            Err(Error::Duplicate {
                existing,
                reason: DuplicateReason::NoIdentifier
            }) if existing == empty
        ));
    }

    #[test]
    fn bulk_rename_this_vs_all_case_only_and_conflict_rollback() {
        let t = TempVault::new();
        let mut v = t.create();
        let a = v
            .add_account(draft("GitHub", "a@x.com", "alice", Some(b"p1"), &[]))
            .unwrap();
        let b = v
            .add_account(draft("GitHub", "b@x.com", "bob", Some(b"p2"), &[]))
            .unwrap();
        let c = v
            .add_account(draft("GitLab", "a@x.com", "alice", Some(b"p3"), &[]))
            .unwrap();

        assert_eq!(v.others_sharing(&a, Field::Platform), 1);
        assert_eq!(v.others_sharing(&a, Field::Email), 1);

        // Case-only rename on All updates both sharing accounts.
        v.update_account(
            &a,
            draft("github", "A@x.com", "alice", None, &[]),
            Rename {
                platform: Scope::All,
                email: Scope::All,
            },
        )
        .unwrap();
        assert_eq!(v.account(&a).unwrap().platform.as_str(), "github");
        assert_eq!(v.account(&b).unwrap().platform.as_str(), "github");
        assert_eq!(v.account(&a).unwrap().email.as_str(), "A@x.com");
        assert_eq!(v.account(&c).unwrap().email.as_str(), "A@x.com");
        assert_eq!(v.account(&b).unwrap().email.as_str(), "b@x.com");

        // Bulk rename conflict changes nothing (a and b are both on github).
        let before = v.account(&b).unwrap().email.clone();
        assert!(matches!(
            v.update_account(
                &c,
                draft("GitLab", "b@x.com", "alice", None, &[]),
                Rename {
                    platform: Scope::This,
                    email: Scope::All,
                }
            ),
            Err(Error::Duplicate {
                reason: DuplicateReason::SameEmail,
                ..
            })
        ));
        assert_eq!(v.account(&a).unwrap().email.as_str(), "A@x.com");
        assert_eq!(v.account(&c).unwrap().email.as_str(), "A@x.com");
        assert_eq!(v.account(&b).unwrap().email, before);

        // Scope::This only updates the edited account.
        v.update_account(
            &a,
            draft("Codeberg", "a@x.com", "alice", None, &[]),
            Rename::default(),
        )
        .unwrap();
        assert_eq!(v.account(&a).unwrap().platform.as_str(), "Codeberg");
        assert_eq!(v.account(&b).unwrap().platform.as_str(), "github");

        // Spelling adoption when matching an existing platform ignoring case.
        let adopted = v
            .add_account(draft("CODEBERG", "other@x.com", "", Some(b"p4"), &[]))
            .unwrap();
        assert_eq!(v.account(&adopted).unwrap().platform.as_str(), "Codeberg");
    }

    #[test]
    fn tags_persist_unused_rename_delete_limits_and_fixed_blob_length() {
        let t = TempVault::new();
        let mut v = t.create();

        let work = v.add_tag("Work").unwrap();
        assert!(matches!(v.add_tag("  work "), Err(Error::Invalid(_))));
        assert!(matches!(v.add_tag("   "), Err(Error::Invalid(_))));
        assert!(matches!(
            v.add_tag(&"x".repeat(MAX_TAG_CHARS + 1)),
            Err(Error::Invalid(_))
        ));

        let id = v
            .add_account(draft(
                "GitHub",
                "a@x.com",
                "",
                Some(b"pw"),
                &["Work", "dev"],
            ))
            .unwrap();
        let hist_before = read_account_history(&v, &id);

        // Fixed 161-byte plaintext -> constant ciphertext length regardless of tag count.
        let len_with_two: i64 = t
            .raw()
            .query_row(
                "SELECT length(tags) FROM accounts WHERE id = ?1",
                [&id[..]],
                |r| r.get(0),
            )
            .unwrap();
        let id_zero = v
            .add_account(draft("Notes", "", "u", Some(b"pw"), &[]))
            .unwrap();
        let len_with_zero: i64 = t
            .raw()
            .query_row(
                "SELECT length(tags) FROM accounts WHERE id = ?1",
                [&id_zero[..]],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(len_with_two, len_with_zero);

        // Rename tag preserves ids and sorts tags.
        v.rename_tag(&work, "Office").unwrap();
        assert_eq!(v.tags().len(), 2);
        assert!(v.tags().iter().any(|tag| tag.name.as_str() == "Office"));

        // Deleting tag removes it from accounts without adding account revisions.
        v.delete_tag(&work).unwrap();
        let hist_after = read_account_history(&v, &id);
        assert_eq!(hist_before.tags, hist_after.tags);
        assert_eq!(v.account(&id).unwrap().tags.len(), 1);
        assert_eq!(v.tags().len(), 1);

        // Up to 10 tags per account.
        let eleven: Vec<String> = (0..11).map(|i| format!("t{i}")).collect();
        let eleven_refs: Vec<&str> = eleven.iter().map(String::as_str).collect();
        assert!(matches!(
            v.add_account(draft("Many", "", "", Some(b"pw"), &eleven_refs)),
            Err(Error::Invalid(_))
        ));

        // Total tag limit of 100.
        while v.tags().len() < MAX_TAGS_TOTAL {
            let name = format!("lim{}", v.tags().len());
            v.add_tag(&name).unwrap();
        }
        assert!(matches!(v.add_tag("overflow"), Err(Error::Invalid(_))));
        drop(v);

        // Damaged tag registry falls back to empty without blocking unlock.
        t.raw()
            .execute("UPDATE meta SET value = x'00112233' WHERE key = 'tags'", [])
            .unwrap();
        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert!(v.tags().is_empty());
        assert!(v.account(&id).unwrap().tags.is_empty());
    }

    #[test]
    fn change_tracking_revisions_cap_tombstones_and_damaged_history() {
        let t = TempVault::new();
        let mut v = t.create();
        let id = v
            .add_account(draft("GitHub", "a@x.com", "ali", Some(b"pw"), &[]))
            .unwrap();
        let h0 = read_account_history(&v, &id);

        // Changing only username bumps only username revision.
        v.update_account(
            &id,
            draft("GitHub", "a@x.com", "alice", None, &[]),
            Rename::default(),
        )
        .unwrap();
        let h1 = read_account_history(&v, &id);
        assert_eq!(h1.platform, h0.platform);
        assert_eq!(h1.email, h0.email);
        assert_eq!(h1.password, h0.password);
        assert_eq!(h1.tags, h0.tags);
        assert_ne!(h1.username.current, h0.username.current);
        assert_eq!(h1.username.prev, vec![h0.username.current]);

        // Cap previous revisions at 15.
        for i in 0..20 {
            let user = format!("user-{i}");
            v.update_account(
                &id,
                draft("GitHub", "a@x.com", &user, None, &[]),
                Rename::default(),
            )
            .unwrap();
        }
        let h_capped = read_account_history(&v, &id);
        assert_eq!(h_capped.username.prev.len(), HISTORY_PREV_MAX);

        // Damaged history never blocks reading or editing.
        drop(v);
        t.raw()
            .execute(
                "UPDATE accounts SET history = x'deadbeef' WHERE id = ?1",
                [&id[..]],
            )
            .unwrap();
        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert!(!v.account(&id).unwrap().damaged);
        v.update_account(
            &id,
            draft("GitHub", "a@x.com", "recovered", None, &[]),
            Rename::default(),
        )
        .unwrap();
        let h_fresh = read_account_history(&v, &id);
        assert_eq!(h_fresh.username.prev.len(), 1);

        // Delete leaves a tombstone in `deleted`.
        v.delete_account(&id).unwrap();
        let deleted_count: i64 = t
            .raw()
            .query_row(
                "SELECT COUNT(*) FROM deleted WHERE id = ?1",
                [&id[..]],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(deleted_count, 1);
    }

    #[test]
    fn open_classification_distinguishes_invalid_newer_and_busy() {
        // Not a database
        let t1 = TempVault::new();
        std::fs::write(&t1.path, b"not a database at all").unwrap();
        assert!(matches!(
            Vault::open(&t1.path),
            Err(Error::UnsupportedFormat)
        ));

        // Empty file
        let t2 = TempVault::new();
        std::fs::write(&t2.path, b"").unwrap();
        assert!(matches!(
            Vault::open(&t2.path),
            Err(Error::UnsupportedFormat)
        ));

        // SQLite file from another app
        let t3 = TempVault::new();
        let other = Connection::open(&t3.path).unwrap();
        other
            .execute_batch("CREATE TABLE notes (body TEXT);")
            .unwrap();
        drop(other);
        assert!(matches!(
            Vault::open(&t3.path),
            Err(Error::UnsupportedFormat)
        ));

        // Schema version 1
        let t4 = TempVault::new();
        drop(t4.create());
        t4.raw().execute_batch("PRAGMA user_version = 1;").unwrap();
        assert!(matches!(
            Vault::open(&t4.path),
            Err(Error::UnsupportedFormat)
        ));

        // Schema version 3 (newer)
        let t5 = TempVault::new();
        drop(t5.create());
        t5.raw().execute_batch("PRAGMA user_version = 3;").unwrap();
        assert!(matches!(Vault::open(&t5.path), Err(Error::NewerVersion)));

        // Missing column / table
        let t6 = TempVault::new();
        drop(t6.create());
        t6.raw().execute_batch("DROP TABLE secrets;").unwrap();
        assert!(matches!(
            Vault::open(&t6.path),
            Err(Error::UnsupportedFormat)
        ));

        // Busy database is not classified as invalid
        let t7 = TempVault::new();
        drop(t7.create());
        let locker = Connection::open(&t7.path).unwrap();
        locker.busy_timeout(Duration::from_millis(0)).unwrap();
        locker.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        let busy_err = Vault::open(&t7.path);
        assert!(!matches!(
            busy_err,
            Err(Error::UnsupportedFormat) | Err(Error::NewerVersion)
        ));
        locker.execute_batch("ROLLBACK;").unwrap();
    }

    #[test]
    fn every_kind_of_schema_tampering_is_refused() {
        let cases: &[(&str, &str)] = &[
            (
                "trigger",
                "CREATE TRIGGER t AFTER INSERT ON accounts BEGIN SELECT 1; END",
            ),
            ("view", "CREATE VIEW v AS SELECT 1"),
            ("index", "CREATE INDEX i ON accounts(platform)"),
            ("extra table", "CREATE TABLE stash(k)"),
            ("statistics", "ANALYZE"),
            ("missing table", "DROP TABLE deleted_secrets"),
            ("renamed table", "ALTER TABLE deleted RENAME TO gone"),
            (
                "foreign key",
                "ALTER TABLE secrets ADD COLUMN x BLOB REFERENCES accounts(id) ON DELETE CASCADE",
            ),
            (
                "generated column",
                "ALTER TABLE accounts ADD COLUMN g AS (length(password))",
            ),
            ("default", "ALTER TABLE accounts ADD COLUMN d DEFAULT 1"),
            (
                "check",
                "ALTER TABLE accounts ADD COLUMN c CHECK(c IS NULL)",
            ),
            (
                "conflict clause",
                "DROP TABLE deleted; CREATE TABLE deleted (id BLOB PRIMARY KEY, history BLOB NOT NULL ON CONFLICT IGNORE) WITHOUT ROWID",
            ),
            (
                "comment",
                "DROP TABLE deleted; CREATE TABLE deleted (id BLOB PRIMARY KEY, history BLOB NOT NULL /**/) WITHOUT ROWID",
            ),
            (
                "view in place of a table",
                "DROP TABLE deleted; CREATE VIEW deleted AS SELECT key AS id, value AS history FROM meta",
            ),
            (
                "virtual table",
                "DROP TABLE deleted; CREATE VIRTUAL TABLE deleted USING fts5(id, history)",
            ),
            (
                "meta replaced by a view",
                "ALTER TABLE meta RENAME TO real_meta; CREATE VIEW meta AS SELECT * FROM real_meta",
            ),
            (
                "name that is not UTF-8",
                "PRAGMA writable_schema = ON; UPDATE sqlite_master SET sql = CAST(x'FFFE' AS TEXT) WHERE name = 'deleted'",
            ),
        ];
        for (what, sql) in cases {
            let t = TempVault::new();
            drop(t.create());
            t.raw().execute_batch(sql).unwrap();
            assert!(
                matches!(Vault::open(&t.path), Err(Error::UnsupportedFormat)),
                "{what} was accepted"
            );
        }
    }

    #[test]
    fn a_newer_version_is_reported_before_its_schema_is_judged() {
        let t = TempVault::new();
        drop(t.create());
        t.raw()
            .execute_batch("CREATE TABLE future(k); PRAGMA user_version = 3;")
            .unwrap();
        assert!(matches!(Vault::open(&t.path), Err(Error::NewerVersion)));
    }

    #[test]
    fn a_key_is_accepted_only_by_the_vault_it_came_from() {
        let (a, b) = (TempVault::new(), TempVault::new());
        drop(a.create());
        drop(b.create());
        let key = Vault::open(&a.path)
            .unwrap()
            .unlock_request()
            .derive(MASTER)
            .unwrap();
        let mut other = Vault::open(&b.path).unwrap();
        assert!(matches!(other.finish_unlock(key), Err(Error::KeyMismatch)));
        assert!(other.is_locked());
    }

    #[test]
    fn a_key_is_refused_by_a_copy_with_another_master_password() {
        let (original, copy) = (TempVault::new(), TempVault::new());
        drop(original.create());
        std::fs::copy(&original.path, &copy.path).unwrap();
        let mut changed = Vault::open(&copy.path).unwrap();
        changed.unlock(MASTER).unwrap();
        changed
            .change_master(MASTER, b"another master password")
            .unwrap();
        changed.lock();
        // Same vault id and vault key, but the old password must not open it.
        let key = Vault::open(&original.path)
            .unwrap()
            .unlock_request()
            .derive(MASTER)
            .unwrap();
        assert!(matches!(
            changed.finish_unlock(key),
            Err(Error::KeyMismatch)
        ));
        assert!(changed.is_locked());
    }

    #[test]
    fn set_aside_moves_journal_and_never_overwrites() {
        let t = TempVault::new();
        std::fs::write(&t.path, b"first").unwrap();
        let journal = t.dir.join("vault.db-journal");
        std::fs::write(&journal, b"journal-1").unwrap();

        let dest1 = set_aside(&t.path, "20261221-010203").unwrap();
        assert_eq!(
            dest1.file_name().unwrap().to_str().unwrap(),
            "vault.db.invalid-20261221-010203"
        );
        assert!(!t.path.exists());
        assert!(!journal.exists());
        assert_eq!(std::fs::read(&dest1).unwrap(), b"first");
        assert_eq!(
            std::fs::read(t.dir.join("vault.db.invalid-20261221-010203-journal")).unwrap(),
            b"journal-1"
        );

        std::fs::write(&t.path, b"second").unwrap();
        let dest2 = set_aside(&t.path, "20261221-010203").unwrap();
        assert_eq!(
            dest2.file_name().unwrap().to_str().unwrap(),
            "vault.db.invalid-20261221-010203-2"
        );
        assert_eq!(std::fs::read(&dest1).unwrap(), b"first");
        assert_eq!(std::fs::read(&dest2).unwrap(), b"second");
    }

    #[test]
    fn one_damaged_row_does_not_block_the_rest() {
        let t = TempVault::new();
        let mut v = t.create();
        let good = v
            .add_account(draft("good", "", "", Some(b"pw-good"), &[]))
            .unwrap();
        let bad = v
            .add_account(draft("bad", "", "", Some(b"pw-bad"), &[]))
            .unwrap();
        drop(v);
        t.raw()
            .execute(
                "UPDATE accounts SET platform = x'00' WHERE id = ?1",
                [&bad[..]],
            )
            .unwrap();

        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert_eq!(v.accounts().len(), 2);
        assert!(v.account(&bad).unwrap().damaged);
        assert!(!v.account(&good).unwrap().damaged);
        assert_eq!(password_of(&mut v, &good, 0).unwrap(), b"pw-good");
    }

    #[test]
    fn tampered_kdf_params_cannot_unlock() {
        let t = TempVault::new();
        drop(t.create());
        let weaker = kdf_bytes(KdfParams {
            m_kib: 8 * 1024,
            t: 2,
            p: 1,
        });
        t.raw()
            .execute(
                "UPDATE meta SET value = ?1 WHERE key = 'kdf'",
                [&weaker[..]],
            )
            .unwrap();
        let mut v = Vault::open(&t.path).unwrap();
        assert!(matches!(v.unlock(MASTER), Err(Error::WrongPassword)));
    }

    #[test]
    fn hostile_kdf_memory_cost_is_refused_before_allocating() {
        let t = TempVault::new();
        drop(t.create());
        let huge = kdf_bytes(KdfParams {
            m_kib: u32::MAX,
            t: 1,
            p: 1,
        });
        t.raw()
            .execute("UPDATE meta SET value = ?1 WHERE key = 'kdf'", [&huge[..]])
            .unwrap();
        assert!(matches!(
            Vault::open(&t.path),
            Err(Error::UnsupportedFormat)
        ));
    }

    #[test]
    fn create_refuses_to_overwrite() {
        let t = TempVault::new();
        drop(t.create());
        assert!(matches!(
            Vault::create_with_kdf(&t.path, MASTER, FAST),
            Err(Error::AlreadyExists)
        ));
    }

    #[test]
    fn settings_persist_encrypted_and_tampering_resets_to_defaults() {
        let t = TempVault::new();
        let mut v = t.create();
        assert_eq!(v.settings().unwrap(), Settings::default());
        let custom = Settings {
            plaintext_cache_secs: 2,
            auto_lock_secs: 0,
            clipboard_clear_secs: 9,
        };
        v.set_settings(custom).unwrap();
        drop(v);

        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert_eq!(v.settings().unwrap(), custom);
        drop(v);

        t.raw()
            .execute(
                "UPDATE meta SET value = x'00112233' WHERE key = 'settings'",
                [],
            )
            .unwrap();
        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert_eq!(v.settings().unwrap(), Settings::default());
    }

    #[test]
    fn ui_prefs_persist_and_are_readable_before_unlocking() {
        let t = TempVault::new();
        let mut v = t.create();
        assert_eq!(v.ui_prefs(), UiPrefs::default());
        let prefs = UiPrefs {
            theme: ThemeChoice::Light,
            close_action: CloseAction::Quit,
            compact: true,
        };
        v.set_ui_prefs(prefs).unwrap();
        drop(v);

        let v = Vault::open(&t.path).unwrap();
        assert!(v.is_locked());
        assert_eq!(v.ui_prefs(), prefs);
    }

    #[test]
    fn os_lock_is_on_unless_a_genuine_record_says_off() {
        let t = TempVault::new();
        let mut v = t.create();
        assert!(v.os_lock().unwrap(), "no record");
        v.set_os_lock(false).unwrap();
        assert!(!v.os_lock().unwrap());
        v.lock();
        assert!(matches!(v.os_lock(), Err(Error::Locked)));
        assert!(matches!(v.set_os_lock(true), Err(Error::Locked)));
        v.unlock(MASTER).unwrap();
        assert!(!v.os_lock().unwrap(), "kept across a lock");
        v.change_master(MASTER, b"another master password").unwrap();
        drop(v);

        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(b"another master password").unwrap();
        assert!(!v.os_lock().unwrap(), "kept across a password change");
        assert_eq!(v.settings().unwrap(), Settings::default());

        let key = SecretBuf::from_slice(v.state().unwrap().key.as_slice());
        let sealed = |field: &str, plain: &[u8]| {
            let aad = aad(&v.header.vault_id, field, &[]);
            crypto::seal(&key, &aad, plain).unwrap()
        };
        let other_key = SecretBuf::from_slice(&[7; 32]);
        let forged = crypto::seal(
            &other_key,
            &aad(&v.header.vault_id, "os-lock", &[]),
            &[1, 0],
        );
        let mut flipped = sealed("os-lock", &[1, 0]);
        *flipped.last_mut().unwrap() ^= 1;
        let cases = [
            ("forged with another key", forged.unwrap()),
            ("moved from another field", sealed("settings", &[1, 0])),
            ("another format", sealed("os-lock", &[2, 0])),
            ("an unknown value", sealed("os-lock", &[1, 9])),
            ("too long", sealed("os-lock", &[1, 0, 0])),
            ("a flipped bit", flipped),
            ("empty", Vec::new()),
            ("plaintext", vec![1, 0]),
        ];
        drop(v);
        for (what, blob) in cases {
            t.raw()
                .execute(
                    "UPDATE meta SET value = ?1 WHERE key = 'os_lock'",
                    params![blob],
                )
                .unwrap();
            let mut v = Vault::open(&t.path).unwrap();
            v.unlock(b"another master password").unwrap();
            assert!(v.os_lock().unwrap(), "{what}");
        }
    }

    #[test]
    fn an_optional_record_of_the_wrong_type_means_its_default() {
        for (key, value) in [
            ("os_lock", "'text'"),
            ("os_lock", "7"),
            ("settings", "'text'"),
            ("ui_prefs", "1.5"),
        ] {
            let t = TempVault::new();
            drop(t.create());
            t.raw()
                .execute(
                    &format!("INSERT OR REPLACE INTO meta (key, value) VALUES ('{key}', {value})"),
                    [],
                )
                .unwrap();
            let mut v = Vault::open(&t.path).unwrap();
            v.unlock(MASTER).unwrap();
            assert!(v.os_lock().unwrap(), "{key} {value}");
            assert_eq!(v.settings().unwrap(), Settings::default(), "{key} {value}");
            assert_eq!(v.ui_prefs(), UiPrefs::default(), "{key} {value}");
        }
    }

    fn pending_draft(target: PendingTarget, password: &[u8]) -> PendingDraft<'_> {
        PendingDraft {
            target,
            platform: "PendingPlatform",
            email: "Pending@example.test",
            username: "PendingUser",
            password,
        }
    }

    fn pending_of(v: &Vault) -> Option<(PendingTarget, Vec<u8>)> {
        v.pending_password()
            .unwrap()
            .map(|p| (p.target, p.password.as_slice().to_vec()))
    }

    #[test]
    fn generator_options_round_trip_and_damage_gives_defaults() {
        let t = TempVault::new();
        let mut v = t.create();
        assert_eq!(v.generator_options().unwrap(), GeneratorOptions::default());
        let changed = GeneratorOptions {
            length: 64,
            lowercase: false,
            uppercase: true,
            digits: false,
            symbols: true,
            avoid_lookalikes: true,
        };
        v.set_generator_options(changed).unwrap();
        let none = GeneratorOptions {
            uppercase: false,
            symbols: false,
            ..changed
        };
        assert!(matches!(
            v.set_generator_options(none),
            Err(Error::Invalid(_))
        ));
        assert_eq!(
            v.generator_options().unwrap(),
            changed,
            "a refusal changes nothing"
        );
        v.lock();
        assert!(matches!(v.generator_options(), Err(Error::Locked)));
        assert!(matches!(
            v.set_generator_options(changed),
            Err(Error::Locked)
        ));
        v.unlock(MASTER).unwrap();
        assert_eq!(v.generator_options().unwrap(), changed, "kept");

        let key = SecretBuf::from_slice(v.state().unwrap().key.as_slice());
        let vault_id = v.header.vault_id;
        let sealed = |field: &str, plain: &[u8]| {
            crypto::seal(&key, &aad(&vault_id, field, &[]), plain).unwrap()
        };
        let cases = [
            vec![1, 2, 3],
            sealed("settings", &[1, 30, 15]),
            sealed("generator", &[2, 30, 15]),
            sealed("generator", &[1, 7, 15]),
            sealed("generator", &[1, 65, 15]),
            sealed("generator", &[1, 30, 0]),
            sealed("generator", &[1, 30, 16]),
            sealed("generator", &[1, 30, 32 | 15]),
            sealed("generator", &[1, 30]),
            sealed("generator", &[1, 30, 15, 0]),
        ];
        drop(v);
        for blob in cases {
            t.raw()
                .execute(
                    "UPDATE meta SET value = ?1 WHERE key = 'generator'",
                    params![blob],
                )
                .unwrap();
            let mut v = Vault::open(&t.path).unwrap();
            v.unlock(MASTER).unwrap();
            assert_eq!(v.generator_options().unwrap(), GeneratorOptions::default());
        }
        t.raw()
            .execute("UPDATE meta SET value = 'text' WHERE key = 'generator'", [])
            .unwrap();
        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert_eq!(v.generator_options().unwrap(), GeneratorOptions::default());
    }

    #[test]
    fn a_pending_password_survives_lock_reopen_and_password_change() {
        let t = TempVault::new();
        let mut v = t.create();
        assert_eq!(pending_of(&v), None);
        let target = PendingTarget::Existing([9; 16]);
        let secret = "p\u{e4}ss \u{1f511}".as_bytes();
        v.set_pending_password(pending_draft(target, secret))
            .unwrap();
        let read = v.pending_password().unwrap().unwrap();
        assert_eq!(read.platform.as_str(), "PendingPlatform");
        assert_eq!(read.email.as_str(), "Pending@example.test");
        assert_eq!(read.username.as_str(), "PendingUser");
        assert_eq!(pending_of(&v), Some((target, secret.to_vec())));
        let shown = format!("{read:?}");
        assert!(!shown.contains("Pending@") && !shown.contains("PendingPlatform"));
        assert!(!shown.contains("p\u{e4}ss"));

        v.lock();
        assert!(matches!(v.pending_password(), Err(Error::Locked)));
        assert!(matches!(
            v.set_pending_password(pending_draft(target, b"x")),
            Err(Error::Locked)
        ));
        assert!(matches!(v.discard_pending_password(), Err(Error::Locked)));
        drop(v);
        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        v.change_master(MASTER, b"a newer master password").unwrap();
        drop(v);
        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(b"a newer master password").unwrap();
        assert_eq!(pending_of(&v), Some((target, secret.to_vec())));

        // Empty details are normal: Copy new can come before typing the platform.
        let bare = PendingDraft {
            target: PendingTarget::New,
            platform: "",
            email: "",
            username: "",
            password: b"bare",
        };
        v.set_pending_password(bare).unwrap();
        assert_eq!(pending_of(&v), Some((PendingTarget::New, b"bare".to_vec())));
        v.discard_pending_password().unwrap();
        assert_eq!(pending_of(&v), None);
    }

    #[test]
    fn replacing_a_pending_password_can_be_undone() {
        let t = TempVault::new();
        let mut v = t.create();
        let first = v
            .set_pending_password(pending_draft(PendingTarget::New, b"first"))
            .unwrap();
        let second = v
            .set_pending_password(pending_draft(PendingTarget::New, b"second"))
            .unwrap();
        v.undo_pending_password(second).unwrap();
        assert_eq!(
            pending_of(&v),
            Some((PendingTarget::New, b"first".to_vec()))
        );
        v.undo_pending_password(first).unwrap();
        assert_eq!(pending_of(&v), None);
    }

    #[test]
    fn pending_fields_are_bounded_both_ways() {
        let t = TempVault::new();
        let mut v = t.create();
        let most = vec![b'x'; MAX_PENDING_FIELD];
        let over = vec![b'x'; MAX_PENDING_FIELD + 1];
        v.set_pending_password(pending_draft(PendingTarget::New, &most))
            .unwrap();
        assert!(matches!(
            v.set_pending_password(pending_draft(PendingTarget::New, &over)),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            v.set_pending_password(pending_draft(PendingTarget::New, b"")),
            Err(Error::Invalid(_))
        ));
        assert_eq!(
            pending_of(&v),
            Some((PendingTarget::New, most)),
            "a refusal keeps the last"
        );
    }

    #[test]
    fn damaged_or_oversized_pending_data_is_not_offered() {
        let t = TempVault::new();
        let mut v = t.create();
        v.set_pending_password(pending_draft(PendingTarget::New, b"real"))
            .unwrap();
        let key = SecretBuf::from_slice(v.state().unwrap().key.as_slice());
        let vault_id = v.header.vault_id;
        let seal_as = |field: &str, plain: &[u8]| {
            crypto::seal(&key, &aad(&vault_id, field, &[]), plain).unwrap()
        };
        let plain = |head: &[u8], fields: [&[u8]; 4]| {
            let mut out = head.to_vec();
            for field in fields {
                out.extend((field.len() as u32).to_le_bytes());
                out.extend(field);
            }
            out
        };
        let new = [&[1u8, 0][..], &[0; 16]].concat();
        let existing = [&[1u8, 1][..], &[4; 16]].concat();
        let good = plain(&new, [b"p", b"e", b"u", b"pw"]);
        let check = |blob: Vec<u8>| {
            v.conn
                .execute(
                    "UPDATE meta SET value = ?1 WHERE key = 'generator_pending'",
                    params![blob],
                )
                .unwrap();
            pending_of(&v).is_some()
        };
        assert!(
            check(seal_as("generator-pending", &good)),
            "the test's own encoding"
        );
        assert!(check(seal_as(
            "generator-pending",
            &plain(&existing, [b"", b"", b"", b"pw"])
        )));

        let mut huge_length = good.clone();
        huge_length[18..22].copy_from_slice(&u32::MAX.to_le_bytes());
        let mut flipped = seal_as("generator-pending", &good);
        *flipped.last_mut().unwrap() ^= 1;
        let long = vec![b'x'; MAX_PENDING_FIELD + 1];
        let bad = [
            ("plaintext", good.clone()),
            ("empty", Vec::new()),
            ("flipped", flipped),
            ("another field", seal_as("generator", &good)),
            (
                "format",
                seal_as("generator-pending", &[&[2u8][..], &good[1..]].concat()),
            ),
            (
                "kind",
                seal_as("generator-pending", &[&[1u8, 2][..], &good[2..]].concat()),
            ),
            (
                "new with an id",
                seal_as(
                    "generator-pending",
                    &[&[1u8, 0, 7][..], &good[3..]].concat(),
                ),
            ),
            (
                "truncated",
                seal_as("generator-pending", &good[..good.len() - 1]),
            ),
            (
                "trailing",
                seal_as("generator-pending", &[&good[..], &[0]].concat()),
            ),
            ("head only", seal_as("generator-pending", &new)),
            ("short", seal_as("generator-pending", &[1])),
            ("huge length", seal_as("generator-pending", &huge_length)),
            (
                "no password",
                seal_as("generator-pending", &plain(&new, [b"p", b"", b"", b""])),
            ),
            (
                "platform not UTF-8",
                seal_as(
                    "generator-pending",
                    &plain(&new, [&[0xff], b"", b"", b"pw"]),
                ),
            ),
            (
                "password not UTF-8",
                seal_as("generator-pending", &plain(&new, [b"", b"", b"", &[0xff]])),
            ),
            (
                "long field",
                seal_as("generator-pending", &plain(&new, [&long, b"", b"", b"pw"])),
            ),
            ("enormous", vec![0; 5 * 1024 * 1024]),
        ];
        for (what, blob) in bad {
            assert!(!check(blob), "{what}");
        }
        v.conn
            .execute(
                "UPDATE meta SET value = 'text' WHERE key = 'generator_pending'",
                [],
            )
            .unwrap();
        assert_eq!(pending_of(&v), None, "wrong column type");
        v.lock();
        v.unlock(MASTER).expect("damage never blocks unlocking");
        v.set_pending_password(pending_draft(PendingTarget::New, b"usable again"))
            .unwrap();
        assert!(pending_of(&v).is_some());
    }

    #[test]
    fn saving_clears_pending_only_when_asked() {
        let t = TempVault::new();
        let mut v = t.create();
        v.set_pending_password(pending_draft(PendingTarget::New, b"waiting"))
            .unwrap();
        let id = v
            .add_account(draft("One", "", "u", Some(b"pw"), &[]))
            .unwrap();
        v.update_account(&id, draft("One", "", "w", None, &[]), Rename::default())
            .unwrap();
        assert!(pending_of(&v).is_some(), "an ordinary save leaves it");

        v.update_account_clearing_pending(&id, draft("One", "", "x", None, &[]), Rename::default())
            .unwrap();
        assert_eq!(pending_of(&v), None);
        v.set_pending_password(pending_draft(PendingTarget::New, b"waiting"))
            .unwrap();
        v.add_account_clearing_pending(draft("Two", "", "u", Some(b"pw"), &[]))
            .unwrap();
        assert_eq!(pending_of(&v), None);
    }

    /// PW-15: makes clearing fail, and then the save must not have happened.
    #[test]
    fn saving_and_clearing_pending_are_one_transaction() {
        let t = TempVault::new();
        let mut v = t.create();
        let id = v
            .add_account(draft("One", "", "u", Some(b"old"), &[]))
            .unwrap();
        let target = PendingTarget::Existing(id);
        v.set_pending_password(pending_draft(target, b"copied"))
            .unwrap();
        v.conn
            .execute_batch(
                "CREATE TEMP TRIGGER keep BEFORE DELETE ON main.meta
                 BEGIN SELECT RAISE(ABORT, 'injected'); END",
            )
            .unwrap();

        assert!(
            v.add_account_clearing_pending(draft("Two", "", "u", Some(b"pw"), &[]))
                .is_err()
        );
        assert_eq!(v.accounts().len(), 1);
        assert!(
            v.update_account_clearing_pending(
                &id,
                draft("Renamed", "", "u", Some(b"new"), &[]),
                Rename::default()
            )
            .is_err()
        );
        assert_eq!(v.account(&id).unwrap().platform.as_str(), "One");
        assert!(v.save_pending_password().is_err());
        assert_eq!(password_of(&mut v, &id, 0).unwrap(), b"old");
        assert!(pending_of(&v).is_some());
        drop(v);

        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert_eq!(v.accounts().len(), 1, "nor on disk");
        assert_eq!(password_of(&mut v, &id, 0).unwrap(), b"old");
        assert_eq!(pending_of(&v), Some((target, b"copied".to_vec())));
    }

    #[test]
    fn saving_pending_replaces_only_that_password() {
        let t = TempVault::new();
        let mut v = t.create();
        let id = v
            .add_account(draft("Site", "a@b.test", "user", Some(b"old"), &["tag"]))
            .unwrap();
        let other = v
            .add_account(draft("Other", "", "o", Some(b"untouched"), &[]))
            .unwrap();
        let before = v.account(&id).unwrap().clone();
        let history = read_account_history(&v, &id);
        assert_eq!(password_of(&mut v, &id, 0).unwrap(), b"old", "now cached");

        v.set_pending_password(pending_draft(PendingTarget::Existing(id), b"new"))
            .unwrap();
        v.save_pending_password().unwrap();
        assert_eq!(
            password_of(&mut v, &id, 1).unwrap(),
            b"new",
            "not the cached one"
        );
        assert_eq!(password_of(&mut v, &other, 2).unwrap(), b"untouched");
        let after = v.account(&id).unwrap();
        assert_eq!(after.platform, before.platform, "not the sealed platform");
        assert_eq!(after.email, before.email);
        assert_eq!(after.username, before.username);
        assert_eq!(after.tags, before.tags);
        let now = read_account_history(&v, &id);
        assert_ne!(now.password.current, history.password.current);
        assert_eq!(now.platform.current, history.platform.current);
        assert_eq!(pending_of(&v), None);

        assert!(v.save_pending_password().is_err(), "nothing pending");
        v.set_pending_password(pending_draft(PendingTarget::New, b"n"))
            .unwrap();
        assert!(
            v.save_pending_password().is_err(),
            "no account to save it to"
        );
        v.set_pending_password(pending_draft(PendingTarget::Existing([3; 16]), b"n"))
            .unwrap();
        assert!(matches!(v.save_pending_password(), Err(Error::NotFound)));
        assert!(pending_of(&v).is_some());
    }

    #[test]
    fn generated_and_pending_values_never_reach_the_file_in_the_clear() {
        let t = TempVault::new();
        let mut v = t.create();
        let made = GeneratorOptions::default().generate().unwrap();
        v.set_pending_password(pending_draft(PendingTarget::New, made.as_slice()))
            .unwrap();
        let read = || std::fs::read(&t.path).unwrap();
        let absent = |bytes: &[u8]| {
            for needle in [
                made.as_slice(),
                b"PendingPlatform",
                b"Pending@example.test",
                b"PendingUser",
            ] {
                assert!(!bytes.windows(needle.len()).any(|w| w == needle));
            }
        };
        absent(&read());
        v.add_account_clearing_pending(draft("Saved", "", "u", Some(made.as_slice()), &[]))
            .unwrap();
        drop(v);
        absent(&read());
    }

    #[test]
    fn changing_master_keeps_data_and_updates_key_history() {
        let t = TempVault::new();
        let mut v = t.create();
        let id = v.add_account(draft("a", "", "", Some(b"pw"), &[])).unwrap();
        let kh_before = {
            let key = &v.state().unwrap().key;
            v.load_key_history(key).unwrap()
        };
        assert!(matches!(
            v.change_master(b"wrong-current-password", b"new-master-password"),
            Err(Error::WrongPassword)
        ));
        v.change_master(MASTER, b"new-master-password").unwrap();
        let kh_after = {
            let key = &v.state().unwrap().key;
            v.load_key_history(key).unwrap()
        };
        assert_ne!(kh_before.current, kh_after.current);
        assert_eq!(kh_after.prev, vec![kh_before.current]);
        assert_eq!(password_of(&mut v, &id, 0).unwrap(), b"pw");
        drop(v);

        let mut v = Vault::open(&t.path).unwrap();
        assert!(matches!(v.unlock(MASTER), Err(Error::WrongPassword)));
        v.unlock(b"new-master-password").unwrap();
        assert_eq!(password_of(&mut v, &id, 0).unwrap(), b"pw");
    }

    #[test]
    fn import_skips_duplicates_adopts_spellings_and_persists() {
        let t = TempVault::new();
        let mut v = t.create();
        let existing_id = v
            .add_account(draft(
                "GitHub",
                "Alice@Example.com",
                "",
                Some(b"old-pw"),
                &[],
            ))
            .unwrap();

        let csv = concat!(
            "platform,email,username,password\n",
            // Duplicate of existing vault account (different case + different password).
            "github,alice@example.com,ignored,new-pw-ignored\n",
            // New account adopting existing platform spelling and establishing a new email spelling.
            "github,Bob@Example.com,bob,bob-pw\n",
            // Duplicate of earlier row in the same file.
            "GITHUB,bob@example.com,bob2,other-pw\n",
            // New account with no email, adopting existing platform spelling.
            "GITHUB,,carol,carol-pw\n",
            // Duplicate by username with no email inside the same file.
            "github,,CAROL,carol-pw-2\n",
            // New account with no email and empty username.
            "Bank,,,bank-pw\n",
        );
        let rows = crate::import::parse(csv.as_bytes()).unwrap();
        let plan = v.plan_import(&rows).unwrap();
        assert_eq!(plan.to_add, 3);
        assert_eq!(plan.skipped.len(), 3);

        let summary = v.import(rows).unwrap();
        assert_eq!(summary.added, 3);
        assert_eq!(summary.skipped, 3);
        assert_eq!(v.accounts().len(), 4);

        // Existing password was not overwritten.
        assert_eq!(password_of(&mut v, &existing_id, 0).unwrap(), b"old-pw");

        // Imported accounts adopted the existing "GitHub" spelling.
        let bob = v
            .accounts()
            .iter()
            .find(|a| a.username.as_str() == "bob")
            .unwrap();
        assert_eq!(bob.platform.as_str(), "GitHub");
        assert_eq!(bob.email.as_str(), "Bob@Example.com");
        let bob_id = bob.id;
        assert_eq!(password_of(&mut v, &bob_id, 0).unwrap(), b"bob-pw");

        // Persist across reopen.
        drop(v);
        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert_eq!(v.accounts().len(), 4);
        assert_eq!(password_of(&mut v, &bob_id, 0).unwrap(), b"bob-pw");

        // Locked vault rejects plan_import and import.
        v.lock();
        let rows2 =
            crate::import::parse(b"platform,email,username,password\nX,x@x.com,,pw\n").unwrap();
        assert!(matches!(v.plan_import(&rows2), Err(Error::Locked)));
        assert!(matches!(v.import(rows2), Err(Error::Locked)));
    }

    #[test]
    fn secret_level_rules_and_refused_downgrade() {
        let t = TempVault::new();
        let mut v = t.create();

        let id = v
            .add_secret(SecretDraft {
                name: "  GitHub API  ",
                key: "  GITHUB_TOKEN  ",
                value: Some(b"  keep-spaces  "),
                level: SecretLevel::Secret,
                tags: &["dev"],
            })
            .unwrap();
        let entry = v.secret(&id).unwrap();
        assert_eq!(entry.name.as_str(), "GitHub API");
        assert_eq!(entry.key.as_str(), "GITHUB_TOKEN");
        assert_eq!(entry.level, SecretLevel::Secret);
        assert!(entry.visible_value.is_none());

        // reveal_secret must refuse Secret entries.
        assert!(matches!(v.reveal_secret(&id), Err(Error::Invalid(_))));
        // with_secret still reads the exact untrimmed value.
        assert_eq!(
            v.with_secret(&id, 0, |b| b.to_vec()).unwrap(),
            b"  keep-spaces  "
        );

        // Downgrading Secret -> Hidden or Secret -> Visible without a new value fails.
        assert!(matches!(
            v.update_secret(
                &id,
                SecretDraft {
                    name: "GitHub API",
                    key: "GITHUB_TOKEN",
                    value: None,
                    level: SecretLevel::Hidden,
                    tags: &["dev"],
                },
            ),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            v.update_secret(
                &id,
                SecretDraft {
                    name: "GitHub API",
                    key: "GITHUB_TOKEN",
                    value: None,
                    level: SecretLevel::Visible,
                    tags: &["dev"],
                },
            ),
            Err(Error::Invalid(_))
        ));

        // Downgrading Secret -> Hidden WITH a new value succeeds and allows reveal_secret.
        v.update_secret(
            &id,
            SecretDraft {
                name: "GitHub API",
                key: "GITHUB_TOKEN",
                value: Some(b"new-hidden-val"),
                level: SecretLevel::Hidden,
                tags: &["dev"],
            },
        )
        .unwrap();
        assert_eq!(v.secret(&id).unwrap().level, SecretLevel::Hidden);
        assert!(v.secret(&id).unwrap().visible_value.is_none());
        assert_eq!(v.reveal_secret(&id).unwrap().as_slice(), b"new-hidden-val");

        // Changing Hidden -> Visible without a new value keeps value and populates visible_value.
        v.update_secret(
            &id,
            SecretDraft {
                name: "GitHub API",
                key: "GITHUB_TOKEN",
                value: None,
                level: SecretLevel::Visible,
                tags: &["dev"],
            },
        )
        .unwrap();
        assert_eq!(v.secret(&id).unwrap().level, SecretLevel::Visible);
        assert_eq!(
            v.secret(&id)
                .unwrap()
                .visible_value
                .as_deref()
                .map(String::as_str),
            Some("new-hidden-val")
        );

        // Raising Visible -> Secret without a new value is allowed and clears visible_value.
        v.update_secret(
            &id,
            SecretDraft {
                name: "GitHub API",
                key: "GITHUB_TOKEN",
                value: None,
                level: SecretLevel::Secret,
                tags: &["dev"],
            },
        )
        .unwrap();
        assert_eq!(v.secret(&id).unwrap().level, SecretLevel::Secret);
        assert!(v.secret(&id).unwrap().visible_value.is_none());
        assert_eq!(
            v.with_secret(&id, 100, |b| b.to_vec()).unwrap(),
            b"new-hidden-val"
        );
        assert!(matches!(v.reveal_secret(&id), Err(Error::Invalid(_))));
    }

    #[test]
    fn secret_validation_rejects_multiline_and_bounds() {
        let t = TempVault::new();
        let mut v = t.create();

        for bad_val in [
            b"line1\nline2".as_slice(),
            b"line1\rline2".as_slice(),
            b"line1\r\nline2".as_slice(),
            b"".as_slice(),
        ] {
            assert!(matches!(
                v.add_secret(SecretDraft {
                    name: "Bad",
                    key: "K",
                    value: Some(bad_val),
                    level: SecretLevel::Secret,
                    tags: &[],
                }),
                Err(Error::Invalid(_))
            ));
        }

        let long_name = "a".repeat(101);
        assert!(matches!(
            v.add_secret(SecretDraft {
                name: &long_name,
                key: "",
                value: Some(b"ok"),
                level: SecretLevel::Visible,
                tags: &[],
            }),
            Err(Error::Invalid(_))
        ));

        let long_key = "k".repeat(101);
        assert!(matches!(
            v.add_secret(SecretDraft {
                name: "ok",
                key: &long_key,
                value: Some(b"ok"),
                level: SecretLevel::Visible,
                tags: &[],
            }),
            Err(Error::Invalid(_))
        ));

        let long_val = vec![b'x'; 4097];
        assert!(matches!(
            v.add_secret(SecretDraft {
                name: "ok",
                key: "",
                value: Some(&long_val),
                level: SecretLevel::Secret,
                tags: &[],
            }),
            Err(Error::Invalid(_))
        ));

        // Duplicate name + key are allowed (no deduplication).
        let id1 = v
            .add_secret(SecretDraft {
                name: "Dup",
                key: "SAME",
                value: Some(b"v1"),
                level: SecretLevel::Visible,
                tags: &[],
            })
            .unwrap();
        let id2 = v
            .add_secret(SecretDraft {
                name: "Dup",
                key: "SAME",
                value: Some(b"v2"),
                level: SecretLevel::Visible,
                tags: &[],
            })
            .unwrap();
        assert_ne!(id1, id2);
        assert_eq!(v.secrets().len(), 2);
    }

    #[test]
    fn secret_tampered_swapped_and_unknown_level() {
        let t = TempVault::new();
        let mut v = t.create();
        let id1 = v
            .add_secret(SecretDraft {
                name: "One",
                key: "ONE",
                value: Some(b"secret-one"),
                level: SecretLevel::Visible,
                tags: &[],
            })
            .unwrap();
        let id2 = v
            .add_secret(SecretDraft {
                name: "Two",
                key: "TWO",
                value: Some(b"secret-two"),
                level: SecretLevel::Hidden,
                tags: &[],
            })
            .unwrap();

        // Unknown level byte sealed directly with the vault key decodes as Secret.
        let id3: SecretId = crypto::random_bytes().unwrap();
        let key = &v.state().unwrap().key;
        let name_ct = v
            .seal_secret_field(key, "secret.name", "secrets.name", &id3, b"UnknownLvl")
            .unwrap();
        let key_ct = v
            .seal_secret_field(key, "secret.key", "secrets.key", &id3, b"UNK")
            .unwrap();
        let mut val_plain = SecretBuf::zeroed(4);
        val_plain
            .as_mut_slice()
            .copy_from_slice(&[99, b'x', b'y', b'z']);
        let val_ct = v
            .seal_secret_field(
                key,
                "secret.value",
                "secrets.value",
                &id3,
                val_plain.as_slice(),
            )
            .unwrap();
        let tags_ct = v
            .seal_secret_field(
                key,
                "secret.tags",
                "secrets.tags",
                &id3,
                &encode_tags(&[]).unwrap(),
            )
            .unwrap();
        let hist_ct = v
            .seal_secret_field(
                key,
                "secret.history",
                "secrets.history",
                &id3,
                &SecretHistory::fresh().unwrap().encode(),
            )
            .unwrap();
        let raw = t.raw();
        raw.execute(
            "INSERT INTO secrets (id, name, key, value, tags, history) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![&id3[..], name_ct, key_ct, val_ct, tags_ct, hist_ct],
        )
        .unwrap();

        // Swap value blob of id2 onto id1 (AAD must reject it).
        let blob2: Vec<u8> = raw
            .query_row("SELECT value FROM secrets WHERE id = ?1", [&id2[..]], |r| {
                r.get(0)
            })
            .unwrap();
        raw.execute(
            "UPDATE secrets SET value = ?2 WHERE id = ?1",
            params![&id1[..], blob2],
        )
        .unwrap();
        drop(raw);
        drop(v);

        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert!(v.secret(&id1).unwrap().damaged);
        assert!(!v.secret(&id2).unwrap().damaged);
        let u = v.secret(&id3).unwrap();
        assert!(!u.damaged);
        assert_eq!(u.level, SecretLevel::Secret);
        assert!(u.visible_value.is_none());
        assert!(matches!(v.reveal_secret(&id3), Err(Error::Invalid(_))));
    }

    #[test]
    fn secret_persistence_delete_tag_tombstone_shared_cache_and_no_plaintext() {
        let t = TempVault::new();
        let mut v = t.create();
        v.set_settings(Settings {
            plaintext_cache_secs: 60,
            ..Settings::default()
        })
        .unwrap();

        let acct_id = v
            .add_account(draft(
                "GitHub",
                "a@b.com",
                "a",
                Some(b"acct-pw-canary"),
                &["shared"],
            ))
            .unwrap();
        let sec_id = v
            .add_secret(SecretDraft {
                name: "API Token",
                key: "API_TOKEN_CANARY",
                value: Some(b"sec-val-canary"),
                level: SecretLevel::Hidden,
                tags: &["shared"],
            })
            .unwrap();
        let vis_id = v
            .add_secret(SecretDraft {
                name: "Endpoint",
                key: "API_URL",
                value: Some(b"https://vis-canary.example"),
                level: SecretLevel::Visible,
                tags: &[],
            })
            .unwrap();

        // Plaintext values must never appear in the database file.
        drop(v);
        let bytes = std::fs::read(&t.path).unwrap();
        for needle in [
            b"API_TOKEN_CANARY".as_slice(),
            b"sec-val-canary".as_slice(),
            b"vis-canary.example".as_slice(),
        ] {
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle),
                "found plaintext in db file"
            );
        }

        // Persist across reopen.
        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert_eq!(v.secrets().len(), 2);
        assert_eq!(
            v.secret(&vis_id)
                .unwrap()
                .visible_value
                .as_deref()
                .map(String::as_str),
            Some("https://vis-canary.example")
        );

        // Shared cache between account password and secret value.
        let d0 = v.decryption_count();
        assert_eq!(
            password_of(&mut v, &acct_id, 100).unwrap(),
            b"acct-pw-canary"
        );
        assert_eq!(v.decryption_count(), d0 + 1);
        assert_eq!(
            password_of(&mut v, &acct_id, 200).unwrap(),
            b"acct-pw-canary"
        );
        assert_eq!(v.decryption_count(), d0 + 1);
        // Reading a secret replaces the cached password.
        assert_eq!(
            v.with_secret(&sec_id, 300, |b| b.to_vec()).unwrap(),
            b"sec-val-canary"
        );
        assert_eq!(v.decryption_count(), d0 + 2);
        assert_eq!(
            v.with_secret(&sec_id, 400, |b| b.to_vec()).unwrap(),
            b"sec-val-canary"
        );
        assert_eq!(v.decryption_count(), d0 + 2);
        // Reading the account password again misses because the secret replaced it.
        assert_eq!(
            password_of(&mut v, &acct_id, 500).unwrap(),
            b"acct-pw-canary"
        );
        assert_eq!(v.decryption_count(), d0 + 3);

        // delete_tag removes the tag from both accounts and secrets without bumping revisions.
        let tag_id = v.tags()[0].id;
        let acct_rev_before = read_account_history(&v, &acct_id).tags.current;
        let sec_rev_before = v
            .load_secret_history(&v.state().unwrap().key, &sec_id)
            .unwrap()
            .tags
            .current;
        v.delete_tag(&tag_id).unwrap();
        assert!(v.account(&acct_id).unwrap().tags.is_empty());
        assert!(v.secret(&sec_id).unwrap().tags.is_empty());
        assert_eq!(
            read_account_history(&v, &acct_id).tags.current,
            acct_rev_before
        );
        assert_eq!(
            v.load_secret_history(&v.state().unwrap().key, &sec_id)
                .unwrap()
                .tags
                .current,
            sec_rev_before
        );

        // delete_secret writes a tombstone and wipes the cache.
        v.with_secret(&sec_id, 600, |b| b.to_vec()).unwrap();
        assert!(v.cache_deadline().is_some());
        v.delete_secret(&sec_id).unwrap();
        assert!(v.cache_deadline().is_none());
        assert!(v.secret(&sec_id).is_none());
        let raw = t.raw();
        let tombstones: i64 = raw
            .query_row(
                "SELECT COUNT(*) FROM deleted_secrets WHERE id = ?1",
                [&sec_id[..]],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tombstones, 1);

        // lock clears secrets from memory.
        v.lock();
        assert!(v.secrets().is_empty());
    }

    #[test]
    fn non_blob_columns_in_accounts_secrets_and_tags_do_not_block_unlock() {
        let t = TempVault::new();
        let mut v = t.create();
        let good_acct = v
            .add_account(draft("good", "a@b.com", "", Some(b"pw-good"), &["tag"]))
            .unwrap();
        let bad_acct = v
            .add_account(draft("bad", "b@b.com", "", Some(b"pw-bad"), &[]))
            .unwrap();
        let good_sec = v
            .add_secret(SecretDraft {
                name: "GoodSec",
                key: "GOOD",
                value: Some(b"val-good"),
                level: SecretLevel::Visible,
                tags: &["tag"],
            })
            .unwrap();
        let bad_sec = v
            .add_secret(SecretDraft {
                name: "BadSec",
                key: "BAD",
                value: Some(b"val-bad"),
                level: SecretLevel::Hidden,
                tags: &[],
            })
            .unwrap();
        drop(v);

        let raw = t.raw();
        raw.execute(
            "UPDATE accounts SET platform = 'not-a-blob' WHERE id = ?1",
            [&bad_acct[..]],
        )
        .unwrap();
        raw.execute(
            "INSERT INTO accounts (id, platform, email, username, password, tags, history)
             VALUES ('non-blob-id', x'00', x'00', x'00', x'00', x'00', x'00')",
            [],
        )
        .unwrap();
        raw.execute(
            "UPDATE secrets SET value = 42 WHERE id = ?1",
            [&bad_sec[..]],
        )
        .unwrap();
        raw.execute(
            "INSERT INTO secrets (id, name, key, value, tags, history)
             VALUES (123, x'00', x'00', x'00', x'00', x'00')",
            [],
        )
        .unwrap();
        raw.execute(
            "UPDATE meta SET value = 'not-a-blob' WHERE key = 'tags'",
            [],
        )
        .unwrap();
        drop(raw);

        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert!(v.tags().is_empty());
        assert_eq!(v.accounts().len(), 2);
        assert!(!v.account(&good_acct).unwrap().damaged);
        assert!(v.account(&good_acct).unwrap().tags.is_empty());
        assert!(v.account(&bad_acct).unwrap().damaged);
        assert_eq!(v.secrets().len(), 2);
        assert!(!v.secret(&good_sec).unwrap().damaged);
        assert!(v.secret(&bad_sec).unwrap().damaged);
    }

    #[test]
    fn non_blob_and_oversized_header_meta_are_unsupported_format() {
        // Non-BLOB vault_id.
        let t1 = TempVault::new();
        drop(t1.create());
        t1.raw()
            .execute("UPDATE meta SET value = 'bad' WHERE key = 'vault_id'", [])
            .unwrap();
        assert!(matches!(
            Vault::open(&t1.path),
            Err(Error::UnsupportedFormat)
        ));

        // Non-BLOB wrapped_key.
        let t2 = TempVault::new();
        drop(t2.create());
        t2.raw()
            .execute("UPDATE meta SET value = 99 WHERE key = 'wrapped_key'", [])
            .unwrap();
        assert!(matches!(
            Vault::open(&t2.path),
            Err(Error::UnsupportedFormat)
        ));

        // Oversized wrapped_key (> 1024 bytes).
        let t3 = TempVault::new();
        drop(t3.create());
        let big = vec![0u8; MAX_WRAPPED_KEY_LEN as usize + 1];
        t3.raw()
            .execute(
                "UPDATE meta SET value = ?1 WHERE key = 'wrapped_key'",
                params![big],
            )
            .unwrap();
        assert!(matches!(
            Vault::open(&t3.path),
            Err(Error::UnsupportedFormat)
        ));
    }

    #[test]
    fn tag_registry_decode_rejects_huge_deleted_count_without_allocating() {
        let mut bytes = Vec::new();
        bytes.push(TAG_REGISTRY_FORMAT);
        bytes.extend_from_slice(&0u32.to_le_bytes()); // 0 entries
        bytes.extend_from_slice(&u32::MAX.to_le_bytes()); // huge deleted_count
        assert!(TagRegistry::decode(&bytes).is_none());
    }

    #[test]
    fn set_aside_moves_wal_and_shm_sidecars() {
        let t = TempVault::new();
        std::fs::write(&t.path, b"db").unwrap();
        let wal = t.dir.join("vault.db-wal");
        let shm = t.dir.join("vault.db-shm");
        std::fs::write(&wal, b"wal").unwrap();
        std::fs::write(&shm, b"shm").unwrap();

        let dest = set_aside(&t.path, "20261228-010203").unwrap();
        assert!(!t.path.exists());
        assert!(!wal.exists());
        assert!(!shm.exists());
        assert_eq!(std::fs::read(&dest).unwrap(), b"db");
        assert_eq!(std::fs::read(sidecar_path(&dest, "-wal")).unwrap(), b"wal");
        assert_eq!(std::fs::read(sidecar_path(&dest, "-shm")).unwrap(), b"shm");
    }

    #[cfg(unix)]
    #[test]
    fn set_aside_and_create_do_not_overwrite_dangling_symlink() {
        use std::os::unix::fs::symlink;

        let t = TempVault::new();
        let dangling = t.dir.join("vault.db.invalid-20261228-010203");
        symlink(t.dir.join("missing-target"), &dangling).unwrap();
        std::fs::write(&t.path, b"db").unwrap();

        let dest = set_aside(&t.path, "20261228-010203").unwrap();
        assert_eq!(
            dest.file_name().unwrap().to_str().unwrap(),
            "vault.db.invalid-20261228-010203-2"
        );
        assert!(std::fs::symlink_metadata(&dangling).is_ok());

        let t2 = TempVault::new();
        symlink(t2.dir.join("missing-target"), &t2.path).unwrap();
        assert!(matches!(
            Vault::create_with_kdf(&t2.path, MASTER, FAST),
            Err(Error::AlreadyExists)
        ));
    }

    #[test]
    fn create_with_kdf_cleans_stale_tmp_journal() {
        let t = TempVault::new();
        let tmp = sidecar_path(&t.path, ".creating");
        let tmp_journal = sidecar_path(&tmp, "-journal");
        std::fs::write(&tmp, b"stale-tmp").unwrap();
        std::fs::write(&tmp_journal, b"stale-journal").unwrap();

        let _v = Vault::create_with_kdf(&t.path, MASTER, FAST).unwrap();
        assert!(!tmp.exists());
        assert!(!tmp_journal.exists());
    }

    #[test]
    fn delete_account_returns_not_found_for_unknown_id() {
        let t = TempVault::new();
        let mut v = t.create();
        let unknown: AccountId = [0xAB; 16];
        assert!(matches!(v.delete_account(&unknown), Err(Error::NotFound)));
    }

    #[test]
    fn malformed_row_ids_are_counted_and_reported_without_blocking_valid_rows() {
        use std::sync::{Arc, Mutex};

        #[derive(Clone, Default)]
        struct Capture(Arc<Mutex<Vec<Event>>>);
        impl observe::Sink for Capture {
            fn record(&self, event: &Event) {
                self.0.lock().unwrap().push(event.clone());
            }
        }

        let capture = Capture::default();
        let installed = observe::install(Box::new(capture.clone()));

        let t = TempVault::new();
        let mut v = t.create();
        assert_eq!(v.malformed_row_count(), 0);
        let acc_id = v
            .add_account(AccountDraft {
                platform: "example.com",
                email: "a@example.com",
                username: "alice",
                password: Some(b"pw"),
                tags: &[],
            })
            .unwrap();
        let sec_id = v
            .add_secret(SecretDraft {
                name: "Token",
                key: "api",
                value: Some(b"secret"),
                level: SecretLevel::Secret,
                tags: &[],
            })
            .unwrap();
        drop(v);

        let conn = Connection::open(&t.path).unwrap();
        conn.execute(
            "INSERT INTO accounts (id, platform, email, username, password, tags, history) VALUES (X'010203', X'', X'', X'', X'', X'', X'')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO accounts (id, platform, email, username, password, tags, history) VALUES ('not-a-blob', X'', X'', X'', X'', X'', X'')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO secrets (id, name, key, value, tags, history) VALUES (X'0405', X'', X'', X'', X'', X'')",
            [],
        )
        .unwrap();
        drop(conn);

        let mut v = Vault::open(&t.path).unwrap();
        assert_eq!(v.malformed_row_count(), 0);
        v.unlock(MASTER).unwrap();
        assert_eq!(v.malformed_row_count(), 3);
        assert_eq!(v.accounts().len(), 1);
        assert_eq!(v.accounts()[0].id, acc_id);
        assert_eq!(v.secrets().len(), 1);
        assert_eq!(v.secrets()[0].id, sec_id);
        if installed {
            let events = capture.0.lock().unwrap();
            assert!(events.contains(&Event::MalformedRows { count: 3 }));
        }
        v.lock();
        assert_eq!(v.malformed_row_count(), 0);
    }
}
