//! Draws the window in many states. Set `TEXTFORGE_SCREENS` to a folder to keep the pictures.

mod common;

use common::Window;
use egui::{Key, Modifiers};
use textforge::app::commands::Command;
use textforge::app::{Page, Split};
use textforge::settings::{Settings, TabPlacement};
use textforge::ui::settings_page::Section;

const MARKDOWN: &str = include_str!("data/sample.md");
const PROSE: &str = include_str!("data/letter.txt");

fn settings(theme: &str, language: &str) -> Settings {
    let mut settings = Settings { language: language.into(), ..Settings::default() };
    settings.appearance.theme = theme.into();
    settings.writing.spell_check = false;
    settings
}

#[test]
fn every_part_of_the_window_can_be_drawn() {
    let mut w = Window::with(settings("default-dark", "de"));
    w.save("01-empty-dark");
    w.type_text(PROSE);
    w.command(Command::NewTab);
    w.open("notes.md", MARKDOWN);
    w.save("02-markdown-dark");
    w.command(Command::ToggleFormatted);
    w.save("03-markdown-raw-dark");
    w.command(Command::ToggleFormatted);
    w.command(Command::Replace);
    w.app().find.query.text = "forge".into();
    w.app().query_changed();
    w.app().find_step(true);
    w.steps(3);
    w.save("04-find-dark");
    w.app().find_in_tabs();
    w.steps(2);
    w.save("05-results-dark");
    w.app().results = None;
    w.app().close_find();

    w.click("Datei");
    w.save("06-menu-file");
    w.key(Modifiers::NONE, Key::Escape);
    w.click("Bearbeiten");
    w.save("07-menu-edit");
    w.key(Modifiers::NONE, Key::Escape);
    w.click("Ansicht");
    w.save("08-menu-view");
    w.key(Modifiers::NONE, Key::Escape);

    w.command(Command::SplitRight);
    w.command(Command::LineNumbers);
    w.save("09-split");
    w.command(Command::Unsplit);

    for (i, section) in
        [Section::Appearance, Section::Editor, Section::Files, Section::Writing, Section::Shortcuts, Section::System]
            .into_iter()
            .enumerate()
    {
        w.app().page = Page::Settings(section);
        w.steps(3);
        w.save(&format!("1{i}-settings"));
    }
    w.app().page = Page::Editor;
    for (i, command) in [
        Command::GoToLine,
        Command::Table,
        Command::Link,
        Command::FindInFiles,
        Command::PageSetup,
        Command::AssistWrite,
        Command::About,
        Command::RenameTab,
    ]
    .into_iter()
    .enumerate()
    {
        w.command(command);
        assert!(w.app().dialog.is_some(), "{command:?} opens a dialog");
        w.save(&format!("2{i}-dialog"));
        w.app().dialog = None;
        w.steps(2);
    }
    w.command(Command::ThemeEditor);
    w.save("30-theme-editor");
    w.command(Command::ThemeEditor);
    w.app().settings.appearance.toolbar = true;
    w.app().settings.appearance.tab_placement = TabPlacement::Bottom;
    w.steps(3);
    w.save("31-toolbar-tabs-bottom");
    w.app().settings.appearance.tab_placement = TabPlacement::BelowMenu;
    w.app().set_split(Some(Split::Down));
    w.steps(3);
    w.save("32-tabs-below-split-down");
}

#[test]
fn every_theme_can_be_drawn() {
    let themes = textforge::themes::Themes::load(std::path::Path::new("missing"));
    for theme in &themes.list {
        let mut w = Window::with(settings(&theme.id, "de"));
        w.open("notes.md", MARKDOWN);
        w.command(Command::Find);
        w.app().find.query.text = "forge".into();
        w.app().query_changed();
        w.steps(3);
        w.save(&format!("theme-{}", theme.id));
    }
}
