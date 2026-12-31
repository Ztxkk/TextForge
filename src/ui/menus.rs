//! The menu bar, the toolbars and the context menu of the editor.

use egui::{Button, MenuBar, Response, Ui, vec2};

use super::icons::Icon;
use super::widgets::{
    Face, FontStyle, divider, flat_button, hint, menu_config, menu_row, menu_separator, menu_style, popup, scrolling,
    submenu, tool,
};
use crate::app::commands::Command::{self, *};
use crate::app::{App, Page};
use crate::editor::buffer::word_at;
use crate::editor::edit::EditCommand;
use crate::encoding::TextEncoding;
use crate::formatting::commands::FormatCommand;
use crate::formatting::table::{TableOp, is_table};
use crate::i18n::t;
use crate::ui::dialogs::Dialog;

pub const HEIGHT: f32 = 40.0;

const HEADINGS: [Command; 6] = [Heading1, Heading2, Heading3, Heading4, Heading5, Heading0];
const LISTS: [Command; 4] = [BulletList, NumberedList, TaskList, Quote];

/// Invisible characters that a text may need, with their names.
pub const CONTROL_CHARACTERS: [(char, &str); 13] = [
    ('\u{200e}', "LRM"),
    ('\u{200f}', "RLM"),
    ('\u{200d}', "ZWJ"),
    ('\u{200c}', "ZWNJ"),
    ('\u{202a}', "LRE"),
    ('\u{202b}', "RLE"),
    ('\u{202d}', "LRO"),
    ('\u{202e}', "RLO"),
    ('\u{202c}', "PDF"),
    ('\u{2066}', "LRI"),
    ('\u{2067}', "RLI"),
    ('\u{2068}', "FSI"),
    ('\u{2069}', "PDI"),
];

pub fn bar(app: &mut App, ui: &mut Ui) {
    let colors = app.colors;
    ui.spacing_mut().item_spacing.x = 2.0;
    MenuBar::new().config(menu_config()).style(menu_style as fn(&mut egui::Style)).ui(ui, |ui| {
        ui.set_min_height(HEIGHT - 8.0);
        let mut first: Option<Response> = None;
        let mut menu = |ui: &mut Ui, app: &mut App, label: &str, content: &mut dyn FnMut(&mut App, &mut Ui)| {
            let button = Button::new(label).min_size(vec2(0.0, 30.0));
            let (response, _) = egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
                ui.set_min_width(240.0);
                scrolling(ui, |ui| content(app, ui));
            });
            first.get_or_insert(response);
        };
        menu(ui, app, t("menu.file"), &mut file);
        menu(ui, app, t("menu.edit"), &mut edit);
        menu(ui, app, t("menu.view"), &mut view);
        menu(ui, app, t("menu.tools"), &mut tools);
        app.menu_id = first.map(|r| r.id);

        if app.settings.editing.formatting && app.settings.appearance.formatting_toolbar && app.page == Page::Editor {
            ui.add_space(6.0);
            divider(ui, &colors, 20.0);
            ui.add_space(4.0);
            formatting(app, ui);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let selected = app.page != Page::Editor;
            let label = hint(app, Settings);
            if flat_button(
                ui,
                Face::Icon(Icon::Gear),
                vec2(34.0, 30.0),
                &label,
                selected,
                colors.text,
                colors.button_hover,
            )
            .clicked()
            {
                app.queue.push(Settings);
            }
        });
    });
}

fn file(app: &mut App, ui: &mut Ui) {
    app.menu_items(ui, &[Some(NewTab), Some(NewWindow), Some(Open)]);
    if app.settings.files.recent_files {
        submenu(ui, t("menu.recent"), |ui| recent(app, ui));
    }
    app.menu_items(
        ui,
        &[Some(Save), Some(SaveAs), Some(SaveAll), Some(Reload), None, Some(PageSetup), Some(Print), None],
    );
    app.menu_items(ui, &[Some(CloseTab), Some(CloseAll), Some(ReopenTab), Some(CloseWindow), Some(Exit)]);
}

