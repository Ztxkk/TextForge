//! The title bar with tabs and window buttons.

use egui::{
    Color32, CornerRadius, CursorIcon, FontId, Id, PointerButton, Rect, ResizeDirection, Role, Sense, Stroke, Ui,
    UiBuilder, ViewportCommand, WidgetInfo, pos2, vec2,
};

use super::icons::{Icon, logo};
use super::widgets::{Face, elided, flat_button, menu_row, popup, rounded_top};
use crate::app::App;
use crate::app::commands::Command;
use crate::i18n::t;
use crate::settings::{TabClose, TabPlacement, TabWidth};

pub const HEIGHT: f32 = 40.0;
const TAB_HEIGHT: f32 = 33.0;
const MIN_TAB: f32 = 90.0;
const MAX_TAB: f32 = 240.0;
const WINDOW_BUTTON: f32 = 46.0;

/// The title bar that replaces the one of the system.
pub fn show(app: &mut App, ui: &mut Ui) {
    let rect = ui.max_rect();
    let background = ui.interact(rect, Id::unique("title-bar"), Sense::click_and_drag());
    if background.double_clicked() {
        toggle_maximized(app, ui);
    } else if background.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    let icon = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(18.0, 18.0));
    logo(ui.painter(), icon);

    let buttons = if app.fullscreen { 0.0 } else { WINDOW_BUTTON * 3.0 };
    let area =
        Rect::from_min_max(pos2(rect.left() + 40.0, rect.top()), pos2(rect.right() - buttons - 24.0, rect.bottom()));
    if app.settings.appearance.tab_placement == TabPlacement::TitleBar {
        tabs(app, ui, area, false);
    } else {
        let doc = app.current();
        let title = format!("{}{} - TextForge", if doc.needs_saving() { "*" } else { "" }, doc.title());
        elided(ui, area.left_center(), &title, FontId::proportional(13.0), app.colors.tab_active_text, area.width());
    }
    if !app.fullscreen {
        window_buttons(app, ui, rect);
    }
}

fn toggle_maximized(app: &App, ui: &Ui) {
    ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!app.window.maximized));
}

fn window_buttons(app: &mut App, ui: &mut Ui, bar: Rect) {
    let colors = app.colors;
    let maximize = if app.window.maximized {
        (Icon::Restore, t("window.restore"))
    } else {
        (Icon::Maximize, t("window.maximize"))
    };
    let buttons = [(Icon::Minimize, t("window.minimize")), maximize, (Icon::Close, t("window.close"))];
    for (i, (icon, label)) in buttons.into_iter().enumerate() {
        let left = bar.right() - WINDOW_BUTTON * (3 - i) as f32;
        let rect = Rect::from_min_size(pos2(left, bar.top()), vec2(WINDOW_BUTTON, bar.height()));
        let response = ui.interact(rect, Id::unique(("window-button", i)), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        let close = i == 2;
        let mut color = colors.tab_inactive_text;
        if response.hovered() || response.has_focus() {
            // Red is what every window uses to say that this button closes it.
            ui.painter().rect_filled(
                rect,
                0.0,
                if close { Color32::from_rgb(0xc4, 0x2b, 0x1c) } else { colors.tab_hover },
            );
            color = if close { Color32::WHITE } else { colors.tab_active_text };
        }
        icon.paint(ui.painter(), rect.center(), 14.0, color);
        if response.clicked() {
            match i {
                0 => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)),
                1 => toggle_maximized(app, ui),
                _ => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
            }
        }
    }
}

