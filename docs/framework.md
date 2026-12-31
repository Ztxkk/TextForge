# Why egui

TextForge needs a window that looks the same on Windows and Linux, starts fast, can be themed completely and works with a keyboard and a screen reader. These libraries were compared in 2026.

| | Look and themes | Accessibility | Text | Size and start | Verdict |
|---|---|---|---|---|---|
| **egui 0.38** | everything can be drawn as wanted | AccessKit for UI Automation and AT-SPI | own editor needed, good font layout | one file, under half a second | chosen |
| iced 0.14 | very good | none yet | a simple editor | similar | no screen reader |
| Slint 1 | good | good | no control over large texts | similar | own license terms, less control |
| GTK 4 | looks foreign on Windows | good on Linux | GtkSourceView is strong | many libraries on Windows | too heavy on Windows |
| Tauri | web technology | good | good editors exist | needs WebView2 or WebKitGTK | memory, different engines |
| Qt | very good | very good | strong | large | C++ bindings, license duties |
| Win32 and GTK twice | native | very good | native | smallest | two programs to maintain |

egui draws the window again only when something happens, so an idle window needs nearly no processor time.

The text itself does not use the text field of egui. That one lays out the whole text for each change, which is too slow for large files. TextForge keeps the text in a [rope](https://docs.rs/ropey) and lays out only the lines that are visible.

What this choice costs: no right-to-left order, emoji in one color, and file dialogs are the only native parts of the window.
