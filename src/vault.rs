//! Constant-size Honey Encryption vault and unlocked session state.
//!
//! File layout (`VAULT_FILE_BYTES = 8,256` bytes):
//! - `0..8`:   Magic `b"LKHV0001"`
//! - `8..12`:  Format version (`1u32`, little-endian)
//! - `12..24`: Argon2id parameters (`m_kib`, `t`, `p` as little-endian `u32`)
//! - `24..40`: Argon2id salt (16 bytes)
//! - `40..64`: XChaCha20 nonce (24 bytes)
//! - `64..8256`: Unauthenticated XChaCha20 ciphertext of the 8,192-byte
//!   Vault-Level DTE seed ([`crate::dte::vault::VAULT_SEED_BYTES`]).
//!
//! Every unlock attempt derives a 256-bit key with Argon2id, decrypts the
//! 8,192-byte payload without authentication, and decodes it through the total
//! Vault-Level DTE. A wrong master password yields a plausible decoy vault
//! indistinguishable in structure from a real one.

use crate::crypto::{self, KdfParams, NONCE_LEN, SALT_LEN};
use crate::dte::tables::OsRng;
use crate::dte::vault::{self as dte_vault, VAULT_SEED_BYTES};
use crate::dte::{MAX_SLOTS, PlainEntry, PlainVault, validate_field};
use crate::observe::{self, AccountRef, Blob, Event};
use crate::settings::{Settings, UiPrefs};
use crate::{Error, Result, SecretBuf};
use std::ffi::OsString;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use zeroize::{Zeroize, Zeroizing};

const MAGIC: &[u8; 8] = b"LKHV0001";
const FORMAT_VERSION: u32 = 1;
const HEADER_BYTES: usize = 64;
const MIN_MASTER_CHARS: usize = 8;

/// Exact on-disk byte size of every Honey Vault file, regardless of entry count.
pub const VAULT_FILE_BYTES: usize = HEADER_BYTES + VAULT_SEED_BYTES;

pub type AccountId = [u8; 16];

/// Account metadata, decrypted while unlocked. Deliberately has no password
/// field: the only way to reach a password is [`Vault::with_password`].
#[derive(Clone)]
pub struct Account {
    pub id: AccountId,
    pub name: Zeroizing<String>,
    pub username: Zeroizing<String>,
}

#[derive(Clone, Copy)]
struct VaultHeader {
    kdf: KdfParams,
    salt: [u8; SALT_LEN],
    nonce: [u8; NONCE_LEN],
}

impl VaultHeader {
    fn encode(&self) -> [u8; HEADER_BYTES] {
        let mut out = [0u8; HEADER_BYTES];
        out[0..8].copy_from_slice(MAGIC);
        out[8..12].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
        out[12..16].copy_from_slice(&self.kdf.m_kib.to_le_bytes());
        out[16..20].copy_from_slice(&self.kdf.t.to_le_bytes());
        out[20..24].copy_from_slice(&self.kdf.p.to_le_bytes());
        out[24..40].copy_from_slice(&self.salt);
        out[40..64].copy_from_slice(&self.nonce);
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < HEADER_BYTES {
            return Err(Error::UnsupportedFormat);
        }
        if &bytes[0..8] != MAGIC {
            return Err(Error::UnsupportedFormat);
        }
        let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        if version != FORMAT_VERSION {
            return Err(Error::UnsupportedFormat);
        }
        let kdf = KdfParams {
            m_kib: u32::from_le_bytes(bytes[12..16].try_into().unwrap()),
            t: u32::from_le_bytes(bytes[16..20].try_into().unwrap()),
            p: u32::from_le_bytes(bytes[20..24].try_into().unwrap()),
        }
        .validate()?;
        let salt: [u8; SALT_LEN] = bytes[24..40].try_into().unwrap();
        let nonce: [u8; NONCE_LEN] = bytes[40..64].try_into().unwrap();
        Ok(Self { kdf, salt, nonce })
    }
}

/// Everything needed to derive the vault key on a worker thread.
#[derive(Clone)]
pub struct UnlockRequest {
    salt: [u8; SALT_LEN],
    kdf: KdfParams,
}

