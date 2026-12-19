# Core API

Public surface of the `latchkey` library. Signatures are abbreviated.

## `Vault`

| Method | Needs unlock | Notes |
|---|---|---|
| `exists(path)` | – | Is there a file |
| `create(path, master)` | – | New vault, returned unlocked. Fails if the path exists or master < 8 chars |
| `create_with_kdf(…, kdf)` | – | Same with chosen costs, for tests |
| `open(path)` | – | Returns a locked vault after validating the header |
| `unlock(master)` | – | Derive and finish on this thread |
| `unlock_request()` | – | `Send` header copy for deriving elsewhere |
| `finish_unlock(VaultKey)` | – | Decrypts names, usernames, settings |
| `lock()` | – | Drops and wipes all unlocked state |
| `is_locked()` | – | |
| `accounts()` | – | Sorted by name then username, case-insensitive; empty when locked |
| `account(&id)` | – | `Option<&Account>` |
| `add_account(name, user, password)` | yes | Returns the new `AccountId` |
| `update_account(&id, name, user, Option<password>)` | yes | `None` keeps the password |
| `delete_account(&id)` | yes | Succeeds even if the id does not exist |
| `with_password(&id, now_ms, f)` | yes | Calls `f` with the plaintext; manages the cache |
| `cache_deadline()` | – | Expiry of the cached plaintext |
| `purge_cache(now_ms)` | – | Wipes if expired; returns whether one remains |
| `decryption_count()` | – | Password decryptions this session |
| `ui_prefs()` | – | Readable while locked |
| `set_ui_prefs(p)` | yes | Leaves the cache alone |
| `settings()` / `set_settings(s)` | yes | Setting wipes the cache |
| `change_master(current, new)` | yes | Verifies `current`; re-wraps the key with default KDF costs |

Input rules: name and username are trimmed; name and password must be non-empty;
username may be empty; the password is not trimmed. Duplicate names are allowed.

`now_ms` is any monotonic millisecond clock; the app uses `GetTickCount64`.

## Types

- `AccountId = [u8; 16]`, random.
- `Account { id, name, username, damaged }` — no password.
- `UnlockRequest::derive(master) -> VaultKey` — slow; `VaultKey` is opaque.
- `Settings { plaintext_cache_secs, auto_lock_secs, clipboard_clear_secs }` —
  seconds, 0 means off; defaults 5, 300, 30.
  `auto_lock_deadline(last_activity_ms) -> Option<u64>`.
- `UiPrefs { theme: System|Light|Dark, close_action: Tray|Quit }` — defaults
  `System`, `Tray`.
- `SecretBuf` — `zeroed`, `from_slice`, `as_slice`, `as_mut_slice`, `len`,
  `is_empty`. Fixed size.
- `crypto` is public: `seal(key, aad, plaintext)`, `open(key, aad, blob)`,
  `derive_key`, `random_key`, `random_bytes`, `KdfParams`.

## `Error`

| Variant | Meaning |
|---|---|
| `WrongPassword` | Vault key did not unwrap |
| `Locked` | Needs the key |
| `Corrupt` | Failed authentication or decoding |
| `UnsupportedFormat` | Not a vault this version reads |
| `AlreadyExists` | Create over an existing file |
| `NotFound` | No such file or account |
| `Invalid(msg)` | Bad input; `msg` is shown to the user |
| `Crypto(msg)` | Primitive or randomness failure |
| `Db`, `Io` | Wrapped errors |

`Display` is for users; `kind()` returns a fixed label safe for logs.
