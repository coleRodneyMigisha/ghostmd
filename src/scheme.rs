//! The GtkSourceView colour schemes, generated from the theme's colours so
//! Ghostty-derived and overridden colours reach the editor too, with the
//! same syntax colours as code blocks in the read view.
//! The XML builder is pure; `install` writes it under the cache dir and registers it.

use crate::theme::Theme;
use std::cell::Cell;
use std::fs;
use std::path::PathBuf;

pub const ID: &str = "ghostmd-dark";
pub const LIGHT_ID: &str = "ghostmd-light";

pub fn id(t: &Theme) -> &'static str {
    if t.dark { ID } else { LIGHT_ID }
}

pub fn xml(t: &Theme) -> String {
    // Style ids of GtkSourceView 5's markdown.lang, plus the defaults the view draws itself.
    let rows = [
        ("text", format!(r#"foreground="{}" background="{}""#, t.foreground, t.background)),
        ("selection", format!(r#"foreground="{}" background="{}""#, t.selection_foreground, t.selection_background)),
        ("cursor", format!(r#"foreground="{}""#, t.accent)),
        ("current-line", format!(r#"background="{}""#, t.code_background)),
        ("line-numbers", format!(r#"foreground="{}" background="{}""#, t.quote, t.background)),
        ("bracket-match", format!(r#"foreground="{}" bold="true""#, t.accent)),
        ("search-match", format!(r#"background="{}" foreground="{}""#, t.warning, t.background)),
        ("markdown:header", format!(r#"foreground="{}" bold="true""#, t.heading)),
        ("markdown:emphasis", r#"italic="true""#.to_string()),
        ("markdown:strong-emphasis", r#"bold="true""#.to_string()),
        ("markdown:code-span", format!(r#"foreground="{}" background="{}""#, t.code, t.code_background)),
        ("markdown:code-block", format!(r#"foreground="{}" line-background="{}""#, t.block, t.block_background)),
        ("markdown:list-marker", format!(r#"foreground="{}" bold="true""#, t.marker)),
        ("markdown:blockquote-marker", format!(r#"foreground="{}""#, t.quote)),
        ("markdown:horizontal-rule", format!(r#"foreground="{}""#, t.rule)),
        ("markdown:link-text", format!(r#"foreground="{}""#, t.link)),
        ("markdown:url", format!(r#"foreground="{}" underline="single""#, t.accent)),
        ("markdown:label", format!(r#"foreground="{}""#, t.link)),
        ("markdown:image-marker", format!(r#"foreground="{}""#, t.marker)),
        ("markdown:attribute-value", format!(r#"foreground="{}""#, t.code)),
        ("markdown:line-break", format!(r#"foreground="{}""#, t.rule)),
        ("markdown:backslash-escape", format!(r#"foreground="{}""#, t.quote)),
    ];
    // Code inside fences: the read view's classes and colours.
    let mut rows = rows.to_vec();
    for c in crate::highlight::CLASSES {
        let italic = if c == crate::highlight::Class::Comment { r#" italic="true""# } else { "" };
        for sid in c.style_ids() {
            rows.push((sid, format!(r#"foreground="{}"{italic}"#, c.color(t))));
        }
    }
    let mut s = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<style-scheme id=\"{}\" _name=\"{}\" version=\"1.0\">\n", id(t), id(t).replace('-', " "));
    for (name, attrs) in rows {
        s.push_str(&format!("  <style name=\"{name}\" {attrs}/>\n"));
    }
    s.push_str("</style-scheme>\n");
    s
}

/// `$XDG_CACHE_HOME/ghostmd` (default `~/.cache/ghostmd`).
pub fn cache_dir() -> Option<PathBuf> {
    let var = |k| std::env::var(k).ok().filter(|v| !v.is_empty());
    let base = var("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("ghostmd"))
}

fn dir() -> Option<PathBuf> {
    Some(cache_dir()?.join("styles"))
}

thread_local! {
    static REGISTERED: Cell<bool> = const { Cell::new(false) };
}

/// Write the scheme (only if its text changed) and return the scheme to use.
pub fn install(t: &Theme) -> Option<sourceview5::StyleScheme> {
    put(id(t), &xml(t))
}

pub const PROBE_ID: &str = "ghostmd-probe";

/// The probe scheme: each highlight class's style ids get that class's sentinel
/// colour, nothing else is styled (see `highlight`).
pub fn probe_xml() -> String {
    let mut s = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<style-scheme id=\"{PROBE_ID}\" _name=\"ghostmd probe\" version=\"1.0\">\n");
    for c in crate::highlight::CLASSES {
        for id in c.style_ids() {
            s.push_str(&format!("  <style name=\"{id}\" foreground=\"{}\"/>\n", c.probe_color()));
        }
    }
    s.push_str("</style-scheme>\n");
    s
}

thread_local! {
    static PROBE: std::cell::RefCell<Option<sourceview5::StyleScheme>> = const { std::cell::RefCell::new(None) };
}

pub fn probe() -> Option<sourceview5::StyleScheme> {
    PROBE.with(|p| {
        let mut p = p.borrow_mut();
        if p.is_none() {
            *p = put(PROBE_ID, &probe_xml());
        }
        p.clone()
    })
}

/// Write scheme `id` under the cache dir if its text changed, register the dir once,
/// and look the scheme up.
fn put(id: &str, text: &str) -> Option<sourceview5::StyleScheme> {
    let dir = dir()?;
    let file = dir.join(format!("{id}.xml"));
    let changed = crate::document::read_text(&file, 1 << 20).map_or(true, |old| old != text);
    if changed {
        fs::create_dir_all(&dir).ok()?;
        let tmp = dir.join(format!("{id}.xml.tmp"));
        fs::write(&tmp, text).ok()?;
        fs::rename(&tmp, &file).ok()?;
    }
    let mgr = sourceview5::StyleSchemeManager::default();
    if !REGISTERED.with(|r| r.replace(true)) {
        mgr.append_search_path(dir.to_str()?);
    }
    if changed {
        mgr.force_rescan();
    }
    mgr.scheme(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_has_every_style_once_and_the_theme_colours() {
        let t = Theme::dark();
        let x = xml(&t);
        assert!(x.starts_with("<?xml") && x.trim_end().ends_with("</style-scheme>"));
        assert!(x.contains(&format!(r#"name="markdown:header" foreground="{}""#, t.heading)));
        assert!(x.contains(&format!(r#"name="text" foreground="{}" background="{}""#, t.foreground, t.background)));
        let names: Vec<&str> = x.lines().filter_map(|l| l.split("name=\"").nth(1)).filter_map(|r| r.split('"').next()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(names.len(), sorted.len(), "duplicate style names");
        assert!(names.contains(&"markdown:list-marker") && names.contains(&"selection"));
        let kw = crate::highlight::Class::Keyword.color(&t);
        assert!(x.contains(&format!(r#"name="def:keyword" foreground="{kw}""#)), "{x}");
        assert!(x.contains(r#"id="ghostmd-dark""#));
        let l = xml(&Theme::light());
        assert!(l.contains(r#"id="ghostmd-light""#) && l.contains(&Theme::light().block_background));
    }
}
