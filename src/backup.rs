// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const LOCATION_HASH_LEN: usize = 8;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupEntry {
    pub path: PathBuf,
    pub sequence: u32,
    pub location_hash: String,
    pub stem: String,
    pub autosave: bool,
    pub modified: SystemTime,
    pub size: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupWrite {
    pub path: PathBuf,
    pub created: bool,
}

impl BackupEntry {
    pub fn kind_label(&self) -> &'static str {
        if self.autosave {
            "Autosave"
        } else {
            "Save"
        }
    }

    pub fn date_label(&self) -> String {
        format_system_time(self.modified)
    }

    pub fn size_label(&self) -> String {
        format_size(self.size)
    }
}

pub fn program_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|executable| executable.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn backup_dir() -> PathBuf {
    program_dir().join("backup")
}

pub fn source_stem(source_path: &Path) -> String {
    source_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("song")
        .to_owned()
}

pub fn location_folder(source_path: &Path) -> PathBuf {
    source_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| source_path.to_path_buf())
}

pub fn location_hash(source_path: &Path) -> String {
    let normalized = normalize_folder(&location_folder(source_path));
    format!("{:08x}", fnv1a32(normalized.as_bytes()))
}

pub fn write_backup(
    source_path: &Path,
    contents: &[u8],
    autosave: bool,
) -> Result<BackupWrite, String> {
    write_backup_in(&backup_dir(), source_path, contents, autosave)
}

pub fn write_backup_in(
    dir: &Path,
    source_path: &Path,
    contents: &[u8],
    autosave: bool,
) -> Result<BackupWrite, String> {
    fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    if autosave {
        if let Some(previous) = latest_autosave(dir, source_path) {
            if fs::read(&previous.path).ok().as_deref() == Some(contents) {
                return Ok(BackupWrite {
                    path: previous.path,
                    created: false,
                });
            }
        }
    }
    let stem = source_stem(source_path);
    let hash = location_hash(source_path);
    let sequence = next_sequence(dir);
    let name = backup_file_name(sequence, &hash, &stem, autosave);
    let path = dir.join(name);
    fs::write(&path, contents).map_err(|error| error.to_string())?;
    Ok(BackupWrite {
        path,
        created: true,
    })
}

pub fn list_backups(source_path: &Path) -> Vec<BackupEntry> {
    list_backups_in(&backup_dir(), source_path)
}

pub fn list_backups_in(dir: &Path, source_path: &Path) -> Vec<BackupEntry> {
    let stem = source_stem(source_path);
    let hash = location_hash(source_path);
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut backups = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let Some((sequence, file_hash, file_stem, autosave)) = parse_backup_name(name) else {
            continue;
        };
        if !stems_match(&file_stem, &stem) || !hashes_match(&file_hash, &hash) {
            continue;
        }
        let meta = entry.metadata().ok();
        backups.push(BackupEntry {
            path,
            sequence,
            location_hash: file_hash,
            stem: file_stem,
            autosave,
            modified: meta
                .as_ref()
                .and_then(|meta| meta.modified().ok())
                .unwrap_or(SystemTime::UNIX_EPOCH),
            size: meta.map(|meta| meta.len()).unwrap_or(0),
        });
    }
    backups.sort_by(|left, right| {
        right
            .modified
            .cmp(&left.modified)
            .then_with(|| right.sequence.cmp(&left.sequence))
    });
    backups
}

pub fn backup_file_name(sequence: u32, hash: &str, stem: &str, autosave: bool) -> String {
    if autosave {
        format!("{sequence:05}_{hash}_autosave_{stem}.sm")
    } else {
        format!("{sequence:05}_{hash}_{stem}.sm")
    }
}

pub fn parse_backup_name(name: &str) -> Option<(u32, String, String, bool)> {
    let name = name
        .strip_suffix(".sm")
        .or_else(|| name.strip_suffix(".SM"))?;
    let (digits, rest) = name.split_once('_')?;
    if digits.is_empty() || !digits.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let sequence = digits.parse().ok()?;
    let (hash, rest) = rest.split_once('_')?;
    if !is_location_hash(hash) {
        return None;
    }
    let hash = hash.to_ascii_lowercase();
    if let Some(stem) = rest.strip_prefix("autosave_") {
        if stem.is_empty() {
            return None;
        }
        Some((sequence, hash, stem.to_owned(), true))
    } else if rest.is_empty() {
        None
    } else {
        Some((sequence, hash, rest.to_owned(), false))
    }
}

fn latest_autosave(dir: &Path, source_path: &Path) -> Option<BackupEntry> {
    list_backups_in(dir, source_path)
        .into_iter()
        .find(|entry| entry.autosave)
}

fn next_sequence(dir: &Path) -> u32 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 1;
    };
    let mut max = 0_u32;
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(ToOwned::to_owned) else {
            continue;
        };
        if let Some((sequence, _, _, _)) = parse_backup_name(&name) {
            max = max.max(sequence);
        }
    }
    max.saturating_add(1).max(1)
}

