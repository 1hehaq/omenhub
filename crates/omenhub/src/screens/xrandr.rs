//! X11, by its own command `xrandr`.

use super::{Mode, Monitor, command};

const PROGRAM: &str = "xrandr";

pub fn read() -> Result<Vec<Monitor>, String> {
    // Not looking for new screens, which makes the picture stutter.
    Ok(parse(&command(PROGRAM, &["--current"])?))
}

pub fn set(name: &str, mode: Mode) -> Result<(), String> {
    let size = format!("{}x{}", mode.width, mode.height);
    command(PROGRAM, &["--output", name, "--mode", &size, "--rate", &format!("{:.2}", mode.rate)]).map(drop)
}

fn parse(answer: &str) -> Vec<Monitor> {
    let mut found: Vec<Monitor> = Vec::new();
    // Below a screen that is not connected can be modes that somebody added.
    let mut connected = false;
    for line in answer.lines() {
        if !line.starts_with(char::is_whitespace) {
            let mut words = line.split_whitespace();
            let (Some(name), Some("connected")) = (words.next(), words.next()) else {
                connected = false;
                continue;
            };
            connected = true;
            found.push(Monitor { name: name.to_owned(), model: name.to_owned(), scale: 1.0, ..Monitor::default() });
            continue;
        }
        let Some(monitor) = found.last_mut().filter(|_| connected) else { continue };
        let mut words = line.split_whitespace();
        // `1920x1080i` has half the lines at a time, and is not worth offering.
        let size = words.next().and_then(|w| w.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
        let Some((width, height)) = size else { continue };
        for word in words {
            // `165.00*+`: the star is on the one that runs.
            let Ok(rate) = word.trim_end_matches(['*', '+']).parse() else { continue };
            let mode = Mode { width, height, rate };
            if word.contains('*') {
                monitor.mode = mode;
            }
            monitor.modes.push(mode);
        }
    }
    found.retain(|m| m.mode.width > 0);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = "\
Screen 0: minimum 320 x 200, current 4480 x 1440, maximum 16384 x 16384
eDP-1 connected primary 1920x1080+0+0 (normal left inverted right x axis y axis) 344mm x 194mm
   1920x1080    165.00*+  60.00    59.97  
   1680x1050    59.95 +  59.88  
   1920x1080i   60.00  
HDMI-1 disconnected (normal left inverted right x axis y axis)
  1280x720 (0x4b) 74.250MHz +HSync +VSync
DP-1 connected 2560x1440+1920+0 (normal left inverted right x axis y axis) 597mm x 336mm
   2560x1440     59.95 +  74.97* 
DP-2 connected (normal left inverted right x axis y axis)
   1920x1080     60.00 +
";

    #[test]
    fn reads_the_screens_that_are_on() {
        let found = parse(ANSWER);
        assert_eq!(found.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["eDP-1", "DP-1"]);
        assert_eq!(found[0].mode, Mode { width: 1920, height: 1080, rate: 165.0 });
        assert_eq!(found[0].rates(), [165.0, 60.0]);
        assert_eq!(found[0].modes.len(), 5);
        assert_eq!(found[1].mode, Mode { width: 2560, height: 1440, rate: 74.97 });
        assert!(parse("Can't open display").is_empty());
    }
}
