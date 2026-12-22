# Changelog

Changes to Apocra that users can notice. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions are numbered
as described in [docs/releasing.md](docs/releasing.md).

## [Unreleased]

Nothing has been released yet. This is what the first release will contain.

### Added

- An offline password manager for Windows in a single `.exe`, with one vault
  protected by a master password.
- Accounts with a platform, an optional email, an optional username, a password
  and optional tags (up to 10 per account, 100 tags total).
- Secrets tab alongside Accounts (in both the main window and tray popup) for
  single-line development credentials and key–value pairs with **Visible**,
  **Hidden** (Show/Hide with 30-second auto-mask), and **Secret** (copy-only)
  levels, shared tags, search, and tag filtering. Multi-line pastes are rejected
  with a message, and changing away from **Secret** requires entering a new
  value.
- Inline suggestions for existing platforms and emails while typing.
- Duplicate protection per platform (same email, or same username when neither
  account has an email), with an **Open existing** button when blocked.
- Shared platform/email rename prompt (**Yes** = all accounts, **No** = this
  account only, **Cancel** = don't save).
- A **Tags** page in the main window to add, rename and delete tags with account
  counts.
- CSV import (**Settings → General → Import from CSV**) for Apocra's four-column
  format (`platform`, `email`, `username`, `password`) with comma or semicolon
  separators, full-file validation, duplicate preview, single-transaction
  import, and an optional prompt to delete the file afterwards (default **Keep**).
- Two-line account rows with copy icons for email and username (using the same
  clipboard history exclusion and timed clearing as passwords).
- A collapsible filter panel under the search box in the main window with
  multi-select, searchable dropdowns for platform, email and tags.
- Live search on the **Tags** page to filter the tag list.
- An invalid-vault screen at startup for corrupt, unsupported or newer vault
  files, with **Start fresh** (renames the file aside) and **Leave**.
- Passwords are write-only. They can be copied but never shown once saved.
- A main window, and a tray popup for copying a password quickly.
- Changing the master password.
- Automatic locking after inactivity.
- Automatic clearing of the clipboard, with copied passwords kept out of Windows
  clipboard history and cloud sync.
- Settings for the auto-lock delay, the clipboard delay, how long a copied password
  stays decrypted in memory, and what the X button does.
- Light and dark themes, or follow Windows, plus Windows High Contrast support.
- Debug mode (`--debug`, `--log-file`), which shows how data moves through the app
  without logging secrets.
- The `--tray` and `--vault` command-line options.
- Inter (Regular and SemiBold, SIL Open Font License 1.1) is bundled in the exe
  (DEFLATE-compressed), so text looks the same on every machine. Paths and codes
  use Consolas, and the debug terminal uses the system default console font.

### Changed

- Rebranded from Latchkey to Apocra with new app, hollow-shield tray, and shield
  icons. Vaults now use the `apocra/v1/` authentication context; older
  `latchkey`-era vaults are not opened.
- Form polish: required fields show a red `*` with a `* required fields` note,
  the New/Edit account page scrolls vertically at small window sizes, **Hide**
  buttons use filled sage while **Show** stays dark, Ctrl+Backspace deletes the
  previous word in all text fields (including password fields), platform
  suggestions close on selection, and the Secret value field masks its text
  only when the level is **Hidden** or **Secret**.
- Restyled the Windows UI with flat surfaces, a sage accent (`#6CC49B`), a custom
  flat title bar, 56 px bordered account rows, row hover, and `Copy` buttons.
- Replaced the single Settings screen with side navigation (General, Security,
  Appearance), themed native dropdowns, and segmented controls for Theme and X
  button behaviour.
- Replaced the native delete warning dialog with a custom themed confirmation
  modal.

### Fixed

- Changing a single setting or UI preference now preserves all other stored
  values instead of risking resets when another section is not visible.
- Fixed a crash when saving a new or edited secret.
- Reduced page-close flicker and save pauses when returning to the list.