/// A row of tabs with the button for new documents. `below` puts it under the text, with the open side up.
pub fn tabs(app: &mut App, ui: &mut Ui, area: Rect, below: bool) {
    let ctx = ui.ctx().clone();
    let font = FontId::proportional(13.0);
    let appearance = &app.settings.appearance;
    let (equal, close_mode) = (appearance.tab_width == TabWidth::Equal, appearance.tab_close);
    let count = app.docs.len();
    let titles: Vec<String> = app.docs.iter_mut().map(|d| d.title()).collect();
    let mut widths: Vec<f32> = titles
        .iter()
        .map(|title| {
            let text = ui.painter().layout_no_wrap(title.clone(), font.clone(), Color32::WHITE).size().x;
            if equal { 180.0 } else { (text + 58.0).clamp(MIN_TAB, MAX_TAB) }
        })
        .collect();
    // Two buttons follow behind the tabs: a new tab, and the list of all tabs if they do not fit.
    let room = (area.width() - 72.0).max(MIN_TAB);
    let total: f32 = widths.iter().sum();
    if total > room {
        let largest = (room / count as f32).max(MIN_TAB);
        widths.iter_mut().for_each(|w| *w = w.min(largest));
        // Space that short titles leave goes to the long ones.
        let rest = room - widths.iter().sum::<f32>();
        let long = widths.iter().filter(|w| **w >= largest).count();
        if rest > 0.0 && long > 0 {
            widths.iter_mut().filter(|w| **w >= largest).for_each(|w| *w += rest / long as f32);
        }
    }
    let total: f32 = widths.iter().sum();
    let overflow = total > room + 1.0;
    let top = if below { area.top() } else { area.bottom() - TAB_HEIGHT };
    let strip = Rect::from_min_size(pos2(area.left(), top), vec2(total.min(room), TAB_HEIGHT));

    let current = app.current_index();
    let state = Id::unique("tab-scroll");
    let (mut scroll, shown): (f32, usize) = ctx.data(|d| d.get_temp(state)).unwrap_or((0.0, usize::MAX));
    if ui.rect_contains_pointer(strip) {
        scroll -= ctx.input(|i| i.smooth_scroll_delta().x + i.smooth_scroll_delta().y);
    }
    if shown != current {
        let left: f32 = widths[..current].iter().sum();
        scroll = scroll.clamp((left + widths[current] - strip.width()).min(left), left);
    }
    scroll = scroll.clamp(0.0, (total - strip.width()).max(0.0));
    ctx.data_mut(|d| d.insert_temp(state, (scroll, current)));

    let colors = app.colors;
    let radius = CornerRadius::same(app.theme.style.corner_radius);
    let radius = if below { CornerRadius { nw: 0, ne: 0, ..radius } } else { rounded_top(radius) };
    let mut left = strip.left() - scroll;
    let mut lefts = Vec::with_capacity(count);
    let mut dragged = None;
    let mut child = ui.new_child(UiBuilder::new().max_rect(strip));
    child.set_clip_rect(strip.intersect(ui.clip_rect()));
    for index in 0..count {
        let rect = Rect::from_min_size(pos2(left, top), vec2(widths[index], TAB_HEIGHT));
        lefts.push(rect.center().x);
        left += widths[index];
        if !rect.intersects(strip) {
            continue;
        }
        let ui = &mut child;
        let (id, pinned, modified) = {
            let doc = &app.docs[index];
            (doc.id, doc.pinned, doc.needs_saving())
        };
        let active = index == current;
        let visible = active || (app.is_split() && app.active.contains(&index));
        let response = ui.interact(rect, Id::unique(("tab", id)), Sense::click_and_drag());
        let title = &titles[index];
        response.widget_info(|| {
            let label = if modified { format!("{title}, {}", t("status.modified")) } else { title.clone() };
            WidgetInfo::selected(Role::Tab, true, active, label)
        });
        let hovered = ui.rect_contains_pointer(rect);
        let painter = ui.painter().clone();
        if active {
            painter.rect_filled(rect, radius, colors.tab_active);
        } else if hovered || visible {
            painter.rect_filled(rect, radius, colors.tab_hover.gamma_multiply(if hovered { 1.0 } else { 0.6 }));
        } else {
            painter.rect_filled(rect, radius, colors.tab_inactive);
            if index + 1 != current && index + 1 < count {
                let x = rect.right() - 0.5;
                painter.vline(x, rect.center().y - 8.0..=rect.center().y + 8.0, Stroke::new(1.0, colors.border));
            }
        }
        if active && app.theme.style.tab_line {
            let y = if below { rect.bottom() - 1.0 } else { rect.top() + 1.0 };
            painter.hline(rect.x_range().shrink(2.0), y, Stroke::new(2.0, colors.accent));
        }
        if response.has_focus() {
            painter.rect_stroke(rect.shrink(1.0), radius, Stroke::new(1.5, colors.focus), egui::StrokeKind::Inside);
        }
        let text_color = if active { colors.tab_active_text } else { colors.tab_inactive_text };
        let mut x = rect.left() + 12.0;
        if pinned {
            Icon::Pin.paint(&painter, pos2(x + 5.0, rect.center().y), 13.0, text_color);
            x += 17.0;
        }
        let end = Rect::from_center_size(pos2(rect.right() - 19.0, rect.center().y), vec2(22.0, 22.0));
        let can_close = match close_mode {
            TabClose::Always => active || hovered || !modified,
            TabClose::ActiveOnly => active,
            TabClose::Never => false,
        };
        let text_right = if can_close || modified { end.left() - 2.0 } else { rect.right() - 8.0 };
        elided(ui, pos2(x, rect.center().y), title, font.clone(), text_color, text_right - x);

        let mut close = response.middle_clicked();
        let over_end = can_close && ui.rect_contains_pointer(end);
        if can_close && (!modified || over_end || (hovered && !active)) {
            let button = ui.interact(end, Id::unique(("close-tab", id)), Sense::click());
            button.widget_info(|| {
                WidgetInfo::labeled(Role::Button, true, format!("{}: {title}", t("command.close-tab")))
            });
            if button.hovered() || button.has_focus() {
                painter.rect_filled(end, app.theme.style.corner_radius.min(4), colors.text.gamma_multiply(0.12));
            }
            Icon::Close.paint(&painter, end.center(), 12.0, text_color);
            close |= button.clicked();
        } else if modified {
            painter.circle_filled(end.center(), 4.0, text_color);
        }
        if close {
            app.close_tabs(|_, d| d.id == id);
            return;
        }
        if response.clicked() {
            app.activate(index);
        }
        if response.drag_started() {
            app.activate(index);
        }
        if response.dragged() {
            dragged = Some(index);
        }
        if let Some(path) = &app.docs[index].path
            && !response.dragged()
        {
            response.clone().on_hover_text(path.display().to_string());
        }
        popup(&response, true, |ui| {
            if app.current_index() != index {
                app.activate(index);
            }
            app.menu_items(
                ui,
                &[
                    Some(Command::CloseTab),
                    Some(Command::CloseOthers),
                    Some(Command::CloseRight),
                    Some(Command::ReopenTab),
                    None,
                    Some(Command::PinTab),
                    Some(Command::RenameTab),
                    None,
                    Some(Command::Save),
                    Some(Command::Reload),
                    Some(Command::CopyPath),
                    Some(Command::Reveal),
                ],
            );
        });
    }
    if let (Some(from), Some(pointer)) = (dragged, ctx.pointer_interact_pos()) {
        ctx.set_cursor_icon(CursorIcon::Grabbing);
        // The tab changes its place once the pointer has passed the middle of its neighbor.
        let to = if from + 1 < count && pointer.x > lefts[from + 1] {
            from + 1
        } else if from > 0 && pointer.x < lefts[from - 1] {
            from - 1
        } else {
            from
        };
        if to != from && app.docs[from].pinned == app.docs[to].pinned {
            app.move_tab(from, to);
        }
    }

    let buttons = Rect::from_min_size(pos2(strip.right() + 4.0, top), vec2(68.0, TAB_HEIGHT));
    let mut child =
        ui.new_child(UiBuilder::new().max_rect(buttons).layout(egui::Layout::left_to_right(egui::Align::Center)));
    child.spacing_mut().item_spacing.x = 2.0;
    let ui = &mut child;
    let size = vec2(32.0, 28.0);
    let label = super::widgets::hint(app, Command::NewTab);
    if flat_button(ui, Face::Icon(Icon::Plus), size, &label, false, colors.tab_active_text, colors.tab_hover).clicked()
    {
        app.queue.push(Command::NewTab);
    }
    if overflow {
        let label = t("tab.all");
        let button = flat_button(
            ui,
            Face::Icon(Icon::ChevronDown),
            size,
            label,
            false,
            colors.tab_active_text,
            colors.tab_hover,
        );
        popup(&button, false, |ui| {
            for (index, title) in titles.iter().enumerate() {
                if menu_row(ui, title, "", Some(index == current), true).clicked() {
                    app.activate(index);
                    ui.close();
                }
            }
        });
    }
}

