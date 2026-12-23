//! Control panel for HP OMEN 16 laptops on Linux.
//!
//! The window itself is not written yet: this is the data behind it, with its tests.
#![allow(dead_code)]

mod app;
mod feed;
mod history;
mod icons;
mod link;
mod now;
mod prefs;
mod theme;
mod ui;

fn main() {
    if omen_hw::serve_gpu_helper() {
        return;
    }
    eprintln!("omenhub: the window is not written yet; `omenctl status` shows the laptop's state");
}
