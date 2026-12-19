# Restyle

Status: agreed. Build after [platform split](platform-split.md), before
[connected accounts](connected-accounts.md); see the [roadmap](roadmap.md).

> **Implementing agent:** updating the docs is part of this task. The look is
> defined in the [design guide](../design-guide.md); this plan says how to get
> there.

The screenshots are kept locally and not tracked by git, so these links work only
on the owner's machine. Without them, follow the design guide.

References: [light](references/artcraft-menu-light.png),
[dark](references/artcfrat-menu-dark.png),
[settings](references/artcraft-settings-1.png),
[appearance settings](references/artcraft-settings-2.png).

## Goal

The Windows app follows the design guide, with side navigation in Settings. It
uses no noticeably more resources while idle.

## Non-goals

- New features or settings, or any behaviour change beyond navigation in Settings.
- Linux (it follows the guide when built).
- A custom title bar, animation, or a GPU or web toolkit.

## Design

| Component | Approach |
|---|---|
| Colours | `Theme` in `kit.rs` holds the guide's tokens. Keep the four accent tokens together and use them everywhere an accent appears, so [new settings](new-settings.md) can swap them. High Contrast uses system colours |
| Font | Embed Figtree Regular and SemiBold (static TTFs) as resources; load with `AddFontMemResourceEx`. Segoe UI if loading fails. Add the OFL licence file. Take the files from the official distribution and tell the owner the source |
| Buttons | Extend `draw_button`: square; Primary, Tonal, Outline, Danger, Icon |
| Text fields | Square frames painted by the parent, as now, with focus and error borders |
| Panels, dividers | Painted by the parent |
| Dropdown | **Keep the native `COMBOBOX`**, owner-draw its items and subclass it to paint the closed box. This keeps keyboard use, screen readers and the `CB_*` messages |
| Segmented control | Auto radio buttons, push-like, drawn with custom draw, so they stay radio buttons to assistive tools. Theme and X button choices |
| Toggle | Auto checkbox with custom draw. Build it now; [new settings](new-settings.md) first uses it |
| Side navigation | Settings shows General, Security or Appearance; only that section's controls exist. Later plans add Profile and Sync |
| Account list | One bordered panel, 56 px rows, dividers, row hover |
| Title bar | `DWMWA_CAPTION_COLOR` on Windows 11; the dark-mode flag as now elsewhere |

Verify the two "keep the native control" approaches work before building pages on
them. If one does not, tell the owner rather than replacing it with a custom
window.

Settings sections: **General** (X button, Quit), **Security** (auto-lock, password
cache, clipboard clear, change master password), **Appearance** (theme).

### Trap: saving settings

`on_settings_changed` reads all three duration combos at once. With sections,
some will not exist and would read as 0, which means **auto-lock never**. Change
it to start from the stored `Settings` and update only the control that changed.
Do the same for `on_ui_prefs_changed`. Add a test.

### Resources

Before starting, record for the tray-idle app: CPU time over 60 s, private bytes,
handle and GDI object counts, executable size. Afterwards, on the same machine:
no added CPU, private bytes up by no more than 2 MB, size up by no more than
0.5 MB. Report the numbers. Create GDI objects once per DPI and theme, and free
paint buffers after each paint.

## Steps

1. Record the baseline.
2. Tokens and font.
3. Buttons, fields, panels.
4. Account list.
5. Dropdown, segmented control, toggle.
6. Settings navigation.
7. End-to-end update, measurements, docs.

## Testing

- `tests/e2e/e2e.ps1`: navigate Settings sections, replace combo helpers for the
  two segmented controls, and update the "fits at minimum size" check. Ask before
  running.
- By hand: both themes, High Contrast, 100/150/200% scaling, keyboard only.

## Documentation updates

`../design-guide.md` (status, and anything that had to differ),
`../knowledge-base/ui.md` and `gotchas.md`, `../design-decisions.md`,
`../../README.md`. Delete `../gaps/settings-page-space.md` and its links,
including the warning in the `../development.md` settings recipe.
