//! Edit account, EditSecret, ChangeMaster, and PendingPassword pages and actions.

use super::{
    ID_BACK, ID_CONFIRM, ID_COPY_CURRENT, ID_COPY_NEW, ID_CURRENT, ID_EMAIL, ID_ERROR, ID_GEN,
    ID_GEN_OPTS, ID_HINT, ID_LABEL_BASE, ID_MASTER, ID_OK, ID_OPEN_EXISTING, ID_PASS,
    ID_PENDING_DISCARD, ID_PENDING_SAVE, ID_PLATFORM, ID_REQUIRED_NOTE, ID_SECRET_HIDDEN,
    ID_SECRET_KEY, ID_SECRET_NAME, ID_SECRET_SECRET, ID_SECRET_VALUE, ID_SECRET_VISIBLE, ID_SHOW,
    ID_STATUS, ID_TAG_ADD, ID_TAG_NEW, ID_TAG_PICK, ID_TITLE, ID_USER, PASSWORD_MASK, Slot,
    with_wait_cursor,
};
use crate::ui::app::{Page, SettingsSection, Surface, app, confirm_modal};
use crate::ui::kit::*;
use crate::ui::suggest;
use apocra::query::normalise;
use apocra::vault::{Field, Rename, Scope};
use apocra::{AccountDraft, AccountId, Error, SecretDraft, SecretId, SecretLevel};
use apocra_app::filter::{BTN_HIDE, BTN_SHOW};
use apocra_app::text::{MSG_MASTER_CHANGED, break_long_words};
use apocra_app::{EditFields, PendingOffer, SaveQuestion};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, EM_GETPASSWORDCHAR, EM_SETPASSWORDCHAR,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const PENDING_FIELD_MAX_CHARS: usize = 80;

impl Surface {
    fn edit_tag_button_text(&self) -> String {
        let state = self.edit_tags.borrow();
        let ctrl = app().ctrl.borrow();
        let mut names: Vec<String> = ctrl
            .tags()
            .iter()
            .filter(|t| state.selected.contains(&t.id))
            .map(|t| t.name.to_string())
            .collect();
        names.extend(state.pending.iter().cloned());
        if names.is_empty() {
            "Tags (none)".to_owned()
        } else {
            format!("Tags: {}", names.join(", "))
        }
    }

    pub(super) fn build_edit(&self, id: Option<AccountId>) {
        let existing = id.and_then(|id| {
            let ctrl = app().ctrl.borrow();
            let a = ctrl.account(&id)?;
            Some((
                a.damaged,
                a.platform.clone(),
                a.email.clone(),
                a.username.clone(),
                a.tags.clone(),
            ))
        });
        if let Some((_, _, _, _, ref tags)) = existing {
            self.edit_tags.borrow_mut().selected = tags.clone();
        }
        self.label(
            ID_TITLE,
            if id.is_some() {
                "Edit account"
            } else {
                "New account"
            },
            Style::Title,
        );
        self.required_label(ID_LABEL_BASE, "Platform *");
        let platform = self.field(ID_PLATFORM, "For example, GitHub", false);
        self.label(ID_LABEL_BASE + 1, "Email", Style::PanelLabel);
        let email = self.field(ID_EMAIL, "", false);
        self.label(ID_LABEL_BASE + 2, "Username", Style::PanelLabel);
        let user = self.field(ID_USER, "", false);
        if let Some((damaged, p, e, u, _)) = existing {
            if !damaged {
                set_text(platform, &p);
            }
            set_text(email, &e);
            set_text(user, &u);
        }
        if id.is_some() {
            self.label(ID_LABEL_BASE + 3, "New password", Style::PanelLabel);
        } else {
            self.required_label(ID_LABEL_BASE + 3, "Password *");
        }
        let cue = if id.is_some() {
            "Leave blank to keep the current password"
        } else {
            ""
        };
        self.field(ID_PASS, cue, true);
        self.button(ID_SHOW, BTN_SHOW, Style::Outline);
        self.button(ID_GEN, "Generate", Style::Tonal);
        self.button(ID_GEN_OPTS, "Options", Style::Outline);
        self.button(ID_COPY_NEW, "Copy new", Style::Outline);
        if id.is_some() {
            self.button(ID_COPY_CURRENT, "Copy current password", Style::Outline);
        }
        self.label(ID_LABEL_BASE + 4, "Tags", Style::PanelLabel);
        self.button(ID_TAG_PICK, &self.edit_tag_button_text(), Style::Outline);
        self.field(ID_TAG_NEW, "New tag", false);
        self.button(ID_TAG_ADD, "Add", Style::Tonal);
        self.label(
            ID_HINT,
            "A saved password can never be viewed again, only copied. \
             Use Show to check what you typed before saving.",
            Style::PanelMuted,
        );
        self.label(ID_STATUS, "", Style::Small);
        self.label(ID_ERROR, "", Style::PanelError);
        self.button(ID_OK, "Save", Style::Primary);
        self.button(ID_BACK, "Cancel", Style::Outline);
        let open_existing = self.button(ID_OPEN_EXISTING, "Open existing", Style::Tonal);
        show(open_existing, false);
        self.required_label(ID_REQUIRED_NOTE, "* required fields");
        let suggest_lb = suggest::create(self);
        show(suggest_lb, false);
    }

