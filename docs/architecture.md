# Architecture

## Overview

A Cargo workspace with three crates:

- **Core** (`crates/core`, package `apocra`, `src/lib.rs`, `src/*.rs`,
  `src/observe/`): everything that touches secrets or the file. No UI. Builds and
  tests on any platform.
- **Shared app** (`crates/app`, package `apocra-app`): platform-independent
  behaviour shared by front ends (`Controller`, `Platform` trait, `Page`,
  `Options`, presets, search filtering, validation and status texts), with no
  UI toolkit and no OS calls.
- **Windows front end** (`crates/win`, package `apocra-win`, binary `apocra`,
  `src/main.rs` and `src/ui/`): Win32 windows, clipboard and tray. Compiled only
  for Windows.

```
          ┌─────────────────── crates/win: ui (Windows) ────────────────────┐
  user ──input──▶│ app ── pages ── list ── kit      tray   clipboard   options │
          │  │     WinPlatform (implements Platform)  ▲                 │
          └──┼────────────────────────────────────────┼─────────────────┘
             │ Controller calls                       │ copy_secret /
             ▼                                        │ clear_clipboard
          ┌─────────────── crates/app: apocra-app (portable) ───────────────┐
          │ controller ── page   platform   presets   filter   text options │
          └──────────────────────────────┬──────────────────────────────────┘
                                         │ Vault API
                                         ▼
          ┌─────────────────── crates/core: apocra (portable) ──────────────┐
          │ vault ──▶ crypto ──▶ secret (locked, wiped buffers)             │
          │   │  └──▶ settings                                              │
          │   ▼                                                             │
          │ SQLite file (vault.db)                                          │
          │                                                                 │
          │ observe::emit ──▶ Sink (only if --debug)                        │
          └─────────────────────────────────────────────────────────────────┘
```

Dependencies point one way: `win` → `app` → `core`. The UI uses the core, and the
core knows nothing about the UI. Keep it that way. It is what lets the
security-relevant code be tested on Linux.

## Core modules

| Module | Responsibility |
|---|---|
| `vault` | The encrypted store and unlocked session: schema v2, key hierarchy, account/secret/tag CRUD, duplicate checks, rename scopes, change tracking, `set_aside`, shared plaintext cache, settings. |
| `profiles` | Profile folders under a data directory: list, create, rename, remove aside, staged delete, adoption of a single vault. |
| `query` | Portable `normalise`, `suggest`, and `Filter` (`matches` and `matches_secret`) for search, suggestions and facets. |
| `import` | Four-column CSV parser with no external CSV dependency; parse errors never echo values from the file. |
| `crypto` | Argon2id and XChaCha20-Poly1305, KDF parameter bounds, randomness. No knowledge of accounts or files. |
| `secret` | `SecretBuf`: a page-locked (on Windows), wiped buffer that never prints its contents. |
| `settings` | `Settings` (encrypted) and `UiPrefs` (plaintext) with their byte encodings. |
| `generate` | Portable password generator (`GeneratorOptions`, rejection sampling with `getrandom`). |
| `pending` | Encoding and decoding for an unsaved copied password (`Pending`, `PendingDraft`, `PendingTarget`). |
| `error` | One `Error` enum for the crate. `Display` is for users, `kind()` for logs. |
| `observe` | Event vocabulary and `Sink` trait for the debug log, built so secrets cannot be expressed in it. |

## Shared app modules (`crates/app`)

| Module | Responsibility |
|---|---|
| `controller` | `Controller`: owns `Option<Vault>`, the profile selection (`controller/profiles.rs`) and the unlock generation, unlock state, lock teardown, auto-lock, cache/clipboard/feedback timers, copy, and form actions. |
| `platform` | `Platform` trait (`now_ms`, `set_timer`, `cancel_timer`, `copy_secret`, `clear_clipboard_if_ours`), `Timer`, `Cleared`, timing constants. |
| `page` | `Page` enum, log names, primary button labels, `BackAction` navigation rules, initial page selection. |
| `options` | Command-line flag parsing (`--vault`, `--data-dir`, `--tray`, `--debug`, `--log-file`) into a `Location`; default data directory stays per platform. |
| `startup` | Start-with-Windows registry command building, parsing, and repair decisions. |
| `presets` | Setting combo presets and `ThemeChoice`/`CloseAction` id conversions. |
| `filter` | Case-insensitive account filtering, empty-list text, and fixed button labels for the log. |
| `text` | Shared validation helper and user-facing status/confirmation messages. |

## Front end modules (`crates/win`)

| Module | Responsibility |
|---|---|
| `app` | Process startup, global `App` state (`RefCell<Controller>`), `WinPlatform`, the two windows (`Surface`), window procedure, message loop, timer dispatch. |
| `pages` | What each page contains, its layout, and wiring controls to `Controller`. |
| `profiles` | What the profile picker and pages do, calling the controller. |
| `suggest` | Overlay listbox for Platform and Email suggestions on the Edit page. |
| `filter_popup` | Custom multi-select searchable filter dropdown (`ApocraFilterPopup`) for Platform, Email, and Tags. |
| `generator_popup` | Password generator options overlay (`ApocraGeneratorPopup`) for the Edit page. |
| `list` | The virtualised two-line account/secret list and facet filter state. |
| `os_events` | Windows lock, sleep, and resume notifications. |
| `startup` | HKCU `Run` and `StartupApproved` registry integration. |
| `kit` | Safe wrappers over Win32, theme, fonts, DPI scaling, checkable tag menu, owner-drawn buttons. |
| `clipboard` | Writing a password, secret value, email or username with history/cloud exclusion markers, and clearing it (`Cleared`). |
| `tray` | Notification-area icon and its menu. |
| `options` | Supplies Windows' `%APPDATA%\Apocra` default to `apocra_app::Options`. |
| `inflate` | Raw DEFLATE decoder for embedded fonts. |
| `debug_console` | Opens the debug terminal and installs the log sink. |

