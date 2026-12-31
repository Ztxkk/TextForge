# Themes

A theme is a readable text file. It sets the colors of the whole window, not only of the text.

## In the program

View > Theme editor opens the editor next to your text. Every change is visible at once. You can save a built-in theme as a copy, rename, duplicate, delete, import, export and reset it.

"As in the system" in Settings > Appearance uses one theme for light and one for dark mode and switches together with the system.

## The file

Settings > System > Themes opens the folder for your own themes. Every `.toml` file there appears in the list.

```toml
name = "Harbor"
author = "Your name"
kind = "dark"              # light, dark, neutral or high-contrast

[style]
corner_radius = 6          # rounded corners
tab_line = true            # a line on the active tab
separators = false         # lines between the areas
opacity = 1.0              # below 1 the desktop shines through
contrast = 1.0             # makes text stand out more or less

[font]                     # optional
family = "Cascadia Mono"
size = 12

[colors]
window = "#10181f"
text = "#dde6ec"
accent = "#4fc3f7"
editor = "#16212a"
editor_text = "#e6eef3"
```

Colors that are missing come from the default theme of the same kind, so a short file is enough. A color is written as `#rrggbb` or, with transparency, as `#rrggbbaa`. If a file has a mistake, TextForge names it and keeps the current theme.

The files in [`themes`](../themes) show every color with its group: window, tabs, menus, controls, editor and Markdown.