fn recent(app: &mut App, ui: &mut Ui) {
    let files = app.history.recent.clone();
    if files.is_empty() {
        menu_row(ui, t("menu.no-recent"), "", None, false);
        return;
    }
    for path in &files {
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        let folder = path.parent().and_then(|p| p.file_name()).unwrap_or_default().to_string_lossy();
        let row = menu_row(ui, &name, &folder, None, true);
        if row.clicked() {
            app.open_path(path, None);
            ui.close();
        }
        row.on_hover_text(path.display().to_string());
    }
    menu_separator(ui);
    if menu_row(ui, t("menu.clear-recent"), "", None, true).clicked() {
        app.history.recent.clear();
        ui.close();
    }
}

fn edit(app: &mut App, ui: &mut Ui) {
    app.menu_items(ui, &[Some(Undo), Some(Redo), None, Some(Cut), Some(Copy), Some(Paste), Some(Delete), None]);
    app.menu_items(
        ui,
        &[Some(Find), Some(FindNext), Some(FindPrevious), Some(Replace), Some(FindInFiles), Some(GoToLine)],
    );
    app.menu_items(ui, &[None, Some(SelectAll)]);
    submenu(ui, t("menu.selection"), |ui| {
        app.menu_items(
            ui,
            &[Some(SelectLine), Some(SelectNext), Some(SelectOccurrences), None, Some(CaretAbove), Some(CaretBelow)],
        );
    });
    submenu(ui, t("menu.lines"), |ui| {
        app.menu_items(
            ui,
            &[
                Some(DuplicateLine),
                Some(DeleteLine),
                Some(MoveLineUp),
                Some(MoveLineDown),
                Some(JoinLines),
                Some(SplitLines),
            ],
        );
        app.menu_items(
            ui,
            &[
                None,
                Some(SortAscending),
                Some(SortDescending),
                Some(ReverseLines),
                Some(RemoveDuplicates),
                Some(RemoveEmpty),
            ],
        );
        app.menu_items(
            ui,
            &[None, Some(TrimTrailing), Some(Indent), Some(Outdent), Some(TabsToSpaces), Some(SpacesToTabs)],
        );
    });
    submenu(ui, t("menu.case"), |ui| app.menu_items(ui, &[Some(Uppercase), Some(Lowercase), Some(Capitalize)]));
    if app.settings.editing.formatting {
        submenu(ui, t("menu.format"), |ui| format_menu(app, ui));
    }
    submenu(ui, t("menu.control-characters"), |ui| control_characters(app, ui));
    app.menu_items(ui, &[None, Some(DateTime), Some(SearchWeb)]);
}

fn format_menu(app: &mut App, ui: &mut Ui) {
    app.menu_items(ui, &[Some(Bold), Some(Italic), Some(Strikethrough), Some(InlineCode), None]);
    app.menu_items(ui, &HEADINGS.map(Some));
    app.menu_items(ui, &[None]);
    app.menu_items(ui, &LISTS.map(Some));
    app.menu_items(ui, &[None, Some(Link), Some(Table), Some(ClearFormatting)]);
}

fn control_characters(app: &mut App, ui: &mut Ui) {
    app.menu_items(ui, &[Some(ControlCharacters), None]);
    for (c, name) in CONTROL_CHARACTERS {
        if menu_row(ui, name, &format!("U+{:04X}", c as u32), None, true).clicked() {
            app.execute(&ui.ctx().clone(), EditCommand::Insert(c.into()));
            app.refocus = true;
            ui.close();
        }
    }
}

fn view(app: &mut App, ui: &mut Ui) {
    submenu(ui, t("menu.zoom"), |ui| app.menu_items(ui, &[Some(ZoomIn), Some(ZoomOut), Some(ZoomReset)]));
    submenu(ui, t("menu.split"), |ui| {
        app.menu_items(
            ui,
            &[Some(SplitRight), Some(SplitDown), Some(SyncScroll), None, Some(FocusOther), Some(Unsplit)],
        );
    });
    if app.settings.editing.formatting {
        app.menu_items(ui, &[Some(ToggleFormatted)]);
    }
    app.menu_items(
        ui,
        &[None, Some(WordWrap), Some(LineNumbers), Some(Whitespace), None, Some(StatusBar), Some(Toolbar)],
    );
    app.menu_items(ui, &[None, Some(AlwaysOnTop), Some(Fullscreen), Some(ThemeEditor)]);
}

