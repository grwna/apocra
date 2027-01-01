//! Application state, window procedures, custom title bar, delete modal, and
//! the message loop.

use super::clipboard;
use super::debug_console;
use super::filter_popup::{self, FilterPopupState};
use super::generator_popup::{self, GeneratorPopupState};
use super::kit::*;
use super::list::{self, ListState};
use super::options;
use super::os_events::{self, Notifications};
use super::pages::{
    self, ID_CONFIRM, ID_CURRENT, ID_EMAIL, ID_LOCK, ID_MASTER, ID_OK, ID_PLATFORM, ID_PROFILE_ADD,
    ID_PROFILE_PICKER, ID_PROFILE_REMOVE, ID_SEARCH, ID_STATUS, ID_SUGGEST, ID_TAGS_LIST,
    ID_TAGS_SEARCH, ID_UPDATE_LATER, ID_UPDATE_NOW, ID_UPDATE_SKIP, ID_UPDATE_STATUS,
};
use super::profiles;
use super::startup;
use super::suggest::{self, SuggestState};
use super::tray;
use super::update;
use apocra::observe::{self, Event, Window};
use apocra::vault::VaultKey;
use apocra::{
    AccountId, CloseAction, Error, ImportPlan, ImportRow, ProfileId, Profiles, Result, SecretBuf,
    SecretId, SecretLevel, TagId, ThemeChoice, UiPrefs, Vault,
};
use apocra_app::hotkey::{self, Hotkey};
use apocra_app::text::{ERR_ENTER_MASTER, MSG_UNLOCKING};
use apocra_app::update::{ReleaseInfo, UpdateDecision};
use apocra_app::{
    Cleared, Controller, CopyKind, CopyOutcome, EditFields, Generation, Location, OsLockEvent,
    OsLockOutcome, Platform, ProfileStatus, Timer, TimerEffect, UnlockOutcome,
};
pub use apocra_app::{ListTab, Page, SettingsSection};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::NIN_SELECT;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::BOOL;

const WM_APP_TRAY: u32 = WM_APP + 1;
const WM_APP_UNLOCKED: u32 = WM_APP + 2;
const WM_APP_CLICK: u32 = WM_APP + 3;
const WM_APP_QUIT: u32 = WM_APP + 4;
const WM_APP_PROFILE: u32 = WM_APP + 5;
// Work put off by `defer_reentered`.
const WM_APP_THEME: u32 = WM_APP + 6;
const WM_APP_DPI: u32 = WM_APP + 7;
const WM_APP_ACTIVATION: u32 = WM_APP + 8;
const WM_APP_OS_LOCK: u32 = WM_APP + 9;
const WM_APP_AFTER_LOCK: u32 = WM_APP + 10;
const WM_APP_UPDATE_CHECK: u32 = WM_APP + 11;
const WM_APP_UPDATE_DONE: u32 = WM_APP + 12;
const WM_APP_THEME_COMBOS: u32 = WM_APP + 13;

// Not defined by windows-sys.
const NIN_KEYSELECT: u32 = NIN_SELECT + 1;

const TIMER_AUTOLOCK: usize = 1;
const TIMER_CACHE: usize = 2;
const TIMER_CLIPBOARD: usize = 3;
const TIMER_FEEDBACK: usize = 4;
const TIMER_REVEAL: usize = 5;
/// Not the controller's: retries registering for session changes.
const TIMER_NOTIFICATIONS: usize = 6;
const HOTKEY_POPUP_ID: i32 = 1;

const MENU_OPEN: u32 = 1;
const MENU_LOCK: u32 = 2;
const MENU_QUIT: u32 = 3;

const WINDOW_CLASS: &str = "ApocraWindow";
const PAGE_CLASS: &str = "ApocraPage";
const MODAL_CLASS: &str = "ApocraModal";
const BANNER_CLASS: &str = "ApocraUpdateBanner";
const BANNER_HEIGHT: i32 = 44;
const POPUP_W: i32 = 340;
const POPUP_H: i32 = 460;
/// Title-bar height in logical pixels (96 DPI). Adjust alongside `TITLEBAR_ICON_PX`
/// and `kit::TITLEBAR_TEXT_PX` to tune title-bar proportions.
pub const TITLEBAR_HEIGHT: i32 = 40;
/// Title-bar shield icon size in logical pixels (96 DPI). Roughly 1.3x the previous 18 px icon.
pub const TITLEBAR_ICON_PX: i32 = 24;
/// Lock/setup screen shield icon size in logical pixels (96 DPI) for the main window.
pub const LOCK_SHIELD_MAIN_PX: i32 = 56;
/// Lock/setup screen shield icon size in logical pixels (96 DPI) for the tray popup.
pub const LOCK_SHIELD_POPUP_PX: i32 = 44;
const TITLEBAR_BTN_W: i32 = 46;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TitleBtn {
    None,
    Min,
    Max,
    Close,
}

fn timer_id(timer: Timer) -> usize {
    match timer {
        Timer::AutoLock => TIMER_AUTOLOCK,
        Timer::Cache => TIMER_CACHE,
        Timer::Clipboard => TIMER_CLIPBOARD,
        Timer::Feedback => TIMER_FEEDBACK,
        Timer::RevealSecret => TIMER_REVEAL,
    }
}

fn timer_from_id(id: usize) -> Option<Timer> {
    match id {
        TIMER_AUTOLOCK => Some(Timer::AutoLock),
        TIMER_CACHE => Some(Timer::Cache),
        TIMER_CLIPBOARD => Some(Timer::Clipboard),
        TIMER_FEEDBACK => Some(Timer::Feedback),
        TIMER_REVEAL => Some(Timer::RevealSecret),
        _ => None,
    }
}

pub(super) struct WinPlatform {
    hwnd: HWND,
}

impl Platform for WinPlatform {
    fn now_ms(&self) -> u64 {
        tick()
    }

    fn set_timer(&self, timer: Timer, after: Duration) {
        let delay = (after.as_millis() as u64).clamp(1, u64::from(USER_TIMER_MAXIMUM)) as u32;
        observe::emit(|| Event::TimerArmed {
            timer: timer.name(),
            after: Duration::from_millis(u64::from(delay)),
        });
        unsafe { SetTimer(self.hwnd, timer_id(timer), delay, None) };
    }

    fn cancel_timer(&self, timer: Timer) {
        unsafe { KillTimer(self.hwnd, timer_id(timer)) };
    }

    fn copy_secret(&self, bytes: &[u8]) -> std::result::Result<(), &'static str> {
        clipboard::copy_value(self.hwnd, "password", bytes)
    }

    fn copy_value(
        &self,
        what: &'static str,
        bytes: &[u8],
    ) -> std::result::Result<(), &'static str> {
        clipboard::copy_value(self.hwnd, what, bytes)
    }

    fn clear_clipboard_if_ours(&self) -> Cleared {
        clipboard::clear_if_ours(self.hwnd)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Main,
    Popup,
}

/// State held on `Page::Import`. Cleared on finish, cancel, leaving the page,
/// lock, and when the window hides.
#[derive(Default)]
pub enum ImportPhase {
    #[default]
    Idle,
    Problems {
        total: usize,
        lines: Vec<String>,
    },
    Preview {
        path: PathBuf,
        rows: Vec<ImportRow>,
        plan: ImportPlan,
    },
    Done {
        path: PathBuf,
        added: usize,
        skipped: usize,
        deleted: Option<bool>,
    },
}

/// Tag selection state held while editing an account, discarded on Cancel.
#[derive(Default)]
pub struct EditTags {
    pub selected: Vec<TagId>,
    pub pending: Vec<String>,
}

/// Parent-painted chrome belonging to one `ApocraPage` container.
#[derive(Default)]
pub struct PageChrome {
    /// Edit controls and the square frames painted around them.
    pub frames: Vec<(HWND, RECT)>,
    /// Filled panels painted behind grouped controls and dividers inside them.
    pub panels: Vec<RECT>,
    pub dividers: Vec<RECT>,
    /// Solid `bar`-coloured rectangles (e.g. account list header toolbar).
    pub bars: Vec<RECT>,
    /// Optional shield icon shown above the Lock/Setup heading.
    pub shield_rect: Option<RECT>,
}

impl PageChrome {
    pub fn clear(&mut self) {
        self.frames.clear();
        self.panels.clear();
        self.dividers.clear();
        self.bars.clear();
        self.shield_rect = None;
    }
}

/// A top-level window, either the main window or the tray popup.
pub struct Surface {
    kind: Kind,
    hwnd: Cell<HWND>,
    /// Currently active child page container (`ApocraPage`).
    page_hwnd: Cell<HWND>,
    /// Cached `ApocraPage` container for `Page::List`, kept hidden across
    /// unlocked sub-pages and destroyed on lock, auth, invalid, theme, or DPI
    /// changes.
    list_container: Cell<HWND>,
    /// Container size `(w, h)` last laid out for `list_container`.
    pub list_size: Cell<(i32, i32)>,
    /// Cached `ApocraPage` container for `Page::Settings(Security)` while
    /// navigating between Settings sections (avoids repeatedly creating and
    /// destroying native `COMBOBOX` / `COMBOLBOX` windows).
    security_container: Cell<HWND>,
    security_size: Cell<(i32, i32)>,
    pub page: Cell<Page>,
    pub dpi: Cell<i32>,
    pub fonts: RefCell<Fonts>,
    pub list: ListState,
    pub suggest: SuggestState,
    pub edit_tags: RefCell<EditTags>,
    pub duplicate_target: Cell<Option<AccountId>>,
    /// Selected level on `Page::EditSecret`.
    pub secret_level: Cell<SecretLevel>,
    /// Currently revealed `Hidden` secret value on `Page::List` (main window only).
    pub revealed: RefCell<Option<(SecretId, SecretBuf)>>,
    /// Tag IDs corresponding to rows in `ID_TAGS_LIST`.
    pub tag_ids: RefCell<Vec<TagId>>,
    /// Currently selected tag ID on `Page::Tags`.
    pub selected_tag: Cell<Option<TagId>>,
    /// The profile in each row of the picker.
    pub profile_ids: RefCell<Vec<ProfileId>>,
    /// The profile a page was opened for (Remove profile, Start fresh).
    pub acting_on: Cell<Option<ProfileId>>,
    /// Parsed CSV rows and preview state while on `Page::Import`.
    pub import_state: RefCell<ImportPhase>,
    list_chrome: RefCell<PageChrome>,
    security_chrome: RefCell<PageChrome>,
    page_chrome: RefCell<PageChrome>,
    shield_icon: Cell<HICON>,
    title_icon: Cell<HICON>,
    /// Vertical scroll offset and bounds for `Page::Edit` and `Page::EditSecret`.
    pub edit_scroll: Cell<i32>,
    pub edit_max_scroll: Cell<i32>,
    pub edit_page_h: Cell<i32>,
    saved_focus: Cell<HWND>,
    /// The suggested bounds of a DPI change put off by `defer_reentered`.
    deferred_dpi: Cell<Option<(i32, RECT)>>,
}

