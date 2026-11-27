# Custom UI themes

A UI theme sets the colors of DuskTerm's interface: the tab bar, the title bar, panels,
menus and settings. It is chosen in **Settings > Window > Theme**, as Tabby's Theme dropdown.

The dropdown lists, in this order:

1. **Follow the color scheme** (Italian "Segui lo schema colori"): the interface colors are
   derived from the terminal color scheme, as in Tabby. It follows the light or dark system
   preference only when the color scheme mode is Auto.
2. **Follow the system theme** (Italian "Segui il tema di sistema"): the interface takes one
   theme on a dark system and another on a light one, read from the desktop's light or dark
   preference (the XDG desktop portal on Linux). Two more rows appear under Theme: **Dark theme**,
   **Dusk Term** by default, and **Light theme**, **Light Raccoon** by default. Each lists the
   built-in and custom themes (config keys `appearance.dark_theme` and `appearance.light_theme`).
3. **Dusk Term**, the default (owner, 2026-11-27).
4. The eight built-in themes of 2026-11-26, below.
5. Your custom themes, one per file, sorted by name.

A configuration saved with the earlier provisional names keeps working: `"Dusk"` loads as
**Dusk Raccoon** and `"Dusk Light"` as **Light Raccoon**. Earlier builds saved their default,
**Follow the color scheme**, in every configuration: on the first start of this build (schema
version 1 to 2) that value becomes **Dusk Term** once (owner, 2026-11-27; the builds of
2026-11-26 moved it to Dusk Raccoon), and the old file is kept as `config.toml.v1.bak`. Choosing
**Follow the color scheme** again afterwards is kept.

**Dusk Term** became the default on 2026-11-27. It applies to new configurations, and to
configurations that never saved a theme. A configuration that saved a theme, including
**Dusk Raccoon** or **Follow the color scheme**, keeps it: choose **Dusk Term** in the dropdown
to switch.

Under a built-in theme the tab bar has the theme's background and the active tab its surface.
The settings sidebar and settings cards use the surface under every theme.

## Built-in themes

| Theme | Kind | background | surface | primary | accent | text | success | warning | error | info | text muted | violet |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Dusk Term | dark | #131313 | #242424 | #1D4669 | #1D4669 | #D6DBE5 | #6EE7B7 | #FCD34D | #F87171 | #7DD3FC | #74767B | #B39DF5 |
| Dusk Raccoon | dark | #0A1924 | #113E5D | #4EA8DE | #95FEA2 | #E2EDF5 | #6EE7B7 | #FCD34D | #F87171 | #7DD3FC | #87A9C2 | #C4B5FD |
| Light Raccoon | light | #F4F8FA | #E3EEF5 | #113E5D | #15803D | #0F2537 | #117B38 | #A15804 | #DC2626 | #0284C7 | #526E84 | #6D28D9 |
| Charcoal | dark | #1C1B19 | #262522 | #D4A373 | #8AB17D | #DFDCD6 | #8AB17D | #E9C46A | #E07A5F | #7F9EB2 | #969188 | #B8A1D9 |
| Warm Paper | light | #F5F2EB | #EAE5D9 | #3D5A80 | #588157 | #2B2A27 | #437050 | #885F16 | #BC4749 | #457B9D | #6A665E | #6B4E8A |
| Deep Raccoon | dark | #0B1D2B | #113E5D | #6CB4E0 | #B9A3F0 | #D8E3EB | #7FD1A0 | #E8C170 | #F2848A | #6FD0D8 | #93A9BA | #D4C4FA |
| Shallow Raccoon | light | #F4F7F9 | #E2EAF0 | #113E5D | #6B45B8 | #16293A | #1C6E43 | #8A5700 | #B0262C | #0B6A80 | #4C6376 | #7C3AED |
| Focus Dark | dark | #1C2026 | #252B33 | #86B3CC | #CDAA80 | #C8CED5 | #93BF98 | #D6B470 | #DB8E8E | #A3ADE0 | #8F98A2 | #B4A7D6 |
| Focus Light | light | #F3EFE6 | #E7E1D4 | #2E5A78 | #8A4F33 | #2C3036 | #3B6E48 | #7A5712 | #9E3B3B | #4A5FA0 | #5C6066 | #5E4A8C |

