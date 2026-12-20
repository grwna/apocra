# Apocra

![Apocra banner](assets/branding/banner.jpeg)

One quiet, zero-bloat vault for all your local passwords. It runs as a normal
window or from the system tray, where clicking the icon opens a small popup
listing your accounts with a "Copy" button on each, which copies that password.

Accounts have a platform, an optional email, an optional username, a password
and optional tags. The app suggests existing platforms and emails as you type,
blocks duplicate emails on the same platform (or duplicate usernames when neither
account has an email), lets you filter the main list by platform, email and tags,
and lets you copy email and username directly from each row with the same
clipboard-clearing rules as passwords.

A **Secrets** tab beside **Accounts** (in both the main window and the tray
popup) stores single-line development credentials and key–value pairs with three
visibility levels: **Visible** (shown in the list), **Hidden** (masked until you
press **Show** in the main window, automatically re-masked after 30 seconds or on
scroll/hide/lock), and **Secret** (copy-only, default). Changing away from
**Secret** requires typing a new value. Multi-line pastes are rejected with a
message. Tags are shared between accounts and secrets.

Passwords are write-only: once saved they can never be viewed in the app, only
copied to the clipboard.

If the vault file at startup is invalid, from an older schema version, or from a
newer version, Apocra shows an invalid-vault screen instead of exiting. Invalid
files can be set aside (`<file>.invalid-YYYYMMDD-HHMMSS`) with **Start fresh** so
you can begin a new vault without deleting the old file.

## Importing from CSV

Open **Settings → General → Import from CSV** (main window, unlocked) to add
many accounts at once from a UTF-8 CSV file (with or without a byte order mark,
up to 1 MiB and 5000 rows):

```csv
platform,email,username,password
GitHub,a@x.com,alice,correct-horse
Bank,,alice01,"has,comma and ""quotes"""
```

- The header line must contain the four columns `platform`, `email`, `username`
  and `password` in any order, ignoring case. Comma (`,`) or semicolon (`;`)
  separators are accepted.
- Quote values containing the separator, `"`, or a line break, and double any
  quote inside them. Blank lines are ignored.
- `platform` and `password` are required; `email` and `username` may be empty.
  Passwords keep leading and trailing spaces exactly as written.
- Existing accounts are never overwritten: duplicates (using the same rule as
  manual entry, without comparing passwords) are skipped. Re-importing the same
  file after adding rows imports only the new accounts.
- If any row is invalid, nothing is imported.

> **Warning:** CSV files store passwords in plain text on disk, and Apocra
> cannot protect them there. Delete the file after importing if you no longer
> need it (standard deletion does not securely erase disk blocks, and synced
> folders such as OneDrive or Dropbox may retain copies). Spreadsheet apps can
> also alter values silently (for example, stripping leading zeros from
> passwords or changing separators/encoding), so editing CSV files in a plain
> text editor is safer.

## Build and run

Cross-compile from WSL or Linux (needs the `x86_64-pc-windows-gnu` Rust target and
mingw-w64):

```sh
cargo win
# target/x86_64-pc-windows-gnu/release/apocra.exe
```

The result is one self-contained `.exe`. Copy it somewhere on the Windows side and
run it; running it from a `\\wsl$` path is not recommended.

| Option | Effect |
|---|---|
| `--tray` | Start hidden in the tray |
| `--vault <path>` | Use a different vault file (default `%APPDATA%\Apocra\vault.db`; falls back to legacy `%APPDATA%\Latchkey\vault.db` if only that exists) |
| `--debug` | Open a terminal alongside the app showing what it does (see below) |
| `--log-file <path>` | Also save that log to a file. Implies `--debug` |

Minimise goes to the taskbar. X sends the window to the tray or closes the app,
whichever you choose in Settings (the tray by default). You can also quit from the
tray icon's right-click menu, or from Settings.

## Releases

Pushing a tag builds the Windows exe and publishes a GitHub release with the binary,
`SHA256SUMS` and `SHA512SUMS` (`.github/workflows/release.yml`):

```sh
git tag v0.1.0 && git push origin v0.1.0
```

A tag with a hyphen, such as `v0.2.0-rc1`, becomes a pre-release. The tests must pass
first. Set the same version under `[workspace.package]` in the root `Cargo.toml`
before tagging, or the run warns about it.

## Tests

```sh
cargo test          # the core and app crates, on Linux
tests/e2e/run.sh    # builds the exe and drives the real app on Windows, from WSL
```

The end-to-end run takes about four minutes and needs a logged-in desktop. It uses
a throwaway vault and drives the app with window messages, so it doesn't type or
click into anything else. Windows will appear on screen, and it does use the real
clipboard: text on it is saved and restored, but non-text contents such as an image
are lost.

