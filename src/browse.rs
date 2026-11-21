//! Directory listing for the side panel (D-030). Pure file-system logic, no GTK, so
//! it runs on a worker thread and is easy to test.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Entries shown per folder; the rest are summarised as "… N more".
pub const CAP: usize = 2000;
/// Kept in memory while sorting; beyond this a huge folder is only counted.
const HARD_LIMIT: usize = 50_000;

/// Folders never listed: heavy, generated or ignored.
pub const SKIP_DIRS: [&str; 7] = [".git", "node_modules", "target", ".venv", "venv", "__pycache__", ".cache"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// Entries that matched but were cut by the cap.
    pub more: usize,
}

pub fn is_markdown(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["md", "markdown", "mdown"].iter().any(|m| e.eq_ignore_ascii_case(m)))
}

/// Whether an entry is listed: folders unless skipped or hidden, Markdown files unless hidden.
pub fn keep(name: &str, is_dir: bool, show_hidden: bool) -> bool {
    if name.starts_with('.') && !show_hidden {
        return false;
    }
    if is_dir { !SKIP_DIRS.contains(&name) } else { is_markdown(name) }
}

/// Folders first, then by name, ignoring case (exact name breaks ties).
pub fn sort(entries: &mut [Entry]) {
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// List one folder (not recursive). Symlinks are followed to decide file or folder;
/// broken ones are left out. Meant for a worker thread.
pub fn list_dir(dir: &Path, show_hidden: bool, cap: usize) -> io::Result<Listing> {
    let mut found = Vec::new();
    let mut kept = 0usize;
    for item in fs::read_dir(dir)? {
        let Ok(item) = item else { continue };
        let name = item.file_name().to_string_lossy().into_owned();
        let path = item.path();
        let is_dir = match item.file_type() {
            Ok(t) if t.is_symlink() => match fs::metadata(&path) {
                Ok(m) => m.is_dir(),
                Err(_) => continue,
            },
            Ok(t) => t.is_dir(),
            Err(_) => continue,
        };
        if !keep(&name, is_dir, show_hidden) {
            continue;
        }
        kept += 1;
        if found.len() < HARD_LIMIT {
            found.push(Entry { name, path, is_dir });
        }
    }
    sort(&mut found);
    found.truncate(cap);
    let more = kept - found.len();
    Ok(Listing { entries: found, more })
}

/// Entries whose name contains `query`, ignoring case. An empty query matches all.
pub fn filter<'a>(entries: &'a [Entry], query: &str) -> Vec<&'a Entry> {
    let q = query.trim().to_lowercase();
    entries.iter().filter(|e| q.is_empty() || e.name.to_lowercase().contains(&q)).collect()
}

/// `/home/me/notes` as `~/notes` when under `home`.
pub fn display_path(dir: &Path, home: Option<&Path>) -> String {
    if let Some(h) = home {
        if let Ok(rest) = dir.strip_prefix(h) {
            return if rest.as_os_str().is_empty() { "~".into() } else { format!("~/{}", rest.display()) };
        }
    }
    dir.display().to_string()
}

