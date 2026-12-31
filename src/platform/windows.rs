use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::POINT;
use windows::Win32::Globalization::GetACP;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint};
use windows::Win32::Storage::FileSystem::{REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, MB_ICONERROR, MessageBoxW, SW_SHOWNORMAL,
};
use windows::core::PCWSTR;
use windows_registry::{CURRENT_USER, Key};

use super::EXTENSIONS;
use crate::encoding::TextEncoding;

const PROG_ID: &str = "TextForge.Document";

pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// Puts a finished file in the place of another one and keeps the attributes and rights of the target.
pub fn replace_file(new: &Path, target: &Path) -> io::Result<()> {
    let (from, to) = (wide(new), wide(target));
    let flags = REPLACEFILE_IGNORE_MERGE_ERRORS;
    let replaced =
        unsafe { ReplaceFileW(PCWSTR(to.as_ptr()), PCWSTR(from.as_ptr()), PCWSTR::null(), flags, None, None) };
    // Some network drives do not support this call.
    if replaced.is_err() { std::fs::rename(new, target) } else { Ok(()) }
}

/// The code page that older programs use for text files ("ANSI").
pub fn system_encoding() -> Option<TextEncoding> {
    let id = match unsafe { GetACP() } {
        932 => "shift_jis".into(),
        936 => "gbk".into(),
        949 => "euc-kr".into(),
        950 => "big5".into(),
        page @ (874 | 1250..=1258) => format!("windows-{page}"),
        _ => return None,
    };
    TextEncoding::from_id(&id)
}

/// Lets a running TextForge come to the front. Only the program that the user started may allow this.
pub fn allow_foreground() {
    _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// Shows the output of `--help` in the terminal, although this is a program with a window.
pub fn attach_console() {
    _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

/// Registers TextForge for the current user. The user still decides about the default program.
pub fn register() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    register_in(CURRENT_USER, "Software", &exe.to_string_lossy())?;
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    Ok(())
}

pub fn unregister() -> io::Result<()> {
    unregister_in(CURRENT_USER, "Software")?;
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    Ok(())
}

pub fn is_registered() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    CURRENT_USER
        .open(format!(r"Software\Classes\{PROG_ID}\shell\open\command"))
        .and_then(|key| key.get_string(""))
        .is_ok_and(|command| command.contains(&*exe.to_string_lossy()))
}

fn register_in(root: &Key, software: &str, exe: &str) -> io::Result<()> {
    let set = |path: &str, values: &[(&str, &str)]| -> io::Result<()> {
        let key = root.create(format!(r"{software}\{path}"))?;
        for (name, value) in values {
            key.set_string(name, *value)?;
        }
        Ok(())
    };
    let open = format!("\"{exe}\" \"%1\"");
    let icon = format!("\"{exe}\",0");
    set(&format!(r"Classes\{PROG_ID}"), &[("", "Text document"), ("FriendlyTypeName", "Text document")])?;
    set(&format!(r"Classes\{PROG_ID}\DefaultIcon"), &[("", &icon)])?;
    set(&format!(r"Classes\{PROG_ID}\shell\open\command"), &[("", &open)])?;
    set(r"Classes\Applications\textforge.exe", &[("FriendlyAppName", "TextForge")])?;
    set(r"Classes\Applications\textforge.exe\DefaultIcon", &[("", &icon)])?;
    set(r"Classes\Applications\textforge.exe\shell\open\command", &[("", &open)])?;
    set(
        r"TextForge\Capabilities",
        &[
            ("ApplicationName", "TextForge"),
            ("ApplicationDescription", env!("CARGO_PKG_DESCRIPTION")),
            ("ApplicationIcon", &icon),
        ],
    )?;
    for extension in EXTENSIONS {
        let extension = format!(".{extension}");
        set(&format!(r"Classes\{extension}\OpenWithProgids"), &[(PROG_ID, "")])?;
        set(r"Classes\Applications\textforge.exe\SupportedTypes", &[(&extension, "")])?;
        set(r"TextForge\Capabilities\FileAssociations", &[(&extension, PROG_ID)])?;
    }
    set("RegisteredApplications", &[("TextForge", &format!(r"{software}\TextForge\Capabilities"))])?;
    set(r"Microsoft\Windows\CurrentVersion\App Paths\textforge.exe", &[("", exe)])
}

