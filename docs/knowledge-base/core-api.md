# Core API

Public surface of the `apocra` (`crates/core`) library. Signatures are abbreviated.

## `Vault`

| Method | Needs unlock | Notes |
|---|---|---|
| `exists(path)` | – | Is there a file |
| `create(path, master)` | – | New v2 vault, returned unlocked. Fails if the path exists or master < 8 chars |
| `create_with_kdf(…, kdf)` | – | Same with chosen costs, for tests |
| `open(path)` | – | Validates header, schema version, required meta keys, and tables/columns |
| `unlock(master)` | – | Derive and finish on this thread |
| `unlock_request()` | – | `Send` header copy for deriving elsewhere |
| `finish_unlock(VaultKey)` | – | Decrypts platform, email, username, tags, tag registry, settings |
| `lock()` | – | Drops and wipes all unlocked state |
| `is_locked()` | – | |
| `accounts()` | – | Sorted by platform, email, username (case-insensitive); empty when locked |
| `account(&id)` | – | `Option<&Account>` |
| `secrets()` | – | Sorted by name, key (case-insensitive); empty when locked |
| `secret(&id)` | – | `Option<&SecretEntry>` |
| `platforms()` / `emails()` | – | Distinct non-empty values in use, sorted |
| `others_sharing(&id, field)` | – | Count of other accounts sharing `field` (`Platform` or `Email`) |
| `tags()` | – | `&[Tag]`, sorted by name |
| `add_tag(name)` | yes | Creates a tag (1–32 chars, unique ignoring case, max 100) |
| `rename_tag(&id, name)` | yes | Renames a tag in the registry |
| `delete_tag(&id)` | yes | Removes tag from all accounts and secrets in one transaction; adds no field revisions |
| `add_account(draft)` | yes | Validates duplicates, creates new tags, writes row + registry atomically |
| `plan_import(&rows)` | yes | Counts rows to add and lists skipped duplicates without comparing passwords |
| `import(rows)` | yes | Inserts non-duplicate rows in one transaction, adopts spellings, wipes cache |
| `update_account(&id, draft, rename)` | yes | Handles `Scope::This` / `Scope::All` for platform and email atomically |
| `delete_account(&id)` | yes | Deletes row and inserts tombstone in `deleted` in one transaction |
| `with_password(&id, now_ms, f)` | yes | Calls `f` with the plaintext; shares the single plaintext cache with `with_secret` |
| `add_secret(draft)` | yes | Validates name/key/value (single-line), creates new tags, writes row + registry atomically |
| `update_secret(&id, draft)` | yes | Enforces that changing away from `Secret` requires a new non-empty value; wipes cache |
| `delete_secret(&id)` | yes | Deletes row and inserts tombstone in `deleted_secrets` in one transaction; wipes cache |
| `with_secret(&id, now_ms, f)` | yes | Calls `f` with the secret value (level byte stripped); shares the single plaintext cache with `with_password` |
| `reveal_secret(&id)` | yes | Returns `SecretBuf` for `Visible`/`Hidden` entries; refuses `Secret` entries |
| `cache_deadline()` | – | Expiry of the cached plaintext |
| `purge_cache(now_ms)` | – | Wipes if expired; returns whether one remains |
| `decryption_count()` | – | Password decryptions this session |
| `ui_prefs()` | – | Readable while locked |
| `set_ui_prefs(p)` | yes | Leaves the cache alone |
| `settings()` / `set_settings(s)` | yes | Setting wipes the cache |
| `change_master(current, new)` | yes | Verifies `current`; re-wraps key and updates `key_history` atomically |

Free function:
- `vault::set_aside(path, stamp) -> Result<PathBuf>` — renames `<file>` (and
  `<file>-journal` if present) to `<file>.invalid-<stamp>`, adding `-2`, `-3`…
  rather than overwriting.

## `import` module

