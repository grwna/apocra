# No checks on ordinary pushes or pull requests

**What.** Nothing runs automatically until a `v*` tag is pushed, and that run does
not check formatting or lint.

**Where.** `.github/workflows/release.yml` is the only workflow.

**Evidence.** Confirmed by reading the workflow: it runs `cargo test --locked` and
`cargo win --locked`.

**Impact.** Broken tests, lint problems or a broken Windows build are discovered
late, possibly while releasing.

**Possible fix.** A workflow on push and pull request running `cargo fmt --check`,
both `clippy` commands, `cargo test` and `cargo win`.
