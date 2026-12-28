//! CSV import page construction, layout, file selection, preview, confirm, and cleanup.

use super::{
    BUTTON_HEIGHT, ID_BACK, ID_ERROR, ID_HINT, ID_IMPORT_CHOOSE, ID_IMPORT_CODE, ID_IMPORT_CONFIRM,
    ID_IMPORT_DELETE, ID_IMPORT_DETAIL, ID_IMPORT_KEEP, ID_IMPORT_LIST, ID_IMPORT_WARN, ID_TITLE,
    focus,
};
use crate::ui::app::{ImportPhase, Page, SettingsSection, Surface, app};
use crate::ui::kit::*;
use apocra::observe::{self, Event};
use apocra::{MAX_IMPORT_BYTES, SecretBuf};
use apocra_app::filter::{BTN_CHOOSE_FILE, BTN_DELETE_FILE, BTN_IMPORT, BTN_KEEP_FILE};
use std::io::Read;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

impl Surface {
    pub(super) fn build_import(&self) {
        self.label(ID_TITLE, "Import from CSV", Style::Title);
        self.label(ID_HINT, "Expected header line:", Style::PanelMuted);
        self.label(
            ID_IMPORT_CODE,
            "platform,email,username,password",
            Style::PanelMono,
        );
        self.label(
            ID_IMPORT_WARN,
            "Warning: CSV files store passwords in plain text. \
             Apocra cannot protect the file on disk.",
            Style::PanelMuted,
        );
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
                    | LBS_NOINTEGRALHEIGHT as u32,
                0,
                0,
                0,
                0,
                self.page_hwnd(),
                ID_IMPORT_LIST as usize as HMENU,
                hinstance(),
                std::ptr::null(),
            )
        };
        Style::PanelStrong.apply(lb);
        set_font(lb, self.font(Style::Body));
        app().theme.borrow().style_control(lb, "DarkMode_Explorer");

        self.label(ID_IMPORT_DETAIL, "", Style::PanelLabel);
        self.label(ID_ERROR, "", Style::PanelError);
        self.button(ID_IMPORT_CHOOSE, BTN_CHOOSE_FILE, Style::Primary);
        self.button(ID_IMPORT_CONFIRM, BTN_IMPORT, Style::Primary);
        self.button(ID_IMPORT_DELETE, BTN_DELETE_FILE, Style::Danger);
        self.button(ID_IMPORT_KEEP, BTN_KEEP_FILE, Style::Primary);
        self.button(ID_BACK, "Cancel", Style::Outline);
        sync_import_ui(self);
    }

    pub(super) fn layout_import(&self, w: i32, top: i32, body_h: i32) {
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let margin = d(24);
        let panel_pad = d(20);
        let panel_w = (w - margin * 2).min(d(520));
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

        let hint = self.child(ID_HINT);
        let hint_h = text_height(hint, inner_w, self.font(Style::PanelMuted));
        let detail = self.child(ID_IMPORT_DETAIL);
        let detail_h = text_height(detail, inner_w, self.font(Style::PanelLabel));
        let err = self.child(ID_ERROR);
        let err_h = text_height(err, inner_w, self.font(Style::of(err)));
        let btn_h = d(BUTTON_HEIGHT);

        let mut y = panel_y + panel_pad;
        place(hint, inner_x, y, inner_w, hint_h);
        y += hint_h + d(4);
        let code = self.child(ID_IMPORT_CODE);
        let code_h = text_height(code, inner_w, self.font(Style::PanelMono));
        place(code, inner_x, y, inner_w, code_h);
        y += code_h + d(4);
        let warn = self.child(ID_IMPORT_WARN);
        let warn_h = text_height(warn, inner_w, self.font(Style::PanelMuted));
        place(warn, inner_x, y, inner_w, warn_h);
        y += warn_h + d(12);

        if detail_h > 0 {
            place(detail, inner_x, y, inner_w, detail_h);
            y += detail_h + d(10);
        } else {
            place(detail, inner_x, y, inner_w, 0);
        }

        let btn_y = panel_y + panel_h - panel_pad - btn_h;
        let err_top = if err_h > 0 {
            btn_y - d(12) - err_h
        } else {
            btn_y
        };
        place(err, inner_x, err_top, inner_w, err_h);

        let lb = self.child(ID_IMPORT_LIST);
        if shown(lb) {
            let lb_h = (err_top - y - d(12)).max(d(80));
            place(lb, inner_x, y, inner_w, lb_h);
        } else {
            place(lb, inner_x, y, inner_w, 0);
        }

        let mut bx = inner_x;
        for id in [
            ID_IMPORT_CHOOSE,
            ID_IMPORT_CONFIRM,
            ID_IMPORT_KEEP,
            ID_IMPORT_DELETE,
            ID_BACK,
        ] {
            let c = self.child(id);
            if !c.is_null() && shown(c) {
                let bw = self.button_width(c);
                place(c, bx, btn_y, bw, btn_h);
                bx += bw + d(8);
            }
        }
    }
}