fn tools(app: &mut App, ui: &mut Ui) {
    submenu(ui, t("menu.macros"), |ui| {
        app.menu_items(ui, &[Some(MacroRecord), Some(MacroPlay), Some(MacroRepeat), Some(MacroSave)]);
        if app.history.macros.is_empty() {
            return;
        }
        menu_separator(ui);
        for (i, item) in app.history.macros.clone().iter().enumerate() {
            submenu(ui, &item.name, |ui| {
                if menu_row(ui, t("command.macro-play"), "", None, app.recording.is_none()).clicked() {
                    app.last_macro = item.steps.clone();
                    app.queue.push(MacroPlay);
                    ui.close();
                }
                if menu_row(ui, t("command.macro-repeat"), "", None, app.recording.is_none()).clicked() {
                    app.last_macro = item.steps.clone();
                    app.queue.push(MacroRepeat);
                    ui.close();
                }
                if menu_row(ui, t("button.delete"), "", None, true).clicked() {
                    app.history.macros.remove(i);
                    ui.close();
                }
            });
        }
    });
    submenu(ui, t("menu.assistant"), |ui| {
        app.menu_items(ui, &[Some(AssistWrite), Some(AssistRewrite), Some(AssistSummarize)]);
    });
    app.menu_items(
        ui,
        &[Some(SpellCheck), None, Some(Settings), Some(ThemeEditor), None, Some(Website), Some(Feedback), Some(About)],
    );
}

/// Headings, lists and character styles, next to the menus.
fn formatting(app: &mut App, ui: &mut Ui) {
    let colors = app.colors;
    let menu = |ui: &mut Ui, app: &mut App, face: Face, label: &str, items: &[Command]| {
        let button = flat_button(ui, face, vec2(34.0, 30.0), label, false, colors.text, colors.button_hover);
        popup(&button, false, |ui| app.menu_items(ui, &items.iter().copied().map(Some).collect::<Vec<_>>()));
    };
    menu(ui, app, Face::Text("H", FontStyle::Bold), t("menu.headings"), &HEADINGS);
    menu(ui, app, Face::Icon(Icon::List), t("menu.lists"), &LISTS);
    tool(app, ui, Bold, Face::Text("B", FontStyle::Bold));
    tool(app, ui, Italic, Face::Text("I", FontStyle::Italic));
    tool(app, ui, Strikethrough, Face::Text("S", FontStyle::Strikethrough));
    tool(app, ui, Link, Face::Icon(Icon::Link));
    tool(app, ui, Table, Face::Icon(Icon::Table));
    tool(app, ui, ClearFormatting, Face::Icon(Icon::Eraser));
}

/// The optional toolbar for files, editing and macros.
pub fn toolbar(app: &mut App, ui: &mut Ui) {
    let colors = app.colors;
    ui.spacing_mut().item_spacing.x = 2.0;
    let groups: [&[(Command, Icon)]; 6] = [
        &[(NewTab, Icon::New), (Open, Icon::Open), (Save, Icon::Save), (Print, Icon::Print)],
        &[(Cut, Icon::Cut), (Copy, Icon::Copy), (Paste, Icon::Paste)],
        &[(Undo, Icon::Undo), (Redo, Icon::Redo)],
        &[(Find, Icon::Search), (Replace, Icon::Replace), (ZoomIn, Icon::ZoomIn), (ZoomOut, Icon::ZoomOut)],
        &[(WordWrap, Icon::Wrap), (LineNumbers, Icon::Numbers), (SplitRight, Icon::Split)],
        &[(MacroRecord, if app.recording.is_some() { Icon::Stop } else { Icon::Record }), (MacroPlay, Icon::Play)],
    ];
    ui.horizontal_centered(|ui| {
        for (i, group) in groups.into_iter().enumerate() {
            if i > 0 {
                divider(ui, &colors, 20.0);
            }
            for (command, icon) in group {
                tool(app, ui, *command, Face::Icon(*icon));
            }
        }
    });
}

