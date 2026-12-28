//! Setup, unlock, invalid-vault, and profile setup/lock/removal pages.

use super::{
    BUTTON_HEIGHT, FIELD_HEIGHT, ID_BACK, ID_CONFIRM, ID_CURRENT, ID_ERROR, ID_HINT, ID_LABEL_BASE,
    ID_LEAVE, ID_MASTER, ID_OK, ID_OPEN, ID_PROFILE_ADD, ID_PROFILE_NAME, ID_PROFILE_PICKER,
    ID_PROFILE_REMOVE, ID_START_FRESH, ID_TITLE, Slot, local_stamp, with_wait_cursor,
};
use crate::ui::app::{LOCK_SHIELD_MAIN_PX, LOCK_SHIELD_POPUP_PX, Page, Surface, app};
use crate::ui::kit::*;
use crate::ui::profiles;
use apocra_app::ProfileStatus;
use apocra_app::filter::{BTN_ADD_PROFILE, BTN_DELETE_PROFILE, BTN_OPEN, BTN_REMOVE_PROFILE};
use apocra_app::text::break_long_words;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;

/// Monospace characters that fit across an auth panel.
const PATH_LINE_CHARS: usize = 44;

const HINT_SETUP: &str = "Choose a master password. It encrypts everything you store here. \
     If you forget it, your passwords cannot be recovered.";

impl Surface {
    /// Setup in profiles mode, Add profile and Start fresh share these controls.
    pub(super) fn build_profile_form(&self, page: Page) {
        let replacing = page == Page::AddProfile { replacing: true };
        let first_run = page == Page::Setup;
        let (title, hint) = if first_run {
            ("Welcome to Apocra", HINT_SETUP)
        } else if replacing {
            (
                "Start fresh",
                "Nothing moves until you press Create profile. The invalid file is then set \
                 aside, not deleted.",
            )
        } else {
            (
                "Add profile",
                "Each profile has its own vault and master password. A forgotten master \
                 password cannot be recovered.",
            )
        };
        self.label(ID_TITLE, title, Style::Title);
        self.label(ID_HINT, hint, Style::PanelMuted);
        self.label(ID_LABEL_BASE + 2, "Profile name", Style::PanelLabel);
        let name = self.profile_name_field("Visible before unlocking");
        if replacing {
            let old = app()
                .ctrl
                .borrow()
                .selected_profile()
                .map(|p| (p.id, p.name.clone()));
            if let Some((id, old_name)) = old {
                self.acting_on.set(Some(id));
                set_text(name, &old_name);
            }
        }
        self.label(ID_LABEL_BASE, "Master password", Style::PanelLabel);
        self.field(ID_MASTER, "At least 8 characters", true);
        self.label(
            ID_LABEL_BASE + 1,
            "Confirm master password",
            Style::PanelLabel,
        );
        self.field(ID_CONFIRM, "", true);
        self.label(ID_ERROR, "", Style::PanelError);
        self.button(ID_OK, "Create profile", Style::Primary);
        if !first_run {
            self.button(ID_BACK, "Cancel", Style::Outline);
        }
    }

    pub(super) fn build_remove_profile(&self) {
        let target = app()
            .ctrl
            .borrow()
            .selected_profile()
            .map(|p| (p.id, p.name.clone()));
        let (id, name) = target.map_or((None, String::new()), |(id, n)| (Some(id), n));
        self.acting_on.set(id);
        let name = break_long_words(&name);
        self.label(ID_TITLE, BTN_REMOVE_PROFILE, Style::Title);
        self.label(
            ID_HINT,
            &format!(
                "This does not recover a forgotten password. \"{name}\" is moved to \
                 the removed folder in the data directory, not erased."
            ),
            Style::PanelMuted,
        );
        self.label(
            ID_LABEL_BASE,
            "Type the profile's name to remove it",
            Style::PanelLabel,
        );
        self.profile_name_field("");
        self.label(ID_ERROR, "", Style::PanelError);
        self.button(ID_OK, BTN_REMOVE_PROFILE, Style::Danger);
        self.button(ID_BACK, "Cancel", Style::Outline);
    }

