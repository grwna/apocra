//! Thin safe wrappers over Win32, plus the Apocra theme, fonts, and
//! custom-drawn controls.
//!
//! SAFETY (whole module): Win32 validates window and GDI handles, so a stale or
//! null handle makes a call fail harmlessly rather than touch invalid memory.
//! Pointers passed are to locals or NUL-terminated buffers that outlive the call.

use apocra::{SecretBuf, Tag, TagId, ThemeChoice};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use zeroize::{Zeroize, Zeroizing};

pub use windows_sys::Win32::System::SystemServices::{
    SS_CENTER, SS_ENDELLIPSIS, SS_LEFT, SS_NOPREFIX, SS_OWNERDRAW,
};

pub const ICON_COPY: &str = "\u{E8C8}";
pub const ICON_CHECK: &str = "\u{E73E}";
pub const ICON_CHEVRON_DOWN: &str = "\u{E70D}";

pub fn wide(s: &str) -> Vec<u16> {
    // Sized up front, so that no part copy of a value is left by growing.
    let mut units = Vec::with_capacity(s.len() + 1);
    units.extend(s.encode_utf16());
    units.push(0);
    units
}

/// MAKEINTRESOURCE.
pub fn wide_id(id: u16) -> *const u16 {
    id as usize as *const u16
}

/// Copies into a fixed buffer, truncating and always NUL-terminating.
pub fn copy_wide(s: &str, out: &mut [u16]) {
    let mut n = 0;
    for unit in s.encode_utf16().take(out.len() - 1) {
        out[n] = unit;
        n += 1;
    }
    out[n] = 0;
}

pub fn hinstance() -> HINSTANCE {
    unsafe { GetModuleHandleW(null()) }
}

/// Milliseconds since boot. Keeps counting through sleep, so auto-lock still
/// fires promptly if the machine slept past the deadline.
pub fn tick() -> u64 {
    unsafe { GetTickCount64() }
}

pub fn loword(v: usize) -> u32 {
    (v & 0xFFFF) as u32
}

pub fn hiword(v: usize) -> u32 {
    ((v >> 16) & 0xFFFF) as u32
}

pub fn dlg(parent: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(parent, id) }
}

pub fn set_text(hwnd: HWND, text: &str) {
    // It may be a revealed value.
    let units = Zeroizing::new(wide(text));
    unsafe { SetWindowTextW(hwnd, units.as_ptr()) };
}

/// Writes UTF-8 secret bytes into an edit control through a zeroized UTF-16
/// buffer so no unwiped copy is left behind.
pub fn set_secret(hwnd: HWND, bytes: &[u8]) {
    let text = std::str::from_utf8(bytes).unwrap_or("");
    let mut units = Zeroizing::new(Vec::with_capacity(bytes.len() + 1));
    units.extend(text.encode_utf16());
    units.push(0);
    unsafe { SetWindowTextW(hwnd, units.as_ptr()) };
}

pub fn get_text(hwnd: HWND) -> Zeroizing<String> {
    let mut units = Zeroizing::new(read_units(hwnd));
    let text = Zeroizing::new(String::from_utf16_lossy(&units));
    units.zeroize();
    text
}

pub fn read_units(hwnd: HWND) -> Vec<u16> {
    unsafe {
        let len = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let got = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
        buf.truncate(got);
        buf
    }
}

/// Reads an edit control into protected memory as UTF-8.
pub fn get_secret(hwnd: HWND) -> SecretBuf {
    let units = Zeroizing::new(read_units(hwnd));
    let chars = || char::decode_utf16(units.iter().copied()).map(|c| c.unwrap_or('\u{FFFD}'));
    let mut out = SecretBuf::zeroed(chars().map(char::len_utf8).sum());
    let mut at = 0;
    for c in chars() {
        at += c.encode_utf8(&mut out.as_mut_slice()[at..]).len();
    }
    out
}

/// Overwrites the edit control's own buffer before emptying it. Same-length text
/// reuses the buffer, so the old contents are not simply left in freed memory.
pub fn wipe_edit(hwnd: HWND) {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len > 0 {
        let junk = vec![b'x' as u16; len as usize]
            .into_iter()
            .chain([0])
            .collect::<Vec<u16>>();
        unsafe {
            SetWindowTextW(hwnd, junk.as_ptr());
            SetWindowTextW(hwnd, wide("").as_ptr());
        }
    }
}

pub fn show(hwnd: HWND, visible: bool) {
    unsafe { ShowWindow(hwnd, if visible { SW_SHOW } else { SW_HIDE }) };
}

pub fn visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd) != 0 }
}

/// Reads a window's own `WS_VISIBLE` flag. Unlike `visible` (`IsWindowVisible`),
/// this stays true when a parent window is hidden.
pub fn shown(hwnd: HWND) -> bool {
    has_style(hwnd, WS_VISIBLE)
}

pub fn has_style(hwnd: HWND, flag: u32) -> bool {
    (unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32 & flag) != 0
}

