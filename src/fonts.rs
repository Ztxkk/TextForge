//! Finds fonts of the system and hands them to egui.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::epaint::text::{FontTweak, VariationCoords};
use egui::{FontData, FontDefinitions, FontFamily};
use fontdb::{Database, Family, Query, Source, Stretch, Style, Weight};

use crate::editor::layout::EDITOR_FONTS;

/// The family for headings and buttons with emphasis.
pub const UI_BOLD: &str = "ui-bold";

#[cfg(windows)]
const EDITOR_DEFAULTS: &[&str] = &["Consolas", "Cascadia Mono", "Lucida Console", "Courier New"];
#[cfg(not(windows))]
const EDITOR_DEFAULTS: &[&str] =
    &["Adwaita Mono", "Ubuntu Sans Mono", "Ubuntu Mono", "Noto Sans Mono", "DejaVu Sans Mono", "Liberation Mono"];
#[cfg(windows)]
const UI_DEFAULTS: &[&str] = &["Segoe UI", "Tahoma", "Arial"];
#[cfg(not(windows))]
const UI_DEFAULTS: &[&str] = &[
    "Adwaita Sans",
    "Cantarell",
    "Ubuntu Sans",
    "Ubuntu",
    "Noto Sans",
    "Inter",
    "Open Sans",
    "DejaVu Sans",
    "Liberation Sans",
];

type Face = (PathBuf, u32);

/// Reading all fonts of a system takes a while. The files that were used last time are remembered instead.
pub struct Fonts {
    database: Option<Database>,
    cache_file: PathBuf,
    cache: BTreeMap<String, Option<Face>>,
}

impl Fonts {
    pub fn new(state: &Path) -> Self {
        let cache_file = state.join("fonts.json");
        let mut cache: BTreeMap<String, Option<Face>> =
            fs::read(&cache_file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        // A font that is gone, or that was missing before, has to be searched again.
        cache.retain(|_, face| face.as_ref().is_some_and(|(path, _)| path.exists()));
        Self { database: None, cache_file, cache }
    }

    fn database(&mut self) -> &Database {
        self.database.get_or_insert_with(|| {
            let mut database = Database::new();
            database.load_system_fonts();
            database
        })
    }

    /// All font families, without variants that only differ in name.
    pub fn families(&mut self) -> Vec<String> {
        let mut names: Vec<String> = self
            .database()
            .faces()
            .filter_map(|f| Some(f.families.first()?.0.clone()))
            .filter(|n| !n.starts_with(['@', '.']))
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
        names
    }

    fn face(&mut self, family: &str, weight: u16, italic: bool) -> Option<Face> {
        let key = format!("{family}|{weight}|{italic}");
        if let Some(face) = self.cache.get(&key) {
            return face.clone();
        }
        let query = Query {
            families: &[Family::Name(family)],
            weight: Weight(weight),
            stretch: Stretch::Normal,
            style: if italic { Style::Italic } else { Style::Normal },
        };
        let database = self.database();
        let face = database.query(&query).and_then(|id| match database.face_source(id)? {
            (Source::File(path) | Source::SharedFile(path, _), index) => Some((path, index)),
            (Source::Binary(_), _) => None,
        });
        self.cache.insert(key, face.clone());
        face
    }

    fn data(&mut self, families: &[&str], weight: u16, italic: bool) -> Option<FontData> {
        families.iter().find_map(|family| {
            let (path, index) = self.face(family, weight, italic)?;
            let mut data = FontData::from_owned(fs::read(path).ok()?);
            data.index = index;
            let axes = data.variation_axes();
            let mut coords = VariationCoords::default();
            if axes.iter().any(|axis| axis.tag == "wght") {
                coords.push(b"wght", weight as f32);
            }
            // Tab stops are calculated by the editor, which expects tabs of one space.
            Some(data.tweak(FontTweak { coords, tab_size: 1.0, ..Default::default() }))
        })
    }

    /// Fonts for the interface and the editor. An unknown family falls back to a default font.
    pub fn definitions(&mut self, family: &str, weight: u16) -> FontDefinitions {
        let mut fonts = FontDefinitions::default();
        let known = self.cache.clone();
        let editor: Vec<&str> =
            std::iter::once(family).filter(|f| !f.is_empty()).chain(EDITOR_DEFAULTS.iter().copied()).collect();
        let bold = weight.saturating_add(300).clamp(600, 900);

        let mut add = |name: &str, data: Option<FontData>, fallback: &str| -> Vec<String> {
            let mut data = data.or_else(|| fonts.font_data.get(fallback).map(|d| (**d).clone()));
            if let Some(data) = data.take() {
                fonts
                    .font_data
                    .insert(name.to_owned(), Arc::new(data.clone().tweak(FontTweak { tab_size: 1.0, ..data.tweak })));
            }
            vec![name.to_owned()]
        };
        let ui = add("ui", self.data(UI_DEFAULTS, 400, false), "Ubuntu-Light");
        let ui_bold = add(UI_BOLD, self.data(UI_DEFAULTS, 600, false), "ui");
        let mut editors = Vec::new();
        for (i, name) in EDITOR_FONTS.iter().enumerate() {
            let data = self.data(&editor, if i % 2 == 1 { bold } else { weight }, i >= 2);
            editors.push(add(name, data, if i == 0 { "Hack" } else { EDITOR_FONTS[0] }));
        }

        let fallback = ["Ubuntu-Light", "egui-icons"].map(String::from);
        let chain = |first: Vec<String>| first.into_iter().chain(fallback.clone()).collect::<Vec<_>>();
        fonts.families.insert(FontFamily::Proportional, chain(ui));
        fonts.families.insert(FontFamily::Name(UI_BOLD.into()), chain(ui_bold));
        fonts.families.insert(FontFamily::Monospace, chain(editors[0].clone()));
        for (name, list) in EDITOR_FONTS.iter().zip(editors) {
            fonts.families.insert(FontFamily::Name((*name).into()), chain(list));
        }
        if self.cache != known {
            let json = serde_json::to_vec(&self.cache).unwrap_or_default();
            _ = crate::file_io::write_atomic(&self.cache_file, &json);
        }
        fonts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_family_has_a_font_even_if_the_wanted_one_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..2 {
            // The second time the cache is used.
            let definitions = Fonts::new(dir.path()).definitions("No Such Font", 400);
            for (family, names) in &definitions.families {
                assert!(!names.is_empty() && names.iter().all(|n| definitions.font_data.contains_key(n)), "{family}");
            }
        }
    }
}
