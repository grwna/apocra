# Design decisions

Why things are the way they are, and what changing each would cost. These are
taken from the README and from comments in the code. Add an entry when you make a
decision a future reader might question.

## Platform and stack

### Native Win32 through `windows-sys`
No GPU context, webview or runtime: a single small executable (about 3.2 MB) and
no idle CPU. Native password fields also refuse to give their text to other
processes. **Cost:** Windows-only UI, `unsafe` FFI, and hand-written layout, theme
and DPI handling.

### Portable core and shared app logic, separate front end
Everything that touches secrets builds and tests on Linux without a Windows
machine. Platform-independent UI behaviour (`Controller`, timers, clipboard
orchestration, navigation, filtering, presets, CLI parsing) lives in
`crates/app` behind a narrow `Platform` trait so future front ends can reuse it
and it can be tested with a fake clock and clipboard. **Cost:** the boundary
must be respected; UI toolkit concerns stay out of `core` and `app`, and
`Platform` methods must never call back into `Controller`.

### SQLite, bundled
Crash-safe writes matter most in a password manager. `synchronous = FULL` for
durability, `secure_delete` to zero removed data, `temp_store = MEMORY` to keep
temporaries off disk. **Cost:** compiles C, so cross-compiling needs mingw-w64.

### Cross-compiled from WSL/Linux
Development happens in WSL; `cargo win` produces the `.exe`. `.cargo/config.toml`
sets `_WIN32_WINNT` because mingw defaults hide APIs SQLite uses.

### `panic = "abort"`, fat LTO, stripped
A small release binary. **Cost:** no unwinding, so destructors (including wiping)
do not run on a panic; the process memory is released by the OS instead.

## Cryptography and storage

### Argon2id, 64 MiB, 3 passes, 1 lane
Memory-hard, and under a second at unlock. More lanes would not help because the
build uses no extra threads for it. Costs are stored per vault so they can be
raised later; `change_master` applies the current defaults.

### XChaCha20-Poly1305
Authenticated, constant time without AES hardware, and nonces can safely be
random, so there is no counter to persist or get wrong.

### Key wrapping
Master password changes are one small atomic transaction. **Cost:** the vault key
never rotates.

### Per-field encryption rather than encrypting the whole file
A password is decrypted only when asked for, one damaged row does not take the
others with it, and writes are small transactions. **Cost:** account count and
field lengths are visible.

### AAD binds vault, row and field
An attacker with write access cannot move one account's password under another
account's name.

### Vault created under a temporary name, then renamed
A crash during first-run setup cannot leave a half-made file that blocks setup.

## Behaviour

### Account passwords are write-only
Saved account passwords can be copied, never viewed; the Show button reveals only
what is being typed. This limits what shoulder surfing or a moment of unattended
access gets. Secret values have their own visibility levels, described below.

### Secrets use three levels sealed with the value
Development credentials use `SecretEntry` with `Visible`, `Hidden`, or `Secret`
(default) levels. The level byte is sealed inside `secret.value` so editing the
database file cannot downgrade a `Secret` into a `Visible` entry, and the core
refuses changing away from `Secret` without supplying a new value. Single-line
only, rejecting multi-line pastes rather than silently truncating them.

### Decrypt on demand, cache one plaintext briefly
Repeated presses are common when pasting fails, so a short debounce window reuses
the plaintext. Each press restarts it; a different account or secret replaces and
wipes it. Setting it to 0 decrypts every time.

### Auto-lock measures use of Apocra, not of the computer
It locks even while you are busy elsewhere. Focus changes deliberately do not
count, so switching apps cannot postpone it.

### Clipboard cleared only if still ours
Clipboard ownership says exactly whether the contents are something Apocra wrote,
so something the user copied afterwards is never erased. If another program holds
the clipboard, clearing is retried rather than abandoned.

### Settings encrypted, UI preferences not
Someone with write access must not be able to turn off auto-lock, so `Settings`
is authenticated and falls back to defaults if damaged. Theme and the X button
must work on the lock screen, so `UiPrefs` is plaintext; tampering with it only
changes appearance and close behaviour. Changing either requires being unlocked.