pub fn place(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {
    place_if_changed(hwnd, x, y, w, h);
}

/// Like `place`, but leaves the control alone, unpainted, if it's already there.
pub fn place_if_changed(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        GetWindowRect(hwnd, &mut rc);
        // Two points: this converts the rectangle to the parent's coordinates.
        MapWindowPoints(null_mut(), GetParent(hwnd), (&raw mut rc).cast(), 2);
    }
    let same = rc.left == x
        && rc.top == y
        && rc.right - rc.left == w.max(0)
        && rc.bottom - rc.top == h.max(0);
    if !same {
        unsafe {
            SetWindowPos(
                hwnd,
                null_mut(),
                x,
                y,
                w.max(0),
                h.max(0),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

/// Paints `hwnd` into an off-screen bitmap and blits it once to eliminate
/// background/chrome flicker during live resizing.
pub fn paint_buffered(hwnd: HWND, draw: impl FnOnce(HDC, i32, i32)) {
    let mut ps = unsafe { std::mem::zeroed::<PAINTSTRUCT>() };
    let dc = unsafe { BeginPaint(hwnd, &mut ps) };
    let (w, h) = client_size(hwnd);
    if w > 0 && h > 0 {
        unsafe {
            let mem_dc = CreateCompatibleDC(dc);
            let bmp = if !mem_dc.is_null() {
                CreateCompatibleBitmap(dc, w, h)
            } else {
                null_mut()
            };
            if !mem_dc.is_null() && !bmp.is_null() {
                let old = SelectObject(mem_dc, bmp);
                draw(mem_dc, w, h);
                BitBlt(dc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
                SelectObject(mem_dc, old);
                DeleteObject(bmp);
                DeleteDC(mem_dc);
            } else {
                if !mem_dc.is_null() {
                    DeleteDC(mem_dc);
                }
                draw(dc, w, h);
            }
        }
    }
    unsafe { EndPaint(hwnd, &ps) };
}

/// Like `show`, but leaves the control alone, unpainted, if it's already so.
/// Reads the control's own flag: `IsWindowVisible` also says no when a parent is
/// hidden, and then a row that should be hidden would stay shown for later.
pub fn show_if_changed(hwnd: HWND, visible: bool) {
    if shown(hwnd) != visible {
        show(hwnd, visible);
    }
}

/// Like `set_text`, but leaves the control alone, unpainted, if it already says
/// this. Returns whether the text changed.
pub fn set_text_if_changed(hwnd: HWND, text: &str) -> bool {
    let mut want = Zeroizing::new(Vec::with_capacity(text.len()));
    want.extend(text.encode_utf16());
    let mut now = Zeroizing::new(vec![0u16; want.len() + 2]);
    let len = unsafe { GetWindowTextW(hwnd, now.as_mut_ptr(), now.len() as i32) } as usize;
    if now[..len] == want[..] {
        return false;
    }
    set_text(hwnd, text);
    true
}

pub fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe { GetClientRect(hwnd, &mut rc) };
    (rc.right, rc.bottom)
}

pub fn invalidate(hwnd: HWND) {
    unsafe { InvalidateRect(hwnd, null(), 1) };
}

pub fn dpi_of(hwnd: HWND) -> i32 {
    (unsafe { GetDpiForWindow(hwnd) }).max(96) as i32
}

pub fn scale(v: i32, dpi: i32) -> i32 {
    (v * dpi + 48) / 96
}

/// Loads an embedded icon at a square pixel size. Caller owns the handle and
/// must call `DestroyIcon` when done.
pub fn load_icon_sized(id: u16, size: i32) -> HICON {
    unsafe {
        LoadImageW(
            hinstance(),
            wide_id(id),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        ) as HICON
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

fn system_uses_dark_mode() -> bool {
    let (mut value, mut size) = (1u32, 4u32);
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").as_ptr(),
            wide("AppsUseLightTheme").as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    status == ERROR_SUCCESS && value == 0
}

const HCF_HIGHCONTRASTON: u32 = 0x0000_0001;

#[repr(C)]
struct HighContrastW {
    cb_size: u32,
    dw_flags: u32,
    lpsz_default_scheme: *mut u16,
}

fn high_contrast_enabled() -> bool {
    let mut hc = HighContrastW {
        cb_size: size_of::<HighContrastW>() as u32,
        dw_flags: 0,
        lpsz_default_scheme: null_mut(),
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            size_of::<HighContrastW>() as u32,
            (&raw mut hc).cast(),
            0,
        )
    };
    ok != 0 && (hc.dw_flags & HCF_HIGHCONTRASTON) != 0
}

/// Colours, cached GDI brushes, and cached pens for the active theme.
pub struct Theme {
    pub dark: bool,
    pub high_contrast: bool,
    pub page: u32,
    pub panel: u32,
    pub input: u32,
    pub control_hover: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub accent_ink: u32,
    pub danger: u32,
    pub danger_ink: u32,
    page_brush: HBRUSH,
    bar_brush: HBRUSH,
    panel_brush: HBRUSH,
    input_brush: HBRUSH,
    control_hover_brush: HBRUSH,
    selected_brush: HBRUSH,
    divider_brush: HBRUSH,
    border_strong_brush: HBRUSH,
    accent_brush: HBRUSH,
    accent_hover_brush: HBRUSH,
    accent_pressed_brush: HBRUSH,
    danger_brush: HBRUSH,
    danger_hover_brush: HBRUSH,
    danger_pressed_brush: HBRUSH,
    white_brush: HBRUSH,
    border_pen: HPEN,
    border_strong_pen: HPEN,
    accent_pen: HPEN,
    danger_pen: HPEN,
}

impl Theme {
    pub fn new(choice: ThemeChoice) -> Self {
        let high_contrast = high_contrast_enabled();
        let dark = match choice {
            ThemeChoice::System => system_uses_dark_mode(),
            ThemeChoice::Light => false,
            ThemeChoice::Dark => true,
        };

        let (
            page,
            bar,
            panel,
            input,
            _control,
            control_hover,
            selected,
            divider,
            border,
            border_strong,
            text,
            muted,
            accent,
            accent_fill,
            accent_ink,
            accent_hover,
            accent_pressed,
            danger,
            danger_hover,
            danger_pressed,
            danger_ink,
        ) = if high_contrast {
            unsafe {
                let win = GetSysColor(COLOR_WINDOW);
                let win_text = GetSysColor(COLOR_WINDOWTEXT);
                let hi = GetSysColor(COLOR_HIGHLIGHT);
                let hi_text = GetSysColor(COLOR_HIGHLIGHTTEXT);
                let btn_text = GetSysColor(COLOR_BTNTEXT);
                let gray = GetSysColor(COLOR_GRAYTEXT);
                (
                    win, win, win, win, win, hi, hi, btn_text, btn_text, btn_text, win_text, gray,
                    hi, hi, hi_text, hi, hi, hi, hi, hi, hi_text,
                )
            }
        } else if dark {
            (
                rgb(0x14, 0x17, 0x1D), // page
                rgb(0x14, 0x17, 0x1D), // bar
                rgb(0x1E, 0x22, 0x2B), // panel
                rgb(0x1E, 0x22, 0x2B), // input
                rgb(0x1E, 0x22, 0x2B), // control
                rgb(0x28, 0x2D, 0x38), // control_hover
                rgb(0x1D, 0x2C, 0x28), // selected (dark-sage tint)
                rgb(0x2E, 0x34, 0x40), // divider
                rgb(0x2E, 0x34, 0x40), // border
                rgb(0x40, 0x49, 0x57), // border_strong
                rgb(0xE5, 0xE9, 0xF0), // text
                rgb(0x8A, 0x94, 0xA6), // muted
                rgb(0x6C, 0xC4, 0x9B), // accent
                rgb(0x6C, 0xC4, 0x9B), // accent_fill
                rgb(0x14, 0x17, 0x1D), // accent_ink
                rgb(0x7E, 0xD0, 0xAA), // accent_hover
                rgb(0x58, 0xB0, 0x88), // accent_pressed
                rgb(0xF0, 0x71, 0x6B), // danger
                rgb(0xF4, 0x85, 0x80), // danger_hover
                rgb(0xD8, 0x5B, 0x55), // danger_pressed
                rgb(0x14, 0x17, 0x1D), // danger_ink
            )
        } else {
            (
                rgb(0xF4, 0xF6, 0xF8), // page
                rgb(0xFF, 0xFF, 0xFF), // bar
                rgb(0xFF, 0xFF, 0xFF), // panel
                rgb(0xFF, 0xFF, 0xFF), // input
                rgb(0xFF, 0xFF, 0xFF), // control
                rgb(0xEB, 0xEE, 0xF2), // control_hover
                rgb(0xE6, 0xF4, 0xED), // selected (light-sage tint)
                rgb(0xD0, 0xD7, 0xDE), // divider
                rgb(0xD0, 0xD7, 0xDE), // border
                rgb(0xC9, 0xD0, 0xDD), // border_strong
                rgb(0x1F, 0x23, 0x28), // text
                rgb(0x57, 0x60, 0x6A), // muted
                rgb(0x6C, 0xC4, 0x9B), // accent
                rgb(0x6C, 0xC4, 0x9B), // accent_fill
                rgb(0x14, 0x17, 0x1D), // accent_ink
                rgb(0x7E, 0xD0, 0xAA), // accent_hover
                rgb(0x58, 0xB0, 0x88), // accent_pressed
                rgb(0xC6, 0x2F, 0x2A), // danger
                rgb(0xB3, 0x25, 0x20), // danger_hover
                rgb(0x9A, 0x1E, 0x1A), // danger_pressed
                rgb(0xFF, 0xFF, 0xFF), // danger_ink
            )
        };
        let white = rgb(0xFF, 0xFF, 0xFF);
        unsafe {
            Self {
                dark,
                high_contrast,
                page,
                panel,
                input,
                control_hover,
                text,
                muted,
                accent,
                accent_ink,
                danger,
                danger_ink,
                page_brush: CreateSolidBrush(page),
                bar_brush: CreateSolidBrush(bar),
                panel_brush: CreateSolidBrush(panel),
                input_brush: CreateSolidBrush(input),
                control_hover_brush: CreateSolidBrush(control_hover),
                selected_brush: CreateSolidBrush(selected),
                divider_brush: CreateSolidBrush(divider),
                border_strong_brush: CreateSolidBrush(border_strong),
                accent_brush: CreateSolidBrush(accent_fill),
                accent_hover_brush: CreateSolidBrush(accent_hover),
                accent_pressed_brush: CreateSolidBrush(accent_pressed),
                danger_brush: CreateSolidBrush(danger),
                danger_hover_brush: CreateSolidBrush(danger_hover),
                danger_pressed_brush: CreateSolidBrush(danger_pressed),
                white_brush: CreateSolidBrush(white),
                border_pen: CreatePen(PS_SOLID, 1, border),
                border_strong_pen: CreatePen(PS_SOLID, 1, border_strong),
                accent_pen: CreatePen(PS_SOLID, 1, accent),
                danger_pen: CreatePen(PS_SOLID, 1, danger),
            }
        }
    }

    pub fn page_brush(&self) -> HBRUSH {
        self.page_brush
    }

    pub fn bar_brush(&self) -> HBRUSH {
        self.bar_brush
    }

    pub fn panel_brush(&self) -> HBRUSH {
        self.panel_brush
    }

    pub fn input_brush(&self) -> HBRUSH {
        self.input_brush
    }

    pub fn control_hover_brush(&self) -> HBRUSH {
        self.control_hover_brush
    }

    pub fn selected_brush(&self) -> HBRUSH {
        self.selected_brush
    }

    pub fn divider_brush(&self) -> HBRUSH {
        self.divider_brush
    }

    pub fn border_strong_brush(&self) -> HBRUSH {
        self.border_strong_brush
    }

    pub fn accent_brush(&self) -> HBRUSH {
        self.accent_brush
    }

    pub fn danger_brush(&self) -> HBRUSH {
        self.danger_brush
    }

    pub fn border_pen(&self) -> HPEN {
        self.border_pen
    }

    pub fn border_strong_pen(&self) -> HPEN {
        self.border_strong_pen
    }

    pub fn accent_pen(&self) -> HPEN {
        self.accent_pen
    }

    pub fn danger_pen(&self) -> HPEN {
        self.danger_pen
    }

    /// Applies the matching system chrome to a control or window.
    pub fn style_control(&self, hwnd: HWND, class_theme: &str) {
        style_control_dark(hwnd, class_theme, self.dark && !self.high_contrast);
    }

    pub fn style_titlebar(&self, hwnd: HWND) {
        style_titlebar_dark(hwnd, self.dark && !self.high_contrast);
    }
}

/// Applies the matching system chrome to a control without holding a `Theme` borrow.
pub fn style_control_dark(hwnd: HWND, class_theme: &str, use_dark: bool) {
    let name = if use_dark {
        wide(class_theme)
    } else {
        wide("")
    };
    unsafe { SetWindowTheme(hwnd, if use_dark { name.as_ptr() } else { null() }, null()) };
}

/// Updates a window's immersive dark title bar attribute without holding a `Theme` borrow.
pub fn style_titlebar_dark(hwnd: HWND, use_dark: bool) {
    let on = i32::from(use_dark);
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&raw const on).cast(),
            4,
        );
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

impl Drop for Theme {
    fn drop(&mut self) {
        unsafe {
            for b in [
                self.page_brush,
                self.bar_brush,
                self.panel_brush,
                self.input_brush,
                self.control_hover_brush,
                self.selected_brush,
                self.divider_brush,
                self.border_strong_brush,
                self.accent_brush,
                self.accent_hover_brush,
                self.accent_pressed_brush,
                self.danger_brush,
                self.danger_hover_brush,
                self.danger_pressed_brush,
                self.white_brush,
            ] {
                DeleteObject(b);
            }
            for p in [
                self.border_pen,
                self.border_strong_pen,
                self.accent_pen,
                self.danger_pen,
            ] {
                DeleteObject(p);
            }
        }
    }
}

/// How a control looks. Kept in the control's GWLP_USERDATA.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(isize)]
pub enum Style {
    Body = 0,
    Muted,
    Small,
    Strong,
    Title,
    Section,
    Error,
    Field,
    Primary,
    Tonal,
    Outline,
    Danger,
    DangerSolid,
    Icon,
    NavItem,
    NavActive,
    Segment,
    SegmentActive,
    Toggle,
    PanelLabel,
    PanelMuted,
    PanelStrong,
    PanelSmall,
    IconActive,
    Tab,
    TabActive,
    Mono,
    PanelMono,
    RequiredLabel,
    PanelError,
}

impl Style {
    pub fn of(hwnd: HWND) -> Self {
        match unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } {
            1 => Style::Muted,
            2 => Style::Small,
            3 => Style::Strong,
            4 => Style::Title,
            5 => Style::Section,
            6 => Style::Error,
            7 => Style::Field,
            8 => Style::Primary,
            9 => Style::Tonal,
            10 => Style::Outline,
            11 => Style::Danger,
            12 => Style::DangerSolid,
            13 => Style::Icon,
            14 => Style::NavItem,
            15 => Style::NavActive,
            16 => Style::Segment,
            17 => Style::SegmentActive,
            18 => Style::Toggle,
            19 => Style::PanelLabel,
            20 => Style::PanelMuted,
            21 => Style::PanelStrong,
            22 => Style::PanelSmall,
            23 => Style::IconActive,
            24 => Style::Tab,
            25 => Style::TabActive,
            26 => Style::Mono,
            27 => Style::PanelMono,
            28 => Style::RequiredLabel,
            29 => Style::PanelError,
            _ => Style::Body,
        }
    }

    pub fn apply(self, hwnd: HWND) {
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, self as isize) };
    }

    pub fn is_on_panel(self) -> bool {
        matches!(
            self,
            Style::PanelLabel
                | Style::PanelMuted
                | Style::PanelStrong
                | Style::PanelSmall
                | Style::PanelMono
                | Style::RequiredLabel
                | Style::PanelError
        )
    }

    pub fn is_muted_text(self) -> bool {
        matches!(
            self,
            Style::Muted | Style::Small | Style::PanelMuted | Style::PanelSmall
        )
    }
}

/// Title-bar "Apocra" wordmark size in logical pixels (96 DPI).
/// Adjust this constant to scale the title-bar text (1.2x of the previous 13 px).
pub const TITLEBAR_TEXT_PX: i32 = 16;

/// The font set for one DPI. Uses the embedded Inter when it loaded, Segoe UI
/// otherwise. Monospace is Consolas.
pub struct Fonts {
    pub title: HFONT,
    pub titlebar: HFONT,
    pub section: HFONT,
    pub body: HFONT,
    pub secondary: HFONT,
    pub button: HFONT,
    pub small: HFONT,
    pub mono: HFONT,
    pub icon: HFONT,
}

const INTER_REGULAR_FACE: &str = "Inter 18pt";
const INTER_SEMIBOLD_FACE: &str = "Inter 18pt SemiBold";

fn font_files() -> Option<[Vec<u8>; 2]> {
    use super::inflate::inflate_raw;
    Some([
        inflate_raw(include_bytes!(
            "../../assets/fonts/Inter_18pt-Regular.ttf.deflate"
        ))?,
        inflate_raw(include_bytes!(
            "../../assets/fonts/Inter_18pt-SemiBold.ttf.deflate"
        ))?,
    ])
}

static INTER_LOADED: AtomicBool = AtomicBool::new(false);
// The handles stay registered until the process ends, so they are only kept.
static FONT_HANDLES: OnceLock<Vec<usize>> = OnceLock::new();

/// Registers the embedded Inter fonts for this process only. Call once at
/// startup, before any `Fonts::new`. Returns whether both faces loaded.
pub fn load_embedded_fonts() -> bool {
    let Some(files) = font_files() else {
        return false;
    };
    let mut handles = Vec::new();
    let mut all_ok = true;
    for bytes in files {
        let mut count = 0u32;
        // SAFETY: the pointer and length describe a live buffer; GDI copies the
        // font, so the buffer can be freed right after.
        let handle = unsafe {
            AddFontMemResourceEx(
                bytes.as_ptr().cast(),
                bytes.len() as u32,
                null_mut(),
                std::ptr::from_mut(&mut count),
            )
        };
        if handle.is_null() || count == 0 {
            all_ok = false;
            break;
        }
        handles.push(handle as usize);
    }
    if !handles.is_empty() {
        let _ = FONT_HANDLES.set(handles);
    }
    if all_ok {
        INTER_LOADED.store(true, Ordering::Relaxed);
    }
    all_ok
}

/// TrueType only and an explicit family, so the mapper never picks a bitmap font.
fn create_font(face: &str, px: i32, weight: u32, dpi: i32, pitch_family: u8) -> HFONT {
    unsafe {
        CreateFontW(
            -scale(px, dpi),
            0,
            0,
            0,
            weight as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_TT_ONLY_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            pitch_family as u32,
            wide(face).as_ptr(),
        )
    }
}

impl Fonts {
    pub fn new(dpi: i32) -> Self {
        let ui = DEFAULT_PITCH | FF_SWISS;
        let (regular, semibold) = if INTER_LOADED.load(Ordering::Relaxed) {
            (INTER_REGULAR_FACE, INTER_SEMIBOLD_FACE)
        } else {
            ("Segoe UI", "Segoe UI")
        };
        Self {
            title: create_font(semibold, 20, FW_SEMIBOLD, dpi, ui),
            titlebar: create_font(semibold, TITLEBAR_TEXT_PX, FW_SEMIBOLD, dpi, ui),
            section: create_font(semibold, 16, FW_SEMIBOLD, dpi, ui),
            body: create_font(regular, 14, FW_NORMAL, dpi, ui),
            secondary: create_font(regular, 13, FW_NORMAL, dpi, ui),
            button: create_font(semibold, 13, FW_SEMIBOLD, dpi, ui),
            small: create_font(regular, 12, FW_NORMAL, dpi, ui),
            mono: create_font("Consolas", 13, FW_NORMAL, dpi, FIXED_PITCH | FF_MODERN),
            icon: create_font("Segoe MDL2 Assets", 13, FW_NORMAL, dpi, ui),
        }
    }

    pub fn for_style(&self, style: Style) -> HFONT {
        match style {
            Style::Title => self.title,
            Style::Section => self.section,
            Style::Muted | Style::PanelMuted => self.secondary,
            Style::Small | Style::PanelSmall => self.small,
            Style::Icon | Style::IconActive => self.icon,
            Style::Mono | Style::PanelMono => self.mono,
            Style::Strong
            | Style::PanelStrong
            | Style::Primary
            | Style::Tonal
            | Style::Outline
            | Style::Danger
            | Style::DangerSolid
            | Style::NavActive
            | Style::SegmentActive
            | Style::TabActive => self.button,
            Style::Body
            | Style::PanelLabel
            | Style::RequiredLabel
            | Style::Error
            | Style::PanelError
            | Style::Field
            | Style::NavItem
            | Style::Segment
            | Style::Tab
            | Style::Toggle => self.body,
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.title);
            DeleteObject(self.titlebar);
            DeleteObject(self.section);
            DeleteObject(self.body);
            DeleteObject(self.secondary);
            DeleteObject(self.button);
            DeleteObject(self.small);
            DeleteObject(self.mono);
            DeleteObject(self.icon);
        }
    }
}

