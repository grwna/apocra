# Feature plans

One file per feature, written before the code: `docs/plans/<short-name>.md`.
A plan records what will be built and which choices were made, so implementation
does not have to guess. Move lasting decisions into
[../design-decisions.md](../design-decisions.md) once built.

## Plans

[roadmap.md](roadmap.md) lists every plan, its status and the order to build them
in. A new plan must be added there.
Completed plans are moved to `archive/`, as the roadmap describes.

## Template

```markdown
# <Feature>

Status: draft | agreed | deferred | in progress | done

## Goal
What the user can do afterwards, and why.

## Non-goals
What is deliberately left out.

## Design
The approach, with the data and control flow.

## Decisions
| Question | Options considered | Choice | Why |

## Open questions
Anything unresolved, and who decides.

## Impact
- Security: new secrets, new data at rest, new attack surface
- File format: compatibility with existing vaults and older builds
- UI: pages, controls, main window and popup
- Observability: new events
- Dependencies and binary size

## Steps
Small, individually verifiable changes.

## Testing
Unit, observability and end-to-end coverage.
```

## Questions every plan should answer

- Does it add a way for a secret to leave the process, or to be displayed?
- What happens while locked, and if auto-lock fires half way through?
- What happens to vaults made before it, and to older builds opening new ones?
- What happens on crash or power loss?
- What if the stored or received data has been tampered with?
- Does it block the UI thread or wake the app while idle?
- Does it work in both the main window and the popup, at any DPI and theme?
