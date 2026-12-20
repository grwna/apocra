# Changelog

Changes to Apocra that users can notice. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions are numbered
as described in [docs/releasing.md](docs/releasing.md).

## [Unreleased]

Nothing has been released yet. This is what the first release will contain.

### Added

- An offline password manager for Windows in a single `.exe`, with one vault
  protected by a master password.
- Accounts with a name, an optional username and a password: add, edit, delete and
  search them.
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

### Changed

- Rebranded from Latchkey to Apocra with new app, tray, and shield icons; legacy
  `%APPDATA%\Latchkey\vault.db` vaults continue to open when no new vault exists.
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