pub fn set_font(hwnd: HWND, f: HFONT) {
    unsafe { SendMessageW(hwnd, WM_SETFONT, f as usize, 1) };
}

pub fn make(parent: HWND, class: &str, text: &str, style: u32, ex: u32, id: i32) -> HWND {
    unsafe {
        CreateWindowExW(
            ex,
            wide(class).as_ptr(),
            wide(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            0,
            0,
            parent,
            id as usize as HMENU,
            hinstance(),
            null(),
        )
    }
}

pub fn is_class(hwnd: HWND, class: &str) -> bool {
    let mut buf = [0u16; 16];
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n]).eq_ignore_ascii_case(class)
}

/// Height needed to word-wrap the control's text at `width`.
pub fn text_height(hwnd: HWND, width: i32, f: HFONT) -> i32 {
    let text = read_units(hwnd);
    if text.is_empty() {
        return 0;
    }
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: 0,
    };
    unsafe {
        let dc = GetDC(hwnd);
        let old = SelectObject(dc, f);
        DrawTextW(
            dc,
            text.as_ptr(),
            text.len() as i32,
            &mut rc,
            DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
        );
        SelectObject(dc, old);
        ReleaseDC(hwnd, dc);
    }
    rc.bottom
}

/// Width of the control's text on one line.
pub fn text_width(hwnd: HWND, f: HFONT) -> i32 {
    let text = read_units(hwnd);
    let mut size = SIZE { cx: 0, cy: 0 };
    unsafe {
        let dc = GetDC(hwnd);
        let old = SelectObject(dc, f);
        GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut size);
        SelectObject(dc, old);
        ReleaseDC(hwnd, dc);
    }
    size.cx
}

