# Developer guide

## Setup

You need Linux or WSL with:

- Rust (the release build pins 1.100.1; the workspace uses edition 2024)
- the Windows target: `rustup target add x86_64-pc-windows-gnu`
- mingw-w64 (`gcc-mingw-w64-x86-64` on Debian and Ubuntu)

Running the app and the end-to-end test needs Windows. Python with Pillow is only
needed to regenerate icons.

```sh
tools/check.sh fmt   # formatting only
tools/check.sh all   # formatting, both clippy commands, core and app tests and the Windows build
```

`tools/check.sh all` runs `cargo fmt --check`, `cargo clippy --all-targets -- -D
warnings` (default members: core and app), `cargo clippy --workspace --all-targets
--target x86_64-pc-windows-gnu -- -D warnings`, `cargo test --locked` and `cargo
win --locked`, stopping at the first failure. It fails with install instructions if
the Windows target or mingw-w64 is missing.

A known `linker stderr: corrupt .drectve at end of def file` warning appears in
Windows builds; the build still succeeds. See
[linker-warning](apocra-docs/gaps/linker-warning.md).

A native `cargo test` or `cargo clippy` does **not** compile `crates/win/src/ui`.
Always build or lint the Windows target after UI changes.

## Running a development build

Never let a development build near real profiles:

```sh
apocra.exe --data-dir %TEMP%\apocra-dev --debug   # profiles
apocra.exe --vault %TEMP%\dev-vault.db --debug    # one vault, no profiles
```

