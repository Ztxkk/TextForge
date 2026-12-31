//! Color themes. Every theme is a TOML file, the built-in ones come from the `themes` folder of the repository.

use std::path::{Path, PathBuf};
use std::{fs, io};

use egui::Color32;
use serde::{Deserialize, Serialize};

const BUILT_IN: &[(&str, &str)] = &[
    ("default-light", include_str!("../themes/default-light.toml")),
    ("default-dark", include_str!("../themes/default-dark.toml")),
    ("paper", include_str!("../themes/paper.toml")),
    ("frost", include_str!("../themes/frost.toml")),
    ("midnight", include_str!("../themes/midnight.toml")),
    ("ember", include_str!("../themes/ember.toml")),
    ("forest", include_str!("../themes/forest.toml")),
    ("slate", include_str!("../themes/slate.toml")),
    ("stone", include_str!("../themes/stone.toml")),
    ("contrast-dark", include_str!("../themes/contrast-dark.toml")),
    ("contrast-light", include_str!("../themes/contrast-light.toml")),
];

macro_rules! colors {
    ($($group:ident { $($name:ident),* $(,)? })*) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Colors { $($(pub $name: Color32,)*)* }

        impl Colors {
            /// Names of all colors, grouped as in the theme editor.
            pub const GROUPS: &'static [(&'static str, &'static [&'static str])] =
                &[$((stringify!($group), &[$(stringify!($name)),*])),*];

            pub fn get_mut(&mut self, name: &str) -> Option<&mut Color32> {
                match name { $($(stringify!($name) => Some(&mut self.$name),)*)* _ => None }
            }
        }

        impl Default for Colors {
            fn default() -> Self { Self { $($($name: Color32::PLACEHOLDER,)*)* } }
        }
    };
}

colors! {
    window { window, text, text_muted, accent, accent_text, border, focus, warning, error }
    tabs { title_bar, tab_active, tab_active_text, tab_inactive, tab_inactive_text, tab_hover }
    menus { menu_bar, toolbar, menu, dialog, status_bar, status_text }
    controls { button, button_hover, button_active, button_text, input, scrollbar, scrollbar_hover }
    editor {
        editor, editor_text, selection, cursor, current_line, line_number, line_number_active, guide, whitespace,
        search_match, search_current, spelling,
    }
    markdown { heading, link, code, code_background, quote }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    #[default]
    Light,
    Dark,
    Neutral,
    HighContrast,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Light, Self::Dark, Self::Neutral, Self::HighContrast];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub corner_radius: u8,
    /// A colored line on the active tab.
    pub tab_line: bool,
    /// Lines between the areas of the window.
    pub separators: bool,
    /// Below 1.0 the desktop shines through where the system supports it.
    pub opacity: f32,
    /// Above 1.0 texts and borders stand out more from the background.
    pub contrast: f32,
}