pub(super) fn on_ok(s: &Surface) {
    // The borrow must end first: each action borrows it mutably.
    let action = match &*s.import_state.borrow() {
        ImportPhase::Idle | ImportPhase::Problems { .. } => ID_IMPORT_CHOOSE,
        ImportPhase::Preview { .. } => ID_IMPORT_CONFIRM,
        ImportPhase::Done { .. } => ID_IMPORT_KEEP,
    };
    match action {
        ID_IMPORT_CHOOSE => choose_import_file(s),
        ID_IMPORT_CONFIRM => confirm_import(s),
        _ => s.goto(Page::Settings(SettingsSection::General)),
    }
}

fn sync_import_ui(s: &Surface) {
    let lb = s.child(ID_IMPORT_LIST);
    let detail = s.child(ID_IMPORT_DETAIL);
    let err = s.child(ID_ERROR);
    let choose = s.child(ID_IMPORT_CHOOSE);
    let confirm = s.child(ID_IMPORT_CONFIRM);
    let del = s.child(ID_IMPORT_DELETE);
    let keep = s.child(ID_IMPORT_KEEP);
    let back = s.child(ID_BACK);
    if lb.is_null() {
        return;
    }

    unsafe { SendMessageW(lb, LB_RESETCONTENT, 0, 0) };
    let add_line = |line: &str| unsafe {
        SendMessageW(lb, LB_ADDSTRING, 0, wide(line).as_ptr() as isize);
    };

    struct ImportUi {
        show_lb: bool,
        show_choose: bool,
        show_confirm: bool,
        show_del: bool,
        show_keep: bool,
        detail: String,
        err_style: Style,
        err_text: String,
        back_text: &'static str,
        lines: Vec<String>,
    }

    let ui = {
        match &*s.import_state.borrow() {
            ImportPhase::Idle => ImportUi {
                show_lb: false,
                show_choose: true,
                show_confirm: false,
                show_del: false,
                show_keep: false,
                detail: String::new(),
                err_style: Style::PanelError,
                err_text: String::new(),
                back_text: "Cancel",
                lines: Vec::new(),
            },
            ImportPhase::Problems { total, lines } => ImportUi {
                show_lb: true,
                show_choose: true,
                show_confirm: false,
                show_del: false,
                show_keep: false,
                detail: format!("Found {total} problem(s). Nothing was imported."),
                err_style: Style::PanelError,
                err_text: if *total > lines.len() {
                    format!("Showing first {} of {total} problems.", lines.len())
                } else {
                    "Fix the file and choose it again.".to_owned()
                },
                back_text: "Cancel",
                lines: lines.clone(),
            },
            ImportPhase::Preview { plan, .. } => {
                let add_word = if plan.to_add == 1 {
                    "account"
                } else {
                    "accounts"
                };
                let skip_msg = if plan.skipped.is_empty() {
                    "skip 0 that already exist".to_owned()
                } else {
                    format!("skip {} that already exist", plan.skipped.len())
                };
                let lines = plan
                    .skipped
                    .iter()
                    .map(|skipped| {
                        let ident = if !skipped.email.is_empty() {
                            skipped.email.as_str()
                        } else if !skipped.username.is_empty() {
                            skipped.username.as_str()
                        } else {
                            "(no email or username)"
                        };
                        format!("{} — {ident}", skipped.platform.as_str())
                    })
                    .collect();
                ImportUi {
                    show_lb: !plan.skipped.is_empty(),
                    show_choose: false,
                    show_confirm: plan.to_add > 0,
                    show_del: false,
                    show_keep: false,
                    detail: format!("Add {} {add_word}, {skip_msg}.", plan.to_add),
                    err_style: Style::PanelMuted,
                    err_text: if plan.to_add == 0 {
                        "Every row in this file already exists in the vault.".to_owned()
                    } else {
                        String::new()
                    },
                    back_text: "Cancel",
                    lines,
                }
            }
            ImportPhase::Done {
                added,
                skipped,
                deleted,
                ..
            } => {
                let offer_delete = deleted.is_none();
                let add_word = if *added == 1 { "account" } else { "accounts" };
                let (err_style, err_text, back_text) = match deleted {
                    None => (
                        Style::PanelMuted,
                        "Delete the CSV file? Deleting does not securely erase it, \
                         and synced folders may keep copies."
                            .to_owned(),
                        "Close",
                    ),
                    Some(true) => (
                        Style::PanelMuted,
                        "The CSV file was deleted.".to_owned(),
                        "Done",
                    ),
                    Some(false) => (
                        Style::PanelError,
                        "Could not delete the CSV file.".to_owned(),
                        "Done",
                    ),
                };
                ImportUi {
                    show_lb: false,
                    show_choose: false,
                    show_confirm: false,
                    show_del: offer_delete,
                    show_keep: offer_delete,
                    detail: format!("Imported {added} {add_word}, skipped {skipped}."),
                    err_style,
                    err_text,
                    back_text,
                    lines: Vec::new(),
                }
            }
        }
    };

    show(lb, ui.show_lb);
    show(choose, ui.show_choose);
    show(confirm, ui.show_confirm);
    show(del, ui.show_del);
    show(keep, ui.show_keep);
    set_text(detail, &ui.detail);
    ui.err_style.apply(err);
    set_text(err, &ui.err_text);
    for line in &ui.lines {
        add_line(line);
    }
    set_text(back, ui.back_text);
    s.layout();
    invalidate(s.page_hwnd());
}

