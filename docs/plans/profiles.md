# Profiles: several people, one Windows login

Status: agreed. Build after [connected-accounts](archive/connected-accounts.md); see the
[roadmap](roadmap.md).

> **Implementing agent: updating the docs is part of this task.** Follow
> [Documentation updates](#documentation-updates) and
> [docs-maintenance](../knowledge-base/docs-maintenance.md) before reporting done.

## Goal

People sharing one Windows login each keep a private vault. On the lock screen
they pick their name and type their own master password.

## Non-goals

- Sharing or moving accounts between profiles.
- An administrator profile or permissions.
- Protection against someone who copies, deletes or tampers with files, or
  installs a keylogger, on the shared login. Profiles give privacy from casual
  access only. The app and README must say so.
- Restoring removed profiles from inside the app.

## Behaviour

| Area | Behaviour |
|---|---|
| Lock screen (both windows) | Profile dropdown above the password field, preselecting the last unlocked profile. Shown even with one profile |
| Selecting a profile | Clears the password field and error, applies that profile's theme and X button choice to the app |
| Master passwords | Independent. Two profiles may use the same one; nothing checks or reveals this |
| Settings, theme, X button, tags, suggestions, filters | All per profile |
| Switching | Lock, then pick another. Only one profile is ever unlocked |
| Add profile (lock screen, main window) | Name, password, confirmation. Creates, unlocks. Cancel returns |
| First run | The same page without Cancel |
| Names | Trimmed, 1–32 characters, unique ignoring case. Visible before unlocking |
| Rename | Settings → Profile |
| Delete own profile | Settings → Profile → master password, then a confirmation. **Permanent** |
| Forgotten password | Lock screen → Remove profile → type the profile's name. The profile is moved aside, **not erased** |
| After removing or deleting | Lock screen with another profile; first run if none remain |
| Tray popup | Picker and unlock only. Add and remove are in the main window |

### Invalid vault, with profiles

This changes the screen defined in
[connected-accounts](archive/connected-accounts.md#invalid-vault-file), which appears
when the selected profile's file is classified as invalid or newer:

- **Leave** returns to the lock screen with another profile selected. It quits
  only if there is no other profile. The X button still quits.
- **Start fresh** sets the file aside and opens Add profile with the old name
  filled in.

### `--vault` and `--data-dir`

- `--vault <path>` is **single-vault mode**: no picker, no profile management,
  behaviour as before this feature.
- New `--data-dir <path>` moves the profile root (default
  `%APPDATA%\Latchkey`). Tests and development use it so real profiles are never
  touched. `--vault` wins if both are given.

## Design

### On disk

```
<data-dir>\
  last-profile                  # id of the last unlocked profile
  profiles\<id>\name            # UTF-8 display name, not encrypted
  profiles\<id>\vault.db        # an ordinary vault
  removed\<id>-YYYYMMDD-HHMMSS\ # whole profile folder, moved
```

- `<id>` is 16 random hex characters, so renaming never moves files and names need
  no path sanitising.
- **The vault format does not change.** The name sits outside the database so a
  profile with an invalid vault can still be listed.
- A profile is listed if its folder holds a `vault.db`. A missing or bad `name`
  file shows as "Unnamed". A bad `last-profile` selects the first by name.
- Create the `name` file first, then the vault, so an interrupted creation leaves
  only an unlisted folder.
- Existing single vault: if `<data-dir>\vault.db` exists and `profiles\` does not,
  move it (with any `-journal`) into a new profile named "Default".

### Core: new `src/profiles.rs`

Portable and unit tested, with no UI.

```rust
pub struct Profile { pub id: String, pub name: String, pub vault: PathBuf }
pub struct Profiles { root: PathBuf }

fn list(&self) -> Result<Vec<Profile>>          // sorted by name
fn create(&self, name, master) -> Result<(Profile, Vault)>
fn rename(&self, id, name) -> Result<()>
fn delete(&self, id) -> Result<()>              // caller verified the password
fn remove_aside(&self, id, stamp) -> Result<PathBuf>
fn last_used(&self) / set_last_used(&self, id)
fn adopt_single_vault(&self) -> Result<()>
```

- Accept only ids of the expected form, so no path is built from arbitrary text.
- `delete` and `remove_aside` need every connection closed first (Windows).
- Deletion verification: `vault.unlock_request().derive(typed)` on the open vault,
  with the wait cursor; then drop the `Vault`, then delete the folder.
- A failed move or delete leaves the profile listed and shows the error.
- Add `create_with_kdf` support to `create` for fast tests.

### UI

- `App::path` becomes changeable state, together with the mode (single or
  profiles) and the selected profile. `App::vault` stays one `Option<Vault>`.
- Selecting a profile replaces `App::vault` with `Vault::open(..)`, runs
  `apply_theme`, and rebuilds the lock page on **both** windows so they agree.
- **Disable both pickers while unlocking.** The key derived on the worker must be
  applied to the profile it was requested for. Also check the profile id in
  `UnlockDone` and drop a result that does not match.
- The picker is a `CBS_DROPDOWNLIST`. Route its `CBN_SELCHANGE` by id; it must not
  reach the settings handler (see the
  [routing trap](archive/connected-accounts.md#ui-srcui)).
- Pages: `Setup` gains a name field and Cancel (profiles mode); new
  `Page::RemoveProfile` (type the name).
- Settings gets a **Profile** section in the side navigation added by
  [restyle](archive/restyle.md), holding rename and delete. Hidden under `--vault`.
- Control ids: 120 picker, 121 add, 122 remove, 123 name field, 124 Profile
  navigation item, 125 rename, 126 delete.
- Single instance: in profiles mode, derive the mutex name from the data
  directory.
- Set `last-profile` after each successful unlock.

### Observability

Events for profile selected, created, renamed, deleted and removed, carrying no
name. Logged paths contain only the random id. Add a profile name canary to
`tests/observe_no_secrets.rs`.

## Steps

1. `profiles.rs` with tests.
2. `--data-dir`, mode selection, startup, adoption of a single vault.
3. Picker on the lock screen; switching; theme.
4. Add profile and first run.
5. Profile section (rename, delete) and the Remove profile page.
6. Invalid-vault changes.
7. Observability, end-to-end tests, docs.

## Testing

- Core: listing with broken folders and names, name rules, create interrupted,
  adoption (including journal), remove never overwrites, delete removes only that
  profile, bad ids refused.
- End to end (**ask before running**): existing sections keep using `--vault`. Add
  a section using `--data-dir` in the temporary folder: two profiles, switching,
  isolation of accounts and settings, popup picker, same password on both, delete
  with wrong and right password, remove by name, invalid profile with another
  available.

## Risks to state in the docs

- Anyone at the lock screen can remove any profile. It is reversible by moving the
  folder back from `removed\`, but only by hand.
- Profile names and the number of profiles are visible.
- Permanent deletion does not guarantee erasure from the disk.
- Running `--vault` on a profile's file while the app is open lets two processes
  use it.

## Documentation updates

| Document | What changes |
|---|---|
| `../../README.md` | Profiles, their limits, `--data-dir`, default location, and the [no-recovery note](#no-recovery-must-be-in-the-readme) |
| `../architecture.md` | `profiles` module, state, startup |
| `../security.md` | Shared-login threat model, visible metadata, risks above |
| `../design-decisions.md` | Name picker over password-only; folder per profile; name outside the vault |
| `../runbook.md` | Locations, restoring a removed profile, backup of all profiles |
| `../development.md`, `../testing.md` | `--data-dir` for development and tests |
| `../knowledge-base/` | code-map, core-api, data-format, flows, ui, invariants, gotchas, observability |
| [roadmap](roadmap.md) | Status |

## No recovery: must be in the README

**Required.** The project README must say this plainly, in its own section about
forgotten passwords, not only as a line under Limits:

- A forgotten master password **cannot be recovered or reset** by anyone. There is
  no recovery key.
- **Remove profile** on the lock screen does not recover anything. It moves the
  profile aside so you can start again with an empty one.
- The moved folder is in `removed\` under the data directory. If the password is
  remembered later, moving the folder back into `profiles\` restores it.
- **Delete** from a profile's own Settings is permanent.

Restoring by hand can leave two profiles with the same name. The app must still
list and open both.

A recovery key was considered and declined.

## Why a name picker and not the password alone

With the password alone, creating one would have to refuse passwords already in
use (revealing that they open another vault), every guess would be tried against
everyone, a forgotten profile could not be identified, and unlocking would cost
one key derivation per profile.