### X sends to tray by default; minimise goes to the taskbar
Configurable, because people expect different things from X.

### CSV import does not import tags
CSV import has no tag column and no way to tag accounts during import, which
keeps the hand-written format quick to type. Tags are added in Apocra afterwards.
The parser is written in `crates/core/src/import.rs` with no external CSV
dependency so every copy of plaintext stays in `SecretBuf` / `Zeroizing` and
errors never echo values from the file.

### The lock setting is a record of its own

`Settings::decode` in 0.1.0 throws away a record of another length, and with it
every security setting. A separate sealed `meta` key is ignored and kept by
0.1.0. Compact rows is instead a byte on the unencrypted preferences, as it
reveals and protects nothing.

### A system lock while locked always fails safe

The setting is encrypted, so it is unknown during a key derivation. Treating it
as on costs retyping a password. Treating it as off could open the vault behind
the system's lock screen.

### The registry is the only record of Start with Windows

A stored copy could disagree with it. Windows' `StartupApproved` format is
undocumented, so it is only read, and anything unrecognised counts as enabled.

## Profiles

### Pick a name, then type the password
With the password alone, creating a profile would have to refuse passwords
already in use (revealing that they open another vault), every guess would be
tried against everyone, a forgotten profile could not be identified, and
unlocking would cost one key derivation per profile. **Cost:** names are visible.

### A folder per profile, named by a random id
Renaming never moves files, and no path is built from typed text. The vault
format does not change, so a profile is just a vault.

### Preferences act only from the last unlocked profile
Picking in the dropdown is not logging in, so it must not restyle the window or
change what X does. Everything that acts before unlocking (all of `UiPrefs`)
comes from the profile last unlocked. With no record it is the defaults, unless
there is only one profile, such as a vault just adopted. Once that profile is
deleted or removed it is the defaults, the same as after a restart.
`Controller::ui_prefs` is the only accessor, so a new preference follows the rule
without extra code. The invalid-vault screen's X always quits: that belongs to
the screen and is no setting. **Cost:** the lock screen doesn't preview the
picked profile's preferences.

### The name outside the vault
A profile with an invalid vault can still be listed and replaced.

### An existing vault is moved, and stray ones adopted
One storage layout. **Cost:** 0.1.0 then shows first-run setup, so the changelog
says where the vault went, and a vault made there later is adopted as another
profile. Adoption lets SQLite settle the journal and then makes one rename: a
database parted from its hot journal looks healthy and holds half a transaction.

### Start fresh moves nothing until Create
Cancel must not make a profile vanish from the list.

### The exact schema is required
Comparing only table names is not enough: a foreign key with a cascade inside
the five normal tables could make deleting an account delete a secret.
**Cost:** any edit to a table definition needs a migration.

### No recovery key
Considered and declined. Remove profile moves a forgotten profile aside.

## UI construction

### Apocra visual restyle with native controls
The UI uses sharp 0–2 px flat surfaces, a fixed sage accent (`#6CC49B`) with dark
ink (`#14171D`), cached GDI brushes/pens per theme (dark, light, and Windows High
Contrast), side-navigated Settings sections, a custom flat title bar using
`WM_NCCALCSIZE`/`WM_NCHITTEST` (keeping snap layouts and resize edges), owner-drawn
native `COMBOBOX` controls for Settings (preserving keyboard, screen readers, and
`CB_*` messages), custom themed multi-select searchable filter popups
(`ApocraFilterPopup`) for Platform, Email, and Tags, push-like auto radio
buttons for segmented choices, and a custom themed delete confirmation modal
(`ApocraModal`). Single-field updates
(`Controller::update_setting` / `update_ui_pref`) prevent unmounted Settings
sections from resetting stored values. **Cost:** extra Win32 non-client and
owner-draw code, and GDI font registration and fallback handling.

### Connected accounts decisions
- **Per-account platforms and emails (no separate tables):** gives connected
  suggestions and bulk rename without extra management screens.
