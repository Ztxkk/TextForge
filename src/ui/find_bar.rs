//! Find and replace, and the list of matches in several files.

use std::ops::Range;

use egui::{
    Align, Area, Frame, Id, Key, Layout, Margin, Modifiers, Order, RichText, ScrollArea, TextEdit, Ui, pos2, vec2,
};

use super::icons::Icon;
use super::widgets::{Face, FontStyle, elided, flat_button, menu_row, popup};
use crate::app::commands::Command;
use crate::app::{App, Source};
use crate::i18n::{t, tf};

const FIELD: f32 = 250.0;

pub fn show(app: &mut App, ui: &Ui) {
    if !app.find.open {
        return;
    }
    let ctx = ui.ctx().clone();
    let pane = app.pane_rects[app.focus];
    let width = 520.0_f32.min(pane.width() - 24.0);
    let at = pos2(pane.center().x - width / 2.0, pane.top() + 10.0);
    let frame = Frame::popup(ui.style()).fill(app.colors.dialog).inner_margin(Margin::same(8));
    Area::new(Id::unique("find-bar")).order(Order::Middle).fixed_pos(at).constrain(true).show(&ctx, |ui| {
        frame.show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 6.0);
            find_row(app, ui);
            if app.find.replace {
                replace_row(app, ui);
            }
            if let Some(error) = &app.find.error {
                ui.label(RichText::new(error).color(app.colors.error).small());
            }
        });
    });
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        app.close_find();
    }
}

fn history(ui: &mut Ui, app: &App, list: &[String]) -> Option<String> {
    let button = flat_button(
        ui,
        Face::Icon(Icon::ChevronDown),
        vec2(24.0, 30.0),
        t("find.history"),
        false,
        app.colors.text_muted,
        app.colors.button_hover,
    );
    let mut chosen = None;
    popup(&button, false, |ui| {
        if list.is_empty() {
            menu_row(ui, t("find.no-history"), "", None, false);
        }
        for entry in list {
            let short: String = entry.chars().take(60).collect();
            if menu_row(ui, &short, "", None, true).clicked() {
                chosen = Some(entry.clone());
                ui.close();
            }
        }
    });
    chosen
}

fn find_row(app: &mut App, ui: &mut Ui) {
    let colors = app.colors;
    let button = |ui: &mut Ui, face: Face, label: &str, on: bool| {
        flat_button(ui, face, vec2(28.0, 30.0), label, on, colors.text, colors.button_hover).clicked()
    };
    ui.horizontal(|ui| {
        let chevron = if app.find.replace { Icon::ChevronDown } else { Icon::ChevronRight };
        if button(ui, Face::Icon(chevron), t("command.replace"), false) {
            app.find.replace ^= true;
        }
        let edit = TextEdit::singleline(&mut app.find.query.text)
            .id(Id::unique("find-text"))
            .hint_text(t("command.find"))
            .margin(vec2(8.0, 6.0))
            .desired_width(FIELD);
        let response = ui.add(edit);
        if app.find.focus {
            app.find.focus = false;
            response.request_focus();
            // The old text is selected, so that typing replaces it.
            let mut state = TextEdit::load_state(ui.ctx(), response.id).unwrap_or_default();
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(app.find.query.text.chars().count()),
            );
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), response.id);
        }
        if response.changed() {
            app.query_changed();
            app.find_while_typing();
        }
        if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            let back = ui.input(|i| i.modifiers.shift);
            app.find_step(!back);
            app.find.focus = false;
            response.request_focus();
        }
        if let Some(text) = history(ui, app, &app.history.searches.clone()) {
            app.find.query.text = text;
            app.query_changed();
            app.find_while_typing();
        }
        let (status, missing) = position(app);
        ui.allocate_ui_with_layout(vec2(74.0, 30.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(74.0);
            ui.label(RichText::new(status).small().color(if missing { colors.error } else { colors.text_muted }));
        });
        let hint = |app: &App, command| super::widgets::hint(app, command);
        if button(ui, Face::Icon(Icon::ArrowUp), &hint(app, Command::FindPrevious), false) {
            app.find_step(false);
        }
        if button(ui, Face::Icon(Icon::ArrowDown), &hint(app, Command::FindNext), false) {
            app.find_step(true);
        }
        if button(ui, Face::Icon(Icon::Close), t("button.close"), false) {
            app.close_find();
        }
    });
    ui.horizontal(|ui| {
        ui.add_space(31.0);
        let query = &mut app.find.query;
        let mut changed = false;
        for (on, face, label) in [
            (&mut query.case_sensitive, "Aa", t("find.case")),
            (&mut query.whole_word, "W", t("find.word")),
            (&mut query.regex, ".*", t("find.regex")),
        ] {
            if flat_button(
                ui,
                Face::Text(face, FontStyle::Bold),
                vec2(34.0, 28.0),
                label,
                *on,
                colors.text,
                colors.button_hover,
            )
            .clicked()
            {
                *on ^= true;
                changed = true;
            }
        }
        if changed {
            app.query_changed();
        }
        let selection = {
            let pane = app.focus;
            app.current().views[pane].cursors.selections.primary().range()
        };
        let on = app.find.in_selection.is_some();
        ui.add_enabled_ui(on || !selection.is_empty(), |ui| {
            if button(ui, Face::Icon(Icon::Selection), t("find.in-selection"), on) {
                app.find.in_selection = (!on).then_some(selection);
            }
        });
        ui.add_space(8.0);
        ui.add_enabled_ui(app.find.matcher.is_some(), |ui| {
            if ui.button(t("find.in-tabs")).clicked() {
                app.find_in_tabs();
            }
        });
        if ui.button(t("find.in-files")).clicked() {
            app.queue.push(Command::FindInFiles);
        }
    });
}