    pub(super) fn build_pending_password(&self) {
        let offer = app().ctrl.borrow().pending_offer();
        self.label(ID_TITLE, "Unsaved password", Style::Title);
        let (hint, summary) = match offer {
            Some(offer) => {
                let hint = if offer.existing.is_some() {
                    "A new password was copied before Apocra locked. Save replaces only \
                     this account's password."
                } else {
                    "A new password was copied before Apocra locked. Save opens New \
                     account with these details filled and the password field empty."
                };
                (hint, format_pending_summary(&offer))
            }
            None => (
                "There is no unsaved password waiting to be saved.",
                String::new(),
            ),
        };
        self.label(ID_HINT, hint, Style::PanelMuted);
        self.label(ID_LABEL_BASE, &summary, Style::PanelStrong);
        self.label(ID_STATUS, "", Style::Small);
        self.label(ID_ERROR, "", Style::PanelError);
        self.button(ID_PENDING_SAVE, "Save", Style::Primary);
        self.button(ID_COPY_NEW, "Copy", Style::Outline);
        self.button(ID_PENDING_DISCARD, "Discard", Style::Danger);
    }

    pub(super) fn build_edit_secret(&self, id: Option<SecretId>) {
        let existing = id.and_then(|id| {
            let ctrl = app().ctrl.borrow();
            let sec = ctrl.secret(&id)?;
            Some((
                sec.damaged,
                sec.name.clone(),
                sec.key.clone(),
                sec.level,
                sec.tags.clone(),
            ))
        });
        let level = existing
            .as_ref()
            .map_or(SecretLevel::Secret, |(_, _, _, lvl, _)| *lvl);
        self.secret_level.set(level);
        if let Some((_, _, _, _, ref tags)) = existing {
            self.edit_tags.borrow_mut().selected = tags.clone();
        }
        self.label(
            ID_TITLE,
            if id.is_some() {
                "Edit secret"
            } else {
                "New secret"
            },
            Style::Title,
        );
        self.required_label(ID_LABEL_BASE, "Name *");
        let name = self.field(ID_SECRET_NAME, "For example, GitHub API token", false);
        self.label(ID_LABEL_BASE + 1, "Key", Style::PanelLabel);
        let key = self.field(ID_SECRET_KEY, "For example, GITHUB_TOKEN", false);
        if let Some((damaged, n, k, _, _)) = existing
            && !damaged
        {
            set_text(name, &n);
            set_text(key, &k);
        }
        if id.is_some() {
            self.label(ID_LABEL_BASE + 2, "New value", Style::PanelLabel);
        } else {
            self.required_label(ID_LABEL_BASE + 2, "Value *");
        }
        let cue = if id.is_some() {
            "Leave blank to keep the current value"
        } else {
            ""
        };
        let val_field = self.field(ID_SECRET_VALUE, cue, true);
        subclass_single_line_secret(val_field);
        self.button(ID_SHOW, BTN_SHOW, Style::Outline);
        self.label(ID_LABEL_BASE + 3, "Level", Style::PanelLabel);
        self.radio_segment(
            ID_SECRET_VISIBLE,
            "Visible",
            level == SecretLevel::Visible,
            true,
        );
        self.radio_segment(
            ID_SECRET_HIDDEN,
            "Hidden",
            level == SecretLevel::Hidden,
            false,
        );
        self.radio_segment(
            ID_SECRET_SECRET,
            "Secret",
            level == SecretLevel::Secret,
            false,
        );
        self.label(ID_LABEL_BASE + 4, "Tags", Style::PanelLabel);
        self.button(ID_TAG_PICK, &self.edit_tag_button_text(), Style::Outline);
        self.field(ID_TAG_NEW, "New tag", false);
        self.button(ID_TAG_ADD, "Add", Style::Tonal);
        self.label(
            ID_HINT,
            "Values must be a single line. Changing away from Secret requires \
             typing a new value.",
            Style::PanelMuted,
        );
        self.label(ID_ERROR, "", Style::PanelError);
        self.button(ID_OK, "Save", Style::Primary);
        self.button(ID_BACK, "Cancel", Style::Outline);
        self.required_label(ID_REQUIRED_NOTE, "* required fields");
        self.apply_secret_masking(level);
    }

