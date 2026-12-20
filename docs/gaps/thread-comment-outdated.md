# Module comment understates the threads

**What.** The comment says the only extra thread is the one deriving the key at
unlock. Debug mode also has a log writer thread, and Windows calls the console
handler on its own thread.

**Where.** `crates/win/src/ui/mod.rs`.

**Evidence.** Confirmed by reading the code.

**Impact.** Could mislead someone reasoning about thread safety.

**Possible fix.** Reword the comment.
