# AGENTS.md

Latchkey is an offline password manager for Windows: a portable Rust core
(`src/`) and a Win32 front end (`src/ui/`), cross-compiled from WSL.

## Before you work

1. Read [docs/knowledge-base/agent-guide.md](docs/knowledge-base/agent-guide.md),
   then only the knowledge-base files your task needs.
2. Before editing code, check
   [invariants](docs/knowledge-base/invariants.md) and
   [gotchas](docs/knowledge-base/gotchas.md).
3. Check [docs/gaps/](docs/gaps/README.md) for known problems in the area.

## Implementing a plan

Read [docs/plans/roadmap.md](docs/plans/roadmap.md) first and follow its order.
When a plan is finished, follow the roadmap's "Completed plans" steps. A new
non-trivial feature gets a plan there before any code.

## Update the docs with the code (required)

Do this as part of the same task, without being asked. A change is not finished
until the docs match it.

1. Before reporting a task as done, go through the diff against
   [docs-maintenance.md](docs/knowledge-base/docs-maintenance.md).
2. Update every document it names for the kinds of change you made.
3. If users would notice the change, add it to [CHANGELOG.md](CHANGELOG.md)
   following the [changelog guide](docs/knowledge-base/changelog-guide.md).
4. In your final report, list the docs you updated, or say that none needed it
   and why.
5. If you find a gap or a wrong statement in the docs, fix the statement, or add
   a file to `docs/gaps/`, even if it is outside your task. Do not fix unrelated
   code without asking.

## Commands

```sh
cargo fmt --check
cargo clippy --all-targets
cargo clippy --all-targets --target x86_64-pc-windows-gnu   # lints src/ui
cargo test                                                  # does not compile src/ui
cargo win                                                   # Windows release build
```

## Safety rules

- Never weaken a security property to make something work; raise it instead.
- Do not change stored formats or AAD strings without a migration plan.
- Do not run `tests/e2e/run.sh` without asking: it takes over the desktop and uses
  the real clipboard.
- Never run the app against the default vault; pass `--vault <temporary path>`.
- Ask before adding a dependency or anything that uses the network.
