#![allow(dead_code)]

use std::path::{Path, PathBuf};

use egui::{Event, Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use textforge::app::App;
use textforge::app::commands::Command;
use textforge::cli::Launch;
use textforge::paths::Paths;
use textforge::settings::Settings;

/// The whole program without a real window.
pub struct Window {
    pub harness: Harness<'static, App>,
    pub dir: Dir,
}

/// Deletes the folder at the end, unless another window goes on with it.
pub enum Dir {
    Own(tempfile::TempDir),
    Shared(PathBuf),
}

impl Dir {
    pub fn path(&self) -> &Path {
        match self {
            Self::Own(dir) => dir.path(),
            Self::Shared(path) => path,
        }
    }
}

impl Window {
    pub fn new() -> Self {
        let mut settings = Settings { language: "en".into(), ..Settings::default() };
        settings.appearance.theme = "default-light".into();
        settings.writing.spell_check = false;
        Self::with(settings)
    }

    pub fn with(settings: Settings) -> Self {
        Self::start(Dir::Own(tempfile::tempdir().unwrap()), settings, Launch::default())
    }

    pub fn start(dir: Dir, settings: Settings, launch: Launch) -> Self {
        let paths = Paths::in_folder(dir.path().join("home"));
        let harness = Harness::builder()
            .with_size(vec2(1000.0, 660.0))
            .with_pixels_per_point(1.25)
            .with_max_steps(400)
            .allow_missing_glyphs()
            .build_eframe(move |cc| App::new(&cc.egui_ctx, paths, settings, None, &launch));
        let mut window = Self { harness, dir };
        window.steps(4);
        window
    }

    pub fn app(&mut self) -> &mut App {
        self.harness.state_mut()
    }

    pub fn steps(&mut self, count: usize) {
        self.harness.run_steps(count);
    }

    /// Goes on until something happens in the background.
    pub fn wait(&mut self, what: &str, mut done: impl FnMut(&mut App) -> bool) {
        for _ in 0..1000 {
            self.steps(1);
            if done(self.app()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("{what} takes too long");
    }

    pub fn command(&mut self, command: Command) {
        self.app().queue.push(command);
        self.steps(3);
    }

    pub fn key(&mut self, modifiers: Modifiers, key: Key) {
        self.harness.key_press_modifiers(modifiers, key);
        self.steps(2);
    }

    pub fn type_text(&mut self, text: &str) {
        self.harness.event(Event::Text(text.into()));
        self.steps(2);
    }

    pub fn paste(&mut self, text: &str) {
        self.harness.event(Event::Paste(text.into()));
        self.steps(2);
    }

    pub fn click(&mut self, label: &str) {
        self.harness.get_all_by_label(label).next().unwrap_or_else(|| panic!("no {label}")).click();
        self.steps(3);
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub fn open(&mut self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.file(name);
        std::fs::write(&path, content).unwrap();
        self.app().open_path(&path, None);
        self.steps(3);
        path
    }

    pub fn text(&mut self) -> String {
        self.app().current().buffer.rope().to_string()
    }

    pub fn save(&mut self, name: &str) {
        let image = self.harness.render().unwrap();
        if let Some(folder) = std::env::var_os("TEXTFORGE_SCREENS") {
            image.save(PathBuf::from(folder).join(format!("{name}.png"))).unwrap();
        }
    }
}