/// Paints a sharp flat rectangle with a cached brush and 1 px pen.
pub fn flat_rect(dc: HDC, rc: &RECT, fill_brush: HBRUSH, border_pen: HPEN) {
    unsafe {
        let old_brush = SelectObject(dc, fill_brush);
        let old_pen = SelectObject(dc, border_pen);
        Rectangle(dc, rc.left, rc.top, rc.right, rc.bottom);
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
    }
}

/// Paints a flat 1 px border around `rc` without filling the interior.
pub fn frame_rect_pen(dc: HDC, rc: &RECT, pen: HPEN) {
    unsafe {
        let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
        let old_pen = SelectObject(dc, pen);
        Rectangle(dc, rc.left, rc.top, rc.right, rc.bottom);
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
    }
}

/// Paints a solid down-facing triangle centered in `rc`.
pub fn draw_chevron_down(dc: HDC, cx: i32, cy: i32, half_w: i32, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(color);
        let pen = CreatePen(PS_SOLID, 1, color);
        let old_b = SelectObject(dc, brush);
        let old_p = SelectObject(dc, pen);
        let pts = [
            POINT {
                x: cx - half_w,
                y: cy - half_w / 2,
            },
            POINT {
                x: cx + half_w,
                y: cy - half_w / 2,
            },
            POINT {
                x: cx,
                y: cy + half_w / 2 + 1,
            },
        ];
        Polygon(dc, pts.as_ptr(), 3);
        SelectObject(dc, old_b);
        SelectObject(dc, old_p);
        DeleteObject(brush);
        DeleteObject(pen);
    }
}

