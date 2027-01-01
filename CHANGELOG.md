# Changelog

Changes to Apocra that users can notice. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions are numbered
as described in [docs/releasing.md](docs/releasing.md).

## [Unreleased]

## [0.2.3] - 2027-01-01

### Added

- **Popup shortcut** under **Settings → General** (off by default): register a
  global Windows hotkey to toggle the tray popup instantly without spawning a
  new process. Supports standard modifier chords and rare keys (`F13`–`F24`,
  with or without modifiers, such as `Ctrl+Alt+Shift+F24`).

### Fixed

- `--popup` activation no longer gets dropped by the 250 ms tray-click debounce
  guard.
- The tray popup no longer flashes white for a frame when opened in dark mode.

## [0.2.2] - 2026-12-29

### Added

- `--popup` command-line option opens or toggles the tray popup (and starts
  hidden in the tray if Apocra is not running yet), making it easy to bind to a
  global hotkey.

## [0.2.1] - 2026-12-28

### Fixed

- The main window can now be resized from its left, right, and bottom edges on
  Windows 11, not just the top edge.
- Left and Right arrow keys in confirmation dialogs now move focus in the
  matching direction instead of reversed.
- Switching between **Settings** sections is faster when returning to
  **Security**, and combobox dark-mode styling no longer blocks the page switch.

## [0.2.0] - 2026-12-28

### Added

- **Profiles:** several people sharing one Windows login can each keep a private
  vault. Pick a profile on the lock screen or in the tray popup. Add one, or
  remove one by typing its name (moved aside, not erased), on the lock screen.
  Rename or permanently delete your own under **Settings → Profile**.
  The lock screen uses the theme and X button choice of the profile last
  unlocked. Picking another changes neither until it is unlocked.
- `--data-dir <path>` keeps the profiles somewhere other than `%APPDATA%\Apocra`.
- **Lock when Windows locks or sleeps**, on by default, under **Settings →
  Security**. Apocra locks at once and clears what it copied.
- **Start with Windows**, off by default, under **Settings → General**: starts
  hidden in the tray at sign-in.
- **Compact rows**, off by default, under **Settings → Appearance**: one line for
  each account and secret. Compact secrets show no value and no Show button.
- **Password generator** on the Edit page: **Generate** fills the password
  field masked (with **Show** to reveal), **Options** opens an overlay for
  length (8–64, default 20), character sets (lowercase, uppercase, digits, 23
  symbols), and avoiding look-alikes (`0 O 1 l I`), remembered per profile.
  **Copy new** seals the password before copying so it survives lock, quit, or
  crash and is offered on the **Unsaved password** page after the next unlock.
  **Copy current password** copies an existing account's saved password without
  displaying it. Saving a generated password on an existing account asks once
  before replacing the old one.
- The exe carries its name and version, which Windows shows in Task Manager and
  Startup settings.
- **Update checker:** checks GitHub Releases on app launch (on by default,
  toggleable under **Settings → General**, with a manual **Check now** button)
  and silently skips when offline. When a newer release is available, prompts
  with **Update** (downloads the binary, verifies its SHA-256 hash against the
  `SHA256SUMS.txt` release asset, replaces `apocra.exe`, and relaunches),
  **Skip this version**, or **Remind me later** (until next launch).
- Release checksums are now published as `SHA256SUMS.txt` and `SHA512SUMS.txt`
  release assets rather than embedded in the release notes message.

### Changed

- **Your existing vault moves.** At first start `%APPDATA%\Apocra\vault.db`
  becomes a profile named "Default". The vault format is unchanged, but **Apocra
  0.1.0 will no longer find it and will show first-run setup**. Nothing is lost:
  the file is in a folder under `%APPDATA%\Apocra\profiles`. A vault created
  there by 0.1.0 later becomes another profile.
- **Apocra now locks when Windows locks, sleeps or wakes, also in existing
  vaults.** Turn it off under Settings → Security to keep the old behaviour.
- Quit any running older Apocra before upgrading. Until then the vault is not moved.
- `--vault` means a single vault without profiles, as before. `--vault`,
  `--data-dir`, and `--log-file` require a separate path argument; omitting the
  path or joining it with `=` is rejected.
- An unknown command-line option is now an error. Before, a misspelt one such as
  `--vaul` was ignored, and Apocra opened your real data.
- Hiding the window or tray popup now clears any master password typed but not
  submitted, so the next person can't submit it.
