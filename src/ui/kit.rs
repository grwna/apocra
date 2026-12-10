//! Thin safe wrappers over Win32, plus the theme and custom-drawn buttons.
//!
//! SAFETY (whole module): Win32 validates window and GDI handles, so a stale or
//! null handle makes a call fail harmlessly rather than touch invalid memory.
//! Pointers passed are to locals or NUL-terminated buffers that outlive the call.

use latchkey::{SecretBuf, ThemeChoice};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use zeroize::{Zeroize, Zeroizing};

pub use windows_sys::Win32::System::SystemServices::{
    SS_CENTER, SS_ENDELLIPSIS, SS_LEFT, SS_NOPREFIX,
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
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
    unsafe { SetWindowTextW(hwnd, wide(text).as_ptr()) };
}

pub fn get_text(hwnd: HWND) -> Zeroizing<String> {
    let mut units = Zeroizing::new(read_units(hwnd));
    let text = Zeroizing::new(String::from_utf16_lossy(&units));
    units.zeroize();
    text
}

fn read_units(hwnd: HWND) -> Vec<u16> {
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

pub fn place(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {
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
        place(hwnd, x, y, w, h);
    }
}

/// Like `show`, but leaves the control alone, unpainted, if it's already so.
/// Reads the control's own flag: `IsWindowVisible` also says no when a parent is
/// hidden, and then a row that should be hidden would stay shown for later.
pub fn show_if_changed(hwnd: HWND, visible: bool) {
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    if (style & WS_VISIBLE != 0) != visible {
        show(hwnd, visible);
    }
}

/// Like `set_text`, but leaves the control alone, unpainted, if it already says
/// this. Returns whether the text changed.
pub fn set_text_if_changed(hwnd: HWND, text: &str) -> bool {
    let want: Vec<u16> = text.encode_utf16().collect();
    let mut now = vec![0u16; want.len() + 2];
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

/// Colours and brushes for the light or dark theme.
pub struct Theme {
    pub dark: bool,
    pub bg: u32,
    pub surface: u32,
    pub raised: u32,
    pub raised_hover: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub on_accent: u32,
    pub danger: u32,
    bg_brush: HBRUSH,
    surface_brush: HBRUSH,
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

impl Theme {
    pub fn new(choice: ThemeChoice) -> Self {
        let dark = match choice {
            ThemeChoice::System => system_uses_dark_mode(),
            ThemeChoice::Light => false,
            ThemeChoice::Dark => true,
        };
        let (bg, surface, raised, raised_hover, border, text, muted, danger) = if dark {
            (
                rgb(0x1F, 0x20, 0x24),
                rgb(0x2A, 0x2C, 0x31),
                rgb(0x33, 0x36, 0x3C),
                rgb(0x3E, 0x41, 0x48),
                rgb(0x47, 0x4A, 0x52),
                rgb(0xEC, 0xED, 0xEF),
                rgb(0xA3, 0xA7, 0xAF),
                rgb(0xF0, 0x71, 0x6B),
            )
        } else {
            (
                rgb(0xF6, 0xF7, 0xF9),
                rgb(0xFF, 0xFF, 0xFF),
                rgb(0xFF, 0xFF, 0xFF),
                rgb(0xEC, 0xEE, 0xF1),
                rgb(0xD0, 0xD4, 0xDA),
                rgb(0x1C, 0x1E, 0x22),
                rgb(0x5F, 0x65, 0x6E),
                rgb(0xC6, 0x2F, 0x2A),
            )
        };
        Self {
            dark,
            bg,
            surface,
            raised,
            raised_hover,
            border,
            text,
            muted,
            accent: rgb(0x2F, 0x6F, 0xEB),
            accent_hover: rgb(0x48, 0x82, 0xF2),
            on_accent: rgb(0xFF, 0xFF, 0xFF),
            danger,
            bg_brush: unsafe { CreateSolidBrush(bg) },
            surface_brush: unsafe { CreateSolidBrush(surface) },
        }
    }

    pub fn bg_brush(&self) -> HBRUSH {
        self.bg_brush
    }

    pub fn surface_brush(&self) -> HBRUSH {
        self.surface_brush
    }

    /// Applies the matching system chrome to a control or window.
    pub fn style_control(&self, hwnd: HWND, class_theme: &str) {
        let name = if self.dark {
            wide(class_theme)
        } else {
            wide("")
        };
        unsafe { SetWindowTheme(hwnd, if self.dark { name.as_ptr() } else { null() }, null()) };
    }

    pub fn style_titlebar(&self, hwnd: HWND) {
        let on = i32::from(self.dark);
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&raw const on).cast(),
                4,
            );
            // Repaints the title bar now, not whenever it next changes.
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
}

impl Drop for Theme {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.bg_brush);
            DeleteObject(self.surface_brush);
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
    Error,
    Field,
    Primary,
    Secondary,
    Danger,
}

impl Style {
    pub fn of(hwnd: HWND) -> Self {
        match unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } {
            1 => Style::Muted,
            2 => Style::Small,
            3 => Style::Strong,
            4 => Style::Title,
            5 => Style::Error,
            6 => Style::Field,
            7 => Style::Primary,
            8 => Style::Secondary,
            9 => Style::Danger,
            _ => Style::Body,
        }
    }

    pub fn apply(self, hwnd: HWND) {
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, self as isize) };
    }
}

