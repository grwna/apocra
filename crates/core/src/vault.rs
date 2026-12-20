//! The encrypted store and the unlocked session.
//!
//! Key hierarchy: master password -> (Argon2id) -> wrapping key -> unwraps a
//! random 256-bit vault key -> encrypts every field. Changing the master
//! password therefore only rewrites one small blob, atomically.
//!
//! Every ciphertext's AAD names its vault, row and field, so ciphertexts cannot
//! be swapped between accounts or vaults. Account names are encrypted too: a
//! stolen file reveals only how many accounts there are.

use crate::crypto::{self, KdfParams, SALT_LEN};
use crate::observe::{self, AccountRef, Blob, Event};
use crate::settings::{Settings, UiPrefs};
use crate::{Error, Result, SecretBuf};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const APPLICATION_ID: i32 = 0x4C4B_4559; // "LKEY"
const SCHEMA_VERSION: i32 = 1;
const MIN_MASTER_CHARS: usize = 8;

pub type AccountId = [u8; 16];

/// Account metadata, decrypted while unlocked. Deliberately has no password
/// field: the only way to reach a password is [`Vault::with_password`].
#[derive(Clone)]
pub struct Account {
    pub id: AccountId,
    pub name: Zeroizing<String>,
    pub username: Zeroizing<String>,
    /// Name or username failed authentication, so they are placeholders.
    pub damaged: bool,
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
            Ok(key) if key.len() == crypto::KEY_LEN => Ok(VaultKey(key)),
            _ => {
                observe::emit(|| Event::UnlockRejected);
                Err(Error::WrongPassword)
            }
        }
    }
}

/// An unwrapped vault key, passed from [`UnlockRequest::derive`] to
/// [`Vault::finish_unlock`].
pub struct VaultKey(SecretBuf);

/// At most one plaintext at a time, wiped when it expires or is replaced.
struct PlaintextCache {
    id: AccountId,
    plaintext: SecretBuf,
    expires_ms: u64,
}

struct Unlocked {
    key: SecretBuf,
    accounts: Vec<Account>,
    settings: Settings,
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
    out.extend_from_slice(b"latchkey/v1/");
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

fn check_master(master: &[u8]) -> Result<()> {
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

fn open_connection(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    // secure_delete zeroes freed pages, so removed ciphertext does not linger.
    conn.execute_batch(
        "PRAGMA secure_delete = ON;
         PRAGMA synchronous = FULL;
         PRAGMA temp_store = MEMORY;",
    )?;
    Ok(conn)
}

/// SQLite reports a file that isn't a database when first reading it. Other
/// errors, such as the file being busy, keep their real cause.
fn not_a_database_is_unsupported(e: Error) -> Error {
    match e {
        Error::Db(rusqlite::Error::SqliteFailure(f, _))
            if f.code == rusqlite::ErrorCode::NotADatabase =>
        {
            Error::UnsupportedFormat
        }
        other => other,
    }
}

fn put_meta(conn: &Connection, key: &'static str, value: &[u8]) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    observe::emit(|| Event::DbWrite {
        operation: "UPSERT",
        target: key,
        account: None,
        bytes: value.len(),
    });
    Ok(())
}

fn get_meta(conn: &Connection, key: &'static str) -> Result<Option<Vec<u8>>> {
    let value: Option<Vec<u8>> = conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?;
    observe::emit(|| Event::DbRead {
        target: key,
        account: None,
        value: value.as_deref().map(Blob::of_stored),
    });
    Ok(value)
}

