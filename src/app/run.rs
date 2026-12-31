//! What the commands do.

use std::process::Command as Process;
use std::thread;

use egui::{Context, ViewportCommand};

use super::commands::Command;
use super::{App, Done, Page, Picked, Split, describe};
use crate::editor::buffer::line_start;
use crate::editor::edit::EditCommand;
use crate::editor::edit::selected_text;
use crate::editor::lines::{CaseOp, LineOp};
use crate::editor::view::line_and_column;
use crate::formatting::commands::FormatCommand;
use crate::i18n::{t, tf};
use crate::print::Job;
use crate::ui::dialogs::{Assist, Dialog};
use crate::ui::settings_page::Section;
use crate::ui::theme_editor::ThemeEditor;

pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

const ZOOM_STEPS: [u32; 17] = [10, 25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 300, 400, 500];

impl App {
    /// The text command behind a menu entry, if it is one.
    fn edit_command(command: Command) -> Option<EditCommand> {
        use FormatCommand as F;
        Some(match command {
            Command::Undo => EditCommand::Undo,
            Command::Redo => EditCommand::Redo,
            Command::Delete => EditCommand::Delete,
            Command::SelectAll => EditCommand::SelectAll,
            Command::SelectLine => EditCommand::SelectLine,
            Command::SelectNext => EditCommand::SelectNextOccurrence,
            Command::SelectOccurrences => EditCommand::SelectAllOccurrences,
            Command::CaretAbove => EditCommand::AddCaretAbove,
            Command::CaretBelow => EditCommand::AddCaretBelow,
            Command::DuplicateLine => EditCommand::DuplicateLine,
            Command::DeleteLine => EditCommand::DeleteLine,
            Command::MoveLineUp => EditCommand::MoveLineUp,
            Command::MoveLineDown => EditCommand::MoveLineDown,
            Command::JoinLines => EditCommand::Lines(LineOp::Join),
            Command::SplitLines => EditCommand::Lines(LineOp::Split),
            Command::TrimTrailing => EditCommand::Lines(LineOp::TrimTrailing),
            Command::RemoveEmpty => EditCommand::Lines(LineOp::RemoveEmpty),
            Command::RemoveDuplicates => EditCommand::Lines(LineOp::RemoveDuplicates),
            Command::SortAscending => EditCommand::Lines(LineOp::SortAscending),
            Command::SortDescending => EditCommand::Lines(LineOp::SortDescending),
            Command::ReverseLines => EditCommand::Lines(LineOp::Reverse),
            Command::TabsToSpaces => EditCommand::Lines(LineOp::TabsToSpaces),
            Command::SpacesToTabs => EditCommand::Lines(LineOp::SpacesToTabs),
            Command::Indent => EditCommand::Indent,
            Command::Outdent => EditCommand::Outdent,
            Command::Uppercase => EditCommand::Case(CaseOp::Upper),
            Command::Lowercase => EditCommand::Case(CaseOp::Lower),
            Command::Capitalize => EditCommand::Case(CaseOp::Capitalize),
            Command::Bold => EditCommand::Format(F::Bold),
            Command::Italic => EditCommand::Format(F::Italic),
            Command::Strikethrough => EditCommand::Format(F::Strikethrough),
            Command::InlineCode => EditCommand::Format(F::Code),
            Command::Heading0 => EditCommand::Format(F::Heading(0)),
            Command::Heading1 => EditCommand::Format(F::Heading(1)),
            Command::Heading2 => EditCommand::Format(F::Heading(2)),
            Command::Heading3 => EditCommand::Format(F::Heading(3)),
            Command::Heading4 => EditCommand::Format(F::Heading(4)),
            Command::Heading5 => EditCommand::Format(F::Heading(5)),
            Command::BulletList => EditCommand::Format(F::BulletList),
            Command::NumberedList => EditCommand::Format(F::NumberedList),
            Command::TaskList => EditCommand::Format(F::TaskList),
            Command::Quote => EditCommand::Format(F::Quote),
            Command::ClearFormatting => EditCommand::Format(F::Clear),
            _ => return None,
        })
    }