- A question or file dialog that is open when Apocra locks now closes and does
  nothing.

### Fixed

- Apocra could crash if Windows sent it a message while it was copying, such as a
  theme change, sign-out, close, or a click on the tray icon.
- Locking while an unlock was in progress is no longer undone when it finishes.
- Long confirmation messages are no longer cut off.
- Settings labels no longer cover their controls in the smallest window. The
  smallest window is now 600 wide instead of 560.
- Pressing Enter on the CSV import page could crash Apocra.
- A settings record of the wrong type in the file no longer stops the vault
  opening: the defaults apply.
- A damaged database row with an unexpected column type no longer prevents
  unlocking the rest of the vault.
- Error messages inside panels now match the panel background instead of showing
  a page-coloured band.
- Moving Apocra to a monitor with different display scaling no longer leaves
  filter dropdowns or dropdown menus with stale fonts or clipped rows.
- Clicking **Show** on a partially visible bottom row in the Secrets list no
  longer hides it again immediately.
- Rapidly double-clicking an item in a filter dropdown now toggles it instead of
  ignoring the second click.
- Settings titles and descriptions no longer clip at the minimum 600 px window
  width.
- Opening the same vault through a path alias (junction, `subst` drive, or short
  name) no longer starts a second Apocra process.
- Rows with a malformed ID in a corrupted vault are now counted and reported in
  the debug log instead of being skipped silently.

### Security

- Copying a password or secret while the clipboard was busy could leave the
  decrypted value cached in memory past its cache expiry time. The cache timer
  is now always armed when a value is cached.
- Vault files whose internal structure was altered (added triggers, tables,
  constraints) are refused with the invalid-vault screen. Such files could
  silently discard saved entries or keep old keys across a password change. This
  includes vaults whose structure was edited with a database tool.
- A shown Hidden secret could stay, invisible but readable by other programs,
  in the list after leaving or filtering it, even though it looked masked. It
  is now removed at once. This affected 0.1.0.
- The filter dropdown no longer keeps emails or platforms, invisible but
  readable by other programs, after a lock. This affected 0.1.0.
- A key can only ever unlock the vault it was derived for.
- Profiles give privacy from casual access only: profile names are visible, and
  anyone using the same Windows login can remove a profile or tamper with files.

## [0.1.0] - 2026-12-23

Initial public release of Apocra.

### Added

- Offline password manager for Windows in a single portable `.exe`, with one
  encrypted vault protected by a master password.
- **Accounts** tab with platform, optional email, optional username, write-only
  password (copyable, never displayed after saving), and optional tags (up to 10
  per account, 100 tags total).
- **Secrets** tab alongside Accounts (in both the main window and tray popup)
  for single-line development credentials and key–value pairs with **Visible**,
  **Hidden** (Show/Hide with 30-second auto-mask), and **Secret** (copy-only)
  levels, shared tags, search, and tag filtering.
- Main window and system tray popup for quick copying, with a custom flat title
  bar, bordered account rows, row hover, inline copy icons for email and
  username, and a custom delete confirmation dialog.
- Live search and a collapsible multi-select filter panel (platform, email, and
  tags) with searchable dropdowns, plus inline suggestions for existing
  platforms and emails when adding or editing accounts.
- Duplicate protection per platform, shared platform/email rename prompts
  (**Yes** = all matching accounts, **No** = this account only, **Cancel** =
  don't save), and a **Tags** management page with live search and usage counts.
- CSV import (**Settings → General → Import from CSV**) for Apocra's
  four-column format (`platform`, `email`, `username`, `password`) with comma or
  semicolon separators, full-file validation, duplicate preview, atomic import,
  and an optional prompt to delete the source file afterwards.
- Automatic locking after inactivity, configurable clipboard auto-clear with
  Windows clipboard history and cloud sync exclusion, configurable in-memory
  cache expiry, master password change, and configurable close button behaviour.
- Light, dark, and follow-system themes, plus Windows High Contrast support.
- Bundled Inter fonts (Regular and SemiBold, SIL Open Font License 1.1; see
  `OFL.txt`), with Consolas for paths and codes.
- Invalid-vault recovery screen at startup for corrupt, unsupported, or newer
  vault files.
- Debug mode (`--debug`, `--log-file`) that traces app flow without logging
  secrets, plus `--tray` and `--vault` command-line options.

*Note: Release binaries are currently unsigned, so Windows SmartScreen may warn
when running the executable.*
