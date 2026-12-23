//! The monitors, as the Hyprland compositor drives them.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub rate: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Monitor {
    /// The connector: `eDP-1`.
    pub name: String,
    /// Who made it and what it is called.
    pub model: String,
    pub mode: Mode,
    pub position: (i32, i32),
    pub scale: f32,
    /// Whether it follows the frame rate of what it shows right now.
    pub vrr: bool,
    pub modes: Vec<Mode>,
}

impl Monitor {
    /// The refresh rates it has at the resolution it runs at, fastest first.
    pub fn rates(&self) -> Vec<f32> {
        let same = |m: &&Mode| (m.width, m.height) == (self.mode.width, self.mode.height);
        let mut rates: Vec<f32> = self.modes.iter().filter(same).map(|m| m.rate).collect();
        rates.sort_by(|a, b| b.total_cmp(a));
        // 59.94 and 60 are one choice to a person.
        rates.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        rates
    }
}

/// All monitors, or `None` where Hyprland is not running.
pub fn monitors() -> Option<Vec<Monitor>> {
    let session = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    let mut socket = UnixStream::connect(runtime.join("hypr").join(session).join(".socket.sock")).ok()?;
    // It answers within a millisecond. If it hangs, so does the desktop.
    socket.set_read_timeout(Some(Duration::from_millis(250))).ok()?;
    socket.write_all(b"monitors").ok()?;
    let mut answer = String::new();
    socket.read_to_string(&mut answer).ok()?;
    Some(parse(&answer))
}

fn parse(answer: &str) -> Vec<Monitor> {
    let mut found: Vec<Monitor> = Vec::new();
    for line in answer.lines() {
        if let Some(name) = line.strip_prefix("Monitor ") {
            let name = name.split_whitespace().next().unwrap_or_default().to_owned();
            found.push(Monitor { name, scale: 1.0, ..Monitor::default() });
            continue;
        }
        let Some(monitor) = found.last_mut() else { continue };
        let line = line.trim();
        if let Some((mode, position)) = line.split_once(" at ") {
            if let (Some(mode), Some((x, y))) = (parse_mode(mode), position.split_once('x')) {
                monitor.mode = mode;
                monitor.position = (x.parse().unwrap_or(0), y.parse().unwrap_or(0));
            }
        } else if let Some((key, value)) = line.split_once(": ") {
            match key {
                "make" => monitor.model = value.to_owned(),
                // "MSI MP2412" says who made it; "U2720Q" does not.
                "model" if value.contains(' ') => monitor.model = value.to_owned(),
                "model" => monitor.model = format!("{} {value}", monitor.model).trim().to_owned(),
                "scale" => monitor.scale = value.parse().unwrap_or(1.0),
                "vrr" => monitor.vrr = value == "true",
                "availableModes" => monitor.modes = value.split_whitespace().filter_map(parse_mode).collect(),
                _ => {}
            }
        }
    }
    found
}

/// `1920x1080@165.00Hz`
fn parse_mode(text: &str) -> Option<Mode> {
    let (size, rate) = text.trim_end_matches("Hz").split_once('@')?;
    let (width, height) = size.split_once('x')?;
    Some(Mode { width: width.parse().ok()?, height: height.parse().ok()?, rate: rate.parse().ok()? })
}

/// Runs a monitor at another refresh rate. On Omarchy the choice is also kept for the next login.
pub fn set_rate(monitor: &Monitor, rate: f32) -> Result<(), String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    if monitor.name.is_empty() || !monitor.name.chars().all(plain) {
        return Err(format!("{:?} is not the name of a monitor.", monitor.name));
    }
    let (name, m) = (&monitor.name, monitor.mode);
    let mode = format!("{}x{}@{rate:.2}", m.width, m.height);
    let kept = Command::new("omarchy-hyprland-monitor-resolution").args(["--monitor", name, &mode]).output();
    let done = match kept {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let (x, y) = monitor.position;
            let rule = format!(
                "hl.monitor({{ output = \"{name}\", mode = \"{mode}\", position = \"{x}x{y}\", scale = {} }})",
                monitor.scale
            );
            Command::new("hyprctl").args(["eval", &rule]).output()
        }
        other => other,
    };
    match done {
        Err(e) => return Err(format!("The compositor could not be asked ({e}).")),
        Ok(out) if !out.status.success() => {
            let why = String::from_utf8_lossy(&out.stderr);
            return Err(why.lines().next().unwrap_or("The compositor refused.").to_owned());
        }
        Ok(_) => {}
    }
    // Being asked is not the same as doing it: the screen goes dark for a moment and may come
    // back as it was.
    let runs = || monitors()?.into_iter().find(|m| m.name == *name).map(|m| m.mode.rate);
    for _ in 0..20 {
        if runs().is_some_and(|now| (now - rate).abs() < 1.0) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(format!("{name} does not run at {rate:.0} Hz."))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = "Monitor eDP-1 (ID 0):\n\t1920x1080@165.00400 at 0x0\n\tdescription: LG Display 0x076D\n\
        \tmake: LG Display\n\tmodel: 0x076D\n\tserial: \n\tscale: 1.25\n\tvrr: true\n\
        \tavailableModes: 1920x1080@60.00Hz 1920x1080@165.00Hz 1920x1080@59.94Hz 1680x1050@165.00Hz \n\
        \thardwareDetails:\n\t\tbackend: drm\n\n\
        Monitor DP-1 (ID 1):\n\t2560x1440@85.00000 at -1920x40\n\tmake: Microstep\n\tmodel: MSI MP2412\n\tvrr: false\n\n";

    #[test]
    fn reads_what_hyprland_says() {
        let found = parse(ANSWER);
        assert_eq!(found.len(), 2);
        let (panel, other) = (&found[0], &found[1]);
        assert_eq!((panel.name.as_str(), panel.model.as_str()), ("eDP-1", "LG Display 0x076D"));
        assert_eq!(panel.mode, Mode { width: 1920, height: 1080, rate: 165.004 });
        assert_eq!((panel.scale, panel.vrr), (1.25, true));
        assert_eq!(panel.rates(), [165.0, 60.0]);
        assert_eq!((other.position, other.scale, other.vrr), ((-1920, 40), 1.0, false));
        assert_eq!(other.model, "MSI MP2412");
        assert!(other.rates().is_empty());
        assert!(parse("couldn't connect").is_empty());
    }

    #[test]
    fn a_name_that_could_be_code_is_refused() {
        let m = Monitor { name: "DP-1\" })".into(), ..Monitor::default() };
        assert!(set_rate(&m, 60.0).is_err());
        assert!(set_rate(&Monitor::default(), 60.0).is_err());
    }
}