    pub fn run(&mut self, ctx: &Context, command: Command, frame: Option<&eframe::Frame>) {
        if !self.is_enabled(command) {
            return;
        }
        if let Some(edit) = Self::edit_command(command) {
            if matches!(edit, EditCommand::Format(_)) {
                self.format(ctx, edit);
            } else {
                self.execute(ctx, edit);
            }
            self.refocus = true;
            return;
        }
        let id = self.current().id;
        let index = self.current_index();
        match command {
            Command::NewTab => _ = self.new_tab(),
            Command::NewWindow => self.new_window(),
            Command::Open => {
                let mut dialog = rfd::FileDialog::new().set_title(t("command.open"));
                if let Some(folder) = self.current().path.as_ref().and_then(|p| p.parent()) {
                    dialog = dialog.set_directory(folder);
                }
                dialog = dialog
                    .add_filter(t("filter.all"), &["*"])
                    .add_filter(t("filter.text-files"), &crate::platform::EXTENSIONS);
                self.pick(Picked::Open, dialog, frame);
            }
            Command::Save => self.save(id, frame),
            Command::SaveAs => self.pick_save_path(id, frame),
            Command::SaveAll => {
                let docs: Vec<u64> = self.docs.iter().filter(|d| d.needs_saving()).map(|d| d.id).collect();
                for id in docs {
                    // One question at a time. The rest can be saved with a second click.
                    if self.dialog.is_some() {
                        break;
                    }
                    let unnamed = self.doc(id).is_some_and(|d| d.path.is_none());
                    if unnamed && let Some(index) = self.index_of(id) {
                        self.activate(index);
                    }
                    self.save(id, frame);
                    if unnamed {
                        break;
                    }
                }
            }
            Command::Reload => {
                if self.current().is_modified() {
                    self.dialog = Some(Dialog::Reload { doc: id, encoding: None });
                } else {
                    self.reload(id, None);
                }
            }
            Command::Reveal => {
                if let Some(path) = self.current().path.clone()
                    && let Err(error) = crate::platform::reveal(&path)
                {
                    self.notice_error(describe(&error));
                }
            }
            Command::CopyPath => {
                if let Some(path) = &self.current().path {
                    ctx.copy_text(path.display().to_string());
                }
            }
            Command::PageSetup => self.dialog = Some(Dialog::PageSetup(self.settings.page.clone())),
            Command::Print => self.start_printing(),
            Command::CloseTab => self.close_tabs(|_, d| d.id == id),
            Command::CloseOthers => self.close_tabs(|_, d| d.id != id && !d.pinned),
            Command::CloseRight => self.close_tabs(|i, d| i > index && !d.pinned),
            Command::CloseAll => self.close_tabs(|_, d| !d.pinned),
            Command::ReopenTab => self.reopen_closed(),
            Command::RenameTab => {
                let name = self.current().title();
                self.dialog = Some(Dialog::Rename { doc: id, name });
            }
            Command::PinTab => {
                self.current().pinned ^= true;
                self.sort_pinned();
            }
            Command::CloseWindow => self.run_exit(ctx),
            Command::Exit => self.exit_all(ctx),
            Command::NextTab => self.activate((index + 1) % self.docs.len()),
            Command::PreviousTab => self.activate((index + self.docs.len() - 1) % self.docs.len()),

            Command::Cut => self.copy(ctx, true),
            Command::Copy => self.copy(ctx, false),
            // The clipboard comes back as an event for the editor.
            Command::Paste => {
                self.refocus = true;
                ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
            }
            Command::SearchWeb => {
                let text = self.selection();
                let url = self.settings.editing.web_search.replace("{}", &percent_encode(text.trim()));
                if url.starts_with("https://") || url.starts_with("http://") {
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                }
            }
            Command::Find => self.open_find(false),
            Command::Replace => self.open_find(true),
            Command::FindNext | Command::FindPrevious => {
                if self.find.matcher.is_none() {
                    self.open_find(false);
                } else if !self.find_step(command == Command::FindNext) && !self.find.open {
                    self.notice(tf("notice.not-found", &[&self.find.query.text]));
                }
            }
            Command::FindInFiles => {
                let text = self.selection();
                if !text.is_empty() && !text.contains('\n') {
                    self.find.query.text = if self.find.query.regex { regex::escape(&text) } else { text };
                    self.query_changed();
                }
                if self.history.folder.is_none() {
                    self.history.folder = self.current().path.as_ref().and_then(|p| p.parent()).map(|p| p.to_owned());
                }
                self.dialog = Some(Dialog::FindInFiles { recursive: true });
            }
            Command::GoToLine => {
                let pane = self.focus;
                let doc = self.current();
                let head = doc.views[pane].cursors.selections.primary().head;
                let line = line_and_column(doc.buffer.rope(), head).0;
                self.dialog = Some(Dialog::GoTo { line: line.to_string() });
            }
            Command::DateTime => {
                let text = self.date_time();
                self.execute(ctx, EditCommand::Insert(text));
                self.refocus = true;
            }

            Command::Link => {
                let text = self.selection();
                let is_url = text.starts_with("http://") || text.starts_with("https://");
                let (text, url) = if is_url { (String::new(), text) } else { (text, String::new()) };
                self.dialog = Some(Dialog::Link { text, url });
            }
            Command::Table => self.dialog = Some(Dialog::Table { columns: 3, rows: 3 }),
            Command::ToggleFormatted => {
                let doc = self.current();
                doc.formatted ^= true;
                if doc.formatted && !doc.can_be_formatted() {
                    doc.formatted = false;
                    self.notice_error(t("notice.too-large-to-format"));
                }
            }

            Command::ZoomIn => {
                let zoom = self.settings.view.zoom;
                self.settings.view.zoom = ZOOM_STEPS.into_iter().find(|z| *z > zoom).unwrap_or(500);
            }
            Command::ZoomOut => {
                let zoom = self.settings.view.zoom;
                self.settings.view.zoom = ZOOM_STEPS.into_iter().rev().find(|z| *z < zoom).unwrap_or(10);
            }
            Command::ZoomReset => self.settings.view.zoom = 100,
            Command::WordWrap => self.settings.view.word_wrap ^= true,
            Command::LineNumbers => self.settings.view.line_numbers ^= true,
            Command::Whitespace => self.settings.view.whitespace ^= true,
            Command::ControlCharacters => self.settings.view.control_characters ^= true,
            Command::StatusBar => self.settings.appearance.status_bar ^= true,
            Command::Toolbar => self.settings.appearance.toolbar ^= true,
            Command::SplitRight => self.toggle_split(Split::Right),
            Command::SplitDown => self.toggle_split(Split::Down),
            Command::Unsplit => self.set_split(None),
            Command::SyncScroll => self.settings.view.sync_scroll ^= true,
            Command::FocusOther => {
                self.focus = 1 - self.focus;
                self.find.current = None;
                self.refocus = true;
            }
            Command::AlwaysOnTop => self.settings.appearance.always_on_top ^= true,
            Command::Fullscreen => {
                self.fullscreen ^= true;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
            }
            Command::FocusMenu => {
                if let Some(id) = self.menu_id {
                    self.settings.appearance.menu_bar = true;
                    self.refocus = false;
                    ctx.memory_mut(|m| m.request_focus(id));
                }
            }

            Command::MacroRecord => self.toggle_recording(),
            Command::MacroPlay => {
                let steps = self.last_macro.clone();
                self.play(ctx, &steps, Some(1));
            }
            Command::MacroRepeat => self.dialog = Some(Dialog::MacroRepeat { times: 10, to_end: false }),
            Command::MacroSave => self.dialog = Some(Dialog::MacroSave { name: String::new() }),
            Command::AssistWrite | Command::AssistRewrite | Command::AssistSummarize => {
                let pane = self.focus;
                let doc = self.current();
                let mut range = doc.views[pane].cursors.selections.primary().range();
                if range.is_empty() && command != Command::AssistWrite {
                    range = 0..doc.buffer.len();
                }
                let source = doc.buffer.slice(range.clone());
                self.dialog = Some(Dialog::Assist(Assist::new(command, id, doc.buffer.revision(), range, source)));
            }
            Command::SpellCheck => {
                let pane = self.focus;
                let from = self.current().views[pane].cursors.selections.primary().end();
                self.spelling = Some((id, from, false));
                self.find_misspelled(ctx);
            }
            Command::ThemeEditor => {
                self.theme_editor = match self.theme_editor {
                    Some(_) => None,
                    None => Some(ThemeEditor::new(self.theme.clone())),
                }
            }
            Command::Settings => {
                self.page = match self.page {
                    Page::Editor => Page::Settings(Section::Appearance),
                    Page::Settings(_) => Page::Editor,
                };
                self.refocus = self.page == Page::Editor;
            }
            Command::Website => ctx.open_url(egui::OpenUrl::new_tab(REPOSITORY)),
            Command::Feedback => ctx.open_url(egui::OpenUrl::new_tab(format!("{REPOSITORY}/issues"))),
            Command::About => self.dialog = Some(Dialog::About),
            _ => unreachable!("{command:?} changes the text"),
        }
    }

