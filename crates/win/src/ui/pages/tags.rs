//! Tags management page construction, layout, selection, save, and delete actions.

use super::{
    BUTTON_HEIGHT, FIELD_HEIGHT, ID_BACK, ID_ERROR, ID_LABEL_BASE, ID_TAG_DELETE, ID_TAG_NAME,
    ID_TAG_SAVE, ID_TAGS_LIST, ID_TAGS_SEARCH, ID_TITLE,
};
use crate::ui::app::{Surface, app, confirm_modal};
use crate::ui::kit::*;
use apocra::query::normalise;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

impl Surface {
    pub(super) fn build_tags(&self) {
        self.label(ID_TITLE, "Tags", Style::Title);
        self.field(ID_TAGS_SEARCH, "Search tags", false);
        let lb = unsafe {
            CreateWindowExW(
                0,
                wide("LISTBOX").as_ptr(),
                wide("").as_ptr(),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_BORDER
                    | WS_VSCROLL
                    | WS_TABSTOP
                    | WS_CLIPSIBLINGS
                    | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32,
                0,
                0,
                0,
                0,
                self.page_hwnd(),
                ID_TAGS_LIST as usize as HMENU,
                hinstance(),
                std::ptr::null(),
            )
        };
        Style::PanelStrong.apply(lb);
        set_font(lb, self.font(Style::Body));
        app().theme.borrow().style_control(lb, "DarkMode_Explorer");

        self.label(ID_LABEL_BASE, "Tag name", Style::PanelLabel);
        self.field(ID_TAG_NAME, "1–32 characters", false);
        self.button(ID_TAG_SAVE, "Add", Style::Primary);
        self.button(ID_TAG_DELETE, "Delete", Style::Danger);
        self.label(ID_ERROR, "", Style::PanelError);
        self.button(ID_BACK, "Back", Style::Outline);
        populate_tags_list(self);
    }

    pub(super) fn layout_tags(&self, w: i32, top: i32, body_h: i32) {
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let margin = d(24);
        let panel_pad = d(20);
        let panel_w = (w - margin * 2).min(d(480));
        let inner_w = (panel_w - panel_pad * 2).max(0);
        let panel_x = (w - panel_w) / 2;
        let inner_x = panel_x + panel_pad;

        let title = self.child(ID_TITLE);
        let title_h = text_height(title, panel_w, self.font(Style::Title));
        place(title, panel_x, top + margin, panel_w, title_h);

        let panel_y = top + margin + title_h + d(16);
        let panel_h = (body_h - margin * 2 - title_h - d(16)).max(d(280));
        self.chrome().borrow_mut().panels.push(RECT {
            left: panel_x,
            top: panel_y,
            right: panel_x + panel_w,
            bottom: panel_y + panel_h,
        });

        let back_h = d(BUTTON_HEIGHT);
        let err_h =
            text_height(self.child(ID_ERROR), inner_w, self.font(Style::PanelError)).max(d(18));
        let row_h = d(FIELD_HEIGHT);
        let lbl_h = d(18);
        let search_h = d(FIELD_HEIGHT);
        let bottom_area = lbl_h + d(6) + row_h + d(10) + err_h + d(10) + back_h + panel_pad;
        let list_h = (panel_h - panel_pad - search_h - d(8) - bottom_area - d(12)).max(d(80));

        let search_y = panel_y + panel_pad;
        self.place_field(self.child(ID_TAGS_SEARCH), inner_x, search_y, inner_w);
        let lb_y = search_y + search_h + d(8);
        place(self.child(ID_TAGS_LIST), inner_x, lb_y, inner_w, list_h);

        let mut y = lb_y + list_h + d(12);
        place(self.child(ID_LABEL_BASE), inner_x, y, inner_w, lbl_h);
        y += lbl_h + d(6);

        let del_w = self.button_width(self.child(ID_TAG_DELETE));
        let save_w = self.button_width(self.child(ID_TAG_SAVE));
        let gap = d(8);
        let field_w = (inner_w - del_w - save_w - gap * 2).max(d(100));
        self.place_field(self.child(ID_TAG_NAME), inner_x, y, field_w);
        place(
            self.child(ID_TAG_SAVE),
            inner_x + field_w + gap,
            y,
            save_w,
            row_h,
        );
        place(
            self.child(ID_TAG_DELETE),
            inner_x + field_w + gap + save_w + gap,
            y,
            del_w,
            row_h,
        );
        y += row_h + d(10);

        place(self.child(ID_ERROR), inner_x, y, inner_w, err_h);
        y += err_h + d(10);

        let back = self.child(ID_BACK);
        place(back, inner_x, y, self.button_width(back), back_h);
    }
}