## Design

The code is a workspace split into a portable core with no UI (`crates/core`,
package `apocra`), a shared app crate (`crates/app`, package `apocra-app`), and a
Win32 front end (`crates/win`, package `apocra-win`, binary `apocra`).

| Choice | Why |
|---|---|
| **Native Win32** (`windows-sys`) | No GPU context, webview or runtime, so a small binary and no idle CPU. Native password fields also refuse to give their text to other processes. The cost is that the UI is Windows only. |
| **Argon2id** (64 MiB, 3 passes) | Memory-hard, to make guessing a stolen vault expensive. Runs only at unlock. |
| **XChaCha20-Poly1305** | Authenticated and constant time without AES hardware. Its 24-byte nonces can safely be random, so there is no counter to get wrong. |
| **SQLite** (bundled) | Crash-safe writes matter most in a password manager. `secure_delete` zeroes removed data. |

**Keys.** The master password derives a wrapping key, which unwraps a random
256-bit vault key, which encrypts each field. Changing the master password rewrites
one small blob, atomically.

**What's on disk.** Everything sensitive is encrypted: passwords, platforms,
emails, usernames, tags, change history and the security settings. Each ciphertext
is bound to its vault, row and field, so it can't be swapped into another row. A
stolen file reveals how many accounts and deleted accounts exist, field lengths,
total tag-registry size, plus the theme and X button choices. Those two are
deliberately unencrypted, because they have to apply before the vault is unlocked.

**Copying.** Each press decrypts a password, unless a press within the configured
window already did. Each press restarts that window, at most one plaintext is
cached, and a timer wipes it on expiry. Email and username copy icons bypass the
password cache. Passwords, emails and usernames are marked to stay out of Windows
clipboard history and cloud sync. The clipboard is emptied after a configurable
delay, on lock and on quit, but only if it still holds what Apocra put there.

**Auto-lock.** Counts time since you last used Apocra itself, not the computer, so
it locks even if you are busy in other apps. It is timer-driven, with no polling.

## Debug mode

`apocra.exe --debug` opens a terminal next to the app that shows, live, how data
moves between its parts:

```
  time (s)      from   to         what
    4.102       user → app        pressed Copy for account 9ea1cf55 (tray popup)
    4.102      cache → vault      miss for account 9ea1cf55
    4.102         db → vault      SELECT accounts.password of account 9ea1cf55: 59 B [c3a1f09d..7be20c14]
    4.102     crypto → vault      decrypted password of account 9ea1cf55 from 59 B [c3a1f09d..7be20c14] in 31.0µs
    4.103        app → clipboard  password written, 40 B, excluded from history and cloud sync
    4.103      vault → cache      holding password of account 9ea1cf55 for 5.0s
```

Closing the terminal or pressing Ctrl+C in it quits the app cleanly. If Apocra is
already running, it has to be quit first for `--debug` to take effect.

**Secrets can't reach the log.** Events only have fields that can't hold a secret:
numbers, enums, labels fixed at compile time, the first bytes of an account's random
id, and summaries of bytes already stored in the file. Account names and usernames
are left out as well. The log does show password *lengths*, as the vault file already
does.

**How it's structured.** `crates/core/src/observe` defines the events and a `Sink` trait.

- App code only calls `observe::emit(|| Event::...)`, and has no idea whether anything
  is listening. With no sink installed the closure never runs.
- `crates/win/src/ui/debug_console.rs` opens the terminal and installs a sink at startup. It is the
  only code that knows the terminal exists, and it touches nothing else in the app.
- Writing happens on a background thread, because selecting text in a console pauses
  whatever writes to it, which must not freeze the UI or delay auto-lock.

To send events somewhere else, implement `Sink` and install it; no app code changes.

## Limits

No local password manager fully defends against these:

- **Malware on the unlocked machine.** While unlocked, the vault key is in memory,
  and anything running as you can read process memory, log keys or watch the
  clipboard.
- **What's on the clipboard.** Any program can read it until it's cleared. Windows
  doesn't wipe the freed clipboard memory.
- **Memory wiping is best effort.** Keys and plaintext live in locked, wiped buffers.
  Text in native edit controls, and account names passed to the UI, can't be
  guaranteed wiped.
- **Rollback.** Someone with write access to the file can restore an older copy of it
  or of a row, or delete rows. Tampering with a ciphertext is detected; reverting to
  an older valid one is not.
- **No recovery.** A forgotten master password can't be reset, so back up
  `vault.db`.