/// Paints an owner-drawn button, nav item, segmented cell, or toggle in the
/// active Apocra theme. Double-buffered to prevent flicker on state changes.
pub fn draw_button(item: &DRAWITEMSTRUCT, theme: &Theme, fonts: &Fonts, hovered: bool, dpi: i32) {
    let style = Style::of(item.hwndItem);
    match style {
        Style::NavItem | Style::NavActive => {
            draw_nav_item(item, theme, fonts, hovered, dpi, style == Style::NavActive);
            return;
        }
        Style::Segment | Style::SegmentActive | Style::Tab | Style::TabActive => {
            draw_segment(
                item,
                theme,
                fonts,
                hovered,
                dpi,
                matches!(style, Style::SegmentActive | Style::TabActive),
            );
            return;
        }
        Style::Toggle => {
            draw_toggle(item, theme, fonts, hovered, dpi);
            return;
        }
        _ => {}
    }

    let state = item.itemState;
    let pressed = state & ODS_SELECTED != 0;
    let disabled = state & ODS_DISABLED != 0;
    let focused = state & ODS_FOCUS != 0 && state & ODS_NOFOCUSRECT == 0;

    let (fill_brush, border_pen, text_color) = match style {
        Style::Primary if disabled => (theme.panel_brush(), theme.border_pen(), theme.muted),
        Style::Primary if pressed => (
            theme.accent_pressed_brush,
            theme.accent_pen(),
            theme.accent_ink,
        ),
        Style::Primary if hovered => (
            theme.accent_hover_brush,
            theme.accent_pen(),
            theme.accent_ink,
        ),
        Style::Primary => (theme.accent_brush(), theme.accent_pen(), theme.accent_ink),

        Style::DangerSolid if disabled => (theme.panel_brush(), theme.border_pen(), theme.muted),
        Style::DangerSolid if pressed => (
            theme.danger_pressed_brush,
            theme.danger_pen(),
            theme.danger_ink,
        ),
        Style::DangerSolid if hovered => (
            theme.danger_hover_brush,
            theme.danger_pen(),
            theme.danger_ink,
        ),
        Style::DangerSolid => (theme.danger_brush(), theme.danger_pen(), theme.danger_ink),

        Style::Danger if disabled => (theme.panel_brush(), theme.border_pen(), theme.muted),
        Style::Danger if pressed => (theme.selected_brush(), theme.danger_pen(), theme.danger),
        Style::Danger if hovered => (
            theme.control_hover_brush(),
            theme.danger_pen(),
            theme.danger,
        ),
        Style::Danger => (theme.panel_brush(), theme.border_pen(), theme.danger),

        Style::Outline | Style::Icon | Style::IconActive if disabled => {
            (theme.panel_brush(), theme.border_pen(), theme.muted)
        }
        Style::Outline | Style::Icon | Style::IconActive if pressed => {
            (theme.selected_brush(), theme.border_pen(), theme.text)
        }
        Style::Outline | Style::Icon | Style::IconActive if hovered => {
            (theme.control_hover_brush(), theme.border_pen(), theme.text)
        }
        Style::Outline => (theme.page_brush(), theme.border_pen(), theme.text),
        Style::Icon => (theme.panel_brush(), theme.border_pen(), theme.muted),
        Style::IconActive => (theme.selected_brush(), theme.accent_pen(), theme.text),

        _ if disabled => (theme.input_brush(), theme.border_pen(), theme.muted),
        _ if pressed => (theme.selected_brush(), theme.border_pen(), theme.text),
        _ if hovered => (theme.control_hover_brush(), theme.border_pen(), theme.text),
        _ => (theme.input_brush(), theme.border_pen(), theme.text),
    };
    let border_pen = if focused && !disabled {
        theme.accent_pen()
    } else {
        border_pen
    };

    let rc = item.rcItem;
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w <= 0 || h <= 0 {
        return;
    }
    unsafe {
        let dc = CreateCompatibleDC(item.hDC);
        let bitmap = CreateCompatibleBitmap(item.hDC, w, h);
        let old_bitmap = SelectObject(dc, bitmap);
        let area = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        if style == Style::Icon {
            let bg = if pressed {
                theme.selected_brush()
            } else if hovered {
                theme.control_hover_brush()
            } else {
                theme.panel_brush()
            };
            FillRect(dc, &area, bg);
            if focused && !disabled {
                frame_rect_pen(dc, &area, theme.accent_pen());
            }
        } else if style == Style::IconActive {
            flat_rect(dc, &area, theme.selected_brush(), theme.accent_pen());
        } else {
            flat_rect(dc, &area, fill_brush, border_pen);
        }

        let label = read_units(item.hwndItem);
        let old_font = SelectObject(dc, fonts.for_style(style));
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, text_color);
        let mut text_rc = area;
        DrawTextW(
            dc,
            label.as_ptr(),
            label.len() as i32,
            &mut text_rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        SelectObject(dc, old_font);
        BitBlt(item.hDC, rc.left, rc.top, w, h, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old_bitmap);
        DeleteObject(bitmap);
        DeleteDC(dc);
    }
}

