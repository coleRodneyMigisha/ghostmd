use gtk4::gdk;

pub fn install() {
    if let Some(settings) = gtk4::Settings::default() {
        settings.set_gtk_cursor_blink(false); // steady cursor: no idle redraws
        settings.set_gtk_application_prefer_dark_theme(true);
    }
    let css = gtk4::CssProvider::new();
    css.load_from_data(include_str!("style.css"));
    if let Some(display) = gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &css,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}
