# Deleting an unknown account reports success

**What.** `delete_account` returns `Ok` for an id that does not exist and logs a
`DELETE`. `update_account` returns `NotFound` in the same situation.

**Where.** `Vault::delete_account` in `crates/core/src/vault.rs`.

**Evidence.** Confirmed by reading the code.

**Impact.** None visible today, since the UI deletes only listed accounts. It
would matter to a caller applying changes from elsewhere, such as sync.

**Possible fix.** Check the affected row count and return `NotFound`.
