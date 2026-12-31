//! Questions and small forms on top of the window.

use std::ops::Range;
use std::path::PathBuf;

use egui::{Align, Color32, Context, Frame, Id, Key, Layout, Margin, Modal, RichText, ScrollArea, TextEdit, Ui, vec2};

use super::icons::logo;
use super::widgets::{bold, button, field, primary_button, switch};
use crate::app::commands::Command;
use crate::app::{App, Macro, Page, Picked};
use crate::assist::{Run, Task};
use crate::editor::buffer::Edit;
use crate::editor::edit::EditCommand;
use crate::encoding::TextEncoding;
use crate::file_io::DiskStamp;
use crate::formatting::commands::FormatCommand;
use crate::i18n::{t, tf};
use crate::print::PageSetup;
use crate::ui::settings_page::Section;

pub enum Dialog {
    SaveChanges {
        doc: u64,
    },
    /// The file holds bytes that saving would change.
    Lossy {
        doc: u64,
    },
    /// Another program has changed the file since it was opened.
    Overwrite {
        doc: u64,
    },
    /// The encoding lacks a character of the text.
    Unmappable {
        doc: u64,
        path: PathBuf,
        character: char,
        position: usize,
    },
    Message {
        title: String,
        text: String,
    },
    LargeFile {
        path: PathBuf,
        size: u64,
        line: Option<usize>,
    },
    /// Reading the file again would drop changes.
    Reload {
        doc: u64,
        encoding: Option<TextEncoding>,
    },
    GoTo {
        line: String,
    },
    Rename {
        doc: u64,
        name: String,
    },
    Link {
        text: String,
        url: String,
    },
    Table {
        columns: usize,
        rows: usize,
    },
    FindInFiles {
        recursive: bool,
    },
    PageSetup(PageSetup),
    /// Windows has a dialog of its own for this.
    Print {
        printers: Vec<String>,
        printer: Option<String>,
    },
    MacroRepeat {
        times: usize,
        to_end: bool,
    },
    MacroSave {
        name: String,
    },
    Assist(Assist),
    About,
}

/// A request to the external program that writes text.
pub struct Assist {
    task: Task,
    instruction: String,
    doc: u64,
    revision: u64,
    range: Range<usize>,
    source: String,
    run: Option<Run>,
    error: Option<String>,
}

impl Assist {
    pub fn new(command: Command, doc: u64, revision: u64, range: Range<usize>, source: String) -> Self {
        let task = match command {
            Command::AssistRewrite => Task::Rewrite,
            Command::AssistSummarize => Task::Summarize,
            _ => Task::Write,
        };
        Self { task, instruction: String::new(), doc, revision, range, source, run: None, error: None }
    }
}

/// What to do with a dialog after it was drawn.
enum Next {
    Stay(Dialog),
    Close,
}

struct Pressed {
    ok: bool,
    /// The second choice, where there is one.
    other: bool,
    cancel: bool,
}

/// The buttons at the end of a dialog. Enter stands for the first one.
fn buttons(app: &App, ui: &mut Ui, ok: &str, other: Option<&str>, cancel: Option<&str>, enabled: bool) -> Pressed {
    ui.add_space(12.0);
    let mut pressed = Pressed { ok: false, other: false, cancel: false };
    // A fixed height, because this layout would take all the space that an earlier dialog has left.
    let size = egui::vec2(ui.available_width(), 32.0);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
        if let Some(cancel) = cancel {
            pressed.cancel = button(ui, cancel).clicked();
        }
        if let Some(other) = other {
            pressed.other = button(ui, other).clicked();
        }
        pressed.ok = ui.add_enabled_ui(enabled, |ui| primary_button(ui, &app.colors, ok).clicked()).inner;
    });
    let nothing_focused = ui.ctx().memory(|m| m.focused()).is_none();
    pressed.ok |= enabled && nothing_focused && ui.input(|i| i.key_pressed(Key::Enter));
    pressed
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(bold(text, 18.0));
    ui.add_space(4.0);
}

fn focus_once(ui: &Ui, response: &egui::Response) {
    let id = Id::unique("dialog-focus");
    if ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(true) {
        response.request_focus();
        ui.ctx().data_mut(|d| d.insert_temp(id, false));
    }
}

