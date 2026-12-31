//! Reading and writing files without ever leaving a half-written file behind.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ropey::Rope;

use crate::encoding::{self, Decoded, EncodeError, LineEnding, Progress, TextEncoding};
use crate::settings::{BackupMode, BackupSettings};

/// Identifies the state of a file on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DiskStamp {
    pub modified: SystemTime,
    pub len: u64,
}

impl DiskStamp {
    pub fn of(path: &Path) -> io::Result<Self> {
        let meta = fs::metadata(path)?;
        Ok(Self { modified: meta.modified()?, len: meta.len() })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error(transparent)]
    Encode(#[from] EncodeError),
    #[error("backup failed: {0}")]
    Backup(io::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}

pub struct Loaded {
    pub text: Decoded,
    pub stamp: DiskStamp,
    pub read_only: bool,
}

pub fn load(
    path: &Path,
    forced: Option<TextEncoding>,
    fallback: Option<TextEncoding>,
    progress: Progress,
) -> io::Result<Loaded> {
    let meta = fs::metadata(path)?;
    if meta.is_dir() {
        return Err(io::Error::new(io::ErrorKind::IsADirectory, "is a directory"));
    }
    // Taken before reading: a change while reading must not go unnoticed.
    let stamp = DiskStamp { modified: meta.modified()?, len: meta.len() };
    let text = encoding::decode(&mut BufReader::with_capacity(1 << 20, File::open(path)?), forced, fallback, progress)?;
    Ok(Loaded { text, stamp, read_only: meta.permissions().readonly() })
}

/// Writes the text next to the target and then replaces it in one step.
pub fn save(
    path: &Path,
    rope: &Rope,
    encoding: TextEncoding,
    ending: LineEnding,
    backup: &BackupSettings,
) -> Result<DiskStamp, SaveError> {
    // Follow links, so that the link stays a link.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    // Fails on characters that the encoding lacks before anything is touched.
    let write = |file: &File| -> Result<(), SaveError> {
        let mut out = BufWriter::with_capacity(1 << 20, file);
        encoding::encode(rope, encoding, ending, &mut out)?;
        out.flush()?;
        drop(out);
        file.sync_all()?;
        Ok(())
    };
    if !target.exists() {
        let (temp, file) = temp_beside(&target)?;
        write(&file).and_then(|()| Ok(fs::rename(&temp, &target)?)).inspect_err(|_| _ = fs::remove_file(&temp))?;
        return Ok(DiskStamp::of(&target)?);
    }
    if fs::metadata(&target)?.permissions().readonly() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the file is read-only").into());
    }
    make_backup(&target, backup).map_err(SaveError::Backup)?;
    match temp_beside(&target) {
        Ok((temp, file)) if !has_other_names(&target) => {
            write(&file).inspect_err(|_| _ = fs::remove_file(&temp))?;
            drop(file);
            crate::platform::replace_file(&temp, &target).inspect_err(|_| _ = fs::remove_file(&temp))?;
        }
        // No right to create files here, or a hard link that a replacement would break.
        other => {
            if let Ok((temp, _)) = other {
                _ = fs::remove_file(temp);
            }
            encoding::encode(rope, encoding, ending, &mut io::sink())?;
            let file = File::options().write(true).open(&target)?;
            file.set_len(0)?;
            write(&file)?;
        }
    }
    Ok(DiskStamp::of(&target)?)
}

fn temp_beside(target: &Path) -> io::Result<(PathBuf, File)> {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let temp = target.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let file = File::options().write(true).create(true).truncate(true).open(&temp)?;
    Ok((temp, file))
}

#[cfg(unix)]
fn has_other_names(path: &Path) -> bool {
    std::os::unix::fs::MetadataExt::nlink(&fs::metadata(path).unwrap()) > 1
}

#[cfg(not(unix))]
fn has_other_names(_: &Path) -> bool {
    false
}

/// Writes small files of the application itself.
pub fn write_atomic(path: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let (temp, mut file) = temp_beside(path)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temp, path).inspect_err(|_| _ = fs::remove_file(&temp))
}

