//! Choosing, creating and removing profiles. Only one is ever open.
//!
//! A profile's vault is always dropped before its files move, and anything that
//! changes the selection ends the generation, so a key or a dialog answer meant
//! for one profile cannot land on another.

use super::{Controller, Generation, report_failure};
use crate::page::Page;
use crate::platform::Platform;
use crate::text::{
    ERR_CANNOT_OPEN_PROFILE, ERR_DELETE_WRONG_MASTER, ERR_ENTER_MASTER, ERR_PROFILE_CHANGED,
    ERR_PROFILE_NAME_MISMATCH, MSG_DELETE_FILES_REMAIN, MSG_PROFILE_DELETED, MSG_PROFILE_REMOVED,
    WARN_NOT_SET_ASIDE, check_passwords_match, could_not_delete, could_not_remove,
};
use apocra::profiles::Deleted;
use apocra::{Error, Profile, ProfileId, Profiles, Result as CoreResult, UiPrefs, Vault};
use std::path::Path;

/// What the selected profile's file turned out to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileStatus {
    /// There are no profiles: first run.
    NoProfiles,
    Ready,
    Invalid {
        newer: bool,
    },
    /// Busy, permissions or another error. The other profiles can still be used.
    Failed(String),
}

/// Proof that the master password was typed. Good only until the next lock or switch.
#[derive(Clone, Copy, Debug)]
pub struct DeleteApproval {
    id: ProfileId,
    given: Generation,
}

/// Start fresh: the profile to set aside once its replacement exists.
#[derive(Clone, Copy, Debug)]
pub struct Replacing<'a> {
    pub id: ProfileId,
    /// Local time, for the set-aside file's name.
    pub stamp: &'a str,
}

pub(super) struct ProfileState {
    store: Profiles,
    list: Vec<Profile>,
    selected: Option<ProfileId>,
    status: ProfileStatus,
    /// Whose preferences are in effect: the last profile unlocked.
    prefs_from: Option<ProfileId>,
}

impl Controller {
    /// Profiles mode: lists them and opens the preferred one, locked.
    pub fn with_profiles(store: Profiles, now_ms: u64) -> CoreResult<Self> {
        let list = store.list()?;
        let preferred = store.preferred(&list);
        // With no record at all, a sole profile (such as a vault just adopted)
        // can't be mistaken for anyone else's. A record of one since removed
        // gives the defaults, as removing it did.
        let prefs_from = store.last_used().or(match list.as_slice() {
            [only] => Some(only.id),
            _ => None,
        });
        let mut ctrl = Self::new(None, now_ms);
        ctrl.set_update_state_dir(store.root());
        ctrl.profiles = Some(ProfileState {
            store,
            list,
            selected: None,
            status: ProfileStatus::NoProfiles,
            prefs_from,
        });
        ctrl.open_profile(preferred);
        Ok(ctrl)
    }

    /// False under `--vault`, where none of this applies.
    pub fn uses_profiles(&self) -> bool {
        self.profiles.is_some()
    }

    pub fn profiles(&self) -> &[Profile] {
        self.profiles.as_ref().map_or(&[], |s| &s.list)
    }

    pub fn selected_profile(&self) -> Option<&Profile> {
        let id = self.profiles.as_ref()?.selected?;
        self.profiles().iter().find(|p| p.id == id)
    }

    /// `None` outside profiles mode.
    pub fn profile_status(&self) -> Option<&ProfileStatus> {
        self.profiles.as_ref().map(|s| &s.status)
    }

    pub fn profile_vault_path(&self) -> Option<&Path> {
        self.selected_profile().map(|p| p.vault.as_path())
    }

    /// The main window's page for the selected profile while locked.
    pub fn profile_home(&self) -> Option<Page> {
        Some(match self.profile_status()? {
            ProfileStatus::NoProfiles => Page::Setup,
            ProfileStatus::Invalid { newer } => Page::Invalid { newer: *newer },
            ProfileStatus::Ready | ProfileStatus::Failed(_) => Page::Unlock,
        })
    }

    /// Re-reads the folders, for profiles restored or changed by hand.
    pub fn reload_profiles(&mut self) {
        if let Some(state) = self.profiles.as_mut() {
            match state.store.list() {
                Ok(list) => state.list = list,
                Err(e) => report_failure("listing the profiles", &e),
            }
        }
    }