impl Surface {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            hwnd: Cell::new(null_mut()),
            page_hwnd: Cell::new(null_mut()),
            list_container: Cell::new(null_mut()),
            list_size: Cell::new((0, 0)),
            security_container: Cell::new(null_mut()),
            security_size: Cell::new((0, 0)),
            page: Cell::new(Page::Unlock),
            dpi: Cell::new(96),
            fonts: RefCell::new(Fonts::new(96)),
            list: ListState::new(),
            suggest: SuggestState::new(),
            edit_tags: RefCell::default(),
            duplicate_target: Cell::new(None),
            secret_level: Cell::new(SecretLevel::Secret),
            revealed: RefCell::new(None),
            tag_ids: RefCell::default(),
            selected_tag: Cell::new(None),
            profile_ids: RefCell::default(),
            acting_on: Cell::new(None),
            import_state: RefCell::new(ImportPhase::Idle),
            list_chrome: RefCell::default(),
            security_chrome: RefCell::default(),
            page_chrome: RefCell::default(),
            shield_icon: Cell::new(null_mut()),
            title_icon: Cell::new(null_mut()),
            edit_scroll: Cell::new(0),
            edit_max_scroll: Cell::new(0),
            edit_page_h: Cell::new(0),
            saved_focus: Cell::new(null_mut()),
            deferred_dpi: Cell::new(None),
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd.get()
    }

    pub fn page_hwnd(&self) -> HWND {
        self.page_hwnd.get()
    }

    pub fn chrome(&self) -> &RefCell<PageChrome> {
        if self.page.get() == Page::List {
            &self.list_chrome
        } else if self.page.get() == Page::Settings(SettingsSection::Security) {
            &self.security_chrome
        } else {
            &self.page_chrome
        }
    }

    pub fn is_scrollable_form(&self) -> bool {
        matches!(self.page.get(), Page::Edit(_) | Page::EditSecret(_))
    }

    pub fn is_main(&self) -> bool {
        self.kind == Kind::Main
    }

    pub fn is_popup(&self) -> bool {
        self.kind == Kind::Popup
    }

    pub fn top_offset(&self) -> i32 {
        if self.is_main() {
            scale(TITLEBAR_HEIGHT, self.dpi.get())
        } else {
            0
        }
    }

    pub fn content_top(&self) -> i32 {
        self.top_offset() + self.banner_height()
    }

    fn banner_height(&self) -> i32 {
        if self.is_main() && app().banner_visible() {
            scale(BANNER_HEIGHT, self.dpi.get())
        } else {
            0
        }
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

    fn reload_icons(&self, dpi: i32) {
        let old_shield = self.shield_icon.replace(null_mut());
        if !old_shield.is_null() {
            unsafe { DestroyIcon(old_shield) };
        }
        let old_title = self.title_icon.replace(null_mut());
        if !old_title.is_null() {
            unsafe { DestroyIcon(old_title) };
        }
        let shield_px = if self.is_popup() {
            LOCK_SHIELD_POPUP_PX
        } else {
            LOCK_SHIELD_MAIN_PX
        };
        self.shield_icon
            .set(load_icon_sized(tray::ICON_SHIELD, scale(shield_px, dpi)));
        if self.is_main() {
            self.title_icon.set(load_icon_sized(
                tray::ICON_SHIELD_HOLLOW,
                scale(TITLEBAR_ICON_PX, dpi),
            ));
        }
    }

    pub fn wipe_import_state(&self) {
        *self.import_state.borrow_mut() = ImportPhase::Idle;
    }

    /// Drops any revealed `Hidden` secret value from memory without borrowing
    /// `ctrl` or touching the list.
    pub fn clear_revealed_state(&self) {
        self.revealed.borrow_mut().take();
    }

    /// Masks any revealed `Hidden` secret value, cancels the reveal timer, and
    /// rebinds the list if it is currently displayed.
    pub fn mask_revealed(&self) {
        let had = self.revealed.borrow_mut().take().is_some();
        if had {
            let p = app().platform();
            app().ctrl.borrow().cancel_reveal(&p);
            if self.page.get() == Page::List {
                list::bind(self);
            }
        }
    }

    /// Destroys the cached `Page::List` container and resets its cached state.
    pub fn destroy_list_container(&self) {
        let old = self.list_container.replace(null_mut());
        if !old.is_null() {
            if self.page_hwnd.get() == old {
                self.page_hwnd.set(null_mut());
            }
            unsafe { DestroyWindow(old) };
        }
        self.list.clear_view();
        self.list_size.set((0, 0));
        self.list_chrome.borrow_mut().clear();
    }

    /// Destroys the cached `SettingsSection::Security` container.
    pub fn destroy_security_container(&self) {
        let old = self.security_container.replace(null_mut());
        if !old.is_null() {
            if self.page_hwnd.get() == old {
                self.page_hwnd.set(null_mut());
            }
            unsafe { DestroyWindow(old) };
        }
        self.security_size.set((0, 0));
        self.security_chrome.borrow_mut().clear();
    }

    fn page_bounds(&self) -> (i32, i32, i32, i32) {
        let (w, h) = client_size(self.hwnd());
        let top = self.content_top();
        (0, top, w, (h - top).max(0))
    }

    fn create_page_container(&self) -> HWND {
        let (x, y, w, h) = self.page_bounds();
        let container = unsafe {
            CreateWindowExW(
                WS_EX_CONTROLPARENT,
                wide(PAGE_CLASS).as_ptr(),
                wide("").as_ptr(),
                WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                x,
                y,
                w,
                h,
                self.hwnd(),
                null_mut(),
                hinstance(),
                null(),
            )
        };
        if !container.is_null() {
            let dark = {
                let t = app().theme.borrow();
                t.dark && !t.high_contrast
            };
            if dark {
                style_control_dark(container, "DarkMode_Explorer", true);
            }
        }
        container
    }

    fn resize_page_container(&self) {
        let active = self.page_hwnd.get();
        if active.is_null() {
            return;
        }
        let (w, h) = client_size(self.hwnd());
        if w == 0 || h == 0 {
            return;
        }
        let top = self.content_top();
        place_if_changed(active, 0, top, w, (h - top).max(0));
    }

    /// Replaces the window's contents with `page`.
    pub fn goto(&self, page: Page) {
        let was_visible = visible(self.hwnd());
        self.wipe_secret_fields();
        self.wipe_import_state();
        if self.revealed.borrow_mut().take().is_some() {
            let p = app().platform();
            app().ctrl.borrow().cancel_reveal(&p);
            // The cached list lives on, hidden: its control must not keep the value.
            list::bind(self);
        }
        self.saved_focus.set(null_mut());
        self.suggest.clear();
        *self.edit_tags.borrow_mut() = EditTags::default();
        self.duplicate_target.set(None);
        self.secret_level.set(SecretLevel::Secret);
        self.edit_scroll.set(0);
        self.edit_max_scroll.set(0);
        self.edit_page_h.set(0);
        self.tag_ids.borrow_mut().clear();
        self.selected_tag.set(None);
        self.profile_ids.borrow_mut().clear();
        self.acting_on.set(None);
        filter_popup::close();
        generator_popup::close();
        if self.is_main() && page != Page::Settings(SettingsSection::General) {
            app().cancel_hotkey_recording();
        }

        // Always tear down the cached list when locking or showing auth/invalid pages.
        if matches!(
            page,
            Page::Unlock
                | Page::Setup
                | Page::AddProfile { .. }
                | Page::RemoveProfile
                | Page::Invalid { .. }
        ) {
            self.destroy_list_container();
        }
        // Keep the cached Security settings page only while moving within Settings.
        if !matches!(page, Page::Settings(_)) {
            self.destroy_security_container();
        }

        let old_page = self.page_hwnd.get();
        let cached_list = if page == Page::List {
            let h = self.list_container.get();
            (!h.is_null()).then_some(h)
        } else {
            None
        };
        let cached_security = if page == Page::Settings(SettingsSection::Security) {
            let h = self.security_container.get();
            (!h.is_null()).then_some(h)
        } else {
            None
        };

        let next_page = if let Some(cached) = cached_list {
            self.page_hwnd.set(cached);
            self.page.set(Page::List);
            observe::emit(|| Event::PageShown {
                window: self.window(),
                page: page.name(),
            });
            self.list.suppress_bind.set(true);
            let (x, y, w, h) = self.page_bounds();
            if w > 0 && h > 0 {
                place_if_changed(cached, x, y, w, h);
            }
            let search = self.child(ID_SEARCH);
            if !search.is_null() {
                set_text_if_changed(search, "");
            }
            if self.is_main() {
                pages::refresh_filter_buttons(self);
                pages::sync_filter_icon(self);
            }
            if w > 0 && h > 0 && (w, h) != self.list_size.get() {
                self.layout();
            }
            list::refilter(self, "");
            self.list.suppress_bind.set(false);
            cached
        } else if let Some(cached) = cached_security {
            self.page_hwnd.set(cached);
            self.page.set(page);
            observe::emit(|| Event::PageShown {
                window: self.window(),
                page: page.name(),
            });
            let (x, y, w, h) = self.page_bounds();
            if w > 0 && h > 0 {
                place_if_changed(cached, x, y, w, h);
                if (w, h) != self.security_size.get() {
                    self.layout();
                    self.security_size.set((w, h));
                }
            }
            cached
        } else {
            let container = self.create_page_container();
            self.page_hwnd.set(container);
            if page == Page::List {
                self.list_container.set(container);
                self.list_chrome.borrow_mut().clear();
                self.list.suppress_bind.set(true);
            } else if page == Page::Settings(SettingsSection::Security) {
                self.security_container.set(container);
                self.security_chrome.borrow_mut().clear();
            } else {
                self.page_chrome.borrow_mut().clear();
            }
            self.page.set(page);
            observe::emit(|| Event::PageShown {
                window: self.window(),
                page: page.name(),
            });
            self.build(page);
            self.layout();
            if page == Page::Settings(SettingsSection::Security) {
                let (_, _, w, h) = self.page_bounds();
                self.security_size.set((w, h));
            }
            if page == Page::List {
                if self.is_main() {
                    pages::refresh_filter_buttons(self);
                }
                list::refilter(self, "");
                self.list.suppress_bind.set(false);
            }
            container
        };

        unsafe {
            SetWindowPos(
                next_page,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
        }
        if !old_page.is_null() && old_page != next_page {
            if old_page == self.list_container.get() || old_page == self.security_container.get() {
                show(old_page, false);
            } else {
                unsafe { DestroyWindow(old_page) };
                if next_page == self.list_container.get()
                    || next_page == self.security_container.get()
                {
                    self.page_chrome.borrow_mut().clear();
                }
            }
        }
        if self.is_main() {
            app().sync_update_banner();
        }
        if self.is_active() {
            pages::focus(self.default_focus());
        }
        if was_visible {
            unsafe {
                RedrawWindow(
                    next_page,
                    null(),
                    null_mut(),
                    RDW_INVALIDATE | RDW_ALLCHILDREN,
                );
            }
        }
        if matches!(
            page,
            Page::Settings(SettingsSection::Security) | Page::Unlock | Page::Invalid { .. }
        ) && cached_security.is_none()
        {
            let dark = {
                let t = app().theme.borrow();
                t.dark && !t.high_contrast
            };
            if dark {
                unsafe { PostMessageW(self.hwnd(), WM_APP_THEME_COMBOS, 0, 0) };
            }
        }
    }

    pub fn set_edit_scroll(&self, next: i32) {
        let clamped = next.clamp(0, self.edit_max_scroll.get());
        if clamped != self.edit_scroll.get() {
            suggest::hide(self);
            generator_popup::close();
            self.edit_scroll.set(clamped);
            self.layout();
            let active = self.page_hwnd.get();
            if !active.is_null() {
                unsafe {
                    RedrawWindow(
                        active,
                        null(),
                        null_mut(),
                        RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
                    );
                }
            }
        }
    }

    pub fn scroll_focus_into_view(&self) {
        if !self.is_scrollable_form() || self.edit_max_scroll.get() == 0 {
            return;
        }
        let active = self.page_hwnd();
        let focus = unsafe { GetFocus() };
        if active.is_null() || focus.is_null() || unsafe { IsChild(active, focus) } == 0 {
            return;
        }
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            GetWindowRect(focus, &mut rc);
            MapWindowPoints(null_mut(), active, (&raw mut rc).cast(), 2);
        }
        let page_h = self.edit_page_h.get();
        let margin = scale(20, self.dpi.get());
        let cur = self.edit_scroll.get();
        if rc.top < margin {
            self.set_edit_scroll(cur + rc.top - margin);
        } else if rc.bottom > page_h - margin {
            self.set_edit_scroll(cur + rc.bottom - (page_h - margin));
        }
    }

    fn set_dpi(&self, dpi: i32) {
        self.dpi.set(dpi);
        // Keep the old HFONT handles alive until every control has been re-fonted
        // or destroyed below.
        let _old_fonts = std::mem::replace(&mut *self.fonts.borrow_mut(), Fonts::new(dpi));
        self.reload_icons(dpi);
        if self.page.get() != Page::List {
            self.destroy_list_container();
        } else if !self.list.hwnd.get().is_null() {
            list::reset_pool(self);
        }
        if self.page.get() != Page::Settings(SettingsSection::Security) {
            self.destroy_security_container();
        }
        unsafe extern "system" fn refont(child: HWND, surface: LPARAM) -> BOOL {
            // SAFETY: surface is the &Surface passed just below, valid for the call.
            let s = unsafe { &*(surface as *const Surface) };
            let font = s.fonts.borrow().for_style(Style::of(child));
            set_font(child, font);
            1
        }
        let active = self.page_hwnd.get();
        if !active.is_null() {
            unsafe { EnumChildWindows(active, Some(refont), self as *const Surface as isize) };
        }
        if self.is_main() {
            filter_popup::refresh_fonts(self);
            generator_popup::refresh_fonts(self);
            app().layout_update_banner();
        }
        self.layout();
        if self.page.get() == Page::List && !self.list.hwnd.get().is_null() {
            list::bind(self);
        }
    }

    fn titlebar_rect(&self) -> RECT {
        let (w, _) = client_size(self.hwnd());
        RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: self.top_offset(),
        }
    }

    fn titlebar_hit(&self, x: i32, y: i32) -> TitleBtn {
        if !self.is_main() {
            return TitleBtn::None;
        }
        let tb_h = self.top_offset();
        if y < 0 || y >= tb_h {
            return TitleBtn::None;
        }
        let (w, _) = client_size(self.hwnd());
        let bw = scale(TITLEBAR_BTN_W, self.dpi.get());
        if x >= w - bw && x < w {
            TitleBtn::Close
        } else if x >= w - bw * 2 && x < w - bw {
            TitleBtn::Max
        } else if x >= w - bw * 3 && x < w - bw * 2 {
            TitleBtn::Min
        } else {
            TitleBtn::None
        }
    }

    fn paint_titlebar(&self, dc: HDC, theme: &Theme) {
        if !self.is_main() {
            return;
        }
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let rc = self.titlebar_rect();
        let (w, tb_h) = (rc.right, rc.bottom);
        let bw = d(TITLEBAR_BTN_W);
        let hover = app().title_hover.get();
        let pressed = app().title_pressed.get();
        let maximized = unsafe { IsZoomed(self.hwnd()) != 0 };

        unsafe {
            FillRect(dc, &rc, theme.bar_brush());

            // Left: hollow shield icon + Apocra title.
            let icon = self.title_icon.get();
            let icon_s = d(TITLEBAR_ICON_PX);
            let mut tx = d(12);
            if !icon.is_null() {
                DrawIconEx(
                    dc,
                    tx,
                    (tb_h - icon_s) / 2,
                    icon,
                    icon_s,
                    icon_s,
                    0,
                    null_mut(),
                    DI_NORMAL,
                );
                tx += icon_s + d(8);
            }
            let fonts = self.fonts.borrow();
            let old_font = SelectObject(dc, fonts.titlebar);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, theme.text);
            let title_text = wide("Apocra");
            let mut title_rc = RECT {
                left: tx,
                top: 0,
                right: (w - bw * 3 - d(8)).max(tx),
                bottom: tb_h,
            };
            DrawTextW(
                dc,
                title_text.as_ptr(),
                (title_text.len() - 1) as i32,
                &mut title_rc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(dc, old_font);

            // Right: hairline-divided minimize, maximize/restore, close buttons.
            let buttons = [
                (TitleBtn::Min, w - bw * 3, w - bw * 2),
                (TitleBtn::Max, w - bw * 2, w - bw),
                (TitleBtn::Close, w - bw, w),
            ];
            for (kind, x0, x1) in buttons {
                let brc = RECT {
                    left: x0,
                    top: 0,
                    right: x1,
                    bottom: tb_h - 1,
                };
                let is_hover = hover == kind;
                let is_press = pressed == kind;
                if is_hover || is_press {
                    let bg = if kind == TitleBtn::Close {
                        theme.danger_brush()
                    } else if is_press {
                        theme.selected_brush()
                    } else {
                        theme.control_hover_brush()
                    };
                    FillRect(dc, &brc, bg);
                }

                // Vertical 1 px hairline divider on left edge.
                let div = RECT {
                    left: x0,
                    top: 0,
                    right: x0 + 1,
                    bottom: tb_h - 1,
                };
                FillRect(dc, &div, theme.divider_brush());

                let glyph_color = if kind == TitleBtn::Close && (is_hover || is_press) {
                    theme.danger_ink
                } else {
                    theme.text
                };
                let pen = CreatePen(PS_SOLID, 1, glyph_color);
                let old_pen = SelectObject(dc, pen);
                let cx = (x0 + x1) / 2;
                let cy = tb_h / 2;
                let g = d(5).max(4);
                match kind {
                    TitleBtn::Min => {
                        MoveToEx(dc, cx - g, cy, null_mut());
                        LineTo(dc, cx + g + 1, cy);
                    }
                    TitleBtn::Max => {
                        let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
                        if maximized {
                            let off = d(2).max(2);
                            Rectangle(
                                dc,
                                cx - g + off,
                                cy - g - off + 1,
                                cx + g + off,
                                cy + g - off + 1,
                            );
                            FillRect(
                                dc,
                                &RECT {
                                    left: cx - g,
                                    top: cy - g + 1,
                                    right: cx + g,
                                    bottom: cy + g + 1,
                                },
                                if is_press {
                                    theme.selected_brush()
                                } else if is_hover {
                                    theme.control_hover_brush()
                                } else {
                                    theme.bar_brush()
                                },
                            );
                            Rectangle(dc, cx - g, cy - g + 1, cx + g, cy + g + 1);
                        } else {
                            Rectangle(dc, cx - g, cy - g, cx + g, cy + g);
                        }
                        SelectObject(dc, old_brush);
                    }
                    TitleBtn::Close => {
                        MoveToEx(dc, cx - g, cy - g, null_mut());
                        LineTo(dc, cx + g + 1, cy + g + 1);
                        MoveToEx(dc, cx + g, cy - g, null_mut());
                        LineTo(dc, cx - g - 1, cy + g + 1);
                    }
                    TitleBtn::None => {}
                }
                SelectObject(dc, old_pen);
                DeleteObject(pen);
            }

            // Bottom hairline divider under title bar.
            let line = RECT {
                left: 0,
                top: tb_h - 1,
                right: w,
                bottom: tb_h,
            };
            FillRect(dc, &line, theme.divider_brush());
        }
    }

    fn paint_toplevel(&self) {
        paint_buffered(self.hwnd(), |dc, w, h| {
            let theme = app().theme.borrow();
            let full = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            unsafe { FillRect(dc, &full, theme.page_brush()) };
            if self.is_main() {
                self.paint_titlebar(dc, &theme);
            }
        });
    }

    fn paint_page(&self, hwnd: HWND) {
        paint_buffered(hwnd, |dc, w, h| {
            let theme = app().theme.borrow();
            let full = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            unsafe { FillRect(dc, &full, theme.page_brush()) };
            let focus = unsafe { GetFocus() };
            let chrome = if hwnd == self.list_container.get() {
                self.list_chrome.borrow()
            } else if hwnd == self.security_container.get() {
                self.security_chrome.borrow()
            } else {
                self.page_chrome.borrow()
            };

            for bar in &chrome.bars {
                unsafe { FillRect(dc, bar, theme.bar_brush()) };
            }
            for panel in &chrome.panels {
                flat_rect(dc, panel, theme.panel_brush(), theme.border_pen());
            }
            for div in &chrome.dividers {
                unsafe { FillRect(dc, div, theme.divider_brush()) };
            }
            if let Some(rc) = chrome.shield_rect {
                let icon = self.shield_icon.get();
                if !icon.is_null() {
                    unsafe {
                        DrawIconEx(
                            dc,
                            rc.left,
                            rc.top,
                            icon,
                            rc.right - rc.left,
                            rc.bottom - rc.top,
                            0,
                            null_mut(),
                            DI_NORMAL,
                        );
                    }
                }
            }
            for (edit, rc) in &chrome.frames {
                let pen = if *edit == focus {
                    theme.accent_pen()
                } else {
                    theme.border_pen()
                };
                flat_rect(dc, rc, theme.input_brush(), pen);
            }
        });
    }
}

