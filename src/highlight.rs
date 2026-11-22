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

/// Fence words that name a GtkSourceView language under another id.
const ALIASES: &[(&str, &str)] = &[
    ("bash", "sh"), ("shell", "sh"), ("zsh", "sh"), ("console", "sh"), ("shellsession", "sh"),
    ("py", "python3"), ("python", "python3"), ("rs", "rust"),
    ("javascript", "js"), ("jsx", "js"), ("node", "js"), ("mjs", "js"), ("ts", "typescript"), ("tsx", "typescript"),
    ("yml", "yaml"), ("c++", "cpp"), ("cxx", "cpp"), ("hpp", "cpp"), ("cc", "cpp"), ("golang", "go"), ("md", "markdown"),
    ("cs", "c-sharp"), ("csharp", "c-sharp"), ("c#", "c-sharp"), ("htm", "html"), ("rb", "ruby"), ("kt", "kotlin"),
    ("make", "makefile"), ("patch", "diff"), ("jsonc", "json"), ("json5", "json"), ("tex", "latex"), ("hs", "haskell"),
    ("pl", "perl"), ("docker", "dockerfile"),
];

/// Languages the editor highlights inside fences (D-033). Markdown itself is left out
/// (a fence of Markdown stays a plain fence).
pub const EDITOR_LANGS: &[&str] = &[
    "sh", "python3", "rust", "js", "typescript", "json", "toml", "yaml", "c", "cpp", "go", "java", "kotlin",
    "c-sharp", "html", "css", "xml", "sql", "ruby", "php", "lua", "perl", "swift", "diff", "makefile",
    "dockerfile", "ini", "latex", "haskell", "zig", "scala", "dart", "elixir", "nix",
];

/// Fence words for a language id: the id and every alias of it.
pub fn words_for(id: &str) -> Vec<String> {
    std::iter::once(id).chain(ALIASES.iter().filter(|(_, t)| *t == id).map(|(a, _)| *a)).map(str::to_string).collect()
}

fn regex_escape(w: &str) -> String {
    w.chars().flat_map(|c| if "\\.^$|?*+()[]{}#-".contains(c) { vec!['\\', c] } else { vec![c] }).collect()
}

pub const EDITOR_LANG_ID: &str = "ghostmd-markdown";

/// A language that is Markdown plus one fence context per language: the code between
/// ```` ```rust ```` and the closing fence is highlighted by the Rust definition, the
/// fence lines and the background keep the code-block style. Everything else falls
/// through to the built-in `markdown:markdown`.
pub fn editor_lang_xml(ids: &[&str]) -> String {
    let xml = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut s = format!(concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<language id=\"{id}\" name=\"Markdown (ghostmd)\" version=\"2.0\" hidden=\"true\">\n",
        "  <styles><style id=\"fence\" name=\"Fence\" map-to=\"markdown:code-block\"/></styles>\n",
        "  <definitions>\n"), id = EDITOR_LANG_ID);
    for id in ids {
        let words: Vec<String> = words_for(id).iter().map(|w| regex_escape(w)).collect();
        let start = xml(&format!("^[ \\t]*(`{{3,}}|~{{3,}})[ \\t]*(?i:{})(?=[ \\t,{{]|$).*$", words.join("|")));
        s.push_str(&format!(concat!(
            "    <context id=\"fence-{id}\" class=\"no-spell-check\" style-ref=\"fence\">\n",
            "      <start>{start}</start>\n",
            "      <end>^[ \\t]*\\%{{1@start}}[ \\t]*$</end>\n",
            "      <include><context ref=\"{id}:{id}\"/></include>\n",
            "    </context>\n"), id = id, start = start));
    }
    s.push_str(&format!("    <context id=\"{EDITOR_LANG_ID}\">\n      <include>\n"));
    for id in ids {
        s.push_str(&format!("        <context ref=\"fence-{id}\"/>\n"));
    }
    s.push_str("        <context ref=\"markdown:markdown\"/>\n      </include>\n    </context>\n  </definitions>\n</language>\n");
    s
}

thread_local! {
    /// The private manager must outlive its languages, so it is kept with them.
    static EDITOR_LANG: std::cell::RefCell<Option<Option<(sourceview5::LanguageManager, sourceview5::Language)>>> = const { std::cell::RefCell::new(None) };
}

