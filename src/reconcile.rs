//! What to do when the file on disk may have changed (no GTK).

use crate::document::FileStamp;
use std::path::Path;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Disk {
    Same,
    Changed,
    Missing,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Action {
    Nothing,
    /// Buffer is clean: reload silently, keeping the scroll position.
    AutoReload,
    /// Buffer has edits: show the non-modal Reload / Keep mine bar.
    AskReload,
    /// File was deleted or moved away.
    MarkMissing,
}

/// Compare the file with the stamp taken at load or save time.
/// `was_missing`: a reappearing file counts as changed even if the stamp matches.
pub fn probe(path: &Path, stamp: Option<FileStamp>, was_missing: bool) -> Disk {
    match FileStamp::of(path) {
        Err(_) => Disk::Missing,
        Ok(now) => {
            if was_missing || Some(now) != stamp {
                Disk::Changed
            } else {
                Disk::Same
            }
        }
    }
}

pub fn decide(dirty: bool, disk: Disk, already_missing: bool, bar_shown: bool) -> Action {
    match disk {
        Disk::Same => Action::Nothing,
        Disk::Missing if already_missing => Action::Nothing,
        Disk::Missing => Action::MarkMissing,
        Disk::Changed if !dirty => Action::AutoReload,
        Disk::Changed if bar_shown => Action::Nothing,
        Disk::Changed => Action::AskReload,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn decisions() {
        assert_eq!(decide(false, Disk::Same, false, false), Action::Nothing);
        assert_eq!(decide(false, Disk::Changed, false, false), Action::AutoReload);
        assert_eq!(decide(true, Disk::Changed, false, false), Action::AskReload);
        assert_eq!(decide(true, Disk::Changed, false, true), Action::Nothing);
        assert_eq!(decide(true, Disk::Missing, false, false), Action::MarkMissing);
        assert_eq!(decide(false, Disk::Missing, false, false), Action::MarkMissing);
        assert_eq!(decide(false, Disk::Missing, true, false), Action::Nothing);
    }

    #[test]
    fn probe_sees_change_missing_and_return() {
        let p = std::env::temp_dir().join(format!("ghostmd-rec-{}.md", std::process::id()));
        fs::write(&p, "a").unwrap();
        let st = FileStamp::of(&p).ok();
        assert_eq!(probe(&p, st, false), Disk::Same);
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&p, "bb").unwrap();
        assert_eq!(probe(&p, st, false), Disk::Changed);
        let st2 = FileStamp::of(&p).ok();
        assert_eq!(probe(&p, st2, true), Disk::Changed, "reappearing file");
        fs::remove_file(&p).unwrap();
        assert_eq!(probe(&p, st2, false), Disk::Missing);
    }
}
