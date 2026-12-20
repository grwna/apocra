# The manifest version is updated by hand

**What.** The version appears in both the root `Cargo.toml` (`[workspace.package]`)
and `crates/win/assets/app.manifest`.

**Where.** `crates/win/assets/app.manifest`, `assemblyIdentity`.

**Evidence.** Confirmed. The release workflow compares the tag with the root
`Cargo.toml` only, and only warns.

**Impact.** The two can drift. The effect on users is negligible.

**Possible fix.** Generate the manifest in `build.rs`, or check both in the
workflow.
