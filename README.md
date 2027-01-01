<div align="center">

<img src="assets/branding/banner-lean.jpg" alt="Apocra" width="460" />

<p><em>A portable offline password manager for Windows — single <code>.exe</code>, no installer, no webview. Vault data never leaves your machine.</em></p>

<p>
  <a href="https://github.com/grwna/apocra/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/grwna/apocra/ci.yml?branch=main&style=flat-square&label=build" alt="Build" /></a>
  <a href="https://github.com/grwna/apocra/releases/latest"><img src="https://img.shields.io/github/v/release/grwna/apocra?style=flat-square&label=release&color=79c0ff" alt="Release" /></a>
  <a href="https://github.com/grwna/apocra/releases"><img src="https://img.shields.io/github/downloads/grwna/apocra/total?style=flat-square&label=downloads&color=8957e5" alt="Downloads" /></a>
  <br />
  <img src="https://img.shields.io/badge/platform-Windows%20x64-0078D4?style=flat-square" alt="Platform" />
  <img src="https://img.shields.io/badge/written%20in-Rust-dea584?style=flat-square" alt="Written in Rust" />
  <a href="LICENSE"><img src="https://img.shields.io/github/license/grwna/apocra?style=flat-square&label=license&color=e87b35" alt="License" /></a>
  <br />
  <img src="https://img.shields.io/github/languages/code-size/grwna/apocra?style=flat-square&label=code%20size&color=d4a72c" alt="Code size" />
  <a href="https://github.com/grwna/apocra/graphs/commit-activity"><img src="https://img.shields.io/github/commit-activity/m/grwna/apocra?style=flat-square&label=commit%20activity&color=007ec6" alt="Commit activity" /></a>
  <a href="https://github.com/grwna/apocra/commits/main"><img src="https://img.shields.io/github/last-commit/grwna/apocra/main?style=flat-square&label=last%20commit&color=fe7d37" alt="Last commit" /></a>
</p>

</div>

## Demo

### Main window

![Apocra main window demo](assets/demo/apocra-main.gif)

### Tray popup

![Apocra tray popup demo](assets/demo/apocra-tray.gif)

## Features

- Store accounts with a platform, optional email, optional username, write-only
  password (copyable, never shown after saving), and optional tags. Inline
  suggestions and duplicate protection per platform help keep entries clean.
- Give each person sharing a Windows login a **profile**: their own vault,
  master password, settings and theme, picked by name on the lock screen.
- Keep single-line development credentials and key–value pairs in the **Secrets**
  tab (available in both the main window and tray popup). Each secret uses one
  of three visibility levels: **Visible**, **Hidden** (30-second auto-mask), or
  **Secret** (copy-only).
- Copy passwords, secret values, emails, and usernames directly from the main
  window or the system tray popup. Everything copied is excluded from Windows
  clipboard history and cloud sync, and cleared automatically after a delay.
- Activity-based auto-lock, automatic lock when Windows locks or sleeps, and
  configurable plaintext cache expiry.
- Generate random passwords on the Edit page with **Generate** and **Options**
  (length 8–64, character sets, avoid look-alikes, remembered per profile).
  **Copy new** seals an unsaved password before copying so it survives lock,
  quit or crash via the **Unsaved password** page; **Copy current password**
  copies an existing account's saved password without displaying it.

## Quick start

1. Download `apocra-v0.2.3-windows-x86_64.exe` and `SHA256SUMS.txt` from
   [GitHub Releases](../../releases).
2. Verify the download in PowerShell by comparing the printed hash to the value
   in `SHA256SUMS.txt`:
   ```powershell
   (Get-FileHash .\apocra-v0.2.3-windows-x86_64.exe -Algorithm SHA256).Hash.ToLower()
   Get-Content .\SHA256SUMS.txt
   ```
3. Run the executable directly; no installation is needed. *(The binary is
   currently unsigned, so Windows SmartScreen may warn on first launch.)*

Profiles are stored under `%APPDATA%\Apocra` by default, each vault at
`profiles\<id>\vault.db`.

## Profiles

Several people sharing one Windows login can each keep a private vault. Pick a
name on the lock screen and type that profile's master password. **Add profile**
is on the lock screen; **Settings → Profile** renames or permanently deletes the
open one.

**Profiles give privacy from casual access only.** They do not protect against
someone who copies, deletes or tampers with files, or installs a keylogger, on
the shared login. Profile names, and how many there are, are visible without a
password, and anyone at the lock screen can remove any profile.

Upgrading from 0.1.0 turns the existing vault into a profile named "Default".
Quit the old version first. 0.1.0 cannot see profiles and shows first-run setup.

## Forgotten master password

- A forgotten master password **cannot be recovered or reset** by anyone. There
  is no recovery key.
- **Remove profile** on the lock screen does not recover anything. It moves the
  profile aside so you can start again with an empty one.
