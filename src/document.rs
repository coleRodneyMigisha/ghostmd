//! Document model: what file is open, how it was read, and the on-disk stamp
//! used to detect external changes. No GTK types here.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Read,
    Edit,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Read => "READ",
            Mode::Edit => "EDIT",
        }
    }
}

/// Identity of a file on disk at one moment. Compared before a save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub mtime: SystemTime,
    pub size: u64,
    pub ino: u64,
}

impl FileStamp {
    pub fn of(path: &Path) -> io::Result<FileStamp> {
        let m = fs::metadata(path)?; // follows symlinks
        Ok(FileStamp { mtime: m.modified()?, size: m.len(), ino: m.ino() })
    }
}

pub struct Document {
    pub path: Option<PathBuf>,
    pub mode: Mode,
    /// Stamp of the file as last loaded or saved; None for a new document.
    pub stamp: Option<FileStamp>,
    /// True when the file was not valid UTF-8: shown lossily, never saved.
    pub read_only: bool,
}

impl Document {
    pub fn empty() -> Document {
        Document { path: None, mode: Mode::Read, stamp: None, read_only: false }
    }

    /// Read a file without touching it (no writes, no metadata changes).
    /// Returns the document and the text to display.
    pub fn load(path: &Path) -> io::Result<(Document, String)> {
        let stamp = FileStamp::of(path)?;
        let bytes = fs::read(path)?;
        let (text, read_only) = match String::from_utf8(bytes) {
            Ok(s) => (s, false),
            Err(e) => (String::from_utf8_lossy(e.as_bytes()).into_owned(), true),
        };
        let doc = Document {
            path: Some(path.to_path_buf()),
            mode: Mode::Read,
            stamp: Some(stamp),
            read_only,
        };
        Ok((doc, text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ghostmd-test-{}-{name}", std::process::id()));
        let _ = fs::remove_file(&d);
        d
    }

    #[test]
    fn open_does_not_change_mtime() {
        let p = tmp("mtime.md");
        fs::write(&p, "# hi\n").unwrap();
        let before = fs::metadata(&p).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let (doc, text) = Document::load(&p).unwrap();
        let after = fs::metadata(&p).unwrap().modified().unwrap();
        assert_eq!(before, after);
        assert_eq!(text, "# hi\n");
        assert!(!doc.read_only);
        fs::remove_file(&p).unwrap();
    }

    #[test]
    fn non_utf8_is_read_only() {
        let p = tmp("bin.md");
        fs::write(&p, [0x68, 0x69, 0xff, 0xfe, 0x0a]).unwrap();
        let (doc, _) = Document::load(&p).unwrap();
        assert!(doc.read_only);
        fs::remove_file(&p).unwrap();
    }
}
