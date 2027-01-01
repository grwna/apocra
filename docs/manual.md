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

## Profiles

The lock screen, in both the window and the tray popup, has a **Profile** list.
It starts on the last profile unlocked. Choosing another clears what was typed
and nothing else: **settings that act before unlocking (theme and X button) stay
those of the profile last unlocked** until another is unlocked. If that profile
is deleted or removed, they go back to the defaults (System, tray). The X on the
invalid-vault screen always quits.

| To | Do this |
|---|---|
| Add | Lock screen → **Add profile**: name, master password, confirmation |
| Switch | **Lock**, then choose another name |
| Rename | **Settings → Profile** → change the name → **Rename** |
| Delete for good | **Settings → Profile → Delete profile** → master password → confirm |
| Start over after forgetting the password | Lock screen → **Remove profile** → type its name. The folder is moved to `removed\`, not erased |

A master password typed but not submitted is cleared when the window or popup
is hidden.

Names are 1–32 characters and unique, ignoring case. They can be seen without
unlocking. Each profile has its own accounts, secrets, tags, settings, theme
and row style.
Profile management is not shown with `--vault`.

To restore a removed profile, quit Apocra, move its folder from `removed\` back
into `profiles\`, and rename it to the 16 characters before the first `-`.

## Lock when Windows locks or sleeps

**Settings → Security**, on by default, for each profile. When Windows locks,
sleeps or wakes, Apocra locks at once and empties the clipboard if it holds
something Apocra copied.

Turned off, an unlocked profile stays unlocked. While Apocra is *locked* the
setting can't be read (it is encrypted), so a Windows lock then always cancels
an unlock in progress and clears a typed master password: type it again.

## Start with Windows

**Settings → General**, off by default. It is one setting for the whole app,
not per profile, and not shown with `--vault`. Apocra then starts hidden in the
tray at sign-in, with the data folder that was in use when you turned it on.

- Windows lists it as "Apocra" under Settings → Apps → Startup. If it is turned
  off there, Apocra shows it off and can only open that page for you: turn it on
  again there.
- If you move the exe, start it once from its new place and the entry follows,
  if the old place was on an internal drive. From a USB or network drive, turn
  the setting off and on instead.
  A second copy doesn't take the entry over while the first still exists: turn
  the setting off and on in the copy you want.
- Windows limits the entry to 260 characters. With longer paths Apocra says so
  and leaves it off.

## Update checker

**Settings → General**, on by default. On each launch, Apocra checks GitHub
Releases in the background for a newer stable version; you can also trigger a
check manually with **Check now**.

- When offline or unreachable, the launch check is silently skipped with no
  error popup.
- When a newer version is available, a banner appears at the top of the main
  window with three choices:
  - **Update:** downloads the new `apocra.exe` and `SHA256SUMS.txt` release
    asset over HTTPS, verifies the SHA-256 checksum, locks the vault, clears the
    clipboard, replaces the running binary, and relaunches.
  - **Skip this version:** hides prompts for that version until a newer one is
    released.
  - **Remind me later:** dismisses the banner until the next launch.
- No vault data, profile names, or secrets are ever sent over the network.

## Popup shortcut

**Settings → General**, off by default. Click **Set shortcut** and press a key
combination to register a global Windows hotkey that toggles the tray popup
from any app, even while Apocra is locked.

- Standard keys require at least one modifier (`Ctrl`, `Alt`, `Shift`, or
  `Win`). Extended function keys (`F13`–`F24`) work with or without modifiers
  (for example `F24` or `Ctrl+Alt+Shift+F24`).
- Press `Esc` (or click elsewhere) to cancel recording, or **Clear** to remove
  the shortcut.
- If another application already uses the chosen shortcut, Apocra leaves your
  previous shortcut active and reports the conflict.
- Stored locally in `hotkey.txt` alongside the data folder (one setting for the
  whole app, not per profile).

## Compact rows

**Settings → Appearance**, off by default, for each profile. Accounts and
secrets take one line each in the window and the tray popup. Compact secrets
show only name and key: **no value, and no Show button**. Copy and search work
as before. To view a Hidden value, turn compact rows off.

## Password generator

On the **Add** or **Edit** account page, **Generate** fills the password field
with a random password and keeps it masked (**Show** reveals it).

- **Options** opens an overlay above the page with **Length** (8–64, default
  20), checkboxes for lowercase, uppercase, digits and symbols
  (``!@#$%^&*()-_=+[]{};:,.?``), and **Avoid look-alikes** (`0 O 1 l I`). At
  least one character set must stay checked. Options are saved per profile.
  Close the overlay with **Esc**, **Options**, or clicking outside.
- **Copy new** seals the password in the vault before writing it to the
  clipboard (with history/cloud exclusions and auto-clear). If sealing fails,
  nothing is copied.
- When editing an existing account, **Copy current password** copies its saved
  password without displaying it in any control.
- Saving a generated password on an existing account asks for confirmation once,
  even if you edited the value afterwards. Cancel keeps the old password.

### Unsaved password recovery

If Apocra locks, quits, or crashes after **Copy new** and before **Save**, the
next unlock opens the **Unsaved password** page in the main window (the tray
popup unlocks to the list as usual). It names the account and never displays the
password.

- On an **existing account**, **Save** asks for confirmation and replaces only
  that account's password.
- On a **new or since-deleted account**, **Save** opens **New account** with
  platform, email and username filled and the password field empty; saving uses
  the sealed password.
- **Copy** puts the pending password back on the clipboard.
- **Discard** asks for confirmation and deletes the pending copy.
- Repeated **Enter** on this page never triggers **Save** or **Discard** unless
  that button has focus.
- Leaving an Edit page with an unsaved copied password (**Cancel**, **Esc**, or
  **Open existing**) asks before discarding it.

## Command-line options

| Option | Effect |
|---|---|
| `--tray` | Start hidden in the system tray |
| `--popup` | Open or toggle the tray popup (also works while Apocra is already running, e.g. for binding to a global shortcut) |
| `--vault <path>` | Use one vault file, without profiles |
| `--data-dir <path>` | Keep profiles in this folder (default `%APPDATA%\Apocra`). `--vault` wins if both are given |
| `--debug` | Open a terminal alongside the app showing what it does |
| `--log-file <path>` | Also save that log to a file (implies `--debug`) |

`--vault`, `--data-dir` and `--log-file` each need a path after a space (not
`=`). Put quotes around a path with spaces. A missing path, an unknown option or
a stray word is an error: Apocra says so and opens nothing, rather than opening
your real data.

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

With profiles, this screen is for the selected profile. **Start fresh** opens the
new-profile form with the old name filled in and moves nothing until **Create
profile**; Cancel changes nothing. **Leave** selects another profile, and quits
only if there is no other. The window's X quits.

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
