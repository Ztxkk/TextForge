//! The settings, as a page in place of the editor.

use egui::{
    Align, ComboBox, CornerRadius, DragValue, Event, Frame, Id, Key, Layout, Margin, RichText, Role, ScrollArea, Sense,
    Slider, Stroke, Ui, WidgetInfo, vec2,
};

use super::icons::Icon;
use super::widgets::{Face, bold, button, flat_button, switch};
use crate::app::commands::{Command, Keys};
use crate::app::{App, Page, Picked, describe};
use crate::encoding::{LineEnding, TextEncoding};
use crate::i18n::{self, t, tf};
use crate::settings::{
    BackupMode, CursorStyle, ExternalChange, OpenIn, Settings, StartMode, TabClose, TabPlacement, TabWidth,
};
use crate::themes::Colors;
use crate::ui::theme_editor::ThemeEditor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Appearance,
    Editor,
    Files,
    Writing,
    Shortcuts,
    System,
}

impl Section {
    const ALL: [Self; 6] = [Self::Appearance, Self::Editor, Self::Files, Self::Writing, Self::Shortcuts, Self::System];

    fn label(self) -> &'static str {
        match self {
            Self::Appearance => t("settings.appearance"),
            Self::Editor => t("settings.editor"),
            Self::Files => t("settings.files"),
            Self::Writing => t("settings.writing"),
            Self::Shortcuts => t("settings.shortcuts"),
            Self::System => t("settings.system"),
        }
    }
}

pub fn show(app: &mut App, ui: &mut Ui, section: Section) {
    let colors = app.colors;
    let narrow = ui.available_width() < 640.0;
    // Asked first, because the state must not be read while the input is locked.
    let waiting = is_capturing(ui.ctx());
    if !waiting && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
        app.page = Page::Editor;
        app.refocus = true;
    }
    egui::Panel::left("settings-sections")
        .exact_size(if narrow { 150.0 } else { 220.0 })
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(colors.window).inner_margin(Margin::same(12)))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let back = flat_button(
                    ui,
                    Face::Icon(Icon::ArrowLeft),
                    vec2(34.0, 34.0),
                    t("settings.back"),
                    false,
                    colors.text,
                    colors.button_hover,
                );
                if back.clicked() {
                    app.page = Page::Editor;
                    app.refocus = true;
                }
                ui.label(bold(t("command.settings"), 18.0));
            });
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            for entry in Section::ALL {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
                let active = entry == section;
                response.widget_info(|| WidgetInfo::selected(Role::Tab, true, active, entry.label()));
                let painter = ui.painter();
                if active || response.hovered() || response.has_focus() {
                    painter.rect_filled(rect, 4.0, if active { colors.button_active } else { colors.button_hover });
                }
                if active {
                    let mark = egui::Rect::from_center_size(rect.left_center() + vec2(2.0, 0.0), vec2(3.0, 16.0));
                    painter.rect_filled(mark, 2.0, colors.accent);
                }
                let font = egui::TextStyle::Body.resolve(ui.style());
                painter.text(
                    rect.left_center() + vec2(14.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    entry.label(),
                    font,
                    colors.text,
                );
                if response.clicked() {
                    app.page = Page::Settings(entry);
                }
            }
        });
    egui::CentralPanel::default().frame(Frame::new().fill(colors.window).inner_margin(Margin::symmetric(20, 12))).show(
        ui,
        |ui| {
            ScrollArea::vertical().id_salt(section.label()).auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(820.0_f32.min(ui.available_width() - 12.0));
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.label(bold(section.label(), 24.0));
                ui.add_space(6.0);
                match section {
                    Section::Appearance => appearance(app, ui),
                    Section::Editor => editor(app, ui),
                    Section::Files => files(app, ui),
                    Section::Writing => writing(app, ui),
                    Section::Shortcuts => shortcuts(app, ui),
                    Section::System => system(app, ui),
                }
                ui.add_space(20.0);
            });
        },
    );
}

