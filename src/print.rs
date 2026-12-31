//! Printing with headers, footers and margins, like the page setup of Notepad.

#[cfg(not(windows))]
use std::io;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageSetup {
    /// `&f` file, `&d` date, `&t` time, `&p` page, `&&` ampersand; `&l`, `&c` and `&r` align what follows.
    pub header: String,
    pub footer: String,
    pub landscape: bool,
    /// In millimeters: left, top, right, bottom.
    pub margins: [f32; 4],
}

impl Default for PageSetup {
    fn default() -> Self {
        Self { header: "&f".into(), footer: "&p".into(), landscape: false, margins: [20.0, 25.0, 20.0, 25.0] }
    }
}

pub struct Job {
    pub title: String,
    pub text: String,
    pub font: String,
    /// In points.
    pub size: f32,
    pub tab_width: usize,
    pub setup: PageSetup,
    pub date: String,
    pub time: String,
    /// The name of a printer. Windows asks for it in its own dialog.
    pub printer: Option<String>,
}

/// Header or footer of one page: left, center and right part. Text is centered unless a code says otherwise.
fn expand(template: &str, job: &Job, page: usize) -> [String; 3] {
    let mut parts = [const { String::new() }; 3];
    let mut at = 1;
    let mut chars = template.chars();
    while let Some(c) = chars.next() {
        if c != '&' {
            parts[at].push(c);
            continue;
        }
        match chars.next().map(|c| c.to_ascii_lowercase()) {
            Some('l') => at = 0,
            Some('c') => at = 1,
            Some('r') => at = 2,
            Some('f') => parts[at] += &job.title,
            Some('d') => parts[at] += &job.date,
            Some('t') => parts[at] += &job.time,
            Some('p') => parts[at] += &page.to_string(),
            Some('&') | None => parts[at].push('&'),
            Some(other) => parts[at].extend(['&', other]),
        }
    }
    parts
}

/// Breaks the text into rows. `fits` returns how many characters of a line fit next to each other.
fn rows(text: &str, tab_width: usize, mut fits: impl FnMut(&str) -> usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.split('\n') {
        let line = crate::editor::lines::line_op(
            crate::editor::lines::LineOp::TabsToSpaces,
            line.trim_end_matches('\r'),
            tab_width,
            0,
        );
        let mut rest: &str = &line;
        loop {
            let count = fits(rest).max(1);
            let end = rest.char_indices().nth(count).map_or(rest.len(), |(i, _)| i);
            if end == rest.len() {
                out.push(rest.to_owned());
                break;
            }
            // Prefer a break behind a space.
            let end = rest[..end].rfind(' ').map_or(end, |i| i + 1);
            out.push(rest[..end].trim_end().to_owned());
            rest = &rest[end..];
        }
    }
    out
}

#[cfg(not(windows))]
pub fn printers() -> Vec<String> {
    std::process::Command::new("lpstat")
        .arg("-e")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Sends pages of plain text to CUPS. Returns `false` if the user cancelled.
#[cfg(not(windows))]
pub fn print(job: &Job) -> io::Result<bool> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let (cpi, lpi) = (120.0 / job.size, 60.0 / job.size);
    let mut command = Command::new("lp");
    command.args(["-t", &job.title, "-o", "media=A4", "-o", &format!("cpi={cpi:.2}"), "-o", &format!("lpi={lpi:.2}")]);
    if let Some(printer) = &job.printer {
        command.args(["-d", printer]);
    }
    if job.setup.landscape {
        command.args(["-o", "landscape"]);
    }
    for (side, mm) in ["left", "top", "right", "bottom"].iter().zip(job.setup.margins) {
        command.args(["-o", &format!("page-{side}={}", (mm * 72.0 / 25.4).round())]);
    }
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text_pages(job, cpi, lpi).join("\u{c}").as_bytes())?;
    }
    let output = child.wait_with_output()?;
    if output.status.success() {
        Ok(true)
    } else {
        Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim().to_owned()))
    }
}

/// Pages for printers that place characters on a grid.
#[cfg(any(not(windows), test))]
fn text_pages(job: &Job, cpi: f32, lpi: f32) -> Vec<String> {
    let (width, height) = if job.setup.landscape { (297.0, 210.0) } else { (210.0, 297.0) };
    let [left, top, right, bottom] = job.setup.margins;
    let columns = (((width - left - right) / 25.4 * cpi) as usize).max(10);
    let lines = (((height - top - bottom) / 25.4 * lpi) as usize).max(7);
    let rows = rows(&job.text, job.tab_width, |_| columns);
    let line = |parts: [String; 3]| {
        let len = |s: &str| s.chars().count();
        let [left, center, right] = parts;
        let gap = (columns.saturating_sub(len(&center)) / 2).saturating_sub(len(&left));
        let start = format!("{left}{}{center}", " ".repeat(gap));
        let gap = columns.saturating_sub(len(&start) + len(&right));
        format!("{start}{}{right}", " ".repeat(gap)).trim_end().to_owned()
    };
    rows.chunks(lines - 4)
        .enumerate()
        .map(|(i, chunk)| {
            let mut page = vec![line(expand(&job.setup.header, job, i + 1)), String::new()];
            page.extend_from_slice(chunk);
            page.resize(lines - 1, String::new());
            page.push(line(expand(&job.setup.footer, job, i + 1)));
            page.join("\n")
        })
        .collect()
}

