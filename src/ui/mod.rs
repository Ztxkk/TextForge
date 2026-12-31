//! The visible parts of the window.

pub mod dialogs;
mod editor_pane;
mod find_bar;
pub mod icons;
mod menus;
pub mod settings_page;
mod status_bar;
pub mod style;
pub mod theme_editor;
mod title_bar;
mod widgets;

use egui::{Align2, Area, CentralPanel, Frame, Id, Margin, Order, Panel, Rect, RichText, Stroke, Ui, pos2, vec2};

pub use settings_page::is_capturing;

use crate::app::{App, Page, Split};
use crate::settings::TabPlacement;

pub fn show(app: &mut App, ui: &mut Ui) {
    let colors = app.colors;
    let appearance = app.settings.appearance.clone();
    let bar = |id: &str, height: f32| {
        Panel::top(id.to_owned()).exact_size(height).resizable(false).show_separator_line(false)
    };
    let separators = app.theme.style.separators;
    let edge = |ui: &Ui, y: f32| {
        if separators {
            ui.painter().hline(ui.max_rect().x_range().expand(20.0), y, Stroke::new(1.0, colors.border));
        }
    };

    if !appearance.system_title_bar {
        bar("title", title_bar::HEIGHT)
            .frame(Frame::new().fill(colors.title_bar))
            .show(ui, |ui| title_bar::show(app, ui));
    }
    let tabs_on_top = appearance.system_title_bar && appearance.tab_placement == TabPlacement::TitleBar;
    if tabs_on_top {
        bar("tabs-top", title_bar::HEIGHT)
            .frame(Frame::new().fill(colors.title_bar))
            .show(ui, |ui| title_bar::tab_row(app, ui, false));
    }
    if appearance.menu_bar {
        let frame = Frame::new().fill(colors.menu_bar).inner_margin(Margin::symmetric(8, 3));
        bar("menu", menus::HEIGHT).frame(frame).show(ui, |ui| {
            menus::bar(app, ui);
            edge(ui, ui.max_rect().bottom() + 2.5);
        });
    }
    if appearance.toolbar {
        let frame = Frame::new().fill(colors.toolbar).inner_margin(Margin::symmetric(8, 2));
        bar("toolbar", 36.0).frame(frame).show(ui, |ui| {
            menus::toolbar(app, ui);
            edge(ui, ui.max_rect().bottom() + 1.5);
        });
    }
    if appearance.tab_placement == TabPlacement::BelowMenu {
        bar("tabs-below", title_bar::HEIGHT)
            .frame(Frame::new().fill(colors.title_bar))
            .show(ui, |ui| title_bar::tab_row(app, ui, false));
    }
    if appearance.status_bar {
        Panel::bottom("status")
            .exact_size(status_bar::HEIGHT)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(colors.status_bar))
            .show(ui, |ui| {
                edge(ui, ui.max_rect().top() + 0.5);
                status_bar::show(app, ui);
            });
    }
    if appearance.tab_placement == TabPlacement::Bottom {
        Panel::bottom("tabs-bottom")
            .exact_size(title_bar::HEIGHT)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(colors.title_bar))
            .show(ui, |ui| title_bar::tab_row(app, ui, true));
    }
    if app.theme_editor.is_some() {
        Panel::right("theme-editor")
            .default_size(330.0)
            .size_range(280.0..=460.0)
            .frame(Frame::new().fill(colors.window))
            .show(ui, |ui| theme_editor::show(app, ui));
    }
    match app.page {
        Page::Settings(section) => settings_page::show(app, ui, section),
        Page::Editor => {
            if app.results.is_some() {
                Panel::bottom("results")
                    .default_size(200.0)
                    .size_range(90.0..=600.0)
                    .frame(Frame::new().fill(colors.window).inner_margin(Margin::symmetric(8, 6)))
                    .show(ui, |ui| find_bar::results(app, ui));
            }
            CentralPanel::default().frame(Frame::NONE).show(ui, |ui| panes(app, ui));
            find_bar::show(app, ui);
        }
    }
    notices(app, ui);
    title_bar::resize_edges(app, ui);
}

/// One editor, or two with a border that can be moved.
fn panes(app: &mut App, ui: &mut Ui) {
    let area = ui.max_rect();
    let Some(split) = app.split else {
        editor_pane::show(app, ui, 0, area);
        return;
    };
    const GAP: f32 = 5.0;
    let id = Id::unique("split-ratio");
    let mut ratio: f32 = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(0.5);
    let vertical = split == Split::Right;
    let length = if vertical { area.width() } else { area.height() };
    let at = (length * ratio).round();
    let (first, border, second) = if vertical {
        let x = area.left() + at;
        (
            Rect::from_min_max(area.min, pos2(x, area.bottom())),
            Rect::from_min_max(pos2(x, area.top()), pos2(x + GAP, area.bottom())),
            Rect::from_min_max(pos2(x + GAP, area.top()), area.max),
        )
    } else {
        let y = area.top() + at;
        (
            Rect::from_min_max(area.min, pos2(area.right(), y)),
            Rect::from_min_max(pos2(area.left(), y), pos2(area.right(), y + GAP)),
            Rect::from_min_max(pos2(area.left(), y + GAP), area.max),
        )
    };
    let before = [app.view_scroll(0), app.view_scroll(1)];
    editor_pane::show(app, ui, 0, first);
    editor_pane::show(app, ui, 1, second);
    if app.settings.view.sync_scroll {
        // The half that has moved takes the other one along.
        let moved = (0..2).find(|pane| app.view_scroll(*pane) != before[*pane]);
        if let Some(moved) = moved {
            app.copy_scroll(moved, 1 - moved);
            ui.ctx().request_repaint();
        }
    }
    let response = ui.interact(border, id, egui::Sense::click_and_drag());
    let colors = &app.colors;
    let active = response.hovered() || response.dragged();
    ui.painter().rect_filled(border, 0.0, if active { colors.accent } else { colors.border });
    if active {
        ui.ctx().set_cursor_icon(if vertical {
            egui::CursorIcon::ResizeHorizontal
        } else {
            egui::CursorIcon::ResizeVertical
        });
    }
    if response.double_clicked() {
        ratio = 0.5;
    } else if response.dragged()
        && let Some(pointer) = ui.ctx().pointer_interact_pos()
    {
        let along = if vertical { pointer.x - area.left() } else { pointer.y - area.top() };
        ratio = (along / length).clamp(0.1, 0.9);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, ratio));
}

/// Short messages that go away on their own.
fn notices(app: &mut App, ui: &Ui) {
    let bottom = if app.settings.appearance.status_bar { status_bar::HEIGHT } else { 0.0 };
    let mut closed = None;
    Area::new(Id::unique("notices"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -bottom - 14.0))
        .interactable(true)
        .show(ui.ctx(), |ui| {
            for (i, notice) in app.notices.iter().enumerate() {
                let frame = Frame::popup(ui.style()).fill(app.colors.dialog).inner_margin(Margin::symmetric(14, 9));
                let response = frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
                        let (icon, color) = if notice.error {
                            (icons::Icon::Warning, app.colors.error)
                        } else {
                            (icons::Icon::Info, app.colors.accent)
                        };
                        icon.paint(ui.painter(), rect.center(), 16.0, color);
                        ui.set_max_width(520.0);
                        ui.label(RichText::new(&notice.text).color(app.colors.text));
                    });
                });
                if response.response.interact(egui::Sense::click()).clicked() {
                    closed = Some(i);
                }
            }
        });
    if let Some(i) = closed {
        app.notices.remove(i);
    }
}
