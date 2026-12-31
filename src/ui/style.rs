//! Turns a theme into the style of the widgets.

use egui::epaint::Shadow;
use egui::style::{WidgetVisuals, Widgets};
use egui::{Color32, Context, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Visuals, vec2};

use crate::fonts::UI_BOLD;
use crate::themes::{Colors, Kind, Theme};

pub fn apply(ctx: &Context, theme: &Theme, colors: &Colors) {
    let dark = theme.is_dark();
    let radius = CornerRadius::same(theme.style.corner_radius);
    let small = CornerRadius::same(theme.style.corner_radius.min(4));
    let high_contrast = theme.kind == Kind::HighContrast;
    let widget = |fill: Color32, text: Color32, stroke: Stroke| WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: stroke,
        corner_radius: small,
        fg_stroke: Stroke::new(1.0, text),
        expansion: 0.0,
    };
    let border = Stroke::new(1.0, colors.border);
    let shadow =
        Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(if dark { 110 } else { 45 }) };

    let mut visuals = if dark { Visuals::dark() } else { Visuals::light() };
    visuals.widgets = Widgets {
        noninteractive: widget(colors.window, colors.text, border),
        inactive: widget(colors.button, colors.button_text, border),
        hovered: widget(
            colors.button_hover,
            colors.button_text,
            if high_contrast { Stroke::new(2.0, colors.focus) } else { border },
        ),
        active: widget(colors.button_active, colors.button_text, Stroke::new(1.5, colors.focus)),
        open: widget(colors.button_active, colors.button_text, border),
    };
    visuals.selection.bg_fill = colors.selection;
    visuals.selection.stroke = Stroke::new(1.0, colors.text);
    visuals.weak_text_color = Some(colors.text_muted);
    visuals.hyperlink_color = colors.accent;
    visuals.faint_bg_color = colors.button;
    visuals.extreme_bg_color = colors.input;
    visuals.text_edit_bg_color = Some(colors.input);
    visuals.warn_fg_color = colors.warning;
    visuals.error_fg_color = colors.error;
    visuals.panel_fill = colors.window;
    visuals.window_fill = colors.menu;
    visuals.window_stroke = border;
    visuals.window_corner_radius = radius;
    visuals.menu_corner_radius = radius;
    visuals.window_shadow = shadow;
    visuals.popup_shadow = shadow;
    visuals.text_cursor.stroke = Stroke::new(1.5, colors.text);
    visuals.slider_trailing_fill = true;
    visuals.interact_cursor = None;

    let bold = || FontFamily::Name(UI_BOLD.into());
    ctx.all_styles_mut(|style| {
        style.visuals = visuals.clone();
        style.text_styles = [
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Heading, FontId::new(20.0, bold())),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        style.animation_time = 0.08;
        let spacing = &mut style.spacing;
        spacing.item_spacing = vec2(8.0, 8.0);
        spacing.button_padding = vec2(12.0, 5.0);
        spacing.interact_size = vec2(32.0, 30.0);
        spacing.menu_margin = Margin::same(4);
        spacing.combo_height = 360.0;
        spacing.slider_width = 160.0;
        spacing.icon_width = 18.0;
        spacing.tooltip_width = 360.0;
        spacing.scroll.floating = false;
        spacing.scroll.bar_width = 8.0;
        spacing.scroll.foreground_color = false;
        style.interaction.selectable_labels = false;
        style.interaction.tooltip_delay = 0.6;
    });
}
