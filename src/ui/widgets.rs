//! Small building blocks that several parts of the window use.

use egui::containers::menu::{MenuConfig, SubMenuButton};
use egui::{
    Align2, Button, Color32, CornerRadius, FontFamily, FontId, Popup, PopupCloseBehavior, Pos2, Rect, Response,
    RichText, Role, Sense, Stroke, StrokeKind, Style, TextStyle, Ui, UiKind, UiStackInfo, Vec2, WidgetInfo, pos2, vec2,
};

use super::icons::Icon;
use crate::app::App;
use crate::app::commands::Command;
use crate::fonts::UI_BOLD;
use crate::i18n::t;
use crate::themes::Colors;

pub fn bold(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, FontFamily::Name(UI_BOLD.into())))
}

/// What a flat button shows.
#[derive(Clone, Copy)]
pub enum Face<'a> {
    Icon(Icon),
    Text(&'a str, FontStyle),
}

#[derive(Clone, Copy, PartialEq)]
pub enum FontStyle {
    Bold,
    Italic,
    Strikethrough,
}

/// A button without a frame, as in title bars and toolbars. `label` is read out and shown as a tooltip.
pub fn flat_button(
    ui: &mut Ui,
    face: Face,
    size: Vec2,
    label: &str,
    selected: bool,
    text: Color32,
    hover: Color32,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, selected, label));
    paint_flat(ui, rect, &response, face, selected, text, hover);
    response.on_hover_text(label)
}

fn paint_flat(ui: &Ui, rect: Rect, response: &Response, face: Face, selected: bool, text: Color32, hover: Color32) {
    let visuals = ui.visuals();
    let radius = visuals.widgets.inactive.corner_radius;
    let painter = ui.painter();
    if response.hovered() || selected || response.is_pointer_button_down_on() {
        let strength = if response.is_pointer_button_down_on() { 0.7 } else { 1.0 };
        painter.rect_filled(rect, radius, hover.gamma_multiply(strength));
    }
    if response.has_focus() {
        painter.rect_stroke(rect, radius, visuals.widgets.active.bg_stroke, StrokeKind::Inside);
    }
    let color = if ui.is_enabled() { text } else { text.gamma_multiply(0.4) };
    match face {
        Face::Icon(icon) => icon.paint(painter, rect.center(), 16.0, color),
        Face::Text(content, style) => {
            let family = match style {
                FontStyle::Bold => FontFamily::Name(UI_BOLD.into()),
                _ => FontFamily::Proportional,
            };
            let mut job = egui::text::LayoutJob::default();
            let format = egui::TextFormat {
                font_id: FontId::new(14.0, family),
                color,
                italics: style == FontStyle::Italic,
                strikethrough: if style == FontStyle::Strikethrough { Stroke::new(1.0, color) } else { Stroke::NONE },
                ..Default::default()
            };
            job.append(content, 0.0, format);
            let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
            painter.galley(rect.center() - galley.size() / 2.0, galley, color);
        }
    }
}

/// The tooltip of a command: its name and its keys.
pub fn hint(app: &App, command: Command) -> String {
    match app.keymap.keys(command) {
        Some(keys) => format!("{} ({})", command.label(), keys.label()),
        None => command.label().to_owned(),
    }
}

/// A button in a toolbar that runs a command.
pub fn tool(app: &mut App, ui: &mut Ui, command: Command, face: Face) {
    let label = hint(app, command);
    let (selected, enabled) = (app.is_checked(command).unwrap_or(false), app.is_enabled(command));
    let (text, hover) = (app.colors.text, app.colors.button_hover);
    let clicked = ui
        .add_enabled_ui(enabled, |ui| flat_button(ui, face, vec2(32.0, 30.0), &label, selected, text, hover).clicked())
        .inner;
    if clicked {
        app.queue.push(command);
    }
}

/// A thin vertical line between groups.
pub fn divider(ui: &mut Ui, colors: &Colors, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, height), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, colors.border));
}

pub fn primary_button(ui: &mut Ui, colors: &Colors, text: &str) -> Response {
    let button =
        Button::new(RichText::new(text).color(colors.accent_text)).fill(colors.accent).min_size(vec2(90.0, 32.0));
    ui.add(button)
}

pub fn button(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(text).min_size(vec2(90.0, 32.0)))
}

/// An on/off switch.
pub fn switch(ui: &mut Ui, colors: &Colors, on: &mut bool, label: &str) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(40.0, 20.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, *on, label));
    let how_on = ui.ctx().animate_bool_responsive(response.id, *on);
    let painter = ui.painter();
    let radius = rect.height() / 2.0;
    let knob = if response.hovered() { 6.5 } else { 5.5 };
    let center = pos2(egui::lerp(rect.left() + radius..=rect.right() - radius, how_on), rect.center().y);
    if *on {
        painter.rect_filled(rect, radius, colors.accent);
        painter.circle_filled(center, knob, colors.accent_text);
    } else {
        painter.rect(rect, radius, colors.input, Stroke::new(1.0, colors.text_muted), StrokeKind::Inside);
        painter.circle_filled(center, knob, colors.text_muted);
    }
    if response.has_focus() {
        painter.rect_stroke(rect.expand(3.0), radius + 3.0, Stroke::new(1.5, colors.focus), StrokeKind::Inside);
    }
    response
}

// ---------------------------------------------------------------------------------------------
// Menus

