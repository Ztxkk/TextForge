# Contributing

Bug reports and pull requests are welcome. For a larger change, please open an issue first, so that nobody works on something that does not fit.

## What fits

TextForge is a text editor for everyone. Project trees, terminals, debuggers and language servers do not belong here. A new function should not get in the way of somebody who only wants to write a note.

## Report a bug

Say what you did, what you expected and what happened. The version is under Tools > About TextForge. Problems are written to the log, see Settings > System > Sessions and log. Look at the log before you attach it, it can contain file names.

## Work on the code

```sh
cargo run                                      # start it
cargo test                                     # all tests, no screen needed
cargo fmt && cargo clippy --all-targets -- -D warnings
```

The tests need a graphics driver. On Linux without a graphics card, `mesa-vulkan-drivers` is enough. Set `TEXTFORGE_SCREENS` to a folder, and `cargo test --test screens` stores a picture of every part of the window there.

`TEXTFORGE_HOME=some/folder cargo run` keeps your own settings out of it.

| Folder | Content |
|---|---|
| `src/editor` | Text buffer, cursors, commands, layout and the view that draws the text |
| `src/formatting` | Markdown: parsing, buttons, tables |
| `src/app` | The state of the window, commands, files, macros |
| `src/ui` | Everything that is drawn around the text |
| `src/platform` | What differs between Windows and Linux |
| `src/*.rs` | Encodings, files, search, sessions, settings, themes, spelling, printing |
| `tests/window.rs` | The whole program, used through its interface |
| `tools` | Scripts that use the built program in a real window |

[Why egui](docs/framework.md) explains the choice of the interface library.

- Every change of the text goes through an `EditCommand`. That is why undo, macros and several cursors work everywhere.
- Slow work runs in the background and reports back as a `Done` value.
- Texts of the interface are in `locales`. A new text needs an entry in every language file, and a test checks that.
- After a change of the dependencies, run `python tools/third_party.py`.

## License

Your contribution is published under the [MIT License](LICENSE).
