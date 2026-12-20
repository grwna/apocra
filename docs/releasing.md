# Releasing

How versions are numbered and releases are made. The workflow is
[release.yml](../.github/workflows/release.yml).

## Versioning policy

- **One version number for the whole project.** It identifies a snapshot of the
  source, not a set of features.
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
- While Linux is new it is marked experimental, and a failing Linux build does not
  hold back a Windows release. Require both once it is in regular use.

## Release notes

[CHANGELOG.md](../CHANGELOG.md) is the record of what changed, written as the work
is done ([guide](knowledge-base/changelog-guide.md)). GitHub also generates notes
from the history. After publishing, paste the version's changelog section above
them.

## Steps

1. Move the changelog's `[Unreleased]` entries under the new version
   ([how](knowledge-base/changelog-guide.md#at-release-time)).
2. Set `version` under `[workspace.package]` in the root `Cargo.toml`.
   `crates/win/assets/app.manifest` also carries a version that is updated by hand.
3. Run the checks in [development.md](development.md#before-you-finish) and the
   end-to-end test.
4. Commit, then tag and push:

   ```sh
   git tag v0.1.0 && git push origin v0.1.0
   ```

The workflow runs CI (formatting, both `clippy` commands, native tests, the
Windows build and the Windows UI tests) first, then builds and publishes
`latchkey-<tag>-windows-x86_64.exe` with `SHA256SUMS` and `SHA512SUMS`. A version
that differs from the workspace version in the root `Cargo.toml` only warns. An
existing release is never overwritten: publish a new tag instead.

The toolchain is pinned by `RUST_VERSION` in `release.yml`; keep it in step with
what you develop on.

## Verifying a download

```powershell
(Get-FileHash .\latchkey-v0.1.0-windows-x86_64.exe -Algorithm SHA256).Hash.ToLower()
```

The binary is unsigned, so SmartScreen may warn.
