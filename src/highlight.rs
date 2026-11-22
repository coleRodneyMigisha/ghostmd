//! Syntax highlighting for code blocks in the read view (D-031).
//! GtkSourceView does the parsing: the code goes into a throwaway source buffer
//! whose "probe" scheme gives every highlight class its own sentinel colour, so
//! each highlighted run can be read back as a `Class`. The read view then colours
//! the runs with its own `syn-*` tags, which follow the theme and update in place.

use crate::theme::Theme;
use gtk4::prelude::*;
use sourceview5::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Comment,
    String,
    Keyword,
    Type,
    Function,
    Number,
    Builtin,
    Special,
}

pub const CLASSES: [Class; 8] =
    [Class::Comment, Class::String, Class::Keyword, Class::Type, Class::Function, Class::Number, Class::Builtin, Class::Special];

impl Class {
    pub fn tag(self) -> &'static str {
        match self {
            Class::Comment => "syn-comment",
            Class::String => "syn-string",
            Class::Keyword => "syn-keyword",
            Class::Type => "syn-type",
            Class::Function => "syn-function",
            Class::Number => "syn-number",
            Class::Builtin => "syn-builtin",
            Class::Special => "syn-special",
        }
    }

    /// The theme colour of this class. Taken from the existing palette, so `[colors]`
    /// overrides and Ghostty-derived themes reach the code too, then raised to 4.5:1
    /// on the panel background (the light theme's rule colour is a pale divider).
    pub fn color(self, t: &Theme) -> String {
        use crate::contrast::{ensure, parse, to_hex};
        let c = self.palette(t);
        match (parse(c), parse(&t.block_background)) {
            (Some(fg), Some(bg)) => to_hex(ensure(fg, bg, 4.5)),
            _ => c.to_string(),
        }
    }

    fn palette(self, t: &Theme) -> &str {
        match self {
            Class::Comment => &t.quote,
            Class::String => &t.code,
            Class::Keyword => &t.heading,
            Class::Type => &t.link,
            Class::Function => &t.accent,
            Class::Number => &t.marker,
            Class::Builtin => &t.rule,
            Class::Special => &t.warning,
        }
    }

    /// GtkSourceView default style ids that fall in this class.
    pub fn style_ids(self) -> &'static [&'static str] {
        match self {
            Class::Comment => &["def:comment", "def:shebang", "def:doc-comment", "def:doc-comment-element"],
            Class::String => &["def:string", "def:character"],
            Class::Keyword => &["def:keyword", "def:statement"],
            Class::Type => &["def:type"],
            Class::Function => &["def:function"],
            Class::Number => &["def:number", "def:decimal", "def:base-n-integer", "def:floating-point", "def:constant", "def:boolean"],
            Class::Builtin => &["def:builtin", "def:preprocessor"],
            Class::Special => &["def:special-char", "def:special-constant"],
        }
    }

    /// Sentinel colour for the probe scheme: red and green fixed, blue = index + 1.
    pub fn probe_color(self) -> String {
        format!("#0b0c{:02x}", self as u8 + 1)
    }

    fn from_probe(c: &gtk4::gdk::RGBA) -> Option<Class> {
        let b = |v: f32| (v * 255.0).round() as u8;
        if (b(c.red()), b(c.green())) != (0x0b, 0x0c) {
            return None;
        }
        CLASSES.get(b(c.blue()).checked_sub(1)? as usize).copied()
    }
}

/// The GtkSourceView language id for a fence's info string, before any lookup:
/// first word, lower case, common aliases resolved.
pub fn language_id(info: &str) -> Option<String> {
    let word = info.split(|c: char| c.is_whitespace() || c == ',' || c == '{').next()?.trim_start_matches('.').to_lowercase();
    if word.is_empty() {
        return None;
    }
    let id = match word.as_str() {
        "bash" | "shell" | "zsh" | "console" | "shellsession" | "sh" => "sh",
        "py" | "python" => "python3",
        "rs" => "rust",
        "js" | "javascript" | "jsx" | "node" | "mjs" => "js",
        "ts" | "tsx" => "typescript",
        "yml" => "yaml",
        "c++" | "cxx" | "hpp" | "cc" => "cpp",
        "golang" => "go",
        "md" => "markdown",
        "cs" | "csharp" | "c#" => "c-sharp",
        "htm" => "html",
        "rb" => "ruby",
        "kt" => "kotlin",
        "make" => "makefile",
        "patch" => "diff",
        "jsonc" | "json5" => "json",
        "tex" => "latex",
        "hs" => "haskell",
        "pl" => "perl",
        other => other,
    };
    Some(id.to_string())
}

/// The language of a fence, by id or alias, then by file extension (`x.<word>`).
/// No guessing from the content: unknown means plain text.
pub fn language(info: &str) -> Option<sourceview5::Language> {
    let id = language_id(info)?;
    let lm = sourceview5::LanguageManager::default();
    lm.language(&id).or_else(|| lm.guess_language(Some(format!("x.{id}")), None))
}

thread_local! {
    static SPENT_NS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static BUFFERS: std::cell::RefCell<std::collections::HashMap<String, sourceview5::Buffer>> = Default::default();
}