- The moved folder is in `removed\` under the data directory. If the password is
  remembered later, moving the folder back into `profiles\` and renaming it to
  just its id (dropping the date at the end) restores it.
- **Delete** from a profile's own Settings is permanent.

## Lightweight footprint & benchmarks

Apocra is built directly on native Win32 (`windows-sys`) with zero idle polling:

| Metric | Result |
|---|---|
| Release binary size | **3.2 MB** (single self-contained `.exe`, stripped, fat LTO) |
| Idle memory (Windows, empty vault) | **3.2 MB** private / **20.4 MB** working set |
| Idle CPU (Windows) | **0%** (0 ms over 3 s; event- and timer-driven) |
| Create vault (Argon2id 64 MiB, 3 passes) | **210 ms** |
| Unlock vault (1,000 accounts) | **218 ms** |
| Add one account (avg, encrypted + SQLite fsync) | **25.8 ms** |
| Decrypt & read row (avg / worst) | **18.6 µs** / 193 µs |
| Plaintext cache hit (avg) | **3 ns** |

*Measured on Windows (Intel Core i7-12700H, SAMSUNG MZVL21T0HCLR-00BL2 NVMe
SSD).*

## Importing from CSV

Open **Settings → General → Import from CSV** (UTF-8, up to 1 MiB / 5,000 rows,
`,` or `;` separator):

```csv
platform,email,username,password
GitHub,a@x.com,alice,correct-horse
Bank,,alice01,"has,comma and ""quotes"""
```

> **Warning:** CSV files store passwords in plain text on disk. Delete the file
> after importing (synced folders such as OneDrive or Dropbox may retain
> copies), and prefer a plain text editor over spreadsheet apps.

See [docs/manual.md](docs/manual.md#importing-from-csv) for full formatting and
duplicate-handling rules.

## Build and run

Cross-compile from WSL or Linux (requires the `x86_64-pc-windows-gnu` Rust
target and `mingw-w64`):

```sh
cargo win
# target/x86_64-pc-windows-gnu/release/apocra.exe
```

Copy the resulting `.exe` to the Windows side before running. Common options:

| Option | Effect |
|---|---|
| `--tray` | Start hidden in the system tray |
| `--popup` | Open or toggle the tray popup (also works while Apocra is already running) |
| `--vault <path>` | Use one vault file, without profiles |
| `--data-dir <path>` | Keep profiles in another folder (`--vault` wins if both are given) |
| `--debug` | Open a live event terminal alongside the app |
| `--log-file <path>` | Save debug events to a file (implies `--debug`) |

For full usage notes, invalid-vault handling, and debug mode details, see
[docs/manual.md](docs/manual.md). For contributor workflows, see
[docs/development.md](docs/development.md), [docs/testing.md](docs/testing.md),
and [docs/releasing.md](docs/releasing.md).

## Debug mode

`apocra.exe --debug` opens a live terminal tracing how data moves through the
app without ever logging secrets or account names:

```text
  time (s)      from   to         what
    4.102       user → app        pressed Copy for account 9ea1cf55 (tray popup)
    4.102      cache → vault      miss for account 9ea1cf55
    4.102         db → vault      SELECT accounts.password of account 9ea1cf55: 59 B [c3a1f09d..7be20c14]
    4.102     crypto → vault      decrypted password of account 9ea1cf55 from 59 B [c3a1f09d..7be20c14] in 31.0µs
    4.103        app → clipboard  password written, 40 B, excluded from history and cloud sync
```

See [docs/manual.md](docs/manual.md#debug-mode) for details.

## Design

| Choice | Why |
|---|---|
| **Native Win32** (`windows-sys`) | Small binary, no GPU context or webview, no idle CPU, and native password fields refuse cross-process reads. |
| **Argon2id** (64 MiB, 3 passes) | Memory-hard key derivation; runs only at unlock. |
| **XChaCha20-Poly1305** | Authenticated, constant-time encryption with safe random 24-byte nonces. |
| **SQLite** (bundled) | Crash-safe atomic writes; `secure_delete` zeroes removed data. |

The master password derives a wrapping key that unwraps a random 256-bit vault
key used to encrypt each field, so changing the master password rewrites one
small blob atomically.

Accounts (passwords, platforms, emails, usernames), secrets (names, keys,
values), tags, change history, and security settings are encrypted and bound to
their vault, row, and field with AAD. Without the password, the file still
exposes entry and deleted-account counts, ciphertext lengths, total tag-registry
size, random IDs, KDF costs and salt, and the theme, close-button and
compact-row preferences. Beside the vaults, profile names and their number are visible.

Copied passwords, secret values, emails, and usernames are marked to stay out of
Windows clipboard history and cloud sync, and cleared on a timer, lock, or quit
(only if Apocra still owns the clipboard). Auto-lock counts inactivity in Apocra
itself. For the full threat model and memory-wiping table, see
[docs/security.md](docs/security.md).

## Limits

No local password manager fully defends against these:

- Malware running as your user while unlocked can read process memory, log
  keys, or watch the clipboard.
- Any program can read the clipboard until it is cleared, and Windows does not
  wipe freed clipboard memory.
- Memory wiping is best effort: keys and plaintext live in locked, wiped
  buffers, but native edit controls and UI strings cannot be guaranteed wiped.
- Tampering with ciphertexts is detected, but someone with write access can
  still roll back the vault file or a row to an older valid copy.
- A forgotten master password cannot be reset or recovered. Back up the whole
  data folder.
- Profiles on a shared login do not protect against that login's other users
  copying, deleting or tampering with files. Permanent deletion does not
  guarantee erasure from the disk.

## License

Apocra is licensed under the [GNU General Public License v3.0](LICENSE).

Bundled **Inter** fonts (Regular and SemiBold) are licensed under the
[SIL Open Font License 1.1](assets/fonts/OFL.txt).
