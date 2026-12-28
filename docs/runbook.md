# Runbook

## Build

```sh
cargo win
# target/x86_64-pc-windows-gnu/release/apocra.exe
```

The result is self-contained. Copy it to the Windows side before running; running
from a `\\wsl$` path is not recommended.

## Run

| Option | Effect |
|---|---|
| `--tray` | Start hidden in the tray (ignored on first run, or if the selected vault can't open) |
| `--vault <path>` | Use one vault file, without profiles |
| `--data-dir <path>` | Keep profiles here (default `%APPDATA%\Apocra`). `--vault` wins if both are given |
| `--debug` | Show a live log in a terminal |
| `--log-file <path>` | Also write the log to a file; implies `--debug` |

For development, use a throwaway vault so your real one is never at risk:

```powershell
.\apocra.exe --vault $env:TEMP\dev-vault.db --debug
```

One process runs per data directory, or per path under `--vault`. Launching again just brings the first forward, so
quit it (tray menu → Quit) before testing a new build or enabling `--debug`.

## Release

See [releasing.md](releasing.md).

## Diagnose

Run with `--debug`. Each line shows time, source, destination and what happened:

```
    4.102      cache → vault      miss for account 9ea1cf55
    4.102         db → vault      SELECT accounts.password of account 9ea1cf55: 59 B [c3a1f09d..7be20c14]
    4.103        app → clipboard  password written, 40 B, excluded from history and cloud sync
```

Closing that terminal or pressing Ctrl+C quits the app. The log holds no
passwords, names or usernames, but it does include the vault path (which often
contains the Windows user name) and data sizes.

### Symptoms

| Symptom | Likely cause and action |
|---|---|
| "This vault file is invalid" screen at startup | File is not a database, corrupt, wrong application id, older schema version (including v1), or missing a table/column. Choose **Start fresh** to rename it aside to `<file>.invalid-YYYYMMDD-HHMMSS` (plus matching `-journal`) and open setup, or **Leave** to quit. |
| "Made by a newer version. Update Apocra." screen at startup | Vault schema version is newer than this build supports. Choose **Leave** and update Apocra. |
| "Could not open the vault at …" at startup | Database or I/O error such as file locked/busy or permissions. |
| "Wrong master password." with the right one | Keyboard layout or Caps Lock; or the salt, KDF costs or wrapped key were altered. These cannot be told apart. Restore a backup. |
| An account shows "(damaged entry)" | Its name or username failed authentication. Edit, retype them and save; a blank password keeps the stored one. |
| "This entry is damaged…" on Copy | The password failed authentication. Edit and enter it again. |
| "The clipboard is in use by another program." | Another program holds it. Retry; clipboard managers are a common cause. |
| First-run setup after going back to 0.1.0 | That version can't see profiles. The vault is in `%APPDATA%\Apocra\profiles\<id>\vault.db`: use the newer version, or open it with `--vault`. |
| "found a vault at … but could not move it into a profile" | An older Apocra or a `--vault` one has it open, it is a link, or a journal can't be settled. Quit the other and start again. Nothing was moved. |
| "Could not open this profile." | Another program has that file, or access is denied. Free it and press Unlock, or pick another profile. The debug log has the kind of error. |
| A profile is called "Unnamed" | Its `name` file is missing, unreadable or too long. Unlock it and rename it. |
| "Unknown option …" at startup | A misspelt option, or a path with spaces and no quotes. Nothing was opened. Fix the shortcut or command. |
| "--data-dir needs a folder path after it." | The option had no value. Nothing was opened. |
| Nothing happens on launch | An instance for this vault is already running, or check the tray overflow area. |
| Apocra doesn't start at sign-in | See `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value `Apocra`, and whether Settings → Apps → Startup has it off. Start the exe once to repair a path that no longer exists on a fixed drive. A path on a share or removable drive, or with `%variables%`, is never repaired: turn the setting off and on. |
| It starts another copy or other data at sign-in | The entry keeps the exe and data folder it was made with. In the copy wanted, turn Start with Windows off and on. |
| It locks by itself on waking | Lock when Windows locks or sleeps is on. Resume counts, in case the suspend was missed. |
| It didn't lock on Win+L | The setting is off for that profile, or the debug log says `session lock notifications: FAILED`. |
| Settings reverted to defaults | The stored settings failed authentication or decoding. |
| Build fails in SQLite's C code | Check mingw-w64 is installed and that `.cargo/config.toml` is being picked up (run from the repository). |
| Debug terminal does not open | A message explains why; the app continues without it. |

## Back up, restore, reset

There is no recovery for a forgotten master password, and no built-in export.
Everything is in the data directory (`%APPDATA%\Apocra` unless `--data-dir`):

| Path | What |
|---|---|
| `last-profile` | The id preselected at start |
| `profiles\<id>\name` | The profile's name, plain text |
| `profiles\<id>\vault.db` | Its vault |
| `removed\<id>-YYYYMMDD-HHMMSS\` | Removed profiles, whole |
| `deleting\` | Deletions still to finish; emptied at the next start |

- **Back up all profiles:** quit Apocra, then copy the whole data directory.
- **Back up one:** quit Apocra, then copy its `profiles\<id>` folder.
- **Restore:** quit Apocra, put the folder back. It opens with the master
  password in use when the copy was made.
- **Restore a removed profile:** quit Apocra, move the folder from `removed\`
  into `profiles\` and rename it to its 16-character id, without the date. Two
  profiles may then share a name; both are listed and open.
- **Move to another PC:** copy the folders; they are not tied to the machine.
- **Restore a set-aside file:** quit Apocra, rename
  `<file>.invalid-YYYYMMDD-HHMMSS` (and any matching `*-journal`) back to
  `vault.db`. After Start fresh it is in the old profile's folder, which is
  listed again once it holds a `vault.db`.
- **Start over:** use Remove profile, or quit and rename the data directory.
- **Uninstall:** turn off Start with Windows first, or delete the `Apocra` value
  under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.

While writing, SQLite may create `vault.db-journal`. Do not delete it: after a
crash it is needed to recover. A leftover `vault.db.creating` comes from an
interrupted first-run setup and is removed by the next attempt.

## Performance reference

The release benchmark table is in the
[project README](../README.md#lightweight-footprint--benchmarks). For a local
Linux comparison, run `cargo run --release --example bench`; numbers depend on
the machine.

## Regenerate icons

```sh
python3 tools/make_icons.py    # needs Pillow; commit crates/win/assets/*.ico
```

## Regenerate demo videos

After building with `cargo win`, `tools/run_demo.sh` records both windows through
`tools/demo.ps1` and encodes both `.mp4` and `.gif`
(`assets/demo/apocra-main.{mp4,gif}` and `assets/demo/apocra-tray.{mp4,gif}`). It
needs Windows PowerShell and `ffmpeg`.
