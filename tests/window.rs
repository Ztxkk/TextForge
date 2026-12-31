//! The program as a user sees it: typing, files, tabs, search, sessions.

mod common;

use std::fs;

use common::{Dir, Window};
use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::Queryable;
use textforge::app::Split;
use textforge::app::commands::Command;
use textforge::cli::Launch;
use textforge::encoding::{LineEnding, TextEncoding};
use textforge::settings::{BackupMode, ExternalChange, Settings, StartMode};
use textforge::themes::Themes;
use textforge::ui::dialogs::Dialog;

const CTRL: Modifiers = Modifiers::COMMAND;

fn settings() -> Settings {
    let mut settings = Settings { language: "en".into(), ..Settings::default() };
    settings.appearance.theme = "default-light".into();
    settings.writing.spell_check = false;
    settings
}

/// Closes the window and opens the program again with the same data.
fn restart(mut w: Window, settings: Settings, launch: Launch) -> Window {
    w.app().exit();
    let Window { harness, dir } = w;
    drop(harness);
    Window::start(dir, settings, launch)
}

#[test]
fn typing_undo_and_keys() {
    let mut w = Window::new();
    w.type_text("hello world");
    w.key(Modifiers::NONE, Key::Enter);
    w.type_text("second");
    assert_eq!(w.text(), "hello world\nsecond");
    w.key(CTRL, Key::Z);
    w.key(CTRL, Key::Z);
    w.key(CTRL, Key::Z);
    assert_eq!(w.text(), "");
    w.key(CTRL, Key::Y);
    assert_eq!(w.text(), "hello world");
    w.key(CTRL, Key::A);
    w.type_text("x");
    assert_eq!(w.text(), "x");
}

#[test]
fn the_first_key_after_a_menu_reaches_the_text() {
    for way in ["mouse", "screen reader", "keyboard"] {
        let mut w = Window::new();
        w.open("a.txt", "line");
        for (i, (menu, item)) in [("File", "Save"), ("Edit", "Select all"), ("View", "Word wrap")].iter().enumerate() {
            for label in [menu, item] {
                let node = w.harness.get_all_by_label(label).next().unwrap();
                match way {
                    "mouse" => node.click(),
                    "screen reader" => node.click_accesskit(),
                    _ => {
                        node.focus();
                        w.harness.run_ok();
                        w.harness.key_press(Key::Enter);
                    }
                }
                // Only as many frames as the program asks for. More would hide the problem.
                w.harness.run_ok();
            }
            w.harness.event(Event::Text(i.to_string()));
            w.harness.run_ok();
            assert!(w.text().contains(&i.to_string()), "{way}, after {menu} > {item}: {}", w.text());
        }
    }
}