pub struct App {
    /// The vault under `--vault`; `None` in profiles mode.
    single_vault: Option<PathBuf>,
    pub ctrl: RefCell<Controller>,
    pub theme: RefCell<Theme>,
    /// What `theme` was built from.
    shown_theme: Cell<ThemeChoice>,
    pub main: Surface,
    pub popup: Surface,
    pub filter_popup: FilterPopupState,
    pub generator_popup: GeneratorPopupState,
    /// `None` under `--vault`, which has no "Start with Windows".
    pub startup: Option<startup::Entry>,
    notifications: Notifications,
    /// The lock setting as read just before the copy in progress, for
    /// `defer_reentered`, which can't read the controller.
    os_lock_cancels_copy: Cell<bool>,
    /// A system lock put off by `defer_reentered`.
    pending_os_lock: Cell<Option<OsLockEvent>>,
    unlocking: Cell<bool>,
    /// Handle to the single-instance mutex, released right before self-update
    /// relaunches the new binary.
    instance_mutex: Cell<HANDLE>,
    /// Lazily created main-window banner shown only when an update is pending.
    banner_hwnd: Cell<HWND>,
    update_checking: Cell<bool>,
    update_check_manual: Cell<bool>,
    update_applying: Cell<bool>,
    hotkey_recording: Cell<bool>,
    popup_hidden_at: Cell<u64>,
    pub(super) hover: Cell<HWND>,
    title_hover: Cell<TitleBtn>,
    title_pressed: Cell<TitleBtn>,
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

/// Dismisses message boxes and file dialogs: the question was the last
/// session's. Whoever opened one re-checks the generation when it returns.
fn close_dialogs() {
    unsafe extern "system" fn close(hwnd: HWND, _: LPARAM) -> BOOL {
        if is_class(hwnd, "#32770") && visible(hwnd) {
            unsafe {
                // WM_CLOSE is Cancel for both kinds.
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
        1
    }
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(close), 0) };
}

struct UnlockDone {
    surface_is_popup: bool,
    requested: Generation,
    result: Result<VaultKey>,
}

static NEXT_UNLOCK_ID: AtomicU64 = AtomicU64::new(1);
static PENDING_UNLOCKS: Mutex<Option<HashMap<u64, UnlockDone>>> = Mutex::new(None);

fn store_unlock_done(id: u64, done: UnlockDone) {
    let mut guard = PENDING_UNLOCKS.lock().unwrap_or_else(|e| e.into_inner());
    guard.get_or_insert_with(HashMap::new).insert(id, done);
}

fn take_unlock_done(id: u64) -> Option<UnlockDone> {
    let mut guard = PENDING_UNLOCKS.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_mut().and_then(|map| map.remove(&id))
}

fn clear_pending_unlocks() {
    let mut guard = PENDING_UNLOCKS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(map) = guard.as_mut() {
        map.clear();
    }
}

struct UpdateCheckDone {
    manual: bool,
    result: std::result::Result<ReleaseInfo, &'static str>,
}

struct UpdateApplyDone {
    generation: Generation,
    new_exe: PathBuf,
    result: std::result::Result<(), &'static str>,
}

static NEXT_UPDATE_CHECK_ID: AtomicU64 = AtomicU64::new(1);
static PENDING_UPDATE_CHECKS: Mutex<Option<HashMap<u64, UpdateCheckDone>>> = Mutex::new(None);
static NEXT_UPDATE_APPLY_ID: AtomicU64 = AtomicU64::new(1);
static PENDING_UPDATE_APPLIES: Mutex<Option<HashMap<u64, UpdateApplyDone>>> = Mutex::new(None);

fn store_update_check(id: u64, done: UpdateCheckDone) {
    let mut guard = PENDING_UPDATE_CHECKS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard.get_or_insert_with(HashMap::new).insert(id, done);
}

fn take_update_check(id: u64) -> Option<UpdateCheckDone> {
    let mut guard = PENDING_UPDATE_CHECKS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard.as_mut().and_then(|map| map.remove(&id))
}

fn clear_pending_update_checks() {
    let mut guard = PENDING_UPDATE_CHECKS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(map) = guard.as_mut() {
        map.clear();
    }
}

fn store_update_apply(id: u64, done: UpdateApplyDone) {
    let mut guard = PENDING_UPDATE_APPLIES
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard.get_or_insert_with(HashMap::new).insert(id, done);
}

fn take_update_apply(id: u64) -> Option<UpdateApplyDone> {
    let mut guard = PENDING_UPDATE_APPLIES
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard.as_mut().and_then(|map| map.remove(&id))
}

fn clear_pending_update_applies() {
    let mut guard = PENDING_UPDATE_APPLIES
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(map) = guard.as_mut() {
        for (_, done) in map.drain() {
            if done.result.is_ok() {
                let _ = std::fs::remove_file(&done.new_exe);
            }
        }
    }
}

impl App {
    /// The vault file in use: the selected profile's, or the `--vault` one.
    pub fn vault_path(&self) -> PathBuf {
        match &self.single_vault {
            Some(path) => path.clone(),
            None => self
                .ctrl
                .borrow()
                .profile_vault_path()
                .map(Path::to_path_buf)
                .unwrap_or_default(),
        }
    }

    /// On hiding: someone else on this login could otherwise open the window
    /// and press Enter on a master password left in it.
    fn wipe_typed_master(&self, s: &Surface) {
        self.wipe_master_fields(s);
    }

    fn wipe_master_fields(&self, s: &Surface) {
        for id in [ID_MASTER, ID_CONFIRM, ID_CURRENT] {
            let field = s.child(id);
            if !field.is_null() {
                wipe_edit(field);
            }
        }
    }

    pub fn is_unlocking(&self) -> bool {
        self.unlocking.get()
    }

    /// The main window's page while locked.
    fn home_page(&self) -> Page {
        let ctrl = self.ctrl.borrow();
        ctrl.profile_home()
            .unwrap_or_else(|| Page::initial(ctrl.has_vault()))
    }

    /// Shows where each window belongs while locked.
    pub fn go_home(&self) {
        self.main.goto(self.home_page());
        self.popup.goto(Page::Unlock);
    }

    /// Forgets what belonged to the previous profile's session.
    pub fn reset_profile_views(&self) {
        for s in [&self.main, &self.popup] {
            s.clear_revealed_state();
            s.list.copied.set(None);
            s.list.copied_secret.set(None);
            s.list.ids.borrow_mut().clear();
            s.list.secret_ids.borrow_mut().clear();
            s.list.reset_filter();
            s.list.top.set(0);
            s.list.tab.set(ListTab::Accounts);
            s.suggest.clear();
        }
    }

    /// Another profile is selected, or none is left: make both windows agree.
    /// The controller decides whether that changes the preferences in effect.
    pub fn on_profile_changed(&self) {
        self.reset_profile_views();
        tray::set_locked(self.main.hwnd(), self.is_locked());
        self.sync_theme();
        self.go_home();
    }

    /// Enables or disables what mustn't be used while a key is being derived.
    fn set_lock_controls(&self, enabled: bool) {
        for s in [&self.main, &self.popup] {
            if s.page.get() != Page::Unlock {
                continue;
            }
            for id in [ID_OK, ID_PROFILE_PICKER, ID_PROFILE_ADD, ID_PROFILE_REMOVE] {
                let control = s.child(id);
                if !control.is_null() {
                    unsafe { EnableWindow(control, i32::from(enabled)) };
                }
            }
        }
    }

    /// After a lock: everything showing account data is torn down.
    fn show_locked(&self) {
        self.cancel_hotkey_recording();
        // An open tag menu lists names.
        unsafe { EndMenu() };
        close_dialogs();
        self.ctrl.borrow_mut().reload_profiles();
        for s in [&self.main, &self.popup] {
            s.clear_revealed_state();
            s.list.copied.set(None);
            s.list.copied_secret.set(None);
            s.list.ids.borrow_mut().clear();
            s.list.secret_ids.borrow_mut().clear();
            s.list.reset_filter();
            s.suggest.clear();
            s.goto(Page::Unlock);
        }
        // A dialog or menu still being opened was missed above: look again once
        // its loop runs. This also wakes a modal loop, like `wake_modal`.
        unsafe { PostMessageW(self.main.hwnd(), WM_APP_AFTER_LOCK, 0, 0) };
        tray::set_locked(self.main.hwnd(), self.is_locked());
    }

    /// A lock can arrive as a sent message, which is handled inside
    /// `GetMessageW` without it returning. `confirm_modal` then needs a posted
    /// one to notice the new generation.
    fn wake_modal(&self) {
        unsafe { PostMessageW(self.main.hwnd(), WM_NULL, 0, 0) };
    }

    /// Windows locked, is going to sleep, or woke.
    fn on_os_lock(&self, event: OsLockEvent) {
        let p = self.platform();
        let outcome = self.ctrl.borrow_mut().on_os_lock(&p, event);
        match outcome {
            OsLockOutcome::Locked => self.show_locked(),
            OsLockOutcome::AlreadyLocked => {
                for s in [&self.main, &self.popup] {
                    self.wipe_master_fields(s);
                }
                self.wake_modal();
            }
            OsLockOutcome::Ignored => {}
        }
    }

    fn handle_pending_os_lock(&self) {
        if let Some(event) = self.pending_os_lock.take() {
            self.on_os_lock(event);
        }
    }

    /// Puts the compact preference into effect in both windows' lists.
    pub fn sync_compact(&self) {
        let compact = self.ui_prefs().compact;
        for s in [&self.main, &self.popup] {
            if compact {
                s.mask_revealed();
            }
            list::set_compact(s, compact);
        }
    }

    pub(super) fn platform(&self) -> WinPlatform {
        WinPlatform {
            hwnd: self.main.hwnd(),
        }
    }

    fn is_locked(&self) -> bool {
        self.ctrl.borrow().is_locked()
    }

    /// Counts as user activity for the auto-lock timer.
    pub(super) fn touch(&self) {
        let p = self.platform();
        self.ctrl.borrow_mut().touch(&p);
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
            self.popup.mask_revealed();
            self.wipe_typed_master(&self.popup);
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
            let cloak: BOOL = 1;
            let _ = DwmSetWindowAttribute(
                s.hwnd(),
                DWMWA_CLOAK as u32,
                (&raw const cloak).cast(),
                size_of::<BOOL>() as u32,
            );
            ShowWindow(s.hwnd(), SW_SHOWNA);
            RedrawWindow(
                s.hwnd(),
                null(),
                null_mut(),
                RDW_ERASE | RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN,
            );
            let uncloak: BOOL = 0;
            let _ = DwmSetWindowAttribute(
                s.hwnd(),
                DWMWA_CLOAK as u32,
                (&raw const uncloak).cast(),
                size_of::<BOOL>() as u32,
            );
            SetForegroundWindow(s.hwnd());
        }
        pages::focus(s.default_focus());
    }

    fn popup_has_a_use(&self) -> bool {
        let ctrl = self.ctrl.borrow();
        // With profiles, the picker is of use whatever state the selected one is in.
        if ctrl.uses_profiles() {
            !ctrl.profiles().is_empty()
        } else {
            ctrl.has_vault()
        }
    }

    /// Toggles the popup from an external trigger (global hotkey, another-instance
    /// `--popup`, or cold-start `--popup`), bypassing the tray click debounce.
    fn toggle_popup_external(&self, source: &'static str) {
        observe::emit(|| Event::TrayInput { input: source });
        self.touch();
        if !self.popup_has_a_use() {
            self.show_main();
        } else if visible(self.popup.hwnd()) {
            self.hide_popup();
        } else {
            self.show_popup();
        }
    }

