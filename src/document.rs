//! Document model: what file is open, how it was read, and the on-disk stamp
//! used to detect external changes. No GTK types here.

use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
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
    /// Of the content: a write can keep size and mtime. None if it cannot be read.
    pub hash: Option<u64>,
}

impl FileStamp {
    pub fn of(path: &Path) -> io::Result<FileStamp> {
        let m = fs::metadata(path)?; // follows symlinks
        let hash = read_regular(path, MAX_DOC).ok().map(|(_, b)| content_hash(&b));
        Ok(FileStamp { mtime: m.modified()?, size: m.len(), ino: m.ino(), hash })
    }
}

impl FileStamp {
    /// The stamp of a file just written with `bytes`; the same as `of` would give.
    pub fn written(m: &fs::Metadata, bytes: &[u8]) -> io::Result<FileStamp> {
        let hash = (bytes.len() as u64 <= MAX_DOC).then(|| content_hash(bytes));
        Ok(FileStamp { mtime: m.modified()?, size: m.len(), ino: m.ino(), hash })
    }
}

/// Largest document opened; far beyond what the views can show comfortably.
pub const MAX_DOC: u64 = 32 << 20;

fn content_hash(b: &[u8]) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut h = DefaultHasher::new();
    h.write(b);
    h.finish()
}

/// Read a whole regular file of at most `max` bytes. A pipe or device would block or
/// never end, so it is refused (O_NONBLOCK keeps even the open from waiting).
pub fn read_regular(path: &Path, max: u64) -> io::Result<(fs::Metadata, Vec<u8>)> {
    const O_NONBLOCK: i32 = 0o4000;
    let f = fs::OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(path)?;
    let meta = f.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    let mut bytes = Vec::new();
    f.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(io::Error::other("file is too large"));
    }
    Ok((meta, bytes))
}

/// Absolute form of `path` with `.` and `..` removed (lexically; symlinks are kept, so
/// the title and the status line show the name the user opened). Used to tell whether
/// two paths name the same open document.
pub fn normal_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => { out.pop(); }
            other => out.push(other),
        }
    }
    out
}

/// `read_regular` for settings and other text files.
pub fn read_text(path: &Path, max: u64) -> io::Result<String> {
    String::from_utf8(read_regular(path, max)?.1).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub struct Document {
    pub path: Option<PathBuf>,
    /// Stamp of the file as last loaded or saved; None for a new document.
    pub stamp: Option<FileStamp>,
    /// True when the buffer cannot hold the file exactly: shown lossily, never saved.
    pub read_only: bool,
    /// Why, when `read_only`.
    pub why: &'static str,
}

impl Document {
    pub fn empty() -> Document {
        Document { path: None, stamp: None, read_only: false, why: "" }
    }

    /// Read a file without touching it (no writes, no metadata changes).
    /// Returns the document and the text to display.
    pub fn load(path: &Path) -> io::Result<(Document, String)> {
        let (m, bytes) = read_regular(path, MAX_DOC)?;
        let stamp = FileStamp { mtime: m.modified()?, size: m.len(), ino: m.ino(), hash: Some(content_hash(&bytes)) };
        let (mut text, mut why) = match String::from_utf8(bytes) {
            Ok(s) => (s, ""),
            Err(e) => (String::from_utf8_lossy(e.as_bytes()).into_owned(), "not UTF-8"),
        };
        // GtkTextBuffer ends a string at NUL.
        if text.contains('\0') {
            text = text.replace('\0', "\u{fffd}");
            why = "has NUL bytes";
        }
        let doc = Document {
            path: Some(path.to_path_buf()),
            stamp: Some(stamp),
            read_only: !why.is_empty(),
            why,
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

    #[test]
    fn a_nul_byte_opens_read_only() {
        // GtkTextBuffer cannot hold NUL: the buffer stayed empty and a save emptied the file.
        let p = tmp("nul.md");
        fs::write(&p, b"# t\nbefore\0after\n").unwrap();
        let (doc, text) = Document::load(&p).unwrap();
        assert!(doc.read_only);
        assert!(!text.contains('\0') && text.contains("before") && text.contains("after"));
        fs::remove_file(&p).unwrap();
    }

    #[test]
    fn pipes_devices_and_huge_files_are_refused() {
        let fifo = tmp("fifo.md");
        assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
        let huge = tmp("huge.md");
        fs::File::create(&huge).unwrap().set_len(40 << 20).unwrap();
        for p in [fifo.clone(), huge.clone(), PathBuf::from("/dev/null")] {
            let (tx, rx) = std::sync::mpsc::channel();
            let q = p.clone();
            std::thread::spawn(move || tx.send(Document::load(&q).is_err()));
            let refused = rx.recv_timeout(std::time::Duration::from_secs(5));
            assert_eq!(refused, Ok(true), "{}", p.display());
        }
        fs::remove_file(&fifo).unwrap();
        fs::remove_file(&huge).unwrap();
    }

    #[test]
    fn normal_path_removes_dots() {
        assert_eq!(normal_path(Path::new("/a/b/../c/./d.md")), PathBuf::from("/a/c/d.md"));
        assert_eq!(normal_path(Path::new("/../x.md")), PathBuf::from("/x.md"));
        assert!(normal_path(Path::new("rel.md")).is_absolute());
    }
}
