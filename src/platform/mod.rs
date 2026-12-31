//! Everything that differs between operating systems.

use std::path::Path;

#[cfg(windows)]
#[path = "windows.rs"]
mod imp;
#[cfg(not(windows))]
#[path = "linux.rs"]
mod imp;

pub use imp::*;

/// Used for the desktop entry, the window class and the icon.
pub const APP_ID: &str = "io.github.ztxkk.TextForge";

/// The file types that TextForge offers to open.
pub const EXTENSIONS: [&str; 17] = [
    "txt", "md", "markdown", "log", "csv", "tsv", "ini", "cfg", "conf", "toml", "yaml", "yml", "json", "xml", "html",
    "css", "sql",
];

/// Opens the folder of a file in the file manager.
pub fn reveal(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Explorer has its own rules for quotes, so the argument is passed as it is.
        std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn()?;
    }
    #[cfg(not(windows))]
    std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn()?;
    Ok(())
}

/// Opens a folder in the file manager.
pub fn open_folder(path: &Path) -> std::io::Result<()> {
    let program = if cfg!(windows) { "explorer.exe" } else { "xdg-open" };
    std::process::Command::new(program).arg(path).spawn().map(drop)
}
