# No schema migration

**What.** A vault can be opened only if its `user_version` equals the current
`SCHEMA_VERSION`. There is no code to upgrade one.

**Where.** `Vault::open` in `crates/core/src/vault.rs`.

**Status.** Still open. Schema version 1 vaults are rejected as
`UnsupportedFormat` and shown on the invalid-vault screen, where **Start fresh**
sets the file aside (`<file>.invalid-YYYYMMDD-HHMMSS`) instead of migrating it.

**Impact.** Any change to the tables or encodings needs migration support first,
or existing users are locked out. Adding optional `meta` keys is unaffected.

**Possible fix.** Migrate step by step inside a transaction when an older version
is opened. Decide: back up the file first; which steps need the vault key and so
must run after unlock; what older builds should say about newer files (today:
"not a supported vault").
