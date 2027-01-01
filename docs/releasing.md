# Releasing

How versions are numbered and releases are made. The workflow is
[release.yml](../.github/workflows/release.yml).

## Versioning policy

- Every platform build of a release comes from the same tag, including a platform
  with no changes.
- The size of the bump follows the biggest change on any platform
  (`MAJOR.MINOR.PATCH`). Before 1.0.0, anything may still change.
- A tag containing `-`, such as `v0.2.0-rc1`, is a pre-release.
- The vault `SCHEMA_VERSION` is separate from the app version. It changes only
  when the file format does. Say so clearly in the notes when it changes.

## Platforms

Only Windows is built today. Once there is a Linux build:

- Both downloads go on the same release, with the platform in each file name and
  both listed in the checksum files.
- While Linux is new, it is marked experimental, and a failing Linux build does not
  hold back a Windows release. Require both once it is in regular use.

## Release notes

[CHANGELOG.md](../CHANGELOG.md) is the record of what changed, written as the work
is done. When publishing, `.github/workflows/release.yml` automatically extracts
the matching `## [<version>]` section from `CHANGELOG.md` via
`tools/release_notes.py` and combines it with GitHub's generated PR list,
compare link, and a short verification note pointing to the checksum release
assets.

## Branching and release flow

Apocra follows a trunk-based workflow on `main`:

1. Do feature and bugfix work on short-lived branches off `main` and merge them
   into `main` via pull request once CI passes. Record user-visible changes
   under `## [Unreleased]` in [CHANGELOG.md](../CHANGELOG.md) as each PR lands.
2. When ready to release, prepare the release commit (directly on `main` or via
   a small release PR):
   - Move the changelog's `[Unreleased]` entries under the new version
     (`## [X.Y.Z] - YYYY-MM-DD`).
   - Set `version` under `[workspace.package]` in the root `Cargo.toml`, update
     `crates/win/assets/app.manifest` to match (`crates/win/build.rs` verifies
     that both agree at build time), and update the download example in
     [README.md](../README.md).
   - Run the checks in [development.md](development.md#before-you-finish) and
     the end-to-end test.
3. Push the release commit to `main`, then tag and push the tag:

   ```sh
   git tag vX.Y.Z && git push origin vX.Y.Z
   ```

The workflow runs CI (formatting, both `clippy` commands, native tests, the
Windows build and the Windows UI tests) first, then runs
`tools/package_release.sh` (which builds, packages, generates checksums, and
checks the workspace version in the root `Cargo.toml`) to produce
`apocra-<tag>-windows-x86_64.exe` with `OFL.txt`, `SHA256SUMS.txt` and
`SHA512SUMS.txt`, and publishes the release with notes assembled by
`tools/release_notes.py`. A
version that differs from the workspace version in the root `Cargo.toml` only
warns. An existing release is never overwritten: publish a new tag instead.

The toolchain is pinned by `RUST_VERSION` in `release.yml`; keep it in step with
what you develop on.

## Verifying a download

```powershell
(Get-FileHash .\apocra-vX.Y.Z-windows-x86_64.exe -Algorithm SHA256).Hash.ToLower()
```

The binary is unsigned, so SmartScreen may warn.