/// The editor's language: `ghostmd-markdown`, written under the cache dir and loaded
/// through a private language manager (the default one cannot take a new search path
/// once it has loaded). None if it cannot be written or loaded; the caller then uses
/// plain `markdown`.
pub fn editor_language() -> Option<sourceview5::Language> {
    EDITOR_LANG.with(|l| {
        l.borrow_mut().get_or_insert_with(|| {
            let known = sourceview5::LanguageManager::default();
            let ids: Vec<&str> = EDITOR_LANGS.iter().copied().filter(|id| known.language(id).is_some()).collect();
            let dir = crate::scheme::cache_dir()?.join("language-specs");
            std::fs::create_dir_all(&dir).ok()?;
            let file = dir.join(format!("{EDITOR_LANG_ID}.lang"));
            let text = editor_lang_xml(&ids);
            if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
                let tmp = dir.join(format!("{EDITOR_LANG_ID}.lang.tmp"));
                std::fs::write(&tmp, &text).ok()?;
                std::fs::rename(&tmp, &file).ok()?;
            }
            let lm = sourceview5::LanguageManager::new();
            let mut path: Vec<String> = lm.search_path().iter().map(|p| p.to_string()).collect();
            path.push(dir.to_str()?.to_string());
            lm.set_search_path(&path.iter().map(String::as_str).collect::<Vec<_>>());
            let lang = lm.language(EDITOR_LANG_ID)?;
            Some((lm, lang))
        }).as_ref().map(|(_, l)| l.clone())
    })
}

/// The GtkSourceView language id for a fence's info string, before any lookup:
/// first word, lower case, common aliases resolved.
pub fn language_id(info: &str) -> Option<String> {
    let word = info.split(|c: char| c.is_whitespace() || c == ',' || c == '{').next()?.trim_start_matches('.').to_lowercase();
    if word.is_empty() {
        return None;
    }
    let id = ALIASES.iter().find(|(a, _)| *a == word).map_or(word.as_str(), |(_, id)| id);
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

    #[test]
    fn editor_language_xml() {
        let x = editor_lang_xml(&["rust", "cpp"]);
        assert!(x.contains(r#"<context id="fence-rust""#) && x.contains(r#"<context ref="rust:rust"/>"#));
        assert!(x.contains("(?i:rust|rs)"), "{x}");
        assert!(x.contains(r"c\+\+"), "c++ is escaped: {x}");
        assert!(x.contains(r#"<context ref="markdown:markdown"/>"#));
        // Fences come before the Markdown fallback, so they win.
        assert!(x.find(r#"ref="fence-rust""#).unwrap() < x.find(r#"ref="markdown:markdown""#).unwrap());
        assert_eq!(words_for("sh")[0], "sh");
        assert!(words_for("sh").contains(&"bash".to_string()));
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
        editor_flow();
    }

    /// The editor language loads with every fence language in it and colours the code
    /// inside a fence like the read view does; text outside fences is still Markdown.
    fn editor_flow() {
        let lang = editor_language().expect("ghostmd-markdown loads");
        assert_eq!(lang.id(), EDITOR_LANG_ID);
        let th = Theme::dark();
        let scheme = crate::scheme::install(&th).unwrap();
        let mut doc = String::from("# Head\n\n```rust\nfn main() {}\n```\n\nfn outside\n");
        for id in EDITOR_LANGS {
            doc.push_str(&format!("\n```{id}\nx\n```\n"));
        }
        let buf = sourceview5::Buffer::with_language(&lang);
        buf.set_style_scheme(Some(&scheme));
        buf.set_text(&doc);
        buf.ensure_highlight(&buf.start_iter(), &buf.end_iter());
        let fg_at = |line: i32, col: i32| -> Option<String> {
            let it = buf.iter_at_line_offset(line, col)?;
            it.tags().iter().rev().filter(|t| t.is_foreground_set()).find_map(|t| t.foreground_rgba())
                .map(|c| format!("#{:02x}{:02x}{:02x}", (c.red() * 255.0).round() as u8, (c.green() * 255.0).round() as u8, (c.blue() * 255.0).round() as u8))
        };
        assert_eq!(fg_at(0, 2).as_deref(), Some(th.heading.as_str()), "markdown header");
        assert_eq!(fg_at(3, 0), Some(Class::Keyword.color(&th)), "fn inside the rust fence");
        assert_ne!(fg_at(6, 0), Some(Class::Keyword.color(&th)), "fn outside a fence is prose");
    }
}