/// One setting: name and explanation on the left, the control on the right.
fn row(ui: &mut Ui, colors: &Colors, title: &str, text: &str, control: impl FnOnce(&mut Ui)) {
    let frame = Frame::new()
        .fill(colors.dialog)
        .stroke(Stroke::new(1.0, colors.border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(16, 10));
    frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(34.0);
            ui.set_width(ui.available_width());
            let space = ui.available_width();
            ui.allocate_ui_with_layout(
                vec2((space * 0.56).max(120.0), 34.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        if text.is_empty() {
                            ui.add_space(7.0);
                        }
                        ui.add(egui::Label::new(title).wrap());
                        if !text.is_empty() {
                            ui.add(egui::Label::new(RichText::new(text).small().color(colors.text_muted)).wrap());
                        }
                    });
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), control);
        });
    });
}

fn toggle(ui: &mut Ui, colors: &Colors, title: &str, text: &str, on: &mut bool) {
    row(ui, colors, title, text, |ui| _ = switch(ui, colors, on, title));
}

fn group(ui: &mut Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(bold(title, 14.0));
}

/// A list of choices. The texts come from the language files.
fn choice<T: Copy + PartialEq>(ui: &mut Ui, id: &str, value: &mut T, all: &[T], name: impl Fn(T) -> String) {
    ComboBox::from_id_salt(id).width(200.0).selected_text(name(*value)).show_ui(ui, |ui| {
        for option in all {
            ui.selectable_value(value, *option, name(*option));
        }
    });
}

fn number<N: egui::emath::Numeric>(
    ui: &mut Ui,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    speed: f64,
    suffix: &str,
) {
    ui.add(
        DragValue::new(value)
            .range(range)
            .speed(speed)
            .max_decimals(2)
            .suffix(suffix.to_owned())
            .min_size(vec2(80.0, 30.0)),
    );
}

