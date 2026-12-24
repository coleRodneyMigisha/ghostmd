//! Command line parsing (no GTK).

use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Cli {
    pub version: bool,
    pub help: bool,
    /// Debug aid: print start-up timings and quit after the first paint.
    pub measure: bool,
    /// Start in edit mode.
    pub edit: bool,
    /// Always open a separate window (and a separate process), never the running ghostmd.
    pub new_window: bool,
    /// Files in the order given; each opens in its own split.
    pub files: Vec<PathBuf>,
}

use gtk4::prelude::FileExt;

fn to_path(arg: OsString) -> PathBuf {
    // File managers and launchers may pass file:// URIs.
    if let Some(uri) = arg.to_str().filter(|a| a.starts_with("file://")) {
        if let Some(p) = gtk4::gio::File::for_uri(uri).path() {
            return p;
        }
    }
    PathBuf::from(arg)
}

/// `args` excludes the program name. Each element is one path, so spaces need no care.
/// Names need not be UTF-8. After `--` everything is a file name. Unknown `--options`
/// are ignored.
pub fn parse<I>(args: I) -> Cli
where
    I: IntoIterator,
    I::Item: Into<OsString>,
{
    let mut cli = Cli::default();
    let mut only_files = false;
    for a in args {
        let a: OsString = a.into();
        if only_files || !a.as_encoded_bytes().starts_with(b"-") || a == "-" {
            cli.files.push(to_path(a));
            continue;
        }
        match a.to_str().unwrap_or("") {
            "--" => only_files = true,
            "--version" | "-V" => cli.version = true,
            "--help" | "-h" => cli.help = true,
            "--measure" => cli.measure = true,
            "--edit" => cli.edit = true,
            "--new-window" => cli.new_window = true,
            _ => {}
        }
    }
    cli
}

pub const HELP: &str = "ghostmd - a quiet Markdown viewer and editor

Usage: ghostmd [--edit] [--new-window] [FILE...]

Opens each FILE in its own split. If ghostmd is already running, the files open
there, to the right of the focused pane (a file already open just gets the focus);
a window holds at most 9 panes, then a new window opens. Ctrl+E toggles reading
and editing, Ctrl+O opens, Ctrl+S saves, Ctrl+Shift+O / Ctrl+Shift+E split,
Ctrl+Shift+W closes a pane, Ctrl+Q closes the window.

Options:
  --edit        open the files in edit mode
  --new-window  a separate window and process, not the running ghostmd
  -V, --version
  -h, --help
";

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Cli {
        parse(a.iter().map(|s| s.to_string()))
    }

    #[test]
    fn zero_one_many_files() {
        assert!(p(&[]).files.is_empty());
        assert_eq!(p(&["a.md"]).files, vec![PathBuf::from("a.md")]);
        assert_eq!(p(&["a.md", "b.md", "c.md"]).files.len(), 3);
    }

    #[test]
    fn spaces_and_dashes_in_names() {
        assert_eq!(p(&["my notes/day one.md"]).files, vec![PathBuf::from("my notes/day one.md")]);
        assert_eq!(p(&["--", "--weird.md"]).files, vec![PathBuf::from("--weird.md")]);
        assert_eq!(p(&["--edit", "a b.md"]).files, vec![PathBuf::from("a b.md")]);
    }

    #[test]
    fn flags() {
        assert!(p(&["--version"]).version && p(&["-V"]).version);
        assert!(p(&["--help"]).help);
        let c = p(&["--edit", "--measure", "--unknown", "--new-window", "x.md"]);
        assert!(c.edit && c.measure && c.new_window);
        assert_eq!(c.files, vec![PathBuf::from("x.md")]);
    }

    #[test]
    fn a_name_that_is_not_utf8_is_kept_as_it_is() {
        use std::os::unix::ffi::OsStringExt;
        let raw = std::ffi::OsString::from_vec(b"caf\xe9.md".to_vec());
        let c = parse([std::ffi::OsString::from("--edit"), raw.clone()]);
        assert!(c.edit);
        assert_eq!(c.files, vec![PathBuf::from(raw)]);
    }

    #[test]
    fn file_uris_are_decoded() {
        assert_eq!(p(&["file:///tmp/a%20b.md"]).files, vec![PathBuf::from("/tmp/a b.md")]);
    }
}
