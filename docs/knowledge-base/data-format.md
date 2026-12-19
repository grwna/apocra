# Data format

Schema version 1. All integers are little-endian `u32`.

## File

SQLite, `PRAGMA application_id = 0x4C4B4559` ("LKEY"), `user_version = 1`.
`open` requires both exactly. Default location `%APPDATA%\Latchkey\vault.db`.
Connections set `secure_delete = ON`, `synchronous = FULL`, `temp_store = MEMORY`.

```sql
CREATE TABLE meta (key TEXT PRIMARY KEY, value BLOB NOT NULL) WITHOUT ROWID;
CREATE TABLE accounts (
    id       BLOB PRIMARY KEY,   -- 16 random bytes, not encrypted
    name     BLOB NOT NULL,      -- ciphertext
    username BLOB NOT NULL,      -- ciphertext (of possibly empty text)
    password BLOB NOT NULL       -- ciphertext
) WITHOUT ROWID;
```

## `meta` keys

| Key | Content | Encrypted | If missing |
|---|---|---|---|
| `vault_id` | 16 random bytes | no | refused |
| `salt` | 16 random bytes | no | refused |
| `kdf` | `m_kib, t, p` (12 bytes) | no | refused |
| `wrapped_key` | ciphertext of the 32-byte vault key | by wrapping key | refused |
| `ui_prefs` | `[theme, close_action]` | no | defaults |
| `settings` | ciphertext of the settings record | by vault key | defaults |

The last two are absent until first saved.

- `theme`: 0 system, 1 light, 2 dark. `close_action`: 0 tray, 1 quit. An unknown
  value gives defaults; extra trailing bytes are ignored.
- Settings record (13 bytes): `[format = 1][cache_secs][auto_lock_secs][clipboard_secs]`.
  Any other length or format, or failed authentication, gives defaults.
- KDF bounds: `m_kib` 8 MiB–4 GiB (in KiB), `t` 1–64, `p` 1–16.

## Ciphertext blob

```
nonce (24) || ciphertext (same length as plaintext) || tag (16)
```

XChaCha20-Poly1305. Plaintext is raw UTF-8 for name, username and password, with
no padding.

## Additional authenticated data

```
"latchkey/v1/" || field || 0x00 || vault_id (16) || id
```

| Value | `field` | `id` |
|---|---|---|
| Wrapped key | `wrapped-key` | salt ‖ m_kib ‖ t ‖ p |
| Settings | `settings` | empty |
| Account name | `name` | account id |
| Username | `username` | account id |
| Password | `password` | account id |

These strings are part of the format. The `field` argument of `seal_field` is both
the AAD field and the log label, so "renaming a label" there breaks every existing
vault. (For the wrapped key the log label `vault key` differs from the AAD.)

## Compatibility

- New optional `meta` keys are compatible both ways, though older builds ignore
  them.
- Anything else changing tables, encodings or AAD needs a version bump and a
  migration, which does not exist yet.