impl Default for Style {
    fn default() -> Self {
        Self { corner_radius: 6, tab_line: false, separators: false, opacity: 1.0, contrast: 1.0 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ThemeFont {
    pub family: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub author: String,
    pub kind: Kind,
    pub colors: Colors,
    pub style: Style,
    pub font: Option<ThemeFont>,
    pub built_in: bool,
}

/// The file format.
#[derive(Serialize, Deserialize)]
struct ThemeFile {
    name: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    kind: Kind,
    #[serde(default)]
    style: Style,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    font: Option<ThemeFont>,
    colors: toml::Table,
}

#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    #[error("{0}")]
    Format(String),
    #[error("colors.{name}: `{value}` is not a color such as #1e90ff")]
    Color { name: String, value: String },
    #[error("colors.{0} does not exist")]
    UnknownColor(String),
    #[error(transparent)]
    Io(#[from] io::Error),
}

pub fn to_hex(color: Color32) -> String {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    if a == 255 { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("#{r:02x}{g:02x}{b:02x}{a:02x}") }
}

pub fn from_hex(text: &str) -> Option<Color32> {
    let hex = text.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    match hex.len() {
        6 => Some(Color32::from_rgb(byte(0)?, byte(2)?, byte(4)?)),
        8 => Some(Color32::from_rgba_unmultiplied(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
        _ => None,
    }
}

/// Between 0 for black and 1 for white.
pub fn luminance(color: Color32) -> f32 {
    let linear = egui::Rgba::from(color);
    0.2126 * linear.r() + 0.7152 * linear.g() + 0.0722 * linear.b()
}

/// The contrast ratio of the WCAG, from 1 to 21.
pub fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

impl Theme {
    /// Reads a theme. Missing colors come from the default light or dark theme.
    pub fn parse(id: &str, text: &str) -> Result<Self, ThemeError> {
        let file: ThemeFile = toml::from_str(text).map_err(|e| ThemeError::Format(e.to_string()))?;
        let mut given = Vec::new();
        for (name, value) in &file.colors {
            let color = value.as_str().and_then(from_hex);
            let color = color.ok_or_else(|| ThemeError::Color {
                name: name.clone(),
                value: value.to_string().trim_matches('"').into(),
            })?;
            given.push((name, color));
        }
        let dark = given
            .iter()
            .find(|(name, _)| *name == "editor")
            .or_else(|| given.iter().find(|(name, _)| *name == "window"))
            .map_or(file.kind == Kind::Dark, |(_, c)| luminance(*c) < 0.2);
        let base = if dark { "default-dark" } else { "default-light" };
        let mut colors = if id == base { Colors::default() } else { built_in(base).colors };
        for (name, color) in given {
            *colors.get_mut(name).ok_or_else(|| ThemeError::UnknownColor(name.clone()))? = color;
        }
        let mut style = file.style;
        style.opacity = if style.opacity.is_finite() { style.opacity.clamp(0.3, 1.0) } else { 1.0 };
        style.contrast = if style.contrast.is_finite() { style.contrast.clamp(0.5, 1.5) } else { 1.0 };
        style.corner_radius = style.corner_radius.min(20);
        Ok(Self {
            id: id.into(),
            name: file.name,
            author: file.author,
            kind: file.kind,
            colors,
            style,
            font: file.font.filter(|f| !f.family.is_empty()),
            built_in: false,
        })
    }

    pub fn to_toml(&self) -> String {
        let mut own = self.colors;
        let mut colors = toml::Table::new();
        for name in Colors::GROUPS.iter().flat_map(|(_, names)| *names) {
            if let Some(color) = own.get_mut(name) {
                colors.insert((*name).into(), to_hex(*color).into());
            }
        }
        let file = ThemeFile {
            name: self.name.clone(),
            author: self.author.clone(),
            kind: self.kind,
            style: self.style.clone(),
            font: self.font.clone(),
            colors,
        };
        toml::to_string_pretty(&file).unwrap_or_default()
    }

    pub fn is_dark(&self) -> bool {
        luminance(self.colors.editor) < 0.2
    }

    /// The colors with the contrast setting of the theme applied.
    pub fn effective_colors(&self) -> Colors {
        let mut colors = self.colors;
        let amount = self.style.contrast - 1.0;
        if amount.abs() < 0.01 {
            return colors;
        }
        let extreme = if self.is_dark() { Color32::WHITE } else { Color32::BLACK };
        for (foreground, background) in [
            ("text", "window"),
            ("text_muted", "window"),
            ("border", "window"),
            ("tab_active_text", "tab_active"),
            ("tab_inactive_text", "title_bar"),
            ("status_text", "status_bar"),
            ("button_text", "button"),
            ("editor_text", "editor"),
            ("line_number", "editor"),
            ("whitespace", "editor"),
            ("guide", "editor"),
        ] {
            let background = colors.get_mut(background).map_or(Color32::BLACK, |c| *c);
            if let Some(color) = colors.get_mut(foreground) {
                let target = if amount > 0.0 { extreme } else { background };
                *color = color.lerp_to_gamma(target, amount.abs());
            }
        }
        colors
    }
}

fn built_in(id: &str) -> Theme {
    let (id, text) = BUILT_IN.iter().find(|(i, _)| *i == id).unwrap_or(&BUILT_IN[0]);
    // A test makes sure that every built-in theme can be read.
    let theme = Theme::parse(id, text).unwrap_or_else(|e| panic!("built-in theme {id}: {e}"));
    Theme { built_in: true, ..theme }
}

/// All themes that the user can choose from.
pub struct Themes {
    folder: PathBuf,
    pub list: Vec<Theme>,
    /// Files that could not be read, with the reason.
    pub broken: Vec<(PathBuf, String)>,
}

impl Themes {
    pub fn load(folder: &Path) -> Self {
        let mut themes = Self { folder: folder.to_owned(), list: Vec::new(), broken: Vec::new() };
        themes.reload();
        themes
    }

    pub fn reload(&mut self) {
        self.list = BUILT_IN.iter().map(|(id, _)| built_in(id)).collect();
        self.broken.clear();
        let mut files: Vec<PathBuf> =
            fs::read_dir(&self.folder).map(|entries| entries.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        files.retain(|p| p.extension().is_some_and(|e| e == "toml"));
        files.sort();
        for path in files {
            let id = format!("custom/{}", path.file_stem().unwrap_or_default().to_string_lossy());
            match fs::read_to_string(&path).map_err(ThemeError::from).and_then(|text| Theme::parse(&id, &text)) {
                Ok(theme) => self.list.push(theme),
                Err(error) => self.broken.push((path, error.to_string())),
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<&Theme> {
        self.list.iter().find(|t| t.id == id)
    }

    /// The theme with this id, or the default for light or dark.
    pub fn get_or_default(&self, id: &str, dark: bool) -> Theme {
        self.get(id).cloned().unwrap_or_else(|| built_in(if dark { "default-dark" } else { "default-light" }))
    }

    fn path(&self, id: &str) -> Option<PathBuf> {
        Some(self.folder.join(id.strip_prefix("custom/")?).with_extension("toml"))
    }

    /// Stores a theme under a new file name and returns its id.
    pub fn add(&mut self, theme: &Theme) -> Result<String, ThemeError> {
        let slug: String = theme
            .name
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let slug = if slug.is_empty() { "theme".into() } else { slug };
        let id = (1..)
            .map(|i| if i == 1 { format!("custom/{slug}") } else { format!("custom/{slug}-{i}") })
            .find(|id| self.path(id).is_some_and(|p| !p.exists()))
            .unwrap_or_default();
        self.save(&Theme { id: id.clone(), built_in: false, ..theme.clone() })?;
        Ok(id)
    }

    /// Writes a changed custom theme.
    pub fn save(&mut self, theme: &Theme) -> Result<(), ThemeError> {
        let path =
            self.path(&theme.id).ok_or_else(|| ThemeError::Format("built-in themes cannot be changed".into()))?;
        crate::file_io::write_atomic(&path, theme.to_toml().as_bytes())?;
        self.reload();
        Ok(())
    }

    pub fn delete(&mut self, id: &str) -> Result<(), ThemeError> {
        if let Some(path) = self.path(id) {
            fs::remove_file(path)?;
            self.reload();
        }
        Ok(())
    }

    /// Checks a file from elsewhere and copies it to the own themes.
    pub fn import(&mut self, path: &Path) -> Result<String, ThemeError> {
        if fs::metadata(path)?.len() > 1024 * 1024 {
            return Err(ThemeError::Format("the file is too large for a theme".into()));
        }
        let theme = Theme::parse("import", &fs::read_to_string(path)?)?;
        self.add(&theme)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_themes_are_complete_and_readable() {
        for (id, _) in BUILT_IN {
            let theme = built_in(id);
            let mut c = theme.colors;
            for name in Colors::GROUPS.iter().flat_map(|(_, names)| *names) {
                assert_ne!(*c.get_mut(name).unwrap(), Color32::PLACEHOLDER, "{id}: {name} is missing");
            }
            assert_eq!(theme.author, "ZTXk");
            let minimum = if theme.kind == Kind::HighContrast { 7.0 } else { 4.5 };
            for (name, foreground, background) in [
                ("text", c.text, c.window),
                ("editor_text", c.editor_text, c.editor),
                ("selected text", c.editor_text, c.selection),
                ("found text", c.editor_text, c.search_match),
                ("current found text", c.editor_text, c.search_current),
                ("menu", c.text, c.menu),
                ("dialog", c.text, c.dialog),
                ("button", c.button_text, c.button),
                ("button_hover", c.button_text, c.button_hover),
                ("accent", c.accent_text, c.accent),
                ("status", c.status_text, c.status_bar),
                ("active tab", c.tab_active_text, c.tab_active),
                ("inactive tab", c.tab_inactive_text, c.tab_inactive),
                ("muted", c.text_muted, c.window),
                ("link", c.link, c.editor),
                ("heading", c.heading, c.editor),
                ("code", c.code, c.code_background),
                ("quote", c.quote, c.editor),
                ("error", c.error, c.dialog),
            ] {
                let ratio = contrast_ratio(foreground, background);
                assert!(ratio >= minimum, "{id}: {name} has a contrast of only {ratio:.2}");
            }
            for (name, color) in [("cursor", c.cursor), ("focus", c.focus), ("line_number", c.line_number)] {
                assert!(contrast_ratio(color, c.editor) >= 3.0, "{id}: {name} is hard to see");
            }
        }
    }

    #[test]
    fn themes_can_be_added_changed_exported_imported_and_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let mut themes = Themes::load(&dir.path().join("themes"));
        let mut theme = built_in("midnight");
        theme.name = "Mein Thema!".into();
        theme.font = Some(ThemeFont { family: "Georgia".into(), size: Some(12.0) });
        let id = themes.add(&theme).unwrap();
        assert_eq!(id, "custom/mein-thema");
        assert_eq!(themes.add(&theme).unwrap(), "custom/mein-thema-2");
        theme.id = id.clone();
        theme.built_in = false;
        theme.colors.cursor = Color32::from_rgb(1, 2, 3);
        themes.save(&theme).unwrap();
        assert_eq!(themes.get(&id), Some(&theme));

        let exported = dir.path().join("export.toml");
        fs::write(&exported, theme.to_toml()).unwrap();
        themes.delete(&id).unwrap();
        assert!(themes.get(&id).is_none());
        let id = themes.import(&exported).unwrap();
        assert_eq!(themes.get(&id).unwrap().colors, theme.colors);
        assert!(themes.save(&built_in("midnight")).is_err());
    }

    #[test]
    fn missing_colors_come_from_the_matching_default() {
        let theme = Theme::parse("x", "name = 'x'\n[colors]\neditor = '#101010'").unwrap();
        assert_eq!(theme.colors.window, built_in("default-dark").colors.window);
        assert_eq!(theme.colors.editor, Color32::from_rgb(16, 16, 16));
    }

    #[test]
    fn invalid_themes_are_explained_and_do_not_hide_the_others() {
        let error = |text: &str| Theme::parse("x", text).unwrap_err().to_string();
        assert!(error("name = 'x'\n[colors]\neditor = 'red'").contains("colors.editor: `red`"));
        assert!(error("name = 'x'\n[colors]\ncurser = '#000000'").contains("curser"));
        assert!(error("[colors]").contains("name"));
        assert!(error("name = ").contains("TOML"));
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("bad.toml"), "name = 1").unwrap();
        fs::write(dir.path().join("good.toml"), "name = 'Good'\n[colors]").unwrap();
        let themes = Themes::load(dir.path());
        assert_eq!((themes.list.len(), themes.broken.len()), (BUILT_IN.len() + 1, 1));
    }

    #[test]
    fn colors_as_text() {
        for text in ["#1e90ff", "#1e90ff80"] {
            assert_eq!(to_hex(from_hex(text).unwrap()).len(), text.len());
        }
        assert_eq!(from_hex("#12345"), None);
        assert_eq!(from_hex("#ggggää"), None);
    }

    #[test]
    fn contrast_moves_text_away_from_the_background() {
        let mut theme = built_in("default-dark");
        let ratio = |t: &Theme| contrast_ratio(t.effective_colors().text_muted, t.colors.window);
        let normal = ratio(&theme);
        theme.style.contrast = 1.4;
        assert!(ratio(&theme) > normal);
        theme.style.contrast = 0.7;
        assert!(ratio(&theme) < normal);
    }
}
