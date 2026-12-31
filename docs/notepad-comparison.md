# Compared with Notepad

This list checks TextForge against Notepad of Windows 11, as described by the public sources below at the end of 2026. Every function is either there or named as a limit.

**Yes**: works. **Different**: there, but in another way. **No**: missing, with the reason.

## Files and windows

| Notepad | TextForge | Notes |
|---|---|---|
| Tabs in the title bar | Yes | also reorder, pin, rename, close others, position below the menu or at the bottom |
| New tab, new window | Yes | `Ctrl+N`, `Ctrl+Shift+N` |
| Open, save, save as, save all | Yes | with the file dialogs of the system |
| Close tab, close window, exit | Yes | asks about unsaved changes |
| Reopen a closed tab | Yes | also with text that was not saved |
| Recent files | Yes | can be cleared and switched off |
| Session comes back, with unsaved text | Yes | also after a crash; can be switched off |
| Mark for unsaved changes | Yes | on the tab and in the status bar |
| Open files in a tab or in a window | Yes | |
| Open by drag and drop, "Open with", default program | Yes | [default-editor.md](default-editor.md) |
| Notice changes by other programs | Yes | reload, keep or overwrite |
| `.LOG` in the first line adds the time | Yes | |
| Print, page setup with `&f &p &d &t &l &c &r` | Yes | with the print dialog of Windows. On Linux through `lp` from CUPS |

## Editing

| Notepad | TextForge | Notes |
|---|---|---|
| Undo, redo, cut, copy, paste, delete, select all | Yes | undo in many steps |
| Find, find next, find previous, replace, replace all | Yes | |
| Match case, wrap around | Yes | the search always goes on at the other end |
| Go to line | Yes | also with a column |
| Time and date with `F5` | Yes | the format can be changed |
| Search the web with `Ctrl+E` | Yes | the search page can be chosen; the default is Bing, as in Notepad |
| Insert Unicode control characters | Yes | they can also be made visible |
| Right-to-left reading order | No | the interface library has no support for it. The text itself stays intact |
| Zoom in, out, reset | Yes | keys, mouse wheel, status bar |
| Word wrap, status bar | Yes | |
| Font, style, size | Yes | also weight and line spacing |

## Formatting

| Notepad | TextForge | Notes |
|---|---|---|
| Bold, italic, strikethrough | Yes | |
| Headings, title, subtitle, body text | Yes | |
| Bulleted and numbered lists, nested lists | Yes | also checklists |
| Links | Yes | |
| Tables: insert, add and remove rows and columns | Different | the cells are edited as Markdown on the line of the cursor |
| Clear formatting | Yes | |
| Formatted and raw view | Yes | `Ctrl+Shift+M` or the status bar |
| Switch all formatting off | Yes | Settings > Editor |
| Pictures | No | only seen in test versions of Notepad so far. The text stays intact |

## Writing help

| Notepad | TextForge | Notes |
|---|---|---|
| Spelling check, suggestions, ignore, add to dictionary | Yes | dictionaries of Windows, or Hunspell on Linux |
| Autocorrect | Yes | off at first |
| Language of the check, file types | Yes | |
| Write, Rewrite, Summarize | Different | a program of your choice does the work, for example a language model on your computer with [Ollama](https://ollama.com). Off at first, no account, nothing is sent without your consent |
| Shape and length of a rewrite | Yes | shorter, longer, formal, casual |

## Encodings and appearance

| Notepad | TextForge | Notes |
|---|---|---|
| ANSI, UTF-8, UTF-8 with BOM, UTF-16 LE and BE | Yes | and 25 more encodings |
| Windows, Unix and old Mac line endings | Yes | also converts them |
| Status bar: position, characters, zoom, line ending, encoding | Yes | also words and state; each part can be hidden |
| Light, dark, as in the system | Yes | and more [themes](themes.md) |
| Language of the system | Different | eight languages, others appear in English |
| Works with a screen reader | Different | controls have names and roles, and the visible lines, the cursor and the selection are passed to UI Automation and AT-SPI. This has not been tried with people who use a screen reader |
| Signing in with a Microsoft account | No | not needed for anything |

## Not in Notepad

Regular expressions, search in all tabs and folders, several cursors, column selection, macros, commands for lines, split views with common scrolling, line numbers, visible spaces, theme editor, changeable shortcuts, toolbar, backups, full screen.

## Sources

- [Help in Notepad](https://support.microsoft.com/en-us/windows/help-in-notepad-4d68c388-2ff2-0e7f-b706-35fb2ab88a8c), Microsoft
- [Notepad and Paint updates, January 2026](https://blogs.windows.com/windows-insider/2026/01/21/notepad-and-paint-updates-begin-rolling-out-to-windows-insiders/), Windows Insider Blog
- [Tables in Notepad](https://www.techpowerup.com/343249/microsoft-adds-tables-to-notepad-in-windows-11-insider-update), TechPowerUp
- [Pictures in Notepad](https://www.windowslatest.com/2026/02/19/exclusive-microsoft-is-adding-image-support-to-notepad-on-windows-11/), Windows Latest
- [Windows Notepad](https://en.wikipedia.org/wiki/Windows_Notepad), Wikipedia