fn draw_nav_item(
    item: &DRAWITEMSTRUCT,
    theme: &Theme,
    fonts: &Fonts,
    hovered: bool,
    dpi: i32,
    active: bool,
) {
    let focused = item.itemState & ODS_FOCUS != 0 && item.itemState & ODS_NOFOCUSRECT == 0;
    let rc = item.rcItem;
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w <= 0 || h <= 0 {
        return;
    }
    unsafe {
        let dc = CreateCompatibleDC(item.hDC);
        let bitmap = CreateCompatibleBitmap(item.hDC, w, h);
        let old_bitmap = SelectObject(dc, bitmap);
        let area = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let fill = if active {
            theme.selected_brush()
        } else if hovered {
            theme.control_hover_brush()
        } else {
            theme.page_brush()
        };
        FillRect(dc, &area, fill);

        if active {
            let bar = RECT {
                left: 0,
                top: 0,
                right: scale(2, dpi).max(2),
                bottom: h,
            };
            FillRect(dc, &bar, theme.accent_brush());
        }
        if focused {
            frame_rect_pen(dc, &area, theme.accent_pen());
        }

        let label = read_units(item.hwndItem);
        let f = if active { fonts.button } else { fonts.body };
        let old_font = SelectObject(dc, f);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, if active { theme.text } else { theme.muted });
        let mut text_rc = RECT {
            left: scale(16, dpi),
            top: 0,
            right: w - scale(8, dpi),
            bottom: h,
        };
        DrawTextW(
            dc,
            label.as_ptr(),
            label.len() as i32,
            &mut text_rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        SelectObject(dc, old_font);
        BitBlt(item.hDC, rc.left, rc.top, w, h, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old_bitmap);
        DeleteObject(bitmap);
        DeleteDC(dc);
    }
}

fn draw_segment(
    item: &DRAWITEMSTRUCT,
    theme: &Theme,
    fonts: &Fonts,
    hovered: bool,
    dpi: i32,
    active: bool,
) {
    let focused = item.itemState & ODS_FOCUS != 0 && item.itemState & ODS_NOFOCUSRECT == 0;
    let rc = item.rcItem;
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w <= 0 || h <= 0 {
        return;
    }
    unsafe {
        let dc = CreateCompatibleDC(item.hDC);
        let bitmap = CreateCompatibleBitmap(item.hDC, w, h);
        let old_bitmap = SelectObject(dc, bitmap);
        let area = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let fill = if active {
            theme.selected_brush()
        } else if hovered {
            theme.control_hover_brush()
        } else {
            theme.input_brush()
        };
        let pen = if focused {
            theme.accent_pen()
        } else {
            theme.border_pen()
        };
        flat_rect(dc, &area, fill, pen);

        if active {
            let line = RECT {
                left: 1,
                top: h - scale(2, dpi).max(2),
                right: w - 1,
                bottom: h,
            };
            FillRect(dc, &line, theme.accent_brush());
        }

        let label = read_units(item.hwndItem);
        let f = if active { fonts.button } else { fonts.body };
        let old_font = SelectObject(dc, f);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, if active { theme.text } else { theme.muted });
        let mut text_rc = area;
        DrawTextW(
            dc,
            label.as_ptr(),
            label.len() as i32,
            &mut text_rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        SelectObject(dc, old_font);
        BitBlt(item.hDC, rc.left, rc.top, w, h, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old_bitmap);
        DeleteObject(bitmap);
        DeleteDC(dc);
    }
}

/// Reusable square toggle control (40x20 track, square thumb).
/// Currently prepared for upcoming settings plans.
#[allow(dead_code)]
pub fn draw_toggle(item: &DRAWITEMSTRUCT, theme: &Theme, fonts: &Fonts, hovered: bool, dpi: i32) {
    let checked = unsafe { SendMessageW(item.hwndItem, BM_GETCHECK, 0, 0) } == BST_CHECKED as isize;
    let focused = item.itemState & ODS_FOCUS != 0 && item.itemState & ODS_NOFOCUSRECT == 0;
    let rc = item.rcItem;
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let d = |v| scale(v, dpi);
    unsafe {
        let dc = CreateCompatibleDC(item.hDC);
        let bitmap = CreateCompatibleBitmap(item.hDC, w, h);
        let old_bitmap = SelectObject(dc, bitmap);
        let area = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        FillRect(dc, &area, theme.panel_brush());
        // An outline as well, since the track's border is already accent when on.
        if focused {
            frame_rect_pen(dc, &area, theme.accent_pen());
        }

        let tw = d(40);
        let th = d(20);
        let tx = d(4);
        let ty = (h - th) / 2;
        let track = RECT {
            left: tx,
            top: ty,
            right: tx + tw,
            bottom: ty + th,
        };
        let track_fill = if checked {
            theme.accent_brush()
        } else if hovered {
            theme.control_hover_brush()
        } else {
            theme.input_brush()
        };
        let track_pen = if focused || checked {
            theme.accent_pen()
        } else {
            theme.border_strong_pen()
        };
        flat_rect(dc, &track, track_fill, track_pen);

        let inset = d(3).max(2);
        let thumb_s = th - inset * 2;
        let thumb_x = tx + if checked { tw - inset - thumb_s } else { inset };
        let thumb = RECT {
            left: thumb_x,
            top: ty + inset,
            right: thumb_x + thumb_s,
            bottom: ty + inset + thumb_s,
        };
        FillRect(
            dc,
            &thumb,
            if checked {
                theme.white_brush
            } else {
                theme.border_strong_brush()
            },
        );

        // With no room for it, the label is only the control's accessible name.
        let label = read_units(item.hwndItem);
        let label_x = tx + tw + d(10);
        if !label.is_empty() && label_x < w {
            let old_font = SelectObject(dc, fonts.body);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, theme.text);
            let mut text_rc = RECT {
                left: label_x,
                top: 0,
                right: w,
                bottom: h,
            };
            DrawTextW(
                dc,
                label.as_ptr(),
                label.len() as i32,
                &mut text_rc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            SelectObject(dc, old_font);
        }

        BitBlt(item.hDC, rc.left, rc.top, w, h, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old_bitmap);
        DeleteObject(bitmap);
        DeleteDC(dc);
    }
}

