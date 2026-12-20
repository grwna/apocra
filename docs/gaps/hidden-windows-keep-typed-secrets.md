# Hidden windows keep typed secrets

**What.** Hiding a window leaves whatever was typed in its secret fields.

**Where.** `crates/win/src/ui/app.rs`: `hide_popup` and the `WM_CLOSE` handler only hide.
Fields are wiped by `Surface::goto` and on shutdown. `App::lock` returns early
when already locked.

**Evidence.** Found by reading the code. Not reproduced on Windows.

**Impact.**
- A master password typed into the lock screen and not submitted stays in the
  field for as long as the process stays locked. Reopening shows it masked, and
  Enter would submit it.
- A password typed on the Edit page stays while the window is in the tray, until
  auto-lock rebuilds the page; with auto-lock set to Never, indefinitely.

**Possible fix.** Call `wipe_secret_fields` when hiding either window. Decide
whether losing half-typed input is acceptable, especially for the popup, which
hides whenever it loses focus (for example while looking up a password in another
app). Wiping only master password fields is a middle ground.