pub fn menu_style(style: &mut Style) {
    egui::containers::menu::menu_style(style);
    style.spacing.button_padding = vec2(12.0, 6.0);
    style.spacing.item_spacing.y = 1.0;
    style.visuals.widgets.active.bg_stroke = Stroke::NONE;
}

pub fn menu_config() -> MenuConfig {
    MenuConfig::new().style(menu_style as fn(&mut Style))
}

/// Shows a menu below a button, or at the pointer after a click with the right button.
pub fn popup(response: &Response, context: bool, content: impl FnOnce(&mut Ui)) {
    let popup = if context { Popup::context_menu(response) } else { Popup::menu(response) };
    let config = menu_config();
    let info = UiStackInfo::new(UiKind::Menu).with_tag_value(MenuConfig::MENU_CONFIG_TAG, config.clone());
    popup.close_behavior(PopupCloseBehavior::CloseOnClick).style(config.style).info(info).show(|ui| {
        ui.set_min_width(200.0);
        scrolling(ui, content);
    });
}

/// Menus only scroll if the window is too small for them.
pub fn scrolling(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    let height = ui.ctx().content_rect().height() - 90.0;
    ui.set_max_height(height);
    egui::ScrollArea::vertical().max_height(height).show(ui, content);
}

/// One line of a menu.
pub fn menu_row(ui: &mut Ui, label: &str, shortcut: &str, checked: Option<bool>, enabled: bool) -> Response {
    let font = TextStyle::Button.resolve(ui.style());
    let measure =
        |text: &str| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), Color32::PLACEHOLDER).size().x;
    let indent = if checked.is_some() { 32.0 } else { 12.0 };
    let gap = if shortcut.is_empty() { 16.0 } else { 40.0 };
    let width = indent + measure(label) + gap + measure(shortcut) + 12.0;
    // The first pass finds out how wide the menu has to be.
    let size = vec2(if ui.is_sizing_pass() { width } else { width.max(ui.available_width()) }, 30.0);
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| match checked {
            Some(on) => WidgetInfo::selected(Role::MenuItemCheckBox, enabled, on, label),
            None => WidgetInfo::labeled(Role::MenuItem, enabled, label),
        });
        let visuals = ui.visuals();
        let text = visuals.widgets.inactive.fg_stroke.color;
        let muted = visuals.weak_text_color();
        let painter = ui.painter();
        if response.hovered() || response.has_focus() {
            painter.rect_filled(rect, visuals.widgets.hovered.corner_radius, visuals.widgets.hovered.weak_bg_fill);
        }
        let y = rect.center().y;
        if checked == Some(true) {
            Icon::Check.paint(painter, pos2(rect.left() + 16.0, y), 16.0, text);
        }
        painter.text(pos2(rect.left() + indent, y), Align2::LEFT_CENTER, label, font.clone(), text);
        painter.text(pos2(rect.right() - 12.0, y), Align2::RIGHT_CENTER, shortcut, font.clone(), muted);
        response
    })
    .inner
}

pub fn menu_separator(ui: &mut Ui) {
    let width = if ui.is_sizing_pass() { 0.0 } else { ui.available_width() };
    let (rect, _) = ui.allocate_exact_size(vec2(width, 7.0), Sense::hover());
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    ui.painter().hline(rect.x_range(), rect.center().y, stroke);
}

pub fn submenu(ui: &mut Ui, label: &str, content: impl FnOnce(&mut Ui)) {
    SubMenuButton::from_button(
        Button::new(label).min_size(vec2(0.0, 30.0)).right_text(SubMenuButton::arrow_atom(None)),
    )
    .config(menu_config())
    .ui(ui, |ui| {
        ui.set_min_width(200.0);
        content(ui);
    });
}

impl App {
    /// Menu entries for commands. `None` draws a line.
    pub fn menu_items(&mut self, ui: &mut Ui, items: &[Option<Command>]) {
        for item in items {
            let Some(command) = *item else {
                menu_separator(ui);
                continue;
            };
            let shortcut = self.shortcut(command);
            let (checked, enabled) = (self.is_checked(command), self.is_enabled(command));
            if menu_row(ui, command.label(), &shortcut, checked, enabled).clicked() {
                self.queue.push(command);
                ui.close();
            }
        }
    }

    pub fn shortcut(&self, command: Command) -> String {
        // The system sends these as events of their own, so they are not in the key map.
        let ctrl = |key: &str| format!("{}+{key}", t("key.ctrl"));
        match command {
            Command::Cut => ctrl("X"),
            Command::Copy => ctrl("C"),
            Command::Paste => ctrl("V"),
            Command::Delete => t("key.delete").into(),
            _ => self.keymap.keys(command).map(|k| k.label()).unwrap_or_default(),
        }
    }
}

/// Text that is cut off with an ellipsis where the space ends. Returns the width.
pub fn elided(ui: &Ui, at: Pos2, text: &str, font: FontId, color: Color32, width: f32) -> f32 {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
    let size = galley.size();
    ui.painter().galley(pos2(at.x, at.y - size.y / 2.0), galley, color);
    size.x
}

/// A text field over the whole width of a dialog.
pub fn field(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    let edit =
        egui::TextEdit::singleline(text).hint_text(hint.to_owned()).desired_width(f32::INFINITY).margin(vec2(8.0, 6.0));
    ui.add(edit.align(Align2::LEFT_CENTER))
}

pub fn rounded_top(radius: CornerRadius) -> CornerRadius {
    CornerRadius { sw: 0, se: 0, ..radius }
}