    fn on_tray_click(&self) {
        observe::emit(|| Event::TrayInput {
            input: "left click",
        });
        self.touch();
        if !self.popup_has_a_use() {
            self.show_main();
        } else if visible(self.popup.hwnd()) {
            self.hide_popup();
        } else if tick().saturating_sub(self.popup_hidden_at.get()) > 250 {
            // Clicking the icon while the popup is open first deactivates, and
            // so hides, the popup. The guard stops this same click reopening it.
            self.show_popup();
        }
    }

    pub fn is_hotkey_recording(&self) -> bool {
        self.hotkey_recording.get()
    }

    fn unregister_popup_hotkey(&self) {
        let hwnd = self.main.hwnd();
        if !hwnd.is_null() {
            unsafe { UnregisterHotKey(hwnd, HOTKEY_POPUP_ID) };
        }
    }

    fn register_popup_hotkey(&self, hotkey: Option<Hotkey>) -> bool {
        self.unregister_popup_hotkey();
        let Some(hk) = hotkey else {
            return true;
        };
        let hwnd = self.main.hwnd();
        if hwnd.is_null() {
            return false;
        }
        unsafe { RegisterHotKey(hwnd, HOTKEY_POPUP_ID, hk.modifiers | MOD_NOREPEAT, hk.vk) != 0 }
    }

    pub fn begin_hotkey_recording(&self, s: &Surface) {
        self.hotkey_recording.set(true);
        self.unregister_popup_hotkey();
        s.set_message("", false);
        pages::refresh_hotkey_ui(s);
    }

    pub fn cancel_hotkey_recording(&self) {
        if !self.hotkey_recording.replace(false) {
            return;
        }
        let prev = self.ctrl.borrow().popup_hotkey();
        let _ = self.register_popup_hotkey(prev);
        pages::refresh_hotkey_ui(&self.main);
    }

    pub fn clear_popup_hotkey(&self, s: &Surface) {
        self.hotkey_recording.set(false);
        let save_result = self.ctrl.borrow_mut().set_popup_hotkey(None);
        match save_result {
            Ok(()) => {
                self.unregister_popup_hotkey();
                s.set_message("", false);
            }
            Err(msg) => {
                let prev = self.ctrl.borrow().popup_hotkey();
                let _ = self.register_popup_hotkey(prev);
                s.set_message(&msg, true);
            }
        }
        pages::refresh_hotkey_ui(s);
    }

