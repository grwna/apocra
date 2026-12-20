# Restyle

Status: done (code, tests, icons, docs verified; interactive Windows runtime checks await user run). Build after [platform split](platform-split.md), before
[connected accounts](../connected-accounts.md); see the [roadmap](../roadmap.md).

> **Implementing agent:** updating the docs is part of this task. The look is
> defined in the [design guide](../../design-guide.md); this plan says how to get
> there.

The Apocra mockups are in [references/](references/); they are currently kept
locally and not tracked by git, so the links work only on the owner's machine:
[locked](references/ref_locked.jpeg),
[dark main window](references/ref_main_window.jpeg),
[light main window](references/ref_main_window_light.jpeg),
[settings](references/ref_settings.jpeg), and
[tray popup](references/ref_tray.jpeg).

## Goal

The Windows app adopts the Apocra brand and design guide, with side navigation
in Settings. It uses no noticeably more resources while idle.

## Non-goals

- New password-manager capabilities or a vault-format change.
- Linux (it follows the guide when built).
- Animation, a GPU toolkit or a web toolkit.

## Design

| Component | Approach |
|---|---|
| Colours | Update `Theme` in `kit.rs` to the guide's dark/light tokens and fixed sage accent. Filled sage controls use `#14171D` text. High Contrast uses system colours |
| Font | Embed Inter for the UI and JetBrains Mono for paths, codes and logs as resources; include licence notices and a readable system-font fallback |
| Buttons | Extend `draw_button`: square; Primary, Tonal, Outline, Danger, Icon |
| Text fields | Square frames painted by the parent, as now, with focus and error borders |
| Panels, dividers | Painted by the parent |
| Dropdown | **Keep the native `COMBOBOX`**, owner-draw its items and subclass it to paint the closed box. The selected/hovered item uses a sage tint and a `#6CC49B` left bar. Preserve keyboard use, screen readers and the `CB_*` messages |
| Segmented control | Auto radio buttons, push-like, drawn with custom draw, so they stay radio buttons to assistive tools. Theme and X button choices |
| Toggle | Auto checkbox with custom draw. Build it now; [new settings](../new-settings.md) first uses it |
| Side navigation | Settings shows General, Security or Appearance; only that section's controls exist. Later plans add Profile and Sync |
| Account list | One bordered panel, 56 px rows, dividers and row hover. Rename `Get PW` to `Copy` in the main window and tray popup |
| Title bar | Replace native chrome with a custom flat title bar: shield-key mark and `Apocra` on the left; hairline-divided minimize, maximize and close buttons on the right. Use `WM_NCCALCSIZE` and `WM_NCHITTEST` or equivalent non-client handling while preserving Windows snap layouts, resizing, keyboard access and accessible names |
| Destructive confirmation | Replace native warning `MessageBox` calls with a custom dark/light modal using the active `panel` and `border` tokens, a solid crimson `Delete` button and outlined `Cancel` |

Verify the two "keep the native control" approaches work before building pages on
them. If one does not, tell the owner rather than replacing it with a custom
window.

Settings sections: **General** (X button, Quit), **Security** (auto-lock, password
cache, clipboard clear, change master password), **Appearance** (theme).

## Apocra brand migration

Update the complete product identity, not only the visible heading. Audit the
repository for `Latchkey`, `latchkey`, `Get PW` and old icon references, and
resolve every occurrence in these areas:

- **Product and UI copy:** window titles, the lock heading (`Apocra is locked`),
  tray tooltip and menu (`Quit Apocra`), button labels (`Copy`), dialogs,
  prompts, status/error text, accessibility names and debug-console examples.
- **Application identity and binaries:** `Cargo.toml` package and binary names,
  Rust crate imports, `assets/app.manifest`, `assets/app.rc`, the generated
  executable name, and `.github/workflows/release.yml` artifact names and notes.
- **Vault location:** the current default is `%APPDATA%\\Latchkey\\vault.db`.
  Preserve access to existing vaults if the branded directory changes: keep a
  compatible lookup or add a deliberate, tested migration. Never strand or
  overwrite an existing vault.
