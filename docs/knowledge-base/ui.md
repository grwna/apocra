# UI reference

## Surfaces and pages

| | Main | Tray popup |
|---|---|---|
| Pages | Setup, Unlock, List, Edit, Settings, ChangeMaster | Unlock, List |
| Row buttons | Get PW, Edit, Delete | Get PW |
| Size (96 DPI) | 720×640, minimum 560×600 | 340×460, fixed |

`Surface::goto(page)` wipes secret fields, destroys all children, then runs
`build`, `layout`, list filtering and default focus. `Page` (and its `BackAction`
rules) lives in `crates/app/src/page.rs`. `Page::Edit(None)` is a new account.

## Control ids (`pages.rs`, `list.rs`)

| Range | Ids |
|---|---|
| 1, 2 | `ID_OK` (Enter, main action), `ID_BACK` (Esc) |
| 10–13 | title, hint, error, status |
| 20–22 | master, confirm, current |
| 30–36 | search, add, settings, lock, open, quit, change master |
| 40–43 | name, username, password, show |
| 50–54 | cache, auto-lock, clipboard clear, theme, close action |
| 60 | list |
| 70+ | form labels (`ID_LABEL_BASE + n`) |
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
- The list forwards `WM_COMMAND`, `WM_DRAWITEM` and colour messages to its
  top-level window.

## Layout and drawing

- Forms use `Surface::stack` with `Slot`s (`Text`, `Gap`, `Field`, `FieldWith`,
  `Combo`, `Buttons`), one column up to 460 wide. The list page uses
  `layout_list`.
- Edit controls sit inside rounded frames painted by the parent (`frames`).
- `Style` is stored in each control's `GWLP_USERDATA`; it selects font and colour.
  Buttons: `Primary`, `Secondary`, `Danger`.
- Buttons are owner drawn and double buffered. The list is `WS_EX_COMPOSITED` and
  updates use the `*_if_changed` helpers to avoid flicker.
- DPI: per-monitor v2 from the manifest. `WM_DPICHANGED` recreates fonts, rebuilds
  the row pool and lays out again.
- Settings combos store the value as item data; a value outside the presets is
  added as "N seconds". Changes save immediately.

## List virtualisation

`ListState`: `ids` (filtered account ids), `top` (first visible index), `pool`
(rows of controls created), `copied`. `bind` pushes data into the pool; row height
is 54. The pool grows with the window and never shrinks. Scrolling is by whole
rows.