- `MAX_IMPORT_BYTES = 1024 * 1024` (1 MiB), `MAX_IMPORT_ROWS = 5000`.
- `parse(bytes: &[u8]) -> Result<Vec<ImportRow>, Vec<Problem>>` — parses Apocra's
  four-column CSV (`platform`, `email`, `username`, `password`) with `,` or `;`
  separator and optional UTF-8 BOM. Rejects the whole file on any error.
- `ImportRow { platform, email, username: Zeroizing<String>, password: SecretBuf }`
  (redacted `Debug`).
- `Problem { line: usize, column: Option<&'static str>, kind: ProblemKind }` —
  never contains file text.
- `ProblemKind`: `FileTooLarge`, `TooManyRows`, `InvalidUtf8`, `EmptyFile`,
  `InvalidHeader`, `MissingColumn`, `UnknownColumn`, `DuplicateColumn`,
  `WrongColumnCount`, `UnclosedQuote`, `StrayQuote`, `MissingValue`.
- `SkippedAccount { platform, email, username }`, `ImportPlan { to_add, skipped }`,
  `ImportSummary { added, skipped }`.

## `query` module

- `normalise(value) -> String` — `trim().to_lowercase()`.
- `suggest(values, typed) -> Vec<String>` — prefix matches first, then substring
  matches, each alphabetical ignoring case; empty when no match or exact-only match.
- `Filter { text: String, platform: Vec<String>, email: Vec<String>, tags: Vec<TagId> }`
  with `is_active()`, `clear_facets()`, `matches(&Account)`, and
  `matches_secret(&SecretEntry)`. Within each of `platform`, `email` and `tags`,
  matching any selected value is enough; an empty list means no restriction.

## Types

- `AccountId = [u8; 16]`, `SecretId = [u8; 16]`, `TagId = [u8; 16]`, random.
- `SecretLevel { Visible = 0, Hidden = 1, Secret = 2 }` (default `Secret`; unknown byte decodes as `Secret`).
- `SecretEntry { id, name, key, level, visible_value: Option<Zeroizing<String>>, tags: Vec<TagId>, damaged }`.
- `SecretDraft<'a> { name, key, value: Option<&'a [u8]>, level, tags: &'a [&'a str] }`.
- `Tag { id, name: Zeroizing<String> }`.
- `Account { id, platform, email, username, tags: Vec<TagId>, damaged }` — no password.
- `AccountDraft<'a> { platform, email, username, password: Option<&'a [u8]>, tags: &'a [&'a str] }`.
- `Scope { This, All }`, `Rename { platform: Scope, email: Scope }`, `Field { Platform, Email }`.
- `DuplicateReason { SameEmail, SameUsername, NoIdentifier }`.
- `UnlockRequest::derive(master) -> VaultKey` — slow; `VaultKey` is opaque.
- `Settings { plaintext_cache_secs, auto_lock_secs, clipboard_clear_secs }` —
  defaults 5, 300, 30.
- `UiPrefs { theme: System|Light|Dark, close_action: Tray|Quit }` — defaults `System`, `Tray`.
- `SecretBuf` — fixed-size locked/zeroized buffer.
- `crypto` is public: `seal`, `open`, `derive_key`, `random_key`, `random_bytes`, `KdfParams`.

## `Error`

| Variant | Meaning |
|---|---|
| `WrongPassword` | Vault key did not unwrap |
| `Locked` | Needs the key |
| `Corrupt` | Failed authentication or decoding |
| `UnsupportedFormat` | Not a database, corrupt, wrong app id, older version, or missing table/column |
| `NewerVersion` | Vault schema version is newer than this build supports |
| `Duplicate { existing, reason }` | Blocked by duplicate rule |
| `AlreadyExists` | Create over an existing file |
| `NotFound` | No such file or account |
| `Invalid(msg)` | Bad input; `msg` is shown to the user |
| `Crypto(msg)` | Primitive or randomness failure |
| `Db`, `Io` | Wrapped errors |

`Display` is for users; `kind()` returns a fixed label safe for logs.