fn appearance(app: &mut App, ui: &mut Ui) {
    let colors = app.colors;
    let languages = i18n::languages(&app.paths.locales());
    row(ui, &colors, t("settings.language"), t("settings.language-text"), |ui| {
        let current = &mut app.settings.language;
        let name =
            languages.iter().find(|l| l.id == *current).map_or(t("settings.language-system"), |l| &l.name).to_owned();
        ComboBox::from_id_salt("language").width(200.0).selected_text(name).show_ui(ui, |ui| {
            ui.selectable_value(current, "auto".into(), t("settings.language-system"));
            for language in &languages {
                ui.selectable_value(current, language.id.clone(), &language.name);
            }
        });
    });

    group(ui, t("settings.colors"));
    let names: Vec<(String, String)> = app.themes.list.iter().map(|t| (t.id.clone(), t.name.clone())).collect();
    let pick = |ui: &mut Ui, id: &str, value: &mut String, system: bool| {
        let current =
            names.iter().find(|(id, _)| id == value).map_or(t("settings.theme-system"), |(_, name)| name).to_owned();
        ComboBox::from_id_salt(id).width(200.0).selected_text(current).show_ui(ui, |ui| {
            if system {
                ui.selectable_value(value, "system".into(), t("settings.theme-system"));
            }
            for (id, name) in &names {
                ui.selectable_value(value, id.clone(), name);
            }
        });
    };
    row(ui, &colors, t("settings.theme"), t("settings.theme-text"), |ui| {
        pick(ui, "theme", &mut app.settings.appearance.theme, true);
    });
    if app.settings.appearance.theme == "system" {
        row(ui, &colors, t("settings.light-theme"), "", |ui| {
            pick(ui, "light", &mut app.settings.appearance.light_theme, false)
        });
        row(ui, &colors, t("settings.dark-theme"), "", |ui| {
            pick(ui, "dark", &mut app.settings.appearance.dark_theme, false)
        });
    }
    row(ui, &colors, t("command.theme-editor"), t("settings.theme-editor-text"), |ui| {
        if button(ui, t("button.open")).clicked() {
            app.theme_editor = Some(ThemeEditor::new(app.theme.clone()));
            app.page = Page::Editor;
        }
        if button(ui, t("button.import")).clicked() {
            let dialog = rfd::FileDialog::new().add_filter(t("filter.theme"), &["toml"]);
            app.pick(Picked::ImportTheme, dialog, None);
        }
    });
    for (path, error) in app.themes.broken.clone() {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        ui.label(RichText::new(tf("notice.theme-broken", &[&name, &error])).small().color(colors.error));
    }

    let look = &mut app.settings.appearance;
    group(ui, t("settings.window"));
    row(ui, &colors, t("settings.scale"), "", |ui| {
        // The size changes when the pointer is released, otherwise the slider would move away from it.
        let id = Id::unique("scale");
        let mut scale = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(look.scale);
        let response = ui.add(
            Slider::new(&mut scale, 0.75..=2.0).step_by(0.05).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)),
        );
        if response.dragged() {
            ui.ctx().data_mut(|d| d.insert_temp(id, scale));
        } else {
            ui.ctx().data_mut(|d| d.remove::<f32>(id));
            look.scale = scale;
        }
    });
    toggle(ui, &colors, t("settings.menu-bar"), t("settings.menu-bar-text"), &mut look.menu_bar);
    toggle(ui, &colors, t("command.toolbar"), t("settings.toolbar-text"), &mut look.toolbar);
    toggle(
        ui,
        &colors,
        t("settings.formatting-toolbar"),
        t("settings.formatting-toolbar-text"),
        &mut look.formatting_toolbar,
    );
    toggle(
        ui,
        &colors,
        t("settings.system-title-bar"),
        t("settings.system-title-bar-text"),
        &mut look.system_title_bar,
    );
    toggle(ui, &colors, t("command.always-on-top"), "", &mut look.always_on_top);
    toggle(ui, &colors, t("settings.remember-window"), "", &mut look.remember_window);

    group(ui, t("settings.tabs"));
    row(ui, &colors, t("settings.tab-placement"), "", |ui| {
        choice(ui, "tab-placement", &mut look.tab_placement, TabPlacement::ALL, |c| t(c.key()).into());
    });
    row(ui, &colors, t("settings.tab-width"), "", |ui| {
        choice(ui, "tab-width", &mut look.tab_width, TabWidth::ALL, |c| t(c.key()).into());
    });
    row(ui, &colors, t("settings.tab-close"), "", |ui| {
        choice(ui, "tab-close", &mut look.tab_close, TabClose::ALL, |c| t(c.key()).into());
    });

    group(ui, t("command.status-bar"));
    toggle(ui, &colors, t("settings.show-status-bar"), "", &mut look.status_bar);
    if look.status_bar {
        let status = &mut look.status;
        for (title, on) in [
            (t("settings.status-position"), &mut status.position),
            (t("settings.status-characters"), &mut status.characters),
            (t("settings.status-words"), &mut status.words),
            (t("settings.status-state"), &mut status.state),
            (t("settings.status-view"), &mut status.view),
            (t("settings.status-zoom"), &mut status.zoom),
            (t("settings.status-line-ending"), &mut status.line_ending),
            (t("settings.status-encoding"), &mut status.encoding),
        ] {
            toggle(ui, &colors, title, "", on);
        }
    }
}

