//! The saved layout file: crash-safe writes, one previous-good backup, and setting unreadable files aside.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// Write atomically: temp file, flushed to disk, then renamed over the old one.
pub fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    let tmp = sibling(path, ".tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

/// Keep `path` as `<name>.bak`. Call only once it has loaded successfully, so the backup is always a good one.
pub fn backup(path: &Path) -> io::Result<()> {
    write(&sibling(path, ".bak"), &std::fs::read(path)?)
}

/// Copy a file that couldn't be loaded to a new, timestamped `<name>.<time>.bad` and return that path.
/// Never replaces an earlier copy.
pub fn preserve(path: &Path) -> io::Result<PathBuf> {
    let data = std::fs::read(path)?;
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut n = 0;
    loop {
        let suffix = if n == 0 { format!(".{secs}.bad") } else { format!(".{secs}-{n}.bad") };
        let dest = sibling(path, &suffix);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&dest) {
            Ok(mut f) => { f.write_all(&data)?; f.sync_all()?; return Ok(dest); }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_backs_up_and_preserves_without_overwriting() {
        let dir = std::env::temp_dir().join(format!("rr-layout-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("layout.json");
        write(&p, b"good").unwrap();
        backup(&p).unwrap();
        write(&p, b"broken").unwrap();
        let (a, b) = (preserve(&p).unwrap(), preserve(&p).unwrap());
        assert_ne!(a, b);
        assert_eq!(std::fs::read(&a).unwrap(), b"broken");
        assert_eq!(std::fs::read(&p).unwrap(), b"broken", "the original stays where it is");
        assert_eq!(std::fs::read(dir.join("layout.json.bak")).unwrap(), b"good");
        assert!(preserve(&dir.join("missing.json")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
