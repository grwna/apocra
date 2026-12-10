//! Application state, window procedures and the message loop.

use super::clipboard;
use super::debug_console;
use super::kit::*;
use super::list::{self, ListState};
use super::options::Options;
use super::pages::{self, ID_MASTER, ID_OK, ID_SEARCH};
use super::tray;
use latchkey::observe::{self, Event, Window};
use latchkey::vault::VaultKey;
use latchkey::{AccountId, CloseAction, Error, Result, SecretBuf, UiPrefs, Vault};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::NIN_SELECT;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::BOOL;

const WM_APP_TRAY: u32 = WM_APP + 1;
const WM_APP_UNLOCKED: u32 = WM_APP + 2;
const WM_APP_CLICK: u32 = WM_APP + 3;
const WM_APP_QUIT: u32 = WM_APP + 4;
const SHUTDOWN_CLIPBOARD_ATTEMPTS: u32 = 8;

// Not defined by windows-sys.
const NIN_KEYSELECT: u32 = NIN_SELECT + 1;

const TIMER_AUTOLOCK: usize = 1;
const TIMER_CACHE: usize = 2;
const TIMER_CLIPBOARD: usize = 3;
const TIMER_FEEDBACK: usize = 4;
const FEEDBACK_MS: u32 = 1500;
const CLIPBOARD_RETRY_MS: u64 = 500;

const MENU_OPEN: u32 = 1;
const MENU_LOCK: u32 = 2;
const MENU_QUIT: u32 = 3;

const WINDOW_CLASS: &str = "LatchkeyWindow";
const POPUP_W: i32 = 340;
const POPUP_H: i32 = 460;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Setup,
    Unlock,
    List,
    /// `None` is a new account.
    Edit(Option<AccountId>),
    Settings,
    ChangeMaster,
}

impl Page {
    fn name(self) -> &'static str {
        match self {
            Page::Setup => "setup",
            Page::Unlock => "unlock",
            Page::List => "account list",
            Page::Edit(None) => "new account",
            Page::Edit(Some(_)) => "edit account",
            Page::Settings => "settings",
            Page::ChangeMaster => "change master password",
        }
    }
}

fn timer_name(id: usize) -> &'static str {
    match id {
        TIMER_AUTOLOCK => "auto-lock",
        TIMER_CACHE => "plaintext cache expiry",
        TIMER_CLIPBOARD => "clipboard clear",
        TIMER_FEEDBACK => "button feedback reset",
        _ => "unknown timer",
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Main,
    Popup,
}

/// A top-level window, either the main window or the tray popup.
pub struct Surface {
    kind: Kind,
    hwnd: Cell<HWND>,
    pub page: Cell<Page>,
    pub dpi: Cell<i32>,
    pub fonts: RefCell<Fonts>,
    pub list: ListState,
    /// Edit controls and the rounded frames painted around them.
    pub frames: RefCell<Vec<(HWND, RECT)>>,
    saved_focus: Cell<HWND>,
}