fn editor(app: &mut App, ui: &mut Ui) {
    let colors = app.colors;
    group(ui, t("settings.font"));
    let families = app.font_families.get_or_insert_with(|| app.fonts.families()).clone();
    let font = &mut app.settings.font;
    row(ui, &colors, t("settings.font-family"), "", |ui| {
        let shown = if font.family.is_empty() { t("settings.font-default") } else { &font.family }.to_owned();
        ComboBox::from_id_salt("font").width(240.0).selected_text(shown).show_ui(ui, |ui| {
            ui.selectable_value(&mut font.family, String::new(), t("settings.font-default"));
            for family in &families {
                ui.selectable_value(&mut font.family, family.clone(), family);
            }
        });
    });
    row(ui, &colors, t("settings.font-size"), "", |ui| number(ui, &mut font.size, 4.0..=200.0, 0.1, " pt"));
    row(ui, &colors, t("settings.font-weight"), t("settings.font-weight-text"), |ui| {
        choice(ui, "weight", &mut font.weight, &[300, 400, 500, 600, 700], |w| {
            let key = match w {
                300 => "weight.light",
                500 => "weight.medium",
                600 => "weight.semibold",
                700 => "weight.bold",
                _ => "weight.normal",
            };
            t(key).into()
        });
    });
    row(ui, &colors, t("settings.line-spacing"), "", |ui| number(ui, &mut font.line_spacing, 0.8..=4.0, 0.01, ""));
    toggle(ui, &colors, t("settings.theme-font"), t("settings.theme-font-text"), &mut font.use_theme_font);

    let view = &mut app.settings.view;
    group(ui, t("settings.display"));
    toggle(ui, &colors, t("command.word-wrap"), t("settings.word-wrap-text"), &mut view.word_wrap);
    toggle(ui, &colors, t("command.line-numbers"), "", &mut view.line_numbers);
    toggle(ui, &colors, t("settings.current-line"), "", &mut view.current_line);
    toggle(ui, &colors, t("settings.indent-guides"), "", &mut view.indent_guides);
    toggle(ui, &colors, t("command.whitespace"), "", &mut view.whitespace);
    toggle(
        ui,
        &colors,
        t("command.control-characters"),
        t("settings.control-characters-text"),
        &mut view.control_characters,
    );
    row(ui, &colors, t("settings.padding"), "", |ui| number(ui, &mut view.padding, 0.0..=200.0, 0.5, " px"));
    row(ui, &colors, t("settings.zoom"), t("settings.zoom-text"), |ui| number(ui, &mut view.zoom, 10..=500, 1.0, " %"));

    group(ui, t("settings.cursor"));
    row(ui, &colors, t("settings.cursor-style"), "", |ui| {
        choice(ui, "cursor", &mut view.cursor, CursorStyle::ALL, |c| t(c.key()).into());
    });
    toggle(ui, &colors, t("settings.cursor-blink"), "", &mut view.cursor_blink);

    group(ui, t("settings.scrolling"));
    row(ui, &colors, t("settings.scroll-speed"), "", |ui| number(ui, &mut view.scroll_speed, 0.1..=10.0, 0.05, "×"));
    toggle(ui, &colors, t("settings.scroll-past-end"), "", &mut view.scroll_past_end);
    toggle(ui, &colors, t("command.sync-scroll"), "", &mut view.sync_scroll);

    let editing = &mut app.settings.editing;
    group(ui, t("settings.editing"));
    row(ui, &colors, t("settings.tab-width-chars"), "", |ui| number(ui, &mut editing.tab_width, 1..=32, 0.1, ""));
    toggle(ui, &colors, t("settings.insert-spaces"), "", &mut editing.insert_spaces);
    toggle(ui, &colors, t("settings.auto-indent"), "", &mut editing.auto_indent);
    toggle(ui, &colors, t("settings.drag-text"), "", &mut editing.drag_text);
    row(ui, &colors, t("settings.split-column"), t("settings.split-column-text"), |ui| {
        number(ui, &mut editing.split_column, 10..=10_000, 1.0, "");
    });
    row(ui, &colors, t("settings.date-format"), t("settings.date-format-text"), |ui| {
        ui.add(
            egui::TextEdit::singleline(&mut editing.date_format)
                .hint_text("%H:%M %x")
                .desired_width(200.0)
                .margin(vec2(8.0, 6.0)),
        );
    });
    row(ui, &colors, t("settings.web-search"), t("settings.web-search-text"), |ui| {
        ui.add(egui::TextEdit::singleline(&mut editing.web_search).desired_width(260.0).margin(vec2(8.0, 6.0)));
    });

    group(ui, t("settings.markdown"));
    toggle(ui, &colors, t("settings.formatting"), t("settings.formatting-text"), &mut editing.formatting);
    toggle(ui, &colors, t("settings.open-formatted"), "", &mut editing.open_formatted);
}

