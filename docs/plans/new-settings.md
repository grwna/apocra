# New settings

Status: agreed. Build after [profiles](profiles.md); needs the side navigation and
toggle from [restyle](restyle.md). See the [roadmap](roadmap.md).

> **Implementing agent:** updating the docs is part of this task.

## Goal and behaviour

| Setting | Section | Scope | Default | Behaviour |
|---|---|---|---|---|
| Lock when Windows locks or sleeps | Security | profile | On | Locks at once on session lock or suspend, clearing the clipboard |
| Start with Windows | General | whole app | Off | Starts hidden in the tray at sign-in |
| Compact rows | Appearance | profile | Off | One line per account, 40 px: platform, then email and username muted, with their copy icons |
| Accent colour | Appearance | profile, like theme | Blue | Six presets, applied at once |

Compact rows applies to secrets too: name, then key, on one line.

## Non-goals

A global shortcut and hiding windows from screenshots (both considered and
declined). A free colour picker: any colour could make text unreadable. Recolouring
the app and tray icons.

## Design

### Storage

- Lock setting: in `Settings`. Bump its `FORMAT` and keep decoding version 1
  ([recipe](../development.md)).
- Compact: append a byte to `UiPrefs`; missing means off.
- Accent: append another byte after it, the preset's number in the table below
  (Blue is 0). Missing or unknown means Blue; never reject the whole `UiPrefs`
  for it. Plaintext is fine, and it must apply on the lock screen.
- "Start with Windows" applies to the whole app and is not stored by Latchkey: the
  registry is the truth.

### Accent colour

A row of square swatches, built as radio buttons like the segmented control. The
selected one has a `text`-coloured border and a check mark, and each has its name
as accessible text and tooltip. The preset replaces only the four accent tokens of
the [design guide](../design-guide.md#accent-presets); `danger` and every other
colour stay the same. Red is not offered, because it means danger. Under High
Contrast, system colours still win.

On a change, rebuild the theme, recreate the cached GDI objects and repaint every
surface, including the tray popup.

### Lock with Windows

`WTSRegisterSessionNotification` and `WM_WTSSESSION_CHANGE` (`WTS_SESSION_LOCK`);
`WM_POWERBROADCAST` with `PBT_APMSUSPEND`. Both call the normal lock.

### Start with Windows

- Value `Latchkey` in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`:
  `"<exe path>" --tray`, plus `--data-dir` if one is in use. No administrator
  rights. Hidden in `--vault` mode.
- It then appears in Windows Settings → Apps → Startup and in Task Manager.
- Add a `VERSIONINFO` resource so Windows shows the name "Latchkey" and not just
  the file name.
- Disabling it in Windows leaves the value and records the state under
  `...\Explorer\StartupApproved\Run`. This format is **undocumented**: read it,
  never write it. If Windows has it disabled, the toggle shows off with "Turned
  off in Windows Settings" and opens `ms-settings:startupapps`.
- If enabled and the stored path no longer exists, rewrite it on launch. Do not
  take over an entry whose file still exists.
- Turning it off removes the value.

## Testing

Portable: settings and preference migration, including an old or unknown accent
byte. By hand: every preset in both themes. Windows: the lock messages can be
posted by the test; registry behaviour is checked by hand, restoring the registry
afterwards. Ask before the end-to-end run.

## Documentation updates

README, changelog, design guide (compact rows), runbook (startup entry), security, knowledge
base (data-format, ui, flows).
