//! Changing themes with a live preview in the whole window.

use egui::color_picker::{Alpha, color_edit_button_srgba};
use egui::{ComboBox, DragValue, Frame, Margin, RichText, ScrollArea, TextEdit, Ui, vec2};

use super::icons::Icon;
use super::widgets::{Face, bold, button, flat_button, primary_button, switch};
use crate::app::{App, Picked};
use crate::i18n::{t, tf};
use crate::themes::{Colors, Kind, Theme, ThemeFont, contrast_ratio, from_hex, to_hex};

pub struct ThemeEditor {
    /// The version that the window shows.
    pub theme: Theme,
    original: Theme,
    confirm_delete: bool,
    /// A color that is being typed.
    typing: Option<(&'static str, String)>,
}

impl ThemeEditor {
    pub fn new(theme: Theme) -> Self {
        Self { original: theme.clone(), theme, confirm_delete: false, typing: None }
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Light => t("theme.light"),
        Kind::Dark => t("theme.dark"),
        Kind::Neutral => t("theme.neutral"),
        Kind::HighContrast => t("theme.high-contrast"),
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(mut editor) = app.theme_editor.take() else { return };
    let colors = app.colors;
    let mut open = true;
    Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(bold(t("command.theme-editor"), 16.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                open = !flat_button(
                    ui,
                    Face::Icon(Icon::Close),
                    vec2(30.0, 28.0),
                    t("button.close"),
                    false,
                    colors.text,
                    colors.button_hover,
                )
                .clicked();
            });
        });
        open &= actions(app, ui, &mut editor);
        ui.add_space(4.0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            properties(app, ui, &mut editor);
            color_list(ui, &colors, &mut editor);
        });
    });
    if open {
        app.theme_editor = Some(editor);
    } else {
        app.refocus = true;
    }
}

/// Saving, copying and so on. Returns `false` once the editor is done.
fn actions(app: &mut App, ui: &mut Ui, editor: &mut ThemeEditor) -> bool {
    let colors = app.colors;
    let changed = editor.theme != editor.original;
    let mut open = true;
    // The list shows which theme is being changed, and starts with another one.
    let mut other = None;
    ComboBox::from_id_salt("edited-theme").width(ui.available_width()).selected_text(&editor.original.name).show_ui(
        ui,
        |ui| {
            for theme in &app.themes.list {
                if ui.selectable_label(theme.id == editor.original.id, &theme.name).clicked() {
                    other = Some(theme.clone());
                }
            }
        },
    );
    if let Some(theme) = other {
        *editor = ThemeEditor::new(theme);
    }
    let mut use_theme = |app: &mut App, id: &str| app.settings.appearance.theme = id.to_owned();
    ui.horizontal_wrapped(|ui| {
        if editor.original.built_in {
            // The built-in themes stay as they are. Changes end up in a copy.
            if primary_button(ui, &colors, t("theme.save-copy")).clicked() {
                save_copy(app, editor, &mut use_theme);
            }
        } else {
            let clicked =
                ui.add_enabled_ui(changed, |ui| primary_button(ui, &colors, t("command.save")).clicked()).inner;
            if clicked {
                match app.themes.save(&editor.theme) {
                    Ok(()) => {
                        editor.original = editor.theme.clone();
                        use_theme(app, &editor.theme.id);
                        app.notice(t("notice.theme-saved"));
                    }
                    Err(error) => app.notice_error(error.to_string()),
                }
            }
            if button(ui, t("theme.duplicate")).clicked() {
                save_copy(app, editor, &mut use_theme);
            }
        }
        let reset = ui.add_enabled_ui(changed, |ui| button(ui, t("button.reset")).clicked()).inner;
        if reset {
            editor.theme = editor.original.clone();
        }
        if button(ui, t("button.export")).clicked() {
            let dialog = rfd::FileDialog::new()
                .set_file_name(format!("{}.toml", editor.theme.id))
                .add_filter(t("filter.theme"), &["toml"]);
            app.pick(Picked::ExportTheme(Box::new(editor.theme.clone())), dialog, None);
        }
        if button(ui, t("button.import")).clicked() {
            let dialog = rfd::FileDialog::new().add_filter(t("filter.theme"), &["toml"]);
            app.pick(Picked::ImportTheme, dialog, None);
            open = false;
        }
        if !editor.original.built_in {
            let text = if editor.confirm_delete { t("theme.delete-confirm") } else { t("button.delete") };
            if button(ui, text).clicked() {
                if editor.confirm_delete {
                    match app.themes.delete(&editor.original.id) {
                        Ok(()) => {
                            app.settings.appearance.theme = "system".into();
                            app.notice(t("notice.theme-deleted"));
                        }
                        Err(error) => app.notice_error(error.to_string()),
                    }
                    open = false;
                }
                editor.confirm_delete = true;
            }
        }
    });
    open
}

