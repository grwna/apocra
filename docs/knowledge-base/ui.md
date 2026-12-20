# UI reference

## Surfaces and pages

| | Main | Tray popup |
|---|---|---|
| Pages | Setup, Unlock, List, Edit, Settings (General, Security, Appearance), ChangeMaster | Unlock, List |
| Row buttons | Copy, Edit, Delete | Copy |
| Size (96 DPI) | 760×640, minimum 560×600 | 340×460, fixed |

`Surface::goto(page)` wipes secret fields, destroys all children, then runs
`build`, `layout`, list filtering and default focus. `Page`, `SettingsSection`
and their `BackAction` rules live in `crates/app/src/page.rs`. `Page::Edit(None)`
is a new account.

The main window replaces native chrome with a custom flat title bar
(`TITLEBAR_HEIGHT = 36`, `WM_NCCALCSIZE`, `WM_NCHITTEST`): `ICON_SHIELD_HOLLOW`
and `Apocra` on the left, hairline-divided minimize/maximize/close buttons on the
right (`HTMINBUTTON`/`HTMAXBUTTON`/`HTCLOSE` preserve Windows snap layouts).
The tray popup has no shield mark.

## Control ids (`pages.rs`, `list.rs`)

| Range | Ids |
|---|---|
| 1, 2 | `ID_OK` (Enter, main action), `ID_BACK` (Esc) |
| 10–13 | title, hint, error, status |
| 20–22 | master, confirm, current |
| 30–36 | search, add, settings, lock, open, quit, change master |
| 40–43 | name, username, password, show |
| 50–52 | cache, auto-lock, clipboard clear |
| 60 | list |
| 70+ | form labels (`ID_LABEL_BASE + n`) |
| 160–167 | Settings nav (General 160, Security 161, Appearance 162), Theme segmented radios (System 163, Light 164, Dark 165), Close action segmented radios (Tray 166, Quit 167) |
| 999 | empty-list message |
| 1000+ | rows: `1000 + row*10 + slot` (name 0, user 1, copy 2, edit 3, delete 4) |

`SECRET_FIELDS` = master, confirm, current, password.

## Messages

| Message | Value | Purpose |
|---|---|---|
| `WM_APP_TRAY` | `WM_APP+1` | tray icon events |
| `WM_APP_UNLOCKED` | `+2` | worker result; owns a boxed `UnlockDone` |
| `WM_APP_CLICK` | `+3` | deferred button click |
| `WM_APP_QUIT` | `+4` | quit request from the console thread |
| activate (registered) | per vault | second launch |
| `TaskbarCreated` | registered | re-add the icon after Explorer restarts |

## Timers (all on the main window, driven by `Controller` via `WinPlatform`)

| Id | `Timer` | Purpose |
|---|---|---|
| 1 | `AutoLock` | auto-lock |
| 2 | `Cache` | plaintext cache expiry |
| 3 | `Clipboard` | clipboard clear and retry |
| 4 | `Feedback` | "Copied" label reset (1500 ms) |

## Input routing

- The loop runs `IsDialogMessageW` per top-level window, giving Tab, Enter
  (`IDOK`) and Esc (`IDCANCEL`).
- Owner-drawn buttons are not push buttons to the dialog manager, so
  `click_focused_button` redirects Enter to the focused button.
- `WM_COMMAND` handles clicks (posted as `WM_APP_CLICK`), `EN_CHANGE` on search,
  edit focus repaints and `CBN_SELCHANGE`.
- The list forwards `WM_COMMAND`, `WM_DRAWITEM` and button colour messages to
  its top-level window, and handles row hover and static text colours locally.
- Destructive account deletion uses the custom modal window class
  `ApocraModal` (`confirm_delete`), disabling the owner window while open and
  running a local `IsDialogMessageW` loop.

## Layout and drawing

- Auth pages (Setup, Unlock) show `ICON_SHIELD` above the heading and a centred
  panel up to 400 wide.
- Form pages (Edit, ChangeMaster) use one bordered panel up to 480 wide.
- The List page uses a `bar` header, a single bordered `panel` list with inset
  `divider` lines and row hover, and a status footer (24 px margin on main, 16 px
  on popup).
- Settings uses left side navigation (48 px items, back button above) and a
  single grouped panel per section. Updating any single setting or UI preference
  calls `Controller::update_setting` / `Controller::update_ui_pref`, preserving
  every other stored field.
- Edit controls sit inside flat 1 px bordered frames painted by the parent
  (`frames`). Panels, dividers, and bars are painted by the parent too.
- `Theme` caches GDI brushes and pens per theme (dark, light, and Windows High
  Contrast via `SPI_GETHIGHCONTRAST` + `GetSysColor`). `Fonts` requests `Inter`
  and `JetBrains Mono` at DPI-scaled sizes (with system fallback if not installed).
- `Style` is stored in each control's `GWLP_USERDATA`; it selects font and colour.
  Controls: `Primary`, `Tonal`, `Outline`, `Danger`, `DangerSolid`, `Icon`,
  `NavItem`, `NavActive`, `Segment`, `SegmentActive`, `Toggle`.
- Native `COMBOBOX` controls use `CBS_OWNERDRAWFIXED | CBS_HASSTRINGS` and
  `subclass_combo` to match the theme while preserving keyboard, screen readers,
  and `CB_*` messages.
- Buttons are owner drawn and double buffered. The list is `WS_EX_COMPOSITED` and
  updates use the `*_if_changed` helpers to avoid flicker.
- DPI: per-monitor v2 from the manifest. `WM_DPICHANGED` recreates fonts, reloads
  icons, rebuilds the row pool and lays out again.

## List virtualisation

`ListState`: `ids` (filtered account ids), `top` (first visible index), `pool`
(rows of controls created), `copied`, `hovered_row`. `bind` pushes data into the
pool; row height is 56. The pool grows with the window and never shrinks.
Scrolling is by whole rows.