pub fn populate_tags_list(s: &Surface) {
    let lb = s.child(ID_TAGS_LIST);
    if lb.is_null() {
        return;
    }
    unsafe { SendMessageW(lb, LB_RESETCONTENT, 0, 0) };
    let selected = s.selected_tag.get();
    let search = s.child(ID_TAGS_SEARCH);
    let needle = if search.is_null() {
        String::new()
    } else {
        normalise(&get_text(search))
    };
    let entries: Vec<(String, apocra::TagId)> = {
        let ctrl = app().ctrl.borrow();
        let accounts = ctrl.accounts();
        let secrets = ctrl.secrets();
        ctrl.tags()
            .iter()
            .filter(|tag| needle.is_empty() || normalise(&tag.name).contains(&needle))
            .map(|tag| {
                let count = accounts.iter().filter(|a| a.tags.contains(&tag.id)).count()
                    + secrets
                        .iter()
                        .filter(|sec| sec.tags.contains(&tag.id))
                        .count();
                (format!("{} ({count})", tag.name.as_str()), tag.id)
            })
            .collect()
    };
    let mut ids = Vec::with_capacity(entries.len());
    let mut sel_idx: Option<usize> = None;
    for (line, id) in entries {
        unsafe { SendMessageW(lb, LB_ADDSTRING, 0, wide(&line).as_ptr() as isize) };
        if selected == Some(id) {
            sel_idx = Some(ids.len());
        }
        ids.push(id);
    }
    *s.tag_ids.borrow_mut() = ids;
    if let Some(idx) = sel_idx {
        unsafe { SendMessageW(lb, LB_SETCURSEL, idx, 0) };
        set_text(s.child(ID_TAG_SAVE), "Rename");
    } else {
        s.selected_tag.set(None);
        set_text(s.child(ID_TAG_SAVE), "Add");
    }
    invalidate(s.child(ID_TAG_SAVE));
}

pub(super) fn on_tag_selected(s: &Surface) {
    let lb = s.child(ID_TAGS_LIST);
    if lb.is_null() {
        return;
    }
    let idx = unsafe { SendMessageW(lb, LB_GETCURSEL, 0, 0) };
    let tag_id = if idx >= 0 {
        s.tag_ids.borrow().get(idx as usize).copied()
    } else {
        None
    };
    s.selected_tag.set(tag_id);
    if let Some(id) = tag_id {
        let name = app()
            .ctrl
            .borrow()
            .tags()
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.name.to_string());
        if let Some(name) = name {
            set_text(s.child(ID_TAG_NAME), &name);
        }
        set_text(s.child(ID_TAG_SAVE), "Rename");
    } else {
        set_text(s.child(ID_TAG_NAME), "");
        set_text(s.child(ID_TAG_SAVE), "Add");
    }
    invalidate(s.child(ID_TAG_SAVE));
}

pub(super) fn save_tag(s: &Surface) {
    let name = get_text(s.child(ID_TAG_NAME));
    let trimmed = name.trim();
    let result = if let Some(id) = s.selected_tag.get() {
        app()
            .ctrl
            .borrow_mut()
            .rename_tag(&id, trimmed)
            .map(|()| Some(id))
    } else {
        app().ctrl.borrow_mut().add_tag(trimmed).map(Some)
    };
    match result {
        Ok(_) => {
            s.selected_tag.set(None);
            set_text(s.child(ID_TAG_NAME), "");
            s.set_message("", false);
            populate_tags_list(s);
        }
        Err(message) => s.set_message(&message, true),
    }
}

pub(super) fn delete_tag(s: &Surface) {
    let Some(id) = s.selected_tag.get() else {
        return;
    };
    let name = app()
        .ctrl
        .borrow()
        .tags()
        .iter()
        .find(|t| t.id == id)
        .map(|t| t.name.to_string());
    let Some(name) = name else { return };
    let opened = app().ctrl.borrow().generation();
    if !confirm_modal(
        s.hwnd(),
        "Delete tag",
        &format!(
            "Delete tag \"{name}\"? It will be removed from all accounts and secrets. \
             No entry is deleted."
        ),
        "Delete",
    ) || !app().ctrl.borrow().still_unlocked_since(opened)
    {
        return;
    }
    let result = app().ctrl.borrow_mut().delete_tag(&id);
    match result {
        Ok(()) => {
            s.selected_tag.set(None);
            set_text(s.child(ID_TAG_NAME), "");
            s.set_message("", false);
            populate_tags_list(s);
        }
        Err(message) => s.set_message(&message, true),
    }
}