impl UnlockRequest {
    /// Runs Argon2id to derive the 256-bit XChaCha20 key.
    ///
    /// Under Honey Encryption, any master password yields a valid key; there
    /// is no password-verification oracle.
    pub fn derive(&self, master: &[u8]) -> Result<VaultKey> {
        let key = derive_key(master, &self.salt, self.kdf)?;
        Ok(VaultKey(key))
    }
}

/// A derived vault key, passed from [`UnlockRequest::derive`] to
/// [`Vault::finish_unlock`].
pub struct VaultKey(SecretBuf);

/// At most one plaintext password at a time, wiped when it expires or is replaced.
struct PlaintextCache {
    id: AccountId,
    plaintext: SecretBuf,
    expires_ms: u64,
}

struct Unlocked {
    key: SecretBuf,
    /// Display-sorted accounts shown in the UI.
    accounts: Vec<Account>,
    /// Maps each DTE slot index (`0..entries.len()`) to its session [`AccountId`].
    slot_ids: Vec<AccountId>,
    settings: Settings,
    cache: Option<PlaintextCache>,
    decryptions: u64,
}

pub struct Vault {
    path: PathBuf,
    header: VaultHeader,
    ciphertext: Box<[u8; VAULT_SEED_BYTES]>,
    ui_prefs: UiPrefs,
    unlocked: Option<Unlocked>,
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

fn wipe_cache(state: &mut Unlocked, reason: &'static str) {
    if state.cache.take().is_some() {
        observe::emit(|| Event::CacheWiped { reason });
    }
}

fn zeroize_plain_vault(vault: &mut PlainVault) {
    for entry in &mut vault.entries {
        entry.domain.zeroize();
        entry.username.zeroize();
        entry.password.zeroize();
    }
    vault.entries.clear();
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

fn validate_password_bytes(password: &[u8]) -> Result<&str> {
    if password.is_empty() {
        return Err(Error::Invalid("Enter a password."));
    }
    let s = std::str::from_utf8(password)
        .map_err(|_| Error::Invalid("Field must contain only printable ASCII."))?;
    validate_field(s)?;
    Ok(s)
}

fn sort_accounts(accounts: &mut [Account]) {
    accounts.sort_by_cached_key(|a| (a.name.to_lowercase(), a.username.to_lowercase()));
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os: OsString = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn prefs_path(path: &Path) -> PathBuf {
    append_suffix(path, ".prefs")
}

fn write_vault_atomic(
    path: &Path,
    header: &VaultHeader,
    ciphertext: &[u8; VAULT_SEED_BYTES],
    operation: &'static str,
    account: Option<&AccountId>,
) -> Result<()> {
    let mut buf = vec![0u8; VAULT_FILE_BYTES];
    buf[..HEADER_BYTES].copy_from_slice(&header.encode());
    buf[HEADER_BYTES..].copy_from_slice(ciphertext);

    let tmp = append_suffix(path, ".tmp");
    let mut file = File::create(&tmp)?;
    file.write_all(&buf)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)?;

    observe::emit(|| Event::VaultWrite {
        operation,
        target: "vault",
        account: account.map(account_ref),
        bytes: VAULT_FILE_BYTES,
    });
    Ok(())
}

fn encrypt_plain_vault(
    key: &SecretBuf,
    plain: &PlainVault,
    field: &'static str,
    account: Option<&AccountId>,
) -> Result<([u8; NONCE_LEN], Box<[u8; VAULT_SEED_BYTES]>)> {
    let started = Instant::now();
    let mut rng = OsRng;
    let mut raw_seed = dte_vault::encode(plain, &mut rng)?;
    let mut seed_buf = SecretBuf::from_slice(&raw_seed);
    raw_seed.zeroize();

    let nonce: [u8; NONCE_LEN] = crypto::random_bytes()?;
    crypto::xchacha20_xor(key, &nonce, seed_buf.as_mut_slice())?;

    let mut ciphertext = Box::new([0u8; VAULT_SEED_BYTES]);
    ciphertext.copy_from_slice(seed_buf.as_slice());

    observe::emit(|| Event::Encrypted {
        field,
        account: account.map(account_ref),
        ciphertext: Blob::of_stored(&*ciphertext),
        took: started.elapsed(),
    });
    Ok((nonce, ciphertext))
}

fn decrypt_plain_vault(
    key: &SecretBuf,
    nonce: &[u8; NONCE_LEN],
    ciphertext: &[u8; VAULT_SEED_BYTES],
    field: &'static str,
    account: Option<&AccountId>,
) -> Result<PlainVault> {
    let started = Instant::now();
    let mut seed_buf = SecretBuf::from_slice(ciphertext);
    crypto::xchacha20_xor(key, nonce, seed_buf.as_mut_slice())?;
    let seed_arr: &[u8; VAULT_SEED_BYTES] = seed_buf
        .as_slice()
        .try_into()
        .expect("vault seed buffer has fixed size");
    let plain = dte_vault::decode(seed_arr);
    observe::emit(|| Event::Decrypted {
        field,
        account: account.map(account_ref),
        ciphertext: Blob::of_stored(ciphertext),
        took: started.elapsed(),
    });
    Ok(plain)
}

impl Vault {
    pub fn exists(path: &Path) -> bool {
        path.is_file()
    }

    /// Creates a new constant-size Honey Vault and leaves it unlocked.
    pub fn create(path: &Path, master: &[u8]) -> Result<Self> {
        Self::create_with_kdf(path, master, KdfParams::DEFAULT)
    }

    /// As [`Vault::create`] with explicit KDF costs, so tests can run quickly.
    pub fn create_with_kdf(path: &Path, master: &[u8], kdf: KdfParams) -> Result<Self> {
        check_master(master)?;
        kdf.validate()?;
        if path.exists() {
            return Err(Error::AlreadyExists);
        }
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir)?;
        }

        let salt: [u8; SALT_LEN] = crypto::random_bytes()?;
        let key = derive_key(master, &salt, kdf)?;
        let empty = PlainVault::default();
        let (nonce, ciphertext) = encrypt_plain_vault(&key, &empty, "vault", None)?;
        let header = VaultHeader { kdf, salt, nonce };

        write_vault_atomic(path, &header, &ciphertext, "CREATE", None)?;

        let mut vault = Self {
            path: path.to_path_buf(),
            header,
            ciphertext,
            ui_prefs: UiPrefs::default(),
            unlocked: None,
        };
        observe::emit(|| Event::VaultCreated);
        vault.finish_unlock(VaultKey(key))?;
        Ok(vault)
    }