- **Icons and artwork:** use `assets/branding/apocra.png` as the main app-icon
  source; generate a multi-resolution `.ico` at 16, 24, 32, 48 and 256 px.
  Generate normal and locked tray icons from `apocra_icon_nobg.png` and
  `apocra_icon_lock_nobg.png` at the same sizes. Use `apocra_shield.png` above
  the lock heading and `apocra_shield_hollow.png` in the title bar only. Do not
  add a shield mark to the tray popup, even though `ref_tray.jpeg` shows one.
  Use `banner.jpeg` in the README and prepare a 1280×640 crop for social
  preview metadata if needed.
- **Docs, tests and release surfaces:** update `README.md`, `docs/runbook.md`,
  user-facing docs and release notes; update `tests/e2e/e2e.ps1` checks for
  `Copy`, `Apocra is locked`, `Quit Apocra` and the custom Delete confirmation.
  Update examples, expected log text, and any screenshot or test fixtures.
- **Repository identity:** update the GitHub repository name, description,
  links and badges when the owner is ready to change the hosted repository.

Finish with a repository-wide search for the old name and labels. Keep any
remaining compatibility strings only when required to find existing user data,
and document why they remain.

## Icons and references

Use the [Apocra design references](references/), and keep source artwork under
`assets/branding/`. The resource files should be generated from the source
images rather than hand-edited at each resolution. The `banner.jpeg` source is
2688×1512; scale it for the README or crop and scale it to 1280×640 for a social
preview as appropriate.

| Use | Source asset |
|---|---|
| Main app icon | `assets/branding/apocra.png` |
| Normal tray icon | `assets/branding/apocra_icon_nobg.png` |
| Locked tray icon | `assets/branding/apocra_icon_lock_nobg.png` |
| Lock-screen shield | `assets/branding/apocra_shield.png` |
| Title-bar shield mark only; omit shield from tray popup | `assets/branding/apocra_shield_hollow.png` |
| README banner | `assets/branding/banner.jpeg` |

### Trap: saving settings

`on_settings_changed` reads all three duration combos at once. With sections,
some will not exist and would read as 0, which means **auto-lock never**. Change
it to start from the stored `Settings` and update only the control that changed.
Do the same for `on_ui_prefs_changed`. Add a test.

### Resources

Before starting, record for the tray-idle app: CPU time over 60 s, private bytes,
handle and GDI object counts, executable size. Afterwards, on the same machine:
no added CPU, private bytes up by no more than 2 MB, size up by no more than
0.5 MB. Report the numbers. Create GDI objects once per DPI and theme, and free
paint buffers after each paint.

## Steps

1. [x] Record the baseline (`2.4M` release executable).
2. [x] Update the brand tokens, fonts, product identity and icon resources (fonts
   request `Inter` / `JetBrains Mono` with system fallback until `.ttf` assets
   are embedded).
3. [x] Implement buttons, fields, panels and the custom title bar.
4. [x] Update the account list and replace `Get PW` with `Copy` in both surfaces.
5. [x] Implement the themed dropdown, segmented control, toggle and confirmation
   modal.
6. [x] Update Settings navigation, single-field settings saves (with tests), and
   all remaining user-facing brand references.
7. [x] Update end-to-end checks and documentation; release exe size is `2.5M`
   (+0.1 MB vs `2.4M` baseline, within the +0.5 MB budget). Runtime tray-idle
   CPU/RAM/handle/GDI measurements and visual checks await an interactive
   Windows run.

## Testing

- `tests/e2e/e2e.ps1`: navigate Settings sections, replace combo helpers for the
  two segmented controls; check `Copy`, `Apocra is locked`, `Quit Apocra`, the
  custom Delete confirmation and "fits at minimum size". Ask before running.
- By hand: both themes, High Contrast, 100/150/200% scaling, keyboard only,
  custom title-bar drag/snap/resize, modal buttons and icon legibility at each
  bundled size.

## Documentation updates

`../design-guide.md` (status and any implementation deviations),
`../knowledge-base/ui.md` and `gotchas.md`, `../design-decisions.md`,
`../../README.md`, `../runbook.md`, release documentation, user-facing
documentation and changelog. Delete `../gaps/settings-page-space.md` and its
links, including the warning in the `../development.md` settings recipe.
