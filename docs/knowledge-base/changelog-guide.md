# Keeping the changelog

[CHANGELOG.md](../../CHANGELOG.md) tells **users** what changed. Git history and
the other docs serve developers.

## When to add an entry

Add one, in the same change as the code, if someone using a released version would
notice the difference: something they can see or do, a security property, the vault
file, a command-line option, or a supported system.

No entry for: refactoring, tests, docs, CI, build setup, or a dependency update
with no visible effect. A security-relevant dependency update does get one.

A fix for a bug that was never released gets no entry. Correct the unreleased
entry for that feature if it now says something wrong.

## Where

Under `## [Unreleased]`, in one of these headings, in this order. Create a heading
only when it has an entry.

| Heading | For |
|---|---|
| Added | New features |
| Changed | Different behaviour in an existing feature |
| Deprecated | Still works, will be removed |
| Removed | Gone |
| Fixed | Bugs that were in a release |
| Security | Vulnerabilities fixed, or protection changed |

## How to write it

- One bullet per change a user would recognise, not per commit or file.
- Say what the user gets, in the app's own words. No function, file or crate names.
- Edit an existing unreleased bullet instead of adding a second one about the same
  feature. If a feature is added and removed before release, delete its bullet.
- If the vault format changes, say so under Changed, including whether older
  versions of Latchkey can still open the vault.
- If something weakens or limits protection, say so plainly under Security.
- Once there is more than one platform, start a bullet with `Windows:` or `Linux:`
  if it applies to only that one.

## At release time

Only when the owner asks for a release:

1. Rename `[Unreleased]` to `[X.Y.Z] - YYYY-MM-DD` and add an empty
   `## [Unreleased]` above it. Drop the "Nothing has been released yet" line.
2. Follow [releasing.md](../releasing.md).

Do not edit sections of released versions, except to correct a mistake.