fn pick_csv_file(owner: HWND) -> Option<PathBuf> {
    let filter: Vec<u16> = "CSV files (*.csv)\0*.csv\0All files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let mut file_buf = vec![0u16; 1024];
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let len = file_buf
        .iter()
        .position(|&u| u == 0)
        .unwrap_or(file_buf.len());
    Some(PathBuf::from(String::from_utf16_lossy(&file_buf[..len])))
}

fn read_file_bounded(path: &std::path::Path) -> std::io::Result<SecretBuf> {
    let mut file = std::fs::File::open(path)?;
    let cap = MAX_IMPORT_BYTES + 1;
    let mut buf = SecretBuf::zeroed(cap);
    let mut total = 0usize;
    loop {
        if total >= cap {
            break;
        }
        let n = file.read(&mut buf.as_mut_slice()[total..cap])?;
        if n == 0 {
            break;
        }
        total += n;
    }
    let trimmed = SecretBuf::from_slice(&buf.as_slice()[..total]);
    drop(buf);
    Ok(trimmed)
}

pub(super) fn choose_import_file(s: &Surface) {
    let opened = app().ctrl.borrow().generation();
    let Some(path) = pick_csv_file(s.hwnd()) else {
        return;
    };
    // Auto-lock can fire while GetOpenFileNameW is open.
    if !app().ctrl.borrow().still_unlocked_since(opened) || s.page.get() != Page::Import {
        return;
    }

    let raw = match read_file_bounded(&path) {
        Ok(buf) => buf,
        Err(_) => {
            *s.import_state.borrow_mut() = ImportPhase::Problems {
                total: 1,
                lines: vec!["Could not read the selected file.".to_owned()],
            };
            sync_import_ui(s);
            return;
        }
    };

    let parsed = apocra::import::parse(raw.as_slice());
    drop(raw);

    match parsed {
        Err(problems) => {
            let total = problems.len();
            let lines: Vec<String> = problems.iter().take(10).map(ToString::to_string).collect();
            observe::emit(|| Event::ImportRejected { problems: total });
            *s.import_state.borrow_mut() = ImportPhase::Problems { total, lines };
            sync_import_ui(s);
            focus(s.child(ID_IMPORT_CHOOSE));
        }
        Ok(rows) => {
            let planned = app().ctrl.borrow().plan_import(&rows);
            let plan = match planned {
                Ok(plan) => plan,
                Err(msg) => {
                    *s.import_state.borrow_mut() = ImportPhase::Idle;
                    sync_import_ui(s);
                    s.set_message(&msg, true);
                    return;
                }
            };
            *s.import_state.borrow_mut() = ImportPhase::Preview { path, rows, plan };
            sync_import_ui(s);
            focus(s.default_focus());
        }
    }
}

pub(super) fn confirm_import(s: &Surface) {
    let taken = std::mem::take(&mut *s.import_state.borrow_mut());
    let ImportPhase::Preview { path, rows, .. } = taken else {
        *s.import_state.borrow_mut() = taken;
        return;
    };
    let result = app().ctrl.borrow_mut().import_csv(rows);
    match result {
        Ok(summary) => {
            *s.import_state.borrow_mut() = ImportPhase::Done {
                path,
                added: summary.added,
                skipped: summary.skipped,
                deleted: None,
            };
            sync_import_ui(s);
            focus(s.child(ID_IMPORT_KEEP));
        }
        Err(msg) => {
            sync_import_ui(s);
            s.set_message(&msg, true);
        }
    }
}

pub(super) fn delete_import_file(s: &Surface) {
    let path = match &*s.import_state.borrow() {
        ImportPhase::Done {
            path,
            deleted: None,
            ..
        } => path.clone(),
        _ => return,
    };
    let ok = std::fs::remove_file(&path).is_ok();
    if let ImportPhase::Done { deleted, .. } = &mut *s.import_state.borrow_mut() {
        *deleted = Some(ok);
    }
    sync_import_ui(s);
    focus(s.child(ID_BACK));
}
