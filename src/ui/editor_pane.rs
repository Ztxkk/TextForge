//! One half of the window with a document.

use egui::{Color32, Frame, Margin, ProgressBar, Rect, RichText, Ui, UiBuilder, pos2};

use super::icons::Icon;
use super::widgets::popup;
use super::{dialogs, menus};
use crate::app::App;
use crate::documents::External;
use crate::editor::view::{Action, Content, Scroll, ViewState};
use crate::i18n::{t, tf};

const BANNER: f32 = 44.0;

impl App {
    fn shown_index(&self, pane: usize) -> usize {
        self.active[pane].min(self.docs.len() - 1)
    }

    pub fn view_scroll(&self, pane: usize) -> (Scroll, f32) {
        let view = &self.docs[self.shown_index(pane)].views[pane];
        (view.scroll, view.scroll_x)
    }

    pub fn copy_scroll(&mut self, from: usize, to: usize) {
        let (scroll, x) = self.view_scroll(from);
        let index = self.shown_index(to);
        let view = &mut self.docs[index].views[to];
        view.scroll = scroll;
        view.scroll_x = x;
    }

    /// Runs `f` with the view of a pane and what it shows.
    fn with_view<R>(&mut self, pane: usize, f: impl FnOnce(&mut Self, &mut ViewState, &Content) -> R) -> R {
        let index = self.shown_index(pane);
        let show_matches = self.find.open;
        let generation = self.find.generation;
        let current_match = self.find.current.clone().filter(|_| pane == self.focus);
        let doc = &mut self.docs[index];
        let rope = doc.buffer.rope().clone();
        let revision = doc.buffer.revision();
        let markdown = doc.markdown();
        // Matches of an older text would be in the wrong places.
        let valid = show_matches && doc.matches.key == Some((revision, generation));
        let ranges = if valid { std::mem::take(&mut doc.matches.ranges) } else { Vec::new() };
        let mut view = std::mem::take(&mut doc.views[pane]);
        let content = Content { rope: &rope, revision, markdown: markdown.as_deref(), matches: &ranges, current_match };
        let result = f(self, &mut view, &content);
        let doc = &mut self.docs[index];
        doc.views[pane] = view;
        if valid {
            doc.matches.ranges = ranges;
        }
        result
    }
}

pub fn show(app: &mut App, ui: &mut Ui, pane: usize, area: Rect) {
    let index = app.shown_index(pane);
    let rect = banner(app, ui, index, area);
    app.pane_rects[pane] = rect;
    if app.docs[index].loading.is_some() {
        return loading(app, ui, index, rect);
    }
    app.update_matches(index);
    let ctx = ui.ctx().clone();
    let style = app.view_style(&ctx);
    let id = App::editor_id(pane);
    let (response, actions) = app.with_view(pane, |_, view, content| view.input(ui, id, rect, &style, content));
    if response.has_focus() || response.clicked() || response.secondary_clicked() {
        app.focus = pane;
    }
    let mut menu = false;
    for action in actions {
        menu |= action == Action::ContextMenu;
        app.act(&ctx, pane, action);
    }
    if app.shown_index(pane) != index {
        // A link has opened another document.
        ctx.request_repaint();
        return;
    }
    let checks = app.is_spell_checked(index) && app.spell.language.is_some();
    app.with_view(pane, |app, view, content| {
        let mut misspelled = |word: &str| app.spell.is_misspelled(word);
        view.paint(ui, &response, rect, &style, content, if checks { Some(&mut misspelled) } else { None });
    });
    if menu {
        app.focus = pane;
    }
    popup(&response, true, |ui| menus::context(app, ui));
}

fn loading(app: &App, ui: &mut Ui, index: usize, rect: Rect) {
    ui.painter().rect_filled(rect, 0.0, app.colors.editor);
    let Some(loading) = &app.docs[index].loading else { return };
    let size = egui::vec2(280.0_f32.min(rect.width() - 40.0), 80.0);
    let middle = Rect::from_center_size(rect.center(), size);
    ui.scope_builder(UiBuilder::new().max_rect(middle), |ui| {
        ui.vertical_centered(|ui| {
            ui.label(t("status.loading"));
            ui.add(ProgressBar::new(loading.fraction()).fill(app.colors.accent).desired_height(6.0));
            if ui.button(t("button.cancel")).clicked() {
                loading.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        });
    });
}

/// A line above the text if the file needs attention. Returns the space that is left.
fn banner(app: &mut App, ui: &mut Ui, index: usize, area: Rect) -> Rect {
    let doc = &app.docs[index];
    let encoding = doc.encoding.name();
    let text = match doc.external {
        External::Changed => t("banner.changed").to_owned(),
        External::Deleted => t("banner.deleted").to_owned(),
        External::Same if doc.lossy => tf("banner.lossy", &[&encoding]),
        External::Same => return area,
    };
    let external = doc.external;
    let colors = app.colors;
    let split = pos2(area.right(), area.top() + BANNER);
    let rect = Rect::from_min_max(area.min, split);
    ui.painter().rect_filled(rect, 0.0, colors.editor.lerp_to_gamma(colors.warning, 0.16).to_opaque());
    ui.scope_builder(UiBuilder::new().max_rect(rect).id_salt(("banner", index)), |ui| {
        Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin::symmetric(12, 7)).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let (icon, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                Icon::Warning.paint(ui.painter(), icon.center(), 16.0, colors.warning);
                ui.add(egui::Label::new(RichText::new(text).color(colors.text)).truncate());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let id = app.docs[index].id;
                    match external {
                        External::Changed => {
                            if ui.button(t("banner.keep")).clicked() {
                                dialogs::keep_own_version(app, index);
                            }
                            if ui.button(t("command.reload")).clicked() {
                                app.reload(id, None);
                            }
                        }
                        External::Deleted => {
                            if ui.button(t("banner.keep")).clicked() {
                                dialogs::keep_own_version(app, index);
                            }
                        }
                        External::Same => {
                            let button = ui.button(t("encoding.reopen-with"));
                            popup(&button, false, |ui| {
                                menus::encodings(ui, None, |encoding| {
                                    app.active[app.focus] = index;
                                    menus::reopen_with(app, encoding);
                                });
                            });
                        }
                    }
                });
            });
        });
    });
    Rect::from_min_max(pos2(area.left(), split.y), area.max)
}
