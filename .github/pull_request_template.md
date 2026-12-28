## Summary

<!-- What changed and why? Keep it brief and link any related plan or gap. -->

## Changes

-

## Security & Storage

<!-- Check what applies, or note N/A if not relevant. -->

- [ ] No stored formats, schema, or AAD strings changed (or compatibility/migration is handled and documented)
- [ ] No secrets in logs, error messages, or unguarded controls (`docs/security.md`)
- [ ] No new dependencies or network access added without approval

## Verification

- [ ] `tools/check.sh all` (fmt, native + Windows clippy, core/app tests, Windows release build)
- [ ] `cargo win-test` (Windows unit tests)
- [ ] End-to-end tests (`tests/e2e/run.sh` on Windows or `tests/e2e/run-wine.sh` under Wine)
- [ ] Manual Windows checks (if UI or OS integration changed)

<!-- Summarize exact results, environment (real Windows vs Wine), and anything not tested. -->

## Documentation

- [ ] Updated affected docs per `docs/apocra-docs/knowledge-base/docs-maintenance.md` (or none needed)
- [ ] Updated `CHANGELOG.md` under `[Unreleased]` for user-visible changes (or not user-visible)
