# Runbook

## Build

```sh
cargo win
# target/x86_64-pc-windows-gnu/release/latchkey.exe
```

The result is self-contained. Copy it to the Windows side before running; running
from a `\\wsl$` path is not recommended.

## Run

| Option | Effect |
|---|---|
| `--tray` | Start hidden in the tray (ignored if no vault exists yet) |
| `--vault <path>` | Use another vault file (default `%APPDATA%\Latchkey\vault.db`) |
| `--debug` | Show a live log in a terminal |
| `--log-file <path>` | Also write the log to a file; implies `--debug` |

For development, use a throwaway vault so your real one is never at risk:

```powershell
.\latchkey.exe --vault $env:TEMP\dev-vault.db --debug
```

One process runs per vault path. Launching again just brings the first forward, so
quit it (tray menu → Quit) before testing a new build or enabling `--debug`.

## Release

1. Set `version` in `Cargo.toml`. `assets/app.manifest` also carries a version
   that is updated by hand.
2. Run the checks in [development.md](development.md#before-you-finish) and the
   end-to-end test. CI runs only `cargo test`.
3. Tag and push:

   ```sh
   git tag v0.1.0 && git push origin v0.1.0
   ```

The workflow tests, builds, and publishes `latchkey-<tag>-windows-x86_64.exe` with
`SHA256SUMS` and `SHA512SUMS`. A tag containing `-` becomes a pre-release. A
version that differs from `Cargo.toml` only warns. An existing release is never
overwritten: publish a new tag instead.

The toolchain is pinned by `RUST_VERSION` in `release.yml`; keep it in step with
what you develop on.

Verify a download:

```powershell
(Get-FileHash .\latchkey-v0.1.0-windows-x86_64.exe -Algorithm SHA256).Hash.ToLower()
```

The binary is unsigned, so SmartScreen may warn.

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
| "Could not open the vault at …" at startup | Read the message below it. "not a supported vault": not a Latchkey file, damaged header, or a different schema version. Otherwise a database or file error such as a lock or permissions. |
| "Wrong master password." with the right one | Keyboard layout or Caps Lock; or the salt, KDF costs or wrapped key were altered. These cannot be told apart. Restore a backup. |
| An account shows "(damaged entry)" | Its name or username failed authentication. Edit, retype them and save; a blank password keeps the stored one. |
| "This entry is damaged…" on Get PW | The password failed authentication. Edit and enter it again. |
| "The clipboard is in use by another program." | Another program holds it. Retry; clipboard managers are a common cause. |
| Nothing happens on launch | An instance for this vault is already running, or check the tray overflow area. |
| Settings reverted to defaults | The stored settings failed authentication or decoding. |
| Build fails in SQLite's C code | Check mingw-w64 is installed and that `.cargo/config.toml` is being picked up (run from the repository). |
| Debug terminal does not open | A message explains why; the app continues without it. |

## Back up, restore, reset

The vault is one file. There is no recovery for a forgotten master password, and
no built-in export.

- **Back up:** quit Latchkey, then copy `%APPDATA%\Latchkey\vault.db`.
- **Restore:** quit Latchkey, put the copy back. It opens with the master password
  in use when the copy was made.
- **Move to another PC:** copy the file; it is not tied to the machine.
- **Start over:** quit, then rename or delete the file. The next launch shows
  setup.

While writing, SQLite may create `vault.db-journal`. Do not delete it: after a
crash it is needed to recover. A leftover `vault.db.creating` comes from an
interrupted first-run setup and is removed by the next attempt.

## Performance reference

From `cargo run --release --example bench` on a development machine (Linux build;
your numbers will differ):

| Operation | Time |
|---|---|
| Create vault | ~220 ms |
| Unlock with 1000 accounts | ~225 ms |
| Add one account | ~23 ms |
| Read and decrypt one password | ~14 µs |

## Regenerate icons

```sh
python3 tools/make_icons.py    # needs Pillow; commit assets/*.ico
```