/// The font set for one DPI.
pub struct Fonts {
    body: HFONT,
    small: HFONT,
    strong: HFONT,
    title: HFONT,
}

fn font(face: &str, px: i32, dpi: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -scale(px, dpi),
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32,
            wide(face).as_ptr(),
        )
    }
}

impl Fonts {
    pub fn new(dpi: i32) -> Self {
        Self {
            body: font("Segoe UI", 14, dpi),
            small: font("Segoe UI", 12, dpi),
            strong: font("Segoe UI Semibold", 14, dpi),
            title: font("Segoe UI Semibold", 22, dpi),
        }
    }

    pub fn for_style(&self, style: Style) -> HFONT {
        match style {
            Style::Small => self.small,
            Style::Strong | Style::Primary => self.strong,
            Style::Title => self.title,
            _ => self.body,
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.body);
            DeleteObject(self.small);
            DeleteObject(self.strong);
            DeleteObject(self.title);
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

pub fn round_rect(dc: HDC, rc: &RECT, fill: u32, line: u32, radius: i32) {
    unsafe {
        let brush = CreateSolidBrush(fill);
        let pen = CreatePen(PS_SOLID, 1, line);
        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, pen);
        RoundRect(dc, rc.left, rc.top, rc.right, rc.bottom, radius, radius);
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        DeleteObject(brush);
        DeleteObject(pen);
    }
}

/// Paints an owner-drawn button in the current theme, double-buffered so that
/// the Copy feedback does not flicker.
pub fn draw_button(item: &DRAWITEMSTRUCT, theme: &Theme, fonts: &Fonts, hovered: bool, dpi: i32) {
    let style = Style::of(item.hwndItem);
    let state = item.itemState;
    let pressed = state & ODS_SELECTED != 0;
    let disabled = state & ODS_DISABLED != 0;
    let focused = state & ODS_FOCUS != 0 && state & ODS_NOFOCUSRECT == 0;

    let (fill, line, text) = match style {
        Style::Primary if disabled => (theme.raised, theme.border, theme.muted),
        Style::Primary if hovered || pressed => {
            (theme.accent_hover, theme.accent_hover, theme.on_accent)
        }
        Style::Primary => (theme.accent, theme.accent, theme.on_accent),
        Style::Danger if hovered || pressed => (theme.raised_hover, theme.danger, theme.danger),
        Style::Danger => (theme.raised, theme.border, theme.danger),
        _ if disabled => (theme.raised, theme.border, theme.muted),
        _ if hovered || pressed => (theme.raised_hover, theme.border, theme.text),
        _ => (theme.raised, theme.border, theme.text),
    };
    let line = if focused { theme.accent } else { line };

    let rc = item.rcItem;
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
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
        FillRect(dc, &area, theme.bg_brush());
        round_rect(dc, &area, fill, line, scale(8, dpi));

        let label = read_units(item.hwndItem);
        let old_font = SelectObject(dc, fonts.for_style(style));
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, text);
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
