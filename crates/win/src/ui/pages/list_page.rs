//! Accounts/secrets list page construction, layout, tabs, filters, and row actions.

use super::{
    BUTTON_HEIGHT, FIELD_HEIGHT, ID_ADD, ID_FILTER, ID_FILTER_CLEAR, ID_FILTER_EMAIL,
    ID_FILTER_PLATFORM, ID_FILTER_TAGS, ID_LIST, ID_LOCK, ID_OPEN, ID_SEARCH, ID_SETTINGS,
    ID_STATUS, ID_TAB_ACCOUNTS, ID_TAB_SECRETS, ID_TAGS, report_press,
};
use crate::ui::app::{ListTab, Page, Surface, app, confirm_modal};
use crate::ui::filter_popup;
use crate::ui::kit::*;
use crate::ui::list;
use apocra::{AccountId, SecretId};
use apocra_app::CopyKind;
use apocra_app::filter::{
    BTN_ADD, BTN_ADD_SECRET, BTN_HIDE, BTN_SHOW, BTN_TAB_ACCOUNTS, BTN_TAB_SECRETS,
    COPY_EMAIL_LABEL, COPY_USERNAME_LABEL, RowButton,
};
use apocra_app::text::{delete_confirm_message, delete_secret_confirm_message};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const FILTER_PANEL_H: i32 = 52;

impl Surface {
    fn filter_platform_button_text(&self) -> String {
        let selected = self.list.filter.borrow().platform.clone();
        if selected.is_empty() {
            "Platform: All".to_owned()
        } else {
            format!("Platform: {}", selected.join(", "))
        }
    }

    fn filter_email_button_text(&self) -> String {
        let selected = self.list.filter.borrow().email.clone();
        if selected.is_empty() {
            "Email: All".to_owned()
        } else {
            format!("Email: {}", selected.join(", "))
        }
    }

    fn filter_tag_button_text(&self) -> String {
        let selected = self.list.filter.borrow().tags.clone();
        if selected.is_empty() {
            "Tags: All".to_owned()
        } else {
            let ctrl = app().ctrl.borrow();
            let names: Vec<String> = ctrl
                .tags()
                .iter()
                .filter(|t| selected.contains(&t.id))
                .map(|t| t.name.to_string())
                .collect();
            if names.is_empty() {
                "Tags: All".to_owned()
            } else {
                format!("Tags: {}", names.join(", "))
            }
        }
    }

    pub(super) fn build_list(&self) {
        let tab = self.list.tab.get();
        self.button(
            ID_TAB_ACCOUNTS,
            BTN_TAB_ACCOUNTS,
            if tab == ListTab::Accounts {
                Style::TabActive
            } else {
                Style::Tab
            },
        );
        self.button(
            ID_TAB_SECRETS,
            BTN_TAB_SECRETS,
            if tab == ListTab::Secrets {
                Style::TabActive
            } else {
                Style::Tab
            },
        );
        let search_cue = match tab {
            ListTab::Accounts => "Search accounts",
            ListTab::Secrets => "Search secrets",
        };
        self.field(ID_SEARCH, search_cue, false);
        if self.is_main() {
            let style = if self.list.is_filter_active() {
                Style::IconActive
            } else {
                Style::Icon
            };
            self.button(ID_FILTER, ICON_CHEVRON_DOWN, style);
            self.button(ID_TAGS, "Tags", Style::Outline);
            let add_label = match tab {
                ListTab::Accounts => BTN_ADD,
                ListTab::Secrets => BTN_ADD_SECRET,
            };
            self.button(ID_ADD, add_label, Style::Primary);
            self.button(ID_SETTINGS, "Settings", Style::Outline);

            self.button(
                ID_FILTER_PLATFORM,
                &self.filter_platform_button_text(),
                Style::Outline,
            );
            self.button(
                ID_FILTER_EMAIL,
                &self.filter_email_button_text(),
                Style::Outline,
            );
            self.button(
                ID_FILTER_TAGS,
                &self.filter_tag_button_text(),
                Style::Outline,
            );
            self.button(ID_FILTER_CLEAR, "Clear", Style::Outline);
        }
        self.button(ID_LOCK, "Lock", Style::Outline);
        list::create(self, self.page_hwnd());
        let status = make(
            self.page_hwnd(),
            "STATIC",
            "",
            SS_LEFT | SS_NOPREFIX | SS_ENDELLIPSIS | WS_CLIPSIBLINGS,
            0,
            ID_STATUS,
        );
        Style::Small.apply(status);
        set_font(status, self.font(Style::Small));
        if self.is_popup() {
            self.button(ID_OPEN, "Open window", Style::Outline);
        }
    }

