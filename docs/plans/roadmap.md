# Roadmap: implementation order

Which plan to build next, and how plans affect each other. Read this before
implementing any plan.

## Order

| # | Plan | Status | Needs |
|---|---|---|---|
| 1 | [Automated checks](automated-checks.md) | agreed | – |
| 2 | [Platform split](platform-split.md) | agreed | 1 |
| 3 | [Restyle](restyle.md) | agreed | 2 |
| 4 | [Connected accounts](connected-accounts.md) | agreed | 3 |
| 5 | [CSV import](csv-import.md) | agreed | 4 |
| 6 | [Secrets](secrets.md) | agreed | 4 |
| 7 | [Profiles](profiles.md) | agreed | 4 |
| 8 | [New settings](new-settings.md) | agreed | 3, 6, 7 |
| 9 | [Password generator](password-generator.md) | agreed | 4 |
| 10 | [Encrypted backup](encrypted-backup.md) | agreed | 7 |
| 11 | [Device sync](device-sync.md) | agreed | 4, 6, 7 |
| 12 | [Linux app](linux-app.md) | deferred | all above |

Build one plan at a time, in this order. Start the next only when the previous one
is **done**: all steps finished, checks passing, docs updated, status set here and
in the plan. Change the order only with the owner's agreement.

## Why this order

- **Checks and split first:** later plans change much UI code, and shared
  behaviour should land in one place.
- **Restyle before features,** so new screens are built once in the new style.
- **Connected accounts before profiles:** one vault is simpler while the file
  format changes.
- **CSV import right after connected accounts:** it writes their fields, and is
  small.
- **Secrets before profiles:** its tables arrive with connected accounts, and
  backup and sync must cover it.
- **Backup before sync:** a way to recover before the riskiest change.
- **Linux last:** it reimplements the screens of everything before it. It is
  **deferred** while the Windows app is being polished: do not build it until the
  owner asks. The platform split stays at step 2.

## When a later plan meets an earlier one

- Plans written for today's code name `src/…` and `src/ui/…`. After the split,
  behaviour belongs in `crates/app`, core code in `crates/core`, Windows code in
  `crates/win`.
- After the restyle, follow the [design guide](../design-guide.md) wherever a plan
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

Check before claiming one, and record it here.

| Plan | Control ids | Stored data | Pages and modules |
|---|---|---|---|
| Today | 1–2, 10–13, 20–22, 30–36, 40–43, 50–54, 60, 70+, 999, 1000+ | schema 1 | – |
| Restyle | 160–175 | – | Settings sections |
| Connected accounts | 37–38, 44–48, 61, 80–83, 90–91, 100–103; row slots 5–8 | schema 2; `meta` `tags`, `key_history` | Invalid, Tags; `query`, `suggest` |
| CSV import | 206–212 | – | Import; `import` |
| Secrets | 217–224; row slot 9 | tables created by connected accounts | EditSecret; list tabs |
| Profiles | 120–126 | files under the data directory | Settings section Profile; page RemoveProfile; `profiles` |
| New settings | 176–190 | `Settings` format 2; `UiPrefs` third and fourth bytes; registry `Run` value | – |
| Password generator | 191–199, 213 | `meta` `generator` | `generate` |
| Encrypted backup | 200–205 | `.latchkey-backup` files | Restore |
| Device sync | 130–155; port 47821 | `meta` `sync_identity`, `peers` | Settings section Sync; pages Pairing, Join, Conflicts; `merge`, `sync` |

## Completed plans

When a plan is done:

1. Set its status to done, in the plan and in the order table.
2. Move lasting decisions into [../design-decisions.md](../design-decisions.md).
3. Move the file to `archive/` and fix every link to it and from it.
4. Keep its row in the order table and in shared resources, so claimed ids and
   stored data are not reused.

`archive/` holds completed plans only. They record what was intended at the time:
do not update them, and trust the code and the other docs over them.

## Adding a plan

1. Write it from the template in [README.md](README.md).
2. Add it to the order above with what it needs and why it goes there.
3. Claim its ids, stored data, pages and modules.
4. Note any behaviour of an earlier plan that it changes, in both plans.
5. If an earlier plan changes during implementation, re-check the later ones.
