//! Where TextForge keeps its own files.

use std::env;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Paths {
    /// Settings, themes, languages and dictionaries.
    pub config: PathBuf,
    /// Sessions, unsaved documents and the log.
    pub state: PathBuf,
}

impl Paths {
    /// `override_dir` comes from the command line. The variable `TEXTFORGE_HOME` and a folder named
    /// `TextForgeData` next to the program have the same effect.
    pub fn new(override_dir: Option<PathBuf>) -> Self {
        let portable = || {
            let folder = env::current_exe().ok()?.parent()?.join("TextForgeData");
            folder.is_dir().then_some(folder)
        };
        let root = override_dir.or_else(|| env::var_os("TEXTFORGE_HOME").map(PathBuf::from)).or_else(portable);
        match root {
            Some(root) => Self::in_folder(root),
            None => Self { config: system_config(), state: system_state() },
        }
    }

    pub fn in_folder(root: PathBuf) -> Self {
        let root = std::path::absolute(&root).unwrap_or(root);
        Self { state: root.join("state"), config: root }
    }

    pub fn settings(&self) -> PathBuf {
        self.config.join("settings.toml")
    }

    pub fn themes(&self) -> PathBuf {
        self.config.join("themes")
    }

    pub fn locales(&self) -> PathBuf {
        self.config.join("locales")
    }

    pub fn dictionaries(&self) -> PathBuf {
        self.config.join("dictionaries")
    }

    pub fn sessions(&self) -> PathBuf {
        self.state.join("sessions")
    }
}

#[cfg(windows)]
fn system_config() -> PathBuf {
    env::var_os("APPDATA").map_or_else(env::temp_dir, PathBuf::from).join("TextForge")
}

#[cfg(windows)]
fn system_state() -> PathBuf {
    env::var_os("LOCALAPPDATA").map_or_else(env::temp_dir, PathBuf::from).join("TextForge")
}

#[cfg(not(windows))]
fn xdg(variable: &str, fallback: &str) -> PathBuf {
    // The specification says that relative paths are invalid.
    env::var_os(variable)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| env::var_os("HOME").map_or_else(env::temp_dir, PathBuf::from).join(fallback))
}

#[cfg(not(windows))]
fn system_config() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("textforge")
}

#[cfg(not(windows))]
fn system_state() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state").join("textforge")
}
