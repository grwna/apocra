# Automated checks: CI and git hooks

Status: done (local checks and hooks verified; remote CI run awaits push). Build first; see the [roadmap](../roadmap.md).

> **Implementing agent:** updating the docs is part of this task. See
> [Documentation updates](#documentation-updates).

## Goal

Formatting, lint, test and Windows build problems are caught before they are
pushed, and again on GitHub. Tests under `src/ui` run automatically.

Closes the gaps for missing checks before release and UI tests not run
automatically.

## Non-goals

- Running the end-to-end test in CI or in a hook. It needs an interactive desktop,
  uses the real clipboard and takes minutes.
- Changing application code.

## Design

### One script: `tools/check.sh`

CI and hooks both call it, so the commands are written once.

| Mode | Runs |
|---|---|
| `tools/check.sh fmt` | `cargo fmt --check` |
| `tools/check.sh all` | fmt; `cargo clippy --all-targets -- -D warnings`, natively and for `x86_64-pc-windows-gnu`; `cargo test --locked`; `cargo win --locked` |

Stop at the first failure and say which command failed. If the Windows target or
mingw-w64 is missing, fail with the install instructions rather than skipping.

Do not set `RUSTFLAGS=-D warnings`: it could turn the known
[linker warning](../../gaps/linker-warning.md) into a build failure.

### Git hooks: `.githooks/` (tracked)

| Hook | Does |
|---|---|
| `pre-commit` | `tools/check.sh fmt` |
| `pre-push` | `tools/check.sh all`, then warns (does not block) if the pushed commits change `src/` but nothing in `docs/` |

- Enabled once per clone: `git config core.hooksPath .githooks`.
- Scripts must be executable and use LF line endings.
- They check the working tree, not only what is committed.
- `git commit --no-verify` and `git push --no-verify` skip them, so CI remains
  the check that counts.

### CI: `.github/workflows/ci.yml`

Triggers: `pull_request`, `push` to `main`, and `workflow_call`.

| Job | Runner | Steps |
|---|---|---|
| `linux` | `ubuntu-24.04` | install mingw-w64 and Rust with the Windows target, `tools/check.sh all` |
| `windows` | `windows-latest` | `cargo test --locked --target x86_64-pc-windows-gnu`, which compiles and runs the `src/ui` tests |

- Follow `release.yml`: `permissions: contents: read`, actions pinned by commit,
  `persist-credentials: false`, the same Rust version.
- `release.yml` calls this workflow and makes its release job depend on it,
  replacing its own test step.
- The Windows job has not been tried. First confirm that the runner's mingw
  toolchain builds bundled SQLite and the resources. If it cannot, use the runner's
  default MSVC target and record that it differs from the release target.

Making the jobs required for merging is a GitHub repository setting, which the
owner does by hand.

## Steps

1. `tools/check.sh`; confirm it passes locally. (Done locally.)
2. Hooks; confirm a badly formatted file blocks a commit. (Done locally.)
3. `ci.yml`; confirm both jobs pass, and that the Windows job lists the
   `ui::list` tests. (Written; pending the first remote CI run.)
4. Connect `release.yml`. (Done; pending the first remote CI run.)
5. Docs. (Done.)

Steps 3 and 4 need a push to GitHub. Ask the owner before pushing, and do not push
a `v*` tag to test, as that publishes a release.

## Documentation updates

| Document | What changes |
|---|---|
| `../development.md` | Enabling hooks, `tools/check.sh`, checklist |
| `../testing.md` | CI section; UI tests now run on Windows in CI |
| `../releasing.md` | Release now depends on CI |
| `../../AGENTS.md` | Use `tools/check.sh`; never use `--no-verify` without asking |
| `../knowledge-base/` | code-map, agent-guide (verification), gotchas (remove the no-CI lines) |
| `../gaps/` | Delete the two closed gaps and their rows; remove links to them, including in the roadmap |