fn files(app: &mut App, ui: &mut Ui) {
    let colors = app.colors;
    let files = &mut app.settings.files;
    group(ui, t("settings.start"));
    row(ui, &colors, t("settings.start-mode"), t("settings.start-mode-text"), |ui| {
        choice(ui, "start", &mut files.start, StartMode::ALL, |c| t(c.key()).into());
    });
    row(ui, &colors, t("settings.open-in"), "", |ui| {
        choice(ui, "open-in", &mut files.open_in, OpenIn::ALL, |c| t(c.key()).into());
    });
    toggle(ui, &colors, t("settings.recent-files"), "", &mut files.recent_files);
    let mut clear = false;
    row(ui, &colors, t("settings.clear-history"), t("settings.clear-history-text"), |ui| {
        clear = button(ui, t("button.clear")).clicked();
    });

    group(ui, t("settings.formats"));
    row(ui, &colors, t("settings.new-encoding"), "", |ui| encoding(ui, "encoding", &mut files.encoding, None));
    row(ui, &colors, t("settings.new-line-ending"), "", |ui| {
        choice(ui, "line-ending", &mut files.line_ending, &LineEnding::CONVERTIBLE, |e| {
            super::status_bar::line_ending_name(e).into()
        });
    });
    row(ui, &colors, t("settings.legacy-encoding"), t("settings.legacy-encoding-text"), |ui| {
        encoding(ui, "legacy", &mut files.legacy_encoding, Some(t("settings.encoding-system")));
    });
    row(ui, &colors, t("settings.external-change"), t("settings.external-change-text"), |ui| {
        choice(ui, "external", &mut files.external_change, ExternalChange::ALL, |c| t(c.key()).into());
    });

    group(ui, t("settings.backup"));
    let mut browse = false;
    let backup = &mut app.settings.backup;
    row(ui, &colors, t("settings.backup-mode"), t("settings.backup-text"), |ui| {
        choice(ui, "backup", &mut backup.mode, BackupMode::ALL, |c| t(c.key()).into());
    });
    if backup.mode != BackupMode::Off {
        let place =
            backup.folder.as_ref().map_or_else(|| t("settings.backup-beside").to_owned(), |f| f.display().to_string());
        row(ui, &colors, t("settings.backup-folder"), &place, |ui| {
            browse = button(ui, t("button.browse")).clicked();
            if backup.folder.is_some() && button(ui, t("button.reset")).clicked() {
                backup.folder = None;
            }
        });
    }
    if backup.mode == BackupMode::Versioned {
        row(ui, &colors, t("settings.backup-keep"), "", |ui| number(ui, &mut backup.keep, 1..=1000, 0.2, ""));
    }
    if browse {
        app.pick(Picked::BackupFolder, rfd::FileDialog::new(), None);
    }
    if clear {
        app.clear_history();
    }
}

fn encoding(ui: &mut Ui, id: &str, value: &mut String, none: Option<&str>) {
    let current = TextEncoding::from_id(value).map_or_else(|| none.unwrap_or("UTF-8").to_owned(), TextEncoding::name);
    ComboBox::from_id_salt(id).width(200.0).selected_text(current).show_ui(ui, |ui| {
        if let Some(none) = none {
            ui.selectable_value(value, String::new(), none);
        }
        let unicode = if none.is_some() { &[][..] } else { &TextEncoding::UNICODE[..] };
        for encoding in unicode.iter().copied().chain(TextEncoding::legacy()) {
            ui.selectable_value(value, encoding.id(), encoding.name());
        }
    });
}

