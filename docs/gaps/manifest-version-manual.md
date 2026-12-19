# The manifest version is updated by hand

**What.** The version appears in both `Cargo.toml` and `assets/app.manifest`.

**Where.** `assets/app.manifest`, `assemblyIdentity`.

**Evidence.** Confirmed. The release workflow compares the tag with `Cargo.toml`
only, and only warns.

**Impact.** The two can drift. The effect on users is negligible.

**Possible fix.** Generate the manifest in `build.rs`, or check both in the
workflow.