fn save_copy(app: &mut App, editor: &mut ThemeEditor, use_theme: &mut impl FnMut(&mut App, &str)) {
    let mut copy = editor.theme.clone();
    if copy.name == editor.original.name {
        copy.name = tf("theme.copy-of", &[&copy.name]);
    }
    copy.built_in = false;
    match app.themes.add(&copy) {
        Ok(id) => {
            use_theme(app, &id);
            if let Some(theme) = app.themes.get(&id) {
                *editor = ThemeEditor::new(theme.clone());
            }
            app.notice(t("notice.theme-saved"));
        }
        Err(error) => app.notice_error(error.to_string()),
    }
}

fn properties(app: &mut App, ui: &mut Ui, editor: &mut ThemeEditor) {
    let colors = app.colors;
    let theme = &mut editor.theme;
    egui::Grid::new("theme-properties").num_columns(2).spacing(vec2(12.0, 8.0)).show(ui, |ui| {
        ui.label(t("dialog.name"));
        ui.add(TextEdit::singleline(&mut theme.name).margin(vec2(8.0, 5.0)));
        ui.end_row();
        ui.label(t("theme.author"));
        ui.add(TextEdit::singleline(&mut theme.author).margin(vec2(8.0, 5.0)));
        ui.end_row();
        ui.label(t("theme.kind"));
        ComboBox::from_id_salt("theme-kind").selected_text(kind_name(theme.kind)).show_ui(ui, |ui| {
            for kind in Kind::ALL {
                ui.selectable_value(&mut theme.kind, kind, kind_name(kind));
            }
        });
        ui.end_row();
        ui.label(t("theme.corners"));
        ui.add(DragValue::new(&mut theme.style.corner_radius).range(0..=20));
        ui.end_row();
        ui.label(t("theme.contrast"));
        ui.add(DragValue::new(&mut theme.style.contrast).range(0.5..=1.5).speed(0.01).max_decimals(2));
        ui.end_row();
        ui.label(t("theme.opacity"));
        ui.add(DragValue::new(&mut theme.style.opacity).range(0.3..=1.0).speed(0.01).max_decimals(2));
        ui.end_row();
        ui.label(t("theme.tab-line"));
        switch(ui, &colors, &mut theme.style.tab_line, t("theme.tab-line"));
        ui.end_row();
        ui.label(t("theme.separators"));
        switch(ui, &colors, &mut theme.style.separators, t("theme.separators"));
        ui.end_row();
        ui.label(t("theme.font"));
        let families = app.font_families.get_or_insert_with(|| app.fonts.families());
        let current = theme.font.as_ref().map_or(t("theme.no-font"), |f| f.family.as_str()).to_owned();
        ComboBox::from_id_salt("theme-font").width(170.0).selected_text(current).show_ui(ui, |ui| {
            if ui.selectable_label(theme.font.is_none(), t("theme.no-font")).clicked() {
                theme.font = None;
            }
            for family in families.iter() {
                let selected = theme.font.as_ref().is_some_and(|f| f.family == *family);
                if ui.selectable_label(selected, family).clicked() {
                    theme.font = Some(ThemeFont { family: family.clone(), size: None });
                }
            }
        });
        ui.end_row();
    });
    let ratio = contrast_ratio(theme.effective_colors().editor_text, theme.effective_colors().editor);
    let (text, color) = if ratio < 4.5 {
        (tf("theme.low-contrast", &[&format!("{ratio:.1}")]), colors.warning)
    } else {
        (tf("theme.good-contrast", &[&format!("{ratio:.1}")]), colors.text_muted)
    };
    ui.label(RichText::new(text).small().color(color));
}

fn color_list(ui: &mut Ui, shown: &Colors, editor: &mut ThemeEditor) {
    for (group, names) in Colors::GROUPS {
        ui.add_space(8.0);
        ui.label(bold(t(&format!("color.group.{group}")), 13.0));
        for name in *names {
            let Some(color) = editor.theme.colors.get_mut(name) else { continue };
            ui.horizontal(|ui| {
                color_edit_button_srgba(ui, color, Alpha::OnlyBlend);
                let mut text = match &editor.typing {
                    Some((typed, text)) if typed == name => text.clone(),
                    _ => to_hex(*color),
                };
                let response = ui.add(TextEdit::singleline(&mut text).desired_width(76.0).margin(vec2(6.0, 4.0)));
                if response.changed() {
                    if let Some(new) = from_hex(text.trim()) {
                        *color = new;
                    }
                    editor.typing = Some((name, text));
                }
                if response.lost_focus() {
                    editor.typing = None;
                }
                ui.label(RichText::new(t(&format!("color.{name}"))).color(shown.text));
            });
        }
    }
}
