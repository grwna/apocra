# No change tracking between copies of a vault

Not a defect in today's single-device app; a prerequisite for any sync feature.

**What.** Rows have no timestamp or revision, deletions leave no marker, and
nothing detects that a file or row was rolled back.

**Where.** The `accounts` table and `Vault` in `crates/core/src/vault.rs`.

**Evidence.** Confirmed by the schema.

**Impact.** Two copies cannot be merged reliably: an edit conflict has no winner,
and a deleted account cannot be told from one the other copy never saw. Related:
copies share the vault key, and a master password change on one leaves the other
on the old password. The unlocked account list is not reloaded if the file
changes underneath.

**Status.** Schema version 2 now records random per-field revisions (`History`),
account deletion tombstones (`deleted`), deleted tag revisions (`meta.tags`), and
`meta.key_history`. Merging between copies and reloading on external changes are
not built yet.

**Possible fix.** Per-row revision and device metadata, tombstones for deletes,
a defined conflict rule and a reload path. Depends on
[no-schema-migration](no-schema-migration.md).
