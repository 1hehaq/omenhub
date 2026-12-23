//! KDE Plasma, by its own command `kscreen-doctor`.

use rune_json::Value;

use super::{Mode, Monitor, command};

const PROGRAM: &str = "kscreen-doctor";

pub fn read() -> Result<Vec<Monitor>, String> {
    Ok(parse(&command(PROGRAM, &["--json"])?).into_iter().map(|(monitor, _)| monitor).collect())
}

pub fn set(name: &str, mode: Mode) -> Result<(), String> {
    let found = parse(&command(PROGRAM, &["--json"])?);
    let wanted = found.iter().find(|(m, _)| m.name == name).and_then(|(m, ids)| {
        let i = m.modes.iter().position(|m| *m == mode)?;
        ids.get(i)
    });
    let wanted = wanted.ok_or_else(|| format!("{name} has changed in the meantime."))?;
    command(PROGRAM, &[&format!("output.{name}.mode.{wanted}")]).map(drop)
}

/// The screens that are on, each with the names of its modes.
fn parse(answer: &str) -> Vec<(Monitor, Vec<String>)> {
    // The program may say something before.
    let json = answer.find('{').and_then(|at| rune_json::parse_owned(&answer[at..]).ok());
    let json = json.unwrap_or(Value::Null);
    list(&json, "outputs").iter().filter_map(output).collect()
}

fn output(o: &Value) -> Option<(Monitor, Vec<String>)> {
    // It says whether a screen is on only of those that can be switched off.
    let says = |key| o.get(key).and_then(Value::as_bool);
    if says("connected") != Some(true) || says("enabled") == Some(false) {
        return None;
    }
    let (ids, modes): (Vec<String>, Vec<Mode>) = list(o, "modes").iter().filter_map(|m| Some((word(m, "id")?, mode(m)?))).unzip();
    let now = word(o, "currentModeId")?;
    let mode = modes.get(ids.iter().position(|id| *id == now)?).copied()?;
    let name = word(o, "name")?;
    // It does not say who made it.
    let model = name.clone();
    // Never, automatic, always.
    let vrr = number(o, "vrrPolicy").is_some_and(|policy| policy > 0.0);
    let scale = number(o, "scale").filter(|s| *s > 0.0).unwrap_or(1.0) as f32;
    Some((Monitor { name, model, mode, scale, vrr, modes }, ids))
}

fn mode(m: &Value) -> Option<Mode> {
    let size = m.get("size")?;
    let side = |key| number(size, key).map(|n| n as u32);
    Some(Mode { width: side("width")?, height: side("height")?, rate: number(m, "refreshRate")? as f32 })
}

fn list<'a>(object: &'a Value, key: &str) -> &'a [Value] {
    object.get(key).and_then(Value::as_array).unwrap_or_default()
}

fn number(object: &Value, key: &str) -> Option<f64> {
    object.get(key)?.as_f64()
}

/// Names are text in some versions and numbers in others.
fn word(object: &Value, key: &str) -> Option<String> {
    let value = object.get(key)?;
    value.as_str().map(str::to_owned).or_else(|| value.as_u64().map(|n| n.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"kscreen.doctor: something it wants to say
{ "features": 495, "outputs": [
  { "id": 1, "name": "eDP-1", "type": 7, "connected": true, "enabled": true, "priority": 1, "scale": 1.25,
    "currentModeId": "2", "pos": { "x": 0, "y": 0 }, "size": { "width": 1920, "height": 1080 }, "vrrPolicy": 1,
    "modes": [
      { "id": "1", "name": "1920x1080@60", "refreshRate": 60, "size": { "height": 1080, "width": 1920 } },
      { "id": "2", "name": "1920x1080@165", "refreshRate": 165.0040054321289, "size": { "height": 1080, "width": 1920 } } ] },
  { "id": 2, "name": "HDMI-A-1", "connected": true, "enabled": false, "currentModeId": "", "modes": [] },
  { "id": 3, "name": "DP-1", "connected": true, "scale": 1, "currentModeId": 5,
    "modes": [ { "id": 5, "name": "2560x1440@144", "refreshRate": 143.9, "size": { "height": 1440, "width": 2560 } } ] } ],
  "tabletModeAvailable": false }"#;

    #[test]
    fn reads_the_screens_that_are_on() {
        let found = parse(ANSWER);
        assert_eq!(found.iter().map(|(m, _)| m.name.as_str()).collect::<Vec<_>>(), ["eDP-1", "DP-1"]);
        let (panel, ids) = &found[0];
        assert_eq!(panel.mode, Mode { width: 1920, height: 1080, rate: 165.004 });
        assert_eq!((panel.scale, panel.vrr), (1.25, true));
        assert_eq!(panel.rates(), [165.004, 60.0]);
        assert_eq!(ids, &["1", "2"]);
        let (other, ids) = &found[1];
        assert_eq!((other.vrr, other.mode.height), (false, 1440));
        assert_eq!(ids, &["5"]);
    }

    #[test]
    fn an_answer_that_makes_no_sense_has_no_screens() {
        for answer in ["", "no backend", "{", "[1, 2]", r#"{"outputs": 7}"#, r#"{"outputs": [3, {"name": "eDP-1"}]}"#] {
            assert!(parse(answer).is_empty(), "{answer}");
        }
    }
}