    fn handle_hotkey_record_key(&self, msg: &MSG) -> bool {
        let vk = msg.wParam as u32;
        if vk == VK_ESCAPE as u32 {
            self.cancel_hotkey_recording();
            return true;
        }
        if hotkey::is_modifier_vk(vk) {
            return true;
        }
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(k)) < 0 };
        let mut mods = 0u32;
        if down(VK_CONTROL) {
            mods |= hotkey::MOD_CONTROL;
        }
        if down(VK_MENU) {
            mods |= hotkey::MOD_ALT;
        }
        if down(VK_SHIFT) {
            mods |= hotkey::MOD_SHIFT;
        }
        if down(VK_LWIN) || down(VK_RWIN) {
            mods |= hotkey::MOD_WIN;
        }
        let Some(hk) = Hotkey::new(mods, vk) else {
            let hint = if mods != 0 {
                "That key cannot be used as a shortcut."
            } else {
                "Add Ctrl, Alt, Shift, or Win (or use F13–F24)."
            };
            self.main.set_message(hint, true);
            return true;
        };
        self.hotkey_recording.set(false);
        if self.register_popup_hotkey(Some(hk)) {
            let save_result = self.ctrl.borrow_mut().set_popup_hotkey(Some(hk));
            if let Err(msg) = save_result {
                let prev = self.ctrl.borrow().popup_hotkey();
                let _ = self.register_popup_hotkey(prev);
                self.main.set_message(&msg, true);
            } else {
                self.main.set_message("", false);
            }
        } else {
            let prev = self.ctrl.borrow().popup_hotkey();
            let _ = self.register_popup_hotkey(prev);
            self.main
                .set_message("That shortcut is already in use by another app.", true);
        }
        pages::refresh_hotkey_ui(&self.main);
        true
    }

    fn on_tray_menu(&self, at: POINT) {
        observe::emit(|| Event::TrayInput {
            input: "right click",
        });
        self.touch();
        // An id of 0 is a separator.
        let unlocked: &[(u32, &str)] = &[
            (MENU_OPEN, "Open Apocra"),
            (MENU_LOCK, "Lock"),
            (0, ""),
            (MENU_QUIT, "Quit Apocra"),
        ];
        let locked: &[(u32, &str)] = &[
            (MENU_OPEN, "Open Apocra"),
            (0, ""),
            (MENU_QUIT, "Quit Apocra"),
        ];
        let items = if self.is_locked() { locked } else { unlocked };
        match tray::show_menu(self.main.hwnd(), at, items) {
            MENU_OPEN => self.show_main(),
            MENU_LOCK => self.lock(),
            MENU_QUIT => self.quit(),
            _ => {}
        }
    }

    /// Unlock on a profile that failed to open tries again, as it may only have
    /// been busy. Returns whether unlocking can go on.
    fn reopen_failed_profile(&self, s: &Surface) -> bool {
        let failed = matches!(
            self.ctrl.borrow().profile_status(),
            Some(ProfileStatus::Failed(_))
        );
        if !failed {
            return true;
        }
        pages::with_wait_cursor(|| self.ctrl.borrow_mut().retry_profile());
        let status = self.ctrl.borrow().profile_status().cloned();
        match status {
            Some(ProfileStatus::Ready) => {
                // It may be the last one unlocked, readable again.
                self.sync_theme();
                for each in [&self.main, &self.popup] {
                    if each.page.get() == Page::Unlock {
                        each.set_message("", false);
                    }
                }
                true
            }
            Some(ProfileStatus::Failed(message)) => {
                s.set_message(&message, true);
                false
            }
            _ => {
                self.on_profile_changed();
                false
            }
        }
    }

    /// Starts key derivation on a worker thread, so the window stays responsive.
    pub fn begin_unlock(&self, s: &Surface) {
        if self.unlocking.get() || !self.reopen_failed_profile(s) {
            return;
        }
        let (request, requested) = {
            let ctrl = self.ctrl.borrow();
            let Some(request) = ctrl.unlock_request() else {
                return;
            };
            (request, ctrl.generation())
        };
        let password: SecretBuf = get_secret(s.child(ID_MASTER));
        if password.is_empty() {
            s.set_message(ERR_ENTER_MASTER, true);
            return;
        }
        wipe_edit(s.child(ID_MASTER));
        self.unlocking.set(true);
        self.set_lock_controls(false);
        s.set_message(MSG_UNLOCKING, false);

        let target = self.main.hwnd() as isize;
        let surface_is_popup = s.is_popup();
        let unlock_id = NEXT_UNLOCK_ID.fetch_add(1, Ordering::Relaxed);
        std::thread::spawn(move || {
            let result = request.derive(password.as_slice());
            drop(password);
            store_unlock_done(
                unlock_id,
                UnlockDone {
                    surface_is_popup,
                    requested,
                    result,
                },
            );
            if unsafe { PostMessageW(target as HWND, WM_APP_UNLOCKED, 0, unlock_id as isize) } == 0
            {
                let _ = take_unlock_done(unlock_id);
            }
        });
    }

    fn on_unlock_done(&self, done: UnlockDone) {
        self.unlocking.set(false);
        // One put off behind this in the queue must still cancel it (R3).
        self.handle_pending_os_lock();
        let s = if done.surface_is_popup {
            &self.popup
        } else {
            &self.main
        };
        let outcome = self
            .ctrl
            .borrow_mut()
            .finish_unlock(done.requested, done.result);
        match outcome {
            UnlockOutcome::Unlocked => self.on_unlocked(),
            UnlockOutcome::Stale => {
                // A lock while already locked rebuilds nothing, so undo what
                // `begin_unlock` did to the page.
                self.set_lock_controls(true);
                // Not whatever a rebuilt page says, such as "Profile moved aside".
                let message = s.child(pages::ID_ERROR);
                if s.page.get() == Page::Unlock
                    && !message.is_null()
                    && get_text(message).as_str() == MSG_UNLOCKING
                {
                    s.set_message("", false);
                }
            }
            UnlockOutcome::Failed(message) => {
                self.set_lock_controls(true);
                s.set_message(&message, true);
                if s.is_active() {
                    pages::focus(s.child(ID_MASTER));
                }
            }
        }
    }

    pub fn on_unlocked(&self) {
        // Before the list is built, so that it is never seen in the old theme.
        self.sync_theme();
        let p = self.platform();
        self.ctrl.borrow_mut().on_unlocked(&p);
        let unlocked = self.ctrl.borrow().generation();
        tray::set_locked(self.main.hwnd(), false);
        // Updating the icon waits for Explorer, and Windows can lock meanwhile.
        let still_unlocked = self.ctrl.borrow().still_unlocked_since(unlocked);
        if !still_unlocked {
            tray::set_locked(self.main.hwnd(), true);
            return;
        }
        let next = self.ctrl.borrow().page_after_unlock();
        self.main.goto(next);
        self.popup.goto(Page::List);
        if next == Page::PendingPassword {
            self.popup
                .set_status("Unsaved password waiting in the main window.", false);
        }
    }

    /// Locks immediately: keys and plaintext are wiped, and everything showing
    /// account data is torn down.
    pub fn lock(&self) {
        let p = self.platform();
        if !self.ctrl.borrow_mut().lock(&p) {
            return;
        }
        self.show_locked();
    }

    pub fn copy_field(&self, s: &Surface, account: AccountId, kind: CopyKind) {
        let p = self.platform();
        let os_lock = self.ctrl.borrow().os_lock();
        self.os_lock_cancels_copy.set(os_lock.unwrap_or(true));
        let outcome = self.ctrl.borrow_mut().copy_field(&p, &account, kind);
        match outcome {
            CopyOutcome::NoVault => {}
            CopyOutcome::Failed { message } => s.set_status(&message, true),
            CopyOutcome::Copied { status } => {
                s.set_status(&status, false);
                for each in [&self.main, &self.popup] {
                    each.list.copied.set(None);
                    each.list.copied_secret.set(None);
                }
                s.list.copied.set(Some((account, kind)));
                list::bind(s);
            }
        }
    }

    pub fn copy_secret_value(&self, s: &Surface, secret: SecretId) {
        let p = self.platform();
        let os_lock = self.ctrl.borrow().os_lock();
        self.os_lock_cancels_copy.set(os_lock.unwrap_or(true));
        let outcome = self.ctrl.borrow_mut().copy_secret_value(&p, &secret);
        match outcome {
            CopyOutcome::NoVault => {}
            CopyOutcome::Failed { message } => s.set_status(&message, true),
            CopyOutcome::Copied { status } => {
                s.set_status(&status, false);
                for each in [&self.main, &self.popup] {
                    each.list.copied.set(None);
                    each.list.copied_secret.set(None);
                }
                s.list.copied_secret.set(Some(secret));
                list::bind(s);
            }
        }
    }

    pub fn copy_new(&self, s: &Surface, fields: EditFields<'_>, value: &[u8]) {
        let p = self.platform();
        let os_lock = self.ctrl.borrow().os_lock();
        self.os_lock_cancels_copy.set(os_lock.unwrap_or(true));
        let outcome = self.ctrl.borrow_mut().copy_new(&p, fields, value);
        match outcome {
            CopyOutcome::NoVault => {}
            CopyOutcome::Failed { message } => s.set_status(&message, true),
            CopyOutcome::Copied { status } => s.set_status(&status, false),
        }
    }

    pub fn copy_current(&self, s: &Surface) {
        let p = self.platform();
        let os_lock = self.ctrl.borrow().os_lock();
        self.os_lock_cancels_copy.set(os_lock.unwrap_or(true));
        let outcome = self.ctrl.borrow_mut().copy_current(&p);
        match outcome {
            CopyOutcome::NoVault => {}
            CopyOutcome::Failed { message } => s.set_status(&message, true),
            CopyOutcome::Copied { status } => s.set_status(&status, false),
        }
    }

    pub fn copy_pending(&self, s: &Surface) {
        let p = self.platform();
        let os_lock = self.ctrl.borrow().os_lock();
        self.os_lock_cancels_copy.set(os_lock.unwrap_or(true));
        let outcome = self.ctrl.borrow_mut().copy_pending(&p);
        match outcome {
            CopyOutcome::NoVault => {}
            CopyOutcome::Failed { message } => s.set_status(&message, true),
            CopyOutcome::Copied { status } => s.set_status(&status, false),
        }
    }

    /// Re-reads account data into any visible list, keeping its search text.
    pub fn refresh_lists(&self) {
        for s in [&self.main, &self.popup] {
            if s.page.get() == Page::List {
                if s.is_main() {
                    pages::refresh_filter_buttons(s);
                    filter_popup::refresh_if_open(s);
                }
                let query = get_text(s.child(ID_SEARCH));
                list::refilter(s, &query);
            }
        }
    }

    /// Re-reads account data into the other surface's list only, used after
    /// `s.goto(Page::List)` has already populated and refiltered `s`.
    pub fn refresh_other_list(&self, current: &Surface) {
        let other = if current.is_main() {
            &self.popup
        } else {
            &self.main
        };
        if other.page.get() == Page::List {
            if other.is_main() {
                pages::refresh_filter_buttons(other);
                filter_popup::refresh_if_open(other);
            }
            let query = get_text(other.child(ID_SEARCH));
            list::refilter(other, &query);
        }
    }

    fn on_timer(&self, id: usize) {
        let Some(timer) = timer_from_id(id) else {
            return;
        };
        let p = self.platform();
        let effect = self.ctrl.borrow_mut().on_timer(&p, timer);
        match effect {
            TimerEffect::None => {}
            TimerEffect::Locked => self.show_locked(),
            TimerEffect::ClipboardCleared => {
                for s in [&self.main, &self.popup] {
                    s.set_status("", false);
                    let cached = s.list_container.get();
                    if !cached.is_null() && cached != s.page_hwnd.get() {
                        let status = dlg(cached, ID_STATUS);
                        if !status.is_null() {
                            set_text_if_changed(status, "");
                        }
                    }
                }
            }
            TimerEffect::FeedbackExpired { keep_status } => {
                for s in [&self.main, &self.popup] {
                    s.list.copied.set(None);
                    s.list.copied_secret.set(None);
                    if s.page.get() == Page::List {
                        list::bind(s);
                        if !keep_status {
                            s.set_status("", false);
                        }
                    }
                }
            }
            TimerEffect::RevealExpired => {
                for s in [&self.main, &self.popup] {
                    s.clear_revealed_state();
                    if s.page.get() == Page::List {
                        list::bind(s);
                    }
                }
            }
        }
    }

    pub fn quit(&self) {
        self.shutdown();
        unsafe { PostQuitMessage(0) };
    }

    pub(super) fn has_banner(&self) -> bool {
        !self.banner_hwnd.get().is_null()
    }

    pub fn banner_visible(&self) -> bool {
        self.main.page.get() != Page::PendingPassword
            && self.ctrl.borrow().pending_update().is_some()
    }

    fn ensure_banner(&self) -> HWND {
        let existing = self.banner_hwnd.get();
        if !existing.is_null() {
            return existing;
        }
        let main_hwnd = self.main.hwnd();
        let banner = unsafe {
            CreateWindowExW(
                WS_EX_CONTROLPARENT,
                wide(BANNER_CLASS).as_ptr(),
                wide("").as_ptr(),
                WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                0,
                self.main.top_offset(),
                0,
                0,
                main_hwnd,
                null_mut(),
                hinstance(),
                null(),
            )
        };
        if banner.is_null() {
            return null_mut();
        }
        let status = make(
            banner,
            "STATIC",
            "",
            SS_LEFT | SS_NOPREFIX | SS_ENDELLIPSIS | WS_CLIPSIBLINGS,
            0,
            ID_UPDATE_STATUS,
        );
        Style::PanelLabel.apply(status);
        set_font(status, self.main.font(Style::PanelLabel));

        for (id, label, style) in [
            (ID_UPDATE_NOW, "Update", Style::Primary),
            (ID_UPDATE_SKIP, "Skip this version", Style::Outline),
            (ID_UPDATE_LATER, "Remind me later", Style::Outline),
        ] {
            let btn = make(
                banner,
                "BUTTON",
                label,
                BS_OWNERDRAW as u32 | WS_TABSTOP | WS_CLIPSIBLINGS,
                0,
                id,
            );
            style.apply(btn);
            set_font(btn, self.main.font(style));
        }
        self.banner_hwnd.set(banner);
        banner
    }

    fn destroy_banner(&self) {
        let old = self.banner_hwnd.replace(null_mut());
        if !old.is_null() {
            unsafe { DestroyWindow(old) };
        }
    }

    fn layout_update_banner(&self) {
        let banner = self.banner_hwnd.get();
        if banner.is_null() {
            return;
        }
        let dpi = self.main.dpi.get();
        let d = |v| scale(v, dpi);
        let (w, _) = client_size(self.main.hwnd());
        let bh = d(BANNER_HEIGHT);
        let top = self.main.top_offset();
        place_if_changed(banner, 0, top, w, bh);

        let pad = d(12);
        let gap = d(8);
        let btn_h = d(28);
        let btn_y = (bh - btn_h) / 2;

        let mut x = w - pad;
        for id in [ID_UPDATE_LATER, ID_UPDATE_SKIP, ID_UPDATE_NOW] {
            let btn = dlg(banner, id);
            if btn.is_null() {
                continue;
            }
            set_font(btn, self.main.font(Style::of(btn)));
            let bw = (text_width(btn, self.main.font(Style::of(btn))) + d(20)).max(d(64));
            x -= bw;
            place(btn, x, btn_y, bw, btn_h);
            x -= gap;
        }

        let status = dlg(banner, ID_UPDATE_STATUS);
        if !status.is_null() {
            let font = self.main.font(Style::PanelLabel);
            set_font(status, font);
            let text_h = d(20);
            place(status, pad, (bh - text_h) / 2, (x - pad).max(0), text_h);
        }
        invalidate(banner);
    }

    pub fn sync_update_banner(&self) {
        let version = if self.main.page.get() == Page::PendingPassword {
            None
        } else {
            self.ctrl.borrow().pending_update().map(|r| r.version)
        };
        let was_shown = !self.banner_hwnd.get().is_null();
        if let Some(ver) = version {
            let banner = self.ensure_banner();
            if banner.is_null() {
                return;
            }
            if !self.update_applying.get() {
                let status = dlg(banner, ID_UPDATE_STATUS);
                if !status.is_null() {
                    set_text_if_changed(status, &format!("Apocra v{ver} is available"));
                }
                self.set_banner_buttons_enabled(true);
            }
            self.layout_update_banner();
            unsafe {
                SetWindowPos(
                    banner,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOACTIVATE,
                );
            }
        } else {
            self.destroy_banner();
        }
        if was_shown != version.is_some() {
            self.main.resize_page_container();
            self.main.layout();
        }
    }

    fn set_banner_buttons_enabled(&self, enabled: bool) {
        let banner = self.banner_hwnd.get();
        if banner.is_null() {
            return;
        }
        for id in [ID_UPDATE_NOW, ID_UPDATE_SKIP, ID_UPDATE_LATER] {
            let btn = dlg(banner, id);
            if !btn.is_null() {
                unsafe { EnableWindow(btn, i32::from(enabled)) };
            }
        }
    }

    fn set_banner_status(&self, text: &str) {
        let banner = self.banner_hwnd.get();
        if banner.is_null() {
            return;
        }
        let status = dlg(banner, ID_UPDATE_STATUS);
        if !status.is_null() {
            set_text_if_changed(status, text);
            invalidate(status);
        }
    }

    pub fn begin_update_check(&self, manual: bool) {
        if self.update_checking.get() {
            if manual {
                self.update_check_manual.set(true);
            }
            return;
        }
        self.update_check_manual.set(false);
        self.update_checking.set(true);
        observe::emit(|| Event::UpdateCheckStarted);

        let target = self.main.hwnd() as isize;
        let check_id = NEXT_UPDATE_CHECK_ID.fetch_add(1, Ordering::Relaxed);
        std::thread::spawn(move || {
            let result = update::fetch_latest_release();
            store_update_check(check_id, UpdateCheckDone { manual, result });
            if unsafe { PostMessageW(target as HWND, WM_APP_UPDATE_CHECK, 0, check_id as isize) }
                == 0
            {
                let _ = take_update_check(check_id);
            }
        });
    }

    fn on_update_check_done(&self, done: UpdateCheckDone) {
        self.update_checking.set(false);
        let manual = done.manual || self.update_check_manual.replace(false);
        let decision = self
            .ctrl
            .borrow_mut()
            .on_update_check_result(done.result, manual);
        match decision {
            UpdateDecision::Prompt(release) => {
                self.sync_update_banner();
                if manual && self.main.page.get() == Page::Settings(SettingsSection::General) {
                    self.main
                        .set_message(&format!("v{} available.", release.version), false);
                }
            }
            UpdateDecision::UpToDate => {
                if manual && self.main.page.get() == Page::Settings(SettingsSection::General) {
                    self.main.set_message("You are up to date.", false);
                }
            }
            UpdateDecision::ShowError(msg) => {
                if manual && self.main.page.get() == Page::Settings(SettingsSection::General) {
                    self.main.set_message(msg, true);
                }
            }
            UpdateDecision::SilentIgnore => {}
        }
    }

    pub fn begin_update_apply(&self) {
        if self.update_applying.get() {
            return;
        }
        let Some(release) = self.ctrl.borrow().pending_update().cloned() else {
            return;
        };
        let Ok(current_exe) = std::env::current_exe() else {
            self.set_banner_status("Could not locate executable.");
            observe::emit(|| Event::UpdateApplyResult { status: "failed" });
            return;
        };
        let generation = self.ctrl.borrow().generation();
        let new_exe = update::exe_with_suffix(&current_exe, ".new");
        self.update_applying.set(true);
        self.set_banner_buttons_enabled(false);
        self.set_banner_status("Downloading and verifying…");

        let target = self.main.hwnd() as isize;
        let apply_id = NEXT_UPDATE_APPLY_ID.fetch_add(1, Ordering::Relaxed);
        std::thread::spawn(move || {
            let result = update::download_and_verify(&release, &new_exe);
            store_update_apply(
                apply_id,
                UpdateApplyDone {
                    generation,
                    new_exe,
                    result,
                },
            );
            if unsafe { PostMessageW(target as HWND, WM_APP_UPDATE_DONE, 0, apply_id as isize) }
                == 0
                && let Some(done) = take_update_apply(apply_id)
            {
                let _ = std::fs::remove_file(&done.new_exe);
            }
        });
    }

    fn on_update_apply_done(&self, done: UpdateApplyDone) {
        self.update_applying.set(false);
        if self.ctrl.borrow().generation() != done.generation
            || unsafe { IsWindowEnabled(self.main.hwnd()) } == 0
            || self.main.page.get() == Page::PendingPassword
            || self.ctrl.borrow().pending_update().is_none()
        {
            let _ = std::fs::remove_file(&done.new_exe);
            return;
        }
        if let Err(msg) = done.result {
            let _ = std::fs::remove_file(&done.new_exe);
            self.set_banner_buttons_enabled(true);
            self.set_banner_status(msg);
            observe::emit(|| Event::UpdateApplyResult { status: "failed" });
            return;
        }
        let Ok(current_exe) = std::env::current_exe() else {
            let _ = std::fs::remove_file(&done.new_exe);
            self.set_banner_buttons_enabled(true);
            self.set_banner_status("Could not locate executable.");
            observe::emit(|| Event::UpdateApplyResult { status: "failed" });
            return;
        };
        if let Err(msg) = update::swap_binaries(&current_exe, &done.new_exe) {
            self.set_banner_buttons_enabled(true);
            self.set_banner_status(msg);
            observe::emit(|| Event::UpdateApplyResult { status: "failed" });
            return;
        }
        let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
        self.shutdown();
        let mutex = self.instance_mutex.replace(null_mut());
        if !mutex.is_null() {
            unsafe { CloseHandle(mutex) };
        }
        let _ = update::relaunch(&current_exe, &args);
        observe::emit(|| Event::UpdateApplyResult { status: "applied" });
        observe::flush();
        unsafe { PostQuitMessage(0) };
    }

    pub fn skip_pending_update(&self) {
        let Some(ver) = self.ctrl.borrow().pending_update().map(|r| r.version) else {
            return;
        };
        self.ctrl.borrow_mut().skip_update_version(ver);
        self.sync_update_banner();
    }

    pub fn remind_update_later(&self) {
        self.ctrl.borrow_mut().remind_update_later();
        self.sync_update_banner();
    }

    /// Runs on quit and at Windows session end.
    fn shutdown(&self) {
        self.hotkey_recording.set(false);
        self.unregister_popup_hotkey();
        let p = self.platform();
        self.ctrl.borrow_mut().shutdown(&p);
        clear_pending_unlocks();
        clear_pending_update_checks();
        clear_pending_update_applies();
        self.destroy_banner();
        self.main.clear_revealed_state();
        self.popup.clear_revealed_state();
        filter_popup::close();
        generator_popup::close();
        self.main.wipe_secret_fields();
        self.popup.wipe_secret_fields();
        self.main.wipe_import_state();
        self.popup.wipe_import_state();
        self.main.destroy_list_container();
        self.popup.destroy_list_container();
        self.main.destroy_security_container();
        self.popup.destroy_security_container();
        tray::remove(self.main.hwnd());
        self.notifications.stop(self.main.hwnd());
        observe::emit(|| Event::AppStopping);
        observe::flush();
    }

    fn ui_prefs(&self) -> UiPrefs {
        self.ctrl.borrow().ui_prefs()
    }

    /// Applies the controller's theme if it isn't the one showing.
    fn sync_theme(&self) {
        let choice = self.ui_prefs().theme;
        if choice != self.shown_theme.get() {
            self.apply_theme();
        }
    }

    /// Re-applies the theme, after the setting or the system's own one changed.
    pub fn apply_theme(&self) {
        let choice = self.ui_prefs().theme;
        self.shown_theme.set(choice);
        let theme = Theme::new(choice);
        observe::emit(|| Event::ThemeApplied { dark: theme.dark });
        *self.theme.borrow_mut() = theme;
        let dark = {
            let t = self.theme.borrow();
            t.dark && !t.high_contrast
        };
        for s in [&self.main, &self.popup] {
            if s.page.get() != Page::List {
                s.destroy_list_container();
            }
            if s.page.get() != Page::Settings(SettingsSection::Security) {
                s.destroy_security_container();
            }
            style_titlebar_dark(s.hwnd(), dark);
            unsafe extern "system" fn restyle(child: HWND, dark: LPARAM) -> BOOL {
                let use_dark = dark != 0;
                if is_class(child, "combobox") {
                    style_control_dark(child, "DarkMode_CFD", use_dark);
                } else if is_class(child, super::list::LIST_CLASS) || is_class(child, PAGE_CLASS) {
                    style_control_dark(child, "DarkMode_Explorer", use_dark);
                }
                1
            }
            unsafe {
                EnumChildWindows(s.hwnd(), Some(restyle), LPARAM::from(dark));
                RedrawWindow(
                    s.hwnd(),
                    null(),
                    null_mut(),
                    RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
                );
            }
        }
        filter_popup::on_theme_changed();
        generator_popup::on_theme_changed();
        let banner = self.banner_hwnd.get();
        if !banner.is_null() {
            unsafe {
                RedrawWindow(
                    banner,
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

    fn set_title_hover(&self, btn: TitleBtn) {
        if self.title_hover.replace(btn) != btn {
            let rc = self.main.titlebar_rect();
            unsafe { InvalidateRect(self.main.hwnd(), &rc, 0) };
        }
    }

    fn set_title_pressed(&self, btn: TitleBtn) {
        if self.title_pressed.replace(btn) != btn {
            let rc = self.main.titlebar_rect();
            unsafe { InvalidateRect(self.main.hwnd(), &rc, 0) };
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

/// Shows a custom themed confirmation modal for destructive actions.
/// Returns `true` only if the user explicitly confirms.
pub fn confirm_modal(owner: HWND, title: &str, text: &str, confirm_label: &str) -> bool {
    let app = app();
    let opened = app.ctrl.borrow().generation();
    let dpi = dpi_of(owner);
    let d = |v| scale(v, dpi);
    let w = d(420);
    let h = d(168);

    let mut owner_rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe { GetWindowRect(owner, &mut owner_rc) };
    let x = owner_rc.left + ((owner_rc.right - owner_rc.left) - w) / 2;
    let y = owner_rc.top + ((owner_rc.bottom - owner_rc.top) - h) / 2;

    let modal = unsafe {
        CreateWindowExW(
            WS_EX_CONTROLPARENT | WS_EX_DLGMODALFRAME,
            wide(MODAL_CLASS).as_ptr(),
            wide(title).as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            x,
            y,
            w,
            h,
            owner,
            null_mut(),
            hinstance(),
            null(),
        )
    };
    if modal.is_null() {
        return false;
    }

    let state = Box::new(ModalState {
        done: false,
        confirmed: false,
        dpi,
    });
    let state_ptr = Box::into_raw(state);
    unsafe { SetWindowLongPtrW(modal, GWLP_USERDATA, state_ptr as isize) };

    let (body_font, button_font) = {
        let fonts = app.main.fonts.borrow();
        (fonts.body, fonts.button)
    };
    let pad = d(24);
    let lbl = make(modal, "STATIC", text, SS_LEFT | SS_NOPREFIX, 0, 10);
    Style::PanelLabel.apply(lbl);
    set_font(lbl, body_font);
    let msg_h = text_height(lbl, w - pad * 2, body_font).max(d(56));
    place(lbl, pad, pad, w - pad * 2, msg_h);

    let btn_h = d(36);
    // Grows for a long message, which would otherwise lose its last lines.
    let needed = pad + msg_h + d(20) + btn_h + pad;
    let h = if needed > h {
        place(modal, x, y - (needed - h) / 2, w, needed);
        needed
    } else {
        h
    };
    let btn_y = h - pad - btn_h;
    let del_w = d(96);
    let cancel_w = d(96);
    let btn_gap = d(8);

    let del_btn = make(
        modal,
        "BUTTON",
        confirm_label,
        BS_OWNERDRAW as u32 | WS_TABSTOP,
        0,
        IDYES,
    );
    Style::DangerSolid.apply(del_btn);
    set_font(del_btn, button_font);
    place(
        del_btn,
        w - pad - cancel_w - btn_gap - del_w,
        btn_y,
        del_w,
        btn_h,
    );

    let cancel_btn = make(
        modal,
        "BUTTON",
        "Cancel",
        BS_OWNERDRAW as u32 | WS_TABSTOP,
        0,
        IDCANCEL,
    );
    Style::Outline.apply(cancel_btn);
    set_font(cancel_btn, button_font);
    place(cancel_btn, w - pad - cancel_w, btn_y, cancel_w, btn_h);

    unsafe {
        EnableWindow(owner, 0);
        ShowWindow(modal, SW_SHOW);
        SetForegroundWindow(modal);
        SetFocus(cancel_btn);
    }

    let mut msg = unsafe { std::mem::zeroed::<MSG>() };
    let mut quit_code: Option<WPARAM> = None;
    let mut outdated = false;
    loop {
        // A lock or switch: the text may name an account, and on a shared login
        // the next person could be reading it, or answering for someone else.
        if app.ctrl.borrow().generation() != opened {
            outdated = true;
            break;
        }
        if unsafe { (*state_ptr).done } {
            break;
        }
        let got = unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) };
        if got <= 0 {
            if got == 0 {
                quit_code = Some(msg.wParam);
            }
            break;
        }
        app.on_loop_message(&msg);
        let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
        let handled = root == modal && unsafe { IsDialogMessageW(modal, &msg) } != 0;
        if !handled {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    let confirmed = !outdated && unsafe { (*state_ptr).confirmed };
    unsafe {
        SetWindowLongPtrW(modal, GWLP_USERDATA, 0);
        drop(Box::from_raw(state_ptr));
        EnableWindow(owner, 1);
        DestroyWindow(modal);
        // When outdated, the tray popup may be what is in use.
        if !outdated {
            SetForegroundWindow(owner);
        }
        if let Some(code) = quit_code {
            PostQuitMessage(code as i32);
        }
    }
    confirmed
}

struct ModalState {
    done: bool,
    confirmed: bool,
    dpi: i32,
}

unsafe extern "system" fn modal_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ModalState;
        let app = app();
        match msg {
            WM_COMMAND => {
                let id = loword(w) as i32;
                let code = hiword(w);
                // BN_DOUBLECLICKED shares numeric value 5 with LBN_KILLFOCUS
                // and CBN_EDITCHANGE, so require a BUTTON sender.
                let is_click = code == BN_CLICKED
                    || (code == BN_DOUBLECLICKED && l != 0 && is_class(l as HWND, "BUTTON"));
                if is_click && !state_ptr.is_null() {
                    if id == IDYES {
                        (*state_ptr).confirmed = true;
                        (*state_ptr).done = true;
                    } else if id == IDCANCEL {
                        (*state_ptr).confirmed = false;
                        (*state_ptr).done = true;
                    } else if id == IDOK {
                        let focus = GetFocus();
                        let fid = if !focus.is_null() {
                            GetDlgCtrlID(focus)
                        } else {
                            IDCANCEL
                        };
                        (*state_ptr).confirmed = fid == IDYES;
                        (*state_ptr).done = true;
                    }
                }
                0
            }
            WM_CLOSE => {
                if !state_ptr.is_null() {
                    (*state_ptr).confirmed = false;
                    (*state_ptr).done = true;
                }
                0
            }
            WM_DRAWITEM => {
                let item = &*(l as *const DRAWITEMSTRUCT);
                if item.CtlType == ODT_BUTTON {
                    let theme = app.theme.borrow();
                    let fonts = app.main.fonts.borrow();
                    let dpi = if state_ptr.is_null() {
                        dpi_of(hwnd)
                    } else {
                        (*state_ptr).dpi
                    };
                    draw_button(item, &theme, &fonts, app.hover.get() == item.hwndItem, dpi);
                }
                1
            }
            WM_CTLCOLORSTATIC => {
                let dc = w as HDC;
                let theme = app.theme.borrow();
                SetTextColor(dc, theme.text);
                SetBkColor(dc, theme.panel);
                theme.panel_brush() as LRESULT
            }
            WM_ERASEBKGND => {
                let mut rc = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                FillRect(w as HDC, &rc, app.theme.borrow().panel_brush());
                1
            }
            WM_PAINT => {
                let mut ps = std::mem::zeroed::<PAINTSTRUCT>();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut rc = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let theme = app.theme.borrow();
                frame_rect_pen(dc, &rc, theme.border_pen());
                EndPaint(hwnd, &ps);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

/// Returns `true` when screen coordinates `l` fall inside the main window's
/// resize border so child containers return `HTTRANSPARENT` and let
/// `ApocraWindow`'s `WM_NCHITTEST` handle side and bottom resizing.
pub(super) fn on_resize_border(top_level: HWND, l: LPARAM) -> bool {
    let Some(s) = surface_of(top_level) else {
        return false;
    };
    if !s.is_main() || unsafe { IsZoomed(top_level) } != 0 {
        return false;
    }
    let mut pt = POINT {
        x: (l & 0xFFFF) as u16 as i16 as i32,
        y: ((l >> 16) & 0xFFFF) as u16 as i16 as i32,
    };
    unsafe { ScreenToClient(top_level, &mut pt) };
    let (w_c, h_c) = client_size(top_level);
    let edge = scale(6, s.dpi.get());
    pt.x < edge || pt.x >= w_c - edge || pt.y < edge || pt.y >= h_c - edge
}

unsafe extern "system" fn banner_wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let top_level = unsafe { GetParent(hwnd) };
    match msg {
        WM_NCHITTEST if on_resize_border(top_level, l) => HTTRANSPARENT as LRESULT,
        WM_COMMAND | WM_DRAWITEM | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => unsafe {
            SendMessageW(top_level, msg, w, l)
        },
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_buffered(hwnd, |dc, w, h| {
                let theme = app().theme.borrow();
                let full = RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                };
                let line = RECT {
                    left: 0,
                    top: (h - 1).max(0),
                    right: w,
                    bottom: h,
                };
                unsafe {
                    FillRect(dc, &full, theme.panel_brush());
                    FillRect(dc, &line, theme.divider_brush());
                }
            });
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
}

unsafe extern "system" fn page_wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let top_level = unsafe { GetParent(hwnd) };
    match msg {
        WM_NCHITTEST if on_resize_border(top_level, l) => HTTRANSPARENT as LRESULT,
        WM_COMMAND | WM_DRAWITEM | WM_MEASUREITEM | WM_NOTIFY | WM_CTLCOLORSTATIC
        | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN | WM_VSCROLL | WM_MOUSEWHEEL => unsafe {
            SendMessageW(top_level, msg, w, l)
        },
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            if let Some(s) = surface_of(top_level) {
                s.paint_page(hwnd);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
}

impl App {
    /// Whether a handler that uses the controller would run in the middle of
    /// code already using it, and so panic (which aborts) or act on state half
    /// changed.
    pub fn must_defer(&self) -> bool {
        if clipboard::is_busy() {
            return true;
        }
        if self.ctrl.try_borrow_mut().is_ok() {
            return false;
        }
        // Mutably borrowed, any use would panic. Only read, a handler on this
        // thread may read too, but one delivered from another thread may write.
        self.ctrl.try_borrow().is_err() || unsafe { InSendMessage() } != 0
    }
}

/// Puts off a message that arrived while the controller was in use. Returns
/// `None` for messages whose handlers never use it (painting, colours, hit
/// testing and anything left to `DefWindowProcW`), which run as usual.
///
/// Every new `window_proc` arm must be placed: here if it can reach the
/// controller, otherwise it is safe as it is.
unsafe fn defer_reentered(
    app: &App,
    s: &Surface,
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
) -> Option<LRESULT> {
    unsafe {
        let os_lock = if s.is_main() {
            os_events::event_of(msg, w)
        } else {
            None
        };
        let cancels_copy = match msg {
            WM_COMMAND => loword(w) as i32 == ID_LOCK,
            WM_APP_QUIT => true,
            _ => os_lock.is_some() && app.os_lock_cancels_copy.get(),
        };
        if cancels_copy {
            clipboard::cancel_write();
        }
        if let Some(event) = os_lock {
            app.pending_os_lock.set(Some(event));
            // Not the same message: some values of these carry pointers.
            PostMessageW(hwnd, WM_APP_OS_LOCK, 0, 0);
            return Some(os_events::result_of(msg));
        }
        match msg {
            // These carry only values, so the same message can simply be posted.
            WM_COMMAND | WM_CLOSE | WM_TIMER | WM_SIZE | WM_SETFOCUS | WM_VSCROLL
            | WM_MOUSEWHEEL | WM_HOTKEY | WM_APP_TRAY | WM_APP_UNLOCKED | WM_APP_CLICK
            | WM_APP_QUIT | WM_APP_PROFILE | WM_APP_THEME | WM_APP_DPI | WM_APP_ACTIVATION
            | WM_APP_OS_LOCK | WM_APP_AFTER_LOCK | WM_APP_UPDATE_CHECK | WM_APP_UPDATE_DONE => {
                PostMessageW(hwnd, msg, w, l);
                Some(0)
            }
            _ if msg == app.msg_activate || msg == app.msg_taskbar_created => {
                PostMessageW(hwnd, msg, w, l);
                Some(0)
            }
            WM_SETTINGCHANGE => {
                // The name is only valid during this message.
                if s.is_main() && is_colour_change(l) {
                    PostMessageW(hwnd, WM_APP_THEME, 0, 0);
                }
                Some(0)
            }
            WM_DPICHANGED => {
                let bounds = *(l as *const RECT);
                s.deferred_dpi.set(Some((hiword(w) as i32, bounds)));
                PostMessageW(hwnd, WM_APP_DPI, 0, 0);
                Some(0)
            }
            WM_ACTIVATE => {
                if loword(w) == WA_INACTIVE {
                    s.saved_focus.set(GetFocus());
                }
                PostMessageW(hwnd, WM_APP_ACTIVATION, w, 0);
                Some(DefWindowProcW(hwnd, msg, w, l))
            }
            WM_ENDSESSION if w != 0 => {
                // The process may end as soon as this returns, so this can't wait.
                clipboard::stop_writing();
                let main = app.main.hwnd();
                let _ = clipboard::clear_if_ours(main);
                tray::remove(main);
                PostMessageW(main, WM_APP_QUIT, 0, 0);
                Some(0)
            }
            _ => None,
        }
    }
}

/// SAFETY: `l` is the `lParam` of a `WM_SETTINGCHANGE` being handled.
unsafe fn is_colour_change(l: LPARAM) -> bool {
    if l == 0 {
        return false;
    }
    unsafe {
        let name = l as *const u16;
        let len = (0..64).take_while(|&i| *name.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(name, len)) == "ImmersiveColorSet"
    }
}

fn on_activation(app: &App, s: &Surface, w: WPARAM) {
    if loword(w) == WA_INACTIVE {
        if s.is_popup() {
            app.hide_popup();
        } else if s.is_main() {
            app.cancel_hotkey_recording();
        }
    } else if s.is_main() {
        filter_popup::on_main_activated();
        generator_popup::on_main_activated();
        // It may have been changed in Windows Settings meanwhile.
        pages::refresh_startup(s);
    }
}

fn on_dpi_changed(s: &Surface, dpi: i32, suggested: RECT) {
    if s.is_main() {
        filter_popup::close();
        generator_popup::close();
    }
    s.set_dpi(dpi);
    if s.is_main() {
        unsafe {
            SetWindowPos(
                s.hwnd(),
                null_mut(),
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let Some(s) = surface_of(hwnd) else {
            return DefWindowProcW(hwnd, msg, w, l);
        };
        let app = app();

        if app.must_defer()
            && let Some(result) = defer_reentered(app, s, hwnd, msg, w, l)
        {
            return result;
        }

        if msg == app.msg_taskbar_created && s.is_main() {
            tray::add(hwnd, WM_APP_TRAY, app.is_locked());
            // Windows can lock while that waits for Explorer.
            tray::set_locked(hwnd, app.is_locked());
            return 0;
        }
        if msg == app.msg_activate && s.is_main() {
            if w != 0 {
                app.toggle_popup_external("second instance");
            } else {
                app.show_main();
            }
            return 0;
        }

        match msg {
            WM_NCCALCSIZE if s.is_main() && w != 0 => {
                let params = &mut *(l as *mut NCCALCSIZE_PARAMS);
                if IsZoomed(hwnd) != 0 {
                    let dpi = dpi_of(hwnd) as u32;
                    let fx = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi)
                        + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    let fy = GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi)
                        + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    params.rgrc[0].left += fx;
                    params.rgrc[0].top += fy;
                    params.rgrc[0].right -= fx;
                    params.rgrc[0].bottom -= fy;
                }
                WVR_REDRAW as LRESULT
            }
            WM_NCHITTEST if s.is_main() => {
                let mut pt = POINT {
                    x: (l & 0xFFFF) as u16 as i16 as i32,
                    y: ((l >> 16) & 0xFFFF) as u16 as i16 as i32,
                };
                ScreenToClient(hwnd, &mut pt);
                let (w_c, h_c) = client_size(hwnd);
                let dpi = s.dpi.get();
                let edge = scale(6, dpi);
                if IsZoomed(hwnd) == 0 {
                    let left = pt.x < edge;
                    let right = pt.x >= w_c - edge;
                    let top = pt.y < edge;
                    let bottom = pt.y >= h_c - edge;
                    if top && left {
                        return HTTOPLEFT as LRESULT;
                    }
                    if top && right {
                        return HTTOPRIGHT as LRESULT;
                    }
                    if bottom && left {
                        return HTBOTTOMLEFT as LRESULT;
                    }
                    if bottom && right {
                        return HTBOTTOMRIGHT as LRESULT;
                    }
                    if left {
                        return HTLEFT as LRESULT;
                    }
                    if right {
                        return HTRIGHT as LRESULT;
                    }
                    if top {
                        return HTTOP as LRESULT;
                    }
                    if bottom {
                        return HTBOTTOM as LRESULT;
                    }
                }
                if pt.y < s.top_offset() {
                    return match s.titlebar_hit(pt.x, pt.y) {
                        TitleBtn::Min => HTMINBUTTON as LRESULT,
                        TitleBtn::Max => HTMAXBUTTON as LRESULT,
                        TitleBtn::Close => HTCLOSE as LRESULT,
                        TitleBtn::None => HTCAPTION as LRESULT,
                    };
                }
                HTCLIENT as LRESULT
            }
            WM_NCMOUSEMOVE if s.is_main() => {
                let btn = match w as u32 {
                    HTMINBUTTON => TitleBtn::Min,
                    HTMAXBUTTON => TitleBtn::Max,
                    HTCLOSE => TitleBtn::Close,
                    _ => TitleBtn::None,
                };
                app.set_title_hover(btn);
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
                0
            }
            WM_NCMOUSELEAVE if s.is_main() => {
                app.set_title_hover(TitleBtn::None);
                app.set_title_pressed(TitleBtn::None);
                0
            }
            WM_NCLBUTTONDOWN if s.is_main() => {
                let btn = match w as u32 {
                    HTMINBUTTON => TitleBtn::Min,
                    HTMAXBUTTON => TitleBtn::Max,
                    HTCLOSE => TitleBtn::Close,
                    _ => TitleBtn::None,
                };
                if btn != TitleBtn::None {
                    app.set_title_pressed(btn);
                    return 0;
                }
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_NCLBUTTONUP if s.is_main() => {
                let pressed = app.title_pressed.replace(TitleBtn::None);
                let hit = match w as u32 {
                    HTMINBUTTON => TitleBtn::Min,
                    HTMAXBUTTON => TitleBtn::Max,
                    HTCLOSE => TitleBtn::Close,
                    _ => TitleBtn::None,
                };
                if pressed != TitleBtn::None {
                    let rc = s.titlebar_rect();
                    InvalidateRect(hwnd, &rc, 0);
                    if pressed == hit {
                        match hit {
                            TitleBtn::Min => {
                                ShowWindow(hwnd, SW_MINIMIZE);
                            }
                            TitleBtn::Max => {
                                let cmd = if IsZoomed(hwnd) != 0 {
                                    SW_RESTORE
                                } else {
                                    SW_MAXIMIZE
                                };
                                ShowWindow(hwnd, cmd);
                            }
                            TitleBtn::Close => {
                                PostMessageW(hwnd, WM_CLOSE, 0, 0);
                            }
                            TitleBtn::None => {}
                        };
                    }
                    return 0;
                }
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_COMMAND => {
                let id = loword(w) as i32;
                let code = hiword(w);
                // Only deliberate actions count as activity. Focus notifications
                // must not: switching to another app would postpone auto-lock.
                // Note: CBN_SELCHANGE and LBN_SELCHANGE share numeric value 1,
                // so always route strictly by control ID.
                // Note: BN_DOUBLECLICKED shares numeric value 5 with LBN_KILLFOCUS
                // and CBN_EDITCHANGE, so require a BUTTON sender.
                match code {
                    BN_CLICKED if id == ID_OK || id == pages::ID_BACK || l != 0 => {
                        app.touch();
                        PostMessageW(hwnd, WM_APP_CLICK, id as usize, 0);
                    }
                    BN_DOUBLECLICKED if l != 0 && is_class(l as HWND, "BUTTON") => {
                        app.touch();
                        PostMessageW(hwnd, WM_APP_CLICK, id as usize, 0);
                    }
                    EN_CHANGE if id == ID_SEARCH => {
                        if !s.list.suppress_bind.get() {
                            let query = get_text(s.child(ID_SEARCH));
                            s.list.top.set(0);
                            list::refilter(s, &query);
                        }
                    }
                    EN_CHANGE if id == ID_TAGS_SEARCH => {
                        pages::populate_tags_list(s);
                    }
                    EN_CHANGE if id == ID_PLATFORM || id == ID_EMAIL => {
                        suggest::refresh(s, id);
                    }
                    EN_SETFOCUS if id == ID_PLATFORM || id == ID_EMAIL => {
                        invalidate(s.page_hwnd());
                        suggest::refresh(s, id);
                    }
                    EN_KILLFOCUS if id == ID_PLATFORM || id == ID_EMAIL => {
                        invalidate(s.page_hwnd());
                        suggest::on_kill_focus(s, id);
                    }
                    EN_SETFOCUS | EN_KILLFOCUS => invalidate(s.page_hwnd()),
                    CBN_DROPDOWN
                        if matches!(
                            id,
                            ID_PROFILE_PICKER
                                | pages::ID_AUTOLOCK
                                | pages::ID_CACHE
                                | pages::ID_CLIPCLEAR
                        ) =>
                    {
                        let dark = {
                            let t = app.theme.borrow();
                            t.dark && !t.high_contrast
                        };
                        if dark && l != 0 {
                            style_control_dark(l as HWND, "DarkMode_CFD", true);
                        }
                    }
                    CBN_SELENDCANCEL if id == ID_PROFILE_PICKER => {
                        // Esc or a click away: close-up must not commit the highlight.
                        profiles::restore_picked(s);
                    }
                    CBN_SELCHANGE | CBN_CLOSEUP if id == ID_PROFILE_PICKER => {
                        app.touch();
                        // While the list is open this is only a highlight moving.
                        let closed = code == CBN_SELCHANGE
                            && SendMessageW(l as HWND, CB_GETDROPPEDSTATE, 0, 0) == 0;
                        if code == CBN_CLOSEUP || closed {
                            PostMessageW(hwnd, WM_APP_PROFILE, usize::from(closed), 0);
                        }
                    }
                    CBN_SELCHANGE if id == ID_SUGGEST || id == ID_TAGS_LIST => {
                        app.touch();
                        pages::on_listbox_selchange(s, id);
                    }
                    CBN_SELCHANGE
                        if matches!(
                            id,
                            pages::ID_AUTOLOCK | pages::ID_CACHE | pages::ID_CLIPCLEAR
                        ) =>
                    {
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
            WM_APP_PROFILE => {
                profiles::on_picked(s, w != 0);
                0
            }
            WM_APP_CLICK => {
                // Ignore clicks posted to a top-level window disabled by a modal.
                if IsWindowEnabled(hwnd) == 0 {
                    return 0;
                }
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
                if let Some(done) = take_unlock_done(l as u64) {
                    app.on_unlock_done(done);
                }
                0
            }
            WM_APP_UPDATE_CHECK if s.is_main() => {
                if let Some(done) = take_update_check(l as u64) {
                    app.on_update_check_done(done);
                }
                0
            }
            WM_APP_UPDATE_DONE if s.is_main() => {
                if let Some(done) = take_update_apply(l as u64) {
                    app.on_update_apply_done(done);
                }
                0
            }
            WM_APP_THEME_COMBOS => {
                let dark = {
                    let t = app.theme.borrow();
                    t.dark && !t.high_contrast
                };
                let page_h = s.page_hwnd();
                if dark && !page_h.is_null() {
                    unsafe extern "system" fn theme_combo(child: HWND, _l: LPARAM) -> BOOL {
                        if is_class(child, "combobox") {
                            style_control_dark(child, "DarkMode_CFD", true);
                            invalidate(child);
                        }
                        1
                    }
                    EnumChildWindows(page_h, Some(theme_combo), 0);
                }
                0
            }
            WM_WTSSESSION_CHANGE | WM_POWERBROADCAST if s.is_main() => {
                match os_events::event_of(msg, w) {
                    Some(event) => {
                        app.on_os_lock(event);
                        os_events::result_of(msg)
                    }
                    None => DefWindowProcW(hwnd, msg, w, l),
                }
            }
            WM_APP_OS_LOCK if s.is_main() => {
                app.handle_pending_os_lock();
                0
            }
            WM_APP_AFTER_LOCK if s.is_main() => {
                if app.is_locked() {
                    EndMenu();
                    close_dialogs();
                }
                0
            }
            WM_TIMER if w == TIMER_NOTIFICATIONS && s.is_main() => {
                app.notifications.retry(hwnd, TIMER_NOTIFICATIONS);
                0
            }
            WM_TIMER => {
                app.on_timer(w);
                0
            }
            WM_HOTKEY if s.is_main() && w == HOTKEY_POPUP_ID as usize => {
                app.toggle_popup_external("hotkey");
                0
            }
            WM_NOTIFY => {
                let hdr = &*(l as *const NMHDR);
                if hdr.code == NM_CUSTOMDRAW {
                    let cd = &*(l as *const NMCUSTOMDRAW);
                    let style = Style::of(cd.hdr.hwndFrom);
                    if matches!(style, Style::Segment | Style::SegmentActive | Style::Toggle)
                        && cd.dwDrawStage == CDDS_PREPAINT
                    {
                        let mut state = 0u32;
                        if cd.uItemState & CDIS_SELECTED != 0 {
                            state |= ODS_SELECTED;
                        }
                        if cd.uItemState & CDIS_FOCUS != 0 {
                            state |= ODS_FOCUS;
                        }
                        if cd.uItemState & CDIS_DISABLED != 0 {
                            state |= ODS_DISABLED;
                        }
                        // Not every checkbox is told of keyboard cues in its item
                        // state, so a toggle asks its window.
                        let cues = if style == Style::Toggle {
                            let ui = SendMessageW(cd.hdr.hwndFrom, WM_QUERYUISTATE, 0, 0);
                            ui as u32 & UISF_HIDEFOCUS == 0
                        } else {
                            cd.uItemState & CDIS_SHOWKEYBOARDCUES != 0
                        };
                        if !cues {
                            state |= ODS_NOFOCUSRECT;
                        }
                        let item = DRAWITEMSTRUCT {
                            CtlType: ODT_BUTTON,
                            CtlID: cd.hdr.idFrom as u32,
                            itemID: 0,
                            itemAction: ODA_DRAWENTIRE,
                            itemState: state,
                            hwndItem: cd.hdr.hwndFrom,
                            hDC: cd.hdc,
                            rcItem: cd.rc,
                            itemData: 0,
                        };
                        let theme = app.theme.borrow();
                        let fonts = s.fonts.borrow();
                        draw_button(
                            &item,
                            &theme,
                            &fonts,
                            app.hover.get() == cd.hdr.hwndFrom,
                            s.dpi.get(),
                        );
                        return CDRF_SKIPDEFAULT as LRESULT;
                    }
                }
                0
            }
            WM_DRAWITEM => {
                let item = &*(l as *const DRAWITEMSTRUCT);
                let theme = app.theme.borrow();
                let fonts = s.fonts.borrow();
                if item.CtlType == ODT_BUTTON {
                    draw_button(
                        item,
                        &theme,
                        &fonts,
                        app.hover.get() == item.hwndItem,
                        s.dpi.get(),
                    );
                } else if item.CtlType == ODT_COMBOBOX {
                    draw_combo_item(item, &theme, &fonts, s.dpi.get());
                } else if item.CtlType == ODT_STATIC {
                    draw_required_label(item, &theme, &fonts);
                }
                1
            }
            WM_MEASUREITEM => {
                let info = &mut *(l as *mut MEASUREITEMSTRUCT);
                if info.CtlType == ODT_COMBOBOX {
                    info.itemHeight = scale(36, s.dpi.get()) as u32;
                }
                1
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
                let control = l as HWND;
                let dc = w as HDC;
                let theme = app.theme.borrow();
                let style = Style::of(control);
                let on_input = msg == WM_CTLCOLOREDIT || style == Style::Field;
                let on_panel = msg == WM_CTLCOLORLISTBOX || style.is_on_panel();
                let text = if style.is_muted_text() {
                    theme.muted
                } else if matches!(style, Style::Error | Style::PanelError) {
                    theme.danger
                } else {
                    theme.text
                };
                SetTextColor(dc, text);
                if on_input {
                    SetBkColor(dc, theme.input);
                    theme.input_brush() as LRESULT
                } else if on_panel {
                    SetBkColor(dc, theme.panel);
                    theme.panel_brush() as LRESULT
                } else {
                    SetBkColor(dc, theme.page);
                    theme.page_brush() as LRESULT
                }
            }
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                s.paint_toplevel();
                0
            }
            WM_SIZE => {
                if s.is_main() {
                    app.layout_update_banner();
                }
                s.resize_page_container();
                s.layout();
                if s.page.get() == Page::Settings(SettingsSection::Security) {
                    let (_, _, w, h) = s.page_bounds();
                    s.security_size.set((w, h));
                }
                if visible(hwnd) {
                    RedrawWindow(
                        hwnd,
                        null(),
                        null_mut(),
                        RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
                    );
                }
                0
            }
            WM_VSCROLL if s.is_scrollable_form() => {
                let cur = s.edit_scroll.get();
                let step = scale(28, s.dpi.get());
                let page = s.edit_page_h.get().max(step);
                let next = match loword(w) as i32 {
                    x if x == SB_LINEUP => cur - step,
                    x if x == SB_LINEDOWN => cur + step,
                    x if x == SB_PAGEUP => cur - page,
                    x if x == SB_PAGEDOWN => cur + page,
                    x if x == SB_TOP => 0,
                    x if x == SB_BOTTOM => s.edit_max_scroll.get(),
                    x if x == SB_THUMBTRACK || x == SB_THUMBPOSITION => {
                        let mut info = SCROLLINFO {
                            cbSize: size_of::<SCROLLINFO>() as u32,
                            fMask: SIF_TRACKPOS,
                            nMin: 0,
                            nMax: 0,
                            nPage: 0,
                            nPos: 0,
                            nTrackPos: 0,
                        };
                        GetScrollInfo(s.page_hwnd(), SB_VERT, &mut info);
                        info.nTrackPos
                    }
                    _ => cur,
                };
                s.set_edit_scroll(next);
                0
            }
            WM_MOUSEWHEEL if s.is_scrollable_form() => {
                let delta = hiword(w) as u16 as i16 as i32;
                let step = scale(48, s.dpi.get());
                let move_px = (delta * step) / WHEEL_DELTA as i32;
                s.set_edit_scroll(s.edit_scroll.get() - move_px);
                0
            }
            WM_GETMINMAXINFO if s.is_main() => {
                let info = &mut *(l as *mut MINMAXINFO);
                let dpi = dpi_of(hwnd);
                info.ptMinTrackSize = POINT {
                    x: scale(600, dpi),
                    y: scale(600, dpi),
                };
                0
            }
            WM_DPICHANGED => {
                on_dpi_changed(s, hiword(w) as i32, *(l as *const RECT));
                0
            }
            WM_APP_DPI => {
                if let Some((dpi, bounds)) = s.deferred_dpi.take() {
                    on_dpi_changed(s, dpi, bounds);
                }
                0
            }
            WM_SETTINGCHANGE => {
                if s.is_main() && is_colour_change(l) {
                    app.apply_theme();
                }
                0
            }
            WM_APP_THEME => {
                app.apply_theme();
                0
            }
            WM_ACTIVATE => {
                if loword(w) == WA_INACTIVE {
                    s.saved_focus.set(GetFocus());
                }
                on_activation(app, s, w);
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_APP_ACTIVATION => {
                // Skip a deactivation that has been undone since it was put off.
                if loword(w) != WA_INACTIVE || GetForegroundWindow() != hwnd {
                    on_activation(app, s, w);
                }
                0
            }
            WM_SETFOCUS => {
                let saved = s.saved_focus.get();
                let active = s.page_hwnd();
                let target = if !saved.is_null() && !active.is_null() && IsChild(active, saved) != 0
                {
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
                } else if matches!(s.page.get(), Page::Invalid { .. })
                    || app.ui_prefs().close_action == CloseAction::Quit
                {
                    app.quit();
                } else {
                    observe::emit(|| Event::WindowHidden {
                        window: Window::Main,
                    });
                    filter_popup::close();
                    generator_popup::close();
                    app.cancel_hotkey_recording();
                    s.mask_revealed();
                    s.wipe_import_state();
                    app.wipe_typed_master(s);
                    show(hwnd, false);
                }
                0
            }
            WM_ENDSESSION if w != 0 => {
                clipboard::stop_writing();
                app.shutdown();
                0
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

fn register_window_class() {
    let class = wide(WINDOW_CLASS);
    let page_class = wide(PAGE_CLASS);
    let modal_class = wide(MODAL_CLASS);
    let banner_class = wide(BANNER_CLASS);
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

        let pc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(page_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance(),
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: page_class.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&pc);

        let mc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(modal_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance(),
            hIcon: icon,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: modal_class.as_ptr(),
            hIconSm: icon,
        };
        RegisterClassExW(&mc);

        let bc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(banner_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance(),
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: banner_class.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&bc);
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
            wide("Apocra").as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
    std::process::exit(1);
}

/// Names an instance after a canonicalized path: a vault under `--vault`, the
/// data directory in profiles mode.
fn instance_tag(path: &Path) -> String {
    format!("Apocra-{:016x}", hash_lowered(&canonical_path_key(path)))
}

fn profiles_tag(root: &Path) -> String {
    format!(
        "Apocra-profiles-{:016x}",
        hash_lowered(&canonical_path_key(root))
    )
}

/// Resolves junctions, symlinks, `subst` drives, and 8.3 short names where the
/// path (or an existing ancestor) exists, normalizing ASCII case.
fn canonical_path_key(path: &Path) -> String {
    let mut existing = path;
    let mut tail = Vec::new();
    while existing.symlink_metadata().is_err() {
        let Some(name) = existing.file_name() else {
            return path.to_string_lossy().to_ascii_lowercase();
        };
        tail.push(name);
        match existing.parent() {
            Some(parent) if parent != existing => existing = parent,
            _ => return path.to_string_lossy().to_ascii_lowercase(),
        }
    }
    let resolved = match std::fs::canonicalize(existing) {
        Ok(mut base) => {
            for component in tail.into_iter().rev() {
                base.push(component);
            }
            base
        }
        Err(_) => path.to_path_buf(),
    };
    let text = resolved.to_string_lossy();
    let normalized = if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(stripped) = text.strip_prefix(r"\\?\") {
        stripped.to_owned()
    } else {
        text.into_owned()
    };
    normalized.to_ascii_lowercase()
}

fn hash_lowered(text: &str) -> u64 {
    text.to_lowercase()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// Moves a vault left by a version without profiles into a profile. Returns that
/// vault's path when it is invalid, can't be moved and is all there is: it then
/// gets the invalid-vault screen where it lies, as in single-vault mode.
fn adopt_single_vault(store: &Profiles) -> Option<(PathBuf, bool)> {
    let old = store.root().join("vault.db");
    if std::fs::symlink_metadata(&old).is_err() {
        return None;
    }
    // Held while moving, so an older Apocra can't open the file meanwhile.
    let name = wide(&instance_tag(&old));
    let (held, in_use) = unsafe {
        let handle = CreateMutexW(null(), 0, name.as_ptr());
        // A null handle is someone else's mutex that we may not open: also in use.
        (
            handle,
            handle.is_null() || GetLastError() == ERROR_ALREADY_EXISTS,
        )
    };
    let problem = if in_use {
        Some("Another Apocra is using it. Quit that one from its tray icon, then start Apocra again.".to_owned())
    } else {
        store.adopt_single_vault().err().map(|e| {
            observe::emit(|| Event::Failed {
                during: "moving the single vault into a profile",
                error: e.kind(),
            });
            e.to_string()
        })
    };
    if !held.is_null() {
        unsafe { CloseHandle(held) };
    }
    let problem = problem?;
    let message = format!(
        "Apocra found a vault at {} but could not move it into a profile. Nothing was moved.\n\n{problem}",
        old.display()
    );
    // Setup would look as if every password had been lost.
    if store.list().map_or(true, |list| list.is_empty()) {
        if !in_use {
            match Vault::open(&old) {
                Err(Error::UnsupportedFormat) => return Some((old, false)),
                Err(Error::NewerVersion) => return Some((old, true)),
                _ => {}
            }
        }
        fatal(&message);
    }
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(&message).as_ptr(),
            wide("Apocra").as_ptr(),
            MB_OK | MB_ICONWARNING,
        );
    }
    None
}

pub fn run() {
    let options = options::from_args().unwrap_or_else(|message| fatal(&message));
    let start_in_tray = options.start_in_tray;
    let open_popup = options.open_popup;
    let tag = match &options.location {
        Location::Vault(path) => instance_tag(path),
        Location::DataDir(root) => profiles_tag(root),
    };
    let msg_activate = unsafe { RegisterWindowMessageW(wide(&format!("{tag}-activate")).as_ptr()) };

    // The handle stays open for the life of the process (or until self-update
    // releases it right before relaunch), holding the name.
    let instance_mutex = unsafe {
        let handle = CreateMutexW(null(), 0, wide(&tag).as_ptr());
        // Access denied is an instance we may not open, such as an elevated one.
        if matches!(GetLastError(), ERROR_ALREADY_EXISTS | ERROR_ACCESS_DENIED) {
            if !handle.is_null() {
                CloseHandle(handle);
            }
            AllowSetForegroundWindow(ASFW_ANY);
            PostMessageW(HWND_BROADCAST, msg_activate, usize::from(open_popup), 0);
            return;
        }
        let controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES,
        };
        InitCommonControlsEx(&controls);
        handle
    };

    // Before any window or `Fonts::new`; on failure the fonts fall back to Segoe UI.
    super::kit::load_embedded_fonts();

    update::cleanup_stale_binaries();

    if options.debug
        && let Some(problem) = debug_console::start(options.log_file.as_deref(), request_quit)
    {
        unsafe {
            MessageBoxW(
                null_mut(),
                wide(&problem).as_ptr(),
                wide("Apocra").as_ptr(),
                MB_OK | MB_ICONWARNING,
            );
        }
    }
    let startup = match &options.location {
        Location::Vault(_) => None,
        Location::DataDir(root) => Some(startup::Entry::new(
            options.data_dir_given.then(|| root.clone()),
        )),
    };
    if let Some(entry) = &startup {
        entry.repair();
    }
    let (ctrl, single_vault, initial_page) = match options.location {
        Location::Vault(path) => {
            observe::emit(|| Event::AppStarted {
                vault: path.clone(),
                vault_exists: Vault::exists(&path),
            });
            let (vault, invalid_newer) = if Vault::exists(&path) {
                match Vault::open(&path) {
                    Ok(vault) => (Some(vault), None),
                    Err(Error::UnsupportedFormat) => (None, Some(false)),
                    Err(Error::NewerVersion) => (None, Some(true)),
                    Err(e) => fatal(&format!(
                        "Could not open the vault at {}.\n\n{e}",
                        path.display()
                    )),
                }
            } else {
                (None, None)
            };
            let page = match invalid_newer {
                Some(newer) => Page::Invalid { newer },
                None => Page::initial(vault.is_some()),
            };
            let mut ctrl = Controller::new(vault, tick());
            let state_dir = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            ctrl.set_update_state_dir(state_dir);
            (ctrl, Some(path), page)
        }
        Location::DataDir(root) => {
            // The data directory is logged, and profiles only by their random ids.
            observe::emit(|| Event::AppStarted {
                vault: root.clone(),
                vault_exists: root.join("profiles").is_dir() || root.join("vault.db").is_file(),
            });
            let store = Profiles::new(root.clone());
            store.finish_deletes();
            if let Some((path, newer)) = adopt_single_vault(&store) {
                let page = Page::Invalid { newer };
                (Controller::new(None, tick()), Some(path), page)
            } else {
                let ctrl = Controller::with_profiles(store, tick()).unwrap_or_else(|e| {
                    fatal(&format!(
                        "Could not read the profiles in {}.\n\n{e}",
                        root.display()
                    ))
                });
                let page = ctrl.profile_home().unwrap_or(Page::Setup);
                (ctrl, None, page)
            }
        }
    };
    // Setup, invalid and failed screens need the window, so --tray waits.
    let ready_for_tray = initial_page == Page::Unlock && ctrl.has_vault();
    let theme_choice = ctrl.ui_prefs().theme;

    let state: &'static App = Box::leak(Box::new(App {
        single_vault,
        ctrl: RefCell::new(ctrl),
        theme: RefCell::new(Theme::new(theme_choice)),
        shown_theme: Cell::new(theme_choice),
        main: Surface::new(Kind::Main),
        popup: Surface::new(Kind::Popup),
        filter_popup: FilterPopupState::new(),
        generator_popup: GeneratorPopupState::new(),
        startup,
        notifications: Notifications::new(),
        os_lock_cancels_copy: Cell::new(true),
        pending_os_lock: Cell::new(None),
        unlocking: Cell::new(false),
        instance_mutex: Cell::new(instance_mutex),
        banner_hwnd: Cell::new(null_mut()),
        update_checking: Cell::new(false),
        update_check_manual: Cell::new(false),
        update_applying: Cell::new(false),
        hotkey_recording: Cell::new(false),
        popup_hidden_at: Cell::new(0),
        hover: Cell::new(null_mut()),
        title_hover: Cell::new(TitleBtn::None),
        title_pressed: Cell::new(TitleBtn::None),
        msg_taskbar_created: unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) },
        msg_activate,
    }));
    APP.set(Some(state));

    register_window_class();
    list::register();
    filter_popup::register();
    generator_popup::register();
    create_window(
        &state.main,
        "Apocra",
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        WS_EX_CONTROLPARENT,
        760,
        640,
    );
    create_window(
        &state.popup,
        "Apocra",
        WS_POPUP | WS_CLIPCHILDREN | WS_BORDER,
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_CONTROLPARENT,
        POPUP_W,
        POPUP_H,
    );
    unsafe {
        let round = DWMWCP_DONOTROUND;
        DwmSetWindowAttribute(
            state.popup.hwnd(),
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const round).cast(),
            4,
        );
        let disable_transitions: BOOL = 1;
        let _ = DwmSetWindowAttribute(
            state.popup.hwnd(),
            DWMWA_TRANSITIONS_FORCEDISABLED as u32,
            (&raw const disable_transitions).cast(),
            size_of::<BOOL>() as u32,
        );
    }

    state.main.goto(initial_page);
    state.popup.goto(Page::Unlock);
    tray::add(state.main.hwnd(), WM_APP_TRAY, true);
    MAIN_WINDOW.store(state.main.hwnd() as isize, Ordering::Release);
    state
        .notifications
        .start(state.main.hwnd(), TIMER_NOTIFICATIONS);
    let initial_hotkey = state.ctrl.borrow().popup_hotkey();
    if initial_hotkey.is_some() && !state.register_popup_hotkey(initial_hotkey) {
        observe::emit(|| Event::Failed {
            during: "registering popup hotkey",
            error: "already in use",
        });
    }

    if !start_in_tray || !ready_for_tray {
        state.show_main();
    } else if open_popup {
        state.toggle_popup_external("startup");
    }

    if state.ctrl.borrow().should_check_update_on_launch() {
        state.begin_update_check(false);
    }

    let mut msg = unsafe { std::mem::zeroed::<MSG>() };
    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
        state.on_loop_message(&msg);
        let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
        let surface = if !root.is_null() {
            surface_of(root)
        } else {
            None
        };
        if state.hotkey_recording.get()
            && matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)
            && root == state.main.hwnd()
        {
            state.handle_hotkey_record_key(&msg);
            continue;
        }
        if let Some(s) = surface
            && suggest::handle_key(s, &msg)
        {
            continue;
        }
        if filter_popup::handle_key(&msg) || generator_popup::handle_key(&msg) {
            continue;
        }
        let handled = (surface.is_some() || generator_popup::is_open_for(root))
            && unsafe { IsDialogMessageW(root, &msg) } != 0;
        if handled
            && msg.message == WM_KEYDOWN
            && let Some(s) = surface
        {
            s.scroll_focus_into_view();
        }
        if !handled {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
