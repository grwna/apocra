# Design guide

How Latchkey's interface should look. **Status: proposed, not yet implemented.**
The app today uses rounded corners, Segoe UI and a brighter blue (`#2F6FEB`)
(`src/ui/kit.rs`).

The style follows the ArtCraft launcher. Borrow the style, not its logo, artwork
or name. Colours below were sampled from screenshots of it; sizes are estimates
from them.

## Principles

1. **Flat and square.** No shadows, gradients or rounded corners.
2. **Borders and tone give structure.** 1 px lines, and surfaces that step
   slightly in brightness.
3. **One accent, used sparingly:** where you are, what is selected, what has focus.
4. **Quiet hierarchy.** Weight and a muted colour separate levels, more than size.
5. **Room to breathe**, with consistent spacing.
6. **Nothing moves.** No animation, so nothing costs anything while idle.

## Colour

| Token | Dark | Light | Used for |
|---|---|---|---|
| `page` | `#0D0E11` | `#F5F6F8` | window background |
| `bar` | `#111216` | `#FFFFFF` | toolbar strip |
| `panel` | `#14161B` | `#FFFFFF` | cards, grouped settings, rows |
| `input` | `#161920` | `#F7F8FA` | fields, idle navigation and segments |
| `control` | `#1B1F27` | `#F7F8FA` | tonal buttons |
| `selected` | `#1E222D` | `#FFFFFF` | active segment or nav item, closed dropdown |
| `divider` | `#222630` | `#E5E8EE` | lines inside a panel |
| `border` | `#2B3039` | `#D3D8E2` | panels, buttons, fields |
| `border-strong` | `#404957` | `#C9D0DD` | open menus, toggle track |
| `text` | `#F2F3F5` | `#1A1D23` | primary text |
| `muted` | `#A0A3AC` | `#5B5F69` | descriptions, placeholders, idle labels |
| `accent` | `#5468FF` | `#3B54E5` | underlines, focus and selection borders |
| `accent-fill` | `#3B54E5` | `#3B54E5` | primary button and menu selection, with white text |
| `accent-hover` | `#4A61F0` | `#4A61F0` | hovered primary button |
| `accent-pressed` | `#3248C9` | `#3248C9` | pressed primary button |
| `danger` | `#F0716B` | `#C62F2A` | destructive text and errors (today's values) |

`divider` in light mode is chosen, not sampled. `accent-fill` uses the darker blue
in both themes: white on `#5468FF` is 4.4:1, just under the 4.5:1 guideline.

In light mode `selected` is white on a `#F7F8FA` track, so the accent underline
and bold label must carry the state. Borders are deliberately faint (about 1.4:1),
so never rely on a border alone to show that something is focused or selected.

### Accent presets

Blue is the default and the values above. The user can choose one of the others in
Settings. `accent` differs by
theme; the other three are the same in both.

| Preset | `accent` dark | `accent` light and `accent-fill` | `accent-hover` | `accent-pressed` |
|---|---|---|---|---|
| Blue | `#5468FF` | `#3B54E5` | `#4A61F0` | `#3248C9` |
| Violet | `#9B7BFF` | `#6D45D9` | `#7A54E3` | `#5B37BC` |
| Teal | `#2BB8AE` | `#0B7A73` | `#0D837B` | `#09655F` |
| Green | `#45B36B` | `#1F7A43` | `#23834A` | `#196437` |
| Orange | `#F08A3C` | `#B45309` | `#BB5A0E` | `#944407` |
| Pink | `#F06BA8` | `#BE2F6E` | `#C93A79` | `#9E255A` |

White text on every fill and hover colour is at least 4.5:1 (computed). The
presets other than Blue have not been seen on screen.

## Type

**Font:** Figtree (SIL Open Font License), embedded in the app, in Regular and
SemiBold. The references appear to use it; a screenshot cannot confirm this.
Include its licence file. Fall back to Segoe UI, and for characters Figtree lacks.
Paths and codes use Consolas.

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
- Control height 36; list row 56; navigation item 48.
- All values pass through DPI scaling.

## Components

### Buttons

All square with a 1 px border and a centred SemiBold label. At most one primary
button per page or row.

| Kind | Fill | Use |
|---|---|---|
| Primary | `accent-fill`, white text, border the same colour | the main action: Unlock, Save, Get PW |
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
  inset. The current or hovered item is filled `accent-fill` with white text.

### Segmented control

For two to four fixed choices (theme, X button). Equal cells joined by shared
borders. Active: `selected` fill, SemiBold `text`. Idle: `input` fill, `muted`.

### Toggle

For on/off settings: a square track 40×20 with `border-strong`, holding a square
thumb. On: `accent-fill` track, white thumb on the right. Always with a text label.

### Panels and setting rows

A `panel` box with a `border`. Each row: label over a muted description on the
left, control on the right, `divider` lines inset 20 between rows. Section headings
sit **outside** and above their panel.

### Navigation and tabs

Joined boxes; the active one has a `selected` fill, `text` colour and a 2 px
`accent` line along the bottom. Settings uses a vertical list on the left with a
back arrow above it.

### Account list

Rows in one bordered `panel`, separated by `divider`. Body title, secondary second
line, actions on the right. Hover fills the row one step brighter.

### Menus, dialogs, status

Menus follow the open dropdown. Destructive confirmations may stay native dialogs.
Status text is Small and muted, errors in `danger`.

## Page layouts

| Page | Layout |
|---|---|
| Lock, setup | a centred panel no wider than 400, fields stacked, one primary button |
| Account list | `bar` with search and icon buttons; list panel below; status at the foot |
| Edit | title, then one panel of labelled fields; Save (primary) and Cancel (outline) |
| Settings | side navigation (General, Security, Appearance; later Profile, Sync) and grouped panels |
| Popup | list layout at 16 margin, no side navigation |

Keep the native title bar, coloured to match `bar` where Windows allows it. A
custom title bar would lose snap layouts and accessibility for little gain.

## Accessibility and states

- Every control is reachable by keyboard and shows focus.
- Selection and state never depend on colour alone.
- Icon-only buttons keep a text name and a tooltip.
- Under Windows High Contrast, use system colours. (Not handled today.)
- Check every screen in both themes at 100%, 150% and 200% scaling.

## Platforms

The tokens and components apply to a Linux app too, as GTK CSS. It keeps GTK's own widgets and restyles them.

## Performance rules

- No GPU toolkit, web view, animation, or timer for visual effects.
- Paint only when something changes; keep no off-screen buffers between paints.
- Nothing visual may run while the window is hidden.
