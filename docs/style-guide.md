# Style guide

How Apocra's interface looks, implemented in `crates/win/src/ui/`. Inter is
bundled in the exe (DEFLATE-compressed), so the UI font is the same on every
machine. Monospace text in the UI uses Consolas; the debug terminal uses the
system default console font.

## Brand

Apocra is a portable offline password manager for Windows. It ships as a single
`.exe` with no installer, webview, separate runtime, or network access. The UI
is a normal window and a system tray popup.

The tokens, components and layouts in this guide are the visual source of truth.

## Principles

1. **Sharp and flat.** Use 0–2 px corner radii; no drop shadows or glossy gradients.
2. **Borders and tone give structure.** 1 px lines, and surfaces that step
   slightly in brightness.
3. **One accent, used sparingly:** where you are, what is selected, what has focus.
4. **Quiet hierarchy.** Weight and a muted colour separate levels, more than size.
5. **Room to breathe**, with consistent spacing.
6. **Nothing moves.** No animation, so nothing costs anything while idle.

## Colour

| Token | Dark | Light | Used for |
|---|---|---|---|
| `page` | `#14171D` | `#F4F6F8` | window background |
| `bar` | `#14171D` | `#FFFFFF` | toolbar and title bar |
| `panel` | `#1E222B` | `#FFFFFF` | cards, grouped settings, rows |
| `input` | `#1E222B` | `#FFFFFF` | fields and idle controls |
| `control` | `#1E222B` | `#FFFFFF` | tonal buttons |
| `selected` | subtle dark-sage tint | subtle sage tint | selected item or control |
| `divider` | `#2E3440` | `#D0D7DE` | lines inside a panel |
| `border` | `#2E3440` | `#D0D7DE` | panels, buttons, fields |
| `border-strong` | `#404957` | `#C9D0DD` | open menus, toggle track |
| `text` | `#E5E9F0` | `#1F2328` | primary text |
| `muted` | `#8A94A6` | `#57606A` | descriptions, placeholders, idle labels |
| `accent` | `#6CC49B` | `#6CC49B` | underlines, focus and selection borders |
| `accent-fill` | `#6CC49B` | `#6CC49B` | primary button and selected controls |
| `accent-hover` | lighter sage | lighter sage | hovered primary button |
| `accent-pressed` | darker sage | darker sage | pressed primary button |
| `danger` | `#F0716B` | `#C62F2A` | destructive actions and errors |

The accent is fixed: `#6CC49B` is the only brand accent. Use dark ink
(`#14171D`) on sage-filled controls in both themes. Hover and pressed treatments
stay within the sage palette. A selected item also has a visible accent bar; do
not rely on colour alone for focus or selection.

## Type

**UI font:** Inter 18pt Regular and SemiBold, embedded in the exe
(DEFLATE-compressed) and registered
for the process with `AddFontMemResourceEx`. GDI sees them as `Inter 18pt`
(weight 400) and `Inter 18pt SemiBold` (weight 600). If registering fails, the UI
uses Segoe UI. Fonts are always created with `OUT_TT_PRECIS` and an explicit
family, never `FF_DONTCARE`, which let Windows pick a blocky bitmap font.
Inter is licensed under the SIL Open Font License 1.1.
**Monospace:** `Consolas` for paths and codes (the vault path on the
invalid-vault page and the CSV header on the import page). The debug terminal
uses the system default console font.
Icon glyphs request Segoe MDL2 Assets.

| Style | Size at 96 DPI | Weight | Colour | Used for |
|---|---|---|---|---|
| Title | 20 | SemiBold | `text` | page titles |
| Section | 16 | SemiBold | `text` | headings between panels |
| Body | 14 | Regular | `text` | labels, row titles, fields |
| Secondary | 13 | Regular | `muted` | descriptions, second lines |
| Button | 13 | SemiBold | `text` | buttons, active segments |
| Small | 12 | Regular | `muted` | status line, hints |

Sentence case everywhere.

## Space and size

- Spacing steps: 4, 8, 12, 16, 24, 32.
- Panel padding 20; gap between panels 12; page margin 24 (16 in the popup).
- Control height 36; list row 56, compact 40; navigation item 48.
- All values pass through DPI scaling.

## Components

### Buttons

All square with a 1 px border and a centred SemiBold label. At most one primary
button per page or row.

| Kind | Fill | Use |
|---|---|---|
| Primary | `accent-fill`, `#14171D` text, border the same colour | the main action: Unlock, Save, Copy, Hide |
| Tonal | `control` | important secondary actions |
| Outline | transparent | everything else |
| Danger | transparent, `danger` text | Delete, Remove |
| Icon | transparent, 36×36 (24×24 inline) | back, settings, copy, overflow |

