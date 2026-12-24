//! Safe save: temp file in the same directory, fsync, rename, plus an
//! external-change check against the stamp taken at load time.

use crate::document::FileStamp;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

#[derive(Debug)]
pub enum SaveError {
    /// The file on disk is not what we loaded (changed, replaced or deleted).
    ExternalChange,
    Io(io::Error),
}

impl From<io::Error> for SaveError {
    fn from(e: io::Error) -> Self {
        SaveError::Io(e)
    }
}

/// Where a dangling symlink points, so that writing recreates the file, not the link.
fn follow_links(path: &Path) -> std::path::PathBuf {
    let mut p = path.to_path_buf();
    for _ in 0..40 {
        let Ok(to) = fs::read_link(&p) else { break };
        p = p.parent().unwrap_or(Path::new("")).join(to);
    }
    p
}

/// Write `bytes` to `path`. If `expected` is Some, the file on disk must still
/// match it, else `ExternalChange` is returned and nothing is written.
/// Symlinks are resolved so the link itself is kept. Returns the new stamp.
pub fn write_atomic(path: &Path, bytes: &[u8], expected: Option<FileStamp>) -> Result<FileStamp, SaveError> {
    let target = if path.exists() { fs::canonicalize(path)? } else { follow_links(path) };

    if let Some(exp) = expected {
        match FileStamp::of(&target) {
            Ok(now) if now == exp => {}
            _ => return Err(SaveError::ExternalChange),
        }
    }

    let dir = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = target.file_name().ok_or_else(|| io::Error::other("no file name"))?;
    // Cut the name so that the temporary one stays within the 255 bytes a name may have.
    let mut short = name.to_string_lossy().into_owned();
    while short.len() > 200 {
        short.pop();
    }
    let tmp = dir.join(format!(".{short}.ghostmd-{}.tmp", std::process::id()));

    let result = (|| -> io::Result<FileStamp> {
        let mut f: File = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
        f.write_all(bytes)?;
        if let Ok(meta) = fs::metadata(&target) {
            let _ = fs::set_permissions(&tmp, meta.permissions());
        }
        f.sync_all()?;
        // Taken from our own file before it goes into place: looked up afterwards, it
        // could be that of another program's write, which the next save would then replace.
        let stamp = FileStamp::written(&f.metadata()?, bytes)?;
        drop(f);
        fs::rename(&tmp, &target)?;
        if let Ok(d) = File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(stamp)
    })();
    result.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        SaveError::Io(e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ghostmd-save-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn saves_and_keeps_bytes_and_perms() {
        let d = dir("ok");
        let p = d.join("a.md");
        fs::write(&p, "old\r\n").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
        let st = FileStamp::of(&p).unwrap();
        write_atomic(&p, "new \u{e9}\r\nline".as_bytes(), Some(st)).unwrap();
        assert_eq!(fs::read(&p).unwrap(), "new \u{e9}\r\nline".as_bytes());
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o640);
        // no temp files left
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_name_at_the_length_limit_saves() {
        let d = dir("long");
        let p = d.join(format!("{}.md", "n".repeat(252)));
        fs::write(&p, "x").unwrap();
        write_atomic(&p, b"y", Some(FileStamp::of(&p).unwrap())).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"y");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_stamp_of_a_save_is_that_of_the_file() {
        let d = dir("stamp");
        for bytes in [b"text".to_vec(), vec![b'x'; (33 << 20) as usize]] {
            let p = d.join("a.md");
            let st = write_atomic(&p, &bytes, None).unwrap();
            assert_eq!(st, FileStamp::of(&p).unwrap());
        }
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn refuses_a_change_that_keeps_size_and_mtime() {
        let d = dir("same");
        let p = d.join("a.md");
        fs::write(&p, "AAAA").unwrap();
        let st = FileStamp::of(&p).unwrap();
        fs::write(&p, "BBBB").unwrap();
        fs::File::options().write(true).open(&p).unwrap().set_modified(st.mtime).unwrap();
        assert!(matches!(write_atomic(&p, b"mine", Some(st)), Err(SaveError::ExternalChange)));
        assert_eq!(fs::read(&p).unwrap(), b"BBBB");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_dangling_symlink_stays_a_link() {
        let d = dir("dangling");
        let link = d.join("link.md");
        std::os::unix::fs::symlink("real.md", &link).unwrap();
        write_atomic(&link, b"back", None).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(d.join("real.md")).unwrap(), b"back");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn refuses_after_external_change() {
        let d = dir("ext");
        let p = d.join("a.md");
        fs::write(&p, "one").unwrap();
        let st = FileStamp::of(&p).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&p, "two-changed").unwrap();
        assert!(matches!(write_atomic(&p, b"mine", Some(st)), Err(SaveError::ExternalChange)));
        assert_eq!(fs::read(&p).unwrap(), b"two-changed");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn refuses_when_deleted_and_symlink_kept() {
        let d = dir("sym");
        let real = d.join("real.md");
        let link = d.join("link.md");
        fs::write(&real, "x").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let st = FileStamp::of(&link).unwrap();
        write_atomic(&link, b"y", Some(st)).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(&real).unwrap(), b"y");
        let st2 = FileStamp::of(&link).unwrap();
        fs::remove_file(&real).unwrap();
        assert!(matches!(write_atomic(&link, b"z", Some(st2)), Err(SaveError::ExternalChange)));
        fs::remove_dir_all(&d).unwrap();
    }
}