On 2026-11-27, in the eight themes after Dusk Term, text muted, warning and success were raised to
at least 4.5:1 on both background and surface, by moving only their HSL lightness (hue and
saturation kept). The owner's values were: Dusk Raccoon text muted #7FA3BE; Light Raccoon success
#16A34A, warning #D97706, text muted #56748B; Warm Paper success #4A7C59, warning #B57F1D, text
muted #78736A. The other themes already reached 4.5:1. Dusk Term is kept exactly as the owner gave
it. The violet column (added the same day; the owner's table has none) is the AI assistant's
color, at least 4.5:1 on the surface.

Where each color goes:

- **background**: the window, the tab bar and the title bar (file keys `background` and
  `chrome`).
- **surface**: panels, cards, menus, the command palette and the settings sidebar (file key
  `panel`).
- **text**: interface text (file key `chrome_text`); **text muted**: secondary text and borders.
- **accent**: highlights, headings and icons, and the selected item of lists, menus and button
  groups (its text in the background color; where that is below 4.5:1 on the accent, the text
  moves toward white or black until it reaches 4.5:1, as in Warm Paper, where it is black. Dusk
  Term keeps its background color, as the owner gave it).
- **primary**: primary buttons, links, focus rings, toggles that are on and the current-tab
  indicator.
- **success**, **warning**, **error**, **info**: status dots, notices, validation messages and
  badges.
- **violet**: the AI assistant's labels.

When the interface follows the color scheme, primary, the four status colors and violet come
from Dusk Raccoon on a dark scheme and from Light Raccoon on a light one. The accent is mint
(#95FEA2) on a dark scheme and Light Raccoon's accent (#15803D) on a light one. Text muted is the
scheme's text mixed 30% toward its background; when that is below 4.5:1 on the background or
the panel, only its HSL lightness moves (darker on a light scheme, lighter on a dark one) until
it reaches 4.5:1 on both. On Tabby Default Light it was #828282 (about 3.8:1) and is now #6B6B6B
(5.33:1 on the background, 4.55:1 on the panel).

## Terminal schemes of the built-in themes

Every built-in theme has a terminal color scheme of the same name, listed on the Color scheme page
after Dusk: its background is the theme's background, its text the theme's text (at least 7:1),
and ANSI colors 1 to 7 and 9 to 15 reach at least 3:1 on the background. They take the theme's
error, success, warning, primary, violet and info hues for red, green, yellow, blue, magenta and
cyan.

The first entry of each scheme list is **Follow the UI theme** (Italian "Segui il tema
dell'interfaccia"), the default of new configurations for both the dark and the light scheme: the
terminal takes the scheme of the UI theme in effect, including the dark or light theme chosen by
**Follow the system theme**. Under a custom theme it is the theme's background and text over the
palette of Dusk Raccoon (dark background) or Light Raccoon (light background). Under **Follow the
color scheme** it is Dusk Term's scheme in the dark slot and Light Raccoon's in the light slot.
A scheme saved by name in an existing configuration, such as `Brogrammer`, is kept.

## What a UI theme cannot change

A UI theme colors **only the interface**. The terminal keeps the colors of the color scheme chosen
on the Color scheme page: its background, text, the 16 ANSI colors, the cursor and the selection;
with **Follow the UI theme** that scheme is the theme's own, above. A theme file has no keys for
them, and a file that names one (for example `terminal_background` or `foreground`) is refused as
invalid.

## Making a theme in the app

**Settings > Window > Custom theme > Customize…** (Italian "Tema personalizzato",
"Personalizza…") opens the theme editor in a panel at the right of the settings page. The rest
of the window shows the colors while you edit them.

- **Start from** picks the colors to begin with: the current look (also when it follows the color
  scheme), any built-in theme or any custom theme. Left and Right, or a click, change it. A
  built-in theme is never edited in place: starting from one makes a copy named
  "<theme> copy". A custom theme is edited as it is. When the editor opens, it starts from the
  theme in effect.
- **Name** is the name shown in the Theme dropdown. It cannot be empty, the name of a built-in
  theme, of another custom theme, `Follow the color scheme` or `Follow the system theme`.
- One row per color, in the order of the table above: background, surface, primary, accent, text,
  success, warning, error, info, text muted, then violet. Each row has a swatch that opens the
  color picker of the tab colors and a hex field (`#RRGGBB` or `RRGGBB`, either case). A value
  that is not a color is marked "Invalid hex value" and refused: the theme keeps the last valid
  color, and Save waits until it is fixed. The background also colors the tab bar and the title
  bar.
- Under each color, its contrast: for background and surface, the text on them; for the other
  colors, the color on the background and on the surface, the lower of the two. Below 4.5:1 it
  reads "Low contrast", as a warning only: the color is kept.
- **Save** (or Enter, or Ctrl+S) writes `themes/<name>.toml` in the configuration folder, with
  `version = 1`, `base` from the background and every key above, and selects the theme: as
  `appearance.theme`, or, while the theme follows the system, as the dark or light theme. Nothing
  else in `config.toml` changes. A file of the same name that holds another theme is kept: the new
  one takes `<name>-2.toml`.
- Saving under a new name renames the theme: the old file is replaced by the new one and
  `config.toml` follows the new name.
- **Duplicate** starts an unsaved copy of the colors on screen.
- **Delete** (custom themes only) asks inside the window first, then removes the file. Where the
  configuration selected the theme, the default (Dusk Term, or Light Raccoon for the light theme)
  comes back.
- **Close** or Escape closes the editor; unsaved changes are dropped and the window shows the
  selected theme again.

## Where the files go

One `*.toml` file per theme in the `themes` folder of the configuration directory:

| System  | Folder                                                  |
|---------|---------------------------------------------------------|
| Linux   | `~/.config/duskterm/themes/` (or `$XDG_CONFIG_HOME/duskterm/themes/`) |
| macOS   | `~/Library/Application Support/duskterm/themes/`        |
| Windows | `%APPDATA%\duskterm\themes\`, or `data\themes\` next to `duskterm.exe` in portable mode |

`DUSKTERM_CONFIG_DIR`, when set, replaces the configuration directory, and the folder is
`$DUSKTERM_CONFIG_DIR/themes/`. DuskTerm creates the folder at startup.

Files with another extension are ignored, and so are subfolders. Changes are applied while
DuskTerm runs: adding, editing, renaming or removing a file updates the dropdown and repaints
the window, with no restart.

## Keys

| Key           | Type                         | Required | Meaning |
|---------------|------------------------------|----------|---------|
| `version`     | integer                      | yes      | File format version. Must be `1`. |
| `name`        | string                       | yes      | Name shown in the Theme dropdown and saved in `config.toml` as `appearance.theme`. Cannot be empty, `Follow the color scheme` or `Follow the system theme`. |
| `base`        | string, `"dark"` or `"light"`| no       | Theme that gives the colors this file leaves out: `"dark"` is **Dusk Raccoon** (the default), `"light"` is **Light Raccoon**. |
| `background`  | color                        | no       | Window and interface background, under the tabs and in settings. |
| `panel`       | color                        | no       | Raised surfaces: menus, dropdowns, side panels, dialogs. |
| `chrome`      | color                        | no       | Tab bar and title bar background. |
| `chrome_text` | color                        | no       | Interface text, inactive tab titles and window control glyphs. |
| `muted`       | color                        | no       | Secondary text and borders. |
| `text_muted`  | color                        | no       | Same as `muted`, with the name of the table above. When both are set, `text_muted` wins. |
| `accent`      | color                        | no       | Highlights, selected items, headings and icons. |
| `primary`     | color                        | no       | Primary buttons, links, focus rings, toggles and the current-tab indicator. |
| `success`     | color                        | no       | Success status: connected dot, added lines, success badges. |
| `warning`     | color                        | no       | Warning status and badges. |
| `error`       | color                        | no       | Errors: notices, validation messages, disconnected dot, delete actions. |
| `info`        | color                        | no       | Information badges. |
| `violet`      | color                        | no       | The AI assistant's labels. Keep it readable on `panel`. |

A color is a string `"#RRGGBB"` (hexadecimal, either case), such as `"#1A2E1A"`. Short forms,
alpha and color names are not accepted. A key left out takes the value of the `base` theme, so
files written before `primary`, `success`, `warning`, `error`, `info` and `violet` existed still
load, with those colors from the base. The format stays `version = 1`.
Unknown keys are refused.

If a custom theme has the same name as a built-in one, the custom theme replaces it and the
dropdown lists the name once. Two custom files with the same name: the first file by file name
wins.

## Example

`~/.config/duskterm/themes/forest.toml`:

```toml
version = 1
name = "Forest"
base = "dark"
background = "#102010"
panel = "#1A2E1A"
chrome = "#081008"
chrome_text = "#9FB59F"
muted = "#7A907A"
accent = "#E0C060"
```

A light variant that only changes the accent:

```toml
version = 1
name = "Paper"
base = "light"
accent = "#B03050"
```

## Errors

A file that cannot be loaded (invalid TOML, an unknown `version`, a bad color, a missing
`name`, an unknown key) is skipped, and the other files still load. Each skipped file shows one
line at the top of the settings page, such as:

```
Theme file forest.toml was not loaded: chrome: Invalid hex value
```

If the theme chosen in `config.toml` is no longer found, the interface follows the color scheme
until the file is back.
