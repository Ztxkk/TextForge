//! Encodings and line endings: detection, streaming decoding into a rope and lossless encoding.

use std::io::{self, Read, Seek, SeekFrom, Write};

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{CoderResult, DecoderResult, EncoderResult, Encoding, UTF_8, UTF_16BE, UTF_16LE};
use ropey::{Rope, RopeBuilder};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextEncoding {
    pub charset: &'static Encoding,
    pub bom: bool,
}

impl Default for TextEncoding {
    fn default() -> Self {
        Self { charset: UTF_8, bom: false }
    }
}

impl TextEncoding {
    pub const UTF8: Self = Self { charset: UTF_8, bom: false };
    pub const UTF8_BOM: Self = Self { charset: UTF_8, bom: true };
    pub const UTF16_LE: Self = Self { charset: UTF_16LE, bom: true };
    pub const UTF16_BE: Self = Self { charset: UTF_16BE, bom: true };
    pub const UNICODE: [Self; 4] = [Self::UTF8, Self::UTF8_BOM, Self::UTF16_LE, Self::UTF16_BE];

    /// Encodings for a region that text files still use.
    pub fn legacy() -> Vec<Self> {
        [
            "windows-1252",
            "windows-1250",
            "windows-1251",
            "windows-1253",
            "windows-1254",
            "windows-1255",
            "windows-1256",
            "windows-1257",
            "windows-1258",
            "windows-874",
            "iso-8859-2",
            "iso-8859-5",
            "iso-8859-7",
            "iso-8859-15",
            "koi8-r",
            "koi8-u",
            "ibm866",
            "macintosh",
            "gbk",
            "gb18030",
            "big5",
            "shift_jis",
            "euc-jp",
            "iso-2022-jp",
            "euc-kr",
        ]
        .into_iter()
        .filter_map(Self::from_id)
        .collect()
    }

    /// A stable name for settings and session files.
    pub fn id(self) -> String {
        let name = self.charset.name().to_ascii_lowercase();
        if self.bom { format!("{name}-bom") } else { name }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        let (label, bom) = id.strip_suffix("-bom").map_or((id, false), |label| (label, true));
        Encoding::for_label(label.as_bytes()).map(|charset| Self { charset, bom })
    }

    /// The name shown to the user.
    pub fn name(self) -> String {
        let name = match self.charset.name() {
            "UTF-16LE" => "UTF-16 LE",
            "UTF-16BE" => "UTF-16 BE",
            other => other,
        };
        let is_utf16 = self.charset != UTF_8 && self.is_unicode();
        match (is_utf16, self.bom) {
            (false, true) => format!("{name} BOM"),
            (true, false) => format!("{name} (no BOM)"),
            _ => name.replace("windows-", "Windows-"),
        }
    }

    pub fn is_unicode(self) -> bool {
        self.charset == UTF_8 || self.charset == UTF_16LE || self.charset == UTF_16BE
    }

    fn bom_bytes(self) -> &'static [u8] {
        match self.charset {
            _ if !self.bom => b"",
            c if c == UTF_16LE => b"\xff\xfe",
            c if c == UTF_16BE => b"\xfe\xff",
            _ => b"\xef\xbb\xbf",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineEnding {
    #[cfg_attr(not(windows), default)]
    Lf,
    #[cfg_attr(windows, default)]
    Crlf,
    Cr,
    /// Several kinds in one file. The rope then holds the original characters, so nothing changes on saving.
    Mixed,
}

impl LineEnding {
    pub const CONVERTIBLE: [Self; 3] = [Self::Crlf, Self::Lf, Self::Cr];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Crlf => "\r\n",
            Self::Cr => "\r",
            Self::Lf | Self::Mixed => "\n",
        }
    }
}

const CHUNK: usize = 256 * 1024;

pub struct Decoded {
    pub rope: Rope,
    pub encoding: TextEncoding,
    pub line_ending: LineEnding,
    /// The file held bytes that are invalid in this encoding. Saving would change them.
    pub lossy: bool,
}

