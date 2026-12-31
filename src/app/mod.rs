//! The application: its state and what happens in every frame.

pub mod commands;
mod editing;
mod files;
mod run;
mod window;

pub use run::REPOSITORY;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use std::{fs, io, ops};

use egui::{Context, FontFamily, FontId, Id, Rect, ViewportCommand};
use notify::Watcher;
use serde::{Deserialize, Serialize};

use crate::cli::Launch;
use crate::documents::Document;
use crate::editor::edit::EditCommand;
use crate::editor::layout::{EDITOR_FONTS, ViewStyle};
use crate::encoding::{LineEnding, TextEncoding};
use crate::file_io::{DiskStamp, Loaded, SaveError};
use crate::fonts::Fonts;
use crate::i18n::{self, t, tf};
use crate::paths::Paths;
use crate::search::{Hit, Matcher, Query};
use crate::session::{Session, Slot, WindowState, Writer};
use crate::settings::{Settings, StartMode};
use crate::spell::SpellChecker;
use crate::themes::{Colors, Theme, Themes};
use crate::ui::dialogs::Dialog;
use crate::ui::settings_page::Section;
use crate::ui::theme_editor::ThemeEditor;
use commands::{Command, Keymap};

/// Things that are remembered besides the settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub recent: Vec<PathBuf>,
    pub searches: Vec<String>,
    pub replacements: Vec<String>,
    pub folder: Option<PathBuf>,
    pub filter: String,
    pub macros: Vec<Macro>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Macro {
    pub name: String,
    pub steps: Vec<MacroStep>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MacroStep {
    Edit(EditCommand),
    Find { query: Query, forward: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    /// Side by side.
    Right,
    /// One above the other.
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Editor,
    Settings(Section),
}

#[derive(Default)]
pub struct Find {
    pub open: bool,
    pub replace: bool,
    pub query: Query,
    pub replacement: String,
    /// The text field gets the focus in the next frame.
    pub focus: bool,
    pub matcher: Option<Arc<Matcher>>,
    pub error: Option<String>,
    /// Grows with every change of the query.
    pub generation: u64,
    pub in_selection: Option<ops::Range<usize>>,
    pub current: Option<ops::Range<usize>>,
    pub not_found: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Document(u64),
    File(PathBuf),
}

/// The list below the editor with the matches in several files.
pub struct Results {
    pub query: String,
    pub groups: Vec<(Source, Vec<Hit>)>,
    pub running: bool,
    pub cancel: Arc<AtomicBool>,
}

/// Which file dialog an answer belongs to.
#[derive(Clone, Debug)]
pub enum Picked {
    Open,
    /// Save a document, with the encoding to use.
    SaveAs(u64),
    SearchFolder,
    BackupFolder,
    ImportTheme,
    ExportTheme(Box<Theme>),
}

/// Results of work in the background.
pub enum Done {
    Picked(Picked, Vec<PathBuf>),
    Loaded {
        doc: u64,
        path: PathBuf,
        line: Option<usize>,
        reload: bool,
        result: io::Result<Loaded>,
    },
    Saved {
        doc: u64,
        path: PathBuf,
        revision: u64,
        format: (TextEncoding, LineEnding),
        result: Result<DiskStamp, SaveError>,
    },
    Words {
        doc: u64,
        revision: u64,
        count: usize,
    },
    Matches {
        doc: u64,
        key: (u64, u64),
        ranges: Vec<ops::Range<usize>>,
    },
    Edits {
        doc: u64,
        revision: u64,
        edits: Vec<crate::editor::buffer::Edit>,
    },
    Lines {
        doc: u64,
        revision: u64,
        range: ops::Range<usize>,
        text: String,
    },
    Hits {
        cancel: Arc<AtomicBool>,
        group: Option<(PathBuf, Vec<Hit>)>,
    },
    FilesChanged(Vec<PathBuf>),
    Printed(io::Result<bool>),
}

/// Sends results to the window and wakes it up.
#[derive(Clone)]
pub struct Outbox {
    sender: Sender<Done>,
    ctx: Context,
}

impl Outbox {
    pub fn send(&self, done: Done) {
        _ = self.sender.send(done);
        self.ctx.request_repaint();
    }
}

pub struct Notice {
    pub text: String,
    pub error: bool,
    pub until: Instant,
}

/// A word that may be corrected once the spell checker has looked at it.
struct PendingCorrection {
    doc: u64,
    range: ops::Range<usize>,
    word: String,
}

pub struct App {
    pub docs: Vec<Document>,
    /// The tab in each half of the window. Without a split only the first one counts.
    pub active: [usize; 2],
    pub split: Option<Split>,
    pub focus: usize,
    pub page: Page,
    pub settings: Settings,
    pub paths: Paths,
    pub themes: Themes,
    pub theme: Theme,
    pub colors: Colors,
    pub fonts: Fonts,
    pub spell: SpellChecker,
    pub keymap: Keymap,
    pub history: History,
    pub find: Find,
    pub results: Option<Results>,
    pub dialog: Option<Dialog>,
    pub theme_editor: Option<ThemeEditor>,
    pub notices: Vec<Notice>,
    pub recording: Option<Vec<MacroStep>>,
    pub last_macro: Vec<MacroStep>,
    /// Documents that were closed, the newest last.
    pub closed: Vec<Document>,
    /// Commands from menus and buttons. They run after the window is drawn.
    pub queue: Vec<Command>,
    pub pane_rects: [Rect; 2],
    /// The editor takes the keyboard focus back.
    pub refocus: bool,
    last_focused: Option<egui::Id>,
    pub window: WindowState,
    pub outbox: Outbox,
    pub fullscreen: bool,
    pub font_families: Option<Vec<String>>,
    pub spell_languages: Option<Vec<String>>,
    /// The first menu, for the keyboard.
    pub menu_id: Option<Id>,
    /// Given on the command line, for further windows.
    data_dir: Option<PathBuf>,
    /// Closing asks about these documents, one after the other.
    closing: Vec<u64>,
    exit_after_closing: bool,
    allow_exit: bool,
    exiting: bool,
    done: Receiver<Done>,
    watcher: Option<notify::RecommendedWatcher>,
    watched: Vec<PathBuf>,
    slot: Option<Slot>,
    writer: Option<Writer>,
    saved_session: Option<Session>,
    adopted: Vec<PathBuf>,
    session_due: Option<Instant>,
    saved_settings: Settings,
    saved_history: History,
    applied: Option<(Theme, Settings, Option<bool>)>,
    applied_fonts: Option<(String, u16)>,
    correction: Option<PendingCorrection>,
    /// Looks for a misspelled word: document, position, whether it started again at the top.
    spelling: Option<(u64, usize, bool)>,
    next_id: u64,
    title: String,
    was_focused: bool,
}

impl App {
    pub fn new(ctx: &Context, paths: Paths, settings: Settings, problem: Option<String>, launch: &Launch) -> Self {
        let (sender, done) = channel();
        let outbox = Outbox { sender, ctx: ctx.clone() };
        let history = fs::read(paths.state.join("history.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        i18n::set_language(&settings.language, &paths.locales());
        let themes = Themes::load(&paths.themes());
        let theme = themes.get_or_default(&settings.appearance.theme, false);
        let wake = ctx.clone();
        let mut spell =
            SpellChecker::new(paths.dictionaries(), paths.config.join("words.txt"), move || wake.request_repaint());
        spell.set_language(&settings.writing.language);
        ctx.options_mut(|o| {
            o.zoom_with_keyboard = false;
        });

        let mut app = Self {
            docs: Vec::new(),
            active: [0, 0],
            split: None,
            focus: 0,
            page: Page::Editor,
            colors: theme.effective_colors(),
            theme,
            themes,
            fonts: Fonts::new(&paths.state),
            spell,
            keymap: Keymap::new(&settings.shortcuts),
            find: Find::default(),
            results: None,
            dialog: None,
            theme_editor: None,
            notices: Vec::new(),
            recording: None,
            last_macro: Vec::new(),
            closed: Vec::new(),
            queue: Vec::new(),
            pane_rects: [Rect::ZERO; 2],
            refocus: true,
            last_focused: None,
            window: WindowState::default(),
            fullscreen: false,
            font_families: None,
            spell_languages: None,
            menu_id: None,
            data_dir: launch.data_dir.clone(),
            closing: Vec::new(),
            exit_after_closing: false,
            allow_exit: false,
            exiting: false,
            done,
            watcher: None,
            watched: Vec::new(),
            slot: None,
            writer: None,
            saved_session: None,
            adopted: Vec::new(),
            session_due: None,
            saved_settings: settings.clone(),
            saved_history: history,
            applied: None,
            applied_fonts: None,
            correction: None,
            spelling: None,
            next_id: 1,
            title: String::new(),
            was_focused: false,
            history: History::default(),
            settings,
            paths,
            outbox,
        };
        app.history = app.saved_history.clone();
        if let Some(problem) = problem {
            app.notice_error(tf("notice.settings-broken", &[&problem]));
        }
        for (path, error) in &app.themes.broken {
            log::warn!("theme {}: {error}", path.display());
        }
        app.start_watcher();
        app.restore(launch);
        for (i, path) in launch.files.iter().enumerate() {
            app.open_path(path, if i == 0 { launch.line } else { None });
        }
        if app.docs.is_empty() {
            app.new_tab();
        }
        app
    }

    fn start_watcher(&mut self) {
        let outbox = self.outbox.clone();
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if let Ok(event) = event
                && !matches!(event.kind, notify::EventKind::Access(_))
            {
                outbox.send(Done::FilesChanged(event.paths));
            }
        });
        // Without a watcher the files are still checked when the window gets the focus and before saving.
        self.watcher = watcher.inspect_err(|e| log::warn!("file watcher: {e}")).ok();
    }

    /// Watches the folders of all open files.
    fn update_watched(&mut self) {
        let mut wanted: Vec<PathBuf> =
            self.docs.iter().filter_map(|d| d.path.as_ref()?.parent().map(PathBuf::from)).collect();
        wanted.extend(self.slot.as_ref().map(|s| crate::session::inbox(&s.folder)));
        wanted.sort();
        wanted.dedup();
        if wanted == self.watched {
            return;
        }
        let Some(watcher) = &mut self.watcher else { return };
        for old in self.watched.iter().filter(|p| !wanted.contains(p)) {
            _ = watcher.unwatch(old);
        }
        for new in wanted.iter().filter(|p| !self.watched.contains(p)) {
            if let Err(error) = watcher.watch(new, notify::RecursiveMode::NonRecursive) {
                log::warn!("cannot watch {}: {error}", new.display());
            }
        }
        self.watched = wanted;
    }

    // -----------------------------------------------------------------------------------------
    // Messages

    pub fn notice(&mut self, text: impl Into<String>) {
        self.notices.push(Notice { text: text.into(), error: false, until: Instant::now() + Duration::from_secs(4) });
    }

    pub fn notice_error(&mut self, text: impl Into<String>) {
        self.notices.push(Notice { text: text.into(), error: true, until: Instant::now() + Duration::from_secs(10) });
    }

    // -----------------------------------------------------------------------------------------
    // Documents

    pub fn new_tab(&mut self) -> usize {
        let id = self.new_id();
        let mut doc = Document::new(id, self.settings.new_encoding(), self.settings.files.line_ending);
        doc.formatted = false;
        self.docs.push(doc);
        let index = self.docs.len() - 1;
        self.activate(index);
        index
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub fn activate(&mut self, index: usize) {
        self.active[self.focus] = index;
        self.page = Page::Editor;
        self.refocus = true;
        self.find.current = None;
        self.find.in_selection = None;
    }

    pub fn current_index(&self) -> usize {
        self.active[self.focus].min(self.docs.len().saturating_sub(1))
    }

    pub fn current(&mut self) -> &mut Document {
        let index = self.current_index();
        &mut self.docs[index]
    }

    pub fn doc(&mut self, id: u64) -> Option<&mut Document> {
        self.docs.iter_mut().find(|d| d.id == id)
    }

    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.docs.iter().position(|d| d.id == id)
    }

    /// Takes a tab out of the window. There is always at least one tab.
    fn remove_tab(&mut self, index: usize) -> Document {
        let doc = self.docs.remove(index);
        for active in &mut self.active {
            if *active > index || *active >= self.docs.len() {
                *active = active.saturating_sub(1);
            }
        }
        if self.docs.is_empty() {
            self.new_tab();
        }
        self.refocus = true;
        self.find.current = None;
        doc
    }

    pub fn move_tab(&mut self, from: usize, to: usize) {
        let ids = self.active.map(|i| self.docs[i.min(self.docs.len() - 1)].id);
        let doc = self.docs.remove(from);
        self.docs.insert(to.min(self.docs.len()), doc);
        self.active = ids.map(|id| self.index_of(id).unwrap_or(0));
    }

    pub fn sort_pinned(&mut self) {
        let ids = self.active.map(|i| self.docs[i.min(self.docs.len() - 1)].id);
        self.docs.sort_by_key(|d| !d.pinned);
        self.active = ids.map(|id| self.index_of(id).unwrap_or(0));
    }

    pub fn editor_id(pane: usize) -> Id {
        Id::unique(("editor", pane))
    }

    // -----------------------------------------------------------------------------------------
    // Look

    pub fn is_dark_system(&self, ctx: &Context) -> bool {
        ctx.system_theme() == Some(egui::Theme::Dark)
    }

    /// The font of the editor: family, size in points, weight.
    pub fn editor_font(&self) -> (String, f32, u16) {
        let font = &self.settings.font;
        let theme = self.theme.font.as_ref().filter(|_| font.use_theme_font);
        let family = theme.map_or_else(|| font.family.clone(), |f| f.family.clone());
        (family, theme.and_then(|f| f.size).unwrap_or(font.size), font.weight)
    }

    /// Brings theme, fonts and window in line with the settings.
    fn apply_settings(&mut self, ctx: &Context) {
        let appearance = &self.settings.appearance;
        let theme = match &self.theme_editor {
            Some(editor) => editor.theme.clone(),
            None => {
                let dark = self.is_dark_system(ctx);
                let id = match appearance.theme.as_str() {
                    "system" if dark => &appearance.dark_theme,
                    "system" => &appearance.light_theme,
                    id => id,
                };
                self.themes.get_or_default(id, dark)
            }
        };
        let state = (theme, self.settings.clone(), ctx.system_theme().map(|t| t == egui::Theme::Dark));
        if self.applied.as_ref() == Some(&state) {
            return;
        }
        let old = self.applied.replace(state.clone());
        let changed = |f: fn(&Settings) -> String| old.as_ref().is_none_or(|(_, s, _)| f(s) != f(&self.settings));
        let new_theme = state.0;
        if changed(|s| s.appearance.system_title_bar.to_string()) {
            ctx.send_viewport_cmd(ViewportCommand::Decorations(self.settings.appearance.system_title_bar));
        }
        if changed(|s| s.appearance.always_on_top.to_string()) {
            let on_top = self.settings.appearance.always_on_top;
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if on_top {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            }));
        }
        if changed(|s| s.language.clone()) {
            i18n::set_language(&self.settings.language, &self.paths.locales());
            self.docs.iter_mut().for_each(Document::forget_cached);
        }
        if changed(|s| s.writing.language.clone()) && old.is_some() {
            self.spell.set_language(&self.settings.writing.language);
        }
        if changed(|s| format!("{:?}", s.shortcuts)) {
            self.keymap = Keymap::new(&self.settings.shortcuts);
        }
        if (old.as_ref().map(|(t, ..)| t.style.opacity < 1.0)).unwrap_or(false) != (new_theme.style.opacity < 1.0) {
            ctx.send_viewport_cmd(ViewportCommand::Transparent(new_theme.style.opacity < 1.0));
        }
        ctx.set_zoom_factor(self.settings.appearance.scale);
        self.theme = new_theme;
        self.colors = self.theme.effective_colors();
        let (family, _, weight) = self.editor_font();
        if self.applied_fonts.as_ref() != Some(&(family.clone(), weight)) {
            ctx.set_fonts(self.fonts.definitions(&family, weight));
            self.applied_fonts = Some((family, weight));
            ctx.request_repaint();
        }
        crate::ui::style::apply(ctx, &self.theme, &self.colors);
    }

    pub fn view_style(&self, ctx: &Context) -> ViewStyle {
        let view = &self.settings.view;
        let (_, points, _) = self.editor_font();
        let size = points * 96.0 / 72.0 * view.zoom as f32 / 100.0;
        let font = FontId::new(size, FontFamily::Name(EDITOR_FONTS[0].into()));
        let (space, row) = ctx.fonts_mut(|f| (f.glyph_width(&font, ' '), f.row_height(&font)));
        let mut colors = self.colors;
        if self.theme.style.opacity < 1.0 {
            colors.editor = colors.editor.gamma_multiply(self.theme.style.opacity);
        }
        ViewStyle {
            colors,
            size,
            row_height: (row * self.settings.font.line_spacing).round().max(1.0),
            space: space.max(1.0),
            wrap: view.word_wrap,
            line_numbers: view.line_numbers,
            current_line: view.current_line,
            guides: view.indent_guides,
            whitespace: view.whitespace,
            control_characters: view.control_characters,
            padding: view.padding,
            cursor: view.cursor,
            blink: view.cursor_blink,
            scroll_speed: view.scroll_speed,
            scroll_past_end: view.scroll_past_end,
            tab_width: self.settings.editing.tab_width,
            drag_text: self.settings.editing.drag_text,
        }
    }

    // -----------------------------------------------------------------------------------------
    // Every frame

    /// Work that does not need the window to be visible.
    pub fn update(&mut self, ctx: &Context) {
        while let Ok(done) = self.done.try_recv() {
            self.finish(ctx, done);
        }
        if self.spell.poll() {
            self.apply_correction(ctx);
        }
        self.find_misspelled(ctx);
        self.receive_files(ctx);
        self.apply_settings(ctx);
        self.save_state();
        self.save_session(ctx, false);
        self.update_watched();
        let title = format!("{} - TextForge", self.current_title());
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn current_title(&mut self) -> String {
        let doc = self.current();
        let mark = if doc.needs_saving() { "*" } else { "" };
        format!("{mark}{}", doc.title())
    }

    /// Settings and history are written as soon as they change.
    fn save_state(&mut self) {
        if self.settings != self.saved_settings {
            if let Err(error) = self.settings.save(&self.paths.settings()) {
                self.notice_error(tf("notice.settings-not-saved", &[&error]));
            }
            self.saved_settings = self.settings.clone();
        }
        if self.history != self.saved_history {
            let json = serde_json::to_vec_pretty(&self.history).unwrap_or_default();
            if let Err(error) = crate::file_io::write_atomic(&self.paths.state.join("history.json"), &json) {
                log::error!("history: {error}");
            }
            self.saved_history = self.history.clone();
        }
    }

    /// Everything that is visible.
    pub fn show(&mut self, ui: &mut egui::Ui, frame: Option<&eframe::Frame>) {
        let ctx = ui.ctx().clone();
        self.window_events(&ctx);
        self.shortcuts(&ctx);
        crate::ui::show(self, ui);
        crate::ui::dialogs::show(self, &ctx);
        self.spell.flush();
        for command in std::mem::take(&mut self.queue) {
            self.run(&ctx, command, frame);
        }
        // At once and not in the next frame: that one may only come with a key, which would then be lost.
        let nothing_focused = ctx.memory(|m| m.focused()).is_none() && !self.find.focus;
        if (self.refocus || nothing_focused) && self.dialog.is_none() && self.page == Page::Editor {
            self.refocus = false;
            ctx.memory_mut(|m| m.request_focus(Self::editor_id(self.focus)));
        }
        // The entry of a closed menu keeps the focus for one more frame. That frame has to come on its own.
        let focused = ctx.memory(|m| m.focused());
        if focused != self.last_focused {
            self.last_focused = focused;
            ctx.request_repaint();
        }
        self.notices.retain(|n| n.until > Instant::now());
        if let Some(next) = self.notices.iter().map(|n| n.until).min() {
            ctx.request_repaint_after(next.saturating_duration_since(Instant::now()) + Duration::from_millis(20));
        }
    }

    fn window_events(&mut self, ctx: &Context) {
        let (dropped, zoom, focused, close, rect, maximized) = ctx.input(|i| {
            let dropped: Vec<PathBuf> = i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect();
            let v = i.viewport();
            (dropped, i.zoom_delta(), i.focused, v.close_requested(), (v.inner_rect, v.outer_rect), v.maximized)
        });
        for path in dropped {
            self.open_path(&path, None);
        }
        if (zoom - 1.0).abs() > 0.001 {
            let zoom = self.settings.view.zoom as f32 * if zoom > 1.0 { zoom.max(1.02) } else { zoom.min(0.98) };
            self.settings.view.zoom = (zoom.round() as u32).clamp(10, 500);
        }
        if focused && !self.was_focused {
            self.check_files();
            if let Some(slot) = &self.slot {
                crate::session::mark_active(&slot.folder);
            }
        }
        self.was_focused = focused;
        self.window.maximized = maximized.unwrap_or(false);
        if !self.window.maximized && !self.fullscreen {
            if let Some(inner) = rect.0 {
                self.window.size = Some([inner.width().round(), inner.height().round()]);
            }
            if let Some(outer) = rect.1 {
                self.window.position = Some([outer.left().round(), outer.top().round()]);
            }
        }
        if close {
            self.close_window(ctx);
        }
    }

    fn close_window(&mut self, ctx: &Context) {
        if self.allow_exit {
            return;
        }
        if self.settings.files.start == StartMode::Continue && self.slot.is_some() {
            // The session keeps everything, so there is nothing to ask.
            self.allow_exit = true;
            return;
        }
        let unsaved: Vec<u64> = self.docs.iter().filter(|d| d.needs_saving()).map(|d| d.id).collect();
        if unsaved.is_empty() {
            self.allow_exit = true;
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        self.exit_after_closing = true;
        self.start_closing(unsaved);
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if self.dialog.is_some() || egui::Popup::is_any_open(ctx) || crate::ui::is_capturing(ctx) {
            return;
        }
        let editor = ctx.memory(|m| m.focused()).is_none_or(|id| (0..2).any(|pane| id == Self::editor_id(pane)));
        let on_page = self.page == Page::Editor;
        let mut found = Vec::new();
        let keymap = &self.keymap;
        ctx.input_mut(|i| {
            i.events.retain(|event| match keymap.handle(event, editor && on_page) {
                Some(command) => {
                    found.push(command);
                    false
                }
                None => true,
            });
        });
        self.queue.extend(found);
    }

    /// Writes everything before the program ends.
    pub fn exit(&mut self) {
        self.exiting = true;
        self.save_state();
        let ctx = self.outbox.ctx.clone();
        self.save_session(&ctx, true);
        if let Some(mut writer) = self.writer.take() {
            writer.finish();
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.update(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.show(ui, Some(frame));
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.exit();
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
}

/// A text for errors of the file system in the language of the user.
pub fn describe(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => t("error.not-found").into(),
        io::ErrorKind::PermissionDenied => t("error.no-permission").into(),
        io::ErrorKind::IsADirectory => t("error.is-folder").into(),
        io::ErrorKind::StorageFull => t("error.disk-full").into(),
        _ => error.to_string(),
    }
}
