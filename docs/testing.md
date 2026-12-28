# Testing

## Layers

| Layer | Where | Runs on | Command |
|---|---|---|---|
| Core unit tests | `#[cfg(test)]` in `crates/core/src/*.rs`, `crates/core/src/observe/` | Linux or Windows | `cargo test` |
| Observability test | `crates/core/tests/observe_no_secrets.rs` | Linux or Windows | `cargo test` |
| Compatibility | `crates/core/tests/compatibility.rs` with vaults made by v0.1.0 | Linux or Windows | `cargo test` |
| Shared app tests | `crates/app/tests/controller.rs`, `profiles.rs`, `startup.rs`, `generator.rs` (fake `Platform`) | Linux or Windows | `cargo test` |
| UI unit tests | `#[cfg(test)]` in `crates/win/src/ui/` | Windows only | see below |
| End to end | `tests/e2e/` | Windows, driven from WSL | `tests/e2e/run.sh` |
| Windows build under Wine | `tests/e2e/run-wine.sh` | Linux | `bash tests/e2e/run-wine.sh` |
| Benchmark (not a test) | `crates/core/examples/bench.rs` | either | `cargo run --release --example bench` |

### UI unit tests

`cargo test` on Linux does not compile them. CI runs them in its Windows job.
Locally, build them, then run the `crates/win/src/main.rs` test executable whose
path is printed. WSL can launch it directly:

```sh
cargo win-test
# ... Executable unittests src/main.rs (target/x86_64-pc-windows-gnu/debug/build/.../apocra-<hash>.exe)
./target/x86_64-pc-windows-gnu/debug/build/.../apocra-<hash>.exe
```

To get testable UI code, separate the arithmetic from the Win32 calls, as
`list::wheel_rows` and `list::split_second_line_widths` do.

Core and app test coverage includes `query.rs` (`normalise`, `suggest`,
`Filter::matches`), duplicate rules, bulk rename scopes and conflict rollback,
tag lifecycle and fixed-length blobs, schema v2 change tracking, open
classification (`UnsupportedFormat`, `NewerVersion`, busy), `set_aside` journal
handling, and `copy_email` / `copy_username` leaving the password cache alone.

## On Linux with Wine

The Windows build, its tests and the end-to-end script run under Wine, on a
private display and prefix that leave your desktop and profiles alone. The
requirements and the places Wine misleads are in
[test environment](apocra-docs/implement-artifacts/test-environment.md). A pass
there is not a pass on Windows.

```sh
bash tests/e2e/run-wine.sh                # everything, about 12 minutes
bash tests/e2e/run-wine.sh profiles       # one part, about a minute
bash tests/e2e/run-wine.sh --list         # the parts
bash tests/e2e/run-wine.sh --exe old.exe main    # another build
```

It fails on any failure not in `tests/e2e/wine/known-failures.txt`. Add a line
there only for a check that fails the same way on a build known to be good.

Profile tests, and any run of the app, use `--data-dir` or `--vault` in a
temporary folder so real profiles are never touched.

## Compatibility fixtures

`crates/core/tests/fixtures/*.vault` were made by v0.1.0 and must never be
regenerated with newer code. They are not named `.db` because those files are
ignored.

## Shared app tests

`crates/app/tests/controller.rs` drives `Controller` with a fake `Platform`
(manual clock, recorded timers, stubbed clipboard) so auto-lock, sleep clock
jumps, clipboard copy/feedback/clear/busy-retry, cache purging, lock teardown,
search filtering, form validation, setting presets and CLI parsing are all
tested on Linux without a desktop.

## Writing core tests

In `vault.rs`, use the existing helpers:

- `TempVault` — a throwaway directory, removed on drop; `create()` makes a vault
  and `raw()` opens the SQLite file to tamper with it.
- `FAST` — cheap KDF parameters. Use `create_with_kdf`, never `create`, to keep
  tests quick.
- `password_of` — reads a password at a chosen time.

Time is a parameter (`now_ms`) for `with_password` and `purge_cache`, so expiry is
tested without sleeping.

Note that `change_master` always uses `KdfParams::DEFAULT`, so tests calling it are
slower. The `argon2` and `blake2` crates are optimised even in dev builds for this
reason.

What a feature should cover, following existing tests:

- the normal path, and persistence after reopening;
- refusal while locked;
- tampered or damaged stored data;
- nothing sensitive in the file bytes;
- older vaults without the new data still opening.

## The observability test

It installs a sink, runs a whole session with `CANARY` secrets, and asserts that no
secret appears in any event and that the events tell the right story. The sink is
process-wide and can be installed once, so this file is its own test binary and
must hold **one** test. Extend that test when you add operations or secrets.

## End-to-end test

```sh
tests/e2e/run.sh [screenshot-dir]     # default: target/e2e-shots
```

It builds the `.exe`, copies it with `e2e.ps1` to the Windows temp directory and
runs it in Windows PowerShell. It takes about four minutes.

Before running:

- A logged-in Windows desktop is required. Windows appear on screen.
- It uses the real clipboard. Text is saved and restored; other contents such as
  images are lost.
- Existing sections use `--vault`. The Profiles section uses `--data-dir` inside
  the test's temporary folder.
- It writes and restores the `Apocra` startup values in the registry. If it is
  killed, check them by hand.
- Leave the app's windows alone. Input to them counts as activity and upsets the
  auto-lock checks.
- The script expects PowerShell at `/mnt/c/Windows/System32/WindowsPowerShell/`.

How it works: each check is a `Check 'description' <bool>`; controls are found by
id and driven with window messages; `WaitFor` polls for a condition; `Shot`
captures only the app's windows.

### Adding a check

1. Mirror any new control id in the `$ID_*` block at the top of `e2e.ps1`. The ids
   are duplicated there by hand.
2. Add steps in the relevant section. **Sections in one part share state**
   (accounts, master password, settings, theme), so later checks depend on
   earlier ones. Parts (`-Only`, the `if (Part '...')` blocks) stand alone: a
   part must not use state from another one. A new part is added to `$PARTS` and
   to `run-wine.sh`.
3. Prefer `WaitFor` to `Start-Sleep`, and `SendClick`/`Click` to `BM_CLICK`.
4. Keep the script's non-ASCII text built from code points; PowerShell 5.1 reads
   a file without a BOM as ANSI.
5. After a failure, look at the screenshots and, for an aborted run,
   `zz-at-abort.png`.

`tests/e2e/run-wine.sh` runs standalone parts (`main`, `import`, `profiles`,
`settings`, `generator`, plus `unit`, `rename`, `storm`).

## Continuous integration

`.github/workflows/ci.yml` runs on pull requests and pushes to `main`. The `linux`
job runs `tools/check.sh all`, covering formatting, lint, core and app tests and
the `x86_64-pc-windows-gnu` release build. The `windows` job runs
`cargo test --locked --workspace` on the runner's default MSVC target (because
`embed-resource` emits MSVC `.lib` files on `windows-latest`), which compiles
and runs the `crates/core`, `crates/app` and `crates/win` tests, including the
`crates/win/src/ui` tests.

`release.yml` calls `ci.yml`, and its release job depends on it. Locally, the
hooks in `.githooks/` run `tools/check.sh`; see
[development.md](development.md#hooks).