fn make_backup(path: &Path, settings: &BackupSettings) -> io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    match settings.mode {
        BackupMode::Off => {}
        BackupMode::Simple => {
            let folder = backup_folder(path, settings)?;
            fs::copy(path, folder.join(format!("{name}.bak")))?;
        }
        BackupMode::Versioned => {
            let folder = backup_folder(path, settings)?;
            let time = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S%.3f");
            fs::copy(path, folder.join(format!("{name}.{time}.bak")))?;
            let mut versions: Vec<PathBuf> = fs::read_dir(&folder)?
                .filter_map(|entry| Some(entry.ok()?.path()))
                .filter(|p| {
                    let file = p.file_name().unwrap_or_default().to_string_lossy();
                    // name.YYYY-MM-DD_HH-MM-SS.mmm.bak
                    file.strip_prefix(&format!("{name}."))
                        .and_then(|rest| rest.strip_suffix(".bak"))
                        .is_some_and(|time| time.len() == 23 && time.starts_with(|c: char| c.is_ascii_digit()))
                })
                .collect();
            versions.sort();
            let surplus = versions.len().saturating_sub(settings.keep.max(1));
            for old in &versions[..surplus] {
                fs::remove_file(old)?;
            }
        }
    }
    Ok(())
}

fn backup_folder(path: &Path, settings: &BackupSettings) -> io::Result<PathBuf> {
    let folder = match &settings.folder {
        Some(folder) => folder.clone(),
        None => path.parent().unwrap_or(Path::new(".")).to_owned(),
    };
    fs::create_dir_all(&folder)?;
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &Path) -> Loaded {
        load(path, None, None, &mut |_| true).unwrap()
    }

    fn write(path: &Path, text: &str, backup: &BackupSettings) -> DiskStamp {
        save(path, &Rope::from_str(text), TextEncoding::UTF8, LineEnding::Lf, backup).unwrap()
    }

    #[test]
    fn saves_new_and_existing_files_without_leftovers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note ä.txt");
        write(&path, "one", &BackupSettings::default());
        let stamp = write(&path, "two", &BackupSettings::default());
        let loaded = read(&path);
        assert_eq!((loaded.text.rope.to_string().as_str(), loaded.stamp), ("two", stamp));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_save_leaves_the_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "old").unwrap();
        let encoding = TextEncoding::from_id("windows-1252").unwrap();
        let result = save(&path, &Rope::from_str("→"), encoding, LineEnding::Lf, &BackupSettings::default());
        assert!(matches!(result, Err(SaveError::Encode(EncodeError::Unmappable { .. }))));
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn read_only_files_are_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "old").unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions.clone()).unwrap();
        assert!(read(&path).read_only);
        let rope = Rope::from_str("new");
        assert!(save(&path, &rope, TextEncoding::UTF8, LineEnding::Lf, &BackupSettings::default()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(&path, permissions).unwrap();
    }

    #[test]
    fn backups_keep_the_configured_number_of_versions() {
        let dir = tempfile::tempdir().unwrap();
        let (path, folder) = (dir.path().join("a.txt"), dir.path().join("backups"));
        let mut settings = BackupSettings { mode: BackupMode::Versioned, folder: Some(folder.clone()), keep: 2 };
        for text in ["1", "2", "3", "4"] {
            write(&path, text, &settings);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let mut contents: Vec<String> =
            fs::read_dir(&folder).unwrap().map(|e| fs::read_to_string(e.unwrap().path()).unwrap()).collect();
        contents.sort();
        assert_eq!(contents, ["2", "3"]);
        settings = BackupSettings { mode: BackupMode::Simple, folder: None, keep: 1 };
        write(&path, "5", &settings);
        assert_eq!(fs::read_to_string(dir.path().join("a.txt.bak")).unwrap(), "4");
    }

    #[cfg(unix)]
    #[test]
    fn links_and_permissions_survive_saving() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let (file, link, hard) = (dir.path().join("a.sh"), dir.path().join("link"), dir.path().join("hard"));
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o751)).unwrap();
        symlink(&file, &link).unwrap();
        write(&link, "new", &BackupSettings::default());
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o751);
        fs::hard_link(&file, &hard).unwrap();
        write(&file, "shared", &BackupSettings::default());
        assert_eq!(fs::read_to_string(&hard).unwrap(), "shared");
    }
}
