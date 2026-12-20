# Flows

## Startup (`app::run`)

1. Parse options (`options::from_args` → `latchkey_app::Options`); make the
   instance tag from the vault path.
2. Create the named mutex. If it exists, broadcast the activate message and exit.
3. Init common controls; in debug mode open the console and install the sink.
4. If the file exists, `Vault::open`. `UnsupportedFormat` and `NewerVersion`
   route to `Page::Invalid { newer }` (with `vault = None`, shown even under
   `--tray`). Other errors show a message box and exit.
5. Build `App` (with `Controller::new(vault, tick())`), register window classes,
   create main window and popup.
6. Main shows `Page::Invalid { newer }` or `Page::initial(has_vault)` (Setup or
   Unlock); popup shows Unlock. Add the tray icon.
7. Show the main window unless `--tray` and a valid vault opened. Run the message loop.

## First run

Setup page → both entries match → `Vault::create` (writes `*.db.creating`, renames)
→ unlocked → `on_unlocked`.

## Unlock

1. `begin_unlock`: ignore if already unlocking; read the field into a `SecretBuf`,
   wipe the field, disable the button, show "Unlocking...".
2. Worker thread: `UnlockRequest::derive`, then post `WM_APP_UNLOCKED`.
3. `on_unlock_done`: `finish_unlock`, or show the error.
4. `on_unlocked`: record activity, set tray icon, show the list on **both**
   surfaces, arm auto-lock.

## Add or edit

Save reads platform, email, username and selected/pending tags. If editing and a
shared non-empty platform or email changed (including case-only), prompt
Yes/No/Cancel with no vault borrow held, then re-check unlock state and page.
Read password, call `save_account`. On `Error::Duplicate`, show the reason and
reveal **Open existing**. On success, return to List and `refresh_lists`. An edit
wipes the plaintext cache.

## Copy

1. Row click → `copy_field` (`Password`, `Email`, or `Username`) on Accounts, or
   `copy_secret_value` on Secrets.
2. For `Password` and secret values, `with_password` / `with_secret` checks and
   fills the shared single-entry plaintext cache; for `Email` and `Username`,
   the account's value is passed directly without touching the cache.
3. Callback `clipboard::copy_value`: open (up to 25 tries, 10 ms apart), empty,
   write `CF_UNICODETEXT` and the three exclusion formats. If the markers fail,
   empty the clipboard again.
4. Arm clipboard (and, for passwords and secret values, cache) timers, set
   status line, and show "Copied" or check mark `\u{E73E}` for 1.5 s.

## Reveal a Hidden secret

1. Main window **Show** button on a `Hidden` secret row → `Controller::reveal_secret`
   → `Vault::reveal_secret` (refuses `Secret` entries) → arms `Timer::RevealSecret`
   (30 s).
2. The value is held in `Surface::revealed` and shown in the row while the
   button reads **Hide**.
3. The value is wiped and masked again on **Hide**, after 30 s, on scrolling the
   row out of view, on switching tabs, on leaving `Page::List`, on lock, and
   when the window hides.

## Clipboard clear

Timer, lock or quit → `clear_if_ours`: leave it if another window owns the
clipboard; if busy, retry every 500 ms. On shutdown, up to 8 immediate attempts.

## Auto-lock

Keys, mouse buttons, wheel, button clicks and combo changes move a timestamp.
The timer set at unlock fires, compares, and either locks or re-arms for the
remainder. Focus changes do not count.

## Lock (`App::lock` → `Controller::lock`)

Triggers: Lock button, tray menu, auto-lock. Clear clipboard → `Vault::lock` →
cancel `AutoLock`, `Cache`, `Feedback` and `RevealSecret` timers → tray icon →
clear revealed secret state, reset filters, clear suggestions/ids/secret_ids,
and send both surfaces to Unlock.

## Closing and quitting

- Main X: quit on `Page::Invalid`, otherwise hide to tray or quit per `close_action`.
- Popup X, Esc on unlock or list, or losing focus: hide the popup.
- Main window Esc: back from Edit, Settings or Change password; clears search.
- Quit (button, tray menu, console close or Ctrl+C) → `shutdown`: clear
  clipboard, lock, wipe fields, remove icon, flush log.
- Windows session end also runs `shutdown`.

## Master password change

New entries match → `change_master`: check length, verify current by deriving,
new salt, derive, re-wrap, update three `meta` rows in one transaction.

## CSV import

1. **Settings → General → Import from CSV** (main window, unlocked) opens
   `Page::Import`.
2. **Choose file** opens `GetOpenFileNameW` (`.csv` filter). Afterwards, re-check
   that the vault is still unlocked and still on `Page::Import` (auto-lock can
   fire while the dialog is open).
3. Read up to 1 MiB + 1 byte into a `SecretBuf`, call `apocra::import::parse`,
   and wipe the raw buffer immediately.
4. On any parse problem, emit `ImportRejected { problems }`, show the first 10
   problems (line number and column name only), and import nothing.
5. On a valid file, call `plan_import` to show `"Add N accounts, skip M that
   already exist"` and list skipped rows by platform and email/username.
6. **Import** calls `Vault::import` (single transaction, rechecking duplicates,
   adopting spellings, wiping cache), emits `ImportFinished { added, skipped }`,
   and offers **Delete the file** / **Keep** (default **Keep**).
7. Parsed rows in `Surface::import_state` are wiped on finish, cancel, leaving
   the page, lock, and when the window hides.

## Theme change

Preference saved, or Windows' `ImmersiveColorSet` changes → `apply_theme` restyles
and repaints both windows without rebuilding pages.
