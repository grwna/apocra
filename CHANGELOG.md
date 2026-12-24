# Changelog

Changes to Apocra that users can notice. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions are numbered
as described in [docs/releasing.md](docs/releasing.md).

## [Unreleased]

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