    pub(super) fn build_change_master(&self) {
        self.label(ID_TITLE, "Change master password", Style::Title);
        self.label(ID_LABEL_BASE, "Current master password", Style::PanelLabel);
        self.field(ID_CURRENT, "", true);
        self.label(ID_LABEL_BASE + 1, "New master password", Style::PanelLabel);
        self.field(ID_MASTER, "At least 8 characters", true);
        self.label(
            ID_LABEL_BASE + 2,
            "Confirm new master password",
            Style::PanelLabel,
        );
        self.field(ID_CONFIRM, "", true);
        self.label(ID_ERROR, "", Style::PanelError);
        self.button(ID_OK, "Change password", Style::Primary);
        self.button(ID_BACK, "Cancel", Style::Outline);
    }

    pub(super) fn layout_edit(&self, w: i32, top: i32, body_h: i32) {
        let has_current = !self.child(ID_COPY_CURRENT).is_null();
        let mut slots: Vec<Slot> = vec![
            Slot::Text(ID_LABEL_BASE),
            Slot::Gap(4),
            Slot::Field(ID_PLATFORM),
            Slot::Gap(8),
            Slot::Text(ID_LABEL_BASE + 1),
            Slot::Gap(4),
            Slot::Field(ID_EMAIL),
            Slot::Gap(8),
            Slot::Text(ID_LABEL_BASE + 2),
            Slot::Gap(4),
            Slot::Field(ID_USER),
            Slot::Gap(8),
            Slot::Text(ID_LABEL_BASE + 3),
            Slot::Gap(4),
            Slot::FieldWith(ID_PASS, ID_SHOW),
            Slot::Gap(6),
            Slot::Buttons(&[ID_GEN, ID_GEN_OPTS, ID_COPY_NEW]),
        ];
        if has_current {
            slots.push(Slot::Gap(6));
            slots.push(Slot::Buttons(&[ID_COPY_CURRENT]));
        }
        slots.extend([
            Slot::Gap(8),
            Slot::Text(ID_LABEL_BASE + 4),
            Slot::Gap(4),
            Slot::TagRow,
            Slot::Gap(6),
            Slot::Text(ID_HINT),
            Slot::Gap(6),
            Slot::Text(ID_STATUS),
            Slot::Text(ID_ERROR),
            Slot::Gap(8),
            Slot::Buttons(&[ID_OK, ID_BACK, ID_OPEN_EXISTING]),
            Slot::Gap(8),
            Slot::Text(ID_REQUIRED_NOTE),
        ]);
        self.layout_panel_form(w, top, body_h, &slots);
    }