    pub(super) fn build_delete_profile(&self) {
        let name = app()
            .ctrl
            .borrow()
            .selected_profile()
            .map(|p| break_long_words(&p.name))
            .unwrap_or_default();
        self.label(ID_TITLE, BTN_DELETE_PROFILE, Style::Title);
        self.label(
            ID_HINT,
            &format!(
                "\"{name}\" and everything in it will be erased permanently. \
                 This can't be undone."
            ),
            Style::PanelMuted,
        );
        self.label(ID_LABEL_BASE, "Master password", Style::PanelLabel);
        self.field(ID_CURRENT, "", true);
        self.label(ID_ERROR, "", Style::PanelError);
        self.button(ID_OK, BTN_DELETE_PROFILE, Style::Danger);
        self.button(ID_BACK, "Cancel", Style::Outline);
    }

    pub(super) fn build_setup(&self) {
        self.label(ID_TITLE, "Welcome to Apocra", Style::Title);
        self.label(ID_HINT, HINT_SETUP, Style::PanelMuted);
        self.label(ID_LABEL_BASE, "Master password", Style::PanelLabel);
        self.field(ID_MASTER, "At least 8 characters", true);
        self.label(
            ID_LABEL_BASE + 1,
            "Confirm master password",
            Style::PanelLabel,
        );
        self.field(ID_CONFIRM, "", true);
        self.label(ID_ERROR, "", Style::PanelError);
        self.button(ID_OK, "Create vault", Style::Primary);
    }

    pub(super) fn build_profile_lock_screen(&self, status: ProfileStatus) {
        self.label(ID_TITLE, "Apocra is locked", Style::Title);
        self.label(ID_LABEL_BASE + 1, "Profile", Style::PanelLabel);
        let picker = self.dropdown_combo(ID_PROFILE_PICKER);
        profiles::fill_picker(self, picker);
        // Only the popup gets here with these: main shows their own pages.
        let cannot_unlock = match &status {
            ProfileStatus::Invalid { newer: true } => {
                Some("Made by a newer version. Update Apocra.")
            }
            ProfileStatus::Invalid { newer: false } => Some("This profile's vault is invalid."),
            ProfileStatus::NoProfiles => Some("Open the window to create a profile."),
            ProfileStatus::Ready | ProfileStatus::Failed(_) => None,
        };
        if let Some(message) = cannot_unlock {
            self.label(ID_ERROR, message, Style::PanelError);
        } else {
            self.label(ID_LABEL_BASE, "Master password", Style::PanelLabel);
            self.field(ID_MASTER, "Master password", true);
            let message = match &status {
                ProfileStatus::Failed(message) => message.as_str(),
                _ => "",
            };
            self.label(ID_ERROR, message, Style::PanelError);
            self.button(ID_OK, "Unlock", Style::Primary);
        }
        if self.is_popup() {
            self.button(ID_OPEN, BTN_OPEN, Style::Outline);
        } else {
            self.button(ID_PROFILE_ADD, BTN_ADD_PROFILE, Style::Outline);
            self.button(ID_PROFILE_REMOVE, BTN_REMOVE_PROFILE, Style::Danger);
        }
        if app().is_unlocking() {
            for id in [ID_OK, ID_PROFILE_PICKER, ID_PROFILE_ADD, ID_PROFILE_REMOVE] {
                let control = self.child(id);
                if !control.is_null() {
                    unsafe { EnableWindow(control, 0) };
                }
            }
        }
    }

    pub(super) fn build_unlock(&self) {
        self.label(ID_TITLE, "Apocra is locked", Style::Title);
        self.label(ID_LABEL_BASE, "Master password", Style::PanelLabel);
        self.field(ID_MASTER, "Master password", true);
        self.label(ID_ERROR, "", Style::PanelError);
        self.button(ID_OK, "Unlock", Style::Primary);
        if self.is_popup() {
            self.button(ID_OPEN, "Open window", Style::Outline);
        }
    }