    /// Closes whatever is open and opens `id`, locked.
    fn open_profile(&mut self, id: Option<ProfileId>) {
        self.end_generation();
        self.vault = None;
        let Some(state) = self.profiles.as_mut() else {
            return;
        };
        let found = id.and_then(|id| state.list.iter().find(|p| p.id == id).cloned());
        state.selected = found.as_ref().map(|p| p.id);
        let Some(profile) = found else {
            state.status = ProfileStatus::NoProfiles;
            state.prefs_from = None;
            self.prefs = UiPrefs::default();
            return;
        };
        state.store.report_selected(profile.id);
        state.status = match Vault::open(&profile.vault) {
            Ok(vault) => {
                self.vault = Some(vault);
                ProfileStatus::Ready
            }
            Err(Error::UnsupportedFormat) => ProfileStatus::Invalid { newer: false },
            Err(Error::NewerVersion) => ProfileStatus::Invalid { newer: true },
            Err(e) => {
                report_failure("opening the profile", &e);
                ProfileStatus::Failed(ERR_CANNOT_OPEN_PROFILE.to_owned())
            }
        };
        // Not a change on picking: this is the last one unlocked, whose file
        // may have been unreadable until now.
        if state.status == ProfileStatus::Ready && state.prefs_from == Some(profile.id) {
            self.adopt_prefs();
        }
    }

    /// After `id` was deleted or removed: its preferences go with it.
    fn forget_prefs_of(&mut self, id: ProfileId) {
        if let Some(state) = self.profiles.as_mut()
            && state.prefs_from == Some(id)
        {
            state.prefs_from = None;
            self.prefs = UiPrefs::default();
        }
    }

    /// Opens the preferred profile, or first run if none remain.
    fn open_preferred(&mut self) {
        self.reload_profiles();
        let preferred = self
            .profiles
            .as_ref()
            .and_then(|s| s.store.preferred(&s.list));
        self.open_profile(preferred);
    }

    /// After a failed delete or remove: the same profile again, or the
    /// preferred one if its folder has gone all the same.
    fn reopen(&mut self, id: ProfileId) {
        self.reload_profiles();
        if self.profiles().iter().any(|p| p.id == id) {
            self.open_profile(Some(id));
        } else {
            self.open_preferred();
        }
    }

    /// Switches to another profile. Only while locked: switching is lock, then pick.
    pub fn select_profile(&mut self, id: ProfileId) -> bool {
        if !self.uses_profiles() || !self.is_locked() {
            return false;
        }
        self.reload_profiles();
        if self.profiles().iter().any(|p| p.id == id) {
            self.open_profile(Some(id));
        } else {
            self.open_preferred();
        }
        true
    }

    /// Tries a profile that failed to open again, for when it was only busy.
    pub fn retry_profile(&mut self) {
        if let Some(state) = &self.profiles
            && matches!(state.status, ProfileStatus::Failed(_))
        {
            let id = state.selected;
            self.open_profile(id);
        }
    }

    /// Leave on the invalid screen: tries the other profiles in order starting
    /// after the selected one and stops at the first `Ready` profile. If none
    /// are `Ready`, falls back to the next profile. Returns `false` to quit
    /// when there is no other profile.
    pub fn leave_profile(&mut self) -> bool {
        if !self.is_locked() {
            return false;
        }
        self.reload_profiles();
        let (order, fallback) = {
            let Some(state) = &self.profiles else {
                return false;
            };
            let list = &state.list;
            let at = list.iter().position(|p| Some(p.id) == state.selected);
            let order: Vec<ProfileId> = match at {
                Some(at) if list.len() > 1 => (1..list.len())
                    .map(|offset| list[(at + offset) % list.len()].id)
                    .collect(),
                None => list.iter().map(|p| p.id).collect(),
                Some(_) => return false,
            };
            let fallback = order.first().copied();
            (order, fallback)
        };
        let Some(fallback) = fallback else {
            return false;
        };
        for id in order {
            self.open_profile(Some(id));
            if self.profile_status() == Some(&ProfileStatus::Ready) {
                return true;
            }
        }
        if self.selected_profile().map(|p| p.id) != Some(fallback) {
            self.open_profile(Some(fallback));
        }
        true
    }

    /// Creates a profile and leaves it selected and unlocked. When `replacing`,
    /// the old file is set aside only once the new profile is complete, so a
    /// failure leaves both. Returns a warning to show, if any.
    pub fn create_profile(
        &mut self,
        name: &str,
        master: &[u8],
        confirm: &[u8],
        replacing: Option<Replacing<'_>>,
    ) -> Result<Option<&'static str>, String> {
        if !self.is_locked() {
            return Err(ERR_PROFILE_CHANGED.to_owned());
        }
        let store = match &self.profiles {
            Some(state) => state.store.clone(),
            None => return Err(ERR_PROFILE_CHANGED.to_owned()),
        };
        let old = match replacing {
            None => None,
            Some(r) => {
                let path = self
                    .selected_profile()
                    .filter(|p| p.id == r.id)
                    .map(|p| p.vault.clone())
                    .ok_or(ERR_PROFILE_CHANGED)?;
                // Only a file that is invalid now may be set aside.
                if !matches!(Vault::open(&path), Err(Error::UnsupportedFormat)) {
                    return Err(ERR_PROFILE_CHANGED.to_owned());
                }
                Some((path, r.stamp))
            }
        };
        check_passwords_match(master, confirm).map_err(str::to_owned)?;
        let (profile, vault) = store
            .create(name, master, replacing.map(|r| r.id))
            .map_err(|e| {
                report_failure("creating the profile", &e);
                e.to_string()
            })?;

