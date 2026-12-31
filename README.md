<img src="assets/textforge.svg" width="72" align="left" alt="">

# TextForge

A fast, customizable text editor for Windows and Linux. It opens as simply as Notepad and adds what is missing there: themes you can edit live, real search, several cursors, macros and split views. It is not an IDE and does not want to become one.

![Formatted Markdown in the dark theme](docs/images/markdown-dark.png)

[Download](https://github.com/Ztxkk/TextForge/releases/latest) · [Changes](CHANGELOG.md) · [Compared with Notepad](docs/notepad-comparison.md) · [Make a theme](docs/themes.md)

## What it does

**Everyday writing**
- Tabs in the title bar: reorder, pin, rename, reopen. Unsaved text comes back after a restart, and also after a crash.
- Headings, bold, lists, checklists, links and tables with one click. They are stored as plain Markdown, and one key switches between the formatted and the raw view.
- Spelling check with the dictionaries of your system, and optional autocorrect.
- Printing with header, footer and margins.

**When you need more**
- Find and replace with whole words, case and regular expressions, in one text, in all tabs or in a folder.
- Several cursors, column selection, and commands for lines: sort, join, split, move, remove duplicates.
- Macros that you record, name and repeat to the end of the document.
- Two views side by side or on top of each other, of the same or of different documents, with common scrolling if you like.

**Careful with your files**
- UTF-8, UTF-16 and 25 older encodings are detected, shown and converted. If a character does not fit into an encoding, TextForge asks before it writes anything.
- Files are written completely or not at all. Changes by other programs are noticed. Backup copies are optional.

**Yours**
- 11 themes, among them light, dark, neutral and high contrast. The theme editor changes every color with a live preview.
- Menu, toolbar, status bar, tabs, font, spacing, cursor, scrolling and nearly every shortcut can be changed.
- English, German, French, Spanish, Italian, Dutch, Polish and Brazilian Portuguese. TextForge follows the language of your system. A [language file](docs/languages.md) adds more.

There is no account, no telemetry and no online service.

| | |
|---|---|
| ![Theme editor](docs/images/theme-editor.png) | ![Search and replace](docs/images/search.png) |
| ![Split view](docs/images/split.png) | ![Settings](docs/images/settings.png) |

## Install

All files are on the [release page](https://github.com/Ztxkk/TextForge/releases/latest). `SHA256SUMS` lists their checksums.

| System | File |
|---|---|
| Windows 10 and 11 | `textforge-…-windows-x64-setup.exe`, installs for the current user without administrator rights |
| Windows, portable | `textforge-…-windows-x64-portable.zip`, keeps all data in its own folder |
| Windows on ARM | the same two files with `arm64` |
| Debian, Ubuntu, Mint | `sudo apt install ./textforge-…-linux-x86_64.deb` |
| Fedora, openSUSE | `sudo dnf install ./textforge-…-linux-x86_64.rpm` |
| Other Linux systems | `textforge-…-linux-x86_64.tar.gz`, extract it and run `./install.sh` |
| Linux on ARM | the same files with `aarch64` |

The Windows files are not signed, so SmartScreen may warn about an unknown publisher. The Linux version needs glibc 2.35 or newer and X11 or Wayland.

TextForge never makes itself the default program. [How to choose it](docs/default-editor.md).

## Build it yourself

You need [Rust](https://rustup.rs) 1.96 or newer. On Windows, the Visual Studio build tools or a MinGW toolchain are needed as well.

```sh
git clone https://github.com/Ztxkk/TextForge
cd TextForge
cargo run --release
```

`cargo test` runs all tests, also without a screen. [CONTRIBUTING.md](CONTRIBUTING.md) explains the structure of the code.

## Where things are kept

| | Windows | Linux |
|---|---|---|
| Settings, themes, languages, dictionaries | `%APPDATA%\TextForge` | `~/.config/textforge` |
| Unsaved text, history, log | `%LOCALAPPDATA%\TextForge` | `~/.local/state/textforge` |

A folder named `TextForgeData` next to the program, `--data-dir` or the variable `TEXTFORGE_HOME` replace both.

## Known limits

- The whole text is kept in memory. TextForge asks before it opens files over 1 GB.
- The formatted view works up to 2 MB. Larger files open as plain text.
- Text that runs from right to left is stored correctly but not displayed in the right order.
- Emoji have one color.
- Pictures in Markdown are shown as text.

The [comparison with Notepad](docs/notepad-comparison.md) lists every function and what is different.

## License

TextForge is made by ZTXk and licensed under the [MIT License](LICENSE). The programs contain [libraries and fonts by others](THIRD-PARTY-LICENSES.txt).
