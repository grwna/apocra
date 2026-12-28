//! Several people's vaults under one data directory.
//!
//! ```text
//! <root>/last-profile                  id of the last profile unlocked
//! <root>/profiles/<id>/name            display name, not encrypted
//! <root>/profiles/<id>/vault.db        an ordinary vault
//! <root>/removed/<id>-<stamp>/         moved aside, never erased
//! <root>/deleting/<id>/                being erased, finished at the next start
//! ```
//!
//! The name sits outside the vault so that a profile can be listed before
//! unlocking, and when its vault is invalid. Folders are named by random ids, so
//! no path is ever built from text someone typed.
//!
//! Every change is ordered so that dying part way through loses nothing: a
//! folder counts as a profile only once it holds a `vault.db`, and each move is
//! one rename. Links and junctions are never followed below the root.

use crate::crypto::{self, KdfParams};
use crate::observe::{self, Event, ProfileRef};
use crate::query::normalise;
use crate::vault::{self, Vault};
use crate::{Error, Result};
use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

pub const MAX_PROFILE_NAME_CHARS: usize = 32;
/// Enough for 32 characters and a line break. A longer file is not a name.
const MAX_NAME_FILE_BYTES: usize = 256;
const UNNAMED: &str = "Unnamed";
const ADOPTED_NAME: &str = "Default";

const PROFILES_DIR: &str = "profiles";
const REMOVED_DIR: &str = "removed";
const DELETING_DIR: &str = "deleting";
const LAST_FILE: &str = "last-profile";
const NAME_FILE: &str = "name";
const VAULT_FILE: &str = "vault.db";

/// A profile's folder name: 16 lowercase hex characters, and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProfileId([u8; 8]);

impl ProfileId {
    fn random() -> Result<Self> {
        Ok(Self(crypto::random_bytes()?))
    }

    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.as_bytes();
        if hex.len() != 16 || !hex.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return None;
        }
        let mut id = [0u8; 8];
        for (i, byte) in id.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
        }
        Some(Self(id))
    }

    fn log_ref(&self) -> ProfileRef {
        ProfileRef::new(&self.0)
    }
}

impl fmt::Display for ProfileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

#[derive(Clone)]
pub struct Profile {
    pub id: ProfileId,
    pub name: String,
    pub vault: PathBuf,
}

/// How far a permanent deletion got. The profile is gone from the list either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deleted {
    Erased,
    /// Some files could not be erased. [`Profiles::finish_deletes`] tries again.
    FilesRemain,
}

/// Trims and checks a typed profile name.
pub fn validate_name(raw: &str) -> Result<String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(Error::Invalid("Enter a profile name."));
    }
    if name.chars().count() > MAX_PROFILE_NAME_CHARS {
        return Err(Error::Invalid(
            "Profile names must be 32 characters or fewer.",
        ));
    }
    // Line separators, and the byte order mark that reading a name strips.
    let hidden = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{FEFF}');
    if name.chars().any(hidden) {
        return Err(Error::Invalid(
            "Profile names can't contain line breaks or control characters.",
        ));
    }
    Ok(name.to_owned())
}

/// The profiles under one data directory.
#[derive(Clone)]
pub struct Profiles {
    root: PathBuf,
    kdf: KdfParams,
}