fn entered(ui: &Ui, response: &egui::Response) -> bool {
    response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

pub fn show(app: &mut App, ctx: &Context) {
    let Some(dialog) = app.dialog.take() else {
        ctx.data_mut(|d| d.insert_temp(Id::unique("dialog-focus"), true));
        return;
    };
    let width: f32 = match &dialog {
        Dialog::Assist(_) => 620.0,
        Dialog::FindInFiles { .. } | Dialog::PageSetup(_) => 480.0,
        _ => 420.0,
    };
    let frame = Frame::popup(&ctx.global_style()).fill(app.colors.dialog).inner_margin(Margin::same(20));
    let shown =
        Modal::new(Id::unique("dialog")).backdrop_color(Color32::from_black_alpha(90)).frame(frame).show(ctx, |ui| {
            ui.set_width(width.min(ctx.content_rect().width() - 60.0));
            content(app, ui, dialog)
        });
    // Escape and a click beside the dialog are the same as the button that changes nothing.
    let close = shown.should_close();
    match shown.inner {
        Next::Stay(dialog) if !close => {
            // The dialog may have opened another one.
            app.dialog.get_or_insert(dialog);
        }
        Next::Stay(Dialog::SaveChanges { .. }) => app.stop_closing(),
        _ => {}
    }
    if app.dialog.is_none() {
        app.refocus = app.page == Page::Editor && !app.find.focus;
        ctx.data_mut(|d| d.insert_temp(Id::unique("dialog-focus"), true));
    }
}

fn title_of(app: &mut App, doc: u64) -> String {
    app.doc(doc).map(|d| d.title()).unwrap_or_default()
}

fn content(app: &mut App, ui: &mut Ui, dialog: Dialog) -> Next {
    let ctx = ui.ctx().clone();
    let cancel = Some(t("button.cancel"));
    match dialog {
        Dialog::SaveChanges { doc } => {
            heading(ui, t("dialog.save-changes"));
            let name = title_of(app, doc);
            ui.label(tf("dialog.save-changes-text", &[&name]));
            let pressed = buttons(app, ui, t("command.save"), Some(t("button.dont-save")), cancel, true);
            if pressed.ok {
                app.save(doc, None);
                return Next::Close;
            }
            if pressed.other {
                app.discard_and_continue(doc);
                return Next::Close;
            }
            if pressed.cancel {
                app.stop_closing();
                return Next::Close;
            }
            Next::Stay(Dialog::SaveChanges { doc })
        }
        Dialog::Lossy { doc } => {
            heading(ui, t("dialog.lossy"));
            let encoding = app.doc(doc).map(|d| d.encoding.name()).unwrap_or_default();
            ui.label(tf("dialog.lossy-text", &[&encoding]));
            let pressed = buttons(app, ui, t("command.save-as"), Some(t("button.save-anyway")), cancel, true);
            if pressed.ok {
                app.pick_save_path(doc, None);
                return Next::Close;
            }
            if pressed.other {
                if let Some(path) = app.doc(doc).and_then(|d| d.path.clone()) {
                    app.save_to(doc, path);
                }
                return Next::Close;
            }
            if pressed.cancel {
                app.stop_closing();
                return Next::Close;
            }
            Next::Stay(Dialog::Lossy { doc })
        }
        Dialog::Overwrite { doc } => {
            heading(ui, t("dialog.overwrite"));
            let name = title_of(app, doc);
            ui.label(tf("dialog.overwrite-text", &[&name]));
            let pressed = buttons(app, ui, t("command.save-as"), Some(t("button.overwrite")), cancel, true);
            if pressed.ok {
                app.pick_save_path(doc, None);
                return Next::Close;
            }
            if pressed.other {
                if let Some(path) = app.doc(doc).and_then(|d| d.path.clone()) {
                    app.save_to(doc, path);
                }
                return Next::Close;
            }
            if pressed.cancel {
                app.stop_closing();
                return Next::Close;
            }
            Next::Stay(Dialog::Overwrite { doc })
        }
        Dialog::Unmappable { doc, path, character, position } => {
            heading(ui, t("dialog.unmappable"));
            let encoding = app.doc(doc).map(|d| d.encoding.name()).unwrap_or_default();
            let shown = format!("{character} (U+{:04X})", character as u32);
            ui.label(tf("dialog.unmappable-text", &[&encoding, &shown]));
            let pressed = buttons(app, ui, t("button.save-as-utf8"), Some(t("button.show")), cancel, true);
            if pressed.ok {
                if let Some(d) = app.doc(doc) {
                    d.encoding = TextEncoding::UTF8;
                    app.save_to(doc, path);
                }
                return Next::Close;
            }
            if pressed.other {
                if let Some(index) = app.index_of(doc) {
                    app.activate(index);
                    let rope = app.docs[index].buffer.rope();
                    let position = position.min(rope.len_chars());
                    let line = rope.char_to_line(position);
                    let column = position - rope.line_to_char(line);
                    app.go_to(index, line, column, 1);
                }
                return Next::Close;
            }
            if pressed.cancel { Next::Close } else { Next::Stay(Dialog::Unmappable { doc, path, character, position }) }
        }
        Dialog::Message { title, text } => {
            heading(ui, &title);
            ui.label(&text);
            let pressed = buttons(app, ui, t("button.ok"), None, None, true);
            if pressed.ok { Next::Close } else { Next::Stay(Dialog::Message { title, text }) }
        }
        Dialog::LargeFile { path, size, line } => {
            heading(ui, t("dialog.large-file"));
            let size_text = format!("{:.1}", size as f64 / (1024.0 * 1024.0 * 1024.0));
            ui.label(tf("dialog.large-file-text", &[&path.display(), &size_text]));
            let pressed = buttons(app, ui, t("command.open"), None, cancel, true);
            if pressed.ok {
                app.load_new(path, line);
                return Next::Close;
            }
            if pressed.cancel { Next::Close } else { Next::Stay(Dialog::LargeFile { path, size, line }) }
        }
        Dialog::Reload { doc, encoding } => {
            heading(ui, t("dialog.reload"));
            let name = title_of(app, doc);
            ui.label(tf("dialog.reload-text", &[&name]));
            let pressed = buttons(app, ui, t("command.reload"), None, cancel, true);
            if pressed.ok {
                app.reload(doc, encoding);
                return Next::Close;
            }
            if pressed.cancel { Next::Close } else { Next::Stay(Dialog::Reload { doc, encoding }) }
        }
        Dialog::GoTo { mut line } => {
            heading(ui, t("command.go-to-line"));
            let lines = app.current().buffer.rope().len_lines();
            ui.label(tf("dialog.go-to-text", &[&lines]));
            let response = field(ui, &mut line, "");
            focus_once(ui, &response);
            let valid = line
                .split([':', ','])
                .next()
                .and_then(|n| n.trim().parse::<usize>().ok())
                .is_some_and(|n| (1..=lines).contains(&n));
            let entered = entered(ui, &response);
            let pressed = buttons(app, ui, t("button.go"), None, cancel, valid);
            if (pressed.ok || entered) && app.go_to_input(&line) {
                return Next::Close;
            }
            if pressed.cancel { Next::Close } else { Next::Stay(Dialog::GoTo { line }) }
        }
        Dialog::Rename { doc, mut name } => {
            heading(ui, t("command.rename-tab"));
            ui.label(t("dialog.rename-text"));
            let response = field(ui, &mut name, "");
            focus_once(ui, &response);
            let entered = entered(ui, &response);
            let pressed = buttons(app, ui, t("button.ok"), Some(t("button.reset")), cancel, true);
            if pressed.ok || entered || pressed.other {
                if let Some(d) = app.doc(doc) {
                    let name = name.trim();
                    d.name = (!name.is_empty() && !pressed.other).then(|| name.to_owned());
                }
                return Next::Close;
            }
            if pressed.cancel { Next::Close } else { Next::Stay(Dialog::Rename { doc, name }) }
        }
        Dialog::Link { mut text, mut url } => {
            heading(ui, t("command.link"));
            ui.label(t("dialog.link-text"));
            field(ui, &mut text, "");
            ui.label(t("dialog.link-address"));
            let response = field(ui, &mut url, "https://");
            focus_once(ui, &response);
            let entered = entered(ui, &response) && !url.is_empty();
            let pressed = buttons(app, ui, t("button.insert"), None, cancel, !url.trim().is_empty());
            if pressed.ok || entered {
                let url = url.trim().to_owned();
                let text = if text.is_empty() { url.clone() } else { text };
                app.format(&ctx, EditCommand::Format(FormatCommand::Link { text, url }));
                return Next::Close;
            }
            if pressed.cancel { Next::Close } else { Next::Stay(Dialog::Link { text, url }) }
        }
        Dialog::Table { mut columns, mut rows } => {
            heading(ui, t("command.table"));
            ui.horizontal(|ui| {
                ui.label(t("dialog.columns"));
                ui.add(egui::DragValue::new(&mut columns).range(1..=30));
                ui.add_space(12.0);
                ui.label(t("dialog.rows"));
                ui.add(egui::DragValue::new(&mut rows).range(1..=200));
            });
            let pressed = buttons(app, ui, t("button.insert"), None, cancel, true);
            if pressed.ok {
                app.format(&ctx, EditCommand::Format(FormatCommand::InsertTable { columns, rows }));
                return Next::Close;
            }
            if pressed.cancel { Next::Close } else { Next::Stay(Dialog::Table { columns, rows }) }
        }
        Dialog::FindInFiles { recursive } => find_in_files(app, ui, recursive),
        Dialog::PageSetup(setup) => page_setup(app, ui, setup),
        Dialog::Print { printers, mut printer } => {
            heading(ui, t("command.print"));
            if printers.is_empty() {
                ui.label(t("dialog.no-printer"));
            }
            for name in &printers {
                ui.radio_value(&mut printer, Some(name.clone()), name);
            }
            let pressed = buttons(app, ui, t("command.print"), None, cancel, printer.is_some());
            if pressed.ok {
                app.print(printer);
                return Next::Close;
            }
            if pressed.cancel { Next::Close } else { Next::Stay(Dialog::Print { printers, printer }) }
        }
        Dialog::MacroRepeat { mut times, mut to_end } => {
            heading(ui, t("command.macro-repeat"));
            ui.horizontal(|ui| {
                ui.radio_value(&mut to_end, false, t("dialog.macro-times"));
                ui.add_enabled(!to_end, egui::DragValue::new(&mut times).range(1..=100_000));
            });
            ui.radio_value(&mut to_end, true, t("dialog.macro-to-end"));
            let pressed = buttons(app, ui, t("button.run"), None, cancel, true);
            if pressed.ok {
                let steps = app.last_macro.clone();
                app.play(&ctx, &steps, (!to_end).then_some(times));
                return Next::Close;
            }
            if pressed.cancel { Next::Close } else { Next::Stay(Dialog::MacroRepeat { times, to_end }) }
        }
        Dialog::MacroSave { mut name } => {
            heading(ui, t("command.macro-save"));
            ui.label(t("dialog.name"));
            let response = field(ui, &mut name, "");
            focus_once(ui, &response);
            let valid = !name.trim().is_empty();
            let entered = entered(ui, &response) && valid;
            let pressed = buttons(app, ui, t("command.save"), None, cancel, valid);
            if pressed.ok || entered {
                let new = Macro { name: name.trim().to_owned(), steps: app.last_macro.clone() };
                app.history.macros.retain(|m| m.name != new.name);
                app.history.macros.push(new);
                return Next::Close;
            }
            if pressed.cancel { Next::Close } else { Next::Stay(Dialog::MacroSave { name }) }
        }
        Dialog::Assist(assist) => {
            if app.settings.assistant.enabled {
                assistant(app, ui, assist)
            } else {
                assistant_consent(app, ui, assist)
            }
        }
        Dialog::About => {
            ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(72.0, 72.0), egui::Sense::hover());
                logo(ui.painter(), rect);
                ui.add_space(6.0);
                ui.label(bold("TextForge", 22.0));
                ui.label(tf("about.version", &[&env!("CARGO_PKG_VERSION")]));
                ui.add_space(6.0);
                ui.label(t("about.text"));
                ui.label(tf("about.author", &[&env!("CARGO_PKG_AUTHORS")]));
                ui.label(tf("about.license", &[&env!("CARGO_PKG_LICENSE")]));
                ui.hyperlink_to(t("command.website"), crate::app::REPOSITORY);
            });
            let pressed = buttons(app, ui, t("button.close"), None, None, true);
            if pressed.ok { Next::Close } else { Next::Stay(Dialog::About) }
        }
    }
}