    pub(super) fn layout_pending_password(&self, w: i32, top: i32, body_h: i32) {
        self.layout_panel_form(
            w,
            top,
            body_h,
            &[
                Slot::Text(ID_HINT),
                Slot::Gap(10),
                Slot::Text(ID_LABEL_BASE),
                Slot::Gap(8),
                Slot::Text(ID_STATUS),
                Slot::Gap(6),
                Slot::Text(ID_ERROR),
                Slot::Gap(12),
                Slot::Buttons(&[ID_PENDING_SAVE, ID_COPY_NEW, ID_PENDING_DISCARD]),
            ],
        );
    }

    pub(super) fn layout_edit_secret(&self, w: i32, top: i32, body_h: i32) {
        self.layout_panel_form(
            w,
            top,
            body_h,
            &[
                Slot::Text(ID_LABEL_BASE),
                Slot::Gap(4),
                Slot::Field(ID_SECRET_NAME),
                Slot::Gap(8),
                Slot::Text(ID_LABEL_BASE + 1),
                Slot::Gap(4),
                Slot::Field(ID_SECRET_KEY),
                Slot::Gap(8),
                Slot::Text(ID_LABEL_BASE + 2),
                Slot::Gap(4),
                Slot::FieldWith(ID_SECRET_VALUE, ID_SHOW),
                Slot::Gap(8),
                Slot::Text(ID_LABEL_BASE + 3),
                Slot::Gap(4),
                Slot::LevelRow,
                Slot::Gap(8),
                Slot::Text(ID_LABEL_BASE + 4),
                Slot::Gap(4),
                Slot::TagRow,
                Slot::Gap(6),
                Slot::Text(ID_HINT),
                Slot::Gap(6),
                Slot::Text(ID_ERROR),
                Slot::Gap(8),
                Slot::Buttons(&[ID_OK, ID_BACK]),
                Slot::Gap(8),
                Slot::Text(ID_REQUIRED_NOTE),
            ],
        );
    }

    pub(super) fn layout_change_master(&self, w: i32, top: i32, body_h: i32) {
        self.layout_panel_form(
            w,
            top,
            body_h,
            &[
                Slot::Text(ID_LABEL_BASE),
                Slot::Gap(6),
                Slot::Field(ID_CURRENT),
                Slot::Gap(12),
                Slot::Text(ID_LABEL_BASE + 1),
                Slot::Gap(6),
                Slot::Field(ID_MASTER),
                Slot::Gap(12),
                Slot::Text(ID_LABEL_BASE + 2),
                Slot::Gap(6),
                Slot::Field(ID_CONFIRM),
                Slot::Gap(10),
                Slot::Text(ID_ERROR),
                Slot::Gap(14),
                Slot::Buttons(&[ID_OK, ID_BACK]),
            ],
        );
    }

    fn apply_secret_masking(&self, level: SecretLevel) {
        let field = self.child(ID_SECRET_VALUE);
        let button = self.child(ID_SHOW);
        if field.is_null() {
            return;
        }
        match level {
            SecretLevel::Visible => {
                unsafe { SendMessageW(field, EM_SETPASSWORDCHAR, 0, 0) };
                if !button.is_null() {
                    set_text(button, BTN_SHOW);
                    Style::Outline.apply(button);
                    set_font(button, self.font(Style::Outline));
                    show_if_changed(button, false);
                    unsafe { EnableWindow(button, 0) };
                }
            }
            SecretLevel::Hidden | SecretLevel::Secret => {
                unsafe { SendMessageW(field, EM_SETPASSWORDCHAR, PASSWORD_MASK, 0) };
                if !button.is_null() {
                    set_text(button, BTN_SHOW);
                    Style::Outline.apply(button);
                    set_font(button, self.font(Style::Outline));
                    unsafe { EnableWindow(button, 1) };
                    show_if_changed(button, true);
                    invalidate(button);
                }
            }
        }
        invalidate(field);
    }

