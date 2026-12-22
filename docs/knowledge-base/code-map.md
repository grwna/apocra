# Code map

## Tree

```
Cargo.toml          workspace, shared package metadata and profiles
crates/
  core/             package `apocra`, portable core
    src/
      lib.rs            core crate root and re-exports
      vault.rs          encrypted store and session (+ most tests)
      crypto.rs         Argon2id, XChaCha20-Poly1305
      secret.rs         SecretBuf
      settings.rs       Settings, UiPrefs, ThemeChoice, CloseAction
      error.rs          Error, DuplicateReason, Result
      import.rs         four-column CSV parser (no external crate)
      query.rs          normalise, suggest, Filter
      observe/          mod.rs (emit, Sink), event.rs, format.rs, writer.rs
    tests/
      observe_no_secrets.rs
    examples/bench.rs
  app/              package `apocra-app`, shared behaviour (no UI/OS)
    src/
      lib.rs            crate root and re-exports
      controller.rs     Controller owning Vault, timers, lock, copy, forms
      platform.rs       Platform trait, Timer, Cleared, timing constants
      page.rs           Page, BackAction, log names, primary labels
      options.rs        Options CLI parser (default path per platform)
      presets.rs        setting presets and ThemeChoice/CloseAction mapping
      filter.rs         search filtering, empty-list text, fixed button labels
      text.rs           shared validation and status/confirmation texts
    tests/
      controller.rs     unit tests using a fake Platform
  win/              package `apocra-win`, binary `apocra`
    src/
      main.rs           binary; declares `mod ui` on Windows, stub elsewhere
      ui/
        mod.rs          module list, run()
        app.rs          App, WinPlatform, Surface, window_proc, message loop
        pages.rs        control ids, build, layout, wiring to Controller
        suggest.rs      Edit-page suggestion listbox overlay
        filter_popup.rs custom multi-select searchable filter dropdown (`ApocraFilterPopup`)
        list.rs         two-line pooled account list and filter state
        kit.rs          Win32 helpers, Theme, Style, Fonts, tag popup menu, draw_button
        clipboard.rs    copy_value, copy_secret, clear_if_ours (returns Cleared)
        tray.rs         notification icon and menu
        options.rs      Windows default vault path -> apocra_app::Options
        inflate.rs      raw DEFLATE decoder for the embedded fonts
        debug_console.rs
    assets/             app.rc, app.manifest, app.ico, tray.ico, locked.ico,
                        shield.ico, shield_hollow.ico,
                        fonts/*.ttf.deflate (from tools/compress_fonts.py)
    build.rs            embeds assets on Windows
tests/e2e/e2e.ps1, run.sh
tools/
  check.sh              formatting, lint, test and Windows build checks
  compress_fonts.py     regenerates crates/win/assets/fonts/*.deflate
  make_icons.py
.githooks/
  pre-commit
  pre-push
.cargo/config.toml      `cargo win`, `cargo win-test`, mingw CFLAGS
.github/workflows/
  ci.yml
  release.yml
```

## Where is…

| Topic | Location |
|---|---|
| Schema creation | `crates/core/src/vault.rs` `Vault::create_with_kdf` |
| Opening and validating a file | `crates/core/src/vault.rs` `Vault::open` |
| Unlock | `crates/core/src/vault.rs` `UnlockRequest::derive`, `finish_unlock`; `crates/app/src/controller.rs` `finish_unlock`, `on_unlocked`; `crates/win/src/ui/app.rs` `begin_unlock`, `on_unlock_done` |
| AAD construction | `crates/core/src/vault.rs` `aad`, `wrap_aad`, `field_aad` |
| Account add, edit, delete | `crates/core/src/vault.rs`; `crates/app/src/controller.rs` `save_account`, `delete_account`; UI in `crates/win/src/ui/pages.rs` |
| CSV import | `crates/core/src/import.rs`, `vault.rs` `plan_import`, `import`; `crates/app/src/controller.rs` `plan_import`, `import_csv`; UI in `crates/win/src/ui/pages.rs` (`Page::Import`) |
| Master password change | `crates/core/src/vault.rs` `change_master`; `crates/app/src/controller.rs` `change_master`; UI in `crates/win/src/ui/pages.rs` |
| Minimum master length | `crates/core/src/vault.rs` `MIN_MASTER_CHARS`, `check_master` |
| Plaintext cache | `crates/core/src/vault.rs` `with_password`, `purge_cache`; timer in `crates/app/src/controller.rs` |
| KDF defaults and bounds | `crates/core/src/crypto.rs` `KdfParams` |
| Setting defaults | `crates/core/src/settings.rs` `impl Default for Settings` |
| Setting choices in the UI | `crates/app/src/presets.rs` `*_PRESETS` |
| Auto-lock | `crates/core/src/settings.rs` `auto_lock_deadline`; `crates/app/src/controller.rs` `arm_auto_lock`, `on_auto_lock_timer` |
| What counts as activity | `crates/win/src/ui/app.rs` `on_loop_message`, `WM_COMMAND` |
| Copy and clipboard | `crates/app/src/controller.rs` `copy_password`, `clear_clipboard`; `crates/win/src/ui/clipboard.rs` |
| Lock and quit | `crates/app/src/controller.rs` `lock`, `shutdown`; `crates/win/src/ui/app.rs` `lock`, `quit`, `shutdown` |
| Search and filters | `crates/core/src/query.rs` `Filter`, `suggest`; `crates/app/src/filter.rs` `filter_accounts_with`; `crates/win/src/ui/list.rs` `refilter`; `crates/win/src/ui/filter_popup.rs` |
| Suggestion overlay | `crates/win/src/ui/suggest.rs` |
| Invalid vault handling | `crates/core/src/vault.rs` `Vault::open`, `set_aside`; `crates/win/src/ui/app.rs`, `pages.rs` |
| Page identity and back nav | `crates/app/src/page.rs` `Page`, `BackAction` |
| Theme colours and fonts | `crates/win/src/ui/kit.rs` `Theme`, `Fonts` |
| Tray behaviour | `crates/win/src/ui/tray.rs`; `crates/win/src/ui/app.rs` `on_tray_click`, `on_tray_menu`, `position_popup` |
| Single instance | `crates/win/src/ui/app.rs` `run`, `instance_tag` |
| Command-line options | `crates/app/src/options.rs`; Windows default path in `crates/win/src/ui/options.rs` |
| Log wording | `crates/core/src/observe/format.rs` |
| Checks and CI | `tools/check.sh`, `.githooks/`, `.github/workflows/ci.yml` |

## Dependencies

| Crate | Use |
|---|---|
| `argon2`, `chacha20poly1305` | cryptography (`crates/core`) |
| `getrandom` | OS randomness (`crates/core`) |
| `rusqlite` (bundled) | storage (`crates/core`) |
| `zeroize` | wiping (`crates/core`, `crates/win`) |
| `windows-sys` (Windows) | Win32: `Win32_System_Memory` in `crates/core/src/secret.rs`; the rest in `crates/win` |
| `embed-resource` (build) | icons and manifest (`crates/win`) |
