//! Debug aid: render the window to a PNG (env GHOSTMD_SHOT=path, with --measure).
//! Lets the look be checked without a screenshot tool on Wayland.

use gtk4::prelude::*;
use gtk4::{gdk, graphene, Widget};

pub fn save_png(w: &Widget, path: &str) {
    let paintable = gtk4::WidgetPaintable::new(Some(w));
    let snap = gtk4::Snapshot::new();
    paintable.snapshot(snap.upcast_ref::<gdk::Snapshot>(), w.width() as f64, w.height() as f64);
    let (Some(node), Some(native)) = (snap.to_node(), w.native()) else { eprintln!("shot: no node"); return };
    let Some(renderer) = native.renderer() else { return };
    let rect = graphene::Rect::new(0.0, 0.0, w.width() as f32, w.height() as f32);
    let tex = renderer.render_texture(&node, Some(&rect));
    if let Err(e) = tex.save_to_png(path) {
        eprintln!("shot failed: {e}");
    }
}
