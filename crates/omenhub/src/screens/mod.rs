//! The screens, as whatever draws the desktop drives them. Every kind of desktop has its own way to
//! ask for them and to set them. Each way is a file here, and which one answers is found out.

mod kscreen;
mod mutter;
mod wlr;
mod xrandr;

use std::env::var_os;
use std::thread;
use std::time::Duration;

use omen_hw::Output;

/// Longer than any of them takes, short enough to try the next one.
const PATIENCE: Duration = Duration::from_millis(800);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub rate: f32,
}

impl Mode {
    fn is_as_large_as(&self, other: &Mode) -> bool {
        (self.width, self.height) == (other.width, other.height)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Monitor {
    /// The connector: `eDP-1`.
    pub name: String,
    /// Who made it and what it is called.
    pub model: String,
    pub mode: Mode,
    pub scale: f32,
    /// Whether it follows the frame rate of what it shows.
    pub vrr: bool,
    pub modes: Vec<Mode>,
}

impl Monitor {
    /// The laptop's own panel.
    pub fn is_internal(&self) -> bool {
        ["eDP", "LVDS", "DSI"].iter().any(|kind| self.name.starts_with(kind))
    }

    /// The refresh rates it has at the resolution it runs at, fastest first.
    pub fn rates(&self) -> Vec<f32> {
        let mut rates: Vec<f32> = self.modes.iter().filter(|m| m.is_as_large_as(&self.mode)).map(|m| m.rate).collect();
        rates.sort_by(|a, b| b.total_cmp(a));
        // 59.94 and 60 are one choice to a person.
        rates.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        rates
    }
}

/// How to ask a desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// A protocol that many Wayland compositors speak: Hyprland, Sway, COSMIC, niri, labwc, …
    Wlr,
    /// GNOME's service on the session bus.
    Mutter,
    /// Cinnamon's, which is the same under another name.
    Muffin,
    /// The command of KDE Plasma.
    KScreen,
    /// The command of X11.
    Xrandr,
}

impl Way {
    /// Those that this session can have. A command that belongs to another desktop is not started,
    /// because some of them start more.
    fn all() -> Vec<Way> {
        let kde = var_os("XDG_CURRENT_DESKTOP").is_some_and(|d| d.to_string_lossy().split(':').any(|d| d == "KDE"));
        let mut ways = Vec::new();
        let wayland = var_os("WAYLAND_DISPLAY").is_some();
        if wayland {
            ways.push(Way::Wlr);
        }
        ways.extend([Way::Mutter, Way::Muffin]);
        if kde {
            ways.push(Way::KScreen);
        }
        // Under Wayland it only knows what the compositor makes up for old programs.
        if !wayland && var_os("DISPLAY").is_some() {
            ways.push(Way::Xrandr);
        }
        ways
    }

    fn read(self) -> Result<Vec<Monitor>, String> {
        match self {
            Way::Wlr => wlr::read(),
            Way::Mutter => mutter::read(mutter::GNOME),
            Way::Muffin => mutter::read(mutter::CINNAMON),
            Way::KScreen => kscreen::read(),
            Way::Xrandr => xrandr::read(),
        }
    }

    fn set(self, monitor: &str, mode: Mode) -> Result<(), String> {
        match self {
            Way::Wlr => wlr::set(monitor, mode),
            Way::Mutter => mutter::set(mutter::GNOME, monitor, mode),
            Way::Muffin => mutter::set(mutter::CINNAMON, monitor, mode),
            Way::KScreen => kscreen::set(monitor, mode),
            Way::Xrandr => xrandr::set(monitor, mode),
        }
    }
}

/// What the desktop says about its screens.
#[derive(Clone, Debug, PartialEq)]
pub struct Screens {
    pub way: Way,
    pub monitors: Vec<Monitor>,
}

/// All that is known of the screens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Displays {
    /// What the desktop says, if there is a way to ask it.
    pub screens: Option<Screens>,
    /// What the kernel says.
    pub outputs: Vec<Output>,
}

impl Displays {
    pub fn monitor(&self, connector: &str) -> Option<&Monitor> {
        self.screens.iter().flat_map(|s| &s.monitors).find(|m| m.name == connector)
    }
}

/// Asks the way that answered last time, or else all of them.
pub fn read(last: Option<Way>) -> Option<Screens> {
    let ask = |way: Way| {
        let monitors = way.read().ok().filter(|m| !m.is_empty())?;
        Some(Screens { way, monitors })
    };
    last.and_then(ask).or_else(|| Way::all().into_iter().find_map(ask))
}

/// Runs a monitor at another refresh rate.
pub fn set_rate(way: Way, monitor: &Monitor, rate: f32) -> Result<(), String> {
    let off = |m: &Mode| (m.rate - rate).abs();
    let modes = monitor.modes.iter().filter(|m| m.is_as_large_as(&monitor.mode));
    let name = &monitor.name;
    let Some(mode) = modes.min_by(|a, b| off(a).total_cmp(&off(b))).filter(|m| off(m) < 1.0) else {
        return Err(format!("{name} has no {rate:.0} Hz."));
    };
    way.set(name, *mode)?;
    // Being asked is not the same as doing it: the screen goes dark for a moment and may come back
    // as it was.
    let runs = || way.read().ok()?.into_iter().find(|m| m.name == *name).map(|m| m.mode.rate);
    for _ in 0..20 {
        if runs().is_some_and(|now| (now - rate).abs() < 1.0) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(format!("{name} does not run at {rate:.0} Hz."))
}

/// "MSI MP2412" says who made it; "U2720Q" does not.
fn full_name(make: &str, model: &str) -> String {
    let (make, model) = (make.trim(), model.trim());
    if model.contains(' ') || make.is_empty() || make == "Unknown" { model.to_owned() } else { format!("{make} {model}").trim().to_owned() }
}

/// Runs one of the desktop's commands to its end and returns what it says.
fn command(program: &str, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new(program).args(args).output().map_err(|e| format!("{program}: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(why.lines().next().map_or_else(|| format!("{program} failed."), str::to_owned));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_are_those_of_the_resolution_that_runs() {
        let mode = |width, height, rate| Mode { width, height, rate };
        let modes = vec![mode(1920, 1080, 60.0), mode(1920, 1080, 165.0), mode(1920, 1080, 59.94), mode(1680, 1050, 144.0)];
        let m = Monitor { name: "eDP-1".into(), mode: modes[1], modes, ..Monitor::default() };
        assert_eq!(m.rates(), [165.0, 60.0]);
        assert!(set_rate(Way::Xrandr, &m, 144.0).is_err_and(|e| e.contains("no 144 Hz")), "only at another resolution");
    }

    /// With `OMENHUB_RATE=60` it also sets that rate on the first screen.
    #[test]
    #[ignore = "asks the desktop that runs this"]
    fn this_desktop_answers() {
        let screens = read(None).expect("an answer");
        println!("{screens:#?}");
        if let Some(rate) = std::env::var("OMENHUB_RATE").ok().and_then(|r| r.parse().ok()) {
            println!("{rate} Hz: {:?}", set_rate(screens.way, &screens.monitors[0], rate));
            println!("then {:?}", read(Some(screens.way)).expect("an answer").monitors[0].mode);
        }
    }

    #[test]
    fn the_name_says_who_made_it_once() {
        assert_eq!(full_name("LG Display", "0x076D"), "LG Display 0x076D");
        assert_eq!(full_name("Microstep", "MSI MP2412"), "MSI MP2412");
        assert_eq!(full_name("Unknown", "U2720Q"), "U2720Q");
        assert_eq!(full_name("", ""), "");
    }
}