/// Reports the number of bytes read so far. Returning `false` cancels.
pub type Progress<'a> = &'a mut dyn FnMut(u64) -> bool;

fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "cancelled")
}

/// Fills as much of the buffer as the reader has.
fn read_full(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// Decodes a whole file. `forced` skips the detection.
pub fn decode(
    reader: &mut (impl Read + Seek),
    forced: Option<TextEncoding>,
    fallback: Option<TextEncoding>,
    progress: Progress,
) -> io::Result<Decoded> {
    let encoding = match forced {
        // A byte order mark is part of the format, not of the text.
        Some(forced) => {
            let bom = read_bom(reader)?.is_some_and(|found| found.charset == forced.charset);
            TextEncoding { bom, ..forced }
        }
        None => detect(reader, fallback, progress)?,
    };
    match decode_as(reader, encoding, false, progress)? {
        Some(decoded) => Ok(decoded),
        None => Ok(decode_as(reader, encoding, true, progress)?.expect("verbatim decoding accepts every line ending")),
    }
}

fn read_bom(reader: &mut (impl Read + Seek)) -> io::Result<Option<TextEncoding>> {
    reader.seek(SeekFrom::Start(0))?;
    let mut start = [0; 3];
    let n = read_full(reader, &mut start)?;
    reader.seek(SeekFrom::Start(0))?;
    Ok(Encoding::for_bom(&start[..n]).map(|(charset, _)| TextEncoding { charset, bom: true }))
}

fn detect(
    reader: &mut (impl Read + Seek),
    fallback: Option<TextEncoding>,
    progress: Progress,
) -> io::Result<TextEncoding> {
    if let Some(encoding) = read_bom(reader)? {
        return Ok(encoding);
    }
    let mut buffer = vec![0; CHUNK];
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Allow);
    let mut utf8 = UTF_8.new_decoder_without_bom_handling();
    let mut scratch = vec![0; CHUNK * 3 + 16];
    let (mut valid_utf8, mut read, mut first) = (true, 0, true);
    loop {
        let n = read_full(reader, &mut buffer)?;
        let last = n < CHUNK;
        if first {
            if let Some(encoding) = detect_utf16(&buffer[..n]) {
                return Ok(encoding);
            }
            first = false;
        }
        if valid_utf8 {
            let (result, _, _) = utf8.decode_to_utf8_without_replacement(&buffer[..n], &mut scratch, last);
            valid_utf8 = !matches!(result, DecoderResult::Malformed(..));
        }
        detector.feed(&buffer[..n], last);
        read += n as u64;
        if !progress(read) {
            return Err(cancelled());
        }
        if last {
            break;
        }
        // One bad byte rules out UTF-8. A few megabytes are then enough to guess the encoding.
        if !valid_utf8 && read > 8 * 1024 * 1024 {
            break;
        }
    }
    if valid_utf8 {
        return Ok(TextEncoding::UTF8);
    }
    let guess = TextEncoding { charset: detector.guess(None, Utf8Detection::Deny), bom: false };
    // The detector answers windows-1252 when it knows nothing better.
    Ok(match fallback {
        Some(fallback) if guess.charset.name() == "windows-1252" && !fallback.is_unicode() => fallback,
        _ => guess,
    })
}

/// UTF-16 without a byte order mark: every other byte of common text is zero.
fn detect_utf16(start: &[u8]) -> Option<TextEncoding> {
    let sample = &start[..start.len().min(4096) & !1];
    if sample.len() < 4 {
        return None;
    }
    let zeros = |offset: usize| sample.iter().skip(offset).step_by(2).filter(|b| **b == 0).count();
    let (even, odd, half) = (zeros(0), zeros(1), sample.len() / 2);
    if odd * 10 > half * 7 && even * 20 < half {
        Some(TextEncoding { charset: UTF_16LE, bom: false })
    } else if even * 10 > half * 7 && odd * 20 < half {
        Some(TextEncoding { charset: UTF_16BE, bom: false })
    } else {
        None
    }
}

