//! The GtkSourceView colour scheme for the dark theme, generated from the theme's
//! colours so Ghostty-derived and overridden colours reach the editor too (D-028).
//! The XML builder is pure; `install` writes it under the cache dir and registers it.

use crate::theme::Theme;
use std::cell::Cell;
use std::fs;
use std::path::PathBuf;

pub const ID: &str = "ghostmd-dark";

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
        ("markdown:code-block", format!(r#"foreground="{}" background="{}""#, t.block, t.block_background)),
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
    let mut s = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<style-scheme id=\"{ID}\" _name=\"ghostmd dark\" version=\"1.0\">\n");
    for (name, attrs) in rows {
        s.push_str(&format!("  <style name=\"{name}\" {attrs}/>\n"));
    }
    s.push_str("</style-scheme>\n");
    s
}

fn dir() -> Option<PathBuf> {
    let var = |k| std::env::var(k).ok().filter(|v| !v.is_empty());
    let base = var("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("ghostmd/styles"))
}

thread_local! {
    static REGISTERED: Cell<bool> = const { Cell::new(false) };
}

/// Write the scheme (only if its text changed) and return the scheme to use.
pub fn install(t: &Theme) -> Option<sourceview5::StyleScheme> {
    let dir = dir()?;
    let file = dir.join(format!("{ID}.xml"));
    let text = xml(t);
    let changed = fs::read_to_string(&file).map_or(true, |old| old != text);
    if changed {
        fs::create_dir_all(&dir).ok()?;
        let tmp = dir.join(format!("{ID}.xml.tmp"));
        fs::write(&tmp, &text).ok()?;
        fs::rename(&tmp, &file).ok()?;
    }
    let mgr = sourceview5::StyleSchemeManager::default();
    if !REGISTERED.with(|r| r.replace(true)) {
        mgr.append_search_path(dir.to_str()?);
    }
    if changed {
        mgr.force_rescan();
    }
    mgr.scheme(ID)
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
    }
}
