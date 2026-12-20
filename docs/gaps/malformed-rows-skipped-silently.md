# Rows with a malformed id are skipped silently

**What.** A row whose `id` is not 16 bytes is left out of the account list with no
message or log event. Rows with damaged names are shown as "(damaged entry)".

**Where.** `Vault::load_accounts` in `crates/core/src/vault.rs`.

**Evidence.** Confirmed by reading the code. No test covers it.

**Impact.** After corruption or tampering, an account can seem to have vanished.

**Possible fix.** Count such rows and report them in the `Unlocked` event or the
UI. They cannot be shown normally, because the id is part of decryption.