/// Finds out which line endings a text uses and turns them into `\n` on the way.
struct LineEndings {
    seen: Option<LineEnding>,
    pending_cr: bool,
}

impl LineEndings {
    /// Appends the text with `\n` line endings. Returns `false` when the text mixes line endings.
    fn push(&mut self, text: &str, out: &mut String) -> bool {
        let mut rest = text;
        if self.pending_cr && !rest.is_empty() {
            self.pending_cr = false;
            let crlf = rest.starts_with('\n');
            rest = &rest[crlf as usize..];
            out.push('\n');
            if !self.see(if crlf { LineEnding::Crlf } else { LineEnding::Cr }) {
                return false;
            }
        }
        while let Some(at) = rest.find(['\r', '\n']) {
            out.push_str(&rest[..at]);
            let tail = &rest[at..];
            let (kind, len) = match tail.as_bytes() {
                [b'\n', ..] => (LineEnding::Lf, 1),
                [b'\r', b'\n', ..] => (LineEnding::Crlf, 2),
                [b'\r'] => {
                    self.pending_cr = true;
                    return true;
                }
                _ => (LineEnding::Cr, 1),
            };
            out.push('\n');
            if !self.see(kind) {
                return false;
            }
            rest = &tail[len..];
        }
        out.push_str(rest);
        true
    }

    fn see(&mut self, kind: LineEnding) -> bool {
        *self.seen.get_or_insert(kind) == kind
    }
}

/// Returns `None` if the text mixes line endings and `verbatim` is off.
fn decode_as(
    reader: &mut (impl Read + Seek),
    encoding: TextEncoding,
    verbatim: bool,
    progress: Progress,
) -> io::Result<Option<Decoded>> {
    reader.seek(SeekFrom::Start(encoding.bom_bytes().len() as u64))?;
    let mut decoder = encoding.charset.new_decoder_without_bom_handling();
    let mut builder = RopeBuilder::new();
    let mut endings = LineEndings { seen: None, pending_cr: false };
    let mut input = vec![0; CHUNK];
    let mut text = String::with_capacity(CHUNK * 3 + 16);
    let mut normalized = String::with_capacity(CHUNK * 3 + 16);
    let (mut lossy, mut read) = (false, 0);
    loop {
        let n = read_full(reader, &mut input)?;
        let last = n < CHUNK;
        let mut start = 0;
        loop {
            text.clear();
            let (result, consumed, replaced) = decoder.decode_to_string(&input[start..n], &mut text, last);
            start += consumed;
            lossy |= replaced;
            if verbatim {
                builder.append(&text);
            } else {
                normalized.clear();
                if !endings.push(&text, &mut normalized) {
                    return Ok(None);
                }
                builder.append(&normalized);
            }
            if result == CoderResult::InputEmpty {
                break;
            }
        }
        read += n as u64;
        if !progress(read) {
            return Err(cancelled());
        }
        if last {
            break;
        }
    }
    if endings.pending_cr {
        builder.append("\n");
        if !endings.see(LineEnding::Cr) {
            return Ok(None);
        }
    }
    let line_ending = if verbatim { LineEnding::Mixed } else { endings.seen.unwrap_or_default() };
    Ok(Some(Decoded { rope: builder.finish(), encoding, line_ending, lossy }))
}

/// Text that is put into a document gets the line endings of that document.
pub fn normalize_newlines(text: &str) -> String {
    if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text.to_owned() }
}

/// Turns the original line endings of a mixed document into `\n`.
pub fn unify(rope: &Rope) -> Rope {
    let mut builder = RopeBuilder::new();
    let mut endings = LineEndings { seen: None, pending_cr: false };
    let mut out = String::new();
    for chunk in rope.chunks() {
        let mut rest = chunk;
        // `push` stops after a new kind of line ending. Forgetting what was seen makes it accept every kind.
        while !rest.is_empty() {
            let end = rest.find(['\r', '\n']).map_or(rest.len(), |i| i + 1);
            endings.seen = None;
            endings.push(&rest[..end], &mut out);
            rest = &rest[end..];
        }
        builder.append(&out);
        out.clear();
    }
    if endings.pending_cr {
        builder.append("\n");
    }
    builder.finish()
}