impl Surface {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            hwnd: Cell::new(null_mut()),
            page: Cell::new(Page::Unlock),
            dpi: Cell::new(96),
            fonts: RefCell::new(Fonts::new(96)),
            list: ListState::new(),
            frames: RefCell::new(Vec::new()),
            saved_focus: Cell::new(null_mut()),
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd.get()
    }

    pub fn is_main(&self) -> bool {
        self.kind == Kind::Main
    }

    pub fn is_popup(&self) -> bool {
        self.kind == Kind::Popup
    }

    pub fn window(&self) -> Window {
        match self.kind {
            Kind::Main => Window::Main,
            Kind::Popup => Window::Popup,
        }
    }

    fn is_active(&self) -> bool {
        visible(self.hwnd()) && unsafe { GetForegroundWindow() } == self.hwnd()
    }

    /// Replaces the window's contents with `page`.
    pub fn goto(&self, page: Page) {
        self.wipe_secret_fields();
        self.saved_focus.set(null_mut());
        self.list.hwnd.set(null_mut());
        self.frames.borrow_mut().clear();
        unsafe {
            let mut child = GetWindow(self.hwnd(), GW_CHILD);
            while !child.is_null() {
                let next = GetWindow(child, GW_HWNDNEXT);
                DestroyWindow(child);
                child = next;
            }
        }
        self.page.set(page);
        observe::emit(|| Event::PageShown {
            window: self.window(),
            page: page.name(),
        });
        self.build(page);
        self.layout();
        if page == Page::List {
            list::refilter(self, "");
        }
        if self.is_active() {
            pages::focus(self.default_focus());
        }
    }

    fn set_dpi(&self, dpi: i32) {
        self.dpi.set(dpi);
        *self.fonts.borrow_mut() = Fonts::new(dpi);
        if !self.list.hwnd.get().is_null() {
            list::reset_pool(self);
        }
        unsafe extern "system" fn refont(child: HWND, surface: LPARAM) -> BOOL {
            // SAFETY: surface is the &Surface passed just below, valid for the call.
            let s = unsafe { &*(surface as *const Surface) };
            set_font(child, s.fonts.borrow().for_style(Style::of(child)));
            1
        }
        unsafe { EnumChildWindows(self.hwnd(), Some(refont), self as *const Surface as isize) };
        self.layout();
        if !self.list.hwnd.get().is_null() {
            list::bind(self);
        }
    }

    fn paint_frames(&self) {
        let mut ps = unsafe { std::mem::zeroed::<PAINTSTRUCT>() };
        let dc = unsafe { BeginPaint(self.hwnd(), &mut ps) };
        let theme = app().theme.borrow();
        let focus = unsafe { GetFocus() };
        for (edit, rc) in self.frames.borrow().iter() {
            let line = if *edit == focus {
                theme.accent
            } else {
                theme.border
            };
            round_rect(dc, rc, theme.surface, line, scale(8, self.dpi.get()));
        }
        unsafe { EndPaint(self.hwnd(), &ps) };
    }
}

pub struct App {
    pub path: PathBuf,
    pub vault: RefCell<Option<Vault>>,
    pub theme: RefCell<Theme>,
    pub main: Surface,
    pub popup: Surface,
    last_activity: Cell<u64>,
    /// A copied password may still be on the clipboard.
    clip_pending: Cell<bool>,
    unlocking: Cell<bool>,
    popup_hidden_at: Cell<u64>,
    hover: Cell<HWND>,
    msg_taskbar_created: u32,
    msg_activate: u32,
}

thread_local! {
    static APP: Cell<Option<&'static App>> = const { Cell::new(None) };
}

pub fn app() -> &'static App {
    APP.get().expect("app is set before any window exists")
}

/// The surface a top-level window belongs to.
pub fn surface_of(hwnd: HWND) -> Option<&'static Surface> {
    let app = APP.get()?;
    [&app.main, &app.popup]
        .into_iter()
        .find(|s| s.hwnd() == hwnd)
}

struct UnlockDone {
    surface_is_popup: bool,
    result: Result<VaultKey>,
}

impl App {
    fn is_locked(&self) -> bool {
        self.vault.borrow().as_ref().is_none_or(Vault::is_locked)
    }

    /// Counts as user activity for the auto-lock timer.
    fn touch(&self) {
        self.last_activity.set(tick());
    }

    fn timer(&self, id: usize, delay_ms: u64) {
        let delay = delay_ms.clamp(1, u64::from(USER_TIMER_MAXIMUM)) as u32;
        observe::emit(|| Event::TimerArmed {
            timer: timer_name(id),
            after: Duration::from_millis(u64::from(delay)),
        });
        unsafe { SetTimer(self.main.hwnd(), id, delay, None) };
    }

    fn kill_timer(&self, id: usize) {
        unsafe { KillTimer(self.main.hwnd(), id) };
    }

