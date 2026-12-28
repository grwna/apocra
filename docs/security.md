# Security model

## What is protected, against whom

| Situation | Protection |
|---|---|
| Vault file stolen or copied | Everything sensitive is encrypted; guessing the master password costs Argon2id each try |
| File edited by someone else | Ciphertext tampering, or moving a ciphertext to another row, field or vault, is detected |
| Someone at an unattended, unlocked machine | Auto-lock; lock on session lock, suspend and resume (on unless turned off); saved passwords and **Secret**-level entries cannot be displayed; changing away from **Secret** requires typing a new value; shown **Hidden** entries re-mask after 30 s or when hidden/scrolled/locked |
| Password lingering after use | Short plaintext cache, clipboard auto-clear, history and cloud-sync exclusion |
| Secrets leaking through debug output | The event type has nowhere to put them |
| Other people sharing the Windows login, casually | A profile each, with its own vault, key and master password. One is unlocked at a time |
| A vault file whose schema was edited | `open` accepts only the exact table definitions, so no trigger, view or constraint of someone else's can run |

Explicitly **not** defended (see also the README's Limits section):

- Malware running as the same user while unlocked: it can read memory, log keys
  or watch the clipboard.
- Anything reading the clipboard before it is cleared.
- Rollback: restoring an older vault file or row, or deleting rows, is not
  detected.
- Guaranteed memory erasure. Wiping is best effort.
- A forgotten master password. There is no recovery path, by design.
- A hostile user of the same Windows login: they can copy, delete or tamper with
  every profile's files, or log keys. Profiles give privacy from casual access
  only.
- A schema changed while the file is already open: it is checked at open.

## Cryptography

| Purpose | Choice |
|---|---|
| Password to key | Argon2id v1.3, 64 MiB, 3 passes, 1 lane, 16-byte random salt |
| Encryption | XChaCha20-Poly1305, random 24-byte nonce per encryption, 16-byte tag |
| Randomness | Operating system, via `getrandom` |

The master password derives a **wrapping key** that encrypts a random 256-bit
**vault key**, which encrypts each field. Changing the master password re-wraps
the vault key and updates `key_history` in one transaction, touching no account
rows.

Every ciphertext is bound by additional authenticated data (AAD) to a version
tag, a field name, the vault id and the row id. The wrapped key's AAD also covers
the salt and KDF costs, so editing them makes unlocking fail.

KDF costs are read from the file before anything can be authenticated, so
`KdfParams::validate` bounds them to stop a hostile file from exhausting memory or
being trivially weak.

Changing the master password does **not** rotate the vault key. Someone who holds
an old copy of the file and the old password can still open that copy, and the key
inside it also opens current data.

## Profiles on a shared login

- The picker shows every profile's name before unlocking, so names and their
  number are visible. The name is stored unencrypted beside the vault.
- Anyone at the lock screen can remove any profile by typing its name. That only
  moves the folder to `removed\`; restoring it is by hand.
- Delete needs that profile's master password and a confirmation. It does not
  guarantee erasure from the disk.
- Switching needs a lock first, which wipes the previous profile. Locking also
  closes open confirmations and menus, which show names, and voids the answer of
  any dialog opened before it.
- Unlock keys are bound to the vault and wrapped key they came from, and results
  from before a lock or switch are dropped.
- Hiding either window wipes a typed, unsubmitted master password: the next
  person could otherwise press Enter on it.
- Running `--vault` on a profile's file while the app is open lets two processes
  use that file.

## What is visible without the password

The number of accounts and deleted accounts, ciphertext lengths (which can hint
at field lengths and shared values by equal length), the tag registry's total
size, random ids, the KDF costs and salt, the theme, close-button and compact-row
preferences, and whether the lock setting was ever changed (its row exists; its
value is encrypted). Account tag counts are hidden by fixed 161-byte padding.

## Lock with the operating system

- The setting is its own sealed record. Missing, damaged, forged or unknown
  means **on**.
- It can't be read while locked, so a system lock then always voids a pending
  unlock and wipes typed master passwords.
- A system lock arriving during a copy cancels that copy if the setting is on.
- Another program on the same login can send these messages. All they can do is
  lock.

## Start with Windows

A per-user `Run` value, written only from the toggle, or at launch to repair an
entry whose exe is gone from a fixed drive (keeping its arguments). Windows' own
`StartupApproved` record is read and never written. Anything running as that
user can edit the entry: see the hostile-login limit above.

## Password generator and unsaved copied password

- Generator options are stored sealed under `meta` key `generator` (AAD field
  `generator`). Missing or damaged records fall back to defaults.
- **Copy new** seals the field value (along with target account id, platform,
  email, and username) under `meta` key `generator_pending` (AAD field
  `generator-pending`) **before** writing the clipboard. If sealing fails,
  nothing is copied; if the clipboard write fails, the previous pending record
  is restored.
- Both **Copy new** and **Copy current password** apply the same clipboard
  history, cloud sync and monitor exclusion formats and auto-clear timer as any
  password copy. **Copy current password** uses `Vault::with_password` and never
  places the password in a control.
- On Windows, `set_secret` writes generated passwords into the edit control via
  a `Zeroizing` UTF-16 buffer so no extra unwiped staging copy lingers.
- Whether an unsaved copied password exists, and its approximate ciphertext
  length, are visible in the vault file. Damaged or oversized pending records
  are refused without allocation beyond field bounds and emit
  `AuthenticationFailed`.

## Secret handling in code

| Data | Held in | Wiped |
|---|---|---|
| Master password being typed | native edit control | `wipe_edit` after reading or when the page goes |
| Master password read out | `SecretBuf` | on drop |
| Wrapping and vault keys | `SecretBuf` | on drop; vault key on lock |
| Decrypted password or secret value | `SecretBuf` (shared single-entry cache) | expiry, replacement, edit, delete, settings change, lock |
| Revealed `Hidden` secret value | `SecretBuf` (main window only) | Hide, 30 s expiry, scroll out of view, leaving the list, lock, window hide, compact rows. The row's control text is replaced at the same moment |
| Platforms, emails, usernames, tag names, secret names/keys/Visible values | `Zeroizing<String>` | on drop |
| Clipboard copy (password, email, username, secret value) | Windows global memory | cleared after a delay, on lock and quit; freed memory is not wiped |
| Generated or unsaved copied password | `SecretBuf` in memory; native edit control when placed by `set_secret` | `set_secret` wipes its temporary UTF-16 buffer immediately; pending copy is sealed in `meta` key `generator_pending` until Save or confirmed Discard |
| CSV import file bytes and parsed passwords | `SecretBuf` | raw bytes wiped immediately after parsing; parsed rows wiped on finish, cancel, leaving the page, lock, and window hide |

Email and username copy actions use the same history/cloud exclusion markers and
auto-clear timer as passwords, without touching the password cache. Suggestion
and filter controls put additional unwiped copies of platforms and emails in
native controls. **Start fresh** requires no password, but only renames the
invalid file (and its journal) aside; it never deletes data.

CSV import operates on a **plaintext file on disk** that Apocra cannot protect.
The import page warns about this, and after a successful import offers to delete
the file (default **Keep**), noting that standard deletion does not securely
erase it and synced folders may keep copies. Parse errors never include values
from the file, and observability events record only counts (`added`, `skipped`,
`problems`), never the file path or any field value.

Native edit controls, Windows' clipboard and strings handed to Win32 are outside
the guarantee.

Protections built into the types:

- `Account` has no password field; `SecretEntry` keeps `visible_value` as `None`
  unless its sealed level byte is `Visible`.
- Secret visibility levels are sealed inside `secret.value` so editing the file
  cannot turn a `Secret` into a `Visible` entry.
- `Vault::with_password` and `Vault::with_secret` hand out a borrowed slice for
  the duration of a callback; `Vault::reveal_secret` refuses `Secret` entries.
- `Vault::update_secret` enforces that downgrading away from `Secret` requires
  a new non-empty value.
- `SecretBuf`'s `Debug` output is redacted.
- `observe::Event` cannot carry a runtime string or byte buffer (one exception:
  the vault file's path).

## Changing security-relevant code

Check these before merging any change to `vault`, `crypto`, `secret`,
`clipboard` or `observe`.

- No secret in a `String`, `Vec` or log event that outlives its use.
- Every new stored ciphertext has its own AAD field name.
- No change to existing AAD strings or encodings without a migration.
- New sensitive data is encrypted; anything stored in the clear is justified in a
  comment, as `UiPrefs` is.
- Damaged or forged input falls back to the **safe** behaviour, not an open one.
- Add a test that looks for the secret in the file or log, following
  `nothing_sensitive_reaches_the_file` and `crates/core/tests/observe_no_secrets.rs`.

## Known limitations

- Passwords or secret values typed on Edit pages may remain in hidden controls
  while the window is hidden in the tray, until the page is rebuilt or locked.
  Typed master passwords are wiped on hide.
- Release binaries are not signed. The update checker relies on HTTPS to pinned
  GitHub release hosts and SHA-256 verification against `SHA256SUMS.txt`.