    /// Markdown syntax is only useful if it is shown as formatting.
    pub fn format(&mut self, ctx: &Context, command: EditCommand) {
        let doc = self.current();
        if !doc.formatted && doc.can_be_formatted() {
            doc.formatted = true;
        }
        self.execute(ctx, command);
    }

    fn toggle_split(&mut self, split: Split) {
        self.set_split(if self.split == Some(split) { None } else { Some(split) });
    }

    pub fn selection(&mut self) -> String {
        let pane = self.focus;
        let doc = self.current();
        selected_text(doc.buffer.rope(), &doc.views[pane].cursors.selections)
    }

    pub fn is_enabled(&mut self, command: Command) -> bool {
        let formatting = self.settings.editing.formatting;
        let tabs = self.docs.len();
        let index = self.current_index();
        let pane = self.focus;
        match command {
            Command::Undo => self.current().buffer.can_undo(),
            Command::Redo => self.current().buffer.can_redo(),
            Command::Reload | Command::Reveal | Command::CopyPath => self.current().path.is_some(),
            Command::Save | Command::SaveAs => self.current().loading.is_none(),
            Command::SaveAll => self.docs.iter().any(|d| d.needs_saving()),
            Command::CloseOthers | Command::NextTab | Command::PreviousTab => tabs > 1,
            Command::CloseRight => index + 1 < tabs,
            Command::ReopenTab => !self.closed.is_empty(),
            Command::SearchWeb => self.current().views[pane].cursors.selections.has_text(),
            Command::Unsplit | Command::SyncScroll | Command::FocusOther => self.split.is_some(),
            Command::MacroPlay | Command::MacroRepeat | Command::MacroSave => {
                self.recording.is_none() && !self.last_macro.is_empty()
            }
            Command::Bold
            | Command::Italic
            | Command::Strikethrough
            | Command::InlineCode
            | Command::Heading0
            | Command::Heading1
            | Command::Heading2
            | Command::Heading3
            | Command::Heading4
            | Command::Heading5
            | Command::BulletList
            | Command::NumberedList
            | Command::TaskList
            | Command::Quote
            | Command::Link
            | Command::Table
            | Command::ClearFormatting
            | Command::ToggleFormatted => formatting,
            _ => true,
        }
    }