On Linux, run it under Wine as described in [testing.md](testing.md#on-linux-with-wine).

## Hooks

Enable the tracked git hooks once per clone:

```sh
git config core.hooksPath .githooks
```

`pre-commit` runs `tools/check.sh fmt`; `pre-push` runs `tools/check.sh all`, then
warns if the pushed commits change `src/` or `crates/` without changing anything in
`docs/`. Both check the working tree, not just the commits.
`git commit --no-verify` and `git push --no-verify` skip them, but CI still runs
the checks.

## Conventions

- **Core and shared app stay portable.** No `windows-sys` outside
  `crates/win/src/ui`, except the memory calls in `crates/core/src/secret.rs`
  behind `cfg(windows)`. `crates/app` has no UI toolkit and no OS calls; it
  reaches the OS only through `Platform`.
- **Secrets** go in `SecretBuf` or `Zeroizing`. Read [security.md](security.md)
  first.
- **Errors.** Return `apocra::Result`. `Error::Invalid` messages are shown to
  users as written. Log `error.kind()`, never the `Display` text.
- **`unsafe`** carries a `SAFETY:` comment (`kit.rs` has one for the module).
  Prefer adding a safe wrapper in `kit` to calling Win32 from `pages`.
- **Sizes** in the UI are in 96-DPI units and pass through `scale(v, dpi)`.
- **Comments** explain why, not what. Module headers (`//!`) state the module's
  job.
- **Dependencies** are few, with default features off where possible. Justify new
  ones, especially any that touch secrets.
- **Sent messages.** A new `window_proc` arm that can reach the controller must
  be added to `defer_reentered` in `app.rs`. A child window procedure that does
  must check `App::must_defer`.
- **Dialogs.** Take `Controller::generation` before a dialog or menu and check
  `still_unlocked_since` after it: another profile may have been unlocked.
- **Borrowing.** `App` uses `RefCell`/`Cell`. Release a `ctrl` borrow before
  anything that can re-enter the window procedure (message boxes, `goto`, focus or
  text changes), or it will panic. `Platform` methods must never call back into
  `Controller`.

## Recipes

Each lists every place to touch. Exhaustive `match`es on `Page`, `Event` and
`Style` help the compiler find most, but not all.

### Add a vault operation

1. Add a method to `Vault` in `crates/core/src/vault.rs`. Start with `self.state()?`
   so it fails when locked.
2. Encrypt with `seal_field` or `seal`, with a distinct AAD field name.
3. Write to the database first, then update the in-memory `accounts`. Use a
   transaction if more than one statement must succeed together.
4. Call `wipe_cache` if the cached plaintext could now be wrong.
5. Emit `DbWrite` (and other events as fitting).
6. Add tests in the same file, including the locked case.

### Add an encrypted setting

1. `crates/core/src/settings.rs`: add the field to `Settings` and `Default`, and
   extend `encode`/`decode`.
   - `decode` requires an exact length and format byte. To avoid silently
     resetting users' settings, bump `FORMAT` and keep decoding version 1, filling
     in the default for the new field. Add a test for that.
2. `crates/app/src/presets.rs`: preset list (if shared); `crates/win/src/ui/pages.rs`:
   an `ID_*`, a label and `combo` in the right Settings section, and route it via
   `Controller::update_setting` (never rebuild `Settings` from unmounted controls).
3. `crates/core/src/observe/format.rs`: include it in the `SettingsChanged` line.
4. Act on it, usually in `crates/app/src/controller.rs` (`on_settings_applied`
   re-arms timers).
5. Update the control ids in `tests/e2e/e2e.ps1`.

### Add a UI preference (readable while locked)

Only for things that reveal nothing and are harmless if tampered with.

1. Add to `UiPrefs`. Append a byte in `encode`; make `decode` treat a missing byte
   as the default, so existing 2-byte values still load.
2. Handle it in `Controller::update_ui_pref`, the Settings section controls, and
   `crates/win/src/ui/pages.rs`.
3. Update the `VaultOpened` and `PrefsChanged` log lines.
4. Read it only through `Controller::ui_prefs`, and add it to `all_changed` in
   `crates/app/tests/profiles.rs` (which won't compile until you do): picking a
   profile must not apply it.

### Add a page

1. `crates/app/src/page.rs`: a `Page` variant and its `name`, `ok_button_label`,
   and `back` transition.
2. `crates/win/src/ui/pages.rs`: arms in `build`, `default_focus` and `layout`;
   handle `ID_OK` and `ID_BACK` in `on_click`.
3. Add any new secret field id to `SECRET_FIELDS`.
4. Decide whether the popup can reach it (it currently has unlock and list only).
5. Add an end-to-end section.

### Add a button or control

1. An unused `ID_*` in `crates/win/src/ui/pages.rs`.
2. Create it in `build` with `self.button`, `field`, `dropdown_combo` or `label`.
3. Place it: a `Slot` in `layout`, or `layout_list`.
4. Handle it in `on_click` and add a fixed label to `button_name`.
5. In `crates/win/src/ui/app.rs`, remember that `CBN_SELCHANGE` and
   `LBN_SELCHANGE` share numeric code `1`, so always route strictly by control ID.

### Add a column to accounts, or other schema change

There is no migration mechanism, so this is a design task first.

- A new `meta` key needs no version change if a missing row has a sensible
  default (as `ui_prefs` and `settings` do).
- `Vault::open` requires exactly the definitions in `SCHEMA`, so even adding an
  index or rewording a table is a schema change.
- Changing the `accounts` table needs `SCHEMA_VERSION` raised, migration code in
  `Vault::open` (which currently rejects every other version), a transaction, and
  a test that opens a version 1 vault. Data needing encryption can only be
  migrated after unlock. Older builds will refuse the migrated file.

Agree the design with the owner before writing this kind of change.

### Add a debug event

1. A variant in `crates/core/src/observe/event.rs` using only numbers, enums,
   `&'static str`, `AccountRef` or `Blob`. Never `String` or `Vec<u8>`.
2. Add it to `route`, and wording in `format.rs`.
3. `observe::emit(|| Event::...)` at the call site.

### Add a command-line option

Add it in `crates/app/src/options.rs`, use it in `crates/win/src/ui/app.rs`
(`run`), and add it to the option tables in `README.md`, `manual.md` and
`runbook.md`, and to the list in `options.rs` `not_an_option`. Any other
argument is an error.

### Use a new Win32 API

Add the matching `Win32_*` feature to `windows-sys` in `crates/win/Cargo.toml`.

## Before you finish

- [ ] `tools/check.sh all`
- [ ] Windows-only unit tests, if `crates/win/src/ui` logic changed ([testing.md](testing.md))
- [ ] `tests/e2e/run.sh` on Windows or `bash tests/e2e/run-wine.sh` on Linux, if behaviour changed
- [ ] Docs updated alongside the code, following the repository instructions in
      [AGENTS.md](../AGENTS.md).
