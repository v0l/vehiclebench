use std::fs;
use std::path::Path;

pub const DEFAULT_MAX_BYTES: u64 = 4 * 1024 * 1024;
pub const DEFAULT_MAX_FILES: u64 = 5;

pub fn roll(path: &Path, keep: u64) -> std::io::Result<()> {
    let keep = keep.max(1);
    let last = rotated(path, keep);
    if last.exists() {
        let _ = fs::remove_file(&last);
    }
    for index in (1..keep).rev() {
        let from = rotated(path, index);
        if from.exists() {
            let _ = fs::rename(&from, rotated(path, index + 1));
        }
    }
    let _ = fs::rename(path, rotated(path, 1));
    Ok(())
}

fn rotated(path: &Path, index: u64) -> std::path::PathBuf {
    let name = format!(
        "{}.{}",
        path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "vehiclebench.log".to_string()),
        index
    );
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_file_is_dropped_when_the_count_is_reached() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("vehiclebench.log");
        fs::write(&log, b"new").unwrap();
        roll(&log, 3).unwrap();
        assert_eq!(fs::read(rotated(&log, 1)).unwrap(), b"new");
        for index in 2..=3 {
            assert!(!rotated(&log, index).exists());
        }
        fs::write(&log, b"b").unwrap();
        roll(&log, 3).unwrap();
        assert_eq!(fs::read(rotated(&log, 2)).unwrap(), b"new");
        assert_eq!(fs::read(rotated(&log, 1)).unwrap(), b"b");
        fs::write(&log, b"c").unwrap();
        roll(&log, 3).unwrap();
        assert_eq!(fs::read(rotated(&log, 3)).unwrap(), b"new");
        assert!(!rotated(&log, 4).exists());
    }
}