# Linker warning in Windows builds

**What.** `cargo win` and `cargo win-test` print
`linker stderr: corrupt .drectve at end of def file`.

**Where.** The `x86_64-pc-windows-gnu` link step.

**Evidence.** Reproduced with Rust 1.100.1. The cause has not been investigated.
Builds succeed and the Windows unit tests run.

**Impact.** Noise that could hide a real warning.

**Possible fix.** Find which input produces it before deciding whether to silence
it.