    pub(super) fn show_toggle(&self) {
        let field_id = match self.page.get() {
            Page::EditSecret(_) => ID_SECRET_VALUE,
            _ => ID_PASS,
        };
        let field = self.child(field_id);
        let button = self.child(ID_SHOW);
        let masked = unsafe { SendMessageW(field, EM_GETPASSWORDCHAR, 0, 0) } != 0;
        unsafe {
            SendMessageW(
                field,
                EM_SETPASSWORDCHAR,
                if masked { 0 } else { PASSWORD_MASK },
                0,
            );
        }
        let style = if masked {
            Style::Primary
        } else {
            Style::Outline
        };
        set_text(button, if masked { BTN_HIDE } else { BTN_SHOW });
        style.apply(button);
        set_font(button, self.font(style));
        invalidate(field);
        invalidate(button);
    }
}

pub(super) fn pick_edit_tag(s: &Surface) {
    let tags = app().ctrl.borrow().tags().to_vec();
    let selected = s.edit_tags.borrow().selected.clone();
    let opened = app().ctrl.borrow().generation();
    if let Some(toggled) = show_tag_menu(s.hwnd(), s.child(ID_TAG_PICK), &tags, &selected)
        && app().ctrl.borrow().still_unlocked_since(opened)
    {
        let mut state = s.edit_tags.borrow_mut();
        if let Some(pos) = state.selected.iter().position(|id| *id == toggled) {
            state.selected.remove(pos);
        } else {
            state.selected.push(toggled);
        }
        drop(state);
        set_text(s.child(ID_TAG_PICK), &s.edit_tag_button_text());
    }
}

pub(super) fn set_secret_level(s: &Surface, level: SecretLevel) {
    s.secret_level.set(level);
    for (id, selected) in [
        (ID_SECRET_VISIBLE, level == SecretLevel::Visible),
        (ID_SECRET_HIDDEN, level == SecretLevel::Hidden),
        (ID_SECRET_SECRET, level == SecretLevel::Secret),
    ] {
        let c = s.child(id);
        if !c.is_null() {
            let style = if selected {
                Style::SegmentActive
            } else {
                Style::Segment
            };
            style.apply(c);
            set_font(c, s.font(style));
            unsafe {
                SendMessageW(
                    c,
                    BM_SETCHECK,
                    if selected { BST_CHECKED } else { BST_UNCHECKED } as usize,
                    0,
                );
            }
            invalidate(c);
        }
    }
    s.apply_secret_masking(level);
}

pub(super) fn add_edit_tag(s: &Surface) {
    let raw = get_text(s.child(ID_TAG_NEW));
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    let key = normalise(trimmed);
    let existing_id = {
        let ctrl = app().ctrl.borrow();
        ctrl.tags()
            .iter()
            .find(|t| normalise(&t.name) == key)
            .map(|t| t.id)
    };
    {
        let mut state = s.edit_tags.borrow_mut();
        if let Some(id) = existing_id {
            if !state.selected.contains(&id) {
                state.selected.push(id);
            }
        } else if !state.pending.iter().any(|n| normalise(n) == key) {
            state.pending.push(trimmed.to_owned());
        }
    }
    set_text(s.child(ID_TAG_NEW), "");
    set_text(s.child(ID_TAG_PICK), &s.edit_tag_button_text());
}

pub(super) fn change_master(s: &'static Surface) {
    let current = get_secret(s.child(ID_CURRENT));
    let new = get_secret(s.child(ID_MASTER));
    let confirm = get_secret(s.child(ID_CONFIRM));
    let result = with_wait_cursor(|| {
        app().ctrl.borrow_mut().change_master(
            current.as_slice(),
            new.as_slice(),
            confirm.as_slice(),
        )
    });
    match result {
        Ok(true) => {
            s.goto(Page::Settings(SettingsSection::Security));
            s.set_message(MSG_MASTER_CHANGED, false);
        }
        Ok(false) => {}
        Err(message) => s.set_message(&message, true),
    }
}