impl Profiles {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            kdf: KdfParams::DEFAULT,
        }
    }

    /// New profiles get these KDF costs, so tests can run quickly.
    pub fn with_kdf(mut self, kdf: KdfParams) -> Self {
        self.kdf = kdf;
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Every folder of the expected form that holds a vault, sorted by name.
    pub fn list(&self) -> Result<Vec<Profile>> {
        let Some(dir) = self.existing_area(PROFILES_DIR)? else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let Ok(entry) = entry else { continue };
            let Some(id) = entry.file_name().to_str().and_then(ProfileId::parse) else {
                continue;
            };
            // The entry's own type needs no access to the folder, and is not a link's target.
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let folder = entry.path();
            let vault = folder.join(VAULT_FILE);
            // One we may not read is still someone's: listed, so that opening it
            // reports the error instead of the app offering first-run setup.
            let counts = match std::fs::symlink_metadata(&vault) {
                Ok(meta) => meta.is_file(),
                Err(e) => e.kind() != ErrorKind::NotFound,
            };
            if counts {
                found.push(Profile {
                    id,
                    name: read_name(&folder.join(NAME_FILE)),
                    vault,
                });
            }
        }
        found.sort_by_cached_key(|p| (normalise(&p.name), p.id.to_string()));
        Ok(found)
    }

    /// Creates a profile and returns its vault unlocked. `replacing` is a profile
    /// about to be set aside, whose name may therefore be reused.
    pub fn create(
        &self,
        name: &str,
        master: &[u8],
        replacing: Option<ProfileId>,
    ) -> Result<(Profile, Vault)> {
        let name = self.available_name(name, replacing)?;
        vault::check_master(master)?;
        let (id, folder) = self.new_folder()?;
        let path = folder.join(VAULT_FILE);
        // The name first: until the vault exists the folder isn't listed.
        let made = write_replacing(&folder.join(NAME_FILE), name.as_bytes())
            .and_then(|()| Vault::create_with_kdf(&path, master, self.kdf));
        match made {
            Ok(vault) => {
                observe::emit(|| Event::ProfileCreated {
                    profile: id.log_ref(),
                });
                let profile = Profile {
                    id,
                    name,
                    vault: path,
                };
                Ok((profile, vault))
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(&folder);
                Err(e)
            }
        }
    }

    pub fn rename(&self, id: ProfileId, name: &str) -> Result<String> {
        let folder = self.folder(id)?;
        let name = self.available_name(name, Some(id))?;
        write_replacing(&folder.join(NAME_FILE), name.as_bytes())?;
        observe::emit(|| Event::ProfileRenamed {
            profile: id.log_ref(),
        });
        Ok(name)
    }

    /// Moves the whole folder to `removed`, never overwriting, and returns where
    /// it went. Every connection to its vault must be closed first.
    pub fn remove_aside(&self, id: ProfileId, stamp: &str) -> Result<PathBuf> {
        let folder = self.folder(id)?;
        let area = self.area(REMOVED_DIR)?;
        let to = unused(&area, &format!("{id}-{stamp}"));
        std::fs::rename(folder, &to)?;
        observe::emit(|| Event::ProfileRemoved {
            profile: id.log_ref(),
        });
        Ok(to)
    }

    /// Erases a profile for good. The caller has verified the master password
    /// and closed every connection to its vault.
    ///
    /// The folder leaves the list in one rename and is erased afterwards, so a
    /// failure can never leave half a profile in the list.
    pub fn delete(&self, id: ProfileId) -> Result<Deleted> {
        let folder = self.folder(id)?;
        let area = self.area(DELETING_DIR)?;
        let to = unused(&area, &id.to_string());
        std::fs::rename(folder, &to)?;
        observe::emit(|| Event::ProfileDeleted {
            profile: id.log_ref(),
        });
        match std::fs::remove_dir_all(&to) {
            Ok(()) => Ok(Deleted::Erased),
            Err(_) => Ok(Deleted::FilesRemain),
        }
    }

    /// Finishes deletions that were interrupted. Only touches folders that
    /// [`Self::delete`] could have put there. Call while holding the instance lock.
    pub fn finish_deletes(&self) {
        let Ok(Some(area)) = self.existing_area(DELETING_DIR) else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(area) else {
            return;
        };
        for entry in entries.flatten() {
            let ours = entry
                .file_name()
                .to_str()
                .and_then(|name| name.split('-').next())
                .and_then(ProfileId::parse)
                .is_some();
            if ours && is_real_dir(&entry.path()) && std::fs::remove_dir_all(entry.path()).is_err()
            {
                observe::emit(|| Event::Failed {
                    during: "finishing a profile deletion",
                    error: "file error",
                });
            }
        }
    }

    pub fn last_used(&self) -> Option<ProfileId> {
        let bytes = read_small_file(&self.root.join(LAST_FILE))?;
        ProfileId::parse(std::str::from_utf8(&bytes).ok()?.trim())
    }

    pub fn set_last_used(&self, id: ProfileId) -> Result<()> {
        write_replacing(&self.root.join(LAST_FILE), id.to_string().as_bytes())
    }

    /// The profile to preselect: the last one unlocked, else the first by name.
    pub fn preferred(&self, list: &[Profile]) -> Option<ProfileId> {
        self.last_used()
            .filter(|id| list.iter().any(|p| p.id == *id))
            .or_else(|| list.first().map(|p| p.id))
    }

    /// Turns `<root>/vault.db`, left by a version without profiles, into a
    /// profile named "Default".
    ///
    /// A database and its journal are never moved as two renames: parted from a
    /// hot journal, a database looks healthy and holds half a transaction. So
    /// SQLite settles the journal first, and only then is there one rename. The
    /// caller holds that file's instance lock.
    pub fn adopt_single_vault(&self) -> Result<Option<Profile>> {
        let from = self.root.join(VAULT_FILE);
        match std::fs::symlink_metadata(&from) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => {
                return Err(Error::Invalid(
                    "vault.db is a link, so it was left in place. Open it with --vault.",
                ));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        }

        match settle_journal(&from) {
            // A file that isn't a database still becomes a profile, which then
            // shows the invalid-vault screen.
            Ok(()) | Err(Error::UnsupportedFormat) => {}
            Err(e) => return Err(e),
        }
        if has_live_sidecar(&from) {
            return Err(Error::Invalid(
                "vault.db has an unfinished change beside it (a -journal or -wal file), so it was left in place.",
            ));
        }

        let taken = self.list()?;
        let name = (1u32..)
            .map(|n| match n {
                1 => ADOPTED_NAME.to_owned(),
                n => format!("{ADOPTED_NAME} {n}"),
            })
            .find(|name| taken.iter().all(|p| normalise(&p.name) != normalise(name)))
            .ok_or(Error::AlreadyExists)?;

        let (id, folder) = self.new_folder()?;
        let to = folder.join(VAULT_FILE);
        let moved = write_replacing(&folder.join(NAME_FILE), name.as_bytes())
            .and_then(|()| Ok(std::fs::rename(&from, &to)?));
        if let Err(e) = moved {
            // Never removes a vault: the rename is the last step and it failed.
            let _ = std::fs::remove_file(folder.join(NAME_FILE));
            let _ = std::fs::remove_dir(&folder);
            return Err(e);
        }
        // Spent ones hold nothing. Tidiness only, so a failure doesn't matter.
        for beside in sidecars(&from) {
            if is_spent(&beside) {
                let _ = std::fs::remove_file(beside);
            }
        }
        observe::emit(|| Event::ProfileAdopted {
            profile: id.log_ref(),
        });
        Ok(Some(Profile {
            id,
            name,
            vault: to,
        }))
    }

    /// Reports a selection. Here because only this module can make a log ref.
    pub fn report_selected(&self, id: ProfileId) {
        observe::emit(|| Event::ProfileSelected {
            profile: id.log_ref(),
        });
    }

    fn available_name(&self, raw: &str, except: Option<ProfileId>) -> Result<String> {
        let name = validate_name(raw)?;
        let key = normalise(&name);
        if self
            .list()?
            .iter()
            .any(|p| Some(p.id) != except && normalise(&p.name) == key)
        {
            return Err(Error::Invalid("A profile with that name already exists."));
        }
        Ok(name)
    }

    fn new_folder(&self) -> Result<(ProfileId, PathBuf)> {
        let area = self.area(PROFILES_DIR)?;
        let id = ProfileId::random()?;
        let folder = area.join(id.to_string());
        // Fails rather than reuse a folder that is already there.
        std::fs::create_dir(&folder)?;
        Ok((id, folder))
    }

    /// An existing profile's folder.
    fn folder(&self, id: ProfileId) -> Result<PathBuf> {
        self.existing_area(PROFILES_DIR)?
            .map(|area| area.join(id.to_string()))
            .filter(|folder| is_real_dir(folder))
            .ok_or(Error::Invalid("That profile no longer exists."))
    }

    fn existing_area(&self, name: &str) -> Result<Option<PathBuf>> {
        let dir = self.root.join(name);
        match std::fs::symlink_metadata(&dir) {
            Ok(meta) if meta.is_dir() => Ok(Some(dir)),
            Ok(_) => Err(Error::Invalid(
                "A folder in the Apocra data directory is a link or a file. It must be a real folder.",
            )),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn area(&self, name: &str) -> Result<PathBuf> {
        if let Some(dir) = self.existing_area(name)? {
            return Ok(dir);
        }
        let dir = self.root.join(name);
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }
}

fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

fn is_real_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

fn unused(area: &Path, base: &str) -> PathBuf {
    let mut to = area.join(base);
    let mut n = 1u32;
    while std::fs::symlink_metadata(&to).is_ok() {
        n += 1;
        to = area.join(format!("{base}-{n}"));
    }
    to
}

fn read_small_file(path: &Path) -> Option<Vec<u8>> {
    if !is_real_file(path) {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_NAME_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= MAX_NAME_FILE_BYTES).then_some(bytes)
}

fn read_name(path: &Path) -> String {
    read_small_file(path)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        // Notepad may add a byte order mark to a name edited by hand.
        .and_then(|text| validate_name(text.trim_start_matches('\u{FEFF}')).ok())
        .unwrap_or_else(|| UNNAMED.to_owned())
}

/// Writes beside `path`, then renames over it.
fn write_replacing(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    match std::fs::remove_file(&tmp) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let mut file = std::fs::File::create_new(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn sidecars(path: &Path) -> [PathBuf; 2] {
    ["-journal", "-wal"].map(|suffix| {
        let mut beside = path.as_os_str().to_owned();
        beside.push(suffix);
        PathBuf::from(beside)
    })
}

/// Whether a journal or WAL holds nothing, by SQLite's own test: it is empty, or
/// it is a rollback journal whose first byte is zero.
fn is_spent(beside: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(beside) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    if meta.len() == 0 {
        return true;
    }
    let mut first = [1u8];
    beside.to_string_lossy().ends_with("-journal")
        && std::fs::File::open(beside)
            .and_then(|mut f| f.read_exact(&mut first))
            .is_ok()
        && first[0] == 0
}

fn has_live_sidecar(path: &Path) -> bool {
    sidecars(path)
        .iter()
        .any(|beside| std::fs::symlink_metadata(beside).is_ok() && !is_spent(beside))
}

/// Lets SQLite finish with any journal, leaving the database whole in one file.
fn settle_journal(path: &Path) -> Result<()> {
    let db = |e: rusqlite::Error| vault::classify_db_error(e.into());
    let conn = vault::open_connection(path).map_err(vault::classify_db_error)?;
    // Reading rolls back a hot journal.
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .map_err(db)?;
    conn.query_row("PRAGMA journal_mode = DELETE", [], |r| {
        r.get::<_, String>(0)
    })
    .map_err(db)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AccountDraft;

    const FAST: KdfParams = KdfParams {
        m_kib: 8 * 1024,
        t: 1,
        p: 1,
    };
    const MASTER: &[u8] = b"correct horse battery";

    struct Root {
        dir: PathBuf,
        store: Profiles,
    }

    impl Root {
        fn new() -> Self {
            let tag = ProfileId::random().unwrap();
            let dir = std::env::temp_dir().join(format!("apocra-profiles-{tag}"));
            std::fs::create_dir_all(&dir).unwrap();
            let store = Profiles::new(&dir).with_kdf(FAST);
            Self { dir, store }
        }

        fn add(&self, name: &str) -> Profile {
            self.store.create(name, MASTER, None).unwrap().0
        }

        fn single_vault(&self) -> PathBuf {
            let path = self.dir.join(VAULT_FILE);
            drop(Vault::create_with_kdf(&path, MASTER, FAST).unwrap());
            path
        }

        fn names(&self) -> Vec<String> {
            self.store
                .list()
                .unwrap()
                .into_iter()
                .map(|p| p.name)
                .collect()
        }

        fn folder(&self, id: ProfileId) -> PathBuf {
            self.dir.join(PROFILES_DIR).join(id.to_string())
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn journal(path: &Path) -> PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push("-journal");
        name.into()
    }

    #[test]
    fn an_empty_or_missing_root_has_no_profiles_and_is_not_created() {
        let r = Root::new();
        assert!(r.store.list().unwrap().is_empty());
        let missing = r.dir.join("not-there");
        assert!(Profiles::new(&missing).list().unwrap().is_empty());
        assert!(!missing.exists());
    }

    #[test]
    fn lists_by_name_ignoring_case_and_survives_broken_folders() {
        let r = Root::new();
        for name in ["charlie", "Alice", "bob"] {
            r.add(name);
        }
        let profiles = r.dir.join(PROFILES_DIR);
        std::fs::create_dir(profiles.join("0000000000000001")).unwrap(); // no vault
        std::fs::create_dir(profiles.join("not-an-id")).unwrap();
        std::fs::write(profiles.join("not-an-id").join(VAULT_FILE), b"x").unwrap();
        std::fs::write(profiles.join("0000000000000002"), b"a file").unwrap();
        std::fs::create_dir_all(profiles.join("0000000000000003").join(VAULT_FILE)).unwrap();
        assert_eq!(r.names(), ["Alice", "bob", "charlie"]);
    }

    #[test]
    fn a_missing_or_bad_name_shows_as_unnamed() {
        let r = Root::new();
        let p = r.add("Alice");
        let file = r.folder(p.id).join(NAME_FILE);
        let bad: [&[u8]; 5] = [
            b"",
            b"\xFF\xFE\x00",
            b"two\nlines",
            &[b'a'; 33],
            &[b' '; 300],
        ];
        for bytes in bad {
            std::fs::write(&file, bytes).unwrap();
            assert_eq!(r.names(), [UNNAMED]);
        }
        std::fs::remove_file(&file).unwrap();
        assert_eq!(r.names(), [UNNAMED]);
        std::fs::write(&file, "\u{FEFF}Edited by hand\r\n").unwrap();
        assert_eq!(r.names(), ["Edited by hand"]);
    }

    #[test]
    fn restored_profiles_may_share_a_name_and_both_open() {
        let r = Root::new();
        let a = r.add("Alice");
        r.store.remove_aside(a.id, "20260101-000000").unwrap();
        r.add("Alice");
        std::fs::rename(
            r.dir
                .join(REMOVED_DIR)
                .join(format!("{}-20260101-000000", a.id)),
            r.folder(a.id),
        )
        .unwrap();
        let list = r.store.list().unwrap();
        assert_eq!(list.len(), 2);
        for p in list {
            assert_eq!(p.name, "Alice");
            Vault::open(&p.vault).unwrap().unlock(MASTER).unwrap();
        }
    }

    #[test]
    fn names_are_trimmed_bounded_and_unique_ignoring_case() {
        let r = Root::new();
        assert_eq!(r.add("  Alice ").name, "Alice");
        for bad in [
            "",
            "   ",
            "ALICE",
            " alice ",
            "a\tb",
            "a\nb",
            "a\u{7}b",
            "\u{FEFF}Alice",
            "a\u{2028}b",
        ] {
            assert!(
                matches!(r.store.create(bad, MASTER, None), Err(Error::Invalid(_))),
                "{bad:?}"
            );
        }
        assert!(r.store.create(&"x".repeat(33), MASTER, None).is_err());
        assert_eq!(r.add(&"\u{65E5}".repeat(32)).name.chars().count(), 32);
    }

    #[test]
    fn rename_checks_the_same_rules_and_may_keep_its_own_name() {
        let r = Root::new();
        let a = r.add("Alice");
        r.add("Bob");
        assert!(r.store.rename(a.id, "bob").is_err());
        assert_eq!(r.store.rename(a.id, "ALICE").unwrap(), "ALICE");
        assert_eq!(r.store.rename(a.id, " Carol ").unwrap(), "Carol");
        assert_eq!(r.names(), ["Bob", "Carol"]);
    }

    #[test]
    fn a_refused_or_interrupted_create_lists_nothing() {
        let r = Root::new();
        assert!(r.store.create("Alice", b"short", None).is_err());
        assert!(!r.dir.join(PROFILES_DIR).exists());

        // Died after the name, and during the vault's own creation.
        let (_, folder) = r.store.new_folder().unwrap();
        std::fs::write(folder.join(NAME_FILE), b"Alice").unwrap();
        std::fs::write(folder.join("vault.db.creating"), b"half").unwrap();
        assert!(r.names().is_empty());
        r.add("Alice");
    }

    #[test]
    fn a_profile_being_replaced_lends_its_name() {
        let r = Root::new();
        let old = r.add("Alice");
        assert!(r.store.create("Alice", MASTER, None).is_err());
        let (new, _vault) = r.store.create("alice", MASTER, Some(old.id)).unwrap();
        assert_ne!(new.id, old.id);
        assert_eq!(r.names().len(), 2);
    }

    #[test]
    fn only_ids_of_the_expected_form_parse() {
        let good = "0123456789abcdef";
        assert_eq!(ProfileId::parse(good).unwrap().to_string(), good);
        for bad in [
            "",
            "0123456789ABCDEF",
            "0123456789abcde",
            "0123456789abcdef0",
            "../../../../etc/",
            "..\\..\\..\\Windows",
            "0123456789abcd/.",
            "+123456789abcdef",
            "\u{20AC}0123456789ab!",
        ] {
            assert!(ProfileId::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn last_used_round_trips_and_a_bad_one_selects_the_first_by_name() {
        let r = Root::new();
        assert_eq!(r.store.preferred(&[]), None);
        let b = r.add("Bob");
        let a = r.add("Alice");
        let list = r.store.list().unwrap();
        assert_eq!(r.store.preferred(&list), Some(a.id));
        r.store.set_last_used(b.id).unwrap();
        assert_eq!(r.store.preferred(&list), Some(b.id));
        let file = r.dir.join(LAST_FILE);
        for bad in ["garbage", "..\\..\\x", "ffffffffffffffff", ""] {
            std::fs::write(&file, bad).unwrap();
            assert_eq!(r.store.preferred(&list), Some(a.id), "{bad}");
        }
    }

    #[test]
    fn remove_moves_the_whole_folder_and_never_overwrites() {
        let r = Root::new();
        let (a, b) = (r.add("Alice"), r.add("Bob"));
        let taken = r.dir.join(REMOVED_DIR).join(format!("{}-stamp", a.id));
        std::fs::create_dir_all(&taken).unwrap();
        std::fs::write(taken.join("earlier"), b"keep").unwrap();

        let to = r.store.remove_aside(a.id, "stamp").unwrap();
        assert!(to.ends_with(format!("{}-stamp-2", a.id)));
        assert!(to.join(VAULT_FILE).is_file() && to.join(NAME_FILE).is_file());
        assert_eq!(std::fs::read(taken.join("earlier")).unwrap(), b"keep");
        assert_eq!(r.names(), ["Bob"]);
        assert!(b.vault.is_file());
        assert!(r.store.remove_aside(a.id, "again").is_err());
    }

    #[test]
    fn a_failed_move_leaves_the_profile_listed() {
        let r = Root::new();
        let a = r.add("Alice");
        std::fs::write(r.dir.join(REMOVED_DIR), b"in the way").unwrap();
        std::fs::write(r.dir.join(DELETING_DIR), b"in the way").unwrap();
        assert!(r.store.remove_aside(a.id, "stamp").is_err());
        assert!(r.store.delete(a.id).is_err());
        assert_eq!(r.names(), ["Alice"]);
        assert!(a.vault.is_file());
    }

    #[test]
    fn delete_erases_only_that_profile() {
        let r = Root::new();
        let (a, b) = (r.add("Alice"), r.add("Bob"));
        assert_eq!(r.store.delete(a.id).unwrap(), Deleted::Erased);
        assert!(!r.folder(a.id).exists());
        assert!(!r.dir.join(DELETING_DIR).join(a.id.to_string()).exists());
        assert!(b.vault.is_file());
        assert_eq!(r.names(), ["Bob"]);
    }

    #[test]
    fn startup_finishes_deletions_and_touches_nothing_else() {
        let r = Root::new();
        let a = r.add("Alice");
        let area = r.dir.join(DELETING_DIR);
        for name in ["0000000000000001", "0000000000000002-2", "someone-elses"] {
            std::fs::create_dir_all(area.join(name)).unwrap();
            std::fs::write(area.join(name).join(VAULT_FILE), b"x").unwrap();
        }
        r.store.finish_deletes();
        assert!(!area.join("0000000000000001").exists());
        assert!(!area.join("0000000000000002-2").exists());
        assert!(area.join("someone-elses").exists());
        assert!(a.vault.is_file());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_listed_moved_or_followed() {
        use std::os::unix::fs::symlink;
        let (r, elsewhere) = (Root::new(), Root::new());
        let theirs = elsewhere.add("Elsewhere");
        r.add("Mine");
        let linked = ProfileId::random().unwrap();
        symlink(elsewhere.folder(theirs.id), r.folder(linked)).unwrap();
        assert_eq!(r.names(), ["Mine"]);
        assert!(r.store.delete(linked).is_err());
        assert!(r.store.remove_aside(linked, "s").is_err());

        std::fs::create_dir(r.dir.join(DELETING_DIR)).unwrap();
        let leftover = r.dir.join(DELETING_DIR).join("0000000000000001");
        symlink(elsewhere.folder(theirs.id), leftover).unwrap();
        r.store.finish_deletes();
        assert!(theirs.vault.is_file());

        let whole = Root::new();
        symlink(
            elsewhere.dir.join(PROFILES_DIR),
            whole.dir.join(PROFILES_DIR),
        )
        .unwrap();
        assert!(whole.store.list().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_root_vault_is_reported_and_left_in_place() {
        let (r, elsewhere) = (Root::new(), Root::new());
        let real = elsewhere.single_vault();
        std::os::unix::fs::symlink(&real, r.dir.join(VAULT_FILE)).unwrap();
        assert!(r.store.adopt_single_vault().is_err());
        assert!(real.is_file() && r.dir.join(VAULT_FILE).exists());
    }

    #[test]
    fn adoption_moves_the_vault_into_default_and_repeats_harmlessly() {
        let r = Root::new();
        assert!(r.store.adopt_single_vault().unwrap().is_none());
        let from = r.single_vault();
        let p = r.store.adopt_single_vault().unwrap().unwrap();
        assert_eq!(p.name, "Default");
        assert!(!from.exists());
        Vault::open(&p.vault).unwrap().unlock(MASTER).unwrap();
        assert!(r.store.adopt_single_vault().unwrap().is_none());
        assert_eq!(r.names(), ["Default"]);
    }

    #[test]
    fn stray_vaults_become_numbered_profiles() {
        let r = Root::new();
        r.add("default");
        for expected in ["Default 2", "Default 3"] {
            r.single_vault();
            assert_eq!(
                r.store.adopt_single_vault().unwrap().unwrap().name,
                expected
            );
        }
        assert_eq!(r.names().len(), 3);
    }

    /// A database as a process that died mid-transaction leaves it, beside its
    /// hot journal.
    fn with_hot_journal(r: &Root) -> PathBuf {
        let path = r.dir.join(VAULT_FILE);
        let mut v = Vault::create_with_kdf(&path, MASTER, FAST).unwrap();
        for i in 0..60 {
            let platform = format!("site {i}");
            v.add_account(AccountDraft {
                platform: &platform,
                email: "",
                username: "",
                password: Some(b"password"),
                tags: &[],
            })
            .unwrap();
        }
        drop(v);
        let crashed = r.dir.join("crashed.db");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "PRAGMA cache_size = 1; PRAGMA cache_spill = ON; BEGIN;
                 UPDATE accounts SET platform = randomblob(length(platform));",
            )
            .unwrap();
            std::fs::copy(&path, &crashed).unwrap();
            std::fs::copy(journal(&path), journal(&crashed)).unwrap();
            conn.execute_batch("ROLLBACK").unwrap();
        }
        std::fs::rename(&crashed, &path).unwrap();
        std::fs::rename(journal(&crashed), journal(&path)).unwrap();
        path
    }

    #[test]
    fn adoption_replays_a_hot_journal_before_moving() {
        // First show the danger: the same file without its journal is damaged.
        let alone = Root::new();
        let path = with_hot_journal(&alone);
        std::fs::remove_file(journal(&path)).unwrap();
        let mut v = Vault::open(&path).unwrap();
        v.unlock(MASTER).unwrap();
        assert!(v.accounts().iter().any(|a| a.damaged));

        let r = Root::new();
        let path = with_hot_journal(&r);
        let p = r.store.adopt_single_vault().unwrap().unwrap();
        assert!(!journal(&path).exists());
        let mut v = Vault::open(&p.vault).unwrap();
        v.unlock(MASTER).unwrap();
        assert_eq!(v.accounts().len(), 60);
        assert!(v.accounts().iter().all(|a| !a.damaged));
    }

    #[test]
    fn a_spent_journal_does_not_block_adoption() {
        for left in [&b""[..], &[0u8; 512][..]] {
            let r = Root::new();
            let from = r.single_vault();
            std::fs::write(journal(&from), left).unwrap();
            let p = r.store.adopt_single_vault().unwrap().unwrap();
            Vault::open(&p.vault).unwrap().unlock(MASTER).unwrap();
            assert!(!journal(&from).exists());
        }
    }

    #[test]
    fn an_empty_wal_or_an_unreadable_files_spent_journal_does_not_block_adoption() {
        let r = Root::new();
        let from = r.single_vault();
        let mut wal = from.clone().into_os_string();
        wal.push("-wal");
        std::fs::write(PathBuf::from(wal), b"").unwrap();
        let p = r.store.adopt_single_vault().unwrap().unwrap();
        Vault::open(&p.vault).unwrap().unlock(MASTER).unwrap();

        for left in [&b""[..], &[0u8; 512][..]] {
            let r = Root::new();
            let from = r.dir.join(VAULT_FILE);
            std::fs::write(&from, [b'x'; 4096]).unwrap();
            std::fs::write(journal(&from), left).unwrap();
            assert!(r.store.adopt_single_vault().unwrap().is_some());
            assert!(!from.exists() && !journal(&from).exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_profile_that_may_not_be_read_is_still_listed() {
        use std::os::unix::fs::PermissionsExt;
        let r = Root::new();
        let p = r.add("Alice");
        let folder = r.folder(p.id);
        let mode = |m| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(m));
        mode(0o000).unwrap();
        let listed = r.store.list();
        mode(0o700).unwrap();
        let listed = listed.unwrap();
        assert_eq!(listed.len(), 1, "it must not look like first run");
        assert_eq!(listed[0].id, p.id);
    }

    #[test]
    fn a_vault_in_wal_mode_is_adopted_whole() {
        let r = Root::new();
        let from = r.single_vault();
        {
            let conn = rusqlite::Connection::open(&from).unwrap();
            conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap();
        }
        let mut v = Vault::open(&from).unwrap();
        v.unlock(MASTER).unwrap();
        v.add_tag("kept").unwrap();
        drop(v);
        let p = r.store.adopt_single_vault().unwrap().unwrap();
        let mut v = Vault::open(&p.vault).unwrap();
        v.unlock(MASTER).unwrap();
        assert_eq!(v.tags().len(), 1);
    }

    #[test]
    fn a_journal_that_cannot_be_settled_stops_adoption() {
        let r = Root::new();
        let from = r.dir.join(VAULT_FILE);
        std::fs::write(&from, [b'x'; 4096]).unwrap();
        // SQLite can neither read nor remove this.
        std::fs::create_dir(journal(&from)).unwrap();
        assert!(r.store.adopt_single_vault().is_err());
        assert!(from.exists() && journal(&from).exists());
        assert!(r.names().is_empty());
    }

    #[test]
    fn an_invalid_or_newer_vault_is_still_adopted() {
        let r = Root::new();
        std::fs::write(r.dir.join(VAULT_FILE), [b'x'; 4096]).unwrap();
        let invalid = r.store.adopt_single_vault().unwrap().unwrap();
        assert!(matches!(
            Vault::open(&invalid.vault),
            Err(Error::UnsupportedFormat)
        ));

        let from = r.single_vault();
        rusqlite::Connection::open(&from)
            .unwrap()
            .execute_batch("PRAGMA user_version = 3")
            .unwrap();
        let newer = r.store.adopt_single_vault().unwrap().unwrap();
        assert!(matches!(
            Vault::open(&newer.vault),
            Err(Error::NewerVersion)
        ));
    }

    #[test]
    fn adoption_killed_at_any_boundary_loses_nothing() {
        // Nothing done, folder made, name half written, name written, moved.
        for done in 0..=4 {
            let r = Root::new();
            let from = r.single_vault();
            if done >= 1 {
                let (_, folder) = r.store.new_folder().unwrap();
                match done {
                    2 => std::fs::write(folder.join("name.tmp"), b"Def").unwrap(),
                    3 => std::fs::write(folder.join(NAME_FILE), b"Default").unwrap(),
                    4 => {
                        std::fs::write(folder.join(NAME_FILE), b"Default").unwrap();
                        std::fs::rename(&from, folder.join(VAULT_FILE)).unwrap();
                    }
                    _ => {}
                }
            }
            let _ = r.store.adopt_single_vault().unwrap();
            let list = r.store.list().unwrap();
            assert_eq!(list.len(), 1, "after boundary {done}");
            assert_eq!(list[0].name, "Default");
            Vault::open(&list[0].vault).unwrap().unlock(MASTER).unwrap();
        }
    }

    #[test]
    fn adoption_refuses_while_another_connection_holds_a_lock() {
        let r = Root::new();
        let from = r.single_vault();
        let other = rusqlite::Connection::open(&from).unwrap();
        other.execute_batch("BEGIN EXCLUSIVE").unwrap();
        assert!(r.store.adopt_single_vault().is_err());
        assert!(from.exists());
        assert!(r.names().is_empty());
    }
}
