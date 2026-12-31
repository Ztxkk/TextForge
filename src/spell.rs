//! Spell checking. Windows brings its own checker, elsewhere Hunspell dictionaries of the system are used.
//! Everything runs in a thread of its own, the window only sees finished results.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::{fs, thread};

use spellbook::Dictionary;

trait Backend {
    fn check(&self, word: &str) -> bool;
    fn suggest(&self, word: &str) -> Vec<String>;
    /// A replacement that is certain enough to be made without asking.
    fn correction(&self, word: &str) -> Option<String> {
        confident(word, &self.suggest(word))
    }
}

enum Request {
    Language(String),
    Check(Vec<String>),
    Suggest(String),
}

enum Reply {
    Language(Option<String>),
    Checked(Vec<(String, bool, Option<String>)>),
    Suggestions(String, Vec<String>),
}

pub struct SpellChecker {
    requests: Sender<Request>,
    replies: Receiver<Reply>,
    /// Finished words: whether they are right, and a certain correction.
    words: HashMap<String, (bool, Option<String>)>,
    queue: Vec<String>,
    waiting: HashSet<String>,
    own_words: HashSet<String>,
    own_file: PathBuf,
    suggestions: Option<(String, Vec<String>)>,
    /// The language in use. `None` means that there is no dictionary for the wanted one.
    pub language: Option<String>,
    pub ready: bool,
}

impl SpellChecker {
    /// `wake` is called from the thread when there are new results.
    pub fn new(dictionaries: PathBuf, own_file: PathBuf, wake: impl Fn() + Send + 'static) -> Self {
        let (requests, incoming) = channel();
        let (outgoing, replies) = channel();
        thread::spawn(move || {
            let mut backend: Option<Box<dyn Backend>> = None;
            for request in incoming {
                let reply = match request {
                    Request::Language(wanted) => {
                        let found = open(&wanted, &dictionaries);
                        let language = found.as_ref().map(|(language, _)| language.clone());
                        backend = found.map(|(_, backend)| backend);
                        Reply::Language(language)
                    }
                    Request::Check(words) => {
                        let Some(backend) = &backend else { continue };
                        let check = |word: String| {
                            let ok = backend.check(&word);
                            let correction = if ok { None } else { backend.correction(&word) };
                            (word, ok, correction)
                        };
                        Reply::Checked(words.into_iter().map(check).collect())
                    }
                    Request::Suggest(word) => {
                        let list = backend.as_ref().map(|b| b.suggest(&word)).unwrap_or_default();
                        Reply::Suggestions(word, list)
                    }
                };
                if outgoing.send(reply).is_err() {
                    break;
                }
                wake();
            }
        });
        let own_words = fs::read_to_string(&own_file)
            .map(|text| text.lines().map(str::to_owned).filter(|l| !l.is_empty()).collect())
            .unwrap_or_default();
        Self {
            requests,
            replies,
            words: HashMap::new(),
            queue: Vec::new(),
            waiting: HashSet::new(),
            own_words,
            own_file,
            suggestions: None,
            language: None,
            ready: false,
        }
    }

    /// `auto` stands for the language of the system.
    pub fn set_language(&mut self, language: &str) {
        let language = if language == "auto" { crate::i18n::system_locale() } else { language.to_owned() };
        self.words.clear();
        self.waiting.clear();
        self.queue.clear();
        self.ready = false;
        _ = self.requests.send(Request::Language(language));
    }

    /// Takes over finished results. Returns whether there were any.
    pub fn poll(&mut self) -> bool {
        let mut any = false;
        while let Ok(reply) = self.replies.try_recv() {
            any = true;
            match reply {
                Reply::Language(language) => {
                    self.language = language;
                    self.ready = true;
                    self.words.clear();
                    self.waiting.clear();
                }
                Reply::Checked(words) => {
                    for (word, ok, correction) in words {
                        self.waiting.remove(&word);
                        self.words.insert(word, (ok, correction));
                    }
                }
                Reply::Suggestions(word, list) => self.suggestions = Some((word, list)),
            }
        }
        any
    }

    fn lookup(&mut self, word: &str) -> Option<&(bool, Option<String>)> {
        self.language.as_ref()?;
        let word = word.replace('’', "'");
        if !self.words.contains_key(&word) && self.waiting.insert(word.clone()) {
            self.queue.push(word.clone());
        }
        self.words.get(&word)
    }