fn find_in_files(app: &mut App, ui: &mut Ui, mut recursive: bool) -> Next {
    let colors = app.colors;
    heading(ui, t("command.find-in-files"));
    ui.label(t("command.find"));
    let response = field(ui, &mut app.find.query.text, "");
    focus_once(ui, &response);
    let mut changed = response.changed();
    let entered = entered(ui, &response);
    if let Some(error) = &app.find.error {
        ui.label(RichText::new(error).color(colors.error).small());
    }
    for (on, label) in [
        (&mut app.find.query.case_sensitive, t("find.case")),
        (&mut app.find.query.whole_word, t("find.word")),
        (&mut app.find.query.regex, t("find.regex")),
    ] {
        ui.horizontal(|ui| {
            changed |= switch(ui, &colors, on, label).changed();
            ui.label(label);
        });
    }
    if changed {
        app.query_changed();
    }
    ui.add_space(4.0);
    ui.label(t("dialog.folder"));
    let mut folder = app.history.folder.as_ref().map(|f| f.display().to_string()).unwrap_or_default();
    ui.horizontal(|ui| {
        let width = ui.available_width() - 120.0;
        if ui.add(TextEdit::singleline(&mut folder).desired_width(width).margin(vec2(8.0, 6.0))).changed() {
            app.history.folder = (!folder.is_empty()).then(|| folder.clone().into());
        }
        if button(ui, t("button.browse")).clicked() {
            app.pick(Picked::SearchFolder, rfd::FileDialog::new(), None);
        }
    });
    ui.horizontal(|ui| {
        switch(ui, &colors, &mut recursive, t("dialog.subfolders"));
        ui.label(t("dialog.subfolders"));
    });
    ui.label(t("dialog.file-types"));
    field(ui, &mut app.history.filter, "*.txt; *.md");
    let folder = app.history.folder.clone().filter(|f| f.is_dir());
    let ready = folder.is_some() && app.find.matcher.is_some();
    let pressed = buttons(app, ui, t("command.find"), None, Some(t("button.cancel")), ready);
    if (pressed.ok || entered)
        && ready
        && let Some(folder) = folder
    {
        app.find_in_folder(folder, app.history.filter.clone(), recursive);
        return Next::Close;
    }
    if pressed.cancel { Next::Close } else { Next::Stay(Dialog::FindInFiles { recursive }) }
}

