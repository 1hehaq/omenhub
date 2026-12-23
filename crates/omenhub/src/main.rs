//! Control panel for HP OMEN and Victus laptops on Linux.

mod app;
mod desktop;
mod feed;
mod gpu;
#[cfg(test)]
mod hands;
mod history;
mod icons;
mod link;
mod lookout;
mod now;
mod pages;
mod prefs;
mod scenes;
mod screens;
mod theme;
mod ui;

/// The app's name to the desktop: its window class, its lock and its desktop file.
pub const ID: &str = "omenhub";

const HELP: &str = "\
omenhub - control panel for HP OMEN and Victus laptops

Usage: omenhub [OPTIONS]

Options:
  -V, --version  print the version
  -h, --help     print this text

omenctl does the same on the command line.";

fn main() {
    if omen_hw::serve_gpu_helper() {
        return;
    }
    match std::env::args().nth(1).as_deref() {
        Some("-V" | "--version") => return println!("omenhub {}", env!("CARGO_PKG_VERSION")),
        Some("-h" | "--help") => return println!("{HELP}"),
        _ => {}
    }
    gpu::choose();
    // Snapshots run beside an open window; a second window does not. Rune takes none in an optimised
    // build, and would open a window instead.
    let snapshot = cfg!(all(feature = "pictures", debug_assertions)) && std::env::args().len() > 1;
    if snapshot || rune::single_instance(ID) {
        app::window().run();
    }
}