    pub fn is_misspelled(&mut self, word: &str) -> bool {
        if self.own_words.contains(word) || self.own_words.contains(&word.to_lowercase()) {
            return false;
        }
        self.lookup(word).is_some_and(|(ok, _)| !ok)
    }

    /// `None` as long as the word is not checked yet.
    pub fn correction(&mut self, word: &str) -> Option<Option<String>> {
        if self.own_words.contains(word) {
            return Some(None);
        }
        self.lookup(word).map(|(_, correction)| correction.clone())
    }

    /// Sends the words that were asked for since the last call.
    pub fn flush(&mut self) {
        if !self.queue.is_empty() {
            _ = self.requests.send(Request::Check(std::mem::take(&mut self.queue)));
        }
    }

    /// Suggestions for a word, once they are there.
    pub fn suggestions(&mut self, word: &str) -> Option<&[String]> {
        if self.suggestions.as_ref().is_none_or(|(w, _)| w != word) {
            self.suggestions = Some((word.to_owned(), Vec::new()));
            _ = self.requests.send(Request::Suggest(word.to_owned()));
            return None;
        }
        self.suggestions.as_ref().map(|(_, list)| list.as_slice())
    }

    pub fn add_word(&mut self, word: &str) -> std::io::Result<()> {
        self.own_words.insert(word.to_owned());
        let mut words: Vec<&str> = self.own_words.iter().map(String::as_str).collect();
        words.sort_unstable();
        crate::file_io::write_atomic(&self.own_file, (words.join("\n") + "\n").as_bytes())
    }

    /// Accepts a word until the program ends.
    pub fn ignore(&mut self, word: &str) {
        self.words.insert(word.replace('’', "'"), (true, None));
    }
}

/// Two swapped letters, or a difference in case only.
fn confident(word: &str, suggestions: &[String]) -> Option<String> {
    let first = suggestions.first()?;
    let (a, b): (Vec<char>, Vec<char>) = (word.chars().collect(), first.chars().collect());
    let swapped = a.len() == b.len() && a.len() > 2 && {
        let different: Vec<usize> = (0..a.len()).filter(|i| a[*i] != b[*i]).collect();
        matches!(different[..], [i, j] if j == i + 1 && a[i] == b[j] && a[j] == b[i])
    };
    let case_only = a.len() > 1 && word != first && word.to_lowercase() == first.to_lowercase();
    (swapped || case_only).then(|| first.clone())
}

fn open(wanted: &str, own_folder: &Path) -> Option<(String, Box<dyn Backend>)> {
    let own = [own_folder.to_owned()];
    // Dictionaries that the user added come before those of the system.
    if let Some(found) = hunspell(wanted, &own) {
        return Some(found);
    }
    #[cfg(windows)]
    return windows_checker::open(wanted);
    #[cfg(not(windows))]
    hunspell(wanted, &system_folders())
}

/// The languages that can be chosen in the settings.
pub fn languages(own_folder: &Path) -> Vec<String> {
    let mut list: Vec<String> = dictionaries(&[own_folder.to_owned()]).into_iter().map(|(id, _)| id).collect();
    #[cfg(windows)]
    list.extend(windows_checker::languages());
    #[cfg(not(windows))]
    list.extend(dictionaries(&system_folders()).into_iter().map(|(id, _)| id));
    list.sort();
    list.dedup();
    list
}

#[cfg(not(windows))]
fn system_folders() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    vec![
        home.join(".local/share/hunspell"),
        "/usr/local/share/hunspell".into(),
        "/usr/share/hunspell".into(),
        "/usr/share/myspell".into(),
        "/usr/share/myspell/dicts".into(),
    ]
}

/// Language tags such as `de-DE` with the path of the dictionary without extension.
fn dictionaries(folders: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for entry in folders.iter().filter_map(|f| fs::read_dir(f).ok()).flat_map(|entries| entries.flatten()) {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "aff") && path.with_extension("dic").exists() {
            let id = path.file_stem().unwrap_or_default().to_string_lossy().replace('_', "-");
            if !id.starts_with("hyph") && !found.iter().any(|(i, _)| *i == id) {
                found.push((id, path.with_extension("")));
            }
        }
    }
    found.sort();
    found
}

