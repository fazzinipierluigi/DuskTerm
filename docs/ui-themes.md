# Custom UI themes

A UI theme sets the colors of DuskTerm's interface: the tab bar, the title bar, panels,
menus and settings. It is chosen in **Settings > Window > Theme**, as Tabby's Theme dropdown.

The dropdown lists, in this order:

1. **Follow the color scheme**: the interface colors are derived from the terminal color scheme
   (the default, as in Tabby).
2. The built-in themes **Dusk** and **Dusk Light**. Their colors are provisional and may change
   after the owner's review.
3. Your custom themes, one per file, sorted by name.

## What a UI theme cannot change

A UI theme colors **only the interface**. The terminal always keeps the colors of the color
scheme chosen on the Color scheme page: its background, text, the 16 ANSI colors, the cursor and
the selection. A theme file has no keys for them, and a file that names one (for example
`terminal_background` or `foreground`) is refused as invalid.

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
| `name`        | string                       | yes      | Name shown in the Theme dropdown and saved in `config.toml` as `appearance.theme`. Cannot be empty or `Follow the color scheme`. |
| `base`        | string, `"dark"` or `"light"`| no       | Theme that gives the colors this file leaves out: `"dark"` is **Dusk** (the default), `"light"` is **Dusk Light**. |
| `background`  | color                        | no       | Window and interface background, under the tabs and in settings. |
| `panel`       | color                        | no       | Raised surfaces: menus, dropdowns, side panels, dialogs. |
| `chrome`      | color                        | no       | Tab bar and title bar background. |
| `chrome_text` | color                        | no       | Interface text, inactive tab titles and window control glyphs. |
| `muted`       | color                        | no       | Secondary text and borders. |
| `accent`      | color                        | no       | Active tab marker, selected rows, toggles and focus. |

A color is a string `"#RRGGBB"` (hexadecimal, either case), such as `"#1A2E1A"`. Short forms,
alpha and color names are not accepted. A key left out takes the value of the `base` theme.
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
