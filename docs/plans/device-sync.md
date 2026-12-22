# Device sync: PC to PC on the local network

Status: **deferred**; do not build until the owner asks. It depends on
[connected accounts](connected-accounts.md), [secrets](secrets.md) and
[profiles](profiles.md); see the [roadmap](roadmap.md).

> **Implementing agent: updating the docs is part of this task**, including the
> [notes the owner asked for](#required-notes-for-users). This is the app's first
> network code. Treat every byte received as hostile.

## Goal

The same profile on two or more PCs can be brought up to date directly
over the local network, when the user asks, with no server.

## Non-goals

- Automatic or background sync.
- Merging profiles that were created separately.
- Phones, macOS, sync across the internet, cloud folders.
- Syncing Settings, theme, X button choice or profile names.
- Removing a profile on other PCs.
- Erasing data from a lost PC.

Windows and Linux PCs must be able to sync with each other. The protocol and merge
code stay portable; the Linux screens come with the [Linux app](linux-app.md),
which is deferred, so build and test Windows to Windows for now.

## Behaviour

### Adding a profile to a second PC

1. **PC A**, profile unlocked: Settings → Sync → **Add another PC**. It shows an
   8-digit one-time code and its network address, and starts listening.
2. **PC B**, lock screen: **Add from another PC**. Enter the code. PC A is found
   automatically, or by typing the address.
3. **PC A** shows "Allow *PC-B* to get a copy of *profile*?" Allow or Deny.
4. **PC B** asks for the profile's master password. The profile is saved only if
   it opens the received vault.

The code works once. A wrong code, Deny, leaving the page or 2 minutes ends it.

The result on PC B is always a **new** profile. If the name is taken, ask for
another. An existing profile on PC B is never combined with it. If PC B already
has a copy of this vault, create nothing and point the user to
[pairing two existing copies](#pairing-two-pcs-that-already-have-the-profile).

### Pairing two PCs that already have the profile

So that PCs added from the same PC can sync with each other, including after it is
lost. No accounts are copied during pairing.

1. Unlock the profile on both PCs.
2. On one: Sync → **Pair a PC**. It shows a code and listens.
3. On the other: Sync → **Enter a code**.
4. The first shows "Allow *PC-C* to sync *profile*?" Allow or Deny.

Both then list each other as paired. Each must prove it holds the same vault key,
without sending it; otherwise pairing is refused, so this can never combine
separately created profiles. The code rules are the same as above. A PC that was
removed can be paired again this way. If the two are already paired, the keys are
replaced.

### Syncing

1. Unlock the same profile on both PCs.
2. On one, open Sync and press **Wait for the other PC**.
3. On the other, press **Sync now** and choose the waiting PC.

Both show progress and cannot be edited until it finishes. Conflicts are resolved
on the PC that pressed Sync now. A summary then lists how many accounts were
added, changed, deleted and kept (accounts and secrets). Locking, auto-lock, leaving the page or a
network error ends the session; syncing again is always safe.

Only paired PCs can sync. Three or more PCs are handled pair by pair; changes
travel onwards through later syncs. Not every PC has to be paired with every
other. The Sync page lists paired PCs, each with
**Remove**, which stops this PC accepting it. The other PC keeps its copy.

### What syncs

Accounts, [secrets](secrets.md), deletions, tags and the master password. After a password change
arrives, say so: the next unlock on this PC needs the new password.

### Merging

| Situation | Result |
|---|---|
| Account or tag on one side only | Copied |
| A field changed on one side | Taken |
| Different fields of an account changed on each side | Both taken |
| Same field changed on both (platform, email, username, tags) | User chooses |
| Password changed on both | User chooses, with a copy button for each. Never compared or displayed, even if they might be equal |
| Deleted on one, untouched on the other | Deleted |
| Deleted on one, edited on the other | Kept, and listed in the summary |
| Secrets: name, key, value with level, tags | As for account fields. A conflicting value is never compared; offer a copy button for each and show the level of each. Secrets have no duplicate rule |
| Tag renamed on both | User chooses |
| Tag deleted on one, renamed on the other | Deleted |
| Two tags with the same name, created separately | Become one |
| Result breaks a duplicate rule | User picks which account to keep; the other is deleted. Copy buttons help compare. Cancel to edit one by hand first |
| Master password changed on both | User picks one and types it to prove they know it |

Cancel on the conflict screen changes nothing on either PC. A limit on tags that
is exceeded only because of a merge is allowed; further additions are blocked.

## Design

### Merge (`src/merge.rs`, pure and portable)

Uses the Histories from
[connected accounts](connected-accounts.md#change-tracking). For one field, with
local `A` and remote `B`:

1. Same current revision: nothing to do.
2. `A.current` is among `B`'s earlier revisions: take `B`.
3. `B.current` is among `A`'s earlier revisions: keep `A`.
4. Otherwise both changed. If the values are equal (never applies to passwords or
   secret values of level Secret),
   keep the smaller revision and combine both Histories. If not, conflict.

A resolved conflict gets a new revision whose earlier list combines **both whole
Histories**, the two former current revisions first, so the choice spreads without
being asked again. Keeping only those two would raise a false conflict on a third
PC still holding an older value. A history too
short to show the link produces a question, never a silent overwrite.

The same rules apply to secrets, using their own Histories and tombstones. A live
account or secret against a tombstone:

- the entry's survived list has the delete revision → keep it;
- every field's current revision appears in the tombstone's History for that
  field → delete;
- otherwise keep it, add the delete revision to its survived list, drop the
  tombstone and report it.

Two tombstones: keep the smaller delete revision. Compare tag sets after removing
deleted tag ids, and rewrite ids of merged tags without new revisions. Merge must
be deterministic, idempotent and give the same result whichever side starts.

### Security

| Step | Mechanism |
|---|---|
| Pairing | PAKE (SPAKE2) on the 8-digit code, then a channel keyed by its result. The code cannot be guessed offline from captured traffic |
| Pairing also exchanges | each side's long-term Noise public key and computer name |
| Pairing existing copies | the same PAKE channel, then a mutual proof of the vault key bound to that channel's transcript (so it cannot be replayed or relayed), before any keys are stored. Nothing else from the vault is sent |
| Sync | `Noise_KKpsk0_25519_ChaChaPoly_BLAKE2s`: both static keys, plus a pre-shared key derived from the vault key with a fixed context string |
| Stored | new `meta` keys `sync_identity` (own key pair) and `peers`, sealed with the vault key, each with its own AAD field. Never sent to anyone |

- Listen only while a Sync or pairing page is open; stop on lock, leave or quit.
- Accept only private and link-local addresses.
- One session at a time. Time out idle sessions and cap message size (16 MiB) and
  record counts before allocating.
- Before a handshake succeeds, send nothing about the profile. Discovery replies
  carry a port and a random peer id, never a profile name.
- Rows are sent as their stored ciphertext. **Every received blob must
  authenticate under the vault key and its AAD before anything is written.** A
  failure rejects the whole session.
- Refuse a different `vault_id`, protocol version or schema version, saying which.
- Pairing that adds a profile sends the wrapped vault key, so someone who learns the code and is
  allowed can guess the password offline. The Allow prompt is the defence; do not
  remove it.

Dependencies to add: `snow` (Noise) and a SPAKE2 implementation such as
`spake2`. **Check their maintenance and audit status before adding them, and tell
the owner what you find.** If SPAKE2 is unsuitable, propose another PAKE. Do not
replace it with a key derived from the code alone.

### Network

- Fixed port 47821: UDP broadcast for discovery, TCP for sessions. Manual address
  entry when broadcast is blocked.
- Windows Firewall will prompt on first listen, and may need an administrator.
  Explain this on the page before listening. Do not edit firewall rules.
- Portable code with `std::net` so protocol tests run over loopback on Linux.

### Session

1. Handshake; exchange versions and `vault_id`.
2. The waiting side sends a snapshot: header (`salt`, `kdf`, `wrapped_key`,
   `key_history`), accounts, secrets, tombstones of both, tag registry.
3. The other side merges in memory and asks the user about conflicts.
4. It sends the merged records back. The waiting side merges them with its own
   and applies the result in one transaction, then acknowledges.
5. The initiating side applies the same result in one transaction.

A break between 4 and 5 leaves one side ahead; the next sync brings them
together. No record is applied partially.

### Modules and UI

| Where | What |
|---|---|
| `src/merge.rs` | rules above |
| `src/sync/` | message encoding, pairing, Noise session, discovery |
| `src/vault.rs` | `snapshot()`, `apply(merged)`, peers and identity; reload the account list and wipe the plaintext cache after applying |
| `src/profiles.rs` | create a profile from a received snapshot, via a temporary file and rename |
| `src/ui/sync.rs` | worker thread for sockets, results posted to the UI thread as unlock does; the `Vault` stays on the UI thread |

- **Sync** is a section in the Settings side navigation, after Profile.
- New pages, main window only: Pairing (shows code), Join, Conflicts.
- **Add from another PC** sits beside Add profile on the lock screen.
- The Conflicts page shows one conflict at a time with "3 of 5", so it needs no
  scrolling.
- Control ids 130–155.
- Sync needs profiles mode; hide it under `--vault`.
- Network activity never counts as user activity for auto-lock.

### Observability

Events for listening, connected, handshake result, records sent and received,
conflicts and end, carrying only counts, sizes and fixed labels. No addresses,
computer names, codes or keys. Extend the canary test.

Add `sync_identity` and `peers` to the data that
[encrypted backup](encrypted-backup.md) removes from a backup, with a test.

## Required notes for users

The owner asked for these. Put them in the project README, and in
`../design-decisions.md` where a reason is given.

1. **Sync is manual, on purpose.** Without a server, automatic sync works poorly:
   each PC would have to listen all the time, and both would have to be on,
   reachable and unlocked at the same moment.
2. **Profiles are not merged.** A synced profile always starts as a copy. Two
   profiles created separately stay separate; move accounts over by hand.
3. Removing or deleting a profile affects only that PC.
4. Removing a paired PC or losing one does not erase its copy. Change the master
   password, and the important website passwords.
5. PCs on the same network only (Windows, and Linux once that app exists), and
   the firewall prompt.

## Steps

1. `merge.rs` with tests. No networking yet.
2. `snapshot` and `apply` on `Vault`, tested by merging two temporary vaults.
3. Protocol, Noise session and discovery, tested over loopback.
4. Pairing, both kinds, and joining.
5. Sync page and session.
6. Conflicts page.
7. Observability, end-to-end coverage, docs.

## Testing

- Every row of the merging table, for accounts and secrets, in both directions, applied twice, and with
  three copies synced in different orders.
- Truncated histories ask rather than overwrite.
- After resolving a conflict, syncing with a third copy that still holds the
  original value asks nothing.
- Pairing existing copies: succeeds with the same vault, is refused for another
  vault or a wrong code, sends no vault data, and lets two PCs added from a third
  sync without it. Re-pairing a removed PC works.
- Tampered, oversized, truncated and replayed messages; wrong code; second use of
  a code; unpaired or removed peer; wrong vault; version mismatch.
- Nothing readable in captured loopback traffic.
- Session cut at each step leaves both vaults valid and a retry converges.
- Real network test on two PCs, by hand: discovery, manual address, firewall.
  Report it as not done if only one machine was available.
- Ask before running the end-to-end test.

## Documentation updates

All of `../architecture.md`, `../security.md` (network threat model),
`../design-decisions.md`, `../runbook.md` (firewall, connection problems),
`../testing.md`, `../../README.md`, and the knowledge base. In
[invariants](../knowledge-base/invariants.md), replace "No network access" with:
network use only during pairing or sync the user started, on the local network,
with nothing applied unless it authenticates. Delete
`../gaps/no-change-tracking.md` and its links, and update the roadmap.