/// The entry that fits best: the same tag, or else the same language.
fn best_match<'a>(wanted: &str, available: impl Iterator<Item = &'a str> + Clone) -> Option<&'a str> {
    let wanted = wanted.replace('_', "-").to_lowercase();
    let base = wanted.split('-').next().unwrap_or_default();
    let same_language = |id: &&str| id.to_lowercase().split('-').next() == Some(base);
    // `de-DE` for `de`, `en-US` for `en`: the main variant comes first.
    let main = match base {
        "en" => "en-us".to_owned(),
        base => format!("{base}-{base}"),
    };
    available
        .clone()
        .find(|id| id.to_lowercase() == wanted)
        .or_else(|| available.clone().find(|id| id.to_lowercase() == main))
        .or_else(|| available.clone().find(same_language))
}

struct Hunspell(Dictionary);

fn hunspell(wanted: &str, folders: &[PathBuf]) -> Option<(String, Box<dyn Backend>)> {
    let available = dictionaries(folders);
    let id = best_match(wanted, available.iter().map(|(id, _)| id.as_str()))?;
    let path = &available.iter().find(|(i, _)| i == id)?.1;
    let (aff, dic) = (fs::read(path.with_extension("aff")).ok()?, fs::read(path.with_extension("dic")).ok()?);
    let encoding = dictionary_encoding(&aff);
    let text = |bytes: &[u8]| encoding.decode(bytes).0.into_owned();
    match Dictionary::new(&text(&aff), &text(&dic)) {
        Ok(dictionary) => Some((id.to_owned(), Box::new(Hunspell(dictionary)))),
        Err(error) => {
            log::warn!("dictionary {}: {error}", path.display());
            None
        }
    }
}

/// The line `SET ISO8859-1` names the encoding of both files.
fn dictionary_encoding(aff: &[u8]) -> &'static encoding_rs::Encoding {
    let name = aff
        .split(|b| *b == b'\n')
        .find_map(|line| line.strip_prefix(b"SET "))
        .map(|name| String::from_utf8_lossy(name).trim().to_uppercase())
        .unwrap_or_default();
    let label = name.replace("ISO8859", "ISO-8859").replace("MICROSOFT-CP", "WINDOWS-");
    encoding_rs::Encoding::for_label(label.as_bytes()).unwrap_or(encoding_rs::UTF_8)
}

impl Backend for Hunspell {
    fn check(&self, word: &str) -> bool {
        self.0.check(word)
    }

    fn suggest(&self, word: &str) -> Vec<String> {
        let mut list = Vec::new();
        self.0.suggest(word, &mut list);
        list.truncate(6);
        list
    }
}

#[cfg(windows)]
mod windows_checker {
    use windows::Win32::Globalization::{
        CORRECTIVE_ACTION_REPLACE, ISpellChecker, ISpellCheckerFactory, SpellCheckerFactory,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IEnumString,
    };
    use windows::core::{HSTRING, PWSTR};

    use super::{Backend, best_match, confident};