    pub(super) fn layout_list(&self, w: i32, top: i32, body_h: i32) {
        self.list_size.set((w, body_h));
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let margin = d(if self.is_popup() { 16 } else { 24 });
        let tab_h = d(34);
        let tab_bar_h = tab_h + d(12);
        let bar_h = tab_bar_h + d(FIELD_HEIGHT) + d(18);
        let filter_open = self.is_main() && self.list.filter_open.get();
        let total_bar_h = bar_h + if filter_open { d(FILTER_PANEL_H) } else { 0 };

        {
            let mut chrome = self.chrome().borrow_mut();
            chrome.bars.push(RECT {
                left: 0,
                top,
                right: w,
                bottom: top + total_bar_h,
            });
            chrome.dividers.push(RECT {
                left: 0,
                top: top + total_bar_h - 1,
                right: w,
                bottom: top + total_bar_h,
            });
        }

        // Accounts | Secrets joined tabs above the search toolbar.
        let tab_y = top + d(10);
        let tab_w = ((w - margin * 2) / 2).min(d(160)).max(d(88));
        place(self.child(ID_TAB_ACCOUNTS), margin, tab_y, tab_w, tab_h);
        place(
            self.child(ID_TAB_SECRETS),
            margin + tab_w - 1,
            tab_y,
            tab_w + 1,
            tab_h,
        );
        raise_active_tab(self);

        let ctrl_y = top + tab_bar_h + d(6);
        let mut right = w - margin;
        for id in [ID_LOCK, ID_SETTINGS, ID_TAGS, ID_ADD] {
            let c = self.child(id);
            if !c.is_null() {
                let bw = self.button_width(c);
                right -= bw;
                place(c, right, ctrl_y, bw, d(FIELD_HEIGHT));
                right -= d(8);
            }
        }
        let filter_btn = self.child(ID_FILTER);
        if !filter_btn.is_null() {
            let fw = d(FIELD_HEIGHT);
            right -= fw;
            place(filter_btn, right, ctrl_y, fw, d(FIELD_HEIGHT));
            let fstyle = if self.list.is_filter_active() {
                Style::IconActive
            } else {
                Style::Icon
            };
            fstyle.apply(filter_btn);
            set_font(filter_btn, self.font(fstyle));
            invalidate(filter_btn);
            right -= d(4);
        }
        self.place_field(
            self.child(ID_SEARCH),
            margin,
            ctrl_y,
            (right - margin).max(d(120)),
        );

        if self.is_main() {
            let fp = self.child(ID_FILTER_PLATFORM);
            let fe = self.child(ID_FILTER_EMAIL);
            let ft = self.child(ID_FILTER_TAGS);
            let fc = self.child(ID_FILTER_CLEAR);
            let is_secrets = self.list.tab.get() == ListTab::Secrets;
            if filter_open {
                let fy = top + bar_h + d(6);
                let fh = d(FIELD_HEIGHT);
                let gap = d(8);
                let clear_w = self.button_width(fc);
                if is_secrets {
                    show_if_changed(fp, false);
                    show_if_changed(fe, false);
                    let tw = (w - margin * 2 - clear_w - gap).max(d(120));
                    place(ft, margin, fy, tw, fh);
                    show_if_changed(ft, true);
                    place(fc, margin + tw + gap, fy, clear_w, fh);
                    show_if_changed(fc, true);
                } else {
                    let avail = (w - margin * 2 - clear_w - gap * 3).max(d(180));
                    let pw = avail / 3;
                    let ew = avail / 3;
                    let tw = avail - pw - ew;
                    let mut fx = margin;
                    for (c, cw) in [(fp, pw), (fe, ew), (ft, tw)] {
                        place(c, fx, fy, cw, fh);
                        show_if_changed(c, true);
                        fx += cw + gap;
                    }
                    place(fc, fx, fy, clear_w, fh);
                    show_if_changed(fc, true);
                }
            } else {
                for c in [fp, fe, ft, fc] {
                    if !c.is_null() {
                        show_if_changed(c, false);
                    }
                }
            }
        }

        let footer_h = d(BUTTON_HEIGHT);
        let footer_y = top + body_h - footer_h - d(12);
        let open = self.child(ID_OPEN);
        let mut status_right = w - margin;
        if !open.is_null() {
            let bw = self.button_width(open);
            place(open, w - margin - bw, footer_y, bw, footer_h);
            status_right = w - margin - bw - d(8);
        }
        place(
            self.child(ID_STATUS),
            margin,
            footer_y + (footer_h - d(18)) / 2,
            (status_right - margin).max(0),
            d(18),
        );

        let list_top = top + total_bar_h + d(12);
        let list_h = (footer_y - list_top - d(12)).max(0);
        place(
            self.child(ID_LIST),
            margin,
            list_top,
            (w - margin * 2).max(0),
            list_h,
        );
    }
}

