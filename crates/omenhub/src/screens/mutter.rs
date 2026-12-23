//! GNOME's service for screens, `DisplayConfig`, and Cinnamon's copy of it. Both also run on X11.
//! GNOME asks whether to keep the change and takes it back if nobody answers.

use rune_dbus::{Connection, Value, VarDict};

use super::{Mode, Monitor, PATIENCE, full_name};

/// The name on the session bus, which is also the interface.
pub const GNOME: &str = "org.gnome.Mutter.DisplayConfig";
pub const CINNAMON: &str = "org.cinnamon.Muffin.DisplayConfig";

/// Connector, vendor, product and serial number.
type Id = (String, String, String, String);
/// Name, width, height, refresh rate, preferred scale, all scales, properties.
type ModeLine = (String, i32, i32, f64, f64, Vec<f64>, VarDict);
type MonitorLine = (Id, Vec<ModeLine>, VarDict);
/// Left, top, scale, rotation, whether it is the main one, the monitors that show it, properties.
type Area = (i32, i32, f64, u32, bool, Vec<Id>, VarDict);
/// A number for this state, which a change has to name, and everything there is.
type State = (u32, Vec<MonitorLine>, Vec<Area>, VarDict);

/// The same for a change: each monitor with the name of its mode.
type NewArea = (i32, i32, f64, u32, bool, Vec<(String, String, VarDict)>);

/// Keep it for the next login.
const PERSISTENT: u32 = 2;

pub fn read(service: &str) -> Result<Vec<Monitor>, String> {
    Ok(monitors(&state(&connect(service)?, service)?))
}

pub fn set(service: &str, name: &str, mode: Mode) -> Result<(), String> {
    let bus = connect(service)?;
    let state = state(&bus, service)?;
    let areas = changed(&state, name, mode).ok_or_else(|| format!("{name} has changed in the meantime."))?;
    let mut properties = VarDict::new();
    if flag(&state.3, "supports-changing-layout-mode") {
        properties.extend(state.3.get("layout-mode").map(|v| ("layout-mode".to_owned(), v.clone())));
    }
    let change = (state.0, PERSISTENT, areas, properties);
    bus.call(Some(service), &path(service), Some(service), "ApplyMonitorsConfig", &change, PATIENCE * 4)
        .map_err(|e| format!("The desktop refused: {e}"))
}

fn connect(service: &str) -> Result<Connection, String> {
    let bus = Connection::session_timeout(PATIENCE).map_err(|e| format!("There is no session bus ({e})."))?;
    // Asking for a name that nobody has could start a program.
    match bus.name_has_owner(service, PATIENCE) {
        Ok(true) => Ok(bus),
        _ => Err(format!("{service} is not here.")),
    }
}

fn state(bus: &Connection, service: &str) -> Result<State, String> {
    bus.call(Some(service), &path(service), Some(service), "GetCurrentState", &(), PATIENCE)
        .map_err(|e| format!("The desktop does not say what it shows ({e})."))
}

/// `org.gnome.Mutter.DisplayConfig` lives at `/org/gnome/Mutter/DisplayConfig`.
fn path(service: &str) -> String {
    format!("/{}", service.replace('.', "/"))
}

fn flag(properties: &VarDict, name: &str) -> bool {
    properties.get(name).and_then(|v| v.unwrap_variants().as_bool()) == Some(true)
}

fn varies(mode: &ModeLine) -> bool {
    mode.6.get("refresh-rate-mode").and_then(|v| v.unwrap_variants().as_str()) == Some("variable")
}

fn mode_of(line: &ModeLine) -> Mode {
    Mode { width: line.1.max(0).cast_unsigned(), height: line.2.max(0).cast_unsigned(), rate: line.3 as f32 }
}

fn current(monitor: &MonitorLine) -> Option<&ModeLine> {
    monitor.1.iter().find(|m| flag(&m.6, "is-current"))
}

fn monitors((_, monitors, areas, _): &State) -> Vec<Monitor> {
    let scale = |id: &Id| areas.iter().find(|a| a.5.contains(id)).map_or(1.0, |a| a.2 as f32);
    // One that is switched off has no current mode.
    let on = monitors.iter().filter_map(|m| current(m).map(|mode| (m, mode)));
    on.map(|(line, mode)| {
        let (id, modes, properties) = line;
        let named = properties.get("display-name").and_then(|v| v.unwrap_variants().as_str());
        Monitor {
            name: id.0.clone(),
            model: named.map_or_else(|| full_name(&id.1, &id.2), str::to_owned),
            mode: mode_of(mode),
            scale: scale(id),
            vrr: varies(mode),
            modes: modes.iter().map(mode_of).collect(),
        }
    })
    .collect()
}