/// A saved root that no longer exists falls back to `$HOME`, then `/`.
pub fn usable_root(saved: Option<&Path>, home: Option<&Path>) -> PathBuf {
    [saved, home]
        .into_iter()
        .flatten()
        .find(|p| p.is_dir())
        .map_or_else(|| PathBuf::from("/"), Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ghostmd-browse-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn names(l: &Listing) -> Vec<String> {
        l.entries.iter().map(|e| if e.is_dir { format!("{}/", e.name) } else { e.name.clone() }).collect()
    }

    #[test]
    fn markdown_extensions() {
        for ok in ["a.md", "A.MD", "a.markdown", "x.mdown", "a.b.md"] {
            assert!(is_markdown(ok), "{ok}");
        }
        for no in ["a.txt", "md", ".md", "a.mdx", "a.md.bak", "a"] {
            // ".md" is a hidden file with no extension in Rust's view
            assert!(!is_markdown(no), "{no}");
        }
    }

    #[test]
    fn keep_rules() {
        assert!(keep("notes", true, false) && keep("a.md", false, false));
        assert!(!keep("a.txt", false, false) && !keep("pic.png", false, false));
        assert!(!keep(".hidden", true, false) && !keep(".a.md", false, false));
        assert!(keep(".hidden", true, true) && keep(".a.md", false, true));
        for s in SKIP_DIRS {
            assert!(!keep(s, true, true), "{s} skipped even with hidden shown");
        }
        assert!(keep("target.md", false, false), "only folders named target are skipped");
        assert!(keep("targets", true, false));
    }

    #[test]
    fn list_filters_sorts_and_skips() {
        let d = tmp("list");
        for dir in ["zeta", "Alpha", "beta", ".hidden", ".git", "node_modules", "target", "venv", "__pycache__", ".venv", ".cache"] {
            fs::create_dir(d.join(dir)).unwrap();
        }
        for f in ["b.md", "A.md", "c.markdown", "d.mdown", "e.txt", "f.rs", ".h.md", "Zed.MD"] {
            fs::write(d.join(f), "x").unwrap();
        }
        let l = list_dir(&d, false, CAP).unwrap();
        assert_eq!(names(&l), ["Alpha/", "beta/", "zeta/", "A.md", "b.md", "c.markdown", "d.mdown", "Zed.MD"]);
        assert_eq!(l.more, 0);
        let l = list_dir(&d, true, CAP).unwrap();
        assert_eq!(names(&l), [".hidden/", "Alpha/", "beta/", "zeta/", ".h.md", "A.md", "b.md", "c.markdown", "d.mdown", "Zed.MD"]);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn symlinks_are_followed_and_broken_ones_skipped() {
        let d = tmp("links");
        fs::create_dir(d.join("real")).unwrap();
        fs::write(d.join("real/n.md"), "x").unwrap();
        std::os::unix::fs::symlink(d.join("real"), d.join("dirlink")).unwrap();
        std::os::unix::fs::symlink(d.join("real/n.md"), d.join("filelink.md")).unwrap();
        std::os::unix::fs::symlink(d.join("nowhere"), d.join("broken.md")).unwrap();
        let l = list_dir(&d, false, CAP).unwrap();
        assert_eq!(names(&l), ["dirlink/", "real/", "filelink.md"]);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn large_folder_is_capped_and_counted() {
        let d = tmp("big");
        for i in 0..25 {
            fs::write(d.join(format!("n{i:02}.md")), "").unwrap();
        }
        fs::create_dir(d.join("sub")).unwrap();
        let l = list_dir(&d, false, 10).unwrap();
        assert_eq!(l.entries.len(), 10);
        assert_eq!(l.more, 16, "26 entries, 10 shown");
        assert_eq!(l.entries[0].name, "sub", "folders stay first under the cap");
        assert_eq!(l.entries[9].name, "n08.md");
        let all = list_dir(&d, false, CAP).unwrap();
        assert_eq!((all.entries.len(), all.more), (26, 0));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn cap_is_about_two_thousand() {
        assert_eq!(CAP, 2000);
        let d = tmp("cap");
        for i in 0..CAP + 37 {
            fs::write(d.join(format!("{i:05}.md")), "").unwrap();
        }
        let l = list_dir(&d, false, CAP).unwrap();
        assert_eq!((l.entries.len(), l.more), (CAP, 37));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn errors_are_returned_not_panics() {
        assert!(list_dir(Path::new("/definitely/not/here"), false, CAP).is_err());
        let d = tmp("file");
        fs::write(d.join("f.md"), "").unwrap();
        assert!(list_dir(&d.join("f.md"), false, CAP).is_err());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn filter_by_name() {
        let e = |n: &str, d| Entry { name: n.into(), path: PathBuf::from(n), is_dir: d };
        let v = vec![e("Notes", true), e("todo.md", false), e("NOTES.md", false), e("plan.md", false)];
        let hit = |q: &str| filter(&v, q).iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        assert_eq!(hit("notes"), ["Notes", "NOTES.md"]);
        assert_eq!(hit("  PLAN "), ["plan.md"]);
        assert_eq!(hit("").len(), 4);
        assert!(hit("zzz").is_empty());
    }

    #[test]
    fn path_helpers() {
        let home = Path::new("/home/me");
        assert_eq!(display_path(Path::new("/home/me"), Some(home)), "~");
        assert_eq!(display_path(Path::new("/home/me/a/b"), Some(home)), "~/a/b");
        assert_eq!(display_path(Path::new("/etc"), Some(home)), "/etc");
        assert_eq!(display_path(Path::new("/home/mex"), Some(home)), "/home/mex");
        let d = tmp("root");
        assert_eq!(usable_root(Some(&d), Some(home)), d);
        assert_eq!(usable_root(Some(Path::new("/gone/x")), Some(&d)), d);
        assert_eq!(usable_root(None, None), PathBuf::from("/"));
        fs::remove_dir_all(&d).unwrap();
    }
}