fn page_setup(app: &mut App, ui: &mut Ui, mut setup: PageSetup) -> Next {
    heading(ui, t("command.page-setup"));
    ui.label(t("page.header"));
    field(ui, &mut setup.header, "");
    ui.label(t("page.footer"));
    field(ui, &mut setup.footer, "");
    ui.label(RichText::new(t("page.codes")).small().color(app.colors.text_muted));
    ui.horizontal(|ui| {
        ui.radio_value(&mut setup.landscape, false, t("page.portrait"));
        ui.radio_value(&mut setup.landscape, true, t("page.landscape"));
    });
    ui.label(t("page.margins"));
    egui::Grid::new("margins").num_columns(4).spacing(vec2(12.0, 8.0)).show(ui, |ui| {
        for (i, label) in [(0, t("page.left")), (2, t("page.right")), (1, t("page.top")), (3, t("page.bottom"))] {
            ui.label(label);
            ui.add(egui::DragValue::new(&mut setup.margins[i]).range(0.0..=90.0).max_decimals(0).suffix(" mm"));
            if i == 2 {
                ui.end_row();
            }
        }
    });
    let pressed = buttons(app, ui, t("button.ok"), Some(t("button.reset")), Some(t("button.cancel")), true);
    if pressed.other {
        setup = PageSetup::default();
    }
    if pressed.ok {
        app.settings.page = setup;
        return Next::Close;
    }
    if pressed.cancel { Next::Close } else { Next::Stay(Dialog::PageSetup(setup)) }
}