    fn factory() -> windows::core::Result<ISpellCheckerFactory> {
        unsafe {
            // Fails only if the thread already uses COM, which is just as good.
            _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER)
        }
    }

    fn take(text: PWSTR) -> String {
        let result = unsafe { text.to_string() }.unwrap_or_default();
        unsafe { CoTaskMemFree(Some(text.0.cast())) };
        result
    }

    fn collect(list: windows::core::Result<IEnumString>, max: usize) -> Vec<String> {
        let mut out = Vec::new();
        let Ok(list) = list else { return out };
        while out.len() < max {
            let (mut item, mut fetched) = ([PWSTR::null()], 0);
            _ = unsafe { list.Next(&mut item, Some(&mut fetched)) };
            if fetched == 0 || item[0].is_null() {
                break;
            }
            out.push(take(item[0]));
        }
        out
    }

    pub fn languages() -> Vec<String> {
        // The settings run in the thread of the window, which needs another kind of COM.
        std::thread::spawn(|| {
            factory().map(|f| collect(unsafe { f.SupportedLanguages() }, usize::MAX)).unwrap_or_default()
        })
        .join()
        .unwrap_or_default()
    }

    pub fn open(wanted: &str) -> Option<(String, Box<dyn Backend>)> {
        let factory = factory().ok()?;
        let available = collect(unsafe { factory.SupportedLanguages() }, usize::MAX);
        let id = best_match(wanted, available.iter().map(String::as_str))?;
        let checker = unsafe { factory.CreateSpellChecker(&HSTRING::from(id)) }.ok()?;
        Some((id.to_owned(), Box::new(System(checker))))
    }

    struct System(ISpellChecker);

    impl Backend for System {
        fn check(&self, word: &str) -> bool {
            unsafe {
                let Ok(errors) = self.0.Check(&HSTRING::from(word)) else { return true };
                let mut error = None;
                _ = errors.Next(&mut error);
                error.is_none()
            }
        }

        fn suggest(&self, word: &str) -> Vec<String> {
            collect(unsafe { self.0.Suggest(&HSTRING::from(word)) }, 6)
        }

        fn correction(&self, word: &str) -> Option<String> {
            let known = unsafe {
                let mut error = None;
                _ = self.0.ComprehensiveCheck(&HSTRING::from(word)).ok()?.Next(&mut error);
                error.and_then(|e| {
                    let replace = e.CorrectiveAction().ok()? == CORRECTIVE_ACTION_REPLACE;
                    replace.then(|| e.Replacement().ok().map(take)).flatten()
                })
            };
            known.or_else(|| confident(word, &self.suggest(word)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn small_dictionary(folder: &Path) {
        fs::write(folder.join("xx_XX.aff"), b"SET ISO8859-1\nTRY abcdefghijklmnopqrstuvwxyz\n").unwrap();
        fs::write(folder.join("xx_XX.dic"), b"3\nthe\nword\ngr\xfcn\n").unwrap();
    }

    fn wait(checker: &mut SpellChecker, done: impl Fn(&mut SpellChecker) -> bool) {
        let start = Instant::now();
        while !done(checker) {
            assert!(start.elapsed() < Duration::from_secs(20), "the spell checker does not answer");
            checker.flush();
            checker.poll();
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn dictionaries_in_the_own_folder_work_on_every_system() {
        let dir = tempfile::tempdir().unwrap();
        small_dictionary(dir.path());
        let own = dir.path().join("words.txt");
        let mut checker = SpellChecker::new(dir.path().to_owned(), own.clone(), || {});
        checker.set_language("xx");
        wait(&mut checker, |c| c.ready);
        assert_eq!(checker.language.as_deref(), Some("xx-XX"));
        assert!(!checker.is_misspelled("grün") && !checker.is_misspelled("teh"));
        wait(&mut checker, |c| c.is_misspelled("teh"));
        assert!(!checker.is_misspelled("grün"));
        assert_eq!(checker.correction("teh"), Some(Some("the".into())));
        wait(&mut checker, |c| c.suggestions("wrd").is_some_and(|s| s.contains(&"word".to_owned())));
        checker.add_word("teh").unwrap();
        assert!(!checker.is_misspelled("teh") && !checker.is_misspelled("Teh"));
        assert_eq!(fs::read_to_string(own).unwrap(), "teh\n");
        checker.ignore("wrd");
        assert!(!checker.is_misspelled("wrd"));
    }

    #[test]
    fn the_best_language_is_chosen() {
        let list = ["de-AT", "de-DE", "en-GB", "en-US", "fr"];
        for (wanted, expected) in [
            ("de_AT", Some("de-AT")),
            ("de", Some("de-DE")),
            ("en-AU", Some("en-US")),
            ("fr-FR", Some("fr")),
            ("xx", None),
        ] {
            assert_eq!(best_match(wanted, list.iter().copied()), expected);
        }
    }

    #[test]
    fn only_certain_corrections_are_automatic() {
        let list = |s: &str| vec![s.to_owned()];
        assert_eq!(confident("teh", &list("the")), Some("the".into()));
        assert_eq!(confident("english", &list("English")), Some("English".into()));
        assert_eq!(confident("wrd", &list("word")), None);
        assert_eq!(confident("cat", &list("car")), None);
    }

    #[cfg(windows)]
    #[test]
    fn the_checker_of_windows_is_available() {
        let languages = languages(Path::new("missing"));
        assert!(!languages.is_empty());
        let (_, backend) = open(&languages[0], Path::new("missing")).unwrap();
        assert!(!backend.check("qzxvkjw"));
        assert!(!backend.suggest("abot").is_empty() || !languages[0].starts_with("en"));
    }
}