fn writing(app: &mut App, ui: &mut Ui) {
    let colors = app.colors;
    group(ui, t("settings.spelling"));
    let languages =
        app.spell_languages.get_or_insert_with(|| crate::spell::languages(&app.paths.dictionaries())).clone();
    let writing = &mut app.settings.writing;
    toggle(ui, &colors, t("settings.spell-check"), t("settings.spell-check-text"), &mut writing.spell_check);
    toggle(ui, &colors, t("settings.autocorrect"), t("settings.autocorrect-text"), &mut writing.autocorrect);
    let state = match &app.spell.language {
        Some(language) => tf("settings.dictionary-used", &[language]),
        None if app.spell.ready => t("notice.no-dictionary").into(),
        None => String::new(),
    };
    row(ui, &colors, t("settings.dictionary"), &state, |ui| {
        let shown =
            if writing.language == "auto" { t("settings.language-system") } else { &writing.language }.to_owned();
        ComboBox::from_id_salt("dictionary").width(200.0).selected_text(shown).show_ui(ui, |ui| {
            ui.selectable_value(&mut writing.language, "auto".into(), t("settings.language-system"));
            for language in &languages {
                ui.selectable_value(&mut writing.language, language.clone(), language);
            }
        });
    });
    row(ui, &colors, t("settings.spell-extensions"), t("settings.spell-extensions-text"), |ui| {
        let id = Id::unique("spell-extensions");
        let mut text = ui.ctx().data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| writing.extensions.join(", "));
        let response = ui.add(egui::TextEdit::singleline(&mut text).desired_width(240.0).margin(vec2(8.0, 6.0)));
        if response.changed() {
            writing.extensions = text
                .split([',', ';', ' '])
                .map(|e| e.trim().trim_start_matches(['.', '*']).to_lowercase())
                .filter(|e| !e.is_empty())
                .collect();
        }
        if response.has_focus() {
            ui.ctx().data_mut(|d| d.insert_temp(id, text));
        } else {
            ui.ctx().data_mut(|d| d.remove::<String>(id));
        }
    });
    row(ui, &colors, t("settings.dictionary-folder"), &app.paths.dictionaries().display().to_string(), |ui| {
        if button(ui, t("button.open")).clicked() {
            open_folder(app, app.paths.dictionaries());
        }
    });

    group(ui, t("menu.assistant"));
    let assistant = &mut app.settings.assistant;
    toggle(ui, &colors, t("assistant.enable"), t("assistant.explanation"), &mut assistant.enabled);
    row(ui, &colors, t("settings.assistant-command"), t("assistant.privacy"), |ui| {
        ui.add(egui::TextEdit::singleline(&mut assistant.command).desired_width(260.0).margin(vec2(8.0, 6.0)));
    });
}

fn open_folder(app: &mut App, folder: std::path::PathBuf) {
    // The file managers need something to point at.
    let result = std::fs::create_dir_all(&folder).and_then(|()| crate::platform::open_folder(&folder));
    if let Err(error) = result {
        app.notice_error(describe(&error));
    }
}

/// The command whose new keys are awaited.
fn capturing(ctx: &egui::Context) -> Option<Command> {
    ctx.data(|d| d.get_temp(Id::unique("capture-keys"))).flatten()
}

pub fn is_capturing(ctx: &egui::Context) -> bool {
    capturing(ctx).is_some()
}

