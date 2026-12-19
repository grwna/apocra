# Known gaps

One file per problem or missing piece that is known and not yet addressed. These
are descriptions, not commitments to fix.

| Gap | Area | Severity |
|---|---|---|
| [ui-tests-not-run-automatically](ui-tests-not-run-automatically.md) | Testing | Medium |
| [no-ci-before-release](no-ci-before-release.md) | Testing | Medium |
| [hidden-windows-keep-typed-secrets](hidden-windows-keep-typed-secrets.md) | Security | Medium |
| [no-schema-migration](no-schema-migration.md) | Storage | Medium (blocks some features) |
| [no-change-tracking](no-change-tracking.md) | Storage | Blocks sync |
| [unsigned-release-binaries](unsigned-release-binaries.md) | Release | Low |
| [settings-page-space](settings-page-space.md) | UI | Low |
| [malformed-rows-skipped-silently](malformed-rows-skipped-silently.md) | Storage | Low |
| [delete-unknown-account-succeeds](delete-unknown-account-succeeds.md) | Core API | Low |
| [manifest-version-manual](manifest-version-manual.md) | Release | Low |
| [linker-warning](linker-warning.md) | Build | Low |
| [thread-comment-outdated](thread-comment-outdated.md) | Code comments | Low |
| [linux-version-limitations](linux-version-limitations.md) | Linux app (not built) | Medium |

Severity is a judgement about impact, not a schedule.

## Adding one

Create `<short-name>.md` with these headings and add a row above: **What**,
**Where**, **Evidence** (say whether it was reproduced), **Impact**,
**Possible fix**. Delete the file and row once fixed.
