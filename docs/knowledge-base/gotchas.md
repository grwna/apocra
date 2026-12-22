# Gotchas

## Build and test

- `cargo test` and native `clippy` skip `crates/win/src/ui` entirely, including its
  tests. `tools/check.sh all` lints and builds the Windows target; CI runs the UI
  tests in its `windows` job.
- Windows builds print `corrupt .drectve at end of def file`; they still succeed.
- `_WIN32_WINNT` is set in `.cargo/config.toml`; building outside the repo's Cargo
  config can break the SQLite compile.
- `change_master` uses full KDF costs even in tests.

## UI

- **`CBN_SELCHANGE` and `LBN_SELCHANGE` share numeric value `1`.** Route
  `WM_COMMAND` notifications strictly by control ID: save Settings only for the
  three settings combo IDs (`ID_AUTOLOCK`, `ID_CACHE`, `ID_CLIPCLEAR`), and
  `LBN_SELCHANGE` for `ID_SUGGEST` (61), `ID_TAGS_LIST` (100), and
  `ID_FILTER_POPUP_LIST` (232).
- `set_aside` must move `<file>-journal` alongside `<file>` or SQLite can
  replay the old journal into a newly created vault.
- Holding `app().ctrl.borrow_mut()` across a message box, `goto`, `SetFocus` or
  `set_text` can re-enter the window procedure and panic the `RefCell`.
- Handle button actions from `WM_APP_CLICK`, not `WM_COMMAND`: the action usually
  destroys the button.
- A modal window (`confirm_delete`) runs its own loop, so timers (including
  auto-lock) still fire. Re-check state afterwards.
- `button_name` and `timer_name` fall back to "unknown", and `Style::of` maps
  numbers back to variants with a default, so the compiler will not flag a missing
  entry in any of the three.
- Every new control must be placed in `layout`, or it stays zero-sized.
- A combo box's height includes its drop-down list.
- `IsWindowVisible` is false for children of a hidden parent; see
  `show_if_changed`.
- Hidden windows keep typed text in their fields until the page is rebuilt.

## Vault

- `seal_field`'s `field` string is both the log label and the AAD.
- `Settings::decode` demands an exact length: extending the record without a new
  format branch silently resets users' settings.
- `delete_account` returns `Ok` for an unknown id; `update_account` returns
  `NotFound`.
- `add_account` writes the row before updating the in-memory list; keep that
  order.
- Accounts are sorted in memory, not by SQL. Re-sort after changing a name.
- Rows with an id that is not 16 bytes are skipped silently.
- The schema version check is exact equality.

## End-to-end test

- Control ids, message numbers, row height (56), static count per row (4), and
  some UI strings and log lines are duplicated in `e2e.ps1`.
- Sections depend on state left by earlier ones.
- PowerShell variables are case insensitive, hence the `$ID_`/`$S_` prefixes.
- Real input to the test's windows postpones auto-lock and fails that section.

## Relevant to future multi-device work

Facts about today's design that any sync feature would have to deal with:

- Copies of a vault share `vault_id` and vault key, so their row ciphertexts are
  interchangeable.
- A master password change rewrites only `salt`, `kdf` and `wrapped_key`; copies
  then open with different passwords while sharing a key.
- Per-field random revisions and deletion tombstones now exist (schema v2,
  including deleted tags in `meta.tags`), but merging and reloading on external
  changes do not.
- Rollback of rows or files is not detected.
- The unlocked account list is loaded once; changes made to the file by someone
  else are not picked up until the next unlock.
- Instances are exclusive per vault *path*, on one machine only.