/// One reusable probe buffer per language: setting up a highlighting engine costs
/// milliseconds, so a document with hundreds of blocks must not pay it per block.
fn probe_buffer(lang: &sourceview5::Language) -> Option<sourceview5::Buffer> {
    let probe = crate::scheme::probe()?;
    Some(BUFFERS.with(|b| {
        b.borrow_mut().entry(lang.id().to_string()).or_insert_with(|| {
            let buf = sourceview5::Buffer::with_language(lang);
            buf.set_style_scheme(Some(&probe));
            buf.set_highlight_syntax(true);
            buf
        }).clone()
    }))
}

/// Milliseconds spent in `spans` since the last call (for GHOSTMD_TIMING).
pub fn take_spent_ms() -> u64 {
    SPENT_NS.with(|s| s.replace(0)) / 1_000_000
}

/// Highlighted runs of `code` as (start, end, class) in character offsets.
pub fn spans(lang: &sourceview5::Language, code: &str) -> Vec<(i32, i32, Class)> {
    let t0 = std::time::Instant::now();
    let out = spans_inner(lang, code);
    SPENT_NS.with(|s| s.set(s.get() + t0.elapsed().as_nanos() as u64));
    out
}

fn spans_inner(lang: &sourceview5::Language, code: &str) -> Vec<(i32, i32, Class)> {
    let Some(buf) = probe_buffer(lang) else { return vec![] };
    buf.set_text(code);
    buf.ensure_highlight(&buf.start_iter(), &buf.end_iter());
    let mut out: Vec<(i32, i32, Class)> = Vec::new();
    let mut it = buf.start_iter();
    while !it.is_end() {
        let start = it.offset();
        // tags() is lowest priority first; the innermost context wins.
        let class = it.tags().iter().rev().find_map(|t| t.foreground_rgba().filter(|_| t.is_foreground_set()).and_then(|c| Class::from_probe(&c)));
        if !it.forward_to_tag_toggle(None::<&gtk4::TextTag>) {
            it = buf.end_iter();
        }
        if let Some(c) = class {
            match out.last_mut() {
                Some(last) if last.1 == start && last.2 == c => last.1 = it.offset(),
                _ => out.push((start, it.offset(), c)),
            }
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn info_strings_resolve() {
        assert_eq!(language_id("rust").as_deref(), Some("rust"));
        assert_eq!(language_id("rs,ignore").as_deref(), Some("rust"));
        assert_eq!(language_id("Python {.class}").as_deref(), Some("python3"));
        assert_eq!(language_id("bash").as_deref(), Some("sh"));
        assert_eq!(language_id("yml").as_deref(), Some("yaml"));
        assert_eq!(language_id("").as_deref(), None);
        assert_eq!(language_id("   ").as_deref(), None);
    }

    #[test]
    fn class_colours_are_readable_on_the_panel() {
        use crate::contrast::{parse, ratio};
        for t in [Theme::dark(), Theme::light()] {
            for c in CLASSES {
                let r = ratio(parse(&c.color(&t)).unwrap(), parse(&t.block_background).unwrap());
                assert!(r >= 4.5, "{c:?} {r:.2} dark={}", t.dark);
            }
        }
        assert_eq!(Class::Keyword.color(&Theme::dark()), Theme::dark().heading);
    }

    #[test]
    fn probe_colours_round_trip() {
        for c in CLASSES {
            let rgba = gtk4::gdk::RGBA::parse(c.probe_color()).unwrap();
            assert_eq!(Class::from_probe(&rgba), Some(c));
        }
        assert_eq!(Class::from_probe(&gtk4::gdk::RGBA::parse("#0b0c00").unwrap()), None);
        assert_eq!(Class::from_probe(&gtk4::gdk::RGBA::parse("#ffffff").unwrap()), None);
    }

    /// GTK part, run from `gtk_suite`: real languages give the expected classes.
    pub(crate) fn highlight_flow() {
        for info in ["rust", "python", "sh", "json", "toml", "js", "yaml"] {
            assert!(language(info).is_some(), "no language for {info}");
        }
        assert!(language("no-such-lang").is_none());
        let rust = language("rust").unwrap();
        let code = "// note\nfn main() { let s = \"hi\"; let n = 42; }";
        let sp = spans(&rust, code);
        let text_of = |c: Class| -> Vec<String> {
            sp.iter().filter(|s| s.2 == c).map(|s| code.chars().skip(s.0 as usize).take((s.1 - s.0) as usize).collect()).collect()
        };
        assert!(text_of(Class::Comment).iter().any(|t| t.contains("note")), "{sp:?}");
        assert!(text_of(Class::Keyword).iter().any(|t| t == "fn"), "{sp:?}");
        assert!(text_of(Class::String).iter().any(|t| t.contains("hi")), "{sp:?}");
        assert!(text_of(Class::Number).iter().any(|t| t == "42"), "{sp:?}");
        let toml = spans(&language("toml").unwrap(), "[a]\nx = \"y\"\n");
        assert!(!toml.is_empty());
    }
}
