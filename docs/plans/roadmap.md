# Roadmap: implementation order

Which plan to build next, and how plans affect each other. Read this before
implementing any plan.

## Order

| # | Plan | Status | Needs |
|---|---|---|---|
| 7 | [UI polish and fixes](archive/ui-polish-and-fixes.md) | done | 3, 4, 6 |
| 8 | [Profiles](profiles.md) | agreed | 4, 7 |
| 9 | [New settings](new-settings.md) | agreed | 3, 6, 8 |
| 10 | [Password generator](password-generator.md) | agreed | 4 |
| 11 | [Encrypted backup](encrypted-backup.md) | agreed | 8 |
| 12 | [Device sync](device-sync.md) | deferred | 4, 6, 8 |
| 13 | [Linux app](linux-app.md) | deferred | all above |

Completed plan rows and their historical rationale are in
[archive/roadmap-done.md](archive/roadmap-done.md). Plan numbers remain stable
because later plans refer to them in `Needs`.

Build one plan at a time, in this order. Start the next only when the previous one
is **done**: all steps finished, checks passing, docs updated, and status set in
the plan and its roadmap record. Deferred plans do not start until the owner
asks; a later plan that depends on one remains blocked until that dependency is
done. Change the order only with the owner's agreement.

## Why this order

- **Completed prerequisites:** Connected accounts (4) and Secrets (6) provide
  the data model used by Profiles, Backup and Sync.
- **UI polish and fixes before profiles:** fix the secret crash, page-transition
  flicker/slowness, AAD/brand cleanup, and filter/form UX while there is still
  one vault.
- **Backup before sync:** a way to recover before the riskiest change.
- **Device sync is deferred:** keep it after backup in the order; do not build it
  until the owner asks.
- **Linux last:** it reimplements the screens of everything before it. It is
  **deferred** while the Windows app is being polished: do not build it until the
  owner asks. The platform split remains completed plan 2.

## When a later plan meets an earlier one

- Plans written for today's code name `src/…` and `src/ui/…`. After the split,
  behaviour belongs in `crates/app`, core code in `crates/core`, Windows code in
  `crates/win`.
- After the restyle, follow the [style guide](../style-guide.md) wherever a plan
  describes looks, sizes or the Settings layout, and re-check that pages fit the
  minimum window: sizes in earlier estimates have changed.
- New settings go in a side-navigation section. After the restyle, Profile and
  Sync are sections there too, not buttons on one long page.
- Every plan with a change users can notice adds it to
  [CHANGELOG.md](../../CHANGELOG.md), whether or not its documentation list says
  so ([guide](../knowledge-base/changelog-guide.md)).
- Only [../README.md](../README.md) and `AGENTS.md` link into this folder. When a
  plan updates another doc, state the fact there without linking to the plan.

## While implementing

- Set the status to "in progress" when starting, here and in the plan, and mark
  each step in the plan as it is finished, so another session can resume.
- If the code or an earlier plan's result differs from what a plan assumes, or
  something a plan leaves open changes behaviour, ask the owner.

## Shared resources

Check here and in the [archived reservations](archive/roadmap-done.md#reserved-resources)
before claiming ids, stored data, pages or modules. Record new claims here.

| Plan | Control ids | Stored data | Pages and modules |
|---|---|---|---|
| Today | 1–2, 10–13, 20–22, 30–36, 40–43, 50–54, 60, 70+, 999, 1000+ | schema 1 | – |
| UI polish and fixes | 230–239 | `apocra/v1/` AAD prefix | custom multi-select filter popup; Tags search; Edit scroll |
| Profiles | 120–126 | files under the data directory | Settings section Profile; page RemoveProfile; `profiles` |
| New settings | 176–190 | `Settings` format 2; `UiPrefs` third byte; registry `Run` value | – |
| Password generator | 191–199, 213 | `meta` `generator` | `generate` |
| Encrypted backup | 200–205 | `.latchkey-backup` files | Restore |
| Device sync | 130–155; port 47821 | `meta` `sync_identity`, `peers` | Settings section Sync; pages Pairing, Join, Conflicts; `merge`, `sync` |

## Completed plans

When a plan is done:

1. Set its status to done in the plan, then move its order row to
   [archive/roadmap-done.md](archive/roadmap-done.md).
2. Move lasting decisions into [../design-decisions.md](../design-decisions.md).
3. Move the file to `archive/` and fix every link to it and from it.
4. Keep its row in the shared resources here or in the archived reservations, so
   claimed ids and stored data are not reused.

The completed plan files in `archive/` record what was intended at the time: do
not update them, and trust the code and the other docs over them.

## Adding a plan

1. Write it from the template in [README.md](README.md).
2. Add it to the order above with what it needs and why it goes there.
3. Claim its ids, stored data, pages and modules.
4. Note any behaviour of an earlier plan that it changes, in both plans.
5. If an earlier plan changes during implementation, re-check the later ones.