/// Lets the user resize a window that has no frame of the system.
pub fn resize_edges(app: &App, ui: &Ui) {
    if app.settings.appearance.system_title_bar || app.window.maximized || app.fullscreen {
        return;
    }
    let ctx = ui.ctx();
    let rect = ctx.content_rect();
    if cfg!(not(windows)) {
        let stroke = Stroke::new(1.0, app.colors.border);
        ui.painter().rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Inside);
    }
    let Some(pointer) = ctx.pointer_hover_pos() else { return };
    let edge = 5.0;
    let corner = 14.0;
    if !rect.contains(pointer) || rect.shrink(edge).contains(pointer) {
        return;
    }
    let near = |a: f32, b: f32| (a - b).abs() < corner;
    let (west, east) = (near(pointer.x, rect.left()), near(pointer.x, rect.right()));
    let (north, south) = (near(pointer.y, rect.top()), near(pointer.y, rect.bottom()));
    let (direction, cursor) = match (north, south, west, east) {
        (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNwSe),
        (true, _, _, true) => (ResizeDirection::NorthEast, CursorIcon::ResizeNeSw),
        (_, true, true, _) => (ResizeDirection::SouthWest, CursorIcon::ResizeNeSw),
        (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeNwSe),
        (true, ..) => (ResizeDirection::North, CursorIcon::ResizeVertical),
        (_, true, ..) => (ResizeDirection::South, CursorIcon::ResizeVertical),
        (_, _, true, _) => (ResizeDirection::West, CursorIcon::ResizeHorizontal),
        _ => (ResizeDirection::East, CursorIcon::ResizeHorizontal),
    };
    // The area lies above everything else, so that a press does not reach what is below.
    let edges = [
        Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + edge)),
        Rect::from_min_max(pos2(rect.left(), rect.bottom() - edge), rect.max),
        Rect::from_min_max(rect.min, pos2(rect.left() + edge, rect.bottom())),
        Rect::from_min_max(pos2(rect.right() - edge, rect.top()), rect.max),
    ];
    for (i, area) in edges.into_iter().enumerate() {
        let response = ui.interact(area, Id::unique(("resize", i)), Sense::drag());
        if response.contains_pointer() {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|input| input.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
            }
        }
    }
}

/// The version for a row of its own, below the menu or above the status bar.
pub fn tab_row(app: &mut App, ui: &mut Ui, below: bool) {
    let area = ui.max_rect().shrink2(vec2(8.0, 0.0));
    tabs(app, ui, area, below);
}
