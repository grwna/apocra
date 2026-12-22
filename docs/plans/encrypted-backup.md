# Encrypted backup export and restore

Status: agreed. Build after [profiles](profiles.md), before
[device sync](device-sync.md); see the [roadmap](roadmap.md).

> **Implementing agent:** updating the docs is part of this task.

## Goal and behaviour

- **Back up:** Settings → Profile → Back up → master password → choose where to
  save `<profile>-YYYY-MM-DD.latchkey-backup`.
- **Restore:** lock screen → Add from backup → choose file → that backup's master
  password → name. It always becomes a **new** profile, never replacing or merging.
- Both need profiles; hide them under `--vault`.
- A backup opens with the master password in use **when it was made**. It does not
  help with a forgotten password; say so on the screen and in the README.

Non-goals: unencrypted export, import from other apps, scheduled backups.

## Design

- A backup is a vault file. Make it with SQLite `VACUUM INTO` a temporary file,
  then rename, so it is consistent while the app runs. Never overwrite without
  confirming.
- **Remove machine-only data** from the copy before it gets its final name, with
  `secure_delete` on. Today there is none; device sync adds `sync_identity` and
  `peers`.
- Restore: validate with the same classification as
  [invalid vault](archive/connected-accounts.md#invalid-vault-file), require a successful
  unlock, then copy into a new profile folder. Never modify the backup file.
- A restored copy of an existing profile is allowed and shares its `vault_id`.
- Backups may land in cloud folders. They are as safe as the master password is
  strong: say so.
- Windows file dialogs, as added by [CSV import](archive/csv-import.md).

## Testing

Round trip, excluded keys absent from the bytes, wrong password, invalid and newer
files, interrupted export leaves no half file, restore never touches existing
profiles.

## Documentation updates

README, runbook (replaces the copy-the-file advice), security, knowledge base.