/// Everything as it is, but for the mode of one monitor.
fn changed((_, monitors, areas, _): &State, name: &str, mode: Mode) -> Option<Vec<NewArea>> {
    let line = monitors.iter().find(|m| m.0.0 == name)?;
    let follows = current(line).is_some_and(varies);
    let mut fitting = line.1.iter().filter(|m| mode_of(m) == mode);
    // It comes twice where the rate can vary. That is another choice, which stays as it is.
    let wanted = fitting.clone().find(|m| varies(m) == follows).or_else(|| fitting.next())?;

    let monitor = |id: &Id| {
        let line = monitors.iter().find(|m| m.0 == *id)?;
        let mode = if id.0 == name { wanted } else { current(line)? };
        // What is left out goes back to normal.
        let mut kept = VarDict::new();
        kept.extend(line.2.get("color-mode").map(|v| ("color-mode".to_owned(), v.clone())));
        if flag(&line.2, "is-underscanning") {
            kept.insert("underscanning".to_owned(), Value::Bool(true));
        }
        Some((id.0.clone(), mode.0.clone(), kept))
    };
    areas
        .iter()
        .map(|a| Some((a.0, a.1, a.2, a.3, a.4, a.5.iter().map(monitor).collect::<Option<Vec<_>>>()?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(connector: &str) -> Id {
        (connector.into(), "LGD".into(), "0x076d".into(), "0x0".into())
    }

    fn properties(all: &[(&str, Value)]) -> VarDict {
        all.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect()
    }

    fn line(rate: f64, variable: bool, current: bool) -> ModeLine {
        let name = format!("1920x1080@{rate}{}", if variable { "+vrr" } else { "" });
        let mode = if variable { "variable" } else { "fixed" };
        let about = [("is-current", Value::Bool(current)), ("refresh-rate-mode", mode.into())];
        (name, 1920, 1080, rate, 1.25, vec![1.0, 1.25], properties(&about[usize::from(!current)..]))
    }

    fn sample() -> State {
        let panel = vec![line(165.004, false, false), line(165.004, true, true), line(60.0, false, false), line(60.0, true, false)];
        let other = vec![line(75.0, false, true), line(60.0, false, false)];
        let dark = vec![line(60.0, false, false)];
        let about = |name: &str| properties(&[("display-name", name.into()), ("color-mode", Value::U32(1))]);
        let monitors = vec![
            (id("eDP-1"), panel, about("Built-in display")),
            (id("DP-1"), other, VarDict::new()),
            (id("HDMI-1"), dark, VarDict::new()),
        ];
        let areas = vec![
            (0, 0, 1.25, 0, true, vec![id("eDP-1")], VarDict::new()),
            (1536, 40, 1.0, 1, false, vec![id("DP-1")], VarDict::new()),
        ];
        (9, monitors, areas, VarDict::new())
    }

    #[test]
    fn reads_the_screens_that_are_on() {
        let found = monitors(&sample());
        assert_eq!(found.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["eDP-1", "DP-1"]);
        let panel = &found[0];
        assert_eq!((panel.model.as_str(), panel.scale, panel.vrr), ("Built-in display", 1.25, true));
        assert_eq!(panel.mode, Mode { width: 1920, height: 1080, rate: 165.004 });
        assert_eq!(panel.rates(), [165.004, 60.0]);
        assert_eq!((found[1].model.as_str(), found[1].vrr), ("LGD 0x076d", false));
    }

    #[test]
    fn a_change_leaves_everything_else_as_it_is() {
        let slow = Mode { width: 1920, height: 1080, rate: 60.0 };
        let areas = changed(&sample(), "eDP-1", slow).expect("there");
        let kept = properties(&[("color-mode", Value::U32(1))]);
        assert_eq!(areas[0], (0, 0, 1.25, 0, true, vec![("eDP-1".into(), "1920x1080@60+vrr".into(), kept)]));
        assert_eq!(areas[1], (1536, 40, 1.0, 1, false, vec![("DP-1".into(), "1920x1080@75".into(), VarDict::new())]));
        assert_eq!(areas.len(), 2, "what is off stays off");
        assert_eq!(changed(&sample(), "DP-9", slow), None);
        assert_eq!(changed(&sample(), "eDP-1", Mode { rate: 90.0, ..slow }), None);
    }

    #[test]
    fn the_object_is_named_like_the_service() {
        assert_eq!(path(GNOME), "/org/gnome/Mutter/DisplayConfig");
        assert_eq!(path(CINNAMON), "/org/cinnamon/Muffin/DisplayConfig");
    }
}
