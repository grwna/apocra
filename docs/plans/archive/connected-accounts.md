# Connected accounts: platform, email, tags, filters and invalid-vault handling

Status: done (end-to-end run awaits user). Order: see the [roadmap](../roadmap.md). The later
[profiles](../profiles.md) plan changes the invalid-vault screen's **Leave** action;
build this plan as written.

> **Implementing agent: updating the docs is part of this task.** Follow
> [Documentation updates](#documentation-updates) and
> [docs-maintenance](../knowledge-base/docs-maintenance.md) before reporting done.

Read first: [agent-guide](../knowledge-base/agent-guide.md),
[invariants](../knowledge-base/invariants.md),
[gotchas](../knowledge-base/gotchas.md), [ui](../knowledge-base/ui.md).

## Goal

Accounts stop being isolated records. Each has a platform, an optional email, an
optional username, a password and any number of tags. Existing platforms, emails
and tags are offered while typing, the same email cannot be added twice to one
platform, and the list can be filtered by all three.

## Non-goals

- Migrating version 1 vaults. There are no users; old data may be discarded.
- Sync, import, export. Only the [change tracking](#change-tracking) that a later
  sync feature needs is included.
- Email format validation.
- Comparing passwords for any reason (see [Duplicates](#duplicates)).
- Management pages for emails or platforms.

## Behaviour

### Fields

| Field | Required | Notes |
|---|---|---|
| Platform | yes | Replaces "Account name". Site, app or service |
| Email | no | |
| Username | no | |
| Password | yes | Write-only, as today |
| Tags | no | Up to 10 per account |

Platform, email, username and tag names are trimmed. Matching anywhere
("same value") ignores case: compare `trim().to_lowercase()`.

### Connected values

Email and platform are stored on each account. "Registered" emails and platforms
are the distinct values in use; one disappears when no account uses it. When a
new or changed value matches an existing one ignoring case, the existing spelling
is stored.

### Duplicates

Saving is **blocked** if another account on the same platform:

1. has the same non-empty email; or
2. has no email, this one has no email either, and both have the same username
   (two empty usernames count as the same).

In short: an email identifies an account on its platform; without one, the
username does.

| Existing on GitHub | New on GitHub | Result |
|---|---|---|
| `a@x.com`, `alice` | `b@x.com`, `alice` | allowed |
| `a@x.com`, `alice` | `a@x.com`, `bob` | blocked (rule 1) |
| no email, `alice` | no email, `Alice` | blocked (rule 2) |
| no email, `alice` | no email, `bob` | allowed |
| `a@x.com`, `alice` | no email, `alice` | allowed |
| no email, no username | no email, no username | blocked (rule 2) |

Nothing else blocks. The same email or username on different platforms is
allowed. Passwords are never compared: that would let someone at an unlocked app
test guesses against saved passwords.

The check applies to the result of every save, so **clearing** an email, or
renaming a platform, can be blocked too.

On a block the edit page shows the reason and an **Open existing** button, which
goes to that account's edit page and discards what was typed. Damaged accounts
are ignored by this check.

### Suggestions (Platform and Email fields)

- Focusing or typing in the field opens a list under it, narrowed to values that
  contain the typed text (prefix matches first, then alphabetical).
- Up/Down move, Enter or click accepts, Esc closes the list only. With the list
  closed, Enter and Esc keep their current meaning (Save, Cancel).
- Any new value can be typed. The list is hidden when nothing matches or when the
  only match equals the text exactly.

### Editing a shared email or platform

When editing, if a field's old value and new value are both non-empty, differ
(including in case only), and at least one **other** account has the old value,
ask on Save:

> Change the email on all N accounts, or only this one?
> **Yes** = all, **No** = only this one, **Cancel** = don't save

- Platform is asked the same way. If both changed, ask for platform, then email.
- "All" for an email means every account with that email, on any platform.
- "Only this one" needs nothing else: a new value simply appears in the list.
- Clearing a field affects only this account and asks nothing.
- The whole save is atomic. If any resulting account would break the duplicate
  rule, nothing changes and the error says an existing account conflicts.

### Tags

- **Edit page:** a button showing the selected tags opens a checkable menu of all
  tags; next to it a "New tag" field with **Add** selects a new tag. A new tag is
  created only when the account is saved, so Cancel discards it.
- **Tags page** (main window, opened by a **Tags** button in the list toolbar):
  lists tags with their account counts; add, rename, delete.
- A tag persists until deleted there, even if unused.
- Delete asks for confirmation, then removes the tag from all accounts. No
  account is deleted.
- Names are 1–32 characters and unique ignoring case. At most 100 tags.

### Account list

```
GitHub                                        [Get PW] [Edit] [Delete]
a@x.com ⧉ · alice ⧉
```

- Title: platform. Second line: email, then username, each followed by a copy
  icon. The `·` shows only when both exist. With neither, the title is centred
  vertically.
- Sorted by platform, email, username, ignoring case. No grouping.
- Long values are ellipsised; each gets at least half the line when both are long.
- The popup has the same two lines and copy icons, and only Get PW.

### Copying email and username

Same treatment as a password: excluded from clipboard history and cloud sync,
cleared after the configured delay, on lock and on quit. The icon becomes a check
mark for 1.5 s and the status line says "Email copied…" / "Username copied…".
These copies do not use or disturb the plaintext password cache.

### Search and filters

- Search matches platform, email or username, in both windows.
- **Main window only:** a down-arrow button at the right edge of the search box
  opens a panel under it: **Platform** (one or All), **Email** (one or All),
  **Tags** (any number, checkable menu), **Clear**.
- An account must satisfy search AND platform AND email AND tags. Within tags,
  **any** selected tag is enough.
- The arrow is highlighted whenever a filter is active, even with the panel
  closed. Filters survive page changes, reset on lock and quit, and a selected
  value that no longer exists is dropped.

### Invalid vault file

At startup the file is classified before any password is asked:

| Case | Screen |
|---|---|
| Not a database, not a Latchkey vault, older version, missing or bad header, missing table or column, SQLite reports corruption | "This vault file is invalid" with the full path: **Start fresh** / **Leave** |
| Latchkey vault from a **newer** version | "Made by a newer version. Update Latchkey." **Leave** only |
| Busy, permissions, other I/O errors | Message box and exit, as today |

- **Start fresh** renames the file to `<file>.invalid-YYYYMMDD-HHMMSS`, then
  shows setup. Nothing is deleted.
- **Leave**, and the window's X on this screen, quit the app.
- The screen shows even with `--tray`.
- A wrong password, and damaged individual rows, behave as today.

Every version 1 vault is "older version" and gets this screen.

## Decisions

| Question | Choice | Why |
|---|---|---|
| Records for emails/platforms? | No, per-account values | Gives the wanted behaviour without extra tables or screens |
| Tags | Registry with ids | Tags persist unused; rename rewrites one value |
| Change tracking | Random revisions per field, now | Avoids a second format change once vaults hold real passwords |
| Duplicate key | platform + email; platform + username when neither has an email | Usernames can repeat on some services, but with no email the username is all that tells accounts apart |
| Old vaults | No migration | No users yet |
| Invalid file | Rename, never delete | `--vault` may point at an unrelated or recoverable file |
| Suggestion list | Custom `EDIT` + `LISTBOX` | A native editable combo overwrites typed text when its items are refreshed |
| Tag picker | Checkable popup menu | A multi-select list does not fit the edit page at minimum size |

## Design

### File format (`SCHEMA_VERSION` = 2)

```sql
CREATE TABLE accounts (
    id       BLOB PRIMARY KEY,
    platform BLOB NOT NULL,
    email    BLOB NOT NULL,
    username BLOB NOT NULL,
    password BLOB NOT NULL,
    tags     BLOB NOT NULL,
    history  BLOB NOT NULL
) WITHOUT ROWID;
CREATE TABLE deleted (
    id      BLOB PRIMARY KEY,
    history BLOB NOT NULL
) WITHOUT ROWID;
```

- Every `accounts` column but `id` is sealed with `seal_field`, using the column
  name as the field. `history` is described under
  [change tracking](#change-tracking). Empty email and username are still encrypted. Keep the
  `latchkey/v1/` AAD prefix.
- `tags` plaintext, fixed at 161 bytes so the file does not show how many tags an
  account has: `[count u8][count × tag id (16)][zero padding]`.
- New optional `meta` key `tags`, sealed with the vault key, AAD field
  `tag-registry`, empty id:
  `[format = 1][count u32 LE]` then per tag
  `[id 16][name History][len u16 LE][UTF-8 name]`, then `[count u32 LE]` deleted
  tags, each `[id 16][delete revision 8]`.
  Missing means no tags. If it fails to authenticate or decode, treat it as empty
  (and emit `AuthenticationFailed`), like settings. Unknown ids on an account are
  ignored.
- Still visible without the password: lengths of platform, email and username
  (so equal lengths can hint at a shared email) and the registry's total size.

### Secret tables

Version 2 also creates these, used later by [secrets](secrets.md), so that feature
needs no format change. This plan only creates them and checks they exist.

```sql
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

AAD field names are `secret.name`, `secret.key`, `secret.value`, `secret.tags`,
`secret.history` and `secret.deleted`. Encodings follow `accounts`: `tags` is the
same fixed 161 bytes; `secrets.history` is `[format = 1]`, four Histories (name,
key, value, tags), then the survived list; `deleted_secrets.history` is
`[format = 1]`, those four Histories and `[delete revision 8]`.

### Change tracking

So that a future sync can tell "newer" from "changed on both sides" without
trusting clocks. Nothing reads it in this plan, apart from tests.

A **revision** is 8 random bytes. A **History** is the current revision of one
value plus up to 15 earlier ones, newest first:
`[current 8][count u8][15 × 8, zero padded]` (129 bytes).

| Record | Plaintext | Sealed as |
|---|---|---|
| `accounts.history` | `[format = 1]`, five Histories (platform, email, username, password, tags), then `[count u8][4 × 8]` revisions of deletions this account survived (zero until sync exists) | field `history`, account id |
| `deleted.history` | `[format = 1]`, the five Histories at deletion, `[delete revision 8]` | field `deleted`, account id |
| `meta` key `key_history` | `[format = 1]`, one History for the master password | field `key-history`, empty id |

Rules:

- Adding an account gives each field a new revision.
- A field gets a new revision only when it changes (exact string or tag set
  comparison), pushing the old one into the earlier list. Supplying a password
  always counts: passwords are never compared.
- A bulk rename updates the History of every account it changes.
- `delete_account` removes the row and inserts into `deleted` in one transaction.
  The tombstone holds no account data.
- Deleting a tag removes its id from accounts **without** new revisions, and
  records the tag as deleted in the registry.
- `change_master` updates `key_history` in the same transaction.
- A history that fails to open or decode is replaced by a fresh one on the next
  write. It never blocks reading or editing the account.

Revisions are random, not counters or device ids, so that copying a vault file or
restoring a backup cannot make two different edits look identical.

The file additionally reveals the number of deleted accounts.

### Core (`src/`)

`vault.rs`:

```rust
pub type TagId = [u8; 16];
pub struct Tag { pub id: TagId, pub name: Zeroizing<String> }
pub struct Account { id, platform, email, username, tags: Vec<TagId>, damaged }

pub struct AccountDraft<'a> {
    pub platform: &'a str,
    pub email: &'a str,
    pub username: &'a str,
    pub password: Option<&'a [u8]>,   // required when adding
    pub tags: &'a [&'a str],          // names; unknown ones are created
}
pub enum Scope { This, All }
pub struct Rename { pub platform: Scope, pub email: Scope }
pub enum Field { Platform, Email }

fn add_account(&mut self, draft) -> Result<AccountId>
fn update_account(&mut self, id, draft, rename: Rename) -> Result<()>
fn others_sharing(&self, id, field) -> usize
fn platforms(&self) / emails(&self) -> distinct values, sorted
fn tags(&self) -> &[Tag]                 // sorted by name
fn add_tag(name) / rename_tag(id, name) / delete_tag(id)
```

- `error.rs`: add `Error::Duplicate { existing: AccountId, reason: DuplicateReason }`
  (`SameEmail`, `SameUsername`, `NoIdentifier`) with a `Display` text and
  `kind()`. `SameUsername` and `NoIdentifier` apply only when neither account has
  an email. Add
  `Error::NewerVersion`.
- `add_account` / `update_account`: build the full set of resulting accounts in
  memory, validate (required fields, limits, duplicates), then write every
  changed row and the tag registry **in one transaction**, then update memory,
  `wipe_cache`, and re-sort. Bulk rename re-encrypts only the changed columns.
  A conflict in a bulk rename returns `Duplicate` naming the other account.
- `delete_tag` rewrites the registry and affected rows in one transaction.
- A row whose platform, email, username or tags fail to open is `damaged`, with
  placeholder platform "(damaged entry)" and empty others.
- New `query.rs` (portable and unit tested, so it runs under `cargo test`):
  `normalise`, `suggest(values, typed)`, and
  `Filter { text, platform: Option<String>, email: Option<String>, tags: Vec<TagId> }`
  with `matches(&Account)`.

`Vault::open` classification:

1. `NotADatabase` or `DatabaseCorrupt` → `UnsupportedFormat`.
2. `application_id` mismatch → `UnsupportedFormat` (an empty file lands here).
3. Version above `SCHEMA_VERSION` → `NewerVersion`; below → `UnsupportedFormat`.
4. Missing/invalid header `meta` → `UnsupportedFormat`.
5. New: prepare a `SELECT` of every column of `accounts`, `deleted`, `secrets` and `deleted_secrets`; "no such
   table/column" → `UnsupportedFormat`.
6. Anything else stays `Db` or `Io`.

New `vault::set_aside(path, stamp) -> Result<PathBuf>`: rename to
`<file>.invalid-<stamp>`, adding `-2`, `-3`… rather than overwriting. **Also
rename `<file>-journal` to match**, or SQLite could replay the old journal into
the new vault. No connection may be open.

### UI (`src/ui/`)

New ids in `pages.rs` (rename `ID_NAME` to `ID_PLATFORM`, still 40):

| Id | Name |
|---|---|
| 37, 38 | `ID_FILTER` (arrow), `ID_TAGS` (open Tags page) |
| 44–47 | `ID_EMAIL`, `ID_TAG_PICK`, `ID_TAG_NEW`, `ID_TAG_ADD` |
| 48 | `ID_OPEN_EXISTING` |
| 61 | `ID_SUGGEST` (listbox) |
| 80–83 | filter platform, email, tags, clear |
| 90–91 | `ID_START_FRESH`, `ID_LEAVE` |
| 100–103 | tags page: list, name field, rename, delete |

Row slots in `list.rs`: 0 = platform, 1 = email (was username), 2–4 unchanged, 5 =
copy email, 6 = copy username, 7 = separator, 8 = username. `ROW_SLOTS` is 10, so
they fit. Add the new ones to `reset_pool`.

**Routing trap.** `CBN_SELCHANGE` currently goes to `on_combo_changed`, which
saves Settings for any id except theme and close action. `LBN_SELCHANGE` has the
same numeric value. Route both by control id, and save settings only for the
three settings ids.

Pages:

- `Page::Invalid { newer: bool }` and `Page::Tags`. Both main window only. Add to
  `name`, `build`, `layout`, `default_focus`, `button_name`, `ID_BACK` handling.
- `app::run`: replace the `fatal` call for `UnsupportedFormat` and `NewerVersion`
  with this page; keep `vault = None`. `WM_CLOSE` on it quits. "Start fresh" →
  `set_aside` (stamp from `GetLocalTime`) → `goto(Page::Setup)`; on failure show
  the error and stay.
- List toolbar: add **Tags** (main only). Check the search box is still usable at
  560 wide.

Edit page order: title, Platform, Email, Username, Password (+Show), Tags row
(picker button, new-tag field, Add), hint, error, buttons (Save, Cancel, Open
existing when blocked). By the layout constants this is about 520 px, under the
roughly 560 px available at minimum size; the suggestion list overlays and takes
no height. Keep tags to one row. Selected tags, including unsaved ones, live in
`Surface` state until Save. For a damaged account leave Platform blank.

Save flow (`save_account`): read fields → for each shared, changed value, show
the Yes/No/Cancel box **with no vault borrow held** → afterwards confirm the app
is still unlocked and on the same page (auto-lock can fire during the box) → read
the password field → call the core.

New `ui/suggest.rs`:

- The listbox is a sibling of the fields (`LBS_NOTIFY | LBS_NOINTEGRALHEIGHT |
  WS_VSCROLL`), at most about 5 rows, raised with `HWND_TOP`. Add
  `WS_CLIPSIBLINGS` to controls so those underneath do not paint over it.
- Refresh on `EN_CHANGE` / `EN_SETFOCUS`; hide on `EN_KILLFOCUS` unless focus
  moved to the list. Setting text on accept must not reopen it.
- Handle Up, Down, Enter and Esc in the message loop **before**
  `IsDialogMessageW`, only while the list is visible.
- It is destroyed with the page, so lock clears it.

Filter panel: state (`Filter`, open flag) in `ListState`; `refilter` uses
`Filter::matches`. Platform and email are `CBS_DROPDOWNLIST` combos repopulated on
refresh. `lock` resets the state next to `copied` and `ids`. Put the checkable
menu helper in `kit` and share it between filter and edit page.

Icons: use the restyle's icon button style (add `Style::Icon` and update
`Style::of` if it has none) with a Segoe MDL2 Assets font in
`Fonts`: copy U+E8C8, check U+E73E, chevron U+E70D.

Copying: generalise `copy_password` to a kind (password, email, username). The
password still goes through `with_password`; the others pass the account's string
to `clipboard::copy_secret`. Both set `clip_pending` and arm the clipboard timer.
`ListState::copied` becomes `Option<(AccountId, Kind)>`.

### Observability

- New labels: `accounts.platform`, `accounts.email`, `accounts.tags`,
  `meta.tags`; buttons "Copy email", "Copy username", "Tags", "Filter", "Start
  fresh", "Leave", "Open existing".
- `ClipboardWritten` gains `what: &'static str`, worded "`{what}` written, …" so
  "password written" still reads the same.
- New events: `VaultRejected { reason: &'static str }`, `VaultSetAside`.
- No platform, email, username or tag name in any event. Extend the canaries in
  `tests/observe_no_secrets.rs` to all of them.

## Steps

Each step ends with `fmt`, both `clippy` runs, `cargo test` and `cargo win` clean.

1. Core: schema 2, new fields, duplicates, rename scopes; adapt the UI minimally
   (rename to Platform, plain Email field), and `examples/bench.rs`.
2. Core: tags; `query.rs`.
3. Open classification and `set_aside`; Invalid page.
4. Edit page: suggestions, rename prompt, duplicate block, tag row.
5. Rows: two-line layout, copy icons, email/username copy.
6. Tags page.
7. Filter panel.
8. Observability, end-to-end test, docs.

## Testing

Core (`cargo test`):

- every row of the duplicate table, ignoring case and spaces, on add, edit
  (including clearing an email) and bulk rename;
- rename `This` vs `All`, both fields at once, and that a conflict changes
  nothing;
- spelling adoption, and case-only rename;
- tags: persist unused, rename, delete from accounts, limits, damaged registry,
  fixed blob length;
- new plaintext absent from the file bytes; swapped `email`/`username`
  ciphertext rejected;
- open: not a database, empty file, other application, version 1, version 3,
  missing column, busy file not classed as invalid;
- `set_aside` moves the journal and never overwrites;
- `suggest` and `Filter::matches`; row width splitting.
- change tracking: only changed fields get a revision, the list is capped at 15,
  delete leaves a tombstone, tag deletion adds no revision, a damaged history does
  not block the account.

End to end (`tests/e2e/e2e.ps1`, **ask before running it**):

- update the id block and `AddAccount`;
- the pooled-row check counts statics per row (now four, not two);
- `$S_USER` changes from 1 to 8;
- the debug-log section's `password written` pattern should still match;
- add: suggestions by keyboard, duplicate block and Open existing, the rename
  prompt's three answers, tags, each filter, both copy icons and their clearing,
  popup has no filter arrow, invalid file → Start fresh and Leave;
- check the edit page fits at minimum size.

## Impact

- **Security:** email and username can now reach the clipboard, cleared like
  passwords. Suggestion and filter lists put more unwiped copies of emails in
  native controls, as names already are. Start fresh needs no password, but only
  renames.
- **Compatibility:** version 1 vaults are set aside; older builds reject version
  2 with their existing "not a supported vault" message.
- **Dependencies:** none. No network access.

## Documentation updates

Required, in the same change:

| Document | What changes |
|---|---|
| `../../README.md` | Fields, tags, filters, copying, invalid-file screen |
| `../knowledge-base/data-format.md` | Version 2 schema, tag encodings, `meta` key |
| `../knowledge-base/core-api.md` | New methods, types, errors, `query` |
| `../knowledge-base/ui.md` | Pages, ids, slots, suggestion list, filter panel |
| `../knowledge-base/flows.md` | Startup classification, save, copy, lock |
| `../knowledge-base/code-map.md` | `query.rs`, `suggest.rs`, "where is" rows |
| `../knowledge-base/observability.md` | New and changed events |
| `../knowledge-base/invariants.md` | 2 (email is not a password), 8 (app now writes three kinds of value), 12, 17; add both duplicate rules and "never compare passwords" |
| `../knowledge-base/gotchas.md` | Routing trap, journal on rename, end-to-end duplicated values, sync notes for tags |
| `../architecture.md` | Data model, modules, main flows |
| `../security.md` | Visible metadata, clipboard, set-aside files |
| `../design-decisions.md` | The rows of [Decisions](#decisions) |
| `../development.md` | Recipes that mention `name` or the combo routing |
| `../runbook.md` | Symptoms for invalid and newer vaults; restoring a set-aside file |
| `../testing.md` | New coverage and helpers |
| `../gaps/no-change-tracking.md` | Revisions and deletion markers now exist; merging and reload do not |
| `../gaps/no-schema-migration.md` | Still open; say version 1 is set aside, not migrated |

Then set this plan's status to done.