#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    #[error("U+{:04X} at character {position} does not exist in the target encoding", *character as u32)]
    Unmappable { character: char, position: usize },
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Writes the text without ever replacing a character.
pub fn encode(
    rope: &Rope,
    encoding: TextEncoding,
    ending: LineEnding,
    out: &mut impl Write,
) -> Result<(), EncodeError> {
    out.write_all(encoding.bom_bytes())?;
    let mut encoder = (!encoding.is_unicode()).then(|| encoding.charset.new_encoder());
    let mut bytes = vec![0; 16 * 1024];
    let mut converted;
    let mut position = 0;
    for chunk in rope.chunks() {
        let mut text = chunk;
        if matches!(ending, LineEnding::Crlf | LineEnding::Cr) && chunk.contains('\n') {
            converted = chunk.replace('\n', ending.as_str());
            text = &converted;
        }
        if let Some(encoder) = &mut encoder {
            encode_legacy(encoder, text, false, &mut bytes, out).map_err(|e| locate(e, chunk, position))?;
        } else if encoding.charset == UTF_8 {
            out.write_all(text.as_bytes())?;
        } else {
            let to_bytes = if encoding.charset == UTF_16LE { u16::to_le_bytes } else { u16::to_be_bytes };
            let units: Vec<u8> = text.encode_utf16().flat_map(to_bytes).collect();
            out.write_all(&units)?;
        }
        position += chunk.chars().count();
    }
    if let Some(encoder) = &mut encoder {
        encode_legacy(encoder, "", true, &mut bytes, out)?;
    }
    Ok(())
}

fn encode_legacy(
    encoder: &mut encoding_rs::Encoder,
    mut text: &str,
    last: bool,
    bytes: &mut [u8],
    out: &mut impl Write,
) -> Result<(), EncodeError> {
    loop {
        let (result, read, written) = encoder.encode_from_utf8_without_replacement(text, bytes, last);
        out.write_all(&bytes[..written])?;
        text = &text[read..];
        match result {
            EncoderResult::InputEmpty => return Ok(()),
            EncoderResult::OutputFull => {}
            EncoderResult::Unmappable(character) => return Err(EncodeError::Unmappable { character, position: 0 }),
        }
    }
}

