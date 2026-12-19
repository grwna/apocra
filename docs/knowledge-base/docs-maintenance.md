# When code changes need doc changes

Paths are relative to `docs/`. "KB" means `knowledge-base/`.

## The test

Update the docs if someone relying on them would now be **wrong**, or would be
**missing something they need** to use or change the code safely.

## By kind of change

| Change | Update |
|---|---|
| File or module added, removed, renamed or re-purposed | KB/code-map, architecture |
| Function or type named in the docs renamed or moved | search `docs/` for the name |
| Public API of the core (`Vault`, `Settings`, `Error`, `SecretBuf`, `crypto`) | KB/core-api |
| Schema, `meta` key, encoding, AAD string, blob layout | KB/data-format, security; agree a design first |
| Algorithm, KDF cost, key handling, where secrets live or when wiped | security, design-decisions, KB/invariants |
| New data stored unencrypted, or new way data leaves the process | security, KB/invariants, design-decisions |
| New or changed setting, preference or default | KB/core-api, KB/data-format, `../README.md` |
| New page, control id, window message or timer | KB/ui |
| Order or behaviour of startup, unlock, copy, lock, quit | KB/flows, architecture |
| New or changed event, sink or log wording | KB/observability, runbook sample |
| Module boundary or threading model | architecture, design-decisions, KB/invariants |
| Command-line option | runbook, `../README.md` |
| Versioning, release workflow, published files | releasing |
| Anything a user of a release would notice | `../CHANGELOG.md`, following KB/changelog-guide |
| Build flags, toolchain, dependencies | runbook, development, KB/code-map |
| Test layout, helpers, commands or end-to-end prerequisites | testing |
| A procedure for adding things has new or fewer steps | development recipes |
| Colours, fonts, sizes or how a component looks or behaves | design-guide (update its status once implemented) |
| A choice a future reader might question | design-decisions |
| A non-obvious trap discovered | KB/gotchas |
| A problem found but not fixed | new file in gaps/ |
| A gap fixed | delete its file and its row in gaps/README; search for mentions |

## Usually no doc change

- Refactoring inside a function, with the same behaviour and names.
- Formatting, lint fixes, comment wording.
- A bug fix that makes the code do what the docs already say.
- Added tests that use existing patterns.
- Dependency patch updates with no behaviour or setup change.
- Visual fixes that bring the app in line with the design guide.

## How to write it

- State what is true now. Git holds the history.
- Refer to files and symbols, never line numbers.
- Put each fact in one place and link to it. Guides give reasons and procedures;
  the knowledge base gives facts.
- Say how you know: mark anything not run or not reproduced as such.
- Remove text that is no longer true rather than adding a correction beside it.
- A new document must be linked from its folder's `README.md`.
