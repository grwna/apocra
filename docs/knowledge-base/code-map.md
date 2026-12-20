# Code map

## Tree

```
src/
  lib.rs            core crate root and re-exports
  main.rs           binary; declares `mod ui` on Windows, stub elsewhere
  vault.rs          encrypted store and session (+ most tests)
  crypto.rs         Argon2id, XChaCha20-Poly1305
  secret.rs         SecretBuf
  settings.rs       Settings, UiPrefs, ThemeChoice, CloseAction
  error.rs          Error, Result
  observe/          mod.rs (emit, Sink), event.rs, format.rs, writer.rs
  ui/
    mod.rs          module list, run()
    app.rs          App, Surface, Page, window_proc, message loop, timers
    pages.rs        control ids, build, layout, click and change handlers
    list.rs         account list
    kit.rs          Win32 helpers, Theme, Style, Fonts, draw_button
    clipboard.rs    copy_secret, clear_if_ours
    tray.rs         notification icon and menu
    options.rs      command line
    debug_console.rs
tests/
  observe_no_secrets.rs
  e2e/e2e.ps1, run.sh
examples/bench.rs
assets/             app.rc, app.manifest, app.ico, locked.ico
build.rs            embeds assets on Windows
tools/
  check.sh          formatting, lint, test and Windows build checks
  make_icons.py
.githooks/
  pre-commit
  pre-push
.cargo/config.toml  `cargo win`, `cargo win-test`, mingw CFLAGS
.github/workflows/
  ci.yml
  release.yml
```

## Where is…

| Topic | Location |
|---|---|
| Schema creation | `vault.rs` `Vault::create_with_kdf` |
| Opening and validating a file | `vault.rs` `Vault::open` |
| Unlock | `vault.rs` `UnlockRequest::derive`, `finish_unlock`; `app.rs` `begin_unlock`, `on_unlock_done` |
| AAD construction | `vault.rs` `aad`, `wrap_aad`, `field_aad` |
| Account add, edit, delete | `vault.rs`; UI in `pages.rs` `save_account`, `delete_account` |
| Master password change | `vault.rs` `change_master`; `pages.rs` `change_master` |
| Minimum master length | `vault.rs` `MIN_MASTER_CHARS`, `check_master` |
| Plaintext cache | `vault.rs` `with_password`, `purge_cache` |
| KDF defaults and bounds | `crypto.rs` `KdfParams` |
| Setting defaults | `settings.rs` `impl Default for Settings` |
| Setting choices in the UI | `pages.rs` `*_PRESETS` |
| Auto-lock | `settings.rs` `auto_lock_deadline`; `app.rs` `arm_auto_lock`, `on_auto_lock_timer` |
| What counts as activity | `app.rs` `on_loop_message`, `WM_COMMAND` |
| Copy and clipboard | `app.rs` `copy_password`, `clear_clipboard`; `clipboard.rs` |
| Lock and quit | `app.rs` `lock`, `quit`, `shutdown` |
| Search | `list.rs` `refilter` |
| Theme colours and fonts | `kit.rs` `Theme`, `Fonts` |
| Tray behaviour | `tray.rs`; `app.rs` `on_tray_click`, `on_tray_menu`, `position_popup` |
| Single instance | `app.rs` `run`, `instance_tag` |
| Default vault path | `ui/options.rs` |
| Log wording | `observe/format.rs` |
| Checks and CI | `tools/check.sh`, `.githooks/`, `.github/workflows/ci.yml` |

## Dependencies

| Crate | Use |
|---|---|
| `argon2`, `chacha20poly1305` | cryptography |
| `getrandom` | OS randomness |
| `rusqlite` (bundled) | storage |
| `zeroize` | wiping |
| `windows-sys` (Windows) | Win32 |
| `embed-resource` (build) | icons and manifest |