    /// Whether a switch is on. `None` for commands that are not switches.
    pub fn is_checked(&mut self, command: Command) -> Option<bool> {
        let view = &self.settings.view;
        let appearance = &self.settings.appearance;
        Some(match command {
            Command::WordWrap => view.word_wrap,
            Command::LineNumbers => view.line_numbers,
            Command::Whitespace => view.whitespace,
            Command::ControlCharacters => view.control_characters,
            Command::SyncScroll => view.sync_scroll,
            Command::StatusBar => appearance.status_bar,
            Command::Toolbar => appearance.toolbar,
            Command::AlwaysOnTop => appearance.always_on_top,
            Command::Fullscreen => self.fullscreen,
            Command::SplitRight => self.split == Some(Split::Right),
            Command::SplitDown => self.split == Some(Split::Down),
            Command::MacroRecord => self.recording.is_some(),
            Command::ThemeEditor => self.theme_editor.is_some(),
            Command::ToggleFormatted => self.current().formatted,
            Command::PinTab => self.current().pinned,
            _ => return None,
        })
    }

    fn new_window(&mut self) {
        let result = std::env::current_exe().and_then(|exe| {
            let mut process = Process::new(exe);
            process.arg("--new-window");
            if let Some(folder) = &self.data_dir {
                process.arg("--data-dir").arg(folder);
            }
            process.spawn()
        });
        if let Err(error) = result {
            self.notice_error(describe(&error));
        }
    }

    fn start_printing(&mut self) {
        #[cfg(windows)]
        self.print(None);
        #[cfg(not(windows))]
        {
            let printers = crate::print::printers();
            self.dialog = Some(Dialog::Print { printer: printers.first().cloned(), printers });
        }
    }

    pub fn print(&mut self, printer: Option<String>) {
        let (font, size, _) = self.editor_font();
        let now = chrono::Local::now();
        let locale = super::editing::chrono_locale();
        let title = self.current().title();
        let job = Job {
            title,
            text: self.current().buffer.rope().to_string(),
            font: if font.is_empty() { "Consolas".into() } else { font },
            size,
            tab_width: self.settings.editing.tab_width,
            setup: self.settings.page.clone(),
            date: now.format_localized("%x", locale).to_string(),
            time: now.format("%H:%M").to_string(),
            printer,
        };
        let outbox = self.outbox.clone();
        thread::spawn(move || outbox.send(Done::Printed(crate::print::print(&job))));
    }

    /// Goes to a line as typed by the user: `12`, or `12:5` with a column.
    pub fn go_to_input(&mut self, input: &str) -> bool {
        let mut numbers = input.split([':', ',']).map(|n| n.trim().parse::<usize>());
        let Some(Ok(line)) = numbers.next() else { return false };
        let column = numbers.next().and_then(Result::ok).unwrap_or(1);
        let index = self.current_index();
        let rope = self.docs[index].buffer.rope();
        if line == 0 || line > rope.len_lines() {
            return false;
        }
        let len = crate::editor::buffer::line_end(rope, line - 1) - line_start(rope, line - 1);
        self.go_to(index, line - 1, column.saturating_sub(1).min(len), 0);
        true
    }
}

fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_searches_are_encoded() {
        assert_eq!(percent_encode("a b&c=ä"), "a%20b%26c%3D%C3%A4");
    }
}
