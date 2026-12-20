# Observability (debug log)

## Shape

```
app and vault ──observe::emit(|| Event)──▶ Sink ──▶ BackgroundWriter ──▶ console, log file
```

- `emit` runs the closure only if a sink is installed, so normal runs pay almost
  nothing.
- `install` is once per process.
- `Sink::record` must not block; `flush` waits briefly (writer: at most 1 s).
- `debug_console.rs` is the only code that knows about the terminal.

## What an event may contain

Numbers, durations, enums, `&'static str`, `AccountRef` (first 4 bytes of the
random id), `Blob` (length plus first and last 4 bytes of stored data, only for
data of 8 bytes or more; constructor is crate-private). Exception:
`AppStarted` has the vault path.

Never add `String` or `Vec<u8>`. Passing a `&'static str` made from runtime data
(for example by leaking) would defeat the design.

## Event groups

| Group | Events |
|---|---|
| App and windows | AppStarted, AppStopping, WindowShown/Hidden, PageShown, ThemeApplied, Failed |
| User | ButtonPressed, TrayInput |
| Timers | TimerArmed, TimerFired, AutoLockPostponed |
| Vault | VaultCreated/Opened, VaultRejected, VaultSetAside, Unlocked, UnlockRejected, Locked, SettingsChanged, PrefsChanged, MasterPasswordChanged, ImportFinished, ImportRejected |
| Crypto | KeyDerivationStarted, KeyDerived, Encrypted, Decrypted, AuthenticationFailed |
| Database | DbRead, DbWrite |
| Cache | CacheHit, CacheMiss, CacheStored, CacheWiped |
| Clipboard | ClipboardWritten (with `what`: `"password"`, `"email"`, `"username"`, `"value"`), Cleared, LeftAlone, Busy |

Secret operations use labels `secrets.name`, `secrets.key`, `secrets.value`,
`secrets.tags`, `secrets.history`, and `secrets.deleted` (with table targets
`secrets` and `deleted_secrets`). No secret name, key or value is ever logged.

`Event::route` gives each a source and destination `Actor`. All wording is in
`format.rs`.

Tests depend on the wording and order: `format.rs` unit tests,
`crates/core/tests/observe_no_secrets.rs`, and regexes in the "Debug mode" section of
`e2e.ps1`.
