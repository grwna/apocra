# Architecture

## Overview

One crate, `latchkey`, with two halves:

- **Core** (`src/lib.rs` and `src/*.rs`, `src/observe/`): everything that touches
  secrets or the file. No UI. Builds and tests on any platform.
- **Front end** (`src/ui/`): Win32 windows, clipboard and tray. Compiled only for
  Windows, as part of the binary target (`src/main.rs`).

```
                 ┌───────────────────── src/ui (Windows) ─────────────────────┐
  user ──input──▶│ app ── pages ── list ── kit      tray   clipboard   options │
                 │  │                                        ▲                 │
                 └──┼────────────────────────────────────────┼─────────────────┘
                    │ Vault API            password bytes,   │
                    ▼                      via a callback ───┘
                 ┌───────────────────── core (portable) ──────────────────────┐
                 │ vault ──▶ crypto ──▶ secret (locked, wiped buffers)         │
                 │   │  └──▶ settings                                          │
                 │   ▼                                                         │
                 │ SQLite file (vault.db)                                      │
                 │                                                             │
                 │ observe::emit ──▶ Sink (only if --debug)                    │
                 └─────────────────────────────────────────────────────────────┘
```

Dependencies point one way: the UI uses the core, and the core knows nothing
about the UI. Keep it that way. It is what lets the security-relevant code be
tested on Linux.

## Core modules

| Module | Responsibility |
|---|---|
| `vault` | The encrypted store and unlocked session: schema, key hierarchy, account CRUD, plaintext cache, settings. The only public way to reach data. |
| `crypto` | Argon2id and XChaCha20-Poly1305, KDF parameter bounds, randomness. No knowledge of accounts or files. |
| `secret` | `SecretBuf`: a page-locked (on Windows), wiped buffer that never prints its contents. |
| `settings` | `Settings` (encrypted) and `UiPrefs` (plaintext) with their byte encodings. |
| `error` | One `Error` enum for the crate. `Display` is for users, `kind()` for logs. |
| `observe` | Event vocabulary and `Sink` trait for the debug log, built so secrets cannot be expressed in it. |

## Front end modules

| Module | Responsibility |
|---|---|
| `app` | Process startup, global `App` state, the two windows (`Surface`), window procedure, message loop, timers, lock/unlock/copy. |
| `pages` | What each page contains, its layout, and what its controls do. |
| `list` | The virtualised account list: a small pool of real controls rebound on scroll. |
| `kit` | Safe wrappers over Win32, theme, fonts, DPI scaling, owner-drawn buttons. |
| `clipboard` | Writing a password with history/cloud exclusion markers, and clearing it. |
| `tray` | Notification-area icon and its menu. |
| `options` | Command-line parsing. |
| `debug_console` | Opens the debug terminal and installs the log sink. |

## Runtime model

**State.** `App` is created once, leaked to `&'static`, and stored in a
thread-local reached through `app()`. It owns `Option<Vault>` (`None` until a
vault exists), the theme, and two `Surface`s:

- the **main window**, with every page;
- the **tray popup**, a small topmost window with unlock and the account list.

Both show the same vault. Locking or unlocking moves both together. Each has a
current `Page`; `Surface::goto` destroys the page's controls and builds the next
one, so there is no hidden UI state to get out of date.

**Threads.** The UI is single threaded: one message loop owns all windows and the
vault. Other threads exist only for:

- key derivation during **unlock**, which returns its result by posting a message;
- in debug mode, the log writer and Windows' console control handler.

Vault creation and master password change also run Argon2id, but on the UI thread
with a wait cursor.

**Idle behaviour.** Nothing polls. Auto-lock, cache expiry, clipboard clearing
and the "Copied" label are one-shot or re-armed Windows timers.

**Single instance.** A named mutex derived from the vault path allows one process
per vault. A second launch asks the first to show its window, then exits.

## Data model

One SQLite file holds a `meta` key/value table and an `accounts` table. Account
names, usernames, passwords and security settings are encrypted individually.
Exact schema and encodings: [data-format.md](knowledge-base/data-format.md).

```
master password ──Argon2id(salt)──▶ wrapping key ──unwraps──▶ vault key ──encrypts──▶ each field
```

While unlocked, memory holds the vault key, every account's decrypted name and
username (for listing and search), the settings, and at most one cached password.
Passwords are decrypted only when copied.

## Main flows

Step-by-step versions are in [flows.md](knowledge-base/flows.md).

- **Unlock.** The UI copies the password into a `SecretBuf`, wipes the edit
  control, and sends an `UnlockRequest` (a `Send` copy of the header, without the
  database) to a worker. The worker derives the key; the UI thread calls
  `Vault::finish_unlock`, which decrypts names, usernames and settings.
- **Copy.** `Vault::with_password` passes the plaintext to a callback, which
  writes the clipboard. No owned copy of the password leaves the vault module.
  The app then arms the cache, clipboard and feedback timers.
- **Lock.** Clear the clipboard if it is still ours, drop the unlocked state
  (which wipes it), cancel timers, and rebuild both windows as unlock pages.

## Extension points

| To add | Extend |
|---|---|
| A vault operation | a method on `Vault` |
| A screen | a `Page` variant |
| A setting | `Settings` or `UiPrefs` |
| A log destination | implement `observe::Sink` |
| Another platform's UI | a new front end over the `latchkey` library |

Recipes are in [development.md](development.md).

## What does not exist today

Worth knowing before designing around it:

- No networking of any kind, so no sync, accounts or telemetry.
- No import or export.
- No schema migration: a vault with any other `user_version` is refused.
- Rows carry no timestamps, revision numbers or deletion markers. Deletes are
  real deletes.
- No background service; everything stops when the process exits.
