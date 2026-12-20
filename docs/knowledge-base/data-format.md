# Data format

Schema version 2. Multi-byte integers are little-endian unless noted.

## File

SQLite, `PRAGMA application_id = 0x4C4B4559` ("LKEY"), `user_version = 2`.
`open` checks both, validates required `meta` keys, and verifies all tables and
columns of `accounts`, `deleted`, `secrets` and `deleted_secrets`. Default
location `%APPDATA%\Apocra\vault.db` (falls back to legacy
`%APPDATA%\Latchkey\vault.db` when only that exists). Connections set
`secure_delete = ON`, `synchronous = FULL`, `temp_store = MEMORY`.

```sql
CREATE TABLE meta (key TEXT PRIMARY KEY, value BLOB NOT NULL) WITHOUT ROWID;
CREATE TABLE accounts (
    id       BLOB PRIMARY KEY,   -- 16 random bytes, not encrypted
    platform BLOB NOT NULL,      -- ciphertext
    email    BLOB NOT NULL,      -- ciphertext (of possibly empty text)
    username BLOB NOT NULL,      -- ciphertext (of possibly empty text)
    password BLOB NOT NULL,      -- ciphertext
    tags     BLOB NOT NULL,      -- ciphertext, fixed 161-byte plaintext
    history  BLOB NOT NULL       -- ciphertext, revision histories
) WITHOUT ROWID;
CREATE TABLE deleted (
    id      BLOB PRIMARY KEY,
    history BLOB NOT NULL        -- ciphertext, histories + delete revision
) WITHOUT ROWID;
CREATE TABLE secrets (
    id      BLOB PRIMARY KEY,
    name    BLOB NOT NULL,
    key     BLOB NOT NULL,
    value   BLOB NOT NULL,
    tags    BLOB NOT NULL,
    history BLOB NOT NULL
) WITHOUT ROWID;
CREATE TABLE deleted_secrets (
    id      BLOB PRIMARY KEY,
    history BLOB NOT NULL
) WITHOUT ROWID;
```

`secrets` and `deleted_secrets` store single-line development credentials and
key–value pairs. `secrets.value` seals `[level u8: 0 Visible, 1 Hidden, 2
Secret][UTF-8 value]`; unknown level bytes decode as `Secret`. `secrets.tags`
uses the same fixed 161-byte encoding as `accounts.tags`.

## `meta` keys

| Key | Content | Encrypted | If missing |
|---|---|---|---|
| `vault_id` | 16 random bytes | no | refused |
| `salt` | 16 random bytes | no | refused |
| `kdf` | `m_kib, t, p` (12 bytes) | no | refused |
| `wrapped_key` | ciphertext of the 32-byte vault key | by wrapping key | refused |
| `ui_prefs` | `[theme, close_action]` | no | defaults |
| `settings` | ciphertext of the settings record | by vault key | defaults |
| `tags` | ciphertext of the tag registry | by vault key | empty |
| `key_history` | ciphertext of master-password revision history | by vault key | fresh on write |

- `theme`: 0 system, 1 light, 2 dark. `close_action`: 0 tray, 1 quit. An unknown
  value gives defaults; extra trailing bytes are ignored.
- Settings record (13 bytes): `[format = 1][cache_secs][auto_lock_secs][clipboard_secs]`.
  Any other length or format, or failed authentication, gives defaults.
- KDF bounds: `m_kib` 8 MiB–4 GiB (in KiB), `t` 1–64, `p` 1–16.
- `accounts.tags` plaintext (fixed 161 bytes):
  `[count u8][count × tag id (16)][zero padding]`.
- `meta.tags` plaintext:
  `[format = 1][count u32 LE]`, then per tag
  `[id 16][name History (129)][len u16 LE][UTF-8 name]`, then
  `[deleted_count u32 LE]` and per deleted tag `[id 16][delete_rev 8]`.
  If missing or failing authentication/decoding, treated as empty (emitting
  `AuthenticationFailed` when authentication fails).

## Change tracking

A **revision** is 8 random bytes. A **History** (129 bytes) stores the current
revision plus up to 15 earlier revisions, newest first:
`[current 8][count u8][15 × 8, zero padded]`.

- `accounts.history`: `[format = 1]`, 5 Histories (platform, email, username,
  password, tags), then `[count u8][4 × 8]` survived deletion revisions.
- `deleted.history`: `[format = 1]`, the 5 Histories at deletion, then
  `[delete_rev 8]`.
- `secrets.history`: `[format = 1]`, 4 Histories (name, key, value+level, tags),
  then `[count u8][4 × 8]` survived deletion revisions.
- `deleted_secrets.history`: `[format = 1]`, the 4 Histories at deletion, then
  `[delete_rev 8]`.
- `meta.key_history`: `[format = 1]`, 1 History for the master password.

## Ciphertext blob

```
nonce (24) || ciphertext (same length as plaintext) || tag (16)
```

XChaCha20-Poly1305.

## Additional authenticated data

```
"latchkey/v1/" || field || 0x00 || vault_id (16) || id
```

| Value | `field` | `id` |
|---|---|---|
| Wrapped key | `wrapped-key` | salt ‖ m_kib ‖ t ‖ p |
| Settings | `settings` | empty |
| Tag registry | `tag-registry` | empty |
| Master-password history | `key-history` | empty |
| Account platform | `platform` | account id |
| Account email | `email` | account id |
| Account username | `username` | account id |
| Account password | `password` | account id |
| Account tags | `tags` | account id |
| Account history | `history` | account id |
| Deleted account history | `deleted` | account id |
| Secret name | `secret.name` | secret id |
| Secret key | `secret.key` | secret id |
| Secret value (with level byte) | `secret.value` | secret id |
| Secret tags | `secret.tags` | secret id |
| Secret history | `secret.history` | secret id |
| Deleted secret history | `secret.deleted` | secret id |

The `latchkey/v1/` prefix is preserved. For accounts, the `field` argument of
`seal_field` is both the AAD field and the log label; for secrets,
`seal_secret_field` uses `secret.*` in AAD and `secrets.*` in log labels.

## Compatibility

- Version 1 vaults are rejected as `UnsupportedFormat` and shown on the
  invalid-vault screen with **Start fresh** (set aside, never deleted).
- Version > 2 vaults are rejected as `NewerVersion` and shown with **Leave** only.
- There is no schema migration.
