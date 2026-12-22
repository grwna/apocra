# UI polish, performance and bug fixes

Status: done (interactive e2e run awaits user). Build after [secrets](secrets.md) and before
[profiles](../profiles.md); see the [roadmap](../roadmap.md).

> **Implementing agent:** updating the docs and the changelog is part of this
> task. Use Opus 5.5 as verificator/bug finder for crashes, flicker and
> performance regressions.

## Goal

Fix the secret add/edit crash, eliminate the unstyled "skeleton" flicker and
slowness during page transitions and saves, complete the Apocra brand/font
cleanup, polish form inputs and filter dropdowns, and improve icon and title-bar
legibility.

## Non-goals

- Backwards compatibility with `latchkey`-era vaults or legacy `%APPDATA%\Latchkey`
  paths (not required; no production users yet).
- Rewriting historical records (`CHANGELOG.md` past entries, `docs/plans/archive/`).
- New vault capabilities beyond the filter/search polish listed below.

## Design

Work is grouped in strict priority order: **crashes → flicker & slowness →
cleanup → input/form polish → filters & Tags search → icons & title bar**.

### 1. Crash, flicker and slowness (P0)

- **Secret add/edit crash:** Diagnose why saving a new or edited `SecretEntry`
  persists to SQLite and then crashes (likely during `goto(Page::List)`,
  `refresh_lists()`, or pooled row rendering on the Secrets tab). Fix the root
  cause and add a regression test.
- **Page-close "ugly skeleton" flicker & slowness:** Investigate why closing any
  page (New/Edit account, New/Edit secret, Tags, Settings) back to the list
  shows a visible unstyled control flash and feels much slower than opening a
  page. Suspend redrawing around teardown/rebuild (`WM_SETREDRAW` + single
  `RedrawWindow` after layout) and eliminate redundant child/combo/list rebuilds
  so transitions are crisp and instant.
- **Delay when adding an account (and secrets):** Profile/investigate why saving
  an entry has a noticeable pause (check SQLite sync/write path and UI refresh
  work) and trim unnecessary work without weakening `synchronous = FULL` or
  `secure_delete`.
- **Dropdown white flash / animation trail:** Eliminate the white flash artifact
  at the bottom of opening dropdowns (native `COMBOBOX` drop-down animation/erase
  artifact).

### 2. Font & brand cleanup (P1)

- **Keep compressed Inter only:** Remove the `uncompressed-fonts` Cargo feature
  and `target/font-compare/` artifacts; keep the DEFLATE-compressed embedded
  Inter fonts (`Inter_18pt-Regular.ttf.deflate`, `Inter_18pt-SemiBold.ttf.deflate`).
- **Remove JetBrains Mono:** Remove `set_console_font` in `debug_console.rs` so
  the debug terminal uses the system default console font. Remove JetBrains Mono
  detection in `kit.rs`; keep `Consolas` for UI monospace paths/codes (invalid
  vault path, CSV header).
- **Remove all `latchkey` references (no backwards compatibility):**
  - Change the cryptographic AAD prefix in `crates/core/src/vault.rs` from
    `b"latchkey/v1/"` to `b"apocra/v1/"`.
  - Remove legacy `%APPDATA%\Latchkey\vault.db` fallback lookup and its tests.
  - Audit all code and active docs for remaining `latchkey` / `Latchkey` strings
    and replace/remove them. Leave historical files (`CHANGELOG.md` past entries
    and `docs/plans/archive/`) untouched.

### 3. Input, forms and editing polish (P2)

- **Ctrl+Backspace on all edit fields:** Subclass edit controls (including
  masked password fields like `ID_MASTER`, `ID_PASS`, `ID_SECRET_VALUE`, etc.)
  so Ctrl+Backspace deletes the previous word cleanly instead of inserting the
  `0x7F` (DEL) non-rendered control character.
- **Platform autocomplete closes on accept:** Selecting an existing Platform
  from `ID_SUGGEST` inserts the value and closes the suggestion listbox,
  matching Email.
- **Secret Value masking by Level:** On `Page::EditSecret`, mask `ID_SECRET_VALUE`
  with `•` only when Level is `Hidden` or `Secret`. When Level is `Visible`,
  display plaintext like a normal text field, updating immediately when switching
  between levels.
- **Show vs. Hide button styling:** Style **Hide** as filled sage
  (`Style::Primary`: `#6CC49B` fill + `#14171D` ink) and keep **Show** dark
  (`Style::Outline` / `Style::Tonal`), in both Add/Edit Account/Secret and the
  Secrets list rows.
- **Required-field markers:** Replace `"(optional)"` suffixes with a red `*` on
  required field labels, and add a `* required fields` note at the bottom of
  forms.
- **Scrollable New/Edit Account page:** Add vertical scrolling to `Page::Edit`
  so all fields and buttons remain comfortably reachable at the minimum window
  size.

### 4. Filter dropdowns and Tags search (P3)

- **Unified custom multi-select searchable filter dropdown (Platform, Email, Tags):**
  - Replace the native Platform/Email `COMBOBOX` controls and the native popup
    menu for Tags with one custom themed dropdown popup matching the style guide.
  - Closed buttons clearly identify their filter and show selected values
    comma-separated (e.g. `Platform: All`, `Email: All`, `Tags: All`, or
    `Platform: GitHub, Google`).
  - Inside the open dropdown: a search field at the top, followed by `All`
    always pinned at the top of the results, then matching options with
    checkmarks for multi-select.
  - Selecting or deselecting an option does **not** close the dropdown; it
    closes only when clicking outside or clicking its filter button again (or
    pressing Esc).
  - Update `Filter` in `crates/core/src/query.rs` so `platform` and `email`
    support multiple selected values (matching any selected platform / any
    selected email, just like `tags`).