fn raise_active_tab(s: &Surface) {
    let id = match s.list.tab.get() {
        ListTab::Accounts => ID_TAB_ACCOUNTS,
        ListTab::Secrets => ID_TAB_SECRETS,
    };
    let btn = s.child(id);
    if !btn.is_null() {
        unsafe {
            SetWindowPos(
                btn,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

pub(super) fn switch_tab(s: &Surface, tab: ListTab) {
    if s.list.tab.get() == tab {
        return;
    }
    filter_popup::close();
    s.mask_revealed();
    s.list.tab.set(tab);
    s.list.top.set(0);
    s.list.copied.set(None);
    s.list.copied_secret.set(None);

    let acc_btn = s.child(ID_TAB_ACCOUNTS);
    let sec_btn = s.child(ID_TAB_SECRETS);
    for (btn, active) in [
        (acc_btn, tab == ListTab::Accounts),
        (sec_btn, tab == ListTab::Secrets),
    ] {
        if !btn.is_null() {
            let style = if active { Style::TabActive } else { Style::Tab };
            style.apply(btn);
            set_font(btn, s.font(style));
            invalidate(btn);
        }
    }
    raise_active_tab(s);

    let search = s.child(ID_SEARCH);
    if !search.is_null() {
        let cue = match tab {
            ListTab::Accounts => "Search accounts",
            ListTab::Secrets => "Search secrets",
        };
        unsafe { SendMessageW(search, EM_SETCUEBANNER, 1, wide(cue).as_ptr() as isize) };
        invalidate(search);
    }
    let add = s.child(ID_ADD);
    if !add.is_null() {
        let label = match tab {
            ListTab::Accounts => BTN_ADD,
            ListTab::Secrets => BTN_ADD_SECRET,
        };
        set_text(add, label);
        invalidate(add);
    }

    let query = get_text(search);
    list::refilter(s, &query);
    s.layout();
}

pub(super) fn on_row_click(s: &'static Surface, id: i32) {
    if s.page.get() != Page::List {
        return;
    }
    let (row, slot) = list::split_row_id(id);
    if s.list.tab.get() == ListTab::Secrets {
        let Some(secret) = list::secret_at(s, row) else {
            return;
        };
        match slot {
            list::SLOT_COPY => {
                report_press(s, RowButton::Copy.label(), Some(&secret));
                app().copy_secret_value(s, secret);
            }
            // Compact rows have no Show (R2).
            list::SLOT_SHOW if !s.list.compact.get() => {
                let already = s
                    .revealed
                    .borrow()
                    .as_ref()
                    .is_some_and(|(rid, _)| *rid == secret);
                if already {
                    report_press(s, BTN_HIDE, Some(&secret));
                    s.mask_revealed();
                } else {
                    report_press(s, BTN_SHOW, Some(&secret));
                    let p = app().platform();
                    // The borrow must end before the list is bound.
                    let revealed = app().ctrl.borrow().reveal_secret(&p, &secret);
                    match revealed {
                        Ok(buf) => {
                            *s.revealed.borrow_mut() = Some((secret, buf));
                            list::bind(s);
                        }
                        Err(msg) => s.set_status(&msg, true),
                    }
                }
            }
            list::SLOT_EDIT => {
                report_press(s, RowButton::Edit.label(), Some(&secret));
                s.goto(Page::EditSecret(Some(secret)));
            }
            list::SLOT_DELETE => {
                report_press(s, RowButton::Delete.label(), Some(&secret));
                delete_secret(s, secret);
            }
            _ => {}
        }
        return;
    }

    let Some(account) = list::account_at(s, row) else {
        return;
    };
    match slot {
        list::SLOT_COPY => {
            report_press(s, RowButton::Copy.label(), Some(&account));
            app().copy_field(s, account, CopyKind::Password);
        }
        list::SLOT_COPY_EMAIL => {
            report_press(s, COPY_EMAIL_LABEL, Some(&account));
            app().copy_field(s, account, CopyKind::Email);
        }
        list::SLOT_COPY_USER => {
            report_press(s, COPY_USERNAME_LABEL, Some(&account));
            app().copy_field(s, account, CopyKind::Username);
        }
        list::SLOT_EDIT => {
            report_press(s, RowButton::Edit.label(), Some(&account));
            app().ctrl.borrow_mut().begin_edit(Some(account));
            s.goto(Page::Edit(Some(account)));
        }
        list::SLOT_DELETE => {
            report_press(s, RowButton::Delete.label(), Some(&account));
            delete_account(s, account);
        }
        _ => {}
    }
}

fn delete_secret(s: &Surface, secret: SecretId) {
    let name = {
        let ctrl = app().ctrl.borrow();
        ctrl.secret(&secret).map(|e| e.name.clone())
    };
    let Some(name) = name else { return };
    let opened = app().ctrl.borrow().generation();
    if !confirm_modal(
        s.hwnd(),
        "Delete secret",
        &delete_secret_confirm_message(name.as_str()),
        "Delete",
    ) || !app().ctrl.borrow().still_unlocked_since(opened)
    {
        return;
    }
    let result = app().ctrl.borrow_mut().delete_secret(&secret);
    match result {
        Ok(true) => {
            s.mask_revealed();
            app().refresh_lists();
        }
        Ok(false) => {}
        Err(message) => s.set_status(&message, true),
    }
}

fn delete_account(s: &Surface, account: AccountId) {
    let name = {
        let ctrl = app().ctrl.borrow();
        ctrl.account(&account).map(|a| a.platform.clone())
    };
    let Some(name) = name else { return };
    let opened = app().ctrl.borrow().generation();
    if !confirm_modal(
        s.hwnd(),
        "Delete account",
        &delete_confirm_message(name.as_str()),
        "Delete",
    ) || !app().ctrl.borrow().still_unlocked_since(opened)
    {
        // The vault may have locked, or even another profile been unlocked.
        return;
    }
    let result = app().ctrl.borrow_mut().delete_account(&account);
    match result {
        Ok(true) => app().refresh_lists(),
        Ok(false) => {}
        Err(message) => s.set_status(&message, true),
    }
}

pub fn refresh_filter_buttons(s: &Surface) {
    list::prune_filter(s);
    let fp = s.child(ID_FILTER_PLATFORM);
    if !fp.is_null() {
        let text = s.filter_platform_button_text();
        if set_text_if_changed(fp, &text) {
            invalidate(fp);
        }
    }
    let fe = s.child(ID_FILTER_EMAIL);
    if !fe.is_null() {
        let text = s.filter_email_button_text();
        if set_text_if_changed(fe, &text) {
            invalidate(fe);
        }
    }
    let ft = s.child(ID_FILTER_TAGS);
    if !ft.is_null() {
        let text = s.filter_tag_button_text();
        if set_text_if_changed(ft, &text) {
            invalidate(ft);
        }
    }
}

pub fn sync_filter_icon(s: &Surface) {
    let filter_btn = s.child(ID_FILTER);
    if !filter_btn.is_null() {
        let fstyle = if s.list.is_filter_active() {
            Style::IconActive
        } else {
            Style::Icon
        };
        if Style::of(filter_btn) != fstyle {
            fstyle.apply(filter_btn);
            set_font(filter_btn, s.font(fstyle));
            invalidate(filter_btn);
        }
    }
}