    /// Opens an existing constant-size Honey Vault, locked.
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Err(Error::NotFound);
        }
        let bytes = std::fs::read(path)?;
        if bytes.len() != VAULT_FILE_BYTES {
            return Err(Error::UnsupportedFormat);
        }
        let header = VaultHeader::decode(&bytes[..HEADER_BYTES])?;
        let mut ciphertext = Box::new([0u8; VAULT_SEED_BYTES]);
        ciphertext.copy_from_slice(&bytes[HEADER_BYTES..]);

        observe::emit(|| Event::VaultRead {
            target: "vault",
            account: None,
            value: Some(Blob::of_stored(&*ciphertext)),
        });

        let ui_prefs = std::fs::read(prefs_path(path))
            .ok()
            .and_then(|b| UiPrefs::decode(&b))
            .unwrap_or_default();

        observe::emit(|| Event::VaultOpened { prefs: ui_prefs });
        Ok(Self {
            path: path.to_path_buf(),
            header,
            ciphertext,
            ui_prefs,
            unlocked: None,
        })
    }

    pub fn is_locked(&self) -> bool {
        self.unlocked.is_none()
    }

    pub fn unlock_request(&self) -> UnlockRequest {
        UnlockRequest {
            salt: self.header.salt,
            kdf: self.header.kdf,
        }
    }

    /// Unlocks on the calling thread. The UI splits this into
    /// [`UnlockRequest::derive`] on a worker and [`Vault::finish_unlock`].
    pub fn unlock(&mut self, master: &[u8]) -> Result<()> {
        let key = self.unlock_request().derive(master)?;
        self.finish_unlock(key)
    }

    /// Decrypts the constant-size payload with `key` and decodes it into
    /// `0..=32` accounts. Never fails on a wrong master password.
    pub fn finish_unlock(&mut self, key: VaultKey) -> Result<()> {
        let key = key.0;
        let mut plain = decrypt_plain_vault(
            &key,
            &self.header.nonce,
            &self.ciphertext,
            "vault",
            None,
        )?;

        let mut accounts = Vec::with_capacity(plain.entries.len());
        let mut slot_ids = Vec::with_capacity(plain.entries.len());
        for entry in &plain.entries {
            let id: AccountId = crypto::random_bytes()?;
            slot_ids.push(id);
            accounts.push(Account {
                id,
                name: Zeroizing::new(entry.domain.clone()),
                username: Zeroizing::new(entry.username.clone()),
            });
        }
        zeroize_plain_vault(&mut plain);
        sort_accounts(&mut accounts);

        observe::emit(|| Event::Unlocked {
            accounts: accounts.len(),
        });
        self.unlocked = Some(Unlocked {
            key,
            accounts,
            slot_ids,
            settings: Settings::default(),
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
        if username.is_empty() {
            return Err(Error::Invalid("Enter a username."));
        }
        validate_field(name)?;
        validate_field(username)?;
        let password_str = validate_password_bytes(password)?;

        if self.state()?.slot_ids.len() >= MAX_SLOTS {
            return Err(Error::Invalid("Vault is full (maximum 32 accounts)."));
        }

        let id: AccountId = crypto::random_bytes()?;
        let mut plain = decrypt_plain_vault(
            &self.state()?.key,
            &self.header.nonce,
            &self.ciphertext,
            "vault",
            Some(&id),
        )?;
        plain.entries.push(PlainEntry {
            domain: name.to_owned(),
            username: username.to_owned(),
            password: password_str.to_owned(),
        });

        let enc_res = encrypt_plain_vault(&self.state()?.key, &plain, "vault", Some(&id));
        zeroize_plain_vault(&mut plain);
        let (nonce, ciphertext) = enc_res?;

        let new_header = VaultHeader {
            nonce,
            ..self.header
        };
        write_vault_atomic(&self.path, &new_header, &ciphertext, "INSERT", Some(&id))?;

        self.header = new_header;
        self.ciphertext = ciphertext;
        let state = self.state_mut()?;
        state.slot_ids.push(id);
        state.accounts.push(Account {
            id,
            name: Zeroizing::new(name.to_owned()),
            username: Zeroizing::new(username.to_owned()),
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
        if username.is_empty() {
            return Err(Error::Invalid("Enter a username."));
        }
        validate_field(name)?;
        validate_field(username)?;
        let new_pw_str = new_password.map(validate_password_bytes).transpose()?;

        let slot_idx = self
            .state()?
            .slot_ids
            .iter()
            .position(|x| x == id)
            .ok_or(Error::NotFound)?;

        let mut plain = decrypt_plain_vault(
            &self.state()?.key,
            &self.header.nonce,
            &self.ciphertext,
            "vault",
            Some(id),
        )?;
        let entry = plain.entries.get_mut(slot_idx).ok_or(Error::NotFound)?;
        entry.domain = name.to_owned();
        entry.username = username.to_owned();
        if let Some(pw) = new_pw_str {
            entry.password.zeroize();
            entry.password = pw.to_owned();
        }

        let enc_res = encrypt_plain_vault(&self.state()?.key, &plain, "vault", Some(id));
        zeroize_plain_vault(&mut plain);
        let (nonce, ciphertext) = enc_res?;

        let new_header = VaultHeader {
            nonce,
            ..self.header
        };
        write_vault_atomic(&self.path, &new_header, &ciphertext, "UPDATE", Some(id))?;

        self.header = new_header;
        self.ciphertext = ciphertext;
        let state = self.state_mut()?;
        wipe_cache(state, "account edited");
        if let Some(account) = state.accounts.iter_mut().find(|a| &a.id == id) {
            account.name = Zeroizing::new(name.to_owned());
            account.username = Zeroizing::new(username.to_owned());
        }
        sort_accounts(&mut state.accounts);
        Ok(())
    }

    pub fn delete_account(&mut self, id: &AccountId) -> Result<()> {
        let slot_idx = self
            .state()?
            .slot_ids
            .iter()
            .position(|x| x == id)
            .ok_or(Error::NotFound)?;

        let mut plain = decrypt_plain_vault(
            &self.state()?.key,
            &self.header.nonce,
            &self.ciphertext,
            "vault",
            Some(id),
        )?;
        plain.entries.remove(slot_idx);

        let enc_res = encrypt_plain_vault(&self.state()?.key, &plain, "vault", Some(id));
        zeroize_plain_vault(&mut plain);
        let (nonce, ciphertext) = enc_res?;

        let new_header = VaultHeader {
            nonce,
            ..self.header
        };
        write_vault_atomic(&self.path, &new_header, &ciphertext, "DELETE", Some(id))?;

        self.header = new_header;
        self.ciphertext = ciphertext;
        let state = self.state_mut()?;
        wipe_cache(state, "account deleted");
        state.slot_ids.remove(slot_idx);
        state.accounts.retain(|a| &a.id != id);
        Ok(())
    }

    /// Hands the plaintext password to `use_password`, decrypting the constant-size
    /// vault payload unless a recent press within the cache window already did.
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

        let slot_idx = self
            .state()?
            .slot_ids
            .iter()
            .position(|x| x == id)
            .ok_or(Error::NotFound)?;

        observe::emit(|| Event::VaultRead {
            target: "vault.seed",
            account: Some(account_ref(id)),
            value: Some(Blob::of_stored(&*self.ciphertext)),
        });

        let mut plain = decrypt_plain_vault(
            &self.state()?.key,
            &self.header.nonce,
            &self.ciphertext,
            "password",
            Some(id),
        )?;
        let plaintext = SecretBuf::from_slice(
            plain
                .entries
                .get(slot_idx)
                .ok_or(Error::NotFound)?
                .password
                .as_bytes(),
        );
        zeroize_plain_vault(&mut plain);

        let state = self.state_mut()?;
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

    /// Saves UI preferences in a separate sidecar file so the constant-size
    /// vault file is never modified or expanded with metadata.
    pub fn set_ui_prefs(&mut self, prefs: UiPrefs) -> Result<()> {
        self.state()?;
        let sidecar = prefs_path(&self.path);
        let tmp = append_suffix(&sidecar, ".tmp");
        let mut file = File::create(&tmp)?;
        file.write_all(&prefs.encode())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, &sidecar)?;

        self.ui_prefs = prefs;
        observe::emit(|| Event::PrefsChanged { prefs });
        Ok(())
    }

    pub fn settings(&self) -> Result<Settings> {
        Ok(self.state()?.settings)
    }

    /// Updates in-memory session settings without writing metadata to the
    /// constant-size vault file.
    pub fn set_settings(&mut self, settings: Settings) -> Result<()> {
        let state = self.state_mut()?;
        state.settings = settings;
        // The cached plaintext was admitted under the old TTL.
        wipe_cache(state, "settings changed");
        observe::emit(|| Event::SettingsChanged { settings });
        Ok(())
    }

    /// Re-encrypts the currently unlocked vault under a new master password,
    /// generating a fresh salt and nonce and atomically overwriting the file.
    ///
    /// Under Honey Encryption there is no password verification oracle, so
    /// `_current` is not checked against stored ciphertext; callers must guard
    /// this operation with an explicit overwrite confirmation.
    pub fn change_master(&mut self, _current: &[u8], new: &[u8]) -> Result<()> {
        self.state()?;
        check_master(new)?;

        let mut plain = decrypt_plain_vault(
            &self.state()?.key,
            &self.header.nonce,
            &self.ciphertext,
            "vault",
            None,
        )?;

        let kdf = self.header.kdf;
        let salt: [u8; SALT_LEN] = crypto::random_bytes()?;
        let new_key = derive_key(new, &salt, kdf)?;
        let enc_res = encrypt_plain_vault(&new_key, &plain, "vault", None);
        zeroize_plain_vault(&mut plain);
        let (nonce, ciphertext) = enc_res?;

        let new_header = VaultHeader { kdf, salt, nonce };
        write_vault_atomic(&self.path, &new_header, &ciphertext, "REKEY", None)?;

        self.header = new_header;
        self.ciphertext = ciphertext;
        self.state_mut()?.key = new_key;
        observe::emit(|| Event::MasterPasswordChanged);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{CloseAction, ThemeChoice};
    use std::sync::atomic::{AtomicU64, Ordering};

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
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("latchkey-honey-test-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("vault.lkhv");
            Self { dir, path }
        }

        fn create(&self) -> Vault {
            Vault::create_with_kdf(&self.path, MASTER, FAST).unwrap()
        }
    }

    impl Drop for TempVault {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn password_of(v: &mut Vault, id: &AccountId, now_ms: u64) -> Result<Vec<u8>> {
        v.with_password(id, now_ms, |p| p.to_vec())
    }

    #[test]
    fn vault_file_size_is_constant_from_empty_to_full() {
        let tmp = TempVault::new();
        let mut v = tmp.create();
        assert_eq!(
            std::fs::metadata(&tmp.path).unwrap().len(),
            VAULT_FILE_BYTES as u64
        );
        assert_eq!(VAULT_FILE_BYTES, 8256);

        for i in 0..MAX_SLOTS {
            v.add_account(
                &format!("site-{i}.example.com"),
                &format!("user{i}@example.com"),
                format!("P@ssword_{i:02}!").as_bytes(),
            )
            .unwrap();
            assert_eq!(
                std::fs::metadata(&tmp.path).unwrap().len(),
                VAULT_FILE_BYTES as u64
            );
        }

        // Capacity limit enforced at MAX_SLOTS (32).
        assert!(matches!(
            v.add_account("overflow.com", "user", b"password123"),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn real_and_decoy_unlocks_both_succeed_and_real_data_survives() {
        let tmp = TempVault::new();
        let mut v = tmp.create();
        v.add_account("github.com", "alice@example.com", b"RealSecret123!")
            .unwrap();
        v.add_account("bank.example", "alice@example.com", b"BankPass9876$")
            .unwrap();
        v.lock();
        assert!(v.is_locked());
        assert!(v.accounts().is_empty());

        // Wrong password unlocks cleanly to a valid decoy vault.
        v.unlock(b"wrong master password").unwrap();
        assert!(!v.is_locked());
        assert!(v.accounts().len() <= MAX_SLOTS);
        for acc in v.accounts() {
            assert!(validate_field(acc.name.as_str()).is_ok());
            assert!(validate_field(acc.username.as_str()).is_ok());
        }
        // Decoy passwords can also be read via with_password without error.
        if let Some(first_id) = v.accounts().first().map(|a| a.id) {
            let decoy_pw = password_of(&mut v, &first_id, 0).unwrap();
            assert!(!decoy_pw.is_empty());
        }

        // Locking and unlocking with the real master password restores the real vault.
        v.lock();
        drop(v);
        let mut reopened = Vault::open(&tmp.path).unwrap();
        reopened.unlock(MASTER).unwrap();
        assert_eq!(reopened.accounts().len(), 2);
        assert_eq!(reopened.accounts()[0].name.as_str(), "bank.example");
        assert_eq!(reopened.accounts()[1].name.as_str(), "github.com");

        let bank_id = reopened.accounts()[0].id;
        let gh_id = reopened.accounts()[1].id;
        assert_eq!(
            password_of(&mut reopened, &bank_id, 0).unwrap(),
            b"BankPass9876$"
        );
        assert_eq!(
            password_of(&mut reopened, &gh_id, 0).unwrap(),
            b"RealSecret123!"
        );
    }

    #[test]
    fn crud_operations_and_cache_debounce() {
        let tmp = TempVault::new();
        let mut v = tmp.create();
        v.set_settings(Settings {
            plaintext_cache_secs: 10,
            ..Settings::default()
        })
        .unwrap();

        let id = v
            .add_account("github.com", "octo", b"initial-pw")
            .unwrap();
        assert_eq!(password_of(&mut v, &id, 1000).unwrap(), b"initial-pw");
        assert_eq!(v.decryption_count(), 1);
        assert_eq!(v.cache_deadline(), Some(11_000));

        // Cache hit within window restarts deadline without another decryption.
        assert_eq!(password_of(&mut v, &id, 5000).unwrap(), b"initial-pw");
        assert_eq!(v.decryption_count(), 1);
        assert_eq!(v.cache_deadline(), Some(15_000));

        // Expired cache triggers a new decryption.
        assert!(!v.purge_cache(15_000));
        assert_eq!(v.cache_deadline(), None);
        assert_eq!(password_of(&mut v, &id, 15_000).unwrap(), b"initial-pw");
        assert_eq!(v.decryption_count(), 2);

        // Update username only preserves password and wipes cache.
        v.update_account(&id, "github.com", "octocat", None)
            .unwrap();
        assert_eq!(v.cache_deadline(), None);
        assert_eq!(v.account(&id).unwrap().username.as_str(), "octocat");
        assert_eq!(password_of(&mut v, &id, 20_000).unwrap(), b"initial-pw");

        // Update password replaces stored password.
        v.update_account(&id, "github.com", "octocat", Some(b"rotated-pw"))
            .unwrap();
        assert_eq!(password_of(&mut v, &id, 21_000).unwrap(), b"rotated-pw");

        // Delete removes account and wipes cache.
        v.delete_account(&id).unwrap();
        assert!(v.accounts().is_empty());
        assert_eq!(v.cache_deadline(), None);
        assert!(matches!(password_of(&mut v, &id, 22_000), Err(Error::NotFound)));
    }

    #[test]
    fn change_master_rekeys_and_preserves_constant_size() {
        let tmp = TempVault::new();
        let mut v = tmp.create();
        let id = v.add_account("example.org", "bob", b"bob-secret").unwrap();

        let new_master = b"brand new master passphrase";
        v.change_master(MASTER, new_master).unwrap();
        assert_eq!(
            std::fs::metadata(&tmp.path).unwrap().len(),
            VAULT_FILE_BYTES as u64
        );
        assert_eq!(password_of(&mut v, &id, 0).unwrap(), b"bob-secret");
        drop(v);

        let mut reopened = Vault::open(&tmp.path).unwrap();
        reopened.unlock(new_master).unwrap();
        assert_eq!(reopened.accounts().len(), 1);
        let id2 = reopened.accounts()[0].id;
        assert_eq!(password_of(&mut reopened, &id2, 0).unwrap(), b"bob-secret");
    }

    #[test]
    fn rejects_invalid_fields_and_corrupt_header() {
        let tmp = TempVault::new();
        let mut v = tmp.create();

        assert!(matches!(
            v.add_account("", "user", b"pass"),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            v.add_account("site", "", b"pass"),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            v.add_account("site", "user", b""),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            v.add_account("site", "user", "non-ascii-\u{00e9}".as_bytes()),
            Err(Error::Invalid(_))
        ));
        let too_long = "a".repeat(65);
        assert!(matches!(
            v.add_account(&too_long, "user", b"pass"),
            Err(Error::Invalid(_))
        ));
        drop(v);

        // Corrupt magic
        let mut raw = std::fs::read(&tmp.path).unwrap();
        raw[0] ^= 0xFF;
        std::fs::write(&tmp.path, &raw).unwrap();
        assert!(matches!(Vault::open(&tmp.path), Err(Error::UnsupportedFormat)));

        // Truncated file
        std::fs::write(&tmp.path, &raw[..100]).unwrap();
        assert!(matches!(Vault::open(&tmp.path), Err(Error::UnsupportedFormat)));
    }

    #[test]
    fn ui_prefs_sidecar_does_not_alter_vault_file_size() {
        let tmp = TempVault::new();
        let mut v = tmp.create();
        let before = std::fs::read(&tmp.path).unwrap();
        let prefs = UiPrefs {
            theme: ThemeChoice::Dark,
            close_action: CloseAction::Quit,
        };
        v.set_ui_prefs(prefs).unwrap();
        assert_eq!(std::fs::read(&tmp.path).unwrap(), before);
        drop(v);

        let reopened = Vault::open(&tmp.path).unwrap();
        assert_eq!(reopened.ui_prefs(), prefs);
    }
}
