# Latchkey

A lightweight local password manager for Windows. It runs as a normal window or
from the system tray, where clicking the icon opens a small popup listing your
accounts with a Copy button on each.

Passwords are write-only: once saved they can never be viewed in the app, only
copied to the clipboard.

## Build and run

Cross-compile from WSL or Linux (needs the `x86_64-pc-windows-gnu` Rust target and
mingw-w64):

```sh
cargo win
# target/x86_64-pc-windows-gnu/release/latchkey.exe
```

The result is one self-contained `.exe`. Copy it somewhere on the Windows side and
run it; running it from a `\\wsl$` path is not recommended.

| Option | Effect |
|---|---|
| `--tray` | Start hidden in the tray |
| `--vault <path>` | Use a different vault file (default `%APPDATA%\Latchkey\vault.db`) |

Minimise and X both send the window to the tray. Quit from the tray icon's
right-click menu, or from Settings.

## Tests

```sh
cargo test          # the core, on Linux
tests/e2e/run.sh    # builds the exe and drives the real app on Windows, from WSL
```

The end-to-end run takes about four minutes and needs a logged-in desktop. It uses
a throwaway vault and drives the app with window messages, so it doesn't type or
click into anything else. Windows will appear on screen, and it does use the real
clipboard: text on it is saved and restored, but non-text contents such as an image
are lost.

## Design

The code splits into a core with no UI (`src/*.rs`, builds anywhere) and a Win32
front end (`src/ui`).

| Choice | Why |
|---|---|
| **Native Win32** (`windows-sys`) | No GPU context, webview or runtime, so a small binary and no idle CPU. Native password fields also refuse to give their text to other processes. The cost is that the UI is Windows only. |
| **Argon2id** (64 MiB, 3 passes) | Memory-hard, to make guessing a stolen vault expensive. Runs only at unlock. |
| **XChaCha20-Poly1305** | Authenticated and constant time without AES hardware. Its 24-byte nonces can safely be random, so there is no counter to get wrong. |
| **SQLite** (bundled) | Crash-safe writes matter most in a password manager. `secure_delete` zeroes removed data. |

**Keys.** The master password derives a wrapping key, which unwraps a random
256-bit vault key, which encrypts each field. Changing the master password rewrites
one small blob, atomically.

**What's on disk.** Everything sensitive is encrypted: passwords, account names,
usernames and settings. Each ciphertext is bound to its vault, row and field, so it
can't be swapped into another row. A stolen file reveals only how many accounts
exist.

**Copying.** Each press decrypts, unless a press within the configured window
already did. Each press restarts that window, at most one plaintext is cached, and
a timer wipes it on expiry. Passwords are marked to stay out of Windows clipboard
history and cloud sync. The clipboard is emptied after a configurable delay, on lock
and on quit, but only if it still holds what Latchkey put there.

**Auto-lock.** Counts time since you last used Latchkey itself, not the computer, so
it locks even if you are busy in other apps. It is timer-driven, with no polling.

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
