# Apocra documentation

Apocra is a local password manager for Windows: a native Win32 front end over a
portable Rust core that encrypts everything into one SQLite file. Passwords are
write-only, meaning they can be copied but never displayed once saved.

The [project README](../README.md) is the user-facing introduction, and the
[changelog](../CHANGELOG.md) lists what changed for users. These documents are for
people changing the code.

## Guides

| Document | Read it when you want to |
|---|---|
| [architecture.md](architecture.md) | Understand how the parts fit and how data moves |
| [security.md](security.md) | Understand the threat model, cryptography and secret handling |
| [style-guide.md](style-guide.md) | Follow the visual language when building or restyling the UI |
| [design-decisions.md](design-decisions.md) | Understand why technical and architectural choices were made |
| [development.md](development.md) | Set up, follow the conventions and add features |
| [testing.md](testing.md) | Run tests and write new ones |
| [runbook.md](runbook.md) | Build, run, diagnose and recover |
| [releasing.md](releasing.md) | Number a version and publish a release |
| [plans/](plans/README.md) | Plan a feature before building it |
| [gaps/](gaps/README.md) | See what is known to be missing or wrong |

## Knowledge base

[knowledge-base/](knowledge-base/README.md) is compact reference material written
for AI agents (and useful to anyone who wants a fact quickly). Agents should
start with [knowledge-base/agent-guide.md](knowledge-base/agent-guide.md).

The guides explain reasoning and procedure. The knowledge base lists facts: where
things are, what their formats are, and what must not break.

## Keeping this accurate

Update the documents in the same change as the code, following
[docs-maintenance](knowledge-base/docs-maintenance.md). Refer to code by file and
symbol name, not line number, so references survive edits.
