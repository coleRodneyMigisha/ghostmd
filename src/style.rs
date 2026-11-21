//! Application style sheet and GTK settings, driven by the config.

use crate::config::Config;
use crate::theme::Theme;
use gtk4::gdk;
use std::cell::RefCell;

thread_local! {
    static PROVIDER: RefCell<Option<gtk4::CssProvider>> = const { RefCell::new(None) };
}

/// Install (or replace the contents of) the style sheet and apply settings.
pub fn apply(cfg: &Config) {
    let theme = Theme::from_config(cfg);
    if let Some(settings) = gtk4::Settings::default() {
        settings.set_gtk_cursor_blink(cfg.cursor_blink);
        settings.set_gtk_application_prefer_dark_theme(theme.dark);
    }
    PROVIDER.with(|p| {
        let mut p = p.borrow_mut();
        if p.is_none() {
            let provider = gtk4::CssProvider::new();
            if let Some(display) = gdk::Display::default() {
                gtk4::style_context_add_provider_for_display(&display, &provider, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
            }
            *p = Some(provider);
        }
        if let Some(provider) = p.as_ref() {
            provider.load_from_string(&theme.css(cfg));
        }
    });
}
