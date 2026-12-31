//! Opens the window.

use std::path::Path;
use std::sync::Arc;

use egui::{IconData, ViewportBuilder, vec2};

use super::App;
use crate::cli::Launch;
use crate::paths::Paths;
use crate::platform;
use crate::session::last_window;
use crate::settings::Settings;

/// Set for the second attempt after the first renderer did not work.
const RENDERER: &str = "TEXTFORGE_RENDERER";

const MIN_SIZE: [f32; 2] = [420.0, 260.0];

fn viewport(settings: &Settings, sessions: &Path) -> ViewportBuilder {
    let mut builder = ViewportBuilder::default()
        .with_title("TextForge")
        .with_app_id(platform::APP_ID)
        .with_decorations(settings.appearance.system_title_bar)
        .with_min_inner_size(MIN_SIZE)
        .with_clamp_size_to_monitor_size(true)
        .with_inner_size([1000.0, 680.0])
        .with_icon(icon());
    if settings.appearance.always_on_top {
        builder = builder.with_always_on_top();
    }
    if settings.appearance.remember_window
        && let Some(window) = last_window(sessions)
    {
        if let Some([width, height]) = window.size {
            builder = builder.with_inner_size(vec2(width.max(MIN_SIZE[0]), height.max(MIN_SIZE[1])));
        }
        if let Some(position) = window.position.filter(|p| platform::is_on_screen(p[0], p[1])) {
            builder = builder.with_position(position);
        }
        builder = builder.with_maximized(window.maximized);
    }
    builder
}

/// The icon for the task bar.
fn icon() -> Arc<IconData> {
    let png = include_bytes!("../../assets/textforge.png");
    Arc::new(eframe::icon_data::from_png_bytes(png).unwrap_or_default())
}

impl App {
    /// Runs until the window is closed.
    pub fn open_window(paths: Paths, settings: Settings, problem: Option<String>, launch: Launch) -> eframe::Result {
        let second_try = std::env::var(RENDERER).is_ok_and(|r| r == "wgpu");
        let mut theme_is_transparent = false;
        if let Some(theme) = crate::themes::Themes::load(&paths.themes()).get(&settings.appearance.theme) {
            theme_is_transparent = theme.style.opacity < 1.0;
        }
        let options = eframe::NativeOptions {
            viewport: viewport(&settings, &paths.sessions()).with_transparent(theme_is_transparent),
            renderer: if second_try { eframe::Renderer::Wgpu } else { eframe::Renderer::Glow },
            ..Default::default()
        };
        let result = eframe::run_native(
            "TextForge",
            options,
            Box::new(move |cc| Ok(Box::new(Self::new(&cc.egui_ctx, paths, settings, problem, &launch)))),
        );
        match result {
            // Virtual machines and remote desktops often lack OpenGL. The other renderer works there.
            Err(error) if !second_try => {
                log::warn!("OpenGL: {error}");
                platform::allow_foreground();
                let restarted = std::env::current_exe().and_then(|exe| {
                    std::process::Command::new(exe).args(std::env::args_os().skip(1)).env(RENDERER, "wgpu").spawn()
                });
                // From here on the new process reports problems itself.
                if restarted.is_ok() { Ok(()) } else { Err(error) }
            }
            result => result,
        }
    }
}
