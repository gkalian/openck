//! Atomic file save with a backup (ADR-0006, docs/ck/ck-bugs.md: corruption on save).
//!
//! Order: data is written to a temporary file next to the target and flushed to disk; then
//! the old file is copied to the backup folder; then the temporary file is renamed over the target.
//! A crash at any step leaves either the old file or the new one, never half of one.

use openck_lang::pick;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::Result;

/// Where and how many backups to keep.
#[derive(Clone, Debug)]
pub struct Backups {
    pub dir: PathBuf,
    /// How many latest copies of one file to keep (0 means do not delete old ones).
    pub keep: usize,
}

impl Backups {
    /// Copy a file that is about to go. Returns the path of the copy.
    pub fn copy(&self, path: &Path) -> Result<PathBuf> {
        let name = path.file_name().ok_or_else(|| std::io::Error::other(pick("a path without a file name",
            "путь без имени файла")))?;
        make_backup(path, &name.to_string_lossy(), self)
    }
}

/// Write `data` to `path` atomically. If the file already existed and `backups` is set, first save
/// its copy `<name>.<YYYYMMDD-hhmmss>Z.bak` (UTC time). Returns the path of the created backup.
pub fn save_atomic(path: &Path, data: &[u8], backups: Option<&Backups>) -> Result<Option<PathBuf>> {
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other(pick("a path without a file name", "путь без имени файла")))?
        .to_string_lossy()
        .into_owned();
    let dir = path.parent().unwrap_or(Path::new("."));
    let tmp = dir.join(format!("{name}.openck-tmp"));

    let res = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);

        let backup = match backups {
            Some(b) if path.exists() => Some(make_backup(path, &name, b)?),
            _ => None,
        };
        // On Windows std::fs::rename = MoveFileExW(MOVEFILE_REPLACE_EXISTING): the replacement is atomic
        // within a volume, and the temporary file is in the same folder.
        fs::rename(&tmp, path)?;
        Ok(backup)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

fn make_backup(path: &Path, name: &str, b: &Backups) -> Result<PathBuf> {
    fs::create_dir_all(&b.dir)?;
    let stamp = utc_stamp(SystemTime::now());
    let mut target = b.dir.join(format!("{name}.{stamp}.bak"));
    let mut n = 1;
    while target.exists() {
        target = b.dir.join(format!("{name}.{stamp}-{n}.bak"));
        n += 1;
    }
    fs::copy(path, &target)?;
    if b.keep > 0 {
        prune(&b.dir, name, b.keep)?;
    }
    Ok(target)
}

/// Remove old backups of `name`, keeping the latest `keep` (names sort by time).
fn prune(dir: &Path, name: &str, keep: usize) -> Result<()> {
    let prefix = format!("{name}.");
    let mut found: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.len() > prefix.len()
                    && n[..prefix.len()].eq_ignore_ascii_case(&prefix)
                    && n.ends_with(".bak")
                    && n.as_bytes()[prefix.len()].is_ascii_digit()
            })
        })
        .collect();
    // "…Z.bak" is older than "…Z-1.bak" (a repeat in the same second), but string order says the opposite:
    // sort by (time, repeat number).
    let key = |p: &PathBuf| {
        let n = p.file_name().unwrap().to_string_lossy();
        let rest = n[prefix.len()..].trim_end_matches(".bak").to_owned();
        match rest.split_once("Z-") {
            Some((stamp, k)) => (stamp.to_owned(), k.parse::<u32>().unwrap_or(0)),
            None => (rest.trim_end_matches('Z').to_owned(), 0),
        }
    };
    found.sort_by_cached_key(key);
    let excess = found.len().saturating_sub(keep);
    for p in &found[..excess] {
        fs::remove_file(p)?;
    }
    Ok(())
}

/// `YYYYMMDD-hhmmssZ` in UTC.
fn utc_stamp(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let (y, m, d) = civil_from_days(days as i64);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}Z",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

/// Days since 1970-01-01 → (year, month, day); Howard Hinnant's `civil_from_days` algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + (m <= 2) as i64;
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("openck-save-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn stamp_is_utc_calendar() {
        assert_eq!(utc_stamp(UNIX_EPOCH), "19700101-000000Z");
        // 2024-02-29 13:45:07 UTC
        let t = UNIX_EPOCH + Duration::from_secs(1_709_214_307);
        assert_eq!(utc_stamp(t), "20240229-134507Z");
    }

    #[test]
    fn save_replaces_and_keeps_backups() {
        let d = temp_dir("bk");
        let file = d.join("Test.esp");
        let b = Backups {
            dir: d.join("Backups"),
            keep: 2,
        };
        assert_eq!(save_atomic(&file, b"one", Some(&b)).unwrap(), None);
        for v in [b"two", b"thr", b"fou"] {
            let bk = save_atomic(&file, v, Some(&b)).unwrap().unwrap();
            assert!(bk.exists());
        }
        assert_eq!(fs::read(&file).unwrap(), b"fou");
        let mut kept: Vec<Vec<u8>> = fs::read_dir(&b.dir)
            .unwrap()
            .map(|e| fs::read(e.unwrap().path()).unwrap())
            .collect();
        kept.sort();
        assert_eq!(kept, [b"thr".to_vec(), b"two".to_vec()]);
        // no temporary files left
        assert!(!d.join("Test.esp.openck-tmp").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn failed_save_leaves_original() {
        let d = temp_dir("fail");
        let file = d.join("Keep.esp");
        fs::write(&file, b"orig").unwrap();
        // the backup folder is an existing file: create_dir_all fails before the replacement
        let blocker = d.join("notadir");
        fs::write(&blocker, b"").unwrap();
        let b = Backups {
            dir: blocker,
            keep: 0,
        };
        assert!(save_atomic(&file, b"new", Some(&b)).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"orig");
        assert!(!d.join("Keep.esp.openck-tmp").exists());
        fs::remove_dir_all(&d).unwrap();
    }
}