/// Draws an owner-drawn `COMBOBOX` item (both the closed box and open list rows).
pub fn draw_combo_item(item: &DRAWITEMSTRUCT, theme: &Theme, fonts: &Fonts, dpi: i32) {
    let rc = item.rcItem;
    let is_edit = item.itemState & ODS_COMBOBOXEDIT != 0;
    let is_selected = item.itemState & ODS_SELECTED != 0;
    let is_focused = item.itemState & ODS_FOCUS != 0 && item.itemState & ODS_NOFOCUSRECT == 0;
    let dc = item.hDC;

    let fill = if is_edit || is_selected {
        theme.selected_brush()
    } else {
        theme.panel_brush()
    };
    unsafe {
        FillRect(dc, &rc, fill);
        if !is_edit && is_selected {
            let bar = RECT {
                left: rc.left,
                top: rc.top,
                right: rc.left + scale(2, dpi).max(2),
                bottom: rc.bottom,
            };
            FillRect(dc, &bar, theme.accent_brush());
        }
        if is_edit && is_focused {
            frame_rect_pen(dc, &rc, theme.accent_pen());
        }

        if item.itemID != u32::MAX {
            let len = SendMessageW(item.hwndItem, CB_GETLBTEXTLEN, item.itemID as usize, 0);
            if len > 0 {
                let mut buf = vec![0u16; len as usize + 1];
                SendMessageW(
                    item.hwndItem,
                    CB_GETLBTEXT,
                    item.itemID as usize,
                    buf.as_mut_ptr() as isize,
                );
                let old_font = SelectObject(dc, fonts.body);
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, theme.text);
                let mut text_rc = RECT {
                    left: rc.left + scale(12, dpi),
                    top: rc.top,
                    right: rc.right - scale(if is_edit { 28 } else { 12 }, dpi),
                    bottom: rc.bottom,
                };
                DrawTextW(
                    dc,
                    buf.as_ptr(),
                    len as i32,
                    &mut text_rc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                SelectObject(dc, old_font);
            }
        }
    }
}

unsafe extern "system" fn combo_subclass_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_PAINT {
        let res = unsafe { DefSubclassProc(hwnd, msg, w, l) };
        let app = super::app::app();
        let theme = app.theme.borrow();
        let dpi = dpi_of(hwnd);
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            GetClientRect(hwnd, &mut rc);
            let dc = GetDC(hwnd);
            if !dc.is_null() {
                let focused = GetFocus() == hwnd;
                let pen = if focused {
                    theme.accent_pen()
                } else {
                    theme.border_pen()
                };
                let (w_box, h_box) = (rc.right - rc.left, rc.bottom - rc.top);
                // Paint the closed dropdown chrome over the native arrow box.
                let arrow_w = scale(28, dpi);
                let arrow_rc = RECT {
                    left: (rc.right - arrow_w).max(rc.left),
                    top: rc.top + 1,
                    right: rc.right - 1,
                    bottom: rc.bottom - 1,
                };
                FillRect(dc, &arrow_rc, theme.selected_brush());
                draw_chevron_down(
                    dc,
                    rc.right - arrow_w / 2,
                    rc.top + h_box / 2,
                    scale(4, dpi),
                    theme.text,
                );
                let _ = w_box;
                frame_rect_pen(dc, &rc, pen);
                ReleaseDC(hwnd, dc);
            }
        }
        return res;
    }
    if msg == WM_SETFOCUS || msg == WM_KILLFOCUS {
        invalidate(hwnd);
    }
    unsafe { DefSubclassProc(hwnd, msg, w, l) }
}

/// Draws an owner-drawn `STATIC` label that highlights a trailing `" *"` or
/// leading `"* "` marker in `theme.danger`.
pub fn draw_required_label(item: &DRAWITEMSTRUCT, theme: &Theme, fonts: &Fonts) {
    let dc = item.hDC;
    let rc = item.rcItem;
    let raw = read_units(item.hwndItem);
    let text = String::from_utf16_lossy(&raw);
    let is_note = text.starts_with("* ");
    let font = if is_note { fonts.small } else { fonts.body };
    unsafe {
        FillRect(dc, &rc, theme.panel_brush());
        let old_font = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);

        let draw_part = |part: &str, x: i32, color: u32| -> i32 {
            let units = wide(part);
            let len = (units.len() - 1) as i32;
            SetTextColor(dc, color);
            let mut prc = RECT {
                left: x,
                top: rc.top,
                right: rc.right,
                bottom: rc.bottom,
            };
            DrawTextW(
                dc,
                units.as_ptr(),
                len,
                &mut prc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            let mut size = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, units.as_ptr(), len, &mut size);
            size.cx
        };

        if let Some(rest) = text.strip_prefix('*') {
            let star_w = draw_part("*", rc.left, theme.danger);
            draw_part(rest, rc.left + star_w, theme.muted);
        } else if let Some(prefix) = text.strip_suffix('*') {
            let prefix_w = draw_part(prefix, rc.left, theme.text);
            draw_part("*", rc.left + prefix_w, theme.danger);
        } else {
            draw_part(&text, rc.left, theme.text);
        }

        SelectObject(dc, old_font);
    }
}

unsafe extern "system" fn combolbox_subclass_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            GetClientRect(hwnd, &mut rc);
            FillRect(
                w as HDC,
                &rc,
                super::app::app().theme.borrow().panel_brush(),
            );
        }
        return 1;
    }
    unsafe { DefSubclassProc(hwnd, msg, w, l) }
}

/// Subclasses a native `COMBOBOX` so the closed box matches the Apocra design
/// while keeping native keyboard handling, screen readers, and `CB_*` messages.
/// Also subclasses its dropdown `COMBOLBOX` to eliminate the white erase flash.
pub fn subclass_combo(hwnd: HWND) {
    unsafe {
        SetWindowSubclass(hwnd, Some(combo_subclass_proc), 1, 0);
        let mut cbi: COMBOBOXINFO = std::mem::zeroed();
        cbi.cbSize = size_of::<COMBOBOXINFO>() as u32;
        if GetComboBoxInfo(hwnd, &mut cbi) != 0 && !cbi.hwndList.is_null() {
            SetWindowSubclass(cbi.hwndList, Some(combolbox_subclass_proc), 4, 0);
        }
    }
}

