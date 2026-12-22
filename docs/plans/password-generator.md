# Password generator

Status: agreed. Build after [connected accounts](archive/connected-accounts.md); see the
[roadmap](roadmap.md).

> **Implementing agent:** updating the docs is part of this task.

## Goal and behaviour

On the Edit page, **Generate** fills the password field with a random password.

- **Options** (button beside it) opens a panel over the page, like the list's
  filter panel, so the Edit page gets no taller: a number field for length and a
  checkbox for each choice below. Esc or Options closes it.
- Choices: length 8–64, default 20; lowercase, uppercase,
  digits, symbols, all on; avoid look-alikes (`0 O 1 l I`), off. At least one set
  stays on. The result contains at least one of each selected set.
- Remembered per profile.
- The field stays masked; **Show** reveals it, as for typed input. After saving it
  can only be copied, as usual.
- **Copy new** puts the unsaved password on the clipboard, with the same clearing
  as any password.
- When editing an existing account, **Copy current password** is available, since
  websites usually ask for the old password. Saving a new one replaces the old
  **permanently**: confirm once before doing so when the value was generated.

Non-goals: passphrases, strength meters, breach checks, password history.

## Design

- Control ids: 191 Generate, 192 Options, 193 length, 194–197 the four sets, 198
  look-alikes, 199 Copy new, 213 Copy current.
- Portable `generate.rs` in core, returning a `SecretBuf`. Randomness from
  `getrandom` with rejection sampling (no modulo bias). To guarantee each set,
  discard and redraw the whole password rather than patching characters.
- Options sealed in a new `meta` key `generator`, AAD field `generator`; missing
  or damaged gives defaults.
- The password never passes through a `String`.
- Copy current goes through `with_password`; no password is displayed.
- Log events carry the length only.

## Testing

Length, set membership and coverage, invalid options, uniform use of characters
over many draws, options round trip, nothing leaking to the log. UI: generate,
show, copy, cancel keeps the old password.

## Documentation updates

README, security, knowledge base (core-api, data-format, ui, flows).