fn shortcuts(app: &mut App, ui: &mut Ui) {
    let colors = app.colors;
    let ctx = ui.ctx().clone();
    let set = |command: Option<Command>| ctx.data_mut(|d| d.insert_temp(Id::unique("capture-keys"), command));
    if let Some(command) = capturing(&ctx) {
        let pressed = ui.input_mut(|i| {
            let found = i.events.iter().find_map(|e| match e {
                Event::Key { key, pressed: true, modifiers, .. } => Some(Keys::from_event(*key, *modifiers)),
                _ => None,
            });
            if found.is_some() {
                i.events.clear();
            }
            found
        });
        if let Some(keys) = pressed {
            set(None);
            // A bare letter would make typing impossible.
            let usable = keys.ctrl || keys.alt || is_function_key(keys.key);
            let cancelled = keys.key == Key::Escape && !keys.ctrl;
            if !usable && !cancelled {
                app.notice_error(t("notice.key-needs-modifier"));
            } else if !cancelled {
                if let Some(other) = app.keymap.command(keys).filter(|c| *c != command) {
                    app.settings.shortcuts.insert(other.id().into(), String::new());
                    app.notice(tf("notice.key-moved", &[&keys.label(), &other.label()]));
                }
                app.settings.shortcuts.insert(command.id().into(), keys.to_text());
            }
        }
    }
    row(ui, &colors, t("settings.shortcuts-reset"), t("settings.shortcuts-text"), |ui| {
        if button(ui, t("button.reset")).clicked() {
            app.settings.shortcuts.clear();
        }
    });
    let id = Id::unique("shortcut-filter");
    let mut filter: String = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    ui.add_space(4.0);
    super::widgets::field(ui, &mut filter, t("settings.shortcuts-filter"));
    ctx.data_mut(|d| d.insert_temp(id, filter.clone()));
    let filter = filter.to_lowercase();
    ui.add_space(4.0);
    ui.spacing_mut().item_spacing.y = 2.0;
    for command in Command::ALL {
        // The system decides about these.
        if matches!(command, Command::Cut | Command::Copy | Command::Paste) {
            continue;
        }
        let keys = app.keymap.keys(*command);
        let label = keys.map(Keys::label).unwrap_or_default();
        if !command.label().to_lowercase().contains(&filter) && !label.to_lowercase().contains(&filter) {
            continue;
        }
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            ui.add_space(6.0);
            ui.label(command.label());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let own = app.settings.shortcuts.contains_key(command.id());
                ui.add_enabled_ui(own, |ui| {
                    if flat_button(
                        ui,
                        Face::Icon(Icon::Reset),
                        vec2(30.0, 28.0),
                        t("button.reset"),
                        false,
                        colors.text,
                        colors.button_hover,
                    )
                    .clicked()
                    {
                        app.settings.shortcuts.remove(command.id());
                    }
                });
                ui.add_enabled_ui(keys.is_some(), |ui| {
                    if flat_button(
                        ui,
                        Face::Icon(Icon::Close),
                        vec2(30.0, 28.0),
                        t("button.remove"),
                        false,
                        colors.text,
                        colors.button_hover,
                    )
                    .clicked()
                    {
                        app.settings.shortcuts.insert(command.id().into(), String::new());
                    }
                });
                let waiting = capturing(&ctx) == Some(*command);
                let text = if waiting {
                    t("settings.press-keys")
                } else if label.is_empty() {
                    "–"
                } else {
                    &label
                };
                let response = ui.add(egui::Button::new(text).selected(waiting).min_size(vec2(170.0, 28.0)));
                if response.clicked() {
                    set(if waiting { None } else { Some(*command) });
                }
            });
        });
    }
}

fn is_function_key(key: Key) -> bool {
    let name = key.name();
    name.len() > 1 && name.starts_with('F') && name[1..].chars().all(|c| c.is_ascii_digit())
}

fn system(app: &mut App, ui: &mut Ui) {
    let colors = app.colors;
    let registered = crate::platform::is_registered();
    let state = if registered { t("settings.registered") } else { t("settings.not-registered") };
    let mut result = Ok(());
    row(ui, &colors, t("settings.open-with"), &format!("{} {state}", t("settings.open-with-text")), |ui| {
        if registered {
            if button(ui, t("button.remove")).clicked() {
                result = crate::platform::unregister();
            }
        } else if button(ui, t("button.add")).clicked() {
            result = crate::platform::register();
        }
    });
    row(ui, &colors, t("settings.default-app"), t("settings.default-app-text"), |ui| {
        if button(ui, t("button.choose")).clicked() {
            result = crate::platform::choose_default_app();
        }
    });
    if let Err(error) = result {
        app.notice_error(describe(&error));
    }
    group(ui, t("settings.data"));
    for (title, folder) in [
        (t("settings.config-folder"), app.paths.config.clone()),
        (t("settings.themes-folder"), app.paths.themes()),
        (t("settings.locales-folder"), app.paths.locales()),
        (t("settings.state-folder"), app.paths.state.clone()),
    ] {
        row(ui, &colors, title, &folder.display().to_string(), |ui| {
            if button(ui, t("button.open")).clicked() {
                open_folder(app, folder.clone());
            }
        });
    }
    row(ui, &colors, t("settings.reset-all"), t("settings.reset-all-text"), |ui| {
        let id = Id::unique("confirm-reset");
        let sure = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        let text = if sure { t("settings.reset-confirm") } else { t("button.reset") };
        if button(ui, text).clicked() {
            if sure {
                app.settings = Settings::default();
            }
            ui.ctx().data_mut(|d| d.insert_temp(id, !sure));
        }
    });
    row(ui, &colors, t("command.about"), &tf("about.version", &[&env!("CARGO_PKG_VERSION")]), |ui| {
        if button(ui, t("button.show")).clicked() {
            app.queue.push(Command::About);
        }
    });
}