/// Returns the start index in `units` after deleting the previous word from `cursor`.
fn prev_word_boundary(units: &[u16], cursor: usize) -> usize {
    let mut i = cursor.min(units.len());
    let is_ws = |u: u16| char::from_u32(u32::from(u)).is_some_and(char::is_whitespace);
    while i > 0 && is_ws(units[i - 1]) {
        i -= 1;
    }
    while i > 0 && !is_ws(units[i - 1]) {
        i -= 1;
    }
    i
}

/// Subclasses an `EDIT` control so Ctrl+Backspace (`WM_CHAR` 0x7F) deletes the
/// previous word cleanly instead of inserting a DEL control character.
pub fn subclass_ctrl_backspace(hwnd: HWND) {
    unsafe extern "system" fn proc_fn(
        hwnd: HWND,
        msg: u32,
        w: WPARAM,
        l: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if msg == WM_CHAR && w == 0x7F {
            let mut start: u32 = 0;
            let mut end: u32 = 0;
            unsafe {
                SendMessageW(
                    hwnd,
                    EM_GETSEL,
                    (&raw mut start) as usize,
                    (&raw mut end) as isize,
                );
            }
            if start != end {
                unsafe { SendMessageW(hwnd, EM_REPLACESEL, 1, wide("").as_ptr() as isize) };
                return 0;
            }
            let len = unsafe { SendMessageW(hwnd, WM_GETTEXTLENGTH, 0, 0) }.max(0) as usize;
            let mut buf = Zeroizing::new(vec![0u16; len + 1]);
            let got =
                unsafe { SendMessageW(hwnd, WM_GETTEXT, buf.len(), buf.as_mut_ptr() as isize) }
                    .max(0) as usize;
            let new_start = prev_word_boundary(&buf[..got.min(len)], end as usize);
            buf.zeroize();
            unsafe {
                SendMessageW(hwnd, EM_SETSEL, new_start, end as isize);
                SendMessageW(hwnd, EM_REPLACESEL, 1, wide("").as_ptr() as isize);
            }
            return 0;
        }
        unsafe { DefSubclassProc(hwnd, msg, w, l) }
    }
    unsafe {
        SetWindowSubclass(hwnd, Some(proc_fn), 3, 0);
    }
}

/// Checks whether the clipboard currently holds UTF-16 text containing `\r` or `\n`.
fn clipboard_has_line_break(owner: HWND) -> bool {
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

    unsafe {
        if OpenClipboard(owner) == 0 {
            return false;
        }
        let mut found = false;
        let handle = GetClipboardData(u32::from(CF_UNICODETEXT));
        if !handle.is_null() {
            let size = GlobalSize(handle);
            let ptr = GlobalLock(handle) as *const u16;
            if !ptr.is_null() {
                let max_units = size / size_of::<u16>();
                for i in 0..max_units {
                    let u = *ptr.add(i);
                    if u == 0 {
                        break;
                    }
                    if u == 0x000D || u == 0x000A {
                        found = true;
                        break;
                    }
                }
                GlobalUnlock(handle);
            }
        }
        CloseClipboard();
        found
    }
}

/// Subclasses a single-line secret `EDIT` control so pasting multi-line text is
/// rejected with an error message rather than silently keeping the first line.
pub fn subclass_single_line_secret(hwnd: HWND) {
    unsafe extern "system" fn proc_fn(
        hwnd: HWND,
        msg: u32,
        w: WPARAM,
        l: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if msg == WM_PASTE && clipboard_has_line_break(hwnd) {
            let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
            if let Some(s) = super::app::surface_of(root) {
                s.set_message("Values must be a single line.", true);
            }
            return 0;
        }
        unsafe { DefSubclassProc(hwnd, msg, w, l) }
    }
    unsafe {
        SetWindowSubclass(hwnd, Some(proc_fn), 2, 0);
    }
}

/// Shows a checkable popup menu of tags anchored below `anchor`.
/// Returns the toggled tag's id, or `None` if dismissed or no tags exist.
pub fn show_tag_menu(owner: HWND, anchor: HWND, tags: &[Tag], selected: &[TagId]) -> Option<TagId> {
    if tags.is_empty() {
        return None;
    }
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return None;
    }
    for (idx, tag) in tags.iter().enumerate() {
        let mut flags = MF_STRING;
        if selected.contains(&tag.id) {
            flags |= MF_CHECKED;
        } else {
            flags |= MF_UNCHECKED;
        }
        unsafe { AppendMenuW(menu, flags, idx + 1, wide(&tag.name).as_ptr()) };
    }
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe { GetWindowRect(anchor, &mut rc) };
    let cmd = unsafe {
        TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN | TPM_NONOTIFY,
            rc.left,
            rc.bottom,
            0,
            owner,
            null(),
        )
    };
    unsafe { DestroyMenu(menu) };
    if cmd > 0 {
        tags.get((cmd - 1) as usize).map(|t| t.id)
    } else {
        None
    }
}

/// Measures the pixel width of `text` drawn with `font` on `hwnd`.
pub fn measure_str_width(hwnd: HWND, text: &str, f: HFONT) -> i32 {
    if text.is_empty() {
        return 0;
    }
    let units = Zeroizing::new(wide(text));
    let mut size = SIZE { cx: 0, cy: 0 };
    unsafe {
        let dc = GetDC(hwnd);
        let old = SelectObject(dc, f);
        GetTextExtentPoint32W(dc, units.as_ptr(), (units.len() - 1) as i32, &mut size);
        SelectObject(dc, old);
        ReleaseDC(hwnd, dc);
    }
    size.cx
}

#[cfg(test)]
mod tests {
    use super::prev_word_boundary;

    fn boundary(s: &str, cursor: usize) -> usize {
        let units: Vec<u16> = s.encode_utf16().collect();
        prev_word_boundary(&units, cursor)
    }

    #[test]
    fn prev_word_boundary_deletes_word_and_trailing_spaces() {
        assert_eq!(boundary("hello world", 11), 6);
        assert_eq!(boundary("hello world   ", 14), 6);
        assert_eq!(boundary("hello world", 5), 0);
        assert_eq!(boundary("   ", 3), 0);
        assert_eq!(boundary("", 0), 0);
        assert_eq!(boundary("foo/bar baz", 7), 0);
        assert_eq!(boundary("foo bar", 4), 0);
    }
}
