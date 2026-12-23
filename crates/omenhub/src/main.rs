//! Control panel for HP OMEN 16 laptops on Linux.

mod app;
mod desktop;
mod feed;
mod history;
mod hypr;
mod icons;
mod link;
mod now;
mod pages;
mod prefs;
mod scenes;
mod theme;
mod ui;

/// The app's name to the desktop: its window class, its lock and its desktop file.
pub const ID: &str = "omenhub";

fn main() {
    if omen_hw::serve_gpu_helper() {
        return;
    }
    // Snapshots run beside an open window; a second window does not.
    let snapshot = cfg!(debug_assertions) && std::env::args().len() > 1;
    if snapshot || rune::single_instance(ID) {
        app::window().run();
    }
}