- **Tags page search:** Add a search box on `Page::Tags` to filter the tag list
  live.

### 5. Icons and title-bar sizing (P4)

- **Larger visual icon presence (keep same artwork):** Trim excessive
  transparent margin in `tools/make_icons.py` and/or increase draw sizes so the
  taskbar icon (`app.ico`), title-bar shield (`shield_hollow.ico`), and
  lock-screen shield (`shield.ico`) read crisply without looking tiny.
- **Tray icons:** Generate unlocked tray icon from
  `assets/branding/apocra_shield_hollow.png` and locked tray icon from
  `assets/branding/apocra_shield_hollow_locked.png`.
- **Title-bar scaling:** Scale the title-bar `Apocra` text by `1.2×` and the
  title-bar shield icon by `1.3×`, driven by clearly named constants in
  `crates/win/src/ui/app.rs` / `kit.rs` so the owner can adjust them easily.

## Decisions

| Question | Options considered | Choice | Why |
|---|---|---|---|
| Embedded Inter compression | Uncompressed vs DEFLATE | DEFLATE compressed only | Saves ~348 KiB with identical rendering and zero dependencies |
| Debug terminal font | Set JetBrains Mono vs default | Default console font | Avoids fragile conhost font overrides; JetBrains Mono not needed |
| UI monospace font | Inter vs Consolas | Consolas | Keeps paths/codes monospaced without JetBrains Mono lookup |
| Show vs Hide button | Show sage vs Hide sage | Hide = filled sage, Show = dark | Highlights active "revealed" state clearly |
| Legacy `latchkey` compatibility | Keep AAD/path fallback vs remove | Remove all in code/active docs | No existing users; cleaner brand and simpler code |
| Ctrl+Backspace | Normal fields only vs all fields | All edit fields | Eliminates `0x7F` garbage char everywhere, including master password |
| Unlocked tray icon | Filled shield vs hollow shield | Hollow shield (`apocra_shield_hollow.png`) | Matches `apocra_shield_hollow_locked.png` |

## Open questions

None.

## Impact

- **Security:** Changing AAD to `b"apocra/v1/"` preserves all cryptographic
  guarantees while intentionally breaking compatibility with pre-Apocra vaults.
  `Visible` secrets remain unmasked on `EditSecret` (matching their visible
  status in the list); `Hidden` and `Secret` values remain masked. Ctrl+Backspace
  does not weaken secret wiping (`SECRET_FIELDS` still wiped on teardown).
- **File format:** AAD prefix changes from `b"latchkey/v1/"` to `b"apocra/v1/"`;
  older vaults are rejected and set aside.
- **UI:** Claimed control IDs `230–239` for custom multi-select filter popup
  controls, Tags search box, and Edit page scroll/required note.
- **Observability:** No secrets added to events.
- **Dependencies and binary size:** Zero new dependencies; removes
  `uncompressed-fonts` feature and comparison build outputs.

## Steps

1. [x] Diagnose and fix the secret add/edit crash (with Opus 5.5 bug-finding + unit/e2e test).
2. [x] Diagnose and fix the page-close skeleton flicker, page-close slowness, account-save delay, and dropdown white flash.
3. [x] Clean up `uncompressed-fonts` & `target/font-compare/`, remove JetBrains Mono, and scrub all `latchkey` references (AAD + legacy path + active docs).
4. [x] Implement Ctrl+Backspace word deletion on all edit fields, Platform autocomplete close-on-select, Secret Value level-aware masking, Hide=sage / Show=dark buttons, red `*` required-field markers, and scrollable `Page::Edit`.
5. [x] Implement multi-select `Filter` in `crates/core/src/query.rs`, unified custom multi-select searchable filter dropdowns (Platform, Email, Tags), and Tags page search.
6. [x] Update icon padding/tray hollow-shield assets in `tools/make_icons.py` and scale title-bar text (`1.2×`) and icon (`1.3×`) with documented constants.
7. [~] Run `tools/check.sh all`, `cargo win-test --locked`, update `tests/e2e/e2e.ps1` and docs, and run e2e verification with user approval (`tests/e2e/e2e.ps1` and docs updated; interactive `tests/e2e/run.sh` awaits user run).

## Testing

- Core (`cargo test`): `apocra/v1/` AAD round-trip and rejection of old AAD;
  multi-select `Filter` for platforms, emails, and tags; secret save/load
  regression tests.
- Windows (`cargo win-test` & `tests/e2e/run.sh`, ask before running e2e):
  add/edit secret without crash, page transitions without flicker, Ctrl+Backspace
  word deletion, Platform autocomplete close, Secret Value masking toggle by
  level, multi-select filter dropdowns, Tags search.

## Documentation updates

`../style-guide.md`, `../knowledge-base/data-format.md` (AAD prefix),
`../knowledge-base/ui.md`, `../knowledge-base/code-map.md`,
`../knowledge-base/core-api.md`, `../design-decisions.md`, `../../README.md`,
`../runbook.md`, and `../../CHANGELOG.md`.