/// The menu after a click with the right button.
pub fn context(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let pane = app.focus;
    let index = app.current_index();
    let selection = app.docs[index].views[pane].cursors.selections.primary();
    if app.is_spell_checked(index) {
        let rope = app.docs[index].buffer.rope();
        let range = word_at(rope, selection.start());
        let word = rope.slice(range.clone()).to_string();
        if !word.is_empty() && app.spell.is_misspelled(&word) {
            let suggestions = app.spell.suggestions(&word).map(<[String]>::to_vec);
            match suggestions {
                None => _ = menu_row(ui, t("spelling.searching"), "", None, false),
                Some(list) if list.is_empty() => _ = menu_row(ui, t("spelling.none"), "", None, false),
                Some(list) => {
                    for text in list.iter().take(5) {
                        if menu_row(ui, text, "", None, true).clicked() {
                            app.replace_word(&ctx, range.clone(), text);
                            ui.close();
                        }
                    }
                }
            }
            if menu_row(ui, t("spelling.add"), "", None, true).clicked() {
                if let Err(error) = app.spell.add_word(&word) {
                    app.notice_error(crate::app::describe(&error));
                }
                ui.close();
            }
            if menu_row(ui, t("spelling.ignore"), "", None, true).clicked() {
                app.spell.ignore(&word);
                ui.close();
            }
            menu_separator(ui);
        }
    }
    app.menu_items(ui, &[Some(Undo), None, Some(Cut), Some(Copy), Some(Paste), Some(Delete), Some(SelectAll), None]);
    if app.settings.editing.formatting {
        let in_table = app.docs[index].formatted && is_table(app.docs[index].buffer.rope(), selection.head);
        if in_table {
            submenu(ui, t("menu.table"), |ui| {
                for (op, key) in [
                    (TableOp::RowAbove, "table.row-above"),
                    (TableOp::RowBelow, "table.row-below"),
                    (TableOp::ColumnLeft, "table.column-left"),
                    (TableOp::ColumnRight, "table.column-right"),
                    (TableOp::DeleteRow, "table.delete-row"),
                    (TableOp::DeleteColumn, "table.delete-column"),
                    (TableOp::DeleteTable, "table.delete"),
                ] {
                    if menu_row(ui, t(key), "", None, true).clicked() {
                        app.execute(&ctx, EditCommand::Format(FormatCommand::Table(op)));
                        app.refocus = true;
                        ui.close();
                    }
                }
            });
        }
        submenu(ui, t("menu.format"), |ui| format_menu(app, ui));
    }
    if app.settings.assistant.enabled {
        submenu(ui, t("menu.assistant"), |ui| {
            app.menu_items(ui, &[Some(AssistWrite), Some(AssistRewrite), Some(AssistSummarize)]);
        });
    }
    submenu(ui, t("menu.control-characters"), |ui| control_characters(app, ui));
    app.menu_items(ui, &[Some(SearchWeb)]);
}

/// Encodings, for the status bar and the settings. Calls `chosen` with the one that was clicked.
pub fn encodings(ui: &mut Ui, current: Option<TextEncoding>, mut chosen: impl FnMut(TextEncoding)) {
    let mut row = |ui: &mut Ui, encoding: TextEncoding| {
        if menu_row(ui, &encoding.name(), "", Some(current == Some(encoding)), true).clicked() {
            chosen(encoding);
            ui.close();
        }
    };
    for encoding in TextEncoding::UNICODE {
        row(ui, encoding);
    }
    menu_separator(ui);
    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
        for encoding in TextEncoding::legacy() {
            row(ui, encoding);
        }
    });
}

/// Reads the file again with another encoding, after a question if that would lose changes.
pub fn reopen_with(app: &mut App, encoding: TextEncoding) {
    let doc = app.current();
    let id = doc.id;
    if doc.buffer.is_modified() {
        app.dialog = Some(Dialog::Reload { doc: id, encoding: Some(encoding) });
    } else {
        app.reload(id, Some(encoding));
    }
}