        self.end_generation();
        self.vault = Some(vault);
        self.adopt_prefs();
        let warning = old.and_then(|(path, stamp)| {
            apocra::vault::set_aside(&path, stamp).err().map(|e| {
                report_failure("setting the invalid vault aside", &e);
                WARN_NOT_SET_ASIDE
            })
        });
        if let Err(e) = store.set_last_used(profile.id) {
            report_failure("remembering the profile", &e);
        }
        if let Some(state) = self.profiles.as_mut() {
            state.selected = Some(profile.id);
            state.prefs_from = Some(profile.id);
            state.status = ProfileStatus::Ready;
        }
        self.reload_profiles();
        Ok(warning)
    }

    pub(super) fn remember_profile(&mut self) {
        if let Some(state) = self.profiles.as_mut()
            && let Some(id) = state.selected
        {
            state.prefs_from = Some(id);
            if let Err(e) = state.store.set_last_used(id) {
                report_failure("remembering the profile", &e);
            }
        }
    }

    pub fn rename_profile(&mut self, name: &str) -> Result<String, String> {
        if self.is_locked() {
            return Err(Error::Locked.to_string());
        }
        let renamed = {
            let state = self.profiles.as_ref().ok_or(ERR_PROFILE_CHANGED)?;
            let id = state.selected.ok_or(ERR_PROFILE_CHANGED)?;
            state.store.rename(id, name).map_err(|e| {
                report_failure("renaming the profile", &e);
                e.to_string()
            })?
        };
        self.reload_profiles();
        Ok(renamed)
    }

    /// Checks the master password for deleting the open profile. Slow: it
    /// derives the key.
    pub fn approve_delete(&self, typed: &[u8]) -> Result<DeleteApproval, String> {
        if self.is_locked() {
            return Err(Error::Locked.to_string());
        }
        if typed.is_empty() {
            return Err(ERR_ENTER_MASTER.to_owned());
        }
        let id = self.selected_profile().ok_or(ERR_PROFILE_CHANGED)?.id;
        let vault = self.vault.as_ref().ok_or(ERR_PROFILE_CHANGED)?;
        match vault.unlock_request().derive(typed) {
            Ok(_) => Ok(DeleteApproval {
                id,
                given: self.generation,
            }),
            Err(Error::WrongPassword) => Err(ERR_DELETE_WRONG_MASTER.to_owned()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Locks and erases the profile. An approval from before a lock or a switch
    /// does nothing and leaves the state alone. Otherwise the app is locked
    /// afterwards, whether or not deleting worked.
    pub fn delete_profile(
        &mut self,
        approval: DeleteApproval,
        platform: &dyn Platform,
    ) -> Result<&'static str, String> {
        let selected = self.selected_profile().map(|p| p.id);
        if !self.still_unlocked_since(approval.given) || selected != Some(approval.id) {
            return Err(ERR_PROFILE_CHANGED.to_owned());
        }
        let Some(store) = self.profiles.as_ref().map(|s| s.store.clone()) else {
            return Err(ERR_PROFILE_CHANGED.to_owned());
        };
        self.lock(platform);
        // Windows can't move a folder holding an open file.
        self.vault = None;
        match store.delete(approval.id) {
            Ok(deleted) => {
                self.forget_prefs_of(approval.id);
                self.open_preferred();
                Ok(match deleted {
                    Deleted::Erased => MSG_PROFILE_DELETED,
                    Deleted::FilesRemain => MSG_DELETE_FILES_REMAIN,
                })
            }
            Err(e) => {
                report_failure("deleting the profile", &e);
                self.reopen(approval.id);
                Err(could_not_delete(&e))
            }
        }
    }

    /// The lock screen's Remove profile: after the name is typed, moves `id`
    /// aside without erasing it. Needs no password.
    pub fn remove_profile(
        &mut self,
        id: ProfileId,
        typed: &str,
        stamp: &str,
    ) -> Result<&'static str, String> {
        if !self.is_locked() {
            return Err(ERR_PROFILE_CHANGED.to_owned());
        }
        let name = self
            .selected_profile()
            .filter(|p| p.id == id)
            .map(|p| p.name.clone())
            .ok_or(ERR_PROFILE_CHANGED)?;
        if apocra::normalise(typed) != apocra::normalise(&name) {
            return Err(ERR_PROFILE_NAME_MISMATCH.to_owned());
        }
        let Some(store) = self.profiles.as_ref().map(|s| s.store.clone()) else {
            return Err(ERR_PROFILE_CHANGED.to_owned());
        };
        // Windows can't move a folder holding an open file.
        self.vault = None;
        match store.remove_aside(id, stamp) {
            Ok(_) => {
                self.forget_prefs_of(id);
                self.open_preferred();
                Ok(MSG_PROFILE_REMOVED)
            }
            Err(e) => {
                report_failure("removing the profile", &e);
                self.reopen(id);
                Err(could_not_remove(&e))
            }
        }
    }
}