    pub(super) fn build_invalid(&self, newer: bool) {
        let path = app().vault_path().display().to_string();
        let profile = app()
            .ctrl
            .borrow()
            .selected_profile()
            .map(|p| p.name.clone());
        // A profile's path is long and has nowhere to break.
        let path = match &profile {
            Some(_) => wrap_path(&path, PATH_LINE_CHARS),
            None => path,
        };
        self.label(
            ID_TITLE,
            if newer {
                "Made by a newer version. Update Apocra."
            } else {
                "This vault file is invalid"
            },
            Style::Title,
        );
        if let Some(name) = &profile {
            self.label(
                ID_LABEL_BASE,
                &format!("Profile: {}", break_long_words(name)),
                Style::PanelLabel,
            );
        }
        self.label(ID_HINT, &path, Style::PanelMono);
        self.label(ID_ERROR, "", Style::PanelError);
        if !newer {
            self.button(ID_START_FRESH, "Start fresh", Style::Primary);
        }
        self.button(ID_LEAVE, "Leave", Style::Outline);
    }

    pub(super) fn layout_profile_form(&self, w: i32, top: i32, body_h: i32, first_run: bool) {
        let slots: &[Slot] = if first_run {
            &[
                Slot::Text(ID_HINT),
                Slot::Gap(16),
                Slot::Text(ID_LABEL_BASE + 2),
                Slot::Gap(6),
                Slot::Field(ID_PROFILE_NAME),
                Slot::Gap(12),
                Slot::Text(ID_LABEL_BASE),
                Slot::Gap(6),
                Slot::Field(ID_MASTER),
                Slot::Gap(12),
                Slot::Text(ID_LABEL_BASE + 1),
                Slot::Gap(6),
                Slot::Field(ID_CONFIRM),
                Slot::Error(ID_ERROR),
                Slot::Buttons(&[ID_OK]),
            ]
        } else {
            &[
                Slot::Text(ID_HINT),
                Slot::Gap(16),
                Slot::Text(ID_LABEL_BASE + 2),
                Slot::Gap(6),
                Slot::Field(ID_PROFILE_NAME),
                Slot::Gap(12),
                Slot::Text(ID_LABEL_BASE),
                Slot::Gap(6),
                Slot::Field(ID_MASTER),
                Slot::Gap(12),
                Slot::Text(ID_LABEL_BASE + 1),
                Slot::Gap(6),
                Slot::Field(ID_CONFIRM),
                Slot::Error(ID_ERROR),
                Slot::Buttons(&[ID_OK, ID_BACK]),
            ]
        };
        self.layout_auth(w, top, body_h, slots);
    }

    pub(super) fn layout_profile_lock_screen(&self, w: i32, top: i32, body_h: i32) {
        let slots: &[Slot] = if self.child(ID_MASTER).is_null() {
            &[
                Slot::Text(ID_LABEL_BASE + 1),
                Slot::Gap(6),
                Slot::Combo(ID_PROFILE_PICKER),
                Slot::Error(ID_ERROR),
                Slot::Buttons(&[ID_OPEN]),
            ]
        } else if self.is_popup() {
            &[
                Slot::Text(ID_LABEL_BASE + 1),
                Slot::Gap(6),
                Slot::Combo(ID_PROFILE_PICKER),
                Slot::Gap(12),
                Slot::Text(ID_LABEL_BASE),
                Slot::Gap(6),
                Slot::Field(ID_MASTER),
                Slot::Error(ID_ERROR),
                Slot::Buttons(&[ID_OK, ID_OPEN]),
            ]
        } else {
            &[
                Slot::Text(ID_LABEL_BASE + 1),
                Slot::Gap(6),
                Slot::Combo(ID_PROFILE_PICKER),
                Slot::Gap(12),
                Slot::Text(ID_LABEL_BASE),
                Slot::Gap(6),
                Slot::Field(ID_MASTER),
                Slot::Error(ID_ERROR),
                Slot::Buttons(&[ID_OK]),
                Slot::Gap(12),
                Slot::Buttons(&[ID_PROFILE_ADD, ID_PROFILE_REMOVE]),
            ]
        };
        self.layout_auth(w, top, body_h, slots);
    }

