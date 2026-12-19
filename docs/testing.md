# Testing

## Layers

| Layer | Where | Runs on | Command |
|---|---|---|---|
| Core unit tests | `#[cfg(test)]` in `src/*.rs`, `src/observe/` | Linux or Windows | `cargo test` |
| Observability test | `tests/observe_no_secrets.rs` | Linux or Windows | `cargo test` |
| UI unit tests | `#[cfg(test)]` in `src/ui/` | Windows only | see below |
| End to end | `tests/e2e/` | Windows, driven from WSL | `tests/e2e/run.sh` |
| Benchmark (not a test) | `examples/bench.rs` | either | `cargo run --release --example bench` |

### UI unit tests

`cargo test` on Linux does not compile them, and the release workflow does not run
them either. Build them, then run the `src/main.rs` test executable whose path is
printed. WSL can launch it directly:

```sh
cargo win-test
# ... Executable unittests src/main.rs (target/x86_64-pc-windows-gnu/debug/build/.../latchkey-<hash>.exe)
./target/x86_64-pc-windows-gnu/debug/build/.../latchkey-<hash>.exe
```

To get testable UI code, separate the arithmetic from the Win32 calls, as
`list::wheel_rows` does.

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
runs it in Windows PowerShell. Per the README it takes about four minutes.

Before running:

- A logged-in Windows desktop is required. Windows appear on screen.
- It uses the real clipboard. Text is saved and restored; other contents such as
  images are lost.
- Leave the app's windows alone. Input to them counts as activity and upsets the
  auto-lock checks.
- The script expects PowerShell at `/mnt/c/Windows/System32/WindowsPowerShell/`.

How it works: each check is a `Check 'description' <bool>`; controls are found by
id and driven with window messages; `WaitFor` polls for a condition; `Shot`
captures only the app's windows.

### Adding a check

1. Mirror any new control id in the `$ID_*` block at the top of `e2e.ps1`. The ids
   are duplicated there by hand.
2. Add steps in the relevant section. **Sections share state** (accounts, master
   password, settings, theme), so later checks depend on earlier ones.
3. Prefer `WaitFor` to `Start-Sleep`, and `SendClick`/`Click` to `BM_CLICK`.
4. Keep the script's non-ASCII text built from code points; PowerShell 5.1 reads
   a file without a BOM as ANSI.
5. After a failure, look at the screenshots and, for an aborted run,
   `zz-at-abort.png`.

## Continuous integration

The only workflow is `release.yml`, which runs `cargo test --locked` when a `v*`
tag is pushed. Nothing runs automatically on ordinary pushes or pull requests, so
run the checks locally.
