# Guide for AI agents

## How to navigate

1. Read [README.md](README.md) here, then only the file that matches your task.
2. Use [code-map.md](code-map.md) to find the file and symbol, then read the
   source. Search by symbol name.
3. Before editing, check [invariants.md](invariants.md) and
   [gotchas.md](gotchas.md).
4. For procedures, follow the recipes in [../development.md](../development.md).

The source is the truth. If these documents disagree with it, follow the code and
fix the document.

| Task | Read | Then open |
|---|---|---|
| Storage, encryption, accounts | core-api, data-format, invariants | `crates/core/src/vault.rs`, `crates/core/src/crypto.rs` |
| Shared app logic, timers, lock, copy | flows, invariants | `crates/app/src/controller.rs`, `crates/app/src/platform.rs` |
| A setting or preference | development recipes, data-format | `crates/core/src/settings.rs`, `crates/app/src/presets.rs`, `crates/win/src/ui/pages.rs` |
| A screen or control | ui, gotchas | `crates/app/src/page.rs`, `crates/win/src/ui/pages.rs`, `crates/win/src/ui/app.rs` |
| The account list | ui | `crates/app/src/filter.rs`, `crates/win/src/ui/list.rs` |
| Copy, clipboard, timers | flows | `crates/app/src/controller.rs`, `crates/win/src/ui/app.rs`, `crates/win/src/ui/clipboard.rs` |
| Debug log | observability | `crates/core/src/observe/` |
| Tests | ../testing.md | `crates/core/tests/`, test modules |
| Build or release | ../runbook.md, ../releasing.md | `.cargo/config.toml`, `.github/workflows/release.yml` |

`crates/core/src/vault.rs` is over half tests: the code ends at `mod tests`.
`tests/e2e/e2e.ps1` is long; search for the section's `Write-Output '...'` heading.

## Verifying your work

```sh
tools/check.sh all
```

`tools/check.sh fmt` runs only `cargo fmt --check`. The `all` mode runs both
`clippy` commands, `cargo test --locked` and `cargo win --locked`, stopping at the
first failure.

A native build does not compile `crates/win/src/ui`, so passing `cargo test` says
nothing about UI code. CI runs the Windows tests in its `windows` job. Locally,
Windows-only unit tests need `cargo win-test` and then running the printed
executable.

Do **not** run `tests/e2e/run.sh` without asking: it opens windows on the user's
desktop, takes about four minutes and uses their real clipboard. Do not launch the
app against the default vault; pass `--vault` with a temporary path.

## Working rules

- Never weaken a security property to make something work. Raise it instead.
- Do not change stored formats or AAD strings without a migration plan.
- Ask before adding dependencies or anything that uses the network.
- For a non-trivial feature, agree the design and settle open questions with the
  owner before writing code.
- Match the surrounding style: comments say why.

## Keeping the docs current

Required for every change: see [docs-maintenance.md](docs-maintenance.md).