    pub(super) fn layout_remove_profile(&self, w: i32, top: i32, body_h: i32) {
        self.layout_panel_form(
            w,
            top,
            body_h,
            &[
                Slot::Text(ID_HINT),
                Slot::Gap(12),
                Slot::Text(ID_LABEL_BASE),
                Slot::Gap(6),
                Slot::Field(ID_PROFILE_NAME),
                Slot::Error(ID_ERROR),
                Slot::Buttons(&[ID_OK, ID_BACK]),
            ],
        );
    }

    pub(super) fn layout_delete_profile(&self, w: i32, top: i32, body_h: i32) {
        self.layout_panel_form(
            w,
            top,
            body_h,
            &[
                Slot::Text(ID_HINT),
                Slot::Gap(12),
                Slot::Text(ID_LABEL_BASE),
                Slot::Gap(6),
                Slot::Field(ID_CURRENT),
                Slot::Error(ID_ERROR),
                Slot::Buttons(&[ID_OK, ID_BACK]),
            ],
        );
    }

    pub(super) fn layout_setup(&self, w: i32, top: i32, body_h: i32) {
        self.layout_auth(
            w,
            top,
            body_h,
            &[
                Slot::Text(ID_HINT),
                Slot::Gap(16),
                Slot::Text(ID_LABEL_BASE),
                Slot::Gap(6),
                Slot::Field(ID_MASTER),
                Slot::Gap(12),
                Slot::Text(ID_LABEL_BASE + 1),
                Slot::Gap(6),
                Slot::Field(ID_CONFIRM),
                Slot::Error(ID_ERROR),
                Slot::Buttons(&[ID_OK]),
            ],
        );
    }

    pub(super) fn layout_unlock(&self, w: i32, top: i32, body_h: i32) {
        self.layout_auth(
            w,
            top,
            body_h,
            &[
                Slot::Text(ID_LABEL_BASE),
                Slot::Gap(6),
                Slot::Field(ID_MASTER),
                Slot::Error(ID_ERROR),
                Slot::Buttons(&[ID_OK, ID_OPEN]),
            ],
        );
    }

    pub(super) fn layout_invalid(&self, w: i32, top: i32, body_h: i32, newer: bool) {
        if !self.child(ID_LABEL_BASE).is_null() {
            self.layout_auth(
                w,
                top,
                body_h,
                if newer {
                    &[
                        Slot::Text(ID_LABEL_BASE),
                        Slot::Gap(8),
                        Slot::Text(ID_HINT),
                        Slot::Gap(12),
                        Slot::Text(ID_ERROR),
                        Slot::Gap(12),
                        Slot::Buttons(&[ID_LEAVE]),
                    ]
                } else {
                    &[
                        Slot::Text(ID_LABEL_BASE),
                        Slot::Gap(8),
                        Slot::Text(ID_HINT),
                        Slot::Gap(12),
                        Slot::Text(ID_ERROR),
                        Slot::Gap(12),
                        Slot::Buttons(&[ID_START_FRESH, ID_LEAVE]),
                    ]
                },
            );
        } else {
            self.layout_auth(
                w,
                top,
                body_h,
                if newer {
                    &[
                        Slot::Text(ID_HINT),
                        Slot::Gap(12),
                        Slot::Text(ID_ERROR),
                        Slot::Gap(12),
                        Slot::Buttons(&[ID_LEAVE]),
                    ]
                } else {
                    &[
                        Slot::Text(ID_HINT),
                        Slot::Gap(12),
                        Slot::Text(ID_ERROR),
                        Slot::Gap(12),
                        Slot::Buttons(&[ID_START_FRESH, ID_LEAVE]),
                    ]
                },
            );
        }
    }

