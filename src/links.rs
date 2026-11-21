//! Link resolution (no GTK): decides what a click on a link should do.

use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub enum Link {
    /// A Markdown file: open it in ghostmd.
    Markdown(PathBuf),
    /// Any other local file: hand to the default application.
    File(PathBuf),
    /// http, https, mailto, ...: hand to the default application.
    External(String),
    /// `#heading` inside the same document.
    Anchor(String),
    Nothing,
}

fn has_scheme(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    for c in chars {
        if c == ':' {
            return true;
        }
        if !(c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')) {
            return false;
        }
    }
    false
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_markdown(p: &Path) -> bool {
    matches!(
        p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
        Some("md" | "markdown" | "mdown" | "mkd")
    )
}

fn classify_path(p: PathBuf) -> Link {
    if is_markdown(&p) { Link::Markdown(p) } else { Link::File(p) }
}

/// `base_dir` is the directory of the document that contains the link.
pub fn resolve(base_dir: Option<&Path>, dest: &str) -> Link {
    let dest = dest.trim();
    if dest.is_empty() {
        return Link::Nothing;
    }
    if let Some(a) = dest.strip_prefix('#') {
        return if a.is_empty() { Link::Nothing } else { Link::Anchor(a.to_string()) };
    }
    if let Some(rest) = dest.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        let rest = rest.split('#').next().unwrap_or("");
        return classify_path(PathBuf::from(percent_decode(rest)));
    }
    if has_scheme(dest) {
        return Link::External(dest.to_string());
    }
    let no_frag = dest.split('#').next().unwrap_or("");
    if no_frag.is_empty() {
        return Link::Nothing;
    }
    let rel = PathBuf::from(percent_decode(no_frag));
    let full = if rel.is_absolute() {
        rel
    } else {
        match base_dir {
            Some(b) => b.join(rel),
            None => rel,
        }
    };
    classify_path(full)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(d: &str) -> Link {
        resolve(Some(Path::new("/docs/notes")), d)
    }

    #[test]
    fn relative_markdown_opens_in_app() {
        assert_eq!(r("other.md"), Link::Markdown("/docs/notes/other.md".into()));
        assert_eq!(r("../a/B.MD#sec"), Link::Markdown("/docs/notes/../a/B.MD".into()));
        assert_eq!(r("my%20file.md"), Link::Markdown("/docs/notes/my file.md".into()));
        assert_eq!(r("/abs/x.markdown"), Link::Markdown("/abs/x.markdown".into()));
    }

    #[test]
    fn other_files_and_urls_go_to_default_handler() {
        assert_eq!(r("pic.png"), Link::File("/docs/notes/pic.png".into()));
        assert_eq!(r("https://example.com/a.md"), Link::External("https://example.com/a.md".into()));
        assert_eq!(r("mailto:a@b.c"), Link::External("mailto:a@b.c".into()));
        assert_eq!(r("file:///tmp/x%20y.md"), Link::Markdown("/tmp/x y.md".into()));
    }

    #[test]
    fn anchors_and_empty() {
        assert_eq!(r("#intro"), Link::Anchor("intro".into()));
        assert_eq!(r("#"), Link::Nothing);
        assert_eq!(r("  "), Link::Nothing);
        assert_eq!(resolve(None, "x.md"), Link::Markdown("x.md".into()));
    }

    #[test]
    fn bad_percent_is_kept() {
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("a%zzb"), "a%zzb");
        assert_eq!(percent_decode("%41"), "A");
        assert_eq!(percent_decode("%é9x"), "%é9x");
    }
}