/// Nothing is passed on before the user has agreed to it.
fn assistant_consent(app: &mut App, ui: &mut Ui, assist: Assist) -> Next {
    heading(ui, t("menu.assistant"));
    ui.label(t("assistant.explanation"));
    ui.label(t("settings.assistant-command"));
    field(ui, &mut app.settings.assistant.command, "");
    ui.label(RichText::new(t("assistant.privacy")).color(app.colors.text_muted));
    let ready = !app.settings.assistant.command.trim().is_empty();
    let pressed = buttons(app, ui, t("assistant.enable"), Some(t("command.settings")), Some(t("button.cancel")), ready);
    if pressed.ok {
        app.settings.assistant.enabled = true;
    }
    if pressed.other {
        app.page = Page::Settings(Section::Writing);
        return Next::Close;
    }
    if pressed.cancel { Next::Close } else { Next::Stay(Dialog::Assist(assist)) }
}

fn assistant(app: &mut App, ui: &mut Ui, mut assist: Assist) -> Next {
    let ctx = ui.ctx().clone();
    let colors = app.colors;
    let title = match assist.task {
        Task::Write => t("command.assist-write"),
        Task::Summarize => t("command.assist-summarize"),
        _ => t("command.assist-rewrite"),
    };
    heading(ui, title);
    let (output, finished) = match &assist.run {
        Some(run) => {
            let progress = run.progress.lock().unwrap_or_else(|e| e.into_inner());
            (progress.output.clone(), progress.finished.clone())
        }
        None => (String::new(), None),
    };
    let running = assist.run.is_some() && finished.is_none();
    let mut start = false;
    ui.add_enabled_ui(!running, |ui| {
        if Task::REWRITE.contains(&assist.task) {
            ui.horizontal_wrapped(|ui| {
                for task in Task::REWRITE {
                    if ui.selectable_label(assist.task == task, t(assist_key(task))).clicked() {
                        assist.task = task;
                    }
                }
            });
        }
        if assist.task != Task::Summarize {
            let response = field(ui, &mut assist.instruction, t("assistant.instruction"));
            focus_once(ui, &response);
            start = entered(ui, &response);
        }
    });
    if !assist.source.is_empty() {
        ui.label(
            RichText::new(tf("assistant.source", &[&assist.source.chars().count()])).small().color(colors.text_muted),
        );
    }
    let mut shown = output.trim_start().to_owned();
    if assist.run.is_some() {
        Frame::new().fill(colors.input).corner_radius(4).inner_margin(Margin::same(10)).show(ui, |ui| {
            ScrollArea::vertical().max_height(300.0).stick_to_bottom(true).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(TextEdit::multiline(&mut shown).frame(Frame::NONE).desired_width(f32::INFINITY));
            });
        });
    }
    if let Some(Err(error)) = &finished {
        assist.error = Some(error.clone());
    }
    if let Some(error) = &assist.error {
        ui.label(RichText::new(error).color(colors.error));
    }
    if running {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(
                RichText::new(tf("assistant.running", &[&app.settings.assistant.command])).color(colors.text_muted),
            );
        });
    }
    let done = matches!(finished, Some(Ok(()))) && !shown.trim().is_empty();
    let ready = !running && (assist.task != Task::Write || !assist.instruction.trim().is_empty());
    let main = if done { t("button.insert") } else { t("button.run") };
    let other = done.then_some(t("button.again"));
    let pressed = buttons(app, ui, main, other, Some(t("button.cancel")), done || ready);
    if pressed.ok && done {
        let text = shown.trim_end().to_owned();
        let revision = app.doc(assist.doc).map(|d| d.buffer.revision());
        if revision == Some(assist.revision) {
            let edit = match assist.task {
                // A summary goes in front of the text instead of taking its place.
                Task::Summarize => Edit::insert(assist.range.start, format!("{text}\n\n")),
                _ => Edit::new(assist.range.clone(), text),
            };
            app.apply_edits(&ctx, assist.doc, assist.revision, vec![edit]);
        } else {
            app.notice_error(t("notice.text-changed"));
        }
        return Next::Close;
    }
    if ((pressed.ok && !done) || pressed.other || start) && ready {
        assist.error = None;
        let prompt = assist.task.prompt(&assist.source, assist.instruction.trim());
        let wake = ctx.clone();
        match Run::start(&app.settings.assistant.command, prompt, move || wake.request_repaint()) {
            Ok(run) => assist.run = Some(run),
            Err(error) => {
                assist.run = None;
                assist.error = Some(tf("assistant.failed", &[&crate::app::describe(&error)]));
            }
        }
    }
    if pressed.cancel { Next::Close } else { Next::Stay(Dialog::Assist(assist)) }
}

fn assist_key(task: Task) -> &'static str {
    match task {
        Task::Shorter => "assistant.shorter",
        Task::Longer => "assistant.longer",
        Task::Formal => "assistant.formal",
        Task::Casual => "assistant.casual",
        _ => "assistant.rewrite",
    }
}

/// The user keeps their text although the file is another one now.
pub fn keep_own_version(app: &mut App, index: usize) {
    let doc = &mut app.docs[index];
    doc.external = crate::documents::External::Same;
    doc.stamp = doc.path.as_ref().and_then(|p| DiskStamp::of(p).ok());
    doc.buffer.mark_unsaved();
}
