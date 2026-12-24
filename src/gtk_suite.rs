//! All tests that need GTK run inside this one test: GTK may only be used from
//! the thread that initialised it, and cargo runs each test on its own thread.

#[test]
fn gtk_suite() {
    if gtk4::init().is_err() {
        eprintln!("no display, skipping GTK tests");
        return;
    }
    sourceview5::init();
    crate::highlight::tests::highlight_flow();
    crate::render::tests::limits_flow();
    crate::readview::tests::code_panel_flow();
    crate::readview::tests::table_flow();
    crate::readview::tests::mention_flow();
    crate::pane::tests::edit_save_conflict_flow();
    crate::pane::tests::external_change_flow();
    crate::pane::tests::watcher_roundtrip();
    crate::pane::tests::data_loss_flow();
    crate::pane::tests::scroll_mapping();
    crate::live_config::tests::zoom_flow();
    crate::sidebar::tests::browse_flow();
    crate::window::tests::window_flow();
    crate::window::tests::split_flow();
    crate::snapshot_tests::theme_snapshots();
}
