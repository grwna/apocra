# Knowledge base

Compact facts about the codebase, so a question can be answered without reading
all of it. Start with [agent-guide.md](agent-guide.md).

| Question | File |
|---|---|
| How should I work in this repo? | [agent-guide.md](agent-guide.md) |
| Which docs must my change update? | [docs-maintenance.md](docs-maintenance.md) |
| How do I write a changelog entry? | [changelog-guide.md](changelog-guide.md) |
| What is known to be missing or wrong? | [../gaps/](../gaps/README.md) |
| Where is X? | [code-map.md](code-map.md) |
| What can the core do? | [core-api.md](core-api.md) |
| What is stored, and how? | [data-format.md](data-format.md) |
| What happens when the user does Y? | [flows.md](flows.md) |
| Window messages, timers, control ids, layout | [ui.md](ui.md) |
| The debug log | [observability.md](observability.md) |
| What must I never break? | [invariants.md](invariants.md) |
| What tends to go wrong? | [gotchas.md](gotchas.md) |
| How should it look? | [../design-guide.md](../design-guide.md) |

## Project in one paragraph

Latchkey (crate `latchkey`, Rust 2024) is an offline password manager for Windows.
A portable core keeps accounts in an SQLite file with every sensitive field
encrypted (Argon2id, XChaCha20-Poly1305). A hand-written Win32 UI offers a main
window and a tray popup. Passwords can be copied but never displayed. There is no
networking. It is cross-compiled from WSL with `cargo win`.

## Terms

| Term | Meaning |
|---|---|
| Vault | The SQLite file, and the `Vault` type that manages it |
| Master password | What the user types to unlock |
| Wrapping key | Argon2id output; encrypts only the vault key |
| Vault key | Random 256-bit key that encrypts fields and settings |
| AAD | Authenticated context binding a ciphertext to vault, field and row |
| Surface | A top-level window: main or tray popup |
| Page | The screen a surface is showing |
| Plaintext cache | The single recently copied password kept in memory |
| Get PW | The per-row copy button |
| Settings / UiPrefs | Encrypted security settings / plaintext appearance preferences |
