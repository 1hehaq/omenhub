//! Keeps the window away from a graphics chip that has no need to be awake.
//!
//! The Vulkan loader asks every installed driver what it can do, and asking NVIDIA's wakes its
//! chip, which then takes several watts for as long as the window is open. So the window is
//! drawn by the chip that drives a screen anyway.

use omen_hw::{Maker, Output, Root, outputs};

/// The Vulkan loader leaves the drivers alone whose file names match this variable.
const DISABLE: &str = "VK_LOADER_DRIVERS_DISABLE";
const NVIDIA: &str = "nvidia*";

/// With any of these the user has chosen a chip.
const CHOSEN: [&str; 5] =
    [DISABLE, "VK_LOADER_DRIVERS_SELECT", "VK_DRIVER_FILES", "VK_ICD_FILENAMES", "__NV_PRIME_RENDER_OFFLOAD"];

/// Call this first in `main`: it changes the environment, which no other thread may be reading.
pub fn choose() {
    let chosen = CHOSEN.iter().any(|name| std::env::var_os(name).is_some());
    if !chosen && nvidia_is_spare(&outputs(&Root::default())) {
        // SAFETY: there is only this thread yet.
        unsafe { std::env::set_var(DISABLE, NVIDIA) };
    }
}

/// Whether another chip drives a screen, so that NVIDIA's is not needed for a window.
fn nvidia_is_spare(screens: &[Output]) -> bool {
    screens.iter().any(|s| s.gpu != Maker::Nvidia)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_is_left_alone_unless_it_is_the_only_one() {
        let screen = |name: &str, gpu| Output { name: name.into(), gpu, ..Output::default() };
        let (panel, desk) = (screen("eDP-1", Maker::Amd), screen("HDMI-A-1", Maker::Nvidia));
        assert!(nvidia_is_spare(std::slice::from_ref(&panel)));
        assert!(nvidia_is_spare(&[panel, desk.clone()]), "the desktop is drawn by the panel's chip");
        assert!(!nvidia_is_spare(&[screen("eDP-1", Maker::Nvidia), desk]), "the discrete graphics mode");
        assert!(!nvidia_is_spare(&[]), "nothing is known, so nothing is ruled out");
    }
}