#[cfg(windows)]
pub use windows_print::print;

#[cfg(windows)]
mod windows_print {
    use std::io;

    use windows::Win32::Foundation::{GlobalFree, SIZE};
    use windows::Win32::Graphics::Gdi::{
        CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, DEFAULT_QUALITY, DEVMODEW, DM_ORIENTATION,
        DMORIENT_LANDSCAPE, DMORIENT_PORTRAIT, DeleteDC, DeleteObject, GetDeviceCaps, GetTextExtentExPointW,
        GetTextExtentPoint32W, GetTextMetricsW, HDC, HORZRES, LOGPIXELSX, LOGPIXELSY, OUT_DEFAULT_PRECIS,
        PHYSICALHEIGHT, PHYSICALOFFSETX, PHYSICALOFFSETY, PHYSICALWIDTH, ResetDCW, SelectObject, TEXTMETRICW, TextOutW,
        VERTRES,
    };
    use windows::Win32::Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::UI::Controls::Dialogs::{
        PD_NOPAGENUMS, PD_NOSELECTION, PD_RETURNDC, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW, PrintDlgW,
    };
    use windows::core::PCWSTR;

    use super::{Job, expand, rows};
    use crate::platform::wide;

    /// Shows the print dialog of Windows. Returns `false` if the user cancelled.
    pub fn print(job: &Job) -> io::Result<bool> {
        let mut dialog = PRINTDLGW {
            lStructSize: size_of::<PRINTDLGW>() as u32,
            Flags: PD_RETURNDC | PD_NOPAGENUMS | PD_NOSELECTION | PD_USEDEVMODECOPIESANDCOLLATE,
            ..Default::default()
        };
        unsafe {
            if !PrintDlgW(&mut dialog).as_bool() {
                return Ok(false);
            }
            let device = dialog.hDC;
            let mode = GlobalLock(dialog.hDevMode).cast::<DEVMODEW>();
            if !mode.is_null() {
                let orientation = if job.setup.landscape { DMORIENT_LANDSCAPE } else { DMORIENT_PORTRAIT };
                (*mode).dmFields |= DM_ORIENTATION;
                (*mode).Anonymous1.Anonymous1.dmOrientation = orientation as i16;
                ResetDCW(device, mode);
                _ = GlobalUnlock(dialog.hDevMode);
            }
            let result = draw(device, job, None);
            _ = DeleteDC(device);
            _ = GlobalFree(Some(dialog.hDevMode));
            _ = GlobalFree(Some(dialog.hDevNames));
            result.map(|()| true)
        }
    }

    unsafe fn text_width(device: HDC, text: &[u16]) -> i32 {
        let mut size = SIZE::default();
        _ = unsafe { GetTextExtentPoint32W(device, text, &mut size) };
        size.cx
    }

