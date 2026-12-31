//! The bar at the bottom.

use egui::{Align, FontId, Layout, Rect, Response, Role, Sense, Ui, WidgetInfo, vec2};

use super::menus;
use super::widgets::{menu_row, menu_separator, popup, submenu};
use crate::app::App;
use crate::app::commands::Command;
use crate::documents::External;
use crate::editor::view::line_and_column;
use crate::encoding::LineEnding;
use crate::i18n::{t, tf};

pub const HEIGHT: f32 = 28.0;

/// One entry. Those that do something react to the pointer.
fn item(app: &App, ui: &mut Ui, text: &str, clickable: bool) -> Response {
    let colors = &app.colors;
    let font = FontId::proportional(12.5);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, colors.status_text);
    let sense = if clickable { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 20.0, HEIGHT), sense);
    response.widget_info(|| WidgetInfo::labeled(if clickable { Role::Button } else { Role::Label }, true, text));
    if clickable && (response.hovered() || response.has_focus()) {
        ui.painter().rect_filled(rect.shrink2(vec2(2.0, 3.0)), 4.0, colors.button_hover);
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, colors.status_text);
    response
}

fn line(app: &App, ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, HEIGHT), Sense::hover());
    let line = Rect::from_center_size(rect.center(), vec2(1.0, 14.0));
    ui.painter().rect_filled(line, 0.0, app.colors.border);
}

pub fn show(app: &mut App, ui: &mut Ui) {
    ui.spacing_mut().item_spacing.x = 0.0;
    let shown = app.settings.appearance.status.clone();
    let pane = app.focus;
    let index = app.current_index();
    let selections = app.docs[index].views[pane].cursors.selections.clone();
    ui.horizontal_centered(|ui| {
        ui.add_space(6.0);
        if shown.position {
            let (line_number, column) = line_and_column(app.docs[index].buffer.rope(), selections.primary().head);
            let mut text = tf("status.position", &[&line_number, &column]);
            if selections.is_multiple() {
                text = format!("{text} ({})", tf("status.cursors", &[&selections.list().len()]));
            }
            if item(app, ui, &text, true).on_hover_text(t("command.go-to-line")).clicked() {
                app.queue.push(Command::GoToLine);
            }
            line(app, ui);
        }
        if shown.characters {
            let total = number(app.docs[index].buffer.len());
            let selected = selections.selected_chars();
            let text = if selected > 0 {
                tf("status.selected", &[&number(selected), &total])
            } else if app.docs[index].buffer.len() == 1 {
                t("status.one-character").into()
            } else {
                tf("status.characters", &[&total])
            };
            item(app, ui, &text, false);
            line(app, ui);
        }
        if shown.words
            && let Some(count) = app.word_count(index)
        {
            let text = if count == 1 { t("status.one-word").into() } else { tf("status.words", &[&number(count)]) };
            item(app, ui, &text, false);
            line(app, ui);
        }
        if shown.state {
            let doc = &app.docs[index];
            let text = match doc.external {
                _ if doc.loading.is_some() => t("status.loading"),
                _ if doc.saving => t("status.saving"),
                External::Changed => t("status.changed-outside"),
                External::Deleted => t("status.deleted"),
                _ if doc.needs_saving() => t("status.modified"),
                _ if doc.path.is_none() => t("status.new"),
                _ if doc.read_only => t("status.read-only"),
                _ => t("status.saved"),
            };
            item(app, ui, text, false);
        }
        if let Some(steps) = &app.recording {
            line(app, ui);
            let text = tf("status.recording", &[&steps.len()]);
            if item(app, ui, &text, true).on_hover_text(t("command.macro-record")).clicked() {
                app.queue.push(Command::MacroRecord);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(6.0);
            if shown.encoding {
                encoding(app, ui, index);
                line(app, ui);
            }
            if shown.line_ending {
                line_ending(app, ui, index);
                line(app, ui);
            }
            if shown.zoom {
                let response = item(app, ui, &format!("{} %", app.settings.view.zoom), true);
                popup(&response, false, |ui| {
                    app.menu_items(
                        ui,
                        &[Some(Command::ZoomIn), Some(Command::ZoomOut), Some(Command::ZoomReset), None],
                    );
                    for zoom in [50, 75, 100, 125, 150, 200, 300] {
                        if menu_row(ui, &format!("{zoom} %"), "", Some(app.settings.view.zoom == zoom), true).clicked()
                        {
                            app.settings.view.zoom = zoom;
                            ui.close();
                        }
                    }
                });
                line(app, ui);
            }
            if shown.view && app.settings.editing.formatting {
                let formatted = app.docs[index].formatted;
                let text = if formatted { t("status.formatted") } else { t("status.plain") };
                if item(app, ui, text, true).on_hover_text(t("command.toggle-formatted")).clicked() {
                    app.queue.push(Command::ToggleFormatted);
                }
            }
        });
    });
}

/// Thousands are separated by a thin space, which is right in every language.
fn number(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) && digits.len() > 4 {
            out.push('\u{202f}');
        }
        out.push(digit);
    }
    out
}

pub fn line_ending_name(ending: LineEnding) -> &'static str {
    match ending {
        LineEnding::Crlf => "Windows (CRLF)",
        LineEnding::Lf => "Unix (LF)",
        LineEnding::Cr => "Macintosh (CR)",
        LineEnding::Mixed => t("status.mixed"),
    }
}

fn line_ending(app: &mut App, ui: &mut Ui, index: usize) {
    let current = app.docs[index].line_ending;
    let response = item(app, ui, line_ending_name(current), true);
    popup(&response, false, |ui| {
        for ending in LineEnding::CONVERTIBLE {
            if menu_row(ui, line_ending_name(ending), "", Some(ending == current), true).clicked() {
                app.docs[index].convert_line_endings(ending);
                ui.close();
            }
        }
    });
}

fn encoding(app: &mut App, ui: &mut Ui, index: usize) {
    let current = app.docs[index].encoding;
    let response = item(app, ui, &current.name(), true);
    popup(&response, false, |ui| {
        menu_row(ui, t("encoding.save-with"), "", None, false);
        for encoding in crate::encoding::TextEncoding::UNICODE {
            if menu_row(ui, &encoding.name(), "", Some(encoding == current), true).clicked() {
                app.docs[index].encoding = encoding;
                ui.close();
            }
        }
        submenu(ui, t("encoding.more"), |ui| {
            menus::encodings(ui, Some(current), |encoding| app.docs[index].encoding = encoding);
        });
        menu_separator(ui);
        ui.add_enabled_ui(app.docs[index].path.is_some(), |ui| {
            submenu(ui, t("encoding.reopen-with"), |ui| {
                menus::encodings(ui, Some(current), |encoding| menus::reopen_with(app, encoding));
            });
        });
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbers_are_grouped() {
        assert_eq!(super::number(1234), "1234");
        assert_eq!(super::number(1234567), "1\u{202f}234\u{202f}567");
    }
}