- **Tag registry with IDs:** tags persist when unused and renaming rewrites one
  registry entry rather than every account.
- **Random revisions per field now (schema v2):** avoids another format change
  once vaults hold real passwords.
- **Duplicate key (platform + email, or platform + username when neither has an
  email):** usernames can repeat on some services; without an email, username
  distinguishes accounts. Passwords are never compared.
- **No migration from version 1:** no users yet.
- **Invalid file renamed, never deleted:** `--vault` may point at an unrelated
  or recoverable file.
- **Custom `EDIT` + `LISTBOX` suggestions:** native editable combos overwrite
  typed text when repopulated.
- **Checkable popup menu for tags:** a multi-select list does not fit the edit
  page at minimum window size.

### Pages are rebuilt in hidden containers
`Surface::goto` builds a page inside a hidden `ApocraPage` child, swaps it in, and
destroys the previous container, wiping secret fields on the way out. The list
container is kept hidden while visiting unlocked sub-pages so its pooled controls
are reused. **Cost:** input is lost on navigation, and clicks must be deferred
(`WM_APP_CLICK`) because handling one usually destroys or swaps the button that
sent it.

### A pool of real controls for the list
Thousands of accounts cost about a screenful of windows, while every button stays
keyboard accessible. Controls are updated only when changed, and the list is
composited, to avoid flicker.

### Only unlock derives its key off the UI thread
Create and change-password block the UI behind a wait cursor; unlock derives on a
worker so the window stays responsive during KDF. **Cost:** creating or changing
the master password freezes the UI for the duration of Argon2id.

## Observability

### Debug events designed to be unable to hold secrets
Safety comes from the type, not from care at each call site. `Blob::of_stored` is
crate-private so the UI cannot summarise a secret. Names and usernames are
excluded too, since terminal scrollback is not encrypted.

### Log writing on its own thread
Selecting text in a Windows console pauses writers; that must not freeze the UI or
delay auto-lock.

## Password generator

### Unsaved copied password is sealed before copying (D6, R5)
Pasting a newly generated password into a website and then locking or crashing
before Save would lose the only copy and lock the user out. **Copy new** seals
the password together with its target account id, platform, email, and username
in `meta` key `generator_pending` before writing to the clipboard. Only one
pending slot exists, so the Edit page cannot be left without asking to discard
it, and unlocking resolves the pending password before using the main window.
The pending value is never placed in any control. **Cost:** whether a pending
password exists and its approximate ciphertext size are visible in the vault
file.

### 23-symbol set (D7)
The generator uses `!@#$%^&*()-_=+[]{};:,.?` rather than all ASCII punctuation
because these 23 characters are accepted by more websites.

### Rejection sampling without modulo bias
Bytes at or above the largest multiple of the alphabet size below 256 are
discarded rather than reduced modulo alphabet length. To guarantee at least one
character from every selected set, a candidate missing a set is discarded whole
and redrawn rather than patched in place (which would bias character positions).

## Testing

### The end-to-end test uses window messages, not synthetic input
It cannot type or click into whatever else is on the desktop. **Cost:** it depends
on control ids and on messages that mirror real input, which can differ slightly
from a real user.

## Declined

Ideas that were considered and turned down, so they are not reopened without a new
reason.

### Merging an encrypted backup into a profile
Proposed in December 2026 for syncing by USB stick, and not wanted. A backup is
only restored as a new profile.

### Two-factor (TOTP) codes
Considered in December 2026. Keeping codes beside passwords puts both factors in
one vault, and a forgotten master password would lose both. The motive was fear of
losing a phone, which an authenticator's own backup and each site's recovery codes
address without that cost.

### A terminal (TUI) or command-line version
Considered in December 2026. No user for it was identified: on Windows the tray
popup already copies a password quickly. A terminal also protects typed secrets
and the clipboard less well than the desktop app, and subcommands would ask for the
master password on every run or need a background process holding the key.
**Reconsider if** Linux support is wanted before a native Linux app is affordable;
a TUI would be the cheaper first step.
