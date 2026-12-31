use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs, io};

use super::APP_ID;
use crate::encoding::TextEncoding;

const DESKTOP_ENTRY: &str = include_str!("../../packaging/linux/io.github.ztxkk.TextForge.desktop");
const ICON: &[u8] = include_bytes!("../../assets/textforge.svg");

/// Puts a finished file in the place of another one and keeps its permissions.
pub fn replace_file(new: &Path, target: &Path) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, chown};
    let meta = fs::metadata(target)?;
    // Only root may give a file to someone else. Without the right the file belongs to the current user.
    _ = chown(new, Some(meta.uid()), Some(meta.gid()));
    fs::set_permissions(new, meta.permissions())?;
    fs::rename(new, target)
}

/// Linux systems use UTF-8 everywhere.
pub fn system_encoding() -> Option<TextEncoding> {
    None
}

pub fn allow_foreground() {}

pub fn attach_console() {}

/// Window managers move windows that would be out of sight.
pub fn is_on_screen(_: f32, _: f32) -> bool {
    true
}

/// For problems that occur before there is a window.
pub fn show_error(text: &str) {
    eprintln!("{text}");
}

fn data_home() -> PathBuf {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| env::var_os("HOME").map_or_else(env::temp_dir, PathBuf::from).join(".local/share"))
}

fn entry_name() -> String {
    format!("{APP_ID}.desktop")
}

/// Adds TextForge to the application menu of the current user. Packages bring a system-wide entry instead.
pub fn register() -> io::Result<()> {
    register_in(&data_home(), &env::current_exe()?)?;
    // Not every desktop needs this cache.
    _ = Command::new("update-desktop-database").arg(data_home().join("applications")).status();
    Ok(())
}

fn register_in(data: &Path, exe: &Path) -> io::Result<()> {
    // Quotes and special characters have to be escaped, see the desktop entry specification.
    let mut path = String::new();
    for c in exe.to_string_lossy().chars() {
        match c {
            '"' | '`' | '$' | '\\' => path.extend(['\\', '\\', c]),
            '%' => path.push_str("%%"),
            c => path.push(c),
        }
    }
    let entry = DESKTOP_ENTRY.replace("Exec=textforge", &format!("Exec=\"{path}\""));
    crate::file_io::write_atomic(&data.join("applications").join(entry_name()), entry.as_bytes())?;
    crate::file_io::write_atomic(&data.join(format!("icons/hicolor/scalable/apps/{APP_ID}.svg")), ICON)
}

pub fn unregister() -> io::Result<()> {
    for path in [
        data_home().join("applications").join(entry_name()),
        data_home().join(format!("icons/hicolor/scalable/apps/{APP_ID}.svg")),
    ] {
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

fn system_entry_exists() -> bool {
    let dirs = env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    dirs.split(':').any(|dir| Path::new(dir).join("applications").join(entry_name()).exists())
}

pub fn is_registered() -> bool {
    system_entry_exists() || data_home().join("applications").join(entry_name()).exists()
}

/// Makes TextForge the default program for text files of the current user.
pub fn choose_default_app() -> io::Result<()> {
    if !is_registered() {
        register()?;
    }
    let types = DESKTOP_ENTRY.lines().find_map(|l| l.strip_prefix("MimeType=")).unwrap_or("text/plain;");
    let status = Command::new("xdg-mime")
        .arg("default")
        .arg(entry_name())
        .args(types.split(';').filter(|t| !t.is_empty()))
        .status()?;
    if status.success() { Ok(()) } else { Err(io::Error::other(format!("xdg-mime: {status}"))) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_entry_points_to_the_program() {
        let dir = tempfile::tempdir().unwrap();
        register_in(dir.path(), Path::new("/opt/my apps/50%/textforge")).unwrap();
        let entry = fs::read_to_string(dir.path().join("applications").join(entry_name())).unwrap();
        assert!(entry.contains("Exec=\"/opt/my apps/50%%/textforge\" %F"), "{entry}");
        assert!(entry.contains("MimeType=") && entry.contains("text/plain;"));
        assert!(dir.path().join(format!("icons/hicolor/scalable/apps/{APP_ID}.svg")).exists());
    }
}
