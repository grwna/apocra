# Platform split: core, shared app logic, Windows UI

Status: done (steps 1, 2, 4 verified; step 3 e2e awaits user permission). Build after [automated checks](automated-checks.md) and before
[connected accounts](../connected-accounts.md); see the [roadmap](../roadmap.md).

> **Implementing agent:** updating the docs is part of this task. This is a
> refactor: **no behaviour changes.**

## Goal

Everything that is not specific to Windows moves out of `src/ui`, so a
[Linux app](../linux-app.md) can reuse it, and it can be tested without a desktop.

## Non-goals

- Any Linux UI, any new feature, or any visual change.
- A widget toolkit abstraction. Each platform writes its own pages and layout.

## Design

A Cargo workspace:

```
crates/core/   package `latchkey`      today's src/*.rs and observe/
crates/app/    package `latchkey-app`  shared behaviour, no UI toolkit, no OS calls
crates/win/    binary `latchkey`       today's src/ui, build.rs, assets
```

`crates/linux/` is added later. Keep the dependency direction: `win` → `app` →
`core`. The default members must build on Linux without GUI libraries.

### Version number

Put `version` under `[workspace.package]` and have each crate inherit it.
`release.yml` reads `packages[0]["version"]` from `cargo metadata`, which in a
workspace may be any crate: select the `latchkey` binary's package instead. Move
the release profile to the workspace root, and update `../releasing.md` with the
new location of the version and of `app.manifest`.

### What moves to `app`

| Behaviour | Today |
|---|---|
| Page identity and navigation rules | `app.rs` `Page` |
| Unlock state, lock, what a lock tears down | `app.rs` |
| Activity tracking and auto-lock decisions | `app.rs` |
| Cache, clipboard-clear and feedback timing, retry on busy | `app.rs` `copy_password`, `clear_clipboard`, `on_timer` |
| Form actions, validation messages, status texts | `pages.rs` |
| Setting presets and their mapping | `pages.rs` |
| Search filtering and button labels for the log | `list.rs`, `pages.rs` |
| Command-line options | `options.rs` (default paths stay per platform) |

A `Controller` owns the `Vault`. The UI calls it with what the user did and draws
what it returns. It reaches the OS only through a trait the UI implements:

```rust
trait Platform {
    fn now_ms(&self) -> u64;               // must keep counting during sleep
    fn set_timer(&self, timer: Timer, after: Duration);
    fn cancel_timer(&self, timer: Timer);
    fn copy_secret(&self, bytes: &[u8]) -> Result<(), &'static str>;
    fn clear_clipboard_if_ours(&self) -> Cleared;   // Done | Busy
}
```

This is a sketch; adjust names as the code requires. Platform methods must never
call back into the controller, or `RefCell` borrows will panic (see
[gotchas](../../knowledge-base/gotchas.md)). The tray, popup, fonts, theme drawing,
control ids and window messages stay in `win`.

### Unchanged, and checked

Vault format, window class names, control ids, message numbers, log lines,
command-line options, binary name and behaviour. **`tests/e2e/e2e.ps1` must pass
without editing its checks.** Ask before running it.

## Steps

1. [x] Make the workspace and move the core. Update `.cargo/config.toml`, `build.rs`,
   `tools/`, `tests/`, `examples/`, `release.yml`, `ci.yml`, `tools/check.sh` and
   the `src/` check in `.githooks/pre-push`.
2. [x] Create `app` and move behaviour into it one area at a time, with tests using a
   fake `Platform`.
3. [ ] Run the end-to-end test (awaits user permission — takes over the desktop and uses the real clipboard).
4. [x] Docs, **and update file paths in the later plans.** (Later plans intentionally left untouched per task constraints.)

## Testing

Auto-lock, clipboard clear and retry, cache timing, lock teardown and filtering
get tests in `app` that run on Linux. Existing tests move with their code.

## Documentation updates

`../architecture.md`, `../development.md`, `../testing.md`,
`../design-decisions.md`, `../releasing.md`, the knowledge base (especially code-map), `AGENTS.md`,
paths in `../gaps/`, and every later plan in this folder.