    fn layout_auth(&self, w: i32, top: i32, body_h: i32, slots: &[Slot]) {
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let margin = d(if self.is_popup() { 16 } else { 24 });
        let panel_pad = d(20);
        let panel_w = (w - margin * 2).min(d(420));
        let inner_w = (panel_w - panel_pad * 2).max(0);
        let panel_x = (w - panel_w) / 2;
        let inner_x = panel_x + panel_pad;

        let slot_h = |slot: &Slot| -> i32 {
            match slot {
                Slot::Gap(g) => d(*g),
                Slot::Text(id) => text_height(
                    self.child(*id),
                    inner_w,
                    self.font(Style::of(self.child(*id))),
                ),
                Slot::Error(id) => {
                    let h = text_height(
                        self.child(*id),
                        inner_w,
                        self.font(Style::of(self.child(*id))),
                    );
                    if h > 0 { d(10) + h + d(12) } else { d(12) }
                }
                Slot::Field(_)
                | Slot::FieldWith(..)
                | Slot::Combo(_)
                | Slot::TagRow
                | Slot::LevelRow => d(FIELD_HEIGHT),
                Slot::Buttons(_) => d(BUTTON_HEIGHT),
            }
        };

        let shield_s = if self.is_popup() {
            d(LOCK_SHIELD_POPUP_PX)
        } else {
            d(LOCK_SHIELD_MAIN_PX)
        };
        let title_h = text_height(self.child(ID_TITLE), panel_w, self.font(Style::Title));
        let panel_content_h: i32 = slots.iter().map(slot_h).sum();
        let panel_h = panel_content_h + panel_pad * 2;
        let total_h = shield_s + d(12) + title_h + d(20) + panel_h;
        let start_y = top + ((body_h - total_h) / 2).max(margin);

        self.chrome().borrow_mut().shield_rect = Some(RECT {
            left: (w - shield_s) / 2,
            top: start_y,
            right: (w + shield_s) / 2,
            bottom: start_y + shield_s,
        });

        let title = self.child(ID_TITLE);
        let tw = (text_width(title, self.font(Style::Title)) + d(12)).min(panel_w);
        let title_y = start_y + shield_s + d(12);
        place(
            title,
            auth_title_x(w, tw, dpi, self.page.get()),
            title_y,
            tw,
            title_h,
        );

        let panel_y = title_y + title_h + d(20);
        self.chrome().borrow_mut().panels.push(RECT {
            left: panel_x,
            top: panel_y,
            right: panel_x + panel_w,
            bottom: panel_y + panel_h,
        });

        let mut y = panel_y + panel_pad;
        for slot in slots {
            let sh = slot_h(slot);
            match slot {
                Slot::Gap(_) => {}
                Slot::Text(id) => place(self.child(*id), inner_x, y, inner_w, sh),
                Slot::Error(id) => {
                    let h = text_height(
                        self.child(*id),
                        inner_w,
                        self.font(Style::of(self.child(*id))),
                    );
                    if h > 0 {
                        place(self.child(*id), inner_x, y + d(10), inner_w, h);
                    } else {
                        place(self.child(*id), inner_x, y, inner_w, 0);
                    }
                }
                Slot::Field(id) => self.place_field(self.child(*id), inner_x, y, inner_w),
                Slot::Combo(id) => self.place_combo(self.child(*id), inner_x, y, inner_w),
                Slot::FieldWith(id, side) => {
                    let side_w = d(72);
                    self.place_field(self.child(*id), inner_x, y, inner_w - side_w - d(8));
                    place(self.child(*side), inner_x + inner_w - side_w, y, side_w, sh);
                }
                Slot::TagRow => {
                    let gap = d(8);
                    let add_w = d(56);
                    let new_w = d(124);
                    let pick_w = (inner_w - add_w - new_w - gap * 2).max(d(100));
                    place(self.child(super::ID_TAG_PICK), inner_x, y, pick_w, sh);
                    let new_x = inner_x + pick_w + gap;
                    self.place_field(self.child(super::ID_TAG_NEW), new_x, y, new_w);
                    place(
                        self.child(super::ID_TAG_ADD),
                        new_x + new_w + gap,
                        y,
                        add_w,
                        sh,
                    );
                }
                Slot::LevelRow => {
                    let cw = inner_w / 3;
                    place(self.child(super::ID_SECRET_VISIBLE), inner_x, y, cw, sh);
                    place(
                        self.child(super::ID_SECRET_HIDDEN),
                        inner_x + cw - 1,
                        y,
                        cw + 1,
                        sh,
                    );
                    place(
                        self.child(super::ID_SECRET_SECRET),
                        inner_x + cw * 2 - 1,
                        y,
                        inner_w - cw * 2 + 1,
                        sh,
                    );
                }
                Slot::Buttons(ids) => {
                    let mut bx = inner_x;
                    for id in *ids {
                        let c = self.child(*id);
                        if !c.is_null() && shown(c) {
                            let bw = if *ids == [ID_OK] {
                                inner_w
                            } else {
                                self.button_width(c)
                            };
                            place(c, bx, y, bw, sh);
                            bx += bw + d(8);
                        }
                    }
                }
            }
            y += sh;
        }
    }
}

