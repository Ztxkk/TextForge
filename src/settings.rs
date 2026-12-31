//! User settings, stored as `settings.toml`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::encoding::{LineEnding, TextEncoding};
use crate::print::PageSetup;

/// Declares an enum that is stored under kebab-case names and can be listed in the settings.
macro_rules! choices {
    ($($(#[$meta:meta])* $name:ident { $first:ident $(, $variant:ident)* $(,)? })*) => {$(
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $name { #[default] $first $(, $variant)* }

        impl $name {
            pub const ALL: &'static [Self] = &[Self::$first $(, Self::$variant)*];

            /// The key of the text that describes this choice.
            pub fn key(self) -> &'static str {
                match self {
                    Self::$first => concat!("choice.", stringify!($name), ".", stringify!($first)),
                    $(Self::$variant => concat!("choice.", stringify!($name), ".", stringify!($variant)),)*
                }
            }
        }
    )*};
}

choices! {
    TabPlacement { TitleBar, BelowMenu, Bottom }
    TabWidth { Fit, Equal }
    TabClose { Always, ActiveOnly, Never }
    CursorStyle { Bar, Block, Underline }
    StartMode { Continue, New }
    OpenIn { Tab, Window }
    ExternalChange { Ask, Reload }
    BackupMode { Off, Simple, Versioned }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// A language id such as `de`, or `auto` for the language of the system.
    pub language: String,
    pub appearance: Appearance,
    pub font: FontSettings,
    pub view: ViewSettings,
    pub editing: Editing,
    pub files: Files,
    pub backup: BackupSettings,
    pub writing: Writing,
    pub assistant: Assistant,
    pub page: PageSetup,
    /// Command id to key combination. An empty text removes the default.
    pub shortcuts: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            appearance: Default::default(),
            font: Default::default(),
            view: Default::default(),
            editing: Default::default(),
            files: Default::default(),
            backup: Default::default(),
            writing: Default::default(),
            assistant: Default::default(),
            page: Default::default(),
            shortcuts: Default::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// A theme id, or `system` to follow the light or dark mode of the system.
    pub theme: String,
    pub light_theme: String,
    pub dark_theme: String,
    pub scale: f32,
    pub menu_bar: bool,
    pub toolbar: bool,
    pub formatting_toolbar: bool,
    pub status_bar: bool,
    pub status: StatusItems,
    pub tab_placement: TabPlacement,
    pub tab_width: TabWidth,
    pub tab_close: TabClose,
    pub system_title_bar: bool,
    pub always_on_top: bool,
    pub remember_window: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            light_theme: "default-light".into(),
            dark_theme: "default-dark".into(),
            scale: 1.0,
            menu_bar: true,
            toolbar: false,
            formatting_toolbar: true,
            status_bar: true,
            status: Default::default(),
            tab_placement: Default::default(),
            tab_width: Default::default(),
            tab_close: Default::default(),
            system_title_bar: false,
            always_on_top: false,
            remember_window: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatusItems {
    pub position: bool,
    pub characters: bool,
    pub words: bool,
    pub state: bool,
    pub view: bool,
    pub zoom: bool,
    pub line_ending: bool,
    pub encoding: bool,
}

impl Default for StatusItems {
    fn default() -> Self {
        Self {
            position: true,
            characters: true,
            words: true,
            state: true,
            view: true,
            zoom: true,
            line_ending: true,
            encoding: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FontSettings {
    /// Empty for the default monospace font of the system.
    pub family: String,
    /// In points, like in other text editors.
    pub size: f32,
    pub weight: u16,
    pub line_spacing: f32,
    /// A theme may bring its own font.
    pub use_theme_font: bool,
}

impl Default for FontSettings {
    fn default() -> Self {
        Self { family: String::new(), size: 11.0, weight: 400, line_spacing: 1.0, use_theme_font: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewSettings {
    pub word_wrap: bool,
    pub line_numbers: bool,
    pub current_line: bool,
    pub indent_guides: bool,
    pub whitespace: bool,
    pub control_characters: bool,
    pub padding: f32,
    pub cursor: CursorStyle,
    pub cursor_blink: bool,
    pub scroll_speed: f32,
    pub scroll_past_end: bool,
    pub sync_scroll: bool,
    /// In percent.
    pub zoom: u32,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            word_wrap: true,
            line_numbers: false,
            current_line: false,
            indent_guides: false,
            whitespace: false,
            control_characters: false,
            padding: 12.0,
            cursor: Default::default(),
            cursor_blink: true,
            scroll_speed: 1.0,
            scroll_past_end: false,
            sync_scroll: false,
            zoom: 100,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Editing {
    pub tab_width: usize,
    pub insert_spaces: bool,
    pub auto_indent: bool,
    pub drag_text: bool,
    pub split_column: usize,
    /// A `strftime` pattern. Empty for the format of the system language.
    pub date_format: String,
    /// `{}` stands for the selected text.
    pub web_search: String,
    /// Markdown formatting is available.
    pub formatting: bool,
    /// Markdown files open in the formatted view.
    pub open_formatted: bool,
}

impl Default for Editing {
    fn default() -> Self {
        Self {
            tab_width: 4,
            insert_spaces: false,
            auto_indent: false,
            drag_text: true,
            split_column: 80,
            date_format: String::new(),
            web_search: "https://www.bing.com/search?q={}".into(),
            formatting: true,
            open_formatted: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Files {
    pub start: StartMode,
    pub open_in: OpenIn,
    pub external_change: ExternalChange,
    pub recent_files: bool,
    /// For new documents.
    pub encoding: String,
    pub line_ending: LineEnding,
    /// For files whose encoding cannot be recognized. Empty for the code page of the system.
    pub legacy_encoding: String,
}

impl Default for Files {
    fn default() -> Self {
        Self {
            start: Default::default(),
            open_in: Default::default(),
            external_change: Default::default(),
            recent_files: true,
            encoding: TextEncoding::UTF8.id(),
            line_ending: Default::default(),
            legacy_encoding: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupSettings {
    pub mode: BackupMode,
    /// The folder of the file if not set.
    pub folder: Option<PathBuf>,
    pub keep: usize,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self { mode: BackupMode::Off, folder: None, keep: 10 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Writing {
    pub spell_check: bool,
    pub autocorrect: bool,
    /// A language tag such as `de-DE`, or `auto`.
    pub language: String,
    /// Files with other extensions are not checked.
    pub extensions: Vec<String>,
}

impl Default for Writing {
    fn default() -> Self {
        Self {
            spell_check: true,
            autocorrect: false,
            language: "auto".into(),
            extensions: ["txt", "md", "markdown", "rst", "adoc", "tex"].map(String::from).to_vec(),
        }
    }
}

/// An external program that writes, rewrites and summarizes text. Nothing runs unless it is enabled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Assistant {
    pub enabled: bool,
    /// The program and its arguments. It gets the request on standard input and answers on standard output.
    pub command: String,
}

impl Default for Assistant {
    fn default() -> Self {
        Self { enabled: false, command: "ollama run llama3.2".into() }
    }
}

impl Settings {
    /// Reads the settings. A broken file is kept under another name and reported.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => return (Self::default(), Some(e.to_string())),
        };
        match toml::from_str::<Self>(&text) {
            Ok(settings) => (settings.sanitized(), None),
            Err(e) => {
                _ = fs::copy(path, path.with_extension("toml.invalid"));
                (Self::default(), Some(e.message().to_owned()))
            }
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        crate::file_io::write_atomic(path, text.as_bytes())
    }

    /// Values from a file that was edited by hand must not make the editor unusable.
    fn sanitized(mut self) -> Self {
        let clamp = |v: f32, min: f32, max: f32| if v.is_finite() { v.clamp(min, max) } else { min };
        self.appearance.scale = clamp(self.appearance.scale, 0.5, 3.0);
        self.font.size = clamp(self.font.size, 4.0, 200.0);
        self.font.line_spacing = clamp(self.font.line_spacing, 0.8, 4.0);
        self.view.padding = clamp(self.view.padding, 0.0, 200.0);
        self.view.scroll_speed = clamp(self.view.scroll_speed, 0.1, 10.0);
        self.view.zoom = self.view.zoom.clamp(10, 500);
        self.page.margins = self.page.margins.map(|m| clamp(m, 0.0, 90.0));
        self.editing.tab_width = self.editing.tab_width.clamp(1, 32);
        self.editing.split_column = self.editing.split_column.clamp(10, 10_000);
        if self.files.line_ending == LineEnding::Mixed {
            self.files.line_ending = LineEnding::default();
        }
        self
    }

    pub fn new_encoding(&self) -> TextEncoding {
        TextEncoding::from_id(&self.files.encoding).unwrap_or_default()
    }

    pub fn legacy_encoding(&self) -> Option<TextEncoding> {
        TextEncoding::from_id(&self.files.legacy_encoding).or_else(crate::platform::system_encoding)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/settings.toml");
        let mut settings = Settings::default();
        assert_eq!(Settings::load(&path), (settings.clone(), None));
        settings.language = "de".into();
        settings.appearance.tab_placement = TabPlacement::Bottom;
        settings.backup.folder = Some("C:/b".into());
        settings.shortcuts.insert("save".into(), "Ctrl+Alt+S".into());
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), (settings, None));
    }

    #[test]
    fn unknown_and_missing_keys_are_fine_but_broken_files_are_reported_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "future = 1\n[view]\nzoom = 9000\n[font]\nsize = nan").unwrap();
        let (settings, error) = Settings::load(&path);
        assert_eq!((settings.view.zoom, settings.font.size, error), (500, 4.0, None));
        fs::write(&path, "language = ").unwrap();
        let (settings, error) = Settings::load(&path);
        assert_eq!(settings, Settings::default());
        assert!(error.is_some() && dir.path().join("settings.toml.invalid").exists());
    }
}