    pub(super) unsafe fn draw(device: HDC, job: &Job, output: Option<&str>) -> io::Result<()> {
        unsafe {
            let caps = |index| GetDeviceCaps(Some(device), index);
            let (dpi_x, dpi_y) = (caps(LOGPIXELSX) as f32, caps(LOGPIXELSY) as f32);
            let face = wide(&job.font);
            let height = -(job.size * dpi_y / 72.0).round() as i32;
            let font = CreateFontW(
                height,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                DEFAULT_QUALITY,
                0,
                PCWSTR(face.as_ptr()),
            );
            // Margins count from the edge of the paper, coordinates from the edge of the printable area.
            let [left, top, right, bottom] = job.setup.margins;
            let (dx, dy) = (dpi_x / 25.4, dpi_y / 25.4);
            let x0 = ((left * dx) as i32 - caps(PHYSICALOFFSETX)).max(0);
            let y0 = ((top * dy) as i32 - caps(PHYSICALOFFSETY)).max(0);
            let x1 = (caps(PHYSICALWIDTH) - (right * dx) as i32 - caps(PHYSICALOFFSETX)).min(caps(HORZRES));
            let y1 = (caps(PHYSICALHEIGHT) - (bottom * dy) as i32 - caps(PHYSICALOFFSETY)).min(caps(VERTRES));

            let title = wide(&job.title);
            let output = output.map(wide);
            let info = DOCINFOW {
                cbSize: size_of::<DOCINFOW>() as i32,
                lpszDocName: PCWSTR(title.as_ptr()),
                lpszOutput: output.as_ref().map_or(PCWSTR::null(), |o| PCWSTR(o.as_ptr())),
                ..Default::default()
            };
            if StartDocW(device, &info) <= 0 {
                let error = io::Error::last_os_error();
                _ = DeleteObject(font.into());
                return Err(error);
            }
            let mut previous = SelectObject(device, font.into());
            let mut metrics = TEXTMETRICW::default();
            _ = GetTextMetricsW(device, &mut metrics);
            let row_height = metrics.tmHeight + metrics.tmExternalLeading;
            let width = (x1 - x0).max(metrics.tmAveCharWidth);
            let rows = rows(&job.text, job.tab_width, |line| {
                // No page is wider than this many characters.
                let part: Vec<u16> = line.chars().take(2000).collect::<String>().encode_utf16().collect();
                let (mut fit, mut size) = (0, SIZE::default());
                _ = GetTextExtentExPointW(
                    device,
                    PCWSTR(part.as_ptr()),
                    part.len() as i32,
                    width,
                    Some(&mut fit),
                    None,
                    &mut size,
                );
                String::from_utf16_lossy(&part[..(fit as usize).min(part.len())]).chars().count()
            });
            let per_page = ((y1 - y0) / row_height - 4).max(1) as usize;
            let mut failed = false;
            for (i, page) in rows.chunks(per_page).enumerate() {
                failed = StartPage(device) <= 0;
                if failed {
                    break;
                }
                // Some drivers forget the font at the start of a page.
                previous = if i == 0 { previous } else { SelectObject(device, font.into()) };
                for (template, y) in [(&job.setup.header, y0), (&job.setup.footer, y1 - row_height)] {
                    for (side, text) in expand(template, job, i + 1).iter().enumerate() {
                        let text: Vec<u16> = text.encode_utf16().collect();
                        let free = width - text_width(device, &text);
                        _ = TextOutW(device, x0 + free * side as i32 / 2, y, &text);
                    }
                }
                for (j, row) in page.iter().enumerate() {
                    let text: Vec<u16> = row.encode_utf16().collect();
                    _ = TextOutW(device, x0, y0 + row_height * (j as i32 + 2), &text);
                }
                failed = EndPage(device) <= 0;
                if failed {
                    break;
                }
            }
            let error = io::Error::last_os_error();
            SelectObject(device, previous);
            _ = DeleteObject(font.into());
            if failed {
                AbortDoc(device);
                return Err(error);
            }
            if EndDoc(device) > 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(text: &str) -> Job {
        Job {
            title: "notes.txt".into(),
            text: text.into(),
            font: "Consolas".into(),
            size: 10.0,
            tab_width: 4,
            setup: PageSetup::default(),
            date: "31.12.2026".into(),
            time: "12:30".into(),
            printer: None,
        }
    }

    #[test]
    fn header_codes() {
        assert_eq!(expand("&f", &job(""), 1), ["", "notes.txt", ""]);
        assert_eq!(expand("&lA && B&c&d &T&rPage &p", &job(""), 7), ["A & B", "31.12.2026 12:30", "Page 7"]);
    }

    #[test]
    fn rows_break_at_spaces_and_expand_tabs() {
        assert_eq!(rows("one two three\n\tx", 4, |_| 8), ["one two", "three", "    x"]);
        assert_eq!(rows("abcdefgh\n", 4, |_| 3), ["abc", "def", "gh", ""]);
    }

    #[test]
    fn every_page_has_header_and_footer() {
        let text = (1..=200).map(|i| i.to_string()).collect::<Vec<_>>().join("\n");
        let pages = text_pages(&job(&text), 12.0, 6.0);
        assert!(pages.len() > 2);
        for (i, page) in pages.iter().enumerate() {
            assert_eq!(page.lines().next().unwrap().trim(), "notes.txt");
            assert_eq!(page.lines().last().unwrap().trim(), (i + 1).to_string());
        }
        let printed: Vec<&str> =
            pages.iter().flat_map(|p| p.lines()).filter(|l| *l == l.trim() && !l.is_empty()).collect();
        assert_eq!(printed.len(), 200);
    }

    /// Prints into a file with the PDF printer that Windows brings along.
    #[cfg(windows)]
    #[test]
    fn a_document_reaches_the_printer() {
        use windows::Win32::Graphics::Gdi::{CreateDCW, DeleteDC};
        use windows::core::PCWSTR;
        let name = crate::platform::wide("Microsoft Print to PDF");
        let device = unsafe { CreateDCW(PCWSTR::null(), PCWSTR(name.as_ptr()), PCWSTR::null(), None) };
        if device.is_invalid() {
            eprintln!("skipped: this system has no PDF printer");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("out.pdf");
        let text = "Grüße aus TextForge\n".repeat(150);
        unsafe { windows_print::draw(device, &job(&text), file.to_str()) }.unwrap();
        _ = unsafe { DeleteDC(device) };
        // The printer writes the file on its own schedule.
        let start = std::time::Instant::now();
        let is_complete = |pdf: Vec<u8>| pdf.starts_with(b"%PDF") && pdf.trim_ascii_end().ends_with(b"%%EOF");
        while !std::fs::read(&file).is_ok_and(is_complete) {
            let written = std::fs::metadata(&file).map(|m| m.len());
            assert!(start.elapsed().as_secs() < 30, "no complete PDF: {written:?}");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}
