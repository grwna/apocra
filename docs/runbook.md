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
| `--tray` | Start hidden in the tray (ignored if no vault exists yet) |
| `--vault <path>` | Use another vault file (default `%APPDATA%\Apocra\vault.db`) |
| `--debug` | Show a live log in a terminal |
| `--log-file <path>` | Also write the log to a file; implies `--debug` |

For development, use a throwaway vault so your real one is never at risk:

```powershell
.\apocra.exe --vault $env:TEMP\dev-vault.db --debug
```

One process runs per vault path. Launching again just brings the first forward, so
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
| Nothing happens on launch | An instance for this vault is already running, or check the tray overflow area. |
| Settings reverted to defaults | The stored settings failed authentication or decoding. |
| Build fails in SQLite's C code | Check mingw-w64 is installed and that `.cargo/config.toml` is being picked up (run from the repository). |
| Debug terminal does not open | A message explains why; the app continues without it. |

## Back up, restore, reset

The vault is one file. There is no recovery for a forgotten master password, and
no built-in export.

- **Back up:** quit Apocra, then copy `%APPDATA%\Apocra\vault.db`.
- **Restore:** quit Apocra, put the copy back. It opens with the master password
  in use when the copy was made.
- **Move to another PC:** copy the file; it is not tied to the machine.
- **Restore a set-aside file:** quit Apocra, rename `<file>.invalid-YYYYMMDD-HHMMSS`
  (and any matching `*-journal`) back to `vault.db`.
- **Start over:** quit, then rename or delete the file. The next launch shows
  setup.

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
`tools/demo.ps1` and encodes `assets/demo/apocra-main.mp4` and
`assets/demo/apocra-tray.mp4`. It needs Windows PowerShell and `ffmpeg`.