fn ask_rename_scope(owner: HWND, field: &str, count: usize) -> Option<Scope> {
    let text = format!(
        "Change the {field} on all {count} accounts, or only this one?\n\n\
         Yes = all, No = only this one, Cancel = don't save"
    );
    let choice = unsafe {
        MessageBoxW(
            owner,
            wide(&text).as_ptr(),
            wide("Apocra").as_ptr(),
            MB_YESNOCANCEL | MB_ICONQUESTION,
        )
    };
    match choice {
        IDYES => Some(Scope::All),
        IDNO => Some(Scope::This),
        _ => None,
    }
}

pub(super) fn save_account(s: &'static Surface, account: Option<AccountId>) {
    let platform = get_text(s.child(ID_PLATFORM));
    let email = get_text(s.child(ID_EMAIL));
    let username = get_text(s.child(ID_USER));
    let tag_names: Vec<String> = {
        let state = s.edit_tags.borrow();
        let ctrl = app().ctrl.borrow();
        let mut names: Vec<String> = ctrl
            .tags()
            .iter()
            .filter(|t| state.selected.contains(&t.id))
            .map(|t| t.name.to_string())
            .collect();
        names.extend(state.pending.iter().cloned());
        names
    };

    // Determine whether platform or email rename prompts are needed without
    // holding any borrow across the modal MessageBoxW.
    let prompts = if let Some(id) = account {
        let ctrl = app().ctrl.borrow();
        if let Some(existing) = ctrl.account(&id) {
            let old_p = existing.platform.trim().to_owned();
            let new_p = platform.trim();
            let ask_p = !existing.damaged
                && !old_p.is_empty()
                && !new_p.is_empty()
                && old_p != new_p
                && ctrl.others_sharing(&id, Field::Platform) > 0;
            let p_count = if ask_p {
                ctrl.others_sharing(&id, Field::Platform) + 1
            } else {
                0
            };

            let old_e = existing.email.trim().to_owned();
            let new_e = email.trim();
            let ask_e = !existing.damaged
                && !old_e.is_empty()
                && !new_e.is_empty()
                && old_e != new_e
                && ctrl.others_sharing(&id, Field::Email) > 0;
            let e_count = if ask_e {
                ctrl.others_sharing(&id, Field::Email) + 1
            } else {
                0
            };
            (p_count, e_count)
        } else {
            (0, 0)
        }
    } else {
        (0, 0)
    };

    let opened = app().ctrl.borrow().generation();
    let mut rename = Rename::default();
    if prompts.0 > 0 {
        let Some(scope) = ask_rename_scope(s.hwnd(), "platform", prompts.0) else {
            return;
        };
        rename.platform = scope;
        if !app().ctrl.borrow().still_unlocked_since(opened) {
            return;
        }
    }
    if prompts.1 > 0 {
        let Some(scope) = ask_rename_scope(s.hwnd(), "email", prompts.1) else {
            return;
        };
        rename.email = scope;
    }

    // Re-check that the app is still unlocked and on the same edit page
    // (auto-lock can fire while a modal message box is open).
    if !app().ctrl.borrow().still_unlocked_since(opened) || s.page.get() != Page::Edit(account) {
        return;
    }

    loop {
        let field = get_secret(s.child(ID_PASS));
        let next = app().ctrl.borrow().save_question(field.as_slice());
        drop(field);
        let question = match next {
            Ok(Some(question)) => question,
            Ok(None) => break,
            Err(message) => {
                s.set_message(&message, true);
                return;
            }
        };
        let (title, text, label) = match question {
            SaveQuestion::DiscardCopied => (
                "Discard copied password?",
                "What you are saving differs from the password you copied. \
                 Discard the copied password and save anyway?",
                "Discard and save",
            ),
            SaveQuestion::ReplacePassword => (
                "Replace password?",
                "This replaces the saved password permanently. Save anyway?",
                "Replace",
            ),
        };
        if !confirm_modal(s.hwnd(), title, text, label) {
            return;
        }
        if !app().ctrl.borrow().still_unlocked_since(opened) || s.page.get() != Page::Edit(account)
        {
            return;
        }
        app().ctrl.borrow_mut().confirm_save(question);
    }

    let password = get_secret(s.child(ID_PASS));
    let new_password = if account.is_some() && password.as_slice().is_empty() {
        None
    } else {
        Some(password.as_slice())
    };
    let tag_refs: Vec<&str> = tag_names.iter().map(String::as_str).collect();
    let draft = AccountDraft {
        platform: &platform,
        email: &email,
        username: &username,
        password: new_password,
        tags: &tag_refs,
    };
    let result = app().ctrl.borrow_mut().save_account(account, draft, rename);
    match result {
        Ok(true) => {
            s.duplicate_target.set(None);
            s.goto(Page::List);
            app().refresh_other_list(s);
        }
        Ok(false) => {}
        Err(Error::Duplicate { existing, reason }) => {
            s.duplicate_target.set(Some(existing));
            let open_btn = s.child(ID_OPEN_EXISTING);
            if !open_btn.is_null() {
                show(open_btn, true);
            }
            s.set_message(&Error::Duplicate { existing, reason }.to_string(), true);
        }
        Err(err) => {
            s.duplicate_target.set(None);
            let open_btn = s.child(ID_OPEN_EXISTING);
            if !open_btn.is_null() {
                show(open_btn, false);
            }
            s.set_message(&err.to_string(), true);
        }
    }
}

