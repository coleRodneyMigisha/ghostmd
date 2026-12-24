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

pub fn is_markdown(p: &Path) -> bool {
    matches!(
        p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
        Some("md" | "markdown" | "mdown" | "mkd")
    )
}

fn classify_path(p: PathBuf) -> Link {
    // No file has a NUL in its name, and GIO panics on one (`%00`).
    if p.as_os_str().as_encoded_bytes().contains(&0) {
        Link::Nothing
    } else if is_markdown(&p) { Link::Markdown(p) } else { Link::File(p) }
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


/// Byte ranges of words in `text` that look like Markdown file names (`notes.md`,
/// `docs/Plan.markdown`, `/abs/x.md`). Words end at whitespace and at brackets, quotes,
/// commas and the like; a trailing `.` or `:` (end of a sentence) is not part of the name.
/// URLs (`https://.../a.md`) are left out: only real links go to the browser.
pub fn mention_ranges(text: &str) -> Vec<(usize, usize)> {
    let sep = |c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '"' | '\'' | '`' | '|' | ',' | ';' | '!' | '?' | '*');
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices().chain(std::iter::once((text.len(), ' '))) {
        if sep(c) {
            if let Some(s) = start.take() {
                let w = text[s..i].trim_end_matches(['.', ':']);
                if !w.is_empty() && !w.contains("://") && !has_scheme(w) && is_markdown(Path::new(w)) && w.len() > 3 {
                    out.push((s, s + w.len()));
                }
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    out
}

/// A mention becomes a link only if the file it names exists (relative to `base_dir`),
/// so example names in prose do not turn into dead links.
pub fn mention_exists(base_dir: Option<&Path>, word: &str) -> bool {
    matches!(resolve(base_dir, word), Link::Markdown(p) if p.is_file())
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
    fn a_nul_byte_in_a_target_is_no_link() {
        // GIO panics on such a path, which took the whole app down.
        assert_eq!(r("a%00b"), Link::Nothing);
        assert_eq!(r("x%00.md"), Link::Nothing);
        assert_eq!(r("file:///tmp/a%00.desktop"), Link::Nothing);
    }

    #[test]
    fn bad_percent_is_kept() {
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("a%zzb"), "a%zzb");
        assert_eq!(percent_decode("%41"), "A");
        assert_eq!(percent_decode("%é9x"), "%é9x");
    }

    #[test]
    fn mentions_found_in_prose() {
        let t = "See BUILD_PLAN.md, or (docs/a.markdown). Also notes.md: and https://x.org/a.md and `c.md` x.mdx .md";
        let got: Vec<&str> = mention_ranges(t).into_iter().map(|(a, b)| &t[a..b]).collect();
        assert_eq!(got, vec!["BUILD_PLAN.md", "docs/a.markdown", "notes.md", "c.md"]);
        assert_eq!(mention_ranges("end.md."), vec![(0, 6)]);
        assert!(mention_ranges("plain words only").is_empty());
        assert_eq!(mention_ranges("café/é.md"), vec![(0, "café/é.md".len())]);
    }

    #[test]
    fn mention_needs_an_existing_file() {
        let d = std::env::temp_dir().join(format!("ghostmd-mention-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("here.md"), "x").unwrap();
        assert!(mention_exists(Some(&d), "here.md"));
        assert!(!mention_exists(Some(&d), "gone.md"));
        assert!(!mention_exists(Some(&d), "."));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