Hover: fill one step brighter (darker in light mode). Pressed: `selected`.
Keyboard focus: `accent` border. Disabled: `muted` text, no hover.

### Text fields

`input` fill, `border`, square, 36 high, 12 inner padding. Muted placeholder. An
optional muted icon on the left (search) and control or hint on the right (filter
arrow, Show). Focus: `accent` border. Error: `danger` message below the field.

### Dropdown

- **Closed:** a box like a button, `selected` fill, value on the left, solid
  down-triangle on the right.
- **Open:** a panel just below with `border-strong`, items 36 high with 4 px
  inset. The current or hovered item has a subtle sage-tinted fill and a
  1–2 px `#6CC49B` bar on the left.

### Segmented control

For two to four fixed choices (theme, X button). Equal cells joined by shared
borders. Active: `selected` fill, SemiBold `text`. Idle: `input` fill, `muted`.

### Toggle

For on/off settings: a square track 40×20 with `border-strong`, holding a square
thumb. On: `accent-fill` track, white thumb on the right. Always with a text label.
In a setting row the label is the row's title and also the control's accessible
name. Keyboard focus: an `accent` outline around the whole control.

### Panels and setting rows

A `panel` box with a `border`. Each row: label over a muted description on the
left, control on the right, `divider` lines inset 20 between rows. Section headings
sit **outside** and above their panel.

### Navigation and tabs

Joined boxes; the active one has a `selected` fill, `text` colour and a 2 px
`accent` line along the bottom. The list screen uses **Accounts | Secrets** tabs
above the search toolbar in both the main window and the tray popup. Settings
uses a vertical list on the left with a back arrow above it.

### Account list

Rows in one bordered `panel`, separated by `divider`. Body title, secondary second
line, actions on the right. Hover fills the row one step brighter.

**Compact** (a preference): one line 40 high. Body title first, then email ·
username in secondary with their copy icons. When space is short the title is
favoured. A compact secret is name then key, with no value, separator or Show.
The accent stays fixed in both densities.

### Menus, dialogs, status

Menus follow the open dropdown. Destructive confirmations use a custom modal
matching the active theme's `panel` and `border`, with a solid crimson `Delete`
button and an outlined `Cancel` button. The messages are:

- Account: `Delete "X"? Its password cannot be recovered.`
- Secret: `Delete "X"? Its value cannot be recovered.`
- Tag: `Delete tag "X"? It will be removed from all accounts and secrets. No entry is deleted.`

Status text is Small and muted, errors in `danger`.

### Icons and images

| Asset | Use |
|---|---|
| `../assets/branding/apocra.png` | Source for the main application icon |
| `../assets/branding/apocra_shield.png` | Filled shield-key above the lock-screen heading |
| `../assets/branding/apocra_shield_hollow.png` | Title-bar mark and unlocked tray icon source |
| `../assets/branding/apocra_shield_hollow_locked.png` | Locked tray icon source |
| `../assets/branding/banner-lean.jpg` | README banner |

The title bar and tray glyphs must remain legible at their smallest sizes. Do not
add the shield mark to the tray popup. The normal and locked system-tray glyphs
are separate assets.

## Page layouts

| Page | Layout |
|---|---|
| Profile pages | Add profile and Start fresh follow Lock, setup. Remove and Delete profile follow Edit, with a Danger main button |
| Lock, setup | with profiles, a Profile dropdown above the password, and Add profile (outline) and Remove profile (danger) on their own row; filled shield-key, `Apocra is locked` heading, then a centred panel no wider than 400, fields stacked, one primary button |
| Account list | `bar` with search and icon buttons; list panel below; `Copy` action; status at the foot |
| Edit | title, then one panel of labelled fields; Save (primary) and Cancel (outline) |
| Settings | side navigation (General, Security, Appearance, and Profile with profiles) and grouped panels |
| Popup | list layout at 16 margin, no side navigation |

Use a custom flat title bar: a small shield-key mark and `Apocra` on the left;
flat minimize (`—`), maximize (`□`) and close (`×`) buttons on the right,
separated by 1 px hairline dividers. Preserve keyboard access, Windows snap
layouts, resizing and accessible names.

The tray menu's quit action is `Quit Apocra`.

## Accessibility and states

- Every control is reachable by keyboard and shows focus.
- Selection and state never depend on colour alone.
- Icon-only buttons keep a text name and a tooltip.
- Under Windows High Contrast, use system colours.
- Check every screen in both themes at 100%, 150% and 200% scaling.

## Platforms

The tokens and components apply to a Linux app too, as GTK CSS. It keeps GTK's own widgets and restyles them.

## Performance rules

- No GPU toolkit, web view, animation, or timer for visual effects.
- Paint only when something changes; keep no off-screen buffers between paints.
- Nothing visual may run while the window is hidden.