    pub fn show_main(&self) {
        let hwnd = self.main.hwnd();
        observe::emit(|| Event::WindowShown {
            window: Window::Main,
        });
        unsafe {
            ShowWindow(
                hwnd,
                if IsIconic(hwnd) != 0 {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            SetForegroundWindow(hwnd);
        }
        pages::focus(self.main.default_focus());
    }

    pub fn hide_popup(&self) {
        if visible(self.popup.hwnd()) {
            show(self.popup.hwnd(), false);
            self.popup_hidden_at.set(tick());
            observe::emit(|| Event::WindowHidden {
                window: Window::Popup,
            });
        }
    }

    fn position_popup(&self) {
        let hwnd = self.popup.hwnd();
        let anchor = tray::rect(self.main.hwnd()).unwrap_or_else(|| {
            let mut p = POINT { x: 0, y: 0 };
            unsafe { GetCursorPos(&mut p) };
            RECT {
                left: p.x,
                top: p.y,
                right: p.x,
                bottom: p.y,
            }
        });
        let center = POINT {
            x: (anchor.left + anchor.right) / 2,
            y: (anchor.top + anchor.bottom) / 2,
        };

        // Move onto the icon's monitor first, so the size below uses its DPI.
        let work = unsafe {
            let monitor = MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(monitor, &mut info);
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                info.rcWork.left,
                info.rcWork.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
            info.rcWork
        };
        let dpi = dpi_of(hwnd);
        let (w, h) = (scale(POPUP_W, dpi), scale(POPUP_H, dpi));
        let gap = scale(10, dpi);

        // Sits beside the icon on whichever edge the taskbar is on.
        let x = (center.x - w / 2).clamp(work.left + gap, (work.right - w - gap).max(work.left));
        let y = if center.y >= work.bottom {
            work.bottom - h - gap
        } else if center.y < work.top {
            work.top + gap
        } else {
            (center.y - h / 2).clamp(work.top + gap, (work.bottom - h - gap).max(work.top))
        };
        unsafe { SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE) };
    }

    fn show_popup(&self) {
        let s = &self.popup;
        observe::emit(|| Event::WindowShown {
            window: Window::Popup,
        });
        self.position_popup();
        if s.page.get() == Page::List {
            set_text(s.child(ID_SEARCH), "");
        }
        unsafe {
            ShowWindow(s.hwnd(), SW_SHOW);
            SetForegroundWindow(s.hwnd());
        }
        pages::focus(s.default_focus());
    }

    fn on_tray_click(&self) {
        observe::emit(|| Event::TrayInput {
            input: "left click",
        });
        self.touch();
        if self.vault.borrow().is_none() {
            self.show_main();
        } else if visible(self.popup.hwnd()) {
            self.hide_popup();
        } else if tick().saturating_sub(self.popup_hidden_at.get()) > 250 {
            // Clicking the icon while the popup is open first deactivates, and
            // so hides, the popup. The guard stops this same click reopening it.
            self.show_popup();
        }
    }

    fn on_tray_menu(&self, at: POINT) {
        observe::emit(|| Event::TrayInput {
            input: "right click",
        });
        self.touch();
        // An id of 0 is a separator.
        let unlocked: &[(u32, &str)] = &[
            (MENU_OPEN, "Open Latchkey"),
            (MENU_LOCK, "Lock"),
            (0, ""),
            (MENU_QUIT, "Quit"),
        ];
        let locked: &[(u32, &str)] = &[(MENU_OPEN, "Open Latchkey"), (0, ""), (MENU_QUIT, "Quit")];
        let items = if self.is_locked() { locked } else { unlocked };
        match tray::show_menu(self.main.hwnd(), at, items) {
            MENU_OPEN => self.show_main(),
            MENU_LOCK => self.lock(),
            MENU_QUIT => self.quit(),
            _ => {}
        }
    }

    /// Starts key derivation on a worker thread, so the window stays responsive.
    pub fn begin_unlock(&self, s: &Surface) {
        if self.unlocking.get() {
            return;
        }
        let Some(request) = self.vault.borrow().as_ref().map(Vault::unlock_request) else {
            return;
        };
        let password: SecretBuf = get_secret(s.child(ID_MASTER));
        if password.is_empty() {
            s.set_message("Enter your master password.", true);
            return;
        }
        wipe_edit(s.child(ID_MASTER));
        self.unlocking.set(true);
        unsafe { EnableWindow(s.child(ID_OK), 0) };
        s.set_message("Unlocking...", false);

        let target = self.main.hwnd() as isize;
        let surface_is_popup = s.is_popup();
        std::thread::spawn(move || {
            let result = request.derive(password.as_slice());
            drop(password);
            let done = Box::into_raw(Box::new(UnlockDone {
                surface_is_popup,
                result,
            }));
            // SAFETY: ownership of `done` passes to the WM_APP_UNLOCKED handler.
            unsafe { PostMessageW(target as HWND, WM_APP_UNLOCKED, 0, done as isize) };
        });
    }

    fn on_unlock_done(&self, done: UnlockDone) {
        self.unlocking.set(false);
        let s = if done.surface_is_popup {
            &self.popup
        } else {
            &self.main
        };
        let result = done.result.and_then(|key| {
            let mut vault = self.vault.borrow_mut();
            vault.as_mut().ok_or(Error::NotFound)?.finish_unlock(key)
        });
        match result {
            Ok(()) => self.on_unlocked(),
            Err(e) => {
                unsafe { EnableWindow(s.child(ID_OK), 1) };
                s.set_message(&e.to_string(), true);
                if s.is_active() {
                    pages::focus(s.child(ID_MASTER));
                }
            }
        }
    }

    pub fn on_unlocked(&self) {
        self.touch();
        tray::set_locked(self.main.hwnd(), false);
        self.main.goto(Page::List);
        self.popup.goto(Page::List);
        self.arm_auto_lock();
    }

    fn arm_auto_lock(&self) {
        let deadline = {
            let vault = self.vault.borrow();
            vault
                .as_ref()
                .and_then(|v| v.settings().ok())
                .and_then(|s| s.auto_lock_deadline(self.last_activity.get()))
        };
        match deadline {
            Some(at) => self.timer(TIMER_AUTOLOCK, at.saturating_sub(tick())),
            None => self.kill_timer(TIMER_AUTOLOCK),
        }
    }

    /// Activity only moves a timestamp. The timer rechecks it when it fires and
    /// goes back to sleep if needed, so nothing polls in the meantime.
    fn on_auto_lock_timer(&self) {
        let deadline = {
            let vault = self.vault.borrow();
            vault
                .as_ref()
                .and_then(|v| v.settings().ok())
                .and_then(|s| s.auto_lock_deadline(self.last_activity.get()))
        };
        match deadline {
            Some(at) if tick() >= at => self.lock(),
            Some(at) => {
                observe::emit(|| Event::AutoLockPostponed {
                    remaining: Duration::from_millis(at.saturating_sub(tick())),
                });
                self.arm_auto_lock();
            }
            None => self.arm_auto_lock(),
        }
    }

    pub fn on_settings_applied(&self) {
        self.kill_timer(TIMER_CACHE);
        self.touch();
        self.arm_auto_lock();
    }

    /// If another program is holding the clipboard, keeps retrying rather than
    /// leaving a password behind.
    fn clear_clipboard(&self) {
        self.kill_timer(TIMER_CLIPBOARD);
        if !self.clip_pending.get() {
            return;
        }
        if clipboard::clear_if_ours(self.main.hwnd()) {
            self.clip_pending.set(false);
        } else {
            self.timer(TIMER_CLIPBOARD, CLIPBOARD_RETRY_MS);
        }
    }

    /// Locks immediately: keys and plaintext are wiped, and everything showing
    /// account data is torn down.
    pub fn lock(&self) {
        if self.is_locked() {
            return;
        }
        self.clear_clipboard();
        if let Some(vault) = self.vault.borrow_mut().as_mut() {
            vault.lock();
        }
        for id in [TIMER_AUTOLOCK, TIMER_CACHE, TIMER_FEEDBACK] {
            self.kill_timer(id);
        }
        tray::set_locked(self.main.hwnd(), true);
        for s in [&self.main, &self.popup] {
            s.list.copied.set(None);
            s.list.ids.borrow_mut().clear();
            s.goto(Page::Unlock);
        }
    }

    pub fn copy_password(&self, s: &Surface, account: AccountId) {
        let owner = self.main.hwnd();
        let now = tick();
        let outcome = {
            let mut vault = self.vault.borrow_mut();
            let Some(vault) = vault.as_mut() else { return };
            vault.with_password(&account, now, |plain| clipboard::copy_secret(owner, plain))
        };
        match outcome {
            Ok(Ok(())) => self.clip_pending.set(true),
            Ok(Err(message)) => {
                observe::emit(|| Event::Failed {
                    during: "copying to the clipboard",
                    error: message,
                });
                return s.set_status(message, true);
            }
            Err(e) => {
                observe::emit(|| Event::Failed {
                    during: "reading the password",
                    error: e.kind(),
                });
                return s.set_status(&e.to_string(), true);
            }
        }

        let (deadline, clear_secs) = {
            let vault = self.vault.borrow();
            let v = vault.as_ref();
            (
                v.and_then(Vault::cache_deadline),
                v.and_then(|v| v.settings().ok())
                    .map_or(0, |s| s.clipboard_clear_secs),
            )
        };
        match deadline {
            Some(at) => self.timer(TIMER_CACHE, at.saturating_sub(now)),
            None => self.kill_timer(TIMER_CACHE),
        }
        if clear_secs > 0 {
            self.timer(TIMER_CLIPBOARD, u64::from(clear_secs) * 1000);
            s.set_status(
                &format!("Password copied. Clipboard clears in {clear_secs} s."),
                false,
            );
        } else {
            self.kill_timer(TIMER_CLIPBOARD);
            s.set_status("Password copied.", false);
        }

        for each in [&self.main, &self.popup] {
            each.list.copied.set(None);
        }
        s.list.copied.set(Some(account));
        list::bind(s);
        self.timer(TIMER_FEEDBACK, u64::from(FEEDBACK_MS));
    }

    /// Re-reads account data into any visible list, keeping its search text.
    pub fn refresh_lists(&self) {
        for s in [&self.main, &self.popup] {
            if s.page.get() == Page::List {
                let query = get_text(s.child(ID_SEARCH));
                list::refilter(s, &query);
            }
        }
    }

    fn on_timer(&self, id: usize) {
        observe::emit(|| Event::TimerFired {
            timer: timer_name(id),
        });
        match id {
            TIMER_AUTOLOCK => self.on_auto_lock_timer(),
            TIMER_CACHE => {
                self.kill_timer(TIMER_CACHE);
                let now = tick();
                let remaining = {
                    let mut vault = self.vault.borrow_mut();
                    vault.as_mut().and_then(|v| {
                        if v.purge_cache(now) {
                            v.cache_deadline()
                        } else {
                            None
                        }
                    })
                };
                if let Some(at) = remaining {
                    self.timer(TIMER_CACHE, at.saturating_sub(now));
                }
            }
            TIMER_CLIPBOARD => {
                self.clear_clipboard();
                for s in [&self.main, &self.popup] {
                    s.set_status("", false);
                }
            }
            TIMER_FEEDBACK => {
                self.kill_timer(TIMER_FEEDBACK);
                let clear_pending = self.clip_pending.get()
                    && self
                        .vault
                        .borrow()
                        .as_ref()
                        .and_then(|v| v.settings().ok())
                        .is_some_and(|s| s.clipboard_clear_secs > 0);
                for s in [&self.main, &self.popup] {
                    s.list.copied.set(None);
                    if s.page.get() == Page::List {
                        list::bind(s);
                        if !clear_pending {
                            s.set_status("", false);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub fn quit(&self) {
        self.shutdown();
        unsafe { PostQuitMessage(0) };
    }

    /// Runs on quit and at Windows session end.
    fn shutdown(&self) {
        // The retry timer won't outlive the app, so this is the last chance to
        // take a password off the clipboard. Each attempt waits about 250 ms.
        for _ in 0..SHUTDOWN_CLIPBOARD_ATTEMPTS {
            self.clear_clipboard();
            if !self.clip_pending.get() {
                break;
            }
        }
        if let Some(vault) = self.vault.borrow_mut().as_mut() {
            vault.lock();
        }
        self.main.wipe_secret_fields();
        self.popup.wipe_secret_fields();
        tray::remove(self.main.hwnd());
        observe::emit(|| Event::AppStopping);
        observe::flush();
    }

    fn ui_prefs(&self) -> UiPrefs {
        self.vault
            .borrow()
            .as_ref()
            .map(Vault::ui_prefs)
            .unwrap_or_default()
    }

    /// Re-applies the theme, after the setting or the system's own one changed.
    pub fn apply_theme(&self) {
        let theme = Theme::new(self.ui_prefs().theme);
        observe::emit(|| Event::ThemeApplied { dark: theme.dark });
        *self.theme.borrow_mut() = theme;
        for s in [&self.main, &self.popup] {
            self.theme.borrow().style_titlebar(s.hwnd());
            unsafe extern "system" fn restyle(child: HWND, _: LPARAM) -> BOOL {
                if is_class(child, "combobox") {
                    app().theme.borrow().style_control(child, "DarkMode_CFD");
                } else if is_class(child, super::list::LIST_CLASS) {
                    app()
                        .theme
                        .borrow()
                        .style_control(child, "DarkMode_Explorer");
                }
                1
            }
            unsafe {
                EnumChildWindows(s.hwnd(), Some(restyle), 0);
                RedrawWindow(
                    s.hwnd(),
                    null(),
                    null_mut(),
                    RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
                );
            }
        }
    }

    fn set_hover(&self, hwnd: HWND) {
        let old = self.hover.replace(hwnd);
        if old != hwnd {
            if !old.is_null() {
                invalidate(old);
            }
            if !hwnd.is_null() {
                invalidate(hwnd);
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe { TrackMouseEvent(&mut track) };
            }
        }
    }

    fn on_loop_message(&self, msg: &MSG) {
        match msg.message {
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MOUSEWHEEL
            | WM_NCLBUTTONDOWN => {
                self.touch();
            }
            WM_MOUSEMOVE => {
                let over_button = is_class(msg.hwnd, "button");
                self.set_hover(if over_button { msg.hwnd } else { null_mut() });
            }
            WM_MOUSELEAVE => self.set_hover(null_mut()),
            _ => {}
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let Some(s) = surface_of(hwnd) else {
            return DefWindowProcW(hwnd, msg, w, l);
        };
        let app = app();

        if msg == app.msg_taskbar_created && s.is_main() {
            tray::add(hwnd, WM_APP_TRAY, app.is_locked());
            return 0;
        }
        if msg == app.msg_activate && s.is_main() {
            app.show_main();
            return 0;
        }

        match msg {
            WM_COMMAND => {
                let id = loword(w) as i32;
                let code = hiword(w);
                // Only deliberate actions count as activity. Focus notifications
                // must not: switching to another app would postpone auto-lock.
                match code {
                    BN_CLICKED if id == ID_OK || id == pages::ID_BACK || l != 0 => {
                        app.touch();
                        PostMessageW(hwnd, WM_APP_CLICK, id as usize, 0);
                    }
                    EN_CHANGE if id == ID_SEARCH => {
                        let query = get_text(s.child(ID_SEARCH));
                        s.list.top.set(0);
                        list::refilter(s, &query);
                    }
                    EN_SETFOCUS | EN_KILLFOCUS => invalidate(hwnd),
                    CBN_SELCHANGE => {
                        app.touch();
                        pages::on_combo_changed(s, id);
                    }
                    _ => {}
                }
                0
            }
            WM_APP_QUIT => {
                app.quit();
                0
            }
            WM_APP_CLICK => {
                pages::on_click(s, w as i32);
                0
            }
            WM_APP_TRAY => {
                let event = loword(l as usize);
                if event == NIN_SELECT || event == NIN_KEYSELECT {
                    app.on_tray_click();
                } else if event == WM_CONTEXTMENU {
                    // In NOTIFYICON_VERSION_4, wParam holds the anchor point.
                    let at = POINT {
                        x: (w & 0xFFFF) as u16 as i16 as i32,
                        y: ((w >> 16) & 0xFFFF) as u16 as i16 as i32,
                    };
                    app.on_tray_menu(at);
                }
                0
            }
            WM_APP_UNLOCKED => {
                // SAFETY: created by Box::into_raw in begin_unlock, delivered once.
                let done = Box::from_raw(l as *mut UnlockDone);
                app.on_unlock_done(*done);
                0
            }
            WM_TIMER => {
                app.on_timer(w);
                0
            }
            WM_DRAWITEM => {
                let item = &*(l as *const DRAWITEMSTRUCT);
                if item.CtlType == ODT_BUTTON {
                    let theme = app.theme.borrow();
                    let fonts = s.fonts.borrow();
                    draw_button(
                        item,
                        &theme,
                        &fonts,
                        app.hover.get() == item.hwndItem,
                        s.dpi.get(),
                    );
                }
                1
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
                let control = l as HWND;
                let dc = w as HDC;
                let theme = app.theme.borrow();
                let style = Style::of(control);
                let on_surface =
                    msg == WM_CTLCOLOREDIT || msg == WM_CTLCOLORLISTBOX || style == Style::Field;
                let text = match style {
                    Style::Muted | Style::Small => theme.muted,
                    Style::Error => theme.danger,
                    _ => theme.text,
                };
                SetTextColor(dc, text);
                SetBkColor(dc, if on_surface { theme.surface } else { theme.bg });
                (if on_surface {
                    theme.surface_brush()
                } else {
                    theme.bg_brush()
                }) as LRESULT
            }
            WM_ERASEBKGND => {
                let mut rc = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                FillRect(w as HDC, &rc, app.theme.borrow().bg_brush());
                1
            }
            WM_PAINT => {
                s.paint_frames();
                0
            }
            WM_SIZE => {
                s.layout();
                0
            }
            WM_GETMINMAXINFO if s.is_main() => {
                let info = &mut *(l as *mut MINMAXINFO);
                let dpi = dpi_of(hwnd);
                info.ptMinTrackSize = POINT {
                    x: scale(560, dpi),
                    y: scale(600, dpi),
                };
                0
            }
            WM_DPICHANGED => {
                let dpi = hiword(w) as i32;
                let suggested = &*(l as *const RECT);
                s.set_dpi(dpi);
                if s.is_main() {
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                0
            }
            WM_SETTINGCHANGE => {
                if l != 0 {
                    let name = l as *const u16;
                    let len = (0..64).take_while(|&i| *name.add(i) != 0).count();
                    if String::from_utf16_lossy(std::slice::from_raw_parts(name, len))
                        == "ImmersiveColorSet"
                        && s.is_main()
                    {
                        app.apply_theme();
                    }
                }
                0
            }
            WM_ACTIVATE => {
                if loword(w) == WA_INACTIVE {
                    s.saved_focus.set(GetFocus());
                    if s.is_popup() {
                        app.hide_popup();
                    }
                }
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_SETFOCUS => {
                let saved = s.saved_focus.get();
                let target = if !saved.is_null() && IsChild(hwnd, saved) != 0 {
                    saved
                } else {
                    s.default_focus()
                };
                pages::focus(target);
                0
            }
            WM_CLOSE => {
                if s.is_popup() {
                    app.hide_popup();
                } else if app.ui_prefs().close_action == CloseAction::Quit {
                    app.quit();
                } else {
                    observe::emit(|| Event::WindowHidden {
                        window: Window::Main,
                    });
                    show(hwnd, false);
                }
                0
            }
            WM_ENDSESSION if w != 0 => {
                app.shutdown();
                0
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

fn register_window_class() {
    let class = wide(WINDOW_CLASS);
    unsafe {
        let icon = LoadIconW(hinstance(), wide_id(tray::ICON_APP));
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance(),
            hIcon: icon,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
            hIconSm: icon,
        };
        RegisterClassExW(&wc);
    }
}

fn create_window(s: &Surface, title: &str, style: u32, ex: u32, w: i32, h: i32) {
    let hwnd = unsafe {
        CreateWindowExW(
            ex,
            wide(WINDOW_CLASS).as_ptr(),
            wide(title).as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            w,
            h,
            null_mut(),
            null_mut(),
            hinstance(),
            null(),
        )
    };
    s.hwnd.set(hwnd);
    let dpi = dpi_of(hwnd);
    s.set_dpi(dpi);
    app().theme.borrow().style_titlebar(hwnd);
    unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            scale(w, dpi),
            scale(h, dpi),
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// The main window, for the debug terminal's thread to ask the app to quit.
static MAIN_WINDOW: AtomicIsize = AtomicIsize::new(0);

fn request_quit() -> bool {
    let window = MAIN_WINDOW.load(Ordering::Acquire);
    window != 0 && unsafe { PostMessageW(window as HWND, WM_APP_QUIT, 0, 0) } != 0
}

fn fatal(message: &str) -> ! {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            wide("Latchkey").as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
    std::process::exit(1);
}

/// Names the instance after the vault, so one vault has at most one process.
fn instance_tag(path: &std::path::Path) -> String {
    let lowered = path.to_string_lossy().to_lowercase();
    let hash = lowered.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("Latchkey-{hash:016x}")
}

pub fn run() {
    let options = Options::from_args();
    let path = options.vault;
    let start_in_tray = options.start_in_tray;
    let tag = instance_tag(&path);
    let msg_activate = unsafe { RegisterWindowMessageW(wide(&format!("{tag}-activate")).as_ptr()) };

    // The handle stays open for the life of the process, holding the name.
    unsafe {
        CreateMutexW(null(), 0, wide(&tag).as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            AllowSetForegroundWindow(ASFW_ANY);
            PostMessageW(HWND_BROADCAST, msg_activate, 0, 0);
            return;
        }
        let controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES,
        };
        InitCommonControlsEx(&controls);
    }

    if options.debug
        && let Some(problem) = debug_console::start(options.log_file.as_deref(), request_quit)
    {
        unsafe {
            MessageBoxW(
                null_mut(),
                wide(&problem).as_ptr(),
                wide("Latchkey").as_ptr(),
                MB_OK | MB_ICONWARNING,
            );
        }
    }
    observe::emit(|| Event::AppStarted {
        vault: path.clone(),
        vault_exists: Vault::exists(&path),
    });

    let vault = if Vault::exists(&path) {
        match Vault::open(&path) {
            Ok(vault) => Some(vault),
            Err(e) => fatal(&format!(
                "Could not open the vault at {}.\n\n{e}",
                path.display()
            )),
        }
    } else {
        None
    };
    let has_vault = vault.is_some();
    let theme_choice = vault
        .as_ref()
        .map(Vault::ui_prefs)
        .unwrap_or_default()
        .theme;

    let state: &'static App = Box::leak(Box::new(App {
        path,
        vault: RefCell::new(vault),
        theme: RefCell::new(Theme::new(theme_choice)),
        main: Surface::new(Kind::Main),
        popup: Surface::new(Kind::Popup),
        last_activity: Cell::new(tick()),
        clip_pending: Cell::new(false),
        unlocking: Cell::new(false),
        popup_hidden_at: Cell::new(0),
        hover: Cell::new(null_mut()),
        msg_taskbar_created: unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) },
        msg_activate,
    }));
    APP.set(Some(state));

    register_window_class();
    list::register();
    create_window(
        &state.main,
        "Latchkey",
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        WS_EX_CONTROLPARENT,
        720,
        640,
    );
    create_window(
        &state.popup,
        "Latchkey",
        WS_POPUP | WS_CLIPCHILDREN | WS_BORDER,
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_CONTROLPARENT,
        POPUP_W,
        POPUP_H,
    );
    unsafe {
        let round = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            state.popup.hwnd(),
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const round).cast(),
            4,
        );
    }

    state
        .main
        .goto(if has_vault { Page::Unlock } else { Page::Setup });
    state.popup.goto(Page::Unlock);
    tray::add(state.main.hwnd(), WM_APP_TRAY, true);
    MAIN_WINDOW.store(state.main.hwnd() as isize, Ordering::Release);

    // Setup can't happen in the tray, so a new vault always opens the window.
    if !start_in_tray || !has_vault {
        state.show_main();
    }

    let mut msg = unsafe { std::mem::zeroed::<MSG>() };
    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
        state.on_loop_message(&msg);
        let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
        let handled = !root.is_null()
            && surface_of(root).is_some()
            && unsafe { IsDialogMessageW(root, &msg) } != 0;
        if !handled {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
