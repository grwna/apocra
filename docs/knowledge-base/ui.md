# UI reference

## Surfaces and pages

| | Main | Tray popup |
|---|---|---|
| Pages | Setup, Unlock, List (Accounts & Secrets tabs), Edit, EditSecret, Tags, Settings (General, Security, Appearance), Import, ChangeMaster, Invalid | Unlock, List (Accounts & Secrets tabs) |
| Row buttons | Accounts: Copy, Edit, Delete, Copy email, Copy username. Secrets: Copy, Show/Hide (Hidden rows only), Edit, Delete | Accounts: Copy, Copy email, Copy username. Secrets: Copy |
| Size (96 DPI) | 760×640, minimum 560×600 | 340×460, fixed |

`Surface::goto(page)` wipes secret fields, destroys all children, then runs
`build`, `layout`, list filtering and default focus. `Page`, `SettingsSection`
and their `BackAction` rules live in `crates/app/src/page.rs`. `Page::Edit(None)`
is a new account.

The main window replaces native chrome with a custom flat title bar
(`TITLEBAR_HEIGHT = 40`, `WM_NCCALCSIZE`, `WM_NCHITTEST`): `ICON_SHIELD_HOLLOW`
(`TITLEBAR_ICON_PX = 24`) and `Apocra` (`kit::TITLEBAR_TEXT_PX = 16`) on the
left, hairline-divided minimize/maximize/close buttons on the right
(`HTMINBUTTON`/`HTMAXBUTTON`/`HTCLOSE` preserve Windows snap layouts).
Lock/setup screens draw `ICON_SHIELD` at `LOCK_SHIELD_MAIN_PX = 56` (main) and
`LOCK_SHIELD_POPUP_PX = 44` (popup). The tray popup has no shield mark. The
unlocked and locked tray icons are generated from `apocra_shield_hollow.png` and
`apocra_shield_hollow_locked.png`.

## Control ids (`pages.rs`, `list.rs`)

| Range | Ids |
|---|---|
| 1, 2 | `ID_OK` (Enter, main action), `ID_BACK` (Esc) |
| 10–13 | title, hint, error, status |
| 20–22 | master, confirm, current |
| 30–38 | search, add, settings, lock, open, quit, change master, filter arrow (37), tags (38) |
| 40–48 | platform (40), username (41), password (42), show (43), email (44), tag pick (45), tag new (46), tag add (47), open existing (48) |
| 50–52 | cache, auto-lock, clipboard clear |
| 60–61 | list (60), suggestion listbox (61) |
| 70+ | form labels (`ID_LABEL_BASE + n`) |
| 80–83 | filter platform (80), filter email (81), filter tags (82), filter clear (83) |
| 90–91 | start fresh (90), leave (91) |
| 100–103 | tags list (100), tag name (101), tag add/rename (102), tag delete (103) |
| 160–167 | Settings nav (General 160, Security 161, Appearance 162), Theme segmented radios (System 163, Light 164, Dark 165), Close action segmented radios (Tray 166, Quit 167) |
| 206–212 | Import from CSV button (206), Choose file (207), import list (208), Import confirm (209), Delete the file (210), Keep (211), detail text (212) |
| 217–224 | List tabs (Accounts 217, Secrets 218), secret name (219), secret key (220), secret value (221), level segmented radios (Visible 222, Hidden 223, Secret 224) |
| 230–233 | required-fields note (230), filter popup search (231), filter popup list (232), Tags page search (233) |
| 999 | empty-list message |
| 1000+ | rows: `1000 + row*10 + slot` (platform/name 0, email/key 1, copy 2, edit 3, delete 4, copy email 5, copy username 6, separator 7, username/value 8, show/hide 9) |

`SECRET_FIELDS` = master, confirm, current, password, secret value (221).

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
| 5 | `RevealSecret` | re-mask shown `Hidden` secret value (30 s) |

## Input routing

- The loop runs `suggest::handle_key` (Up/Down/Enter/Esc when the suggestion
  listbox is visible) **before** `IsDialogMessageW`, then `IsDialogMessageW` per
  top-level window.
