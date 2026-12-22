# Completed roadmap items

Completed plan rows moved from [the active roadmap](../roadmap.md). Plan numbers
remain stable because later plans refer to them in `Needs`.

| # | Plan | Status | Needs |
|---|---|---|---|
| 1 | [Automated checks](automated-checks.md) | done | – |
| 2 | [Platform split](platform-split.md) | done | 1 |
| 3 | [Restyle](restyle.md) | done | 2 |
| 4 | [Connected accounts](connected-accounts.md) | done | 3 |
| 5 | [CSV import](csv-import.md) | done | 4 |
| 6 | [Secrets](secrets.md) | done | 4 |

## Why these plans were ordered this way

- **Automated checks and platform split first:** later work changes much UI code,
  so shared behaviour needed to land in one place.
- **Restyle before features:** new screens could then be built once in the new
  style.
- **Connected accounts before profiles:** one vault was simpler while the file
  format changed.
- **CSV import right after connected accounts:** it writes their fields and is
  small.
- **Secrets before profiles:** their tables arrived with connected accounts,
  and backup and sync must cover them.

## Reserved resources

These resources remain claimed; check them before assigning ids, stored data,
pages or modules to a new plan.

| Plan | Control ids | Stored data | Pages and modules |
|---|---|---|---|
| Restyle | 160–175 | – | Settings sections |
| Connected accounts | 37–38, 44–48, 61, 80–83, 90–91, 100–103; row slots 5–8 | schema 2; `meta` `tags`, `key_history` | Invalid, Tags; `query`, `suggest` |
| CSV import | 206–212 | – | Import; `import` |
| Secrets | 217–224; row slot 9 | tables created by connected accounts | EditSecret; list tabs |
