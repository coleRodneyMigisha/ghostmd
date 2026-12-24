//! File watching: `notify` events on a background thread, debounced, then a
//! plain callback. The callback runs on the watcher thread; GTK code must only
//! forward a message to the main loop (see `Pane::arm_watcher`).

use notify::{RecursiveMode, Watcher};
use std::ffi::OsString;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Coalesces bursts of events into one firing after a quiet period.
#[derive(Debug)]
pub struct Debouncer {
    quiet: Duration,
    first: Option<Instant>,
    last: Option<Instant>,
}

impl Debouncer {
    pub fn new(quiet: Duration) -> Self {
        Debouncer { quiet, first: None, last: None }
    }

    pub fn event(&mut self, now: Instant) {
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    /// When the pending burst will be ready, if there is one: after a quiet period, or
    /// eight of them after it began, so that writes without pause cannot put it off.
    pub fn deadline(&self) -> Option<Instant> {
        Some((self.last? + self.quiet).min(self.first? + self.quiet * 8))
    }

    /// True once, when a pending burst has been quiet long enough.
    pub fn fire(&mut self, now: Instant) -> bool {
        match self.deadline() {
            Some(d) if now >= d => {
                (self.first, self.last) = (None, None);
                true
            }
            _ => false,
        }
    }
}

/// Thread that turns raw events into one callback per quiet period; it ends when
/// the sending side (the watcher) is dropped.
fn spawn_debounced(rx: mpsc::Receiver<()>, quiet: Duration, on_change: impl Fn() + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new().name("ghostmd-watch".into()).spawn(move || {
        let mut deb = Debouncer::new(quiet);
        loop {
            let got = match deb.deadline() {
                Some(d) => rx.recv_timeout(d.saturating_duration_since(Instant::now())),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match got {
                Ok(()) => deb.event(Instant::now()),
                Err(RecvTimeoutError::Timeout) => {
                    if deb.fire(Instant::now()) {
                        on_change();
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    })?;
    Ok(())
}

/// Watches one directory for entries being added, removed or renamed (not for
/// content changes, which do not alter a listing). Non-recursive, debounced.
pub struct DirWatcher {
    _watcher: notify::RecommendedWatcher,
}

impl DirWatcher {
    pub fn new(dir: &Path, quiet: Duration, on_change: impl Fn() + Send + 'static) -> notify::Result<DirWatcher> {
        let (tx, rx) = mpsc::channel::<()>();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            use notify::event::{EventKind, ModifyKind};
            if let Ok(ev) = res {
                if matches!(ev.kind, EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))) {
                    let _ = tx.send(());
                }
            }
        })?;
        watcher.watch(dir, RecursiveMode::NonRecursive)?;
        spawn_debounced(rx, quiet, on_change)?;
        Ok(DirWatcher { _watcher: watcher })
    }
}

/// Watches the directories containing `path` (and its symlink target) so that
/// atomic saves (rename over the file), deletes and moves are all seen.
pub struct FileWatcher {
    _watcher: notify::RecommendedWatcher,
}

impl FileWatcher {
    pub fn new(path: &Path, quiet: Duration, on_change: impl Fn() + Send + 'static) -> notify::Result<FileWatcher> {
        let mut names: Vec<OsString> = Vec::new();
        let mut dirs = Vec::new();
        let mut add = |p: &Path| {
            if let Some(n) = p.file_name() {
                names.push(n.to_os_string());
            }
            let d = p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
            let d = d.to_path_buf();
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        };
        add(path);
        if let Ok(real) = std::fs::canonicalize(path) {
            add(&real);
        }

        let (tx, rx) = mpsc::channel::<()>();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res {
                if matches!(ev.kind, notify::EventKind::Access(_)) {
                    return;
                }
                if ev.paths.iter().any(|p| p.file_name().is_some_and(|n| names.iter().any(|m| m == n))) {
                    let _ = tx.send(());
                }
            }
        })?;
        let mut armed = 0;
        let mut last_err = None;
        for d in &dirs {
            match watcher.watch(d, RecursiveMode::NonRecursive) {
                Ok(()) => armed += 1,
                Err(e) => last_err = Some(e),
            }
        }
        if armed == 0 {
            if let Some(e) = last_err {
                return Err(e);
            }
        }

        spawn_debounced(rx, quiet, on_change)?;
        Ok(FileWatcher { _watcher: watcher })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn debouncer_coalesces_a_burst() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(Duration::from_millis(100));
        assert!(!d.fire(t0));
        d.event(t0);
        d.event(t0 + Duration::from_millis(60));
        d.event(t0 + Duration::from_millis(120));
        assert!(!d.fire(t0 + Duration::from_millis(200)), "still inside the quiet window");
        assert_eq!(d.deadline(), Some(t0 + Duration::from_millis(220)));
        assert!(d.fire(t0 + Duration::from_millis(220)));
        assert!(!d.fire(t0 + Duration::from_millis(500)), "fires once per burst");
        assert_eq!(d.deadline(), None);
    }

    #[test]
    fn a_file_written_without_pause_still_fires() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(Duration::from_millis(150));
        let fired = (0..100).any(|i| {
            let now = t0 + Duration::from_millis(100 * i);
            let ready = d.fire(now);
            d.event(now);
            ready
        });
        assert!(fired);
    }

    #[test]
    fn dir_watcher_sees_adds_removes_and_renames_once_per_burst() {
        let d = tmpdir("dir");
        let (tx, rx) = mpsc::channel();
        let _w = DirWatcher::new(&d, Duration::from_millis(120), move || {
            let _ = tx.send(());
        })
        .unwrap();
        for i in 0..4 {
            fs::write(d.join(format!("n{i}.md")), "x").unwrap();
        }
        assert!(rx.recv_timeout(Duration::from_secs(1)).is_ok(), "create seen");
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err(), "one callback per burst");
        fs::write(d.join("n0.md"), "changed content").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err(), "content changes are not listing changes");
        fs::rename(d.join("n1.md"), d.join("m1.md")).unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(1)).is_ok(), "rename seen");
        fs::remove_file(d.join("n2.md")).unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(1)).is_ok(), "remove seen");
        fs::remove_dir_all(&d).unwrap();
    }

    fn tmpdir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ghostmd-watch-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn real_events_are_debounced_and_filtered() {
        let d = tmpdir("real");
        let f = d.join("a.md");
        fs::write(&f, "x").unwrap();
        let (tx, rx) = mpsc::channel();
        let _w = FileWatcher::new(&f, Duration::from_millis(150), move || {
            let _ = tx.send(Instant::now());
        })
        .unwrap();

        // unrelated file: no callback
        fs::write(d.join("other.md"), "y").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());

        // a burst of writes: exactly one callback, within a second
        let start = Instant::now();
        for i in 0..5 {
            fs::write(&f, format!("v{i}")).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        let fired = rx.recv_timeout(Duration::from_secs(1)).expect("callback within 1 s");
        assert!(fired.duration_since(start) < Duration::from_secs(1));
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err(), "burst gave one callback");

        // delete and atomic-style replace are seen too
        fs::remove_file(&f).unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(1)).is_ok(), "delete seen");
        fs::write(d.join("tmp"), "z").unwrap();
        fs::rename(d.join("tmp"), &f).unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(1)).is_ok(), "rename-over seen");
        fs::remove_dir_all(&d).unwrap();
    }
}