fn unregister_in(root: &Key, software: &str) -> io::Result<()> {
    let absent_is_fine = |result: windows::core::Result<()>| match result {
        Err(e) if e.code().0 as u32 != 0x8007_0002 => Err(io::Error::from(e)),
        _ => Ok(()),
    };
    for path in [
        format!(r"Classes\{PROG_ID}"),
        r"Classes\Applications\textforge.exe".into(),
        "TextForge".into(),
        r"Microsoft\Windows\CurrentVersion\App Paths\textforge.exe".into(),
    ] {
        absent_is_fine(root.remove_tree(format!(r"{software}\{path}")))?;
    }
    for extension in EXTENSIONS {
        if let Ok(key) = root.options().read().write().open(format!(r"{software}\Classes\.{extension}\OpenWithProgids"))
        {
            absent_is_fine(key.remove_value(PROG_ID))?;
        }
    }
    if let Ok(key) = root.options().read().write().open(format!(r"{software}\RegisteredApplications")) {
        absent_is_fine(key.remove_value("TextForge"))?;
    }
    Ok(())
}

/// Whether a monitor shows this point.
pub fn is_on_screen(x: f32, y: f32) -> bool {
    // The corner itself may lie a few pixels outside.
    let point = POINT { x: x as i32 + 40, y: y as i32 + 20 };
    !unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONULL) }.is_invalid()
}

/// For problems that occur before there is a window.
pub fn show_error(text: &str) {
    let (text, title) = (wide(text), wide("TextForge"));
    unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_ICONERROR) };
}

/// Opens the page of the Windows settings where the user picks default programs.
pub fn choose_default_app() -> io::Result<()> {
    register()?;
    shell_open("ms-settings:defaultapps?registeredAppUser=TextForge")
}

fn shell_open(target: &str) -> io::Result<()> {
    let (verb, target) = (wide("open"), wide(target));
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // Values up to 32 are error codes.
    if result.0 as usize > 32 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_is_complete_and_can_be_undone() {
        let root = format!(r"Software\TextForgeTest{}", std::process::id());
        register_in(CURRENT_USER, &root, r"C:\Apps\textforge.exe").unwrap();
        let read =
            |path: &str, name: &str| CURRENT_USER.open(format!(r"{root}\{path}")).and_then(|k| k.get_string(name));
        assert_eq!(
            read(r"Classes\TextForge.Document\shell\open\command", "").unwrap(),
            r#""C:\Apps\textforge.exe" "%1""#
        );
        assert_eq!(read(r"TextForge\Capabilities\FileAssociations", ".md").unwrap(), PROG_ID);
        assert!(read("RegisteredApplications", "TextForge").unwrap().ends_with(r"TextForge\Capabilities"));
        assert!(read(r"Classes\.txt\OpenWithProgids", PROG_ID).is_ok());

        unregister_in(CURRENT_USER, &root).unwrap();
        assert!(read(r"Classes\TextForge.Document\shell\open\command", "").is_err());
        assert!(read(r"Classes\.txt\OpenWithProgids", PROG_ID).is_err());
        assert!(read("RegisteredApplications", "TextForge").is_err());
        unregister_in(CURRENT_USER, &root).unwrap();
        CURRENT_USER.remove_tree(&root).unwrap();
    }

    #[test]
    fn replacing_keeps_only_the_new_content() {
        let dir = tempfile::tempdir().unwrap();
        let (new, target) = (dir.path().join("new"), dir.path().join("target"));
        std::fs::write(&new, "new").unwrap();
        std::fs::write(&target, "old").unwrap();
        replace_file(&new, &target).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
        assert!(!new.exists());
    }
}