## Runtime model

**State.** `App` is created once, leaked to `&'static`, and stored in a
thread-local reached through `app()`. It owns `RefCell<Controller>` (which owns
`Option<Vault>`, `None` until a vault exists), the theme, and two `Surface`s:

- the **main window**, with every page;
- the **tray popup**, a small topmost window with unlock and the account/secret
  list.

Both show the same vault. Locking or unlocking moves both together. Each has a
current `Page`; `Surface::goto` builds the next page in a hidden `ApocraPage`
container, swaps it in, and destroys the previous container. The list container
is kept hidden while visiting unlocked sub-pages so its pooled controls are
reused; it is destroyed on lock, transition to Unlock, Setup or Invalid, theme
change, or DPI change.

**Threads.** The UI is single threaded: one message loop owns all windows and the
vault. Other threads exist only for:

- key derivation during **unlock**, which returns its result by posting a message;
- in debug mode, the log writer and Windows' console control handler.

Vault creation and master password change also run Argon2id, but on the UI thread
with a wait cursor.

**Idle behaviour.** Nothing polls. Auto-lock, cache expiry, clipboard clearing
and the "Copied" label are one-shot or re-armed Windows timers.

**Modes.** Without `--vault` the app is in profiles mode: the data directory
holds any number of profiles and the controller keeps one selected. `App` keeps
a path only in single-vault mode; otherwise the path is the selection's.

**Generation.** A lock (even when already locked), profile switch or shutdown
advances the controller's generation. An unlock result or dialog answer from an
earlier generation is dropped.

**Sent messages.** Some OS calls, notably `EmptyClipboard`, deliver other
threads' sent messages while they wait, possibly while the controller is
borrowed. `App::must_defer` detects this and `defer_reentered` re-posts such
messages. Session end cannot wait, so it stops clipboard writing and clears
directly.

**Single instance.** A named mutex allows one process per data directory, or per
vault path under `--vault`. A second launch asks the first to show its window,
then exits.

## Data model

One SQLite file (schema version 2) holds `meta`, `accounts`, `deleted`,
`secrets`, and `deleted_secrets` tables. Platform, email, username, password,
secret name/key/value (including visibility level), tags, change history, tag
registry, `key_history`, and security settings are encrypted individually. Exact
schema and encodings are documented alongside the storage implementation.

```
master password ──Argon2id(salt)──▶ wrapping key ──unwraps──▶ vault key ──encrypts──▶ each field
```

While unlocked, memory holds the vault key, every account's decrypted platform,
email, username and tag ids, secret names, keys, tags and Visible values, the tag
registry, the settings, and at most one cached copied password or secret value.
Hidden and Secret values are wiped after their level is read; Hidden values are
decrypted on reveal, and any copied password or secret value is decrypted on
demand.

## Main flows

The main startup, unlock, copy and lock flows are described below.

- **Startup.** Parse options, derive the instance tag and take the named mutex.
  In profiles mode, finish interrupted deletions, adopt a root `vault.db`, and
  open the preferred profile; a failure there is shown on the lock screen. Under
  `--vault`, open an existing vault. `UnsupportedFormat` and
  `NewerVersion` route to the invalid-vault page; other errors show a message box
  and exit. Create `App`, register window classes, create both windows and the
  tray icon, show the main window unless `--tray` with a valid vault, and run the
  message loop.
- **Unlock.** The UI copies the password into a `SecretBuf`, wipes the edit
  control, and sends an `UnlockRequest` (a `Send` copy of the header, without the
  database) to a worker. The worker derives the key; the UI thread calls
  `Vault::finish_unlock`, which decrypts names, usernames and settings.
- **Copy.** For passwords and secret values, `Vault::with_password` /
  `Vault::with_secret` passes the plaintext to a callback, which writes the
  clipboard; no owned copy leaves the vault module. Email and username copies
  pass the unlocked metadata directly. The app then arms the clipboard and
  feedback timers, plus the cache timer for passwords and secret values.
- **Lock.** Clear the clipboard if it is still ours, drop the unlocked state
  (which wipes it), cancel timers, and rebuild both windows as unlock pages.

## Extension points

| To add | Extend |
|---|---|
| A vault operation | a method on `Vault` |
| A screen | a `Page` variant |
| A setting | `Settings` or `UiPrefs` |
| A log destination | implement `observe::Sink` |
| Another platform's UI | a new front end over the `apocra` library |

Recipes are in [development.md](development.md).

## What does not exist today

Worth knowing before designing around it:

- No networking of any kind, so no sync, accounts or telemetry.
- No export; import is limited to the four-column CSV format.
- No schema migration: version 1 vaults are set aside via the invalid-vault
  screen instead of migrated; newer versions show a Leave-only screen.
- Schema v2 records per-field random revisions and deletion tombstones, but
  merging between copies and reloading on external changes do not exist yet.
- No background service; everything stops when the process exits.