pub(super) fn save_secret(s: &'static Surface, secret: Option<SecretId>) {
    let name = get_text(s.child(ID_SECRET_NAME));
    let key = get_text(s.child(ID_SECRET_KEY));
    let value = get_secret(s.child(ID_SECRET_VALUE));
    let level = s.secret_level.get();
    let tag_names: Vec<String> = {
        let state = s.edit_tags.borrow();
        let ctrl = app().ctrl.borrow();
        let mut names: Vec<String> = ctrl
            .tags()
            .iter()
            .filter(|t| state.selected.contains(&t.id))
            .map(|t| t.name.to_string())
            .collect();
        names.extend(state.pending.iter().cloned());
        names
    };
    let new_value = if secret.is_some() && value.as_slice().is_empty() {
        None
    } else {
        Some(value.as_slice())
    };
    let tag_refs: Vec<&str> = tag_names.iter().map(String::as_str).collect();
    let draft = SecretDraft {
        name: &name,
        key: &key,
        value: new_value,
        level,
        tags: &tag_refs,
    };
    let result = app().ctrl.borrow_mut().save_secret(secret, draft);
    match result {
        Ok(true) => {
            s.goto(Page::List);
            app().refresh_other_list(s);
        }
        Ok(false) => {}
        Err(err) => s.set_message(&err.to_string(), true),
    }
}

fn truncate_display(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= PENDING_FIELD_MAX_CHARS {
        return break_long_words(trimmed);
    }
    let mut short: String = trimmed.chars().take(PENDING_FIELD_MAX_CHARS).collect();
    short.push('\u{2026}');
    break_long_words(&short)
}

fn format_pending_summary(offer: &PendingOffer) -> String {
    let mut lines = Vec::new();
    let platform = truncate_display(&offer.platform);
    if !platform.is_empty() {
        lines.push(format!("Platform: {platform}"));
    }
    let email = truncate_display(&offer.email);
    if !email.is_empty() {
        lines.push(format!("Email: {email}"));
    }
    let username = truncate_display(&offer.username);
    if !username.is_empty() {
        lines.push(format!("Username: {username}"));
    }
    if lines.is_empty() {
        "Unnamed account".to_owned()
    } else {
        lines.join("\n")
    }
}

pub(super) fn generate_password(s: &Surface) {
    let result = app().ctrl.borrow_mut().generate();
    match result {
        Ok(value) => {
            set_secret(s.child(ID_PASS), value.as_slice());
            s.set_message("", false);
        }
        Err(message) => s.set_message(&message, true),
    }
}

