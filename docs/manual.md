# User manual

Detailed usage notes for Apocra. For an overview and quick start, see the
[project README](../README.md).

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
- Before importing, Apocra shows how many accounts will be added and skipped, and
  lists skipped rows by platform and email or username.
- If any row is invalid, nothing is imported.
- After a successful import, Apocra offers to delete the source file (default
  **Keep**).

> **Warning:** CSV files store passwords in plain text on disk, and Apocra
> cannot protect them there. Delete the file after importing if you no longer
> need it (standard deletion does not securely erase disk blocks, and synced
> folders such as OneDrive or Dropbox may retain copies). Spreadsheet apps can
> also alter values silently (for example, stripping leading zeros from
> passwords or changing separators/encoding), so editing CSV files in a plain
> text editor is safer.

## Command-line options

| Option | Effect |
|---|---|
| `--tray` | Start hidden in the system tray |
| `--vault <path>` | Use a different vault file (default `%APPDATA%\Apocra\vault.db`) |
| `--debug` | Open a terminal alongside the app showing what it does |
| `--log-file <path>` | Also save that log to a file (implies `--debug`) |

Minimise sends the window to the taskbar. Closing with **X** sends it to the
tray or quits, whichever you choose in **Settings → General** (tray by default).
You can also quit from the tray icon's right-click menu or from Settings.

## Invalid-vault handling

If the vault file at startup is corrupt, from an older schema version, or
otherwise invalid, Apocra shows an invalid-vault screen instead of exiting or
overwriting data. **Start fresh** renames the file (and its journal, if present)
aside as `<file>.invalid-YYYYMMDD-HHMMSS` so you can create a new vault without
deleting the old data, or **Leave** quits.

If the vault was made by a newer version, the screen says "Made by a newer
version. Update Apocra." and offers only **Leave**. Update Apocra instead of
starting fresh.

## Debug mode

`apocra.exe --debug` opens a terminal next to the app showing live events as
data moves between components:

```text
  time (s)      from   to         what
    4.102       user → app        pressed Copy for account 9ea1cf55 (tray popup)
    4.102      cache → vault      miss for account 9ea1cf55
    4.102         db → vault      SELECT accounts.password of account 9ea1cf55: 59 B [c3a1f09d..7be20c14]
    4.102     crypto → vault      decrypted password of account 9ea1cf55 from 59 B [c3a1f09d..7be20c14] in 31.0µs
    4.103        app → clipboard  password written, 40 B, excluded from history and cloud sync
    4.103      vault → cache      holding password of account 9ea1cf55 for 5.0s
```

Closing the terminal or pressing Ctrl+C in it quits the app cleanly. If Apocra is
already running, quit it first for `--debug` to take effect.

Secrets cannot reach the log: events only carry numbers, enums, compile-time
labels, the first bytes of a random id, and summaries of bytes already stored in
the file. Account names and usernames are omitted too; password *lengths* are
logged, matching what the vault file already reveals. The log does include the
vault path at startup (which may contain the Windows username), because it is
needed to diagnose which file the app opened.

For architecture details on `observe::Sink`, see
[architecture.md](architecture.md).