pub(super) fn start_fresh(s: &Surface) {
    let stamp = local_stamp();
    match apocra::vault::set_aside(&app().vault_path(), &stamp) {
        Ok(_) => s.goto(Page::Setup),
        Err(e) => s.set_message(&e.to_string(), true),
    }
}

pub(super) fn create_vault(s: &'static Surface) {
    let master = get_secret(s.child(ID_MASTER));
    let confirm = get_secret(s.child(ID_CONFIRM));
    let path = app().vault_path();
    let result = with_wait_cursor(|| {
        app()
            .ctrl
            .borrow_mut()
            .create_vault(&path, master.as_slice(), confirm.as_slice())
    });
    match result {
        Ok(()) => app().on_unlocked(),
        Err(message) => s.set_message(&message, true),
    }
}

/// Breaks a path into lines, as a static control only wraps at spaces.
fn wrap_path(path: &str, width: usize) -> String {
    let chars: Vec<char> = path.chars().collect();
    chars
        .chunks(width.max(1))
        .map(|line| line.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn auth_title_x(window_width: i32, title_width: i32, dpi: i32, page: Page) -> i32 {
    let unlock_offset = if matches!(page, Page::Unlock) {
        scale(10, dpi)
    } else {
        0
    };
    (window_width - title_width) / 2 + unlock_offset
}

#[cfg(test)]
mod wrap_path_tests {
    use super::wrap_path;

    #[test]
    fn long_paths_break_into_lines_without_losing_anything() {
        assert_eq!(wrap_path("C:\\short", 44), "C:\\short");
        assert_eq!(wrap_path("abcdefg", 3), "abc\ndef\ng");
        let long = format!("C:\\{}\\vault.db", "\u{65E5}".repeat(70));
        let wrapped = wrap_path(&long, 44);
        assert!(wrapped.lines().all(|line| line.chars().count() <= 44));
        assert_eq!(wrapped.replace('\n', ""), long);
    }
}

#[cfg(test)]
mod auth_title_tests {
    use super::{Page, auth_title_x};

    #[test]
    fn only_unlock_heading_shifts_right_by_ten_dpi_scaled_pixels() {
        assert_eq!(auth_title_x(400, 100, 96, Page::Unlock), 160);
        assert_eq!(auth_title_x(400, 100, 96, Page::Setup), 150);
        assert_eq!(auth_title_x(400, 100, 144, Page::Unlock), 165);
    }
}