/// Which match is selected, out of how many.
fn position(app: &mut App) -> (String, bool) {
    if app.find.matcher.is_none() {
        return (String::new(), false);
    }
    let current = app.find.current.clone();
    let generation = app.find.generation;
    let doc = app.current();
    if doc.matches.key != Some((doc.buffer.revision(), generation)) {
        return ("…".into(), false);
    }
    let ranges = &doc.matches.ranges;
    if ranges.is_empty() {
        return (t("find.none").into(), true);
    }
    let at = current.and_then(|c| ranges.binary_search_by_key(&c.start, |r| r.start).ok());
    match at {
        Some(i) => (tf("find.position", &[&(i + 1), &ranges.len()]), false),
        None => (tf("find.count", &[&ranges.len()]), false),
    }
}

fn replace_row(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    ui.horizontal(|ui| {
        ui.add_space(31.0);
        let edit = TextEdit::singleline(&mut app.find.replacement)
            .id(Id::unique("replace-text"))
            .hint_text(t("find.replacement"))
            .margin(vec2(8.0, 6.0))
            .desired_width(FIELD);
        let response = ui.add(edit);
        if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            app.replace_step(&ctx);
            response.request_focus();
        }
        if let Some(text) = history(ui, app, &app.history.replacements.clone()) {
            app.find.replacement = text;
        }
        ui.add_enabled_ui(app.find.matcher.is_some(), |ui| {
            if ui.button(t("find.replace")).clicked() {
                app.replace_step(&ctx);
            }
            if ui.button(t("find.replace-all")).clicked() {
                app.replace_all(&ctx, false);
            }
        });
        let more = flat_button(
            ui,
            Face::Icon(Icon::More),
            vec2(28.0, 30.0),
            t("find.more"),
            false,
            app.colors.text,
            app.colors.button_hover,
        );
        popup(&more, false, |ui| {
            if menu_row(ui, t("find.replace-everywhere"), "", None, app.find.matcher.is_some()).clicked() {
                app.replace_all(&ctx, true);
                ui.close();
            }
        });
    });
}

/// The panel with the matches of several files.
pub fn results(app: &mut App, ui: &mut Ui) {
    let Some(results) = &app.results else { return };
    let colors = app.colors;
    let hits: usize = results.groups.iter().map(|(_, hits)| hits.len()).sum();
    let title = tf("results.title", &[&hits, &results.groups.len(), &results.query]);
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(title);
        if results.running {
            ui.spinner();
            if ui.button(t("button.cancel")).clicked() {
                results.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            close = flat_button(
                ui,
                Face::Icon(Icon::Close),
                vec2(28.0, 28.0),
                t("button.close"),
                false,
                colors.text,
                colors.button_hover,
            )
            .clicked();
        });
    });
    // One row per file and per match. Only the visible ones are drawn.
    let mut rows: Vec<(usize, Option<usize>)> = Vec::new();
    for (group, (_, hits)) in results.groups.iter().enumerate() {
        rows.push((group, None));
        rows.extend((0..hits.len()).map(|hit| (group, Some(hit))));
    }
    let mut chosen = None;
    let height = 24.0;
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().auto_shrink(false).show_rows(ui, height, rows.len(), |ui, range| {
        for (group, hit) in &rows[range] {
            let (source, hits) = &results.groups[*group];
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::click());
            if response.hovered() || response.has_focus() {
                ui.painter().rect_filled(rect, 4.0, colors.button_hover);
            }
            let middle = rect.left_center();
            let font = egui::TextStyle::Body.resolve(ui.style());
            let Some(hit) = hit.map(|h| &hits[h]) else {
                let name = match source {
                    Source::File(path) => path.display().to_string(),
                    Source::Document(id) => {
                        app.docs.iter_mut().find(|d| d.id == *id).map(|d| d.title()).unwrap_or_default()
                    }
                };
                let text = format!("{name} ({})", hits.len());
                let font = egui::FontId::new(13.0, egui::FontFamily::Name(crate::fonts::UI_BOLD.into()));
                elided(ui, middle + vec2(6.0, 0.0), &text, font, colors.text, rect.width() - 12.0);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &text));
                if response.clicked() {
                    chosen = hits.first().map(|h| (source.clone(), h.line, h.column, h.len));
                }
                continue;
            };
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}: {}", hit.line + 1, hit.preview))
            });
            let number = (hit.line + 1).to_string();
            ui.painter().text(
                middle + vec2(62.0, 0.0),
                egui::Align2::RIGHT_CENTER,
                number,
                font.clone(),
                colors.text_muted,
            );
            let mut job = egui::text::LayoutJob { break_on_newline: false, ..Default::default() };
            let plain = egui::TextFormat { font_id: font, color: colors.text, ..Default::default() };
            let marked = egui::TextFormat { background: colors.search_match, ..plain.clone() };
            let Range { start, end } = hit.highlight.clone();
            job.append(&hit.preview[..start], 0.0, plain.clone());
            job.append(&hit.preview[start..end], 0.0, marked);
            job.append(&hit.preview[end..], 0.0, plain);
            job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 82.0);
            let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
            ui.painter().galley(middle + vec2(74.0, -galley.size().y / 2.0), galley, colors.text);
            if response.clicked() {
                chosen = Some((source.clone(), hit.line, hit.column, hit.len));
            }
        }
    });
    if close {
        results.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        app.results = None;
        app.refocus = true;
    }
    if let Some((source, line, column, len)) = chosen {
        app.show_hit(&source, line, column, len);
    }
}
