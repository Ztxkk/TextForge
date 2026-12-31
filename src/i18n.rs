//! The texts of the user interface. They live in `locales/*.toml`, users can add their own files.

use std::collections::HashMap;
use std::path::Path;
use std::sync::RwLock;

/// Language id, name in the language itself, content.
const BUILT_IN: &[(&str, &str, &str)] = &[
    ("en", "English", include_str!("../locales/en.toml")),
    ("de", "Deutsch", include_str!("../locales/de.toml")),
    ("es", "Español", include_str!("../locales/es.toml")),
    ("fr", "Français", include_str!("../locales/fr.toml")),
    ("it", "Italiano", include_str!("../locales/it.toml")),
    ("nl", "Nederlands", include_str!("../locales/nl.toml")),
    ("pl", "Polski", include_str!("../locales/pl.toml")),
    ("pt-BR", "Português (Brasil)", include_str!("../locales/pt-BR.toml")),
];

type Texts = HashMap<String, &'static str>;

static CURRENT: RwLock<Option<(&'static Texts, &'static Texts)>> = RwLock::new(None);

pub struct Language {
    pub id: String,
    pub name: String,
}

/// Turns nested tables into keys such as `menu.file`.
fn flatten(text: &str) -> Result<Texts, String> {
    fn walk(prefix: &str, table: toml::Table, out: &mut Texts) {
        for (key, value) in table {
            let key = if prefix.is_empty() { key } else { format!("{prefix}.{key}") };
            match value {
                // A language stays loaded until the program ends, and it changes rarely.
                toml::Value::String(text) => _ = out.insert(key, text.leak()),
                toml::Value::Table(table) => walk(&key, table, out),
                _ => {}
            }
        }
    }
    let mut out = Texts::new();
    walk("", text.parse::<toml::Table>().map_err(|e| e.message().to_owned())?, &mut out);
    Ok(out)
}

fn user_files(folder: &Path) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .filter_map(|p| Some((p.file_stem()?.to_str()?.to_owned(), std::fs::read_to_string(&p).ok()?)))
        .collect()
}

pub fn languages(folder: &Path) -> Vec<Language> {
    let mut list: Vec<Language> =
        BUILT_IN.iter().map(|(id, name, _)| Language { id: (*id).into(), name: (*name).into() }).collect();
    for (id, text) in user_files(folder) {
        let name = flatten(&text).ok().and_then(|t| t.get("language").map(|n| (*n).to_owned()));
        match list.iter_mut().find(|l| l.id == id) {
            Some(_) => {}
            None => list.push(Language { name: name.unwrap_or_else(|| id.clone()), id }),
        }
    }
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

/// The best language for a system locale such as `de_AT.UTF-8`, among those that exist.
fn resolve(locale: &str, available: &[String]) -> String {
    let tag = locale.split(['.', '@']).next().unwrap_or_default().replace('_', "-").to_lowercase();
    let base = tag.split('-').next().unwrap_or_default();
    let find = |wanted: &str| available.iter().find(|id| id.to_lowercase() == wanted).cloned();
    find(&tag)
        .or_else(|| find(base))
        .or_else(|| available.iter().find(|id| id.to_lowercase().starts_with(&format!("{base}-"))).cloned())
        .unwrap_or_else(|| "en".into())
}

pub fn system_locale() -> String {
    sys_locale::get_locale().unwrap_or_else(|| "en-US".into())
}

/// Switches the language. `auto` follows the system.
pub fn set_language(id: &str, folder: &Path) {
    let user = user_files(folder);
    let available: Vec<String> =
        BUILT_IN.iter().map(|(id, ..)| (*id).to_owned()).chain(user.iter().map(|(id, _)| id.clone())).collect();
    let id = if id == "auto" { resolve(&system_locale(), &available) } else { id.to_owned() };
    let built_in = |id: &str| BUILT_IN.iter().find(|(i, ..)| *i == id).and_then(|(.., text)| flatten(text).ok());
    let english = built_in("en").unwrap_or_default();
    let mut texts = built_in(&id).unwrap_or_default();
    // A user file can also change single texts of a built-in language.
    if let Some((_, text)) = user.iter().find(|(i, _)| *i == id) {
        match flatten(text) {
            Ok(own) => texts.extend(own),
            Err(error) => log::warn!("language file {id}.toml: {error}"),
        }
    }
    let leak = |texts: Texts| -> &'static Texts { Box::leak(Box::new(texts)) };
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some((leak(texts), leak(english)));
}

/// The text for a key. Missing texts appear in English.
pub fn t(key: &str) -> &'static str {
    let current = *CURRENT.read().unwrap_or_else(|e| e.into_inner());
    let Some((texts, english)) = current else {
        set_language("en", Path::new(""));
        return t(key);
    };
    texts.get(key).or_else(|| english.get(key)).copied().unwrap_or_else(|| {
        debug_assert!(false, "missing text: {key}");
        key.to_owned().leak()
    })
}

/// Like `t`, with `{0}`, `{1}` and so on replaced.
pub fn tf(key: &str, values: &[&dyn std::fmt::Display]) -> String {
    let mut text = t(key).to_owned();
    for (i, value) in values.iter().enumerate() {
        text = text.replace(&format!("{{{i}}}"), &value.to_string());
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_language_has_the_same_texts_and_placeholders() {
        let english = flatten(BUILT_IN[0].2).unwrap();
        let placeholders = |text: &str| (0..4).filter(|i| text.contains(&format!("{{{i}}}"))).collect::<Vec<_>>();
        for (id, _, text) in BUILT_IN {
            let texts = flatten(text).unwrap();
            let keys = |t: &Texts| t.keys().cloned().collect::<BTreeSet<_>>();
            assert_eq!(keys(&texts).symmetric_difference(&keys(&english)).collect::<Vec<_>>(), [""; 0], "{id}");
            for (key, text) in &texts {
                assert_eq!(placeholders(text), placeholders(english[key]), "{id}: {key}");
                assert!(!text.trim().is_empty(), "{id}: {key}");
            }
        }
    }

    /// Every key in the source code exists, and every text is used.
    #[test]
    fn keys_in_the_code_match_the_texts() {
        fn sources(folder: &Path, out: &mut String) {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                if entry.path().is_dir() {
                    sources(&entry.path(), out);
                } else {
                    *out += &std::fs::read_to_string(entry.path()).unwrap();
                }
            }
        }
        let mut code = String::new();
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut code);
        let english = flatten(BUILT_IN[0].2).unwrap();
        let keys = regex::Regex::new(r#"\btf?\(\s*"([a-z0-9_.-]+)""#).unwrap();
        for capture in keys.captures_iter(&code) {
            assert!(english.contains_key(&capture[1]), "no text for {}", &capture[1]);
        }
        for key in english.keys() {
            // Commands, choices and colors build their keys from ids.
            let built = ["command.", "choice.", "color.", "language"].iter().any(|p| key.starts_with(p));
            assert!(built || code.contains(&format!("\"{key}\"")), "unused text {key}");
        }
    }

    #[test]
    fn the_system_language_is_matched() {
        let available = ["en", "de", "pt-BR"].map(String::from);
        for (locale, expected) in
            [("de_AT.UTF-8", "de"), ("de-DE", "de"), ("pt-PT", "pt-BR"), ("C", "en"), ("xx", "en"), ("en_US", "en")]
        {
            assert_eq!(resolve(locale, &available), expected, "{locale}");
        }
    }
}
