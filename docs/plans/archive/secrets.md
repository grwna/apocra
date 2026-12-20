# Secrets: development credentials and key–value pairs

Status: done (interactive Windows visual checks await owner). Build after [CSV import](csv-import.md), before
[profiles](../profiles.md); see the [roadmap](../roadmap.md). Its tables are created by
[connected accounts](connected-accounts.md#secret-tables).

> **Implementing agent:** updating the docs and the changelog is part of this task.

## Goal

Keep API keys, tokens and other development values in the vault instead of in a
text file, and copy them quickly.

## Non-goals

- Multi-line values, so private keys and certificate files cannot be stored.
- Several values in one entry, notes, "Copy all", importing or generating secrets.
- Command-line access or injecting values into programs.

## Behaviour

### Entries

| Field | Required | Limit |
|---|---|---|
| Name, such as "GitHub API token" | yes | 100 characters, trimmed |
| Key, such as `GITHUB_TOKEN` | no | 100 characters, trimmed |
| Value, one line | yes | 4096 characters, kept exactly |
| Level | yes, default **Secret** | |
| Tags | no | as for accounts, from the same list |

Nothing is deduplicated.

| Level | In the list | Reveal |
|---|---|---|
| Visible | value shown | – |
| Hidden | masked | **Show**, main window only |
| Secret | masked | never; copy only |

All levels are encrypted in the file. Raising the level is always allowed.
**Changing away from Secret requires typing a new value**, so someone at an
unlocked app cannot reveal it by switching levels.

A pasted value containing a line break is **rejected with a message**. A
single-line edit control would otherwise silently keep only the first line.

### Screens

- **Accounts | Secrets** tabs above the list, in the main window and tray popup.
  The last tab is kept until the app quits. Add, search and the empty message
  follow the tab.
- Row: name, then `key · value` (masked as `••••••••`, always that length).
  Buttons: Copy, Edit, Delete; Show/Hide on Hidden rows. Popup: Copy only.
- A shown value is masked again on pressing Hide, after 30 seconds, on leaving the
  page, on lock and when the window hides.
- Edit page: name, key, value (masked, with Show for what is being typed), level as
  a segmented control, tags. A blank value keeps the stored one.
- Search matches name, key and Visible values. The tag filter applies; platform and
  email filters appear only on Accounts.
- The Tags page counts both kinds, and deleting a tag removes it from both.
- Copying is handled like a password: excluded from clipboard history, cleared
  after the delay, on lock and on quit. This applies to every level.

## Decisions

| Question | Choice | Why |
|---|---|---|
| Shape | One value per entry, optional key | Simple, one press to copy |
| Levels | Visible, Hidden, Secret | Like the variables and secrets in Vercel and GitHub |
| Multi-line | No | Not needed by the owner |
| Level storage | Sealed together with the value | Someone editing the file cannot turn a Secret into a Visible one |

## Design

- **Storage:** the `secrets` and `deleted_secrets` tables. `value` seals
  `[level u8: 0 visible, 1 hidden, 2 secret][UTF-8 value]`. An unknown level is
  treated as Secret.
- **Memory:** names, keys and Visible values are held like usernames. At unlock,
  each value is opened into a `SecretBuf` to read its level and wiped at once
  unless Visible. Hidden and Secret values are decrypted only to copy or show.
- **Names in code:** call the type `SecretEntry`, so it is not confused with
  `secret.rs` and `SecretBuf`, which are about memory.
- **Core:** `delete_tag` also rewrites secrets. The cached plaintext is keyed by
  kind and id, and editing or deleting its entry wipes it. `add_secret`, `update_secret`, `delete_secret` (tombstone),
  `with_secret(id, now_ms, f)`, sharing the single plaintext cache with passwords,
  and `reveal(id)`, which returns an error for Secret. The level rule is enforced
  in the core, not only in the UI.
- **Change tracking:** Histories for name, key, value (with its level, as one
  field) and tags, as for accounts.
- **UI:** ids 217 and 218 the two tabs, 219 name, 220 key, 221 value, 222–224 the
  levels; reuse Show and the tag controls of the account edit page. **Add 221 to
  `SECRET_FIELDS`.** Page `EditSecret`. The tabs follow the design guide's
  navigation style and are built here: restyle does not build them. Rows reuse the
  list pool, with slot 9 for Show.
- A shown value is also masked when its row scrolls out of view. Long values are
  ellipsised; Copy gives the whole value.
- **Observability:** the same kinds of event as accounts, with labels
  `secrets.value` and so on. No name, key or value.

## Impact

- **Security:** Visible and shown values are in controls that other programs can
  read, and shoulder surfers can see them. Passwords and Secret values are still
  never displayed, though anyone at an unlocked app can copy one and paste it
  elsewhere. A copied value is only protected until it is pasted elsewhere.
- **File format:** none beyond connected accounts. **Dependencies:** none.

## Testing

Core: level rules including the refused downgrade, `reveal` refused for Secret,
altered or swapped blobs, unknown level, persistence, tag deletion, tombstones,
nothing in the file or log. UI: both tabs, popup, show and re-mask, rejected
multi-line paste, clipboard clearing. Ask before the end-to-end run.

## Documentation updates

`../../README.md`, changelog, `../security.md`, `../architecture.md`,
`../design-guide.md` (list tabs), `../design-decisions.md`, and the knowledge base
(core-api, data-format, ui, flows, invariants, observability).