fn is_location_hash(value: &str) -> bool {
    value.len() == LOCATION_HASH_LEN && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

fn hashes_match(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
}

fn stems_match(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
}

fn normalize_folder(path: &Path) -> String {
    let mut text = path.to_string_lossy().replace('\\', "/");
    while text.len() > 1 && text.ends_with('/') {
        text.pop();
    }
    text.to_ascii_lowercase()
}

fn fnv1a32(bytes: &[u8]) -> u32 {
    let mut hash = 0x811c9dc5_u32;
    for &byte in bytes {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x01000193);
    }
    hash
}

fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / KB)
    } else {
        format!("{:.1} MB", bytes as f64 / MB)
    }
}

fn format_system_time(time: SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(time)
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn backup_dir_is_next_to_the_executable() {
        let dir = backup_dir();
        assert_eq!(
            dir.file_name().and_then(|name| name.to_str()),
            Some("backup")
        );
        let exe = std::env::current_exe().unwrap();
        assert_eq!(dir.parent(), exe.parent());
    }

    #[test]
    fn location_hash_is_stable_across_slash_and_case() {
        let left = PathBuf::from("Games")
            .join("StepmaniaEternal")
            .join("Love Fighter")
            .join("song.sm");
        let upper = left
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_uppercase();
        assert_eq!(location_hash(&left), location_hash(Path::new(&upper)));
        assert_eq!(location_hash(&left).len(), LOCATION_HASH_LEN);
        assert!(is_location_hash(&location_hash(&left)));
        let other = PathBuf::from("Games")
            .join("Other Pack")
            .join("Love Fighter")
            .join("song.sm");
        assert_ne!(location_hash(&left), location_hash(&other));
    }

    #[test]
    fn parse_backup_name_reads_sequence_hash_stem_and_autosave() {
        assert_eq!(
            parse_backup_name("00012_a1b2c3d4_Matt Silver.sm"),
            Some((12, "a1b2c3d4".to_owned(), "Matt Silver".to_owned(), false))
        );
        assert_eq!(
            parse_backup_name("10633_A1B2C3D4_autosave_Matt Silver.sm"),
            Some((10633, "a1b2c3d4".to_owned(), "Matt Silver".to_owned(), true))
        );
        assert_eq!(parse_backup_name("00012_Matt Silver.sm"), None);
        assert_eq!(parse_backup_name("10633_autosave_Matt Silver.sm"), None);
        assert_eq!(parse_backup_name("notes.sm"), None);
        assert_eq!(parse_backup_name("00001_.sm"), None);
    }

    #[test]
    fn write_and_list_keeps_backups_scoped_to_folder_hash() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("backup");
        let path_a = Path::new("/songs/Love Fighter/Love Fighter.sm");
        let path_other = Path::new("/songs/Love Fighter/bonus.sm");
        let path_b = Path::new("/songs/Other Song/Love Fighter.sm");

        write_backup_in(&dir, path_a, b"#TITLE:A;", false).unwrap();
        thread::sleep(Duration::from_millis(15));
        write_backup_in(&dir, path_a, b"#TITLE:A2;", true).unwrap();
        write_backup_in(&dir, path_other, b"#TITLE:bonus;", false).unwrap();
        write_backup_in(&dir, path_b, b"#TITLE:B;", false).unwrap();

        let listed = list_backups_in(&dir, path_a);
        assert_eq!(listed.len(), 2);
        assert!(listed
            .iter()
            .all(|entry| stems_match(&entry.stem, "Love Fighter")));
        assert!(listed
            .iter()
            .all(|entry| hashes_match(&entry.location_hash, &location_hash(path_a))));
        assert!(listed.iter().any(|entry| entry.autosave));
        assert!(listed.iter().any(|entry| !entry.autosave));
        assert_eq!(listed[0].sequence, 2);
        assert_eq!(list_backups_in(&dir, path_other).len(), 1);
        assert_eq!(list_backups_in(&dir, path_b).len(), 1);
        assert!(list_backups_in(&dir, path_a)
            .iter()
            .all(|entry| entry.path.parent() == Some(dir.as_path())));
    }

    #[test]
    fn identical_autosave_contents_are_not_written_again() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("backup");
        let path = Path::new("/songs/Love Fighter/Love Fighter.sm");

        let first = write_backup_in(&dir, path, b"#TITLE:A;", true).unwrap();
        assert!(first.created);
        let skipped = write_backup_in(&dir, path, b"#TITLE:A;", true).unwrap();
        assert!(!skipped.created);
        assert_eq!(first.path, skipped.path);
        assert_eq!(list_backups_in(&dir, path).len(), 1);

        let changed = write_backup_in(&dir, path, b"#TITLE:B;", true).unwrap();
        assert!(changed.created);
        assert_ne!(changed.path, first.path);
        assert_eq!(list_backups_in(&dir, path).len(), 2);
    }
}