fn require_meta<const N: usize>(conn: &Connection, key: &'static str) -> Result<[u8; N]> {
    get_meta(conn, key)?
        .and_then(|v| v.try_into().ok())
        .ok_or(Error::UnsupportedFormat)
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
    accounts.sort_by_cached_key(|a| (a.name.to_lowercase(), a.username.to_lowercase()));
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
        if path.exists() {
            return Err(Error::AlreadyExists);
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

        // Built under a temporary name and renamed once complete, so a crash
        // here can never leave a half-made file that blocks first-run setup.
        let tmp = path.with_extension("db.creating");
        let _ = std::fs::remove_file(&tmp);
        let mut conn = open_connection(&tmp)?;
        let tx = conn.transaction()?;
        tx.execute_batch(&format!(
            "PRAGMA application_id = {APPLICATION_ID};
             PRAGMA user_version = {SCHEMA_VERSION};
             CREATE TABLE meta (key TEXT PRIMARY KEY, value BLOB NOT NULL) WITHOUT ROWID;
             CREATE TABLE accounts (
                 id       BLOB PRIMARY KEY,
                 name     BLOB NOT NULL,
                 username BLOB NOT NULL,
                 password BLOB NOT NULL
             ) WITHOUT ROWID;"
        ))?;
        put_meta(&tx, "vault_id", &vault_id)?;
        put_meta(&tx, "salt", &salt)?;
        put_meta(&tx, "kdf", &kdf_bytes(kdf))?;
        put_meta(&tx, "wrapped_key", &wrapped_key)?;
        tx.commit()?;
        drop(conn);
        std::fs::rename(&tmp, path)?;

        let conn = open_connection(path)?;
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
        vault.finish_unlock(VaultKey(key))?;
        Ok(vault)
    }

    /// Opens an existing vault, locked.
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Err(Error::NotFound);
        }
        let conn = open_connection(path).map_err(not_a_database_is_unsupported)?;
        let application_id: i32 = conn
            .query_row("PRAGMA application_id", [], |r| r.get(0))
            .map_err(|e| not_a_database_is_unsupported(e.into()))?;
        let version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if application_id != APPLICATION_ID || version != SCHEMA_VERSION {
            return Err(Error::UnsupportedFormat);
        }
        let header = UnlockRequest {
            vault_id: require_meta(&conn, "vault_id")?,
            salt: require_meta(&conn, "salt")?,
            kdf: kdf_from_bytes(require_meta(&conn, "kdf")?).validate()?,
            wrapped_key: get_meta(&conn, "wrapped_key")?.ok_or(Error::UnsupportedFormat)?,
        };
        // Vaults made before these preferences existed have no row: defaults apply.
        let ui_prefs = get_meta(&conn, "ui_prefs")?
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
        let key = key.0;
        let accounts = self.load_accounts(&key)?;
        // Damaged settings fall back to the defaults, which are the safe ones.
        let settings = get_meta(&self.conn, "settings")?
            .and_then(|blob| open(&key, &self.settings_aad(), "settings", None, &blob).ok())
            .and_then(|plain| Settings::decode(plain.as_slice()))
            .unwrap_or_default();
        observe::emit(|| Event::Unlocked {
            accounts: accounts.len(),
            damaged: accounts.iter().filter(|a| a.damaged).count(),
        });
        self.unlocked = Some(Unlocked {
            key,
            accounts,
            settings,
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

    fn load_accounts(&self, key: &SecretBuf) -> Result<Vec<Account>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, username FROM accounts")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, Vec<u8>>(2)?,
            ))
        })?;
        let mut accounts = Vec::new();
        for row in rows {
            let (id, name, username) = row?;
            let Ok(id) = AccountId::try_from(id) else {
                continue;
            };
            observe::emit(|| Event::DbRead {
                target: "accounts.name",
                account: Some(account_ref(&id)),
                value: Some(Blob::of_stored(&name)),
            });
            observe::emit(|| Event::DbRead {
                target: "accounts.username",
                account: Some(account_ref(&id)),
                value: Some(Blob::of_stored(&username)),
            });
            // One damaged row must not lock the user out of all the others.
            let account = match (
                self.open_text(key, "name", &id, &name),
                self.open_text(key, "username", &id, &username),
            ) {
                (Ok(name), Ok(username)) => Account {
                    id,
                    name,
                    username,
                    damaged: false,
                },
                _ => Account {
                    id,
                    name: Zeroizing::new("(damaged entry)".to_owned()),
                    username: Zeroizing::new(String::new()),
                    damaged: true,
                },
            };
            accounts.push(account);
        }
        sort_accounts(&mut accounts);
        Ok(accounts)
    }

    /// Accounts sorted by name.
    pub fn accounts(&self) -> &[Account] {
        self.unlocked.as_ref().map_or(&[], |u| &u.accounts)
    }

    pub fn account(&self, id: &AccountId) -> Option<&Account> {
        self.accounts().iter().find(|a| &a.id == id)
    }

    pub fn add_account(
        &mut self,
        name: &str,
        username: &str,
        password: &[u8],
    ) -> Result<AccountId> {
        let name = name.trim();
        let username = username.trim();
        if name.is_empty() {
            return Err(Error::Invalid("Enter an account name."));
        }
        if password.is_empty() {
            return Err(Error::Invalid("Enter a password."));
        }
        let id: AccountId = crypto::random_bytes()?;
        let key = &self.state()?.key;
        let name_ct = self.seal_field(key, "name", &id, name.as_bytes())?;
        let user_ct = self.seal_field(key, "username", &id, username.as_bytes())?;
        let pass_ct = self.seal_field(key, "password", &id, password)?;
        self.conn.execute(
            "INSERT INTO accounts (id, name, username, password) VALUES (?1, ?2, ?3, ?4)",
            params![&id[..], name_ct, user_ct, pass_ct],
        )?;
        observe::emit(|| Event::DbWrite {
            operation: "INSERT",
            target: "accounts",
            account: Some(account_ref(&id)),
            bytes: name_ct.len() + user_ct.len() + pass_ct.len(),
        });

        let state = self.state_mut()?;
        state.accounts.push(Account {
            id,
            name: Zeroizing::new(name.to_owned()),
            username: Zeroizing::new(username.to_owned()),
            damaged: false,
        });
        sort_accounts(&mut state.accounts);
        Ok(id)
    }

    /// Updates an account. `new_password` of `None` keeps the current one.
    pub fn update_account(
        &mut self,
        id: &AccountId,
        name: &str,
        username: &str,
        new_password: Option<&[u8]>,
    ) -> Result<()> {
        let name = name.trim();
        let username = username.trim();
        if name.is_empty() {
            return Err(Error::Invalid("Enter an account name."));
        }
        if new_password.is_some_and(<[u8]>::is_empty) {
            return Err(Error::Invalid("Enter a password."));
        }
        let key = &self.state()?.key;
        let name_ct = self.seal_field(key, "name", id, name.as_bytes())?;
        let user_ct = self.seal_field(key, "username", id, username.as_bytes())?;
        let pass_ct = new_password
            .map(|p| self.seal_field(key, "password", id, p))
            .transpose()?;

        let changed = self.conn.execute(
            "UPDATE accounts SET name = ?2, username = ?3, password = COALESCE(?4, password)
             WHERE id = ?1",
            params![&id[..], name_ct, user_ct, pass_ct],
        )?;
        if changed == 0 {
            return Err(Error::NotFound);
        }
        observe::emit(|| Event::DbWrite {
            operation: "UPDATE",
            target: "accounts",
            account: Some(account_ref(id)),
            bytes: name_ct.len() + user_ct.len() + pass_ct.as_ref().map_or(0, Vec::len),
        });

        let state = self.state_mut()?;
        wipe_cache(state, "account edited");
        if let Some(account) = state.accounts.iter_mut().find(|a| &a.id == id) {
            account.name = Zeroizing::new(name.to_owned());
            account.username = Zeroizing::new(username.to_owned());
            account.damaged = false;
        }
        sort_accounts(&mut state.accounts);
        Ok(())
    }

    pub fn delete_account(&mut self, id: &AccountId) -> Result<()> {
        self.state()?;
        self.conn
            .execute("DELETE FROM accounts WHERE id = ?1", [&id[..]])?;
        observe::emit(|| Event::DbWrite {
            operation: "DELETE",
            target: "accounts",
            account: Some(account_ref(id)),
            bytes: 0,
        });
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
            if &cache.id == id && now_ms < cache.expires_ms {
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
                id: *id,
                plaintext,
                expires_ms: now_ms.saturating_add(ttl_ms),
            });
        }
        Ok(result)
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

    /// Re-wraps the vault key under a new master password. No account rows
    /// change, so this is a single atomic write.
    pub fn change_master(&mut self, current: &[u8], new: &[u8]) -> Result<()> {
        self.state()?;
        check_master(new)?;
        // Proves knowledge of the current password, not just an unlocked screen.
        self.header.derive(current)?;

        let vault_id = self.header.vault_id;
        let kdf = KdfParams::DEFAULT;
        let salt: [u8; SALT_LEN] = crypto::random_bytes()?;
        let wrapping = derive_key(new, &salt, kdf)?;
        let wrapped_key = seal(
            &wrapping,
            &wrap_aad(&vault_id, &salt, kdf),
            "vault key",
            None,
            self.state()?.key.as_slice(),
        )?;

        let tx = self.conn.transaction()?;
        put_meta(&tx, "salt", &salt)?;
        put_meta(&tx, "kdf", &kdf_bytes(kdf))?;
        put_meta(&tx, "wrapped_key", &wrapped_key)?;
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
    use crate::settings::{CloseAction, ThemeChoice};
    use std::path::PathBuf;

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
            let dir = std::env::temp_dir().join(format!("latchkey-test-{name}"));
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

    fn password_of(v: &mut Vault, id: &AccountId, now: u64) -> Result<Vec<u8>> {
        v.with_password(id, now, |p| p.to_vec())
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
    fn data_survives_reopen() {
        let t = TempVault::new();
        let mut v = t.create();
        let id = v.add_account("GitHub", "me", b"s3cret").unwrap();
        drop(v);
        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert_eq!(v.accounts().len(), 1);
        assert_eq!(v.accounts()[0].name.as_str(), "GitHub");
        assert_eq!(v.accounts()[0].username.as_str(), "me");
        assert_eq!(password_of(&mut v, &id, 0).unwrap(), b"s3cret");
    }

    #[test]
    fn nothing_sensitive_reaches_the_file() {
        let t = TempVault::new();
        let mut v = t.create();
        let keep = v
            .add_account("VisibleName", "VisibleUser", b"PlainPassword123")
            .unwrap();
        let gone = v
            .add_account("RemovedName", "RemovedUser", b"RemovedPassword456")
            .unwrap();
        v.delete_account(&gone).unwrap();
        v.update_account(&keep, "VisibleName", "VisibleUser", Some(b"NewPassword789"))
            .unwrap();
        drop(v);

        let bytes = std::fs::read(&t.path).unwrap();
        for needle in [
            &b"VisibleName"[..],
            b"VisibleUser",
            b"PlainPassword123",
            b"RemovedName",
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
        let id = v.add_account("a", "", b"pw").unwrap();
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
        let id = v.add_account("a", "", b"pw").unwrap();
        password_of(&mut v, &id, 0).unwrap();
        v.lock();
        assert!(v.accounts().is_empty());
        assert!(v.cache_deadline().is_none());
        assert!(matches!(password_of(&mut v, &id, 0), Err(Error::Locked)));
        assert!(matches!(v.add_account("b", "", b"p"), Err(Error::Locked)));
        assert!(matches!(v.delete_account(&id), Err(Error::Locked)));
        assert!(matches!(v.settings(), Err(Error::Locked)));
        assert!(matches!(
            v.change_master(MASTER, b"another-password"),
            Err(Error::Locked)
        ));
    }

    #[test]
    fn swapping_ciphertext_between_rows_is_detected() {
        let t = TempVault::new();
        let mut v = t.create();
        let a = v.add_account("a", "", b"password-a").unwrap();
        let b = v.add_account("b", "", b"password-b").unwrap();
        drop(v);

        // An attacker with write access points b's row at a's password.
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
        drop(raw);

        let mut v = Vault::open(&t.path).unwrap();
        v.unlock(MASTER).unwrap();
        assert_eq!(password_of(&mut v, &a, 0).unwrap(), b"password-a");
        assert!(matches!(password_of(&mut v, &b, 0), Err(Error::Corrupt)));
    }

    #[test]
    fn one_damaged_row_does_not_block_the_rest() {
        let t = TempVault::new();
        let mut v = t.create();
        let good = v.add_account("good", "", b"pw-good").unwrap();
        let bad = v.add_account("bad", "", b"pw-bad").unwrap();
        drop(v);
        t.raw()
            .execute("UPDATE accounts SET name = x'00' WHERE id = ?1", [&bad[..]])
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
    fn not_a_vault_is_refused() {
        let t = TempVault::new();
        std::fs::write(&t.path, b"this is not a database at all, not even close").unwrap();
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
    fn leftovers_of_an_interrupted_create_do_not_block_setup() {
        let t = TempVault::new();
        std::fs::write(t.path.with_extension("db.creating"), b"partial").unwrap();
        assert!(!Vault::exists(&t.path));
        drop(t.create());
        assert!(Vault::exists(&t.path));
        assert!(!t.path.with_extension("db.creating").exists());
    }

    #[test]
    fn a_sqlite_file_from_another_app_is_refused() {
        let t = TempVault::new();
        let other = Connection::open(&t.path).unwrap();
        other
            .execute_batch("CREATE TABLE notes (body TEXT);")
            .unwrap();
        drop(other);
        assert!(matches!(
            Vault::open(&t.path),
            Err(Error::UnsupportedFormat)
        ));
    }

    #[test]
    fn short_master_password_is_refused() {
        let t = TempVault::new();
        assert!(matches!(
            Vault::create_with_kdf(&t.path, b"short", FAST),
            Err(Error::Invalid(_))
        ));
        assert!(!t.path.exists());
    }

    #[test]
    fn repeat_presses_inside_the_window_do_not_decrypt_again() {
        let t = TempVault::new();
        let mut v = t.create();
        v.set_settings(Settings {
            plaintext_cache_secs: 10,
            ..Settings::default()
        })
        .unwrap();
        let id = v.add_account("a", "", b"pw").unwrap();

        assert_eq!(password_of(&mut v, &id, 1_000).unwrap(), b"pw");
        assert_eq!(v.decryption_count(), 1);
        assert_eq!(password_of(&mut v, &id, 5_000).unwrap(), b"pw");
        assert_eq!(v.decryption_count(), 1, "cache hit");
    }

    #[test]
    fn each_press_restarts_the_window_and_expiry_decrypts_again() {
        let t = TempVault::new();
        let mut v = t.create();
        v.set_settings(Settings {
            plaintext_cache_secs: 10,
            ..Settings::default()
        })
        .unwrap();
        let id = v.add_account("a", "", b"pw").unwrap();

        password_of(&mut v, &id, 0).unwrap();
        assert_eq!(v.cache_deadline(), Some(10_000));
        password_of(&mut v, &id, 9_000).unwrap();
        assert_eq!(v.cache_deadline(), Some(19_000), "press extended it");
        assert_eq!(v.decryption_count(), 1);
        password_of(&mut v, &id, 19_000).unwrap();
        assert_eq!(v.decryption_count(), 2, "expired exactly at the deadline");
    }

    #[test]
    fn purge_wipes_only_after_the_deadline() {
        let t = TempVault::new();
        let mut v = t.create();
        v.set_settings(Settings {
            plaintext_cache_secs: 10,
            ..Settings::default()
        })
        .unwrap();
        let id = v.add_account("a", "", b"pw").unwrap();
        password_of(&mut v, &id, 0).unwrap();
        assert!(v.purge_cache(9_999));
        assert!(!v.purge_cache(10_000));
        assert_eq!(v.cache_deadline(), None);
    }

    #[test]
    fn zero_ttl_decrypts_every_press_and_caches_nothing() {
        let t = TempVault::new();
        let mut v = t.create();
        v.set_settings(Settings {
            plaintext_cache_secs: 0,
            ..Settings::default()
        })
        .unwrap();
        let id = v.add_account("a", "", b"pw").unwrap();
        password_of(&mut v, &id, 0).unwrap();
        password_of(&mut v, &id, 0).unwrap();
        assert_eq!(v.decryption_count(), 2);
        assert_eq!(v.cache_deadline(), None);
    }

    #[test]
    fn cache_holds_one_account_only() {
        let t = TempVault::new();
        let mut v = t.create();
        v.set_settings(Settings {
            plaintext_cache_secs: 10,
            ..Settings::default()
        })
        .unwrap();
        let a = v.add_account("a", "", b"pw-a").unwrap();
        let b = v.add_account("b", "", b"pw-b").unwrap();
        assert_eq!(password_of(&mut v, &a, 0).unwrap(), b"pw-a");
        assert_eq!(password_of(&mut v, &b, 1).unwrap(), b"pw-b");
        assert_eq!(password_of(&mut v, &a, 2).unwrap(), b"pw-a");
        assert_eq!(v.decryption_count(), 3, "switching account evicts");
    }

    #[test]
    fn editing_a_password_invalidates_the_cache() {
        let t = TempVault::new();
        let mut v = t.create();
        v.set_settings(Settings {
            plaintext_cache_secs: 60,
            ..Settings::default()
        })
        .unwrap();
        let id = v.add_account("a", "u", b"old").unwrap();
        assert_eq!(password_of(&mut v, &id, 0).unwrap(), b"old");
        v.update_account(&id, "a", "u", Some(b"new")).unwrap();
        assert_eq!(password_of(&mut v, &id, 1).unwrap(), b"new");
    }

    #[test]
    fn deleting_invalidates_the_cache() {
        let t = TempVault::new();
        let mut v = t.create();
        v.set_settings(Settings {
            plaintext_cache_secs: 60,
            ..Settings::default()
        })
        .unwrap();
        let id = v.add_account("a", "", b"pw").unwrap();
        password_of(&mut v, &id, 0).unwrap();
        v.delete_account(&id).unwrap();
        assert!(matches!(password_of(&mut v, &id, 1), Err(Error::NotFound)));
    }

    #[test]
    fn update_without_password_keeps_it_and_reorders() {
        let t = TempVault::new();
        let mut v = t.create();
        let a = v.add_account("aaa", "", b"pw-a").unwrap();
        v.add_account("mmm", "", b"pw-m").unwrap();
        v.update_account(&a, "zzz", "new-user", None).unwrap();
        assert_eq!(v.accounts()[0].name.as_str(), "mmm");
        assert_eq!(v.accounts()[1].name.as_str(), "zzz");
        assert_eq!(password_of(&mut v, &a, 0).unwrap(), b"pw-a");
    }

    #[test]
    fn input_validation() {
        let t = TempVault::new();
        let mut v = t.create();
        assert!(matches!(
            v.add_account("   ", "", b"pw"),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            v.add_account("a", "", b""),
            Err(Error::Invalid(_))
        ));
        let id = v.add_account("a", "", b"pw").unwrap();
        assert!(matches!(
            v.update_account(&id, "", "", None),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            v.update_account(&id, "a", "", Some(b"")),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            v.update_account(&[0; 16], "a", "", None),
            Err(Error::NotFound)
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

        // A forged blob must not be able to turn auto-lock off.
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
        };
        v.set_ui_prefs(prefs).unwrap();
        drop(v);

        let v = Vault::open(&t.path).unwrap();
        assert!(v.is_locked());
        assert_eq!(v.ui_prefs(), prefs);
    }

    #[test]
    fn ui_prefs_cannot_be_changed_while_locked() {
        let t = TempVault::new();
        let mut v = t.create();
        v.lock();
        let prefs = UiPrefs {
            theme: ThemeChoice::Dark,
            close_action: CloseAction::Tray,
        };
        assert!(matches!(v.set_ui_prefs(prefs), Err(Error::Locked)));
        assert_eq!(v.ui_prefs(), UiPrefs::default());
    }

    #[test]
    fn vault_from_before_ui_prefs_existed_opens_with_defaults() {
        let t = TempVault::new();
        let mut v = t.create();
        let id = v.add_account("a", "", b"pw").unwrap();
        v.set_ui_prefs(UiPrefs {
            theme: ThemeChoice::Dark,
            close_action: CloseAction::Quit,
        })
        .unwrap();
        drop(v);
        t.raw()
            .execute("DELETE FROM meta WHERE key = 'ui_prefs'", [])
            .unwrap();

        let mut v = Vault::open(&t.path).unwrap();
        assert_eq!(v.ui_prefs(), UiPrefs::default());
        v.unlock(MASTER).unwrap();
        assert_eq!(password_of(&mut v, &id, 0).unwrap(), b"pw");
    }

    #[test]
    fn invalid_stored_ui_prefs_fall_back_to_defaults() {
        let t = TempVault::new();
        drop(t.create());
        t.raw()
            .execute(
                "INSERT INTO meta (key, value) VALUES ('ui_prefs', x'FFFF')",
                [],
            )
            .unwrap();
        assert_eq!(Vault::open(&t.path).unwrap().ui_prefs(), UiPrefs::default());
    }

    #[test]
    fn changing_ui_prefs_leaves_the_plaintext_cache_alone() {
        let t = TempVault::new();
        let mut v = t.create();
        v.set_settings(Settings {
            plaintext_cache_secs: 10,
            ..Settings::default()
        })
        .unwrap();
        let id = v.add_account("a", "", b"pw").unwrap();
        password_of(&mut v, &id, 0).unwrap();
        v.set_ui_prefs(UiPrefs {
            theme: ThemeChoice::Dark,
            ..UiPrefs::default()
        })
        .unwrap();
        password_of(&mut v, &id, 1).unwrap();
        assert_eq!(v.decryption_count(), 1);
    }

    #[test]
    fn changing_master_keeps_data_and_retires_the_old_password() {
        let t = TempVault::new();
        let mut v = t.create();
        let id = v.add_account("a", "", b"pw").unwrap();
        assert!(matches!(
            v.change_master(b"wrong-current-password", b"new-master-password"),
            Err(Error::WrongPassword)
        ));
        assert!(matches!(
            v.change_master(MASTER, b"short"),
            Err(Error::Invalid(_))
        ));
        v.change_master(MASTER, b"new-master-password").unwrap();
        assert_eq!(password_of(&mut v, &id, 0).unwrap(), b"pw");
        drop(v);

        let mut v = Vault::open(&t.path).unwrap();
        assert!(matches!(v.unlock(MASTER), Err(Error::WrongPassword)));
        v.unlock(b"new-master-password").unwrap();
        assert_eq!(password_of(&mut v, &id, 0).unwrap(), b"pw");
    }
}