fn locate(error: EncodeError, chunk: &str, before: usize) -> EncodeError {
    match error {
        EncodeError::Unmappable { character, .. } => {
            let position = before + chunk.chars().position(|c| c == character).unwrap_or(0);
            EncodeError::Unmappable { character, position }
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn decode_bytes(bytes: &[u8]) -> Decoded {
        decode(&mut Cursor::new(bytes), None, None, &mut |_| true).unwrap()
    }

    fn encode_bytes(text: &str, encoding: TextEncoding, ending: LineEnding) -> Result<Vec<u8>, EncodeError> {
        let mut out = Vec::new();
        encode(&Rope::from_str(text), encoding, ending, &mut out).map(|()| out)
    }

    #[test]
    fn detects_unicode_encodings_with_and_without_bom() {
        let text = "Grüße, 世界 👋\nzweite Zeile\n";
        for encoding in TextEncoding::UNICODE {
            let bytes = encode_bytes(text, encoding, LineEnding::Lf).unwrap();
            let decoded = decode_bytes(&bytes);
            assert_eq!((decoded.encoding, decoded.rope.to_string().as_str(), decoded.lossy), (encoding, text, false));
        }
        for charset in [UTF_16LE, UTF_16BE] {
            let encoding = TextEncoding { charset, bom: false };
            let decoded = decode_bytes(&encode_bytes("plain text\r\n", encoding, LineEnding::Lf).unwrap());
            assert_eq!(decoded.encoding, encoding);
        }
        assert_eq!(decode_bytes(b"").encoding, TextEncoding::UTF8);
    }

    #[test]
    fn detects_and_round_trips_legacy_encodings() {
        for (id, text) in [
            ("windows-1252", "Die Straße führt über die Brücke. Schöne Grüße aus München, für alle Gäste."),
            ("windows-1251", "Привет, мир! Это обычный русский текст для проверки кодировки."),
            ("shift_jis", "これは日本語のテキストです。文字コードの判定を確認します。"),
            ("euc-kr", "이것은 한국어 텍스트입니다. 문자 인코딩을 확인합니다."),
        ] {
            let encoding = TextEncoding::from_id(id).unwrap();
            let bytes = encode_bytes(text, encoding, LineEnding::Lf).unwrap();
            let decoded = decode_bytes(&bytes);
            assert_eq!((decoded.encoding, decoded.rope.to_string().as_str()), (encoding, text));
        }
    }

    #[test]
    fn unmappable_characters_are_an_error_with_a_position() {
        let encoding = TextEncoding::from_id("windows-1252").unwrap();
        match encode_bytes("ab\n→", encoding, LineEnding::Crlf) {
            Err(EncodeError::Unmappable { character: '→', position: 3 }) => {}
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn invalid_bytes_are_reported() {
        let forced = decode(&mut Cursor::new(b"a\xffb"), Some(TextEncoding::UTF8), None, &mut |_| true).unwrap();
        assert!(forced.lossy);
        assert!(!decode_bytes(b"a\xffb").lossy);
    }

    #[test]
    fn line_endings_are_detected_normalized_and_restored() {
        for (ending, raw) in
            [(LineEnding::Crlf, "a\r\nb\r\n\r\nc"), (LineEnding::Lf, "a\nb\n\nc"), (LineEnding::Cr, "a\rb\r\rc")]
        {
            let decoded = decode_bytes(raw.as_bytes());
            assert_eq!((decoded.line_ending, decoded.rope.to_string().as_str()), (ending, "a\nb\n\nc"));
            assert_eq!(encode_bytes("a\nb\n\nc", TextEncoding::UTF8, ending).unwrap(), raw.as_bytes());
        }
        assert_eq!(decode_bytes(b"a\r").line_ending, LineEnding::Cr);
    }

    #[test]
    fn mixed_line_endings_survive_unchanged() {
        let raw = "a\r\nb\nc\rd\r\n";
        let decoded = decode_bytes(raw.as_bytes());
        assert_eq!((decoded.line_ending, decoded.rope.to_string().as_str()), (LineEnding::Mixed, raw));
        assert_eq!(encode_bytes(raw, TextEncoding::UTF8, LineEnding::Mixed).unwrap(), raw.as_bytes());
        assert_eq!(unify(&decoded.rope).to_string(), "a\nb\nc\nd\n");
    }

    #[test]
    fn characters_and_line_endings_across_chunk_borders() {
        let text = format!("{}ü\n{}\n", "x".repeat(CHUNK - 1), "y".repeat(CHUNK - 3));
        for encoding in TextEncoding::UNICODE {
            let decoded = decode_bytes(&encode_bytes(&text, encoding, LineEnding::Crlf).unwrap());
            assert_eq!(decoded.line_ending, LineEnding::Crlf);
            assert!(decoded.rope == text.as_str());
        }
    }

    #[test]
    fn a_large_legacy_text_does_not_lose_anything() {
        let text = "äöü€ß\n".repeat(100_000);
        let encoding = TextEncoding::from_id("windows-1252").unwrap();
        let bytes = encode_bytes(&text, encoding, LineEnding::Lf).unwrap();
        assert_eq!(bytes.len(), 600_000);
        let decoded = decode(&mut Cursor::new(bytes), Some(encoding), None, &mut |_| true).unwrap();
        assert!(decoded.rope == text.as_str() && !decoded.lossy);
    }

    #[test]
    fn ids_round_trip() {
        for encoding in TextEncoding::UNICODE.into_iter().chain(TextEncoding::legacy()) {
            assert_eq!(TextEncoding::from_id(&encoding.id()), Some(encoding));
        }
        assert_eq!(TextEncoding::legacy().len(), 25);
    }
}