#[test]
fn copy_cut_and_paste() {
    let mut w = Window::new();
    w.type_text("one two");
    w.key(CTRL, Key::A);
    w.harness.event(Event::Copy);
    w.harness.step();
    let copied = |w: &Window| {
        w.harness.output().platform_output.commands.iter().find_map(|c| match c {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
    };
    assert_eq!(copied(&w).as_deref(), Some("one two"));
    w.harness.event(Event::Cut);
    w.harness.step();
    assert_eq!(copied(&w).as_deref(), Some("one two"));
    w.steps(2);
    assert_eq!(w.text(), "");
    w.paste("a\r\nb\u{1f600}\r\n");
    assert_eq!(w.text(), "a\nb\u{1f600}\n");
}

#[test]
fn a_file_is_opened_changed_and_saved_with_its_format() {
    let mut w = Window::new();
    let utf16: Vec<u8> =
        [0xff, 0xfe].into_iter().chain("Grüße\r\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
    let path = w.open("a.txt", &utf16);
    assert_eq!(w.app().docs.len(), 1, "the file takes the place of the empty tab");
    let doc = w.app().current();
    assert_eq!((doc.encoding, doc.line_ending), (TextEncoding::UTF16_LE, LineEnding::Crlf));
    w.type_text("x");
    assert!(w.app().current().needs_saving());
    w.key(CTRL, Key::S);
    assert!(!w.app().current().needs_saving());
    let expected: Vec<u8> =
        [0xff, 0xfe].into_iter().chain("xGrüße\r\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
    assert_eq!(fs::read(path).unwrap(), expected);
}

#[test]
fn a_character_that_the_encoding_lacks_never_reaches_the_file() {
    let mut w = Window::new();
    let path = w.open("a.txt", b"caf\xe9 cr\xe8me br\xfbl\xe9e, d\xe9j\xe0 vu, na\xefve");
    w.app().current().encoding = TextEncoding::from_id("windows-1252").unwrap();
    let before = fs::read(&path).unwrap();
    w.type_text("→");
    w.key(CTRL, Key::S);
    assert!(matches!(w.app().dialog, Some(Dialog::Unmappable { character: '→', .. })));
    assert_eq!(fs::read(&path).unwrap(), before);
    w.click("Save as UTF-8");
    assert!(fs::read_to_string(&path).unwrap().starts_with('→'));
}

#[test]
fn closing_asks_about_unsaved_changes() {
    let mut w = Window::new();
    let path = w.open("a.txt", "old");
    w.type_text("new ");
    w.key(CTRL, Key::W);
    assert!(matches!(w.app().dialog, Some(Dialog::SaveChanges { .. })));
    w.key(Modifiers::NONE, Key::Escape);
    assert!(w.app().dialog.is_none() && w.text() == "new old", "Escape keeps the tab");
    w.key(CTRL, Key::W);
    w.click("Don't save");
    assert_eq!((w.text().as_str(), fs::read_to_string(&path).unwrap().as_str()), ("", "old"));
    w.key(CTRL | Modifiers::SHIFT, Key::T);
    assert_eq!(w.text(), "new old", "the closed tab comes back with its changes");
    w.key(CTRL, Key::W);
    w.harness.get_by_role_and_label(egui::accesskit::Role::Button, "Save").click();
    w.steps(3);
    assert_eq!(fs::read_to_string(&path).unwrap(), "new old");
}

#[test]
fn changes_by_other_programs_are_noticed() {
    let mut w = Window::new();
    let path = w.open("a.txt", "one");
    w.type_text("mine ");
    fs::write(&path, "theirs, and longer").unwrap();
    w.key(CTRL, Key::S);
    assert!(matches!(w.app().dialog, Some(Dialog::Overwrite { .. })));
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs, and longer");
    w.click("Cancel");
    w.click("Reload from disk");
    assert_eq!(w.text(), "theirs, and longer");
    w.key(CTRL, Key::Z);
    assert_eq!(w.text(), "mine one", "reading the file again can be undone");
}

#[test]
fn the_file_watcher_reloads_unchanged_documents() {
    let mut settings = settings();
    settings.files.external_change = ExternalChange::Reload;
    let mut w = Window::with(settings);
    let path = w.open("a.txt", "one");
    w.steps(3);
    fs::write(&path, "two, from another program").unwrap();
    w.wait("reloading", |app| app.current().buffer.rope() == "two, from another program");
}

#[test]
fn unsaved_text_and_positions_survive_a_restart() {
    let mut w = Window::new();
    let path = w.open("a.txt", "one\ntwo\nthree");
    w.key(Modifiers::NONE, Key::ArrowDown);
    w.key(CTRL, Key::N);
    w.type_text("never saved");
    w.app().set_split(Some(Split::Down));
    w.steps(2);
    let mut w = restart(w, settings(), Launch::default());
    assert_eq!(w.app().docs.len(), 2);
    assert_eq!(w.app().split, Some(Split::Down));
    assert_eq!(w.text(), "never saved");
    assert!(w.app().current().needs_saving());
    assert_eq!(w.app().docs[0].path.as_deref(), Some(path.as_path()));
    assert_eq!(w.app().docs[0].views[0].cursors.selections.primary().head, 4);
}

#[test]
fn a_crash_loses_nothing_even_if_sessions_are_off() {
    let mut own = settings();
    own.files.start = StartMode::New;
    let mut w = Window::with(own.clone());
    w.type_text("precious");
    // The text is written about a second after the last change.
    std::thread::sleep(std::time::Duration::from_millis(1300));
    w.steps(3);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let Window { harness, dir } = w;
    // Nothing is told to the program. Only the lock goes away, as if the process had ended.
    drop(harness);
    let mut w = Window::start(dir, own.clone(), Launch::default());
    assert_eq!(w.text(), "precious");
    let mut w = restart(w, own, Launch::default());
    assert_eq!(w.text(), "", "after a normal end the window starts empty");
}

#[test]
fn files_from_the_command_line_open_at_a_line() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("b.txt");
    fs::write(&file, "1\n2\n3\n4").unwrap();
    let launch = Launch { files: vec![file], line: Some(3), ..Launch::default() };
    let mut w = Window::start(Dir::Own(dir), settings(), launch);
    assert_eq!(w.app().current().views[0].cursors.selections.primary().head, 4);
}

#[test]
fn find_and_replace() {
    let mut w = Window::new();
    w.type_text("cat Cat concat cat");
    w.key(CTRL, Key::F);
    w.harness.event(Event::Text("cat".into()));
    w.steps(3);
    assert_eq!(w.app().find.query.text, "cat");
    assert_eq!(w.app().current().matches.ranges.len(), 4);
    w.click("Whole words");
    w.click("Match case");
    assert_eq!(w.app().current().matches.ranges.len(), 2);
    w.key(Modifiers::NONE, Key::F3);
    assert_eq!(w.app().find.current, Some(15..18));
    w.key(Modifiers::NONE, Key::F3);
    assert_eq!(w.app().find.current, Some(0..3), "the search goes on at the start");
    w.key(CTRL, Key::H);
    w.app().find.replacement = "dog".into();
    w.click("Replace all");
    assert_eq!(w.text(), "dog Cat concat dog");
    w.key(Modifiers::NONE, Key::Escape);
    assert!(!w.app().find.open);
    w.key(CTRL, Key::Z);
    assert_eq!(w.text(), "cat Cat concat cat", "one step takes everything back");
}

#[test]
fn regular_expressions_in_all_tabs_and_in_files() {
    let mut w = Window::new();
    let folder = w.file("texts");
    fs::create_dir_all(folder.join("sub")).unwrap();
    fs::write(folder.join("a.txt"), "id=12\nid=x").unwrap();
    fs::write(folder.join("sub/b.txt"), "id=7").unwrap();
    fs::write(folder.join("c.log"), "id=9").unwrap();
    w.type_text("id=1 id=2");
    w.key(CTRL, Key::N);
    w.type_text("id=3");
    w.app().find.query.text = r"id=(\d+)".into();
    w.app().find.query.regex = true;
    w.app().query_changed();
    w.app().find_in_folder(folder, "*.txt".into(), true);
    w.wait("the search", |app| !app.results.as_ref().unwrap().running);
    assert_eq!(w.app().results.as_ref().unwrap().groups.len(), 2);
    let (source, hits) = w.app().results.as_ref().unwrap().groups[0].clone_first();
    w.app().show_hit(&source, hits.0, hits.1, hits.2);
    assert_eq!(w.app().docs.len(), 3);
    w.app().find.replacement = "$1!".into();
    let ctx = w.harness.ctx.clone();
    w.app().replace_all(&ctx, true);
    let texts: Vec<String> = w.app().docs.iter().map(|d| d.buffer.rope().to_string()).collect();
    assert_eq!(texts[..2], ["1! 2!", "3!"]);
}

/// The first match of a group, as arguments for `show_hit`.
trait CloneFirst {
    fn clone_first(&self) -> (textforge::app::Source, (usize, usize, usize));
}

impl CloneFirst for (textforge::app::Source, Vec<textforge::search::Hit>) {
    fn clone_first(&self) -> (textforge::app::Source, (usize, usize, usize)) {
        (self.0.clone(), (self.1[0].line, self.1[0].column, self.1[0].len))
    }
}

#[test]
fn macros_are_recorded_and_repeated_to_the_end() {
    let mut w = Window::new();
    w.type_text("a\nb\nc\nd");
    w.key(CTRL, Key::Home);
    w.command(Command::MacroRecord);
    w.type_text("- ");
    w.key(Modifiers::NONE, Key::ArrowDown);
    w.key(Modifiers::NONE, Key::Home);
    w.command(Command::MacroRecord);
    assert_eq!(w.text(), "- a\nb\nc\nd");
    let steps = w.app().last_macro.clone();
    let ctx = w.harness.ctx.clone();
    w.app().play(&ctx, &steps, Some(1));
    assert_eq!(w.text(), "- a\n- b\nc\nd");
    w.app().play(&ctx, &steps, None);
    assert!(w.text().starts_with("- a\n- b\n- c\n- "), "{}", w.text());
}

#[test]
fn tabs_can_be_moved_pinned_and_closed() {
    let mut w = Window::new();
    for text in ["one", "two", "three"] {
        w.type_text(text);
        w.key(CTRL, Key::N);
    }
    w.app().activate(2);
    w.command(Command::PinTab);
    let titles = |w: &mut Window| w.app().docs.iter_mut().map(|d| d.title()).collect::<Vec<_>>();
    assert_eq!(titles(&mut w)[..3], ["three", "one", "two"]);
    w.app().move_tab(1, 2);
    assert_eq!(titles(&mut w)[..3], ["three", "two", "one"]);
    w.key(CTRL, Key::Tab);
    assert_eq!(w.text(), "two");
    w.command(Command::CloseOthers);
    w.click("Don't save");
    assert_eq!(titles(&mut w), ["three", "two"], "the pinned tab stays");
}

#[test]
fn both_halves_of_a_split_window_show_the_same_text() {
    let mut w = Window::new();
    w.type_text(&"line\n".repeat(300));
    w.key(CTRL, Key::Home);
    w.command(Command::SplitRight);
    w.command(Command::SyncScroll);
    assert!(w.app().settings.view.sync_scroll);
    w.type_text("x");
    w.key(CTRL, Key::End);
    w.steps(3);
    let scroll = [w.app().view_scroll(0), w.app().view_scroll(1)];
    assert!(scroll[0].0.line > 200 && scroll[0] == scroll[1], "{scroll:?}");
    w.command(Command::FocusOther);
    w.key(CTRL, Key::Home);
    w.type_text("y");
    assert!(w.text().starts_with("yxline"));
}

#[test]
fn markdown_buttons_write_markdown() {
    let mut w = Window::new();
    w.type_text("title");
    w.command(Command::Heading1);
    assert_eq!(w.text(), "# title");
    assert!(w.app().current().formatted, "formatting switches the formatted view on");
    w.key(Modifiers::NONE, Key::End);
    w.key(Modifiers::NONE, Key::Enter);
    w.type_text("bold");
    w.key(Modifiers::SHIFT, Key::Home);
    w.click("Bold (Ctrl+B)");
    assert_eq!(w.text(), "# title\n**bold**");
    w.app().settings.editing.formatting = false;
    w.steps(2);
    assert!(w.harness.query_by_label("Bold (Ctrl+B)").is_none());
}

#[test]
fn backups_keep_the_old_version() {
    let mut own = settings();
    own.backup.mode = BackupMode::Simple;
    let mut w = Window::with(own);
    let path = w.open("a.txt", "old");
    w.type_text("new ");
    w.key(CTRL, Key::S);
    assert_eq!(fs::read_to_string(&path).unwrap(), "new old");
    let backup = fs::read_dir(path.parent().unwrap()).unwrap().flatten().map(|e| e.path());
    let backup: Vec<_> = backup.filter(|p| p.is_file() && *p != path).collect();
    assert_eq!(fs::read_to_string(&backup[0]).unwrap(), "old");
}

#[test]
fn themes_change_the_whole_window_and_are_saved() {
    let mut w = Window::new();
    w.command(Command::ThemeEditor);
    let color = egui::Color32::from_rgb(1, 2, 3);
    w.app().theme_editor.as_mut().unwrap().theme.colors.window = color;
    w.app().theme_editor.as_mut().unwrap().theme.name = "Mine".into();
    w.steps(2);
    assert_eq!(w.harness.ctx.global_style().visuals.panel_fill, color, "the preview is live");
    w.click("Save as a copy");
    let id = w.app().settings.appearance.theme.clone();
    let folder = w.app().paths.themes();
    let saved = Themes::load(&folder);
    assert_eq!((saved.get(&id).unwrap().name.as_str(), saved.get(&id).unwrap().colors.window), ("Mine", color));
    w.click("Delete");
    w.click("Really delete?");
    assert!(Themes::load(&folder).get(&id).is_none());
    assert_eq!(w.app().settings.appearance.theme, "system");
}

#[test]
fn settings_and_shortcuts_are_kept() {
    let mut w = Window::new();
    w.key(CTRL, Key::Comma);
    w.click("Keyboard");
    w.click("Ctrl+N");
    w.key(CTRL | Modifiers::ALT, Key::J);
    w.key(Modifiers::NONE, Key::Escape);
    assert_eq!(w.app().settings.shortcuts["new-tab"], "Ctrl+Alt+J");
    w.key(CTRL | Modifiers::ALT, Key::J);
    assert_eq!(w.app().docs.len(), 2);
    let file = w.app().paths.settings();
    assert_eq!(Settings::load(&file).0.shortcuts["new-tab"], "Ctrl+Alt+J");
}

#[test]
fn a_large_file_opens_in_the_background_and_stays_fast() {
    let mut w = Window::new();
    let line = "The quick brown fox jumps over the lazy dog, again and again.\n";
    let size = 60 * 1024 * 1024;
    w.open("large.log", line.repeat(size / line.len()));
    w.wait("loading", |app| app.current().loading.is_none());
    assert_eq!(w.app().current().buffer.rope().len_lines(), size / line.len() + 1);
    w.key(CTRL, Key::End);
    w.type_text("end");
    let start = std::time::Instant::now();
    w.steps(20);
    let frame = start.elapsed() / 20;
    // Generous, because the tests run without optimization and next to each other.
    assert!(frame.as_millis() < 120, "{frame:?} for each frame");
    w.app().find.open = true;
    w.app().find.query.text = "lazy".into();
    w.app().query_changed();
    w.wait("the search", |app| app.current().matches.ranges.len() == size / line.len());
    w.key(CTRL, Key::S);
    w.wait("saving", |app| !app.current().saving && !app.current().needs_saving());
}

#[test]
fn a_log_file_gets_the_time_when_it_is_opened() {
    let mut w = Window::new();
    w.open("diary.txt", ".LOG\nfirst");
    let text = w.text();
    assert!(text.starts_with(".LOG\nfirst\n") && text.ends_with('\n') && text.lines().count() == 3, "{text}");
}

#[test]
fn every_command_runs_without_a_crash() {
    for command in Command::ALL {
        // These leave the program or open something outside of it.
        if matches!(
            command,
            Command::NewWindow
                | Command::Open
                | Command::SaveAs
                | Command::Reveal
                | Command::Print
                | Command::Website
                | Command::Feedback
        ) {
            continue;
        }
        let mut w = Window::new();
        w.open("a.md", "# One\n\n- two  \n- three\n\n| a | b |\n|---|---|\n| 1 | 2 |\n");
        w.command(*command);
        w.type_text("z");
        w.steps(2);
    }
}
