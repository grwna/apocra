# UI unit tests are not run automatically

**What.** Tests under `src/ui` run only if someone builds them for Windows and
launches the executable by hand.

**Where.** `src/main.rs` declares `mod ui` only under `cfg(windows)`. The tests are
in `src/ui/list.rs` (three, for `wheel_rows`).

**Evidence.** Confirmed: `cargo test` on Linux runs none of them;
`cargo win-test` followed by running the `src/main.rs` test executable runs all
three, and they passed. `release.yml` runs only `cargo test --locked`.

**Impact.** A regression in this logic can be released. New UI tests would be
equally easy to forget.

**Possible fix.** Add a Windows job that runs `cargo test`; or move pure logic
such as `wheel_rows` into a portable module; or document it as a manual step
(currently in [testing.md](../testing.md)).