- `CBN_SELCHANGE` and `LBN_SELCHANGE` share numeric code `1`, so `WM_COMMAND`
  routes strictly by control ID: settings combos only (`ID_AUTOLOCK`, `ID_CACHE`,
  `ID_CLIPCLEAR`), suggestion listbox (`61`) and tags list (`100`).
- Filter buttons (`80`–`82`) open the custom themed `ApocraFilterPopup` window
  (`crates/win/src/ui/filter_popup.rs`), with a search box (`231`), `All` pinned
  at the top, and multi-select checkmarks. Selecting an option does not close
  the popup; clicking outside, clicking its button again, or pressing Esc closes
  it.
- All edit controls (including masked password fields in `SECRET_FIELDS`) are
  subclassed so Ctrl+Backspace deletes the previous word instead of inserting
  `0x7F`.
- Accepting a platform suggestion from `ID_SUGGEST` closes the suggestion
  listbox, matching Email.
- On `Page::EditSecret`, `ID_SECRET_VALUE` is masked only when Level is `Hidden`
  or `Secret`, and displayed in plaintext when Level is `Visible`, updating
  immediately when switching levels.
- `Page::Edit` scrolls vertically so all fields and buttons stay reachable at
  the minimum window size. Required fields show a red `*` marker with a
  `* required fields` note (`ID_REQUIRED_NOTE`, 230).
- Owner-drawn buttons are not push buttons to the dialog manager, so
  `click_focused_button` redirects Enter to the focused button.
- `WM_COMMAND` handles clicks (posted as `WM_APP_CLICK`), `EN_CHANGE` on search,
  platform and email, edit focus notifications (including suggestion refresh/hide),
  `CBN_SELCHANGE` and `LBN_SELCHANGE`.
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
  Contrast via `SPI_GETHIGHCONTRAST` + `GetSysColor`). `Fonts` uses the
  DEFLATE-compressed embedded Inter (`Inter_18pt-Regular.ttf.deflate`,
  `Inter_18pt-SemiBold.ttf.deflate`, inflated via `inflate.rs` at startup; Segoe
  UI if it fails), `Consolas` (`Style::Mono`, `Style::PanelMono`), and
  `Segoe MDL2 Assets` (copy/check/chevron glyphs) at DPI-scaled sizes. Never
  create a font with `FF_DONTCARE`: it maps to a bitmap font.
- `Style` is stored in each control's `GWLP_USERDATA`; it selects font and colour.
  Controls: `Primary`, `Tonal`, `Outline`, `Danger`, `DangerSolid`, `Icon`,
  `IconActive`, `NavItem`, `NavActive`, `Segment`, `SegmentActive`, `Tab`,
  `TabActive`, `Toggle`. **Hide** buttons use filled sage (`Style::Primary`)
  while **Show** buttons remain dark (`Style::Outline` / `Style::Tonal`).
- Native `COMBOBOX` controls use `CBS_OWNERDRAWFIXED | CBS_HASSTRINGS` and
  `subclass_combo` to match the theme while preserving keyboard, screen readers,
  and `CB_*` messages.
- Buttons are owner drawn and double buffered. The list is `WS_EX_COMPOSITED` and
  updates use the `*_if_changed` helpers to avoid flicker.
- DPI: per-monitor v2 from the manifest. `WM_DPICHANGED` recreates fonts, reloads
  icons, rebuilds the row pool and lays out again.

## List virtualisation

`ListState`: `tab` (`ListTab`), `ids` (filtered account ids), `secret_ids`
(filtered secret ids), `top` (first visible index), `pool` (rows of controls
created), `copied` (`Option<(AccountId, CopyKind)>`), `copied_secret`
(`Option<SecretId>`), `filter` (`Filter`), `filter_open`, `hovered_row`. `bind`
dispatches to `bind_accounts` or `bind_secrets`; row height is 56. On the
Secrets tab, each row shows `name` on top and `key · value` below (masked as
`••••••••` for `Hidden` and `Secret`, or revealed plaintext while shown). A
shown `Hidden` value is automatically masked when scrolled out of view.