pub(super) fn copy_new_or_pending(s: &Surface) {
    if s.page.get() == Page::PendingPassword {
        app().copy_pending(s);
        return;
    }
    let page = s.page.get();
    let asks = {
        let field = get_secret(s.child(ID_PASS));
        app().ctrl.borrow().copy_new_asks(field.as_slice())
    };
    if asks {
        let opened = app().ctrl.borrow().generation();
        if !confirm_modal(
            s.hwnd(),
            "Discard copied password?",
            "Replace the earlier unsaved password with this one?",
            "Replace",
        ) {
            return;
        }
        if !app().ctrl.borrow().still_unlocked_since(opened) || s.page.get() != page {
            return;
        }
        app().ctrl.borrow_mut().confirm_replace_earlier(opened);
    }
    let platform = get_text(s.child(ID_PLATFORM));
    let email = get_text(s.child(ID_EMAIL));
    let username = get_text(s.child(ID_USER));
    let field = get_secret(s.child(ID_PASS));
    let fields = EditFields {
        platform: &platform,
        email: &email,
        username: &username,
    };
    app().copy_new(s, fields, field.as_slice());
}

pub(super) fn confirm_leave_edit(s: &Surface) -> bool {
    let asks = app().ctrl.borrow().leave_asks();
    if !asks {
        let opened = app().ctrl.borrow().generation();
        let _ = app().ctrl.borrow_mut().leave_edit(opened);
        return true;
    }
    let page = s.page.get();
    let opened = app().ctrl.borrow().generation();
    if !confirm_modal(
        s.hwnd(),
        "Discard copied password?",
        "Discard the copied password? This destroys the only copy.",
        "Discard",
    ) {
        return false;
    }
    if !app().ctrl.borrow().still_unlocked_since(opened) || s.page.get() != page {
        return false;
    }
    let mut ctrl = app().ctrl.borrow_mut();
    ctrl.confirm_leave_edit(opened);
    let result = ctrl.leave_edit(opened);
    drop(ctrl);
    if let Err(message) = result {
        s.set_message(&message, true);
        return false;
    }
    true
}

pub(super) fn pending_save(s: &Surface) {
    let Some(offer) = app().ctrl.borrow().pending_offer() else {
        s.goto(Page::List);
        return;
    };
    if let Some(expected) = offer.existing {
        let opened = app().ctrl.borrow().generation();
        let name = truncate_display(&offer.platform);
        let msg = if name.is_empty() {
            "Replace the saved password for this account permanently?".to_owned()
        } else {
            format!("Replace the saved password for \"{name}\" permanently?")
        };
        if !confirm_modal(s.hwnd(), "Save unsaved password?", &msg, "Save") {
            return;
        }
        if !app().ctrl.borrow().still_unlocked_since(opened)
            || s.page.get() != Page::PendingPassword
        {
            return;
        }
        let result = app().ctrl.borrow_mut().save_pending(opened, expected);
        match result {
            Ok(()) => {
                s.goto(Page::List);
                app().refresh_other_list(s);
            }
            Err(message) => s.set_message(&message, true),
        }
    } else {
        let result = app().ctrl.borrow_mut().begin_edit_pending();
        match result {
            Ok(offer) => {
                s.goto(Page::Edit(None));
                set_text(s.child(ID_PLATFORM), &offer.platform);
                set_text(s.child(ID_EMAIL), &offer.email);
                set_text(s.child(ID_USER), &offer.username);
            }
            Err(message) => s.set_message(&message, true),
        }
    }
}

pub(super) fn pending_discard(s: &Surface) {
    let opened = app().ctrl.borrow().generation();
    if !confirm_modal(
        s.hwnd(),
        "Discard unsaved password?",
        "Discard the copied password? This destroys the only copy.",
        "Discard",
    ) {
        return;
    }
    if !app().ctrl.borrow().still_unlocked_since(opened) || s.page.get() != Page::PendingPassword {
        return;
    }
    let result = app().ctrl.borrow_mut().discard_pending(opened);
    match result {
        Ok(()) => s.goto(Page::List),
        Err(message) => s.set_message(&message, true),
    }
}
