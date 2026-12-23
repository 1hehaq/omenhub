//! omenctl, omenhub on the command line.

use std::env::args;
use std::fmt::Write as _;
use std::io::{self, BufReader, ErrorKind};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use omen_core::wire::{Report, Request, SOCKET};
use omen_core::{Caps, Effect, FanMode, FanState, Gpu, Lighting, Mux, Rgb, Settings, Status};
use omen_hw::{Machine, Root, Sample, Sampler};

const HELP: &str = "\
omenctl - omenhub on the command line

Usage: omenctl [COMMAND]

  status                       what the laptop is doing (the default)
  json                         the same for status bars and scripts
  profile <eco|balanced|performance>
  fan auto|curve|max           who drives the fans in the current profile
  fan <RPM> [RPM]              fixed speeds: both fans, or CPU fan and GPU fan
  cpu <WATTS>|default          CPU package limit in the current profile
  gpu profile|base|dynamic|max extra GPU power in the current profile
  light <EFFECT> [COLOUR...]   static, breathing, cycle, wave or temperature; one RRGGBB for the
                               whole keyboard, or four: left, WASD, centre, right
  light on|off
  light brightness <0-100>
  light speed <1-10>
  light release                leave the keyboard to the firmware again
  charge <50-95>|off           stop charging at this level
  graphics hybrid|discrete     which GPU drives the built-in display after the next start
  wifi-saving on|off|system    let Wi-Fi sleep between packets, keep it awake for faster answers, or
                               leave that to the system
  untested allow|refuse        use what nobody has tried on this model yet, or leave it to the
                               firmware
  key <COMMAND...>             run a command at every press of the OMEN key, until another one takes
                               its place
  key off                      stop the one that does

Options:
  -V, --version
  -h, --help";

fn main() -> ExitCode {
    let args: Vec<String> = args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&words) {
        Ok(text) => {
            if !text.is_empty() {
                println!("{}", text.trim_end());
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("omenctl: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(words: &[&str]) -> Result<String, String> {
    match words {
        ["-h" | "--help" | "help"] => Ok(HELP.into()),
        ["-V" | "--version"] => Ok(format!("omenctl {}", env!("CARGO_PKG_VERSION"))),
        [] | ["status"] => {
            let sample = sample();
            Ok(describe(&Machine::read(&Root::default()), &sample, Service::connect()?.full_state(&sample).as_ref().ok()))
        }
        ["json"] => {
            let sample = sample();
            let state = Service::connect().and_then(|mut s| s.full_state(&sample));
            Ok(json(&sample, state.as_ref().ok()))
        }
        ["profile", profile] => Service::connect()?.ask(&Request::Profile(profile.parse()?)),
        ["graphics", mux] => {
            let mux: Mux = mux.parse()?;
            Service::connect()?.ask(&Request::Mux(mux))?;
            Ok("This takes effect at the next start.".into())
        }
        ["key"] => Err("say which command the OMEN key should run".into()),
        ["key", "off"] => Service::connect()?.ask(&Request::Key(false)),
        ["key", command @ ..] => follow_key(command),
        _ => {
            let mut service = Service::connect()?;
            let (settings, status) = service.state()?;
            let changed = change(settings, &status, words)?;
            service.ask(&Request::Apply(changed))
        }
    }
}

/// How long to wait for a service that is not there, or that is being restarted.
const RETRY: Duration = Duration::from_secs(3);

/// Runs a command whenever the OMEN key is pressed. It comes back when somebody else is told about
/// the key instead.
fn follow_key(command: &[&str]) -> Result<String, String> {
    let mut let_in = false;
    loop {
        match Service::open() {
            Ok(mut service) => match service.ask(&Request::Key(true)) {
                Ok(_) => {
                    let_in = true;
                    loop {
                        match service.hear(Duration::from_secs(3600)) {
                            Ok(Some(Report::Key)) => start(command)?,
                            Ok(Some(Report::Bye)) => return Ok(String::new()),
                            Ok(_) => {}
                            Err(_) => break,
                        }
                    }
                }
                // It is going away right now, or somebody else sits at the laptop for a while.
                Err(_) if let_in => {}
                Err(e) => return Err(e),
            },
            Err(e) if is_not_there(&e) => {}
            Err(e) => return Err(why_not(&e)),
        }
        thread::sleep(RETRY);
    }
}

/// Starts a program without waiting for its end.
fn start(command: &[&str]) -> Result<(), String> {
    let [program, args @ ..] = command else { return Ok(()) };
    let mut child = Command::new(program);
    child.args(args).stdin(Stdio::null());
    let mut child = child.spawn().map_err(|e| format!("{program}: {e}"))?;
    // Somebody has to ask how it went, or it stays in the list of processes.
    thread::spawn(move || child.wait());
    Ok(())
}

/// The settings after one command.
fn change(mut settings: Settings, status: &Status, words: &[&str]) -> Result<Settings, String> {
    let (caps, untested) = (status.caps, status.untested);
    match words {
        ["fan", ..] => need(status, caps.fans, untested.fans, "fan control")?,
        ["cpu", ..] => need(status, caps.cpu_limit, untested.cpu_limit, "processor limit")?,
        ["gpu", ..] => need(status, caps.gpu_boost, untested.gpu_boost, "extra graphics power")?,
        ["light", ..] => need(status, caps.lighting, untested.lighting, "keyboard light")?,
        ["charge", ..] => need(status, caps.charge, untested.charge, "charge limit")?,
        _ => {}
    }
    let tuning = |s: &mut Settings, change: &dyn Fn(&mut omen_core::Tuning)| change(s.tuning_mut(status.active_profile()));
    // Whoever asks for a colour wants to see it, so everything but "off" also lights the keyboard.
    let light = |s: &mut Settings, change: &dyn Fn(&mut Lighting)| {
        s.lighting = s.light_now(status);
        (s.lighting.control, s.lighting.on) = (true, true);
        change(&mut s.lighting);
    };
    match words {
        ["fan", mode] if mode.parse::<FanMode>().is_ok_and(|m| m != FanMode::Manual) => {
            let mode = mode.parse()?;
            tuning(&mut settings, &|t| t.fan_mode = mode);
        }
        ["fan", cpu] => tuning(&mut settings, &manual(cpu, cpu)?),
        ["fan", cpu, gpu] => tuning(&mut settings, &manual(cpu, gpu)?),
        ["cpu", "default"] => tuning(&mut settings, &|t| t.cpu_limit = None),
        ["cpu", watts] => {
            let watts = number(watts.trim_end_matches(['w', 'W']))?;
            tuning(&mut settings, &|t| t.cpu_limit = Some(watts));
        }
        ["gpu", boost] => {
            let boost = boost.parse()?;
            tuning(&mut settings, &|t| t.gpu_boost = boost);
        }
        ["light", "release"] => settings.lighting.control = false,
        ["light", "on"] => light(&mut settings, &|_| ()),
        ["light", "off"] => light(&mut settings, &|l| l.on = false),
        ["light", "brightness", percent] => {
            let percent = number(percent.trim_end_matches('%'))?;
            light(&mut settings, &|l| l.brightness = percent);
        }
        ["light", "speed", speed] => {
            let speed = number(speed)?;
            light(&mut settings, &|l| l.speed = speed);
        }
        ["light", effect, colors @ ..] => {
            let effect: Effect = effect.parse()?;
            let colors: Vec<Rgb> = colors.iter().map(|c| c.parse()).collect::<Result<_, _>>()?;
            // The keyboard as one sees it, from left to right; the firmware starts at the right.
            let colors = match colors[..] {
                [] => None,
                [all] => Some([all; 4]),
                [left, wasd, centre, right] => Some([right, centre, left, wasd]),
                _ => return Err("give one colour, or four: left, WASD, centre, right".into()),
            };
            light(&mut settings, &|l| {
                l.effect = effect;
                l.colors = colors.unwrap_or(l.colors);
            });
        }
        ["charge", "off"] => settings.battery.limit = None,
        ["charge", percent] => settings.battery.limit = Some(number(percent.trim_end_matches('%'))?),
        ["wifi-saving", "on"] => settings.wifi_saving = Some(true),
        ["wifi-saving", "off"] => settings.wifi_saving = Some(false),
        ["wifi-saving", "system"] => settings.wifi_saving = None,
        ["untested", "allow"] => settings.untested = true,
        ["untested", "refuse"] => settings.untested = false,
        _ => return Err(format!("\"{}\" is not a command; try --help", words.join(" "))),
    }
    // The same checks the service makes, for the same message without a round trip.
    let settings = Settings::parse(&settings.to_text())?;
    settings.check(status).map(|()| settings)
}

/// Says why a control does nothing here, before somebody wonders.
fn need(status: &Status, able: bool, untested: bool, what: &str) -> Result<(), String> {
    match status {
        _ if able => Ok(()),
        _ if untested => Err(format!("the {what} has not been tried on this model yet; \"omenctl untested allow\" uses it all the same")),
        Status { module: false, .. } => Err(format!("there is no {what} without omenhub's kernel module")),
        _ => Err(format!("this laptop offers no {what}")),
    }
}

fn manual(cpu: &str, gpu: &str) -> Result<impl Fn(&mut omen_core::Tuning) + use<>, String> {
    let speeds = [number(cpu)?, number(gpu)?];
    Ok(move |t: &mut omen_core::Tuning| {
        t.fan_mode = FanMode::Manual;
        t.manual = speeds;
    })
}

fn number<T: std::str::FromStr>(word: &str) -> Result<T, String> {
    word.parse().map_err(|_| format!("\"{word}\" is not a number that fits here"))
}

const FORBIDDEN: &str = "only whoever sits at the laptop, its administrators and members of the group omenhub may do this";

/// A connection to omenhubd.
struct Service {
    reader: BufReader<UnixStream>,
    stream: UnixStream,
}

impl Service {
    fn connect() -> Result<Service, String> {
        Service::open().map_err(|e| why_not(&e))
    }

    fn open() -> io::Result<Service> {
        let path = std::env::var_os("OMENHUB_SOCKET").map_or_else(|| PathBuf::from(SOCKET), PathBuf::from);
        Service::new(UnixStream::connect(path)?)
    }

    fn new(stream: UnixStream) -> io::Result<Service> {
        Ok(Service { reader: BufReader::new(stream.try_clone()?), stream })
    }

    /// The next report, or `None` if nothing comes within the time given.
    fn hear(&mut self, wait: Duration) -> Result<Option<Report>, String> {
        self.stream.set_read_timeout(Some(wait)).map_err(|e| e.to_string())?;
        match Report::read(&mut self.reader) {
            Ok(Some(Report::Forbidden)) => Err(FORBIDDEN.into()),
            Ok(Some(report)) => Ok(Some(report)),
            Ok(None) => Err("omenhubd closed the connection".into()),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(None),
            Err(e) => Err(format!("omenhubd: {e}")),
        }
    }

    fn ask(&mut self, request: &Request) -> Result<String, String> {
        // If the service has hung up already, it may have said why.
        let _ = request.write(&mut self.stream);
        loop {
            match self.hear(Duration::from_secs(5))? {
                Some(Report::Done(result)) => return result.map(|()| String::new()),
                Some(_) => {}
                None => return Err("omenhubd does not answer".into()),
            }
        }
    }

    /// The settings and the first status.
    fn state(&mut self) -> Result<(Settings, Status), String> {
        self.ask(&Request::Watch)?;
        let mut settings = None;
        loop {
            match (self.hear(Duration::from_secs(5))?, &settings) {
                (Some(Report::Settings(s)), _) => settings = Some(s),
                (Some(Report::Status(status)), Some(settings)) => return Ok((settings.clone(), status)),
                (Some(_), _) => {}
                (None, _) => return Err("omenhubd does not answer".into()),
            }
        }
    }

    /// The same, with what the service only looks up while someone watches and `sample` does not
    /// have. That takes it a second, and does not come at all if it cannot be read.
    fn full_state(&mut self, sample: &Sample) -> Result<(Settings, Status), String> {
        let (mut settings, mut status) = self.state()?;
        let end = Instant::now() + Duration::from_millis(1200);
        while status.fan_rpm.is_none() || (sample.package_watts.is_none() && status.cpu_watts.is_none()) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match self.hear(left)? {
                Some(Report::Settings(s)) => settings = s,
                Some(Report::Status(s)) => status = s,
                Some(_) => {}
                None => break,
            }
        }
        Ok((settings, status))
    }
}

fn is_not_there(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused)
}

fn why_not(error: &io::Error) -> String {
    match error.kind() {
        _ if is_not_there(error) => "the service omenhubd is not running".to_owned(),
        ErrorKind::PermissionDenied => FORBIDDEN.to_owned(),
        _ => format!("omenhubd: {error}"),
    }
}

/// Loads are differences, so this looks twice.
fn sample() -> Sample {
    let mut sampler = Sampler::new(Root::default());
    sampler.sample(Instant::now());
    thread::sleep(Duration::from_millis(250));
    sampler.sample(Instant::now())
}

fn describe(machine: &Machine, sample: &Sample, state: Option<&(Settings, Status)>) -> String {
    let mut out = String::new();
    let mut line = |name: &str, value: String| {
        let _ = writeln!(out, "{name:<12}{value}");
    };
    let join = |parts: Vec<Option<String>>| parts.into_iter().flatten().collect::<Vec<_>>().join(", ");

    line("Laptop", format!("{} (board {}, BIOS {})", machine.product, machine.board, machine.bios));
    line(
        "CPU",
        join(vec![
            sample.cpu_temp.map(|t| format!("{t:.0} °C")),
            sample.cpu_load.map(|l| format!("{l:.0} % load")),
            sample.package_watts.or(state.and_then(|(_, status)| status.cpu_watts)).map(|w| format!("{w:.0} W")),
        ]),
    );
    let Some((settings, status)) = state else { return out };
    line(
        "GPU",
        match &status.gpu {
            Gpu::Absent => "not there".into(),
            Gpu::Asleep => "asleep".into(),
            Gpu::Idle => "awake, idle".into(),
            Gpu::Awake(g) => join(vec![
                g.temp.map(|t| format!("{t} °C")),
                g.load.map(|l| format!("{l} % load")),
                g.watts.map(|w| format!("{w:.0} W")),
            ]),
        },
    );
    if let Some(profile) = status.profile {
        line("Profile", profile.to_string());
    }
    let tuning = settings.tuning(status.active_profile());
    if status.caps.cpu_limit {
        line("CPU limit", tuning.cpu_limit.map_or("firmware default".into(), |w| format!("{w} W")));
    }
    if status.caps.gpu_boost {
        line("GPU boost", tuning.gpu_boost.to_string());
    }
    let why = match status.fan_state {
        None => "not controllable",
        Some(FanState::Firmware) => "driven by the firmware",
        Some(FanState::Curve) => "following the curve",
        Some(FanState::Manual) => "at a fixed speed",
        Some(FanState::Max) => "at full speed",
        Some(FanState::HeatFloor) => "raised because a chip is hot",
        Some(FanState::Guard) => "at full speed because a chip is too hot",
        Some(FanState::Fallback) => "in a safe mode after a failure",
    };
    let speeds = status.fan_rpm.map_or(String::new(), |[cpu, gpu]| format!("CPU {cpu} rpm, GPU {gpu} rpm, "));
    line("Fans", format!("{speeds}{why}"));
    if status.caps.lighting {
        let light = settings.light_now(status);
        let how = match (light.on, light.control) {
            (false, _) => "dark".into(),
            (true, false) => "lit by the firmware".into(),
            (true, true) => format!("{}, brightness {} %", light.effect, light.brightness),
        };
        line("Keyboard", how);
    }
    if let Some(battery) = &sample.battery {
        let limit = settings.battery.limit.map(|l| format!("stops at {l} %"));
        line("Battery", join(vec![Some(format!("{} %", battery.percent)), limit]));
    }
    if let Some(saving) = settings.wifi_saving {
        line("Wi-Fi", format!("{} between packets", if saving { "sleeps" } else { "stays awake" }));
    }
    if let Some(mux) = status.mux_next {
        let later = if status.mux != status.mux_next { " after the next start" } else { "" };
        line("Graphics", format!("{mux}{later}"));
    }
    if status.untested != Caps::default() {
        let how = if settings.untested { "used all the same" } else { "not used, because nobody has tried it on this model yet" };
        line("Untested", format!("{}: {how}", status.untested.names().join(", ")));
    }
    if let Some(alert) = &status.alert {
        line("Warning", alert.clone());
    }
    if !status.module {
        let why = status.module_note.as_ref().map(|n| format!(" {n}")).unwrap_or_default();
        line("Note", format!("Most controls are missing without the kernel module.{why}"));
    }
    out
}

/// One flat JSON object. Values that are not known are left out.
fn json(sample: &Sample, state: Option<&(Settings, Status)>) -> String {
    let mut fields: Vec<(&str, String)> = Vec::new();
    let mut put = |name, value: Option<String>| fields.extend(value.map(|v| (name, v)));
    let text = |s: &str| {
        let mut quoted = String::from("\"");
        for c in s.chars() {
            match c {
                '"' | '\\' => quoted.extend(['\\', c]),
                c if c.is_control() => {
                    let _ = write!(quoted, "\\u{:04x}", c as u32);
                }
                c => quoted.push(c),
            }
        }
        quoted + "\""
    };
    let one = |v: f32| format!("{v:.1}");
    put("cpu_temp", sample.cpu_temp.map(one));
    put("cpu_load", sample.cpu_load.map(one));
    put("cpu_watts", sample.package_watts.or(state.and_then(|(_, status)| status.cpu_watts)).map(one));
    if let Some(battery) = &sample.battery {
        put("battery", Some(battery.percent.to_string()));
    }
    if let Some((settings, status)) = state {
        put("profile", status.profile.map(|p| text(p.id())));
        put("fan_mode", status.profile.map(|p| text(settings.tuning(p).fan_mode.id())));
        put("fan_state", status.fan_state.map(|s| text(s.id())));
        put("fan_cpu", status.fan_rpm.map(|r| r[0].to_string()));
        put("fan_gpu", status.fan_rpm.map(|r| r[1].to_string()));
        let gpu = match status.gpu {
            Gpu::Absent => "absent",
            Gpu::Asleep => "asleep",
            Gpu::Idle => "idle",
            Gpu::Awake(g) => {
                put("gpu_temp", g.temp.map(|t| t.to_string()));
                put("gpu_load", g.load.map(|l| l.to_string()));
                put("gpu_watts", g.watts.map(one));
                "awake"
            }
        };
        put("gpu", Some(text(gpu)));
        put("alert", status.alert.as_deref().map(text));
    }
    let fields: Vec<String> = fields.into_iter().map(|(name, value)| format!("\"{name}\": {value}")).collect();
    format!("{{{}}}", fields.join(", "))
}

#[cfg(test)]
mod tests {
    use omen_core::{GpuBoost, Profile, Zone};

    use super::*;

    const ALL: &str = "profile fans lighting cpu_limit gpu_boost charge mux key";

    fn laptop() -> Status {
        let (fan_range, cpu_range) = (Some([2000, 6200]), Some([30, 60]));
        Status { module: true, caps: Caps::from_words(ALL), fan_range, cpu_range, ..Status::default() }
    }

    fn on(status: &Status, command: &str) -> Result<Settings, String> {
        change(Settings::default(), status, &command.split(' ').collect::<Vec<_>>())
    }

    fn after(command: &str) -> Result<Settings, String> {
        on(&Status { profile: Some(Profile::Balanced), ..laptop() }, command)
    }

    #[test]
    fn a_refusal_is_heard_even_if_the_service_hung_up_first() {
        let (here, mut there) = UnixStream::pair().expect("pair");
        Report::Forbidden.write(&mut there).expect("write");
        drop(there);
        let mut service = Service::new(here).expect("connected");
        assert_eq!(service.ask(&Request::Profile(Profile::Eco)), Err(FORBIDDEN.to_owned()));
    }

    #[test]
    fn commands_change_what_they_say() {
        let tuning = |command| after(command).expect(command).tuning(Profile::Balanced).clone();
        assert_eq!(tuning("fan max").fan_mode, FanMode::Max);
        assert_eq!((tuning("fan 3000").fan_mode, tuning("fan 3000").manual), (FanMode::Manual, [3000, 3000]));
        assert_eq!(tuning("fan 3000 4000").manual, [3000, 4000]);
        assert_eq!(tuning("cpu 55W").cpu_limit, Some(55));
        assert_eq!(tuning("gpu max").gpu_boost, GpuBoost::Max);
        assert_eq!(after("charge 80%").expect("valid").battery.limit, Some(80));
        assert_eq!(after("charge off").expect("valid").battery.limit, None);
        let saving = |command| after(command).expect(command).wifi_saving;
        assert_eq!(["wifi-saving on", "wifi-saving off", "wifi-saving system"].map(saving), [Some(true), Some(false), None]);

        let light = after("light static FF0000 00FF00 0000FF FFFFFF").expect("valid").lighting;
        assert_eq!(light.colors[Zone::Left as usize], Rgb::new(255, 0, 0));
        assert_eq!(light.colors[Zone::Wasd as usize], Rgb::new(0, 255, 0));
        assert_eq!(light.colors[Zone::Right as usize], Rgb::WHITE);
        let light = after("light brightness 40").expect("valid").lighting;
        assert_eq!((light.brightness, light.effect), (40, Effect::Static));
    }

    #[test]
    fn a_light_goes_off_and_comes_back_as_it_was() {
        let red = Status { lit: Some(true), colors: Some([Rgb::new(255, 0, 0); 4]), ..laptop() };
        let then = |s: Settings, command: &str| {
            let words: Vec<&str> = command.split(' ').collect();
            change(s, &red, &words).expect(command).lighting
        };
        let with = |lighting| Settings { lighting, ..Settings::default() };
        let off = then(Settings::default(), "light off");
        assert!(off.control && !off.on, "also when the firmware lit it");
        assert_eq!(off.colors, [Rgb::new(255, 0, 0); 4]);
        let wave = then(with(off), "light wave 20C040");
        assert!(wave.on, "a new effect is there to be seen");
        let off = then(with(wave), "light off");
        assert_eq!(Lighting { on: true, ..off }, wave);
        assert_eq!(then(with(off), "light on"), wave);
        assert!(!then(with(off), "light release").control);
    }

    #[test]
    fn unsafe_and_senseless_commands_are_refused() {
        for command in [
            "fan 0", "fan 1999", "fan 3000 9000", "fan off", "fan manual", "cpu 90", "cpu 256", "charge 20",
            "light rainbow", "light static FF0000 00FF00", "light static red", "light brightness 101", "wifi-saving",
            "wifi-saving maybe", "dance",
        ] {
            assert!(after(command).is_err(), "{command} was accepted");
        }
    }

    #[test]
    fn a_command_this_laptop_cannot_follow_says_why() {
        let small = Status { fan_range: Some([2000, 5500]), ..laptop() };
        let mut fitting = Settings::default();
        fitting.fit(&small);
        let fan = |rpm| change(fitting.clone(), &small, &["fan", rpm]).map(|s| s.tuning(Profile::Balanced).manual);
        assert_eq!(fan("5500"), Ok([5500, 5500]), "a laptop without profiles goes by Balanced");
        assert_eq!(fan("6000"), Err("balanced.fan.manual: 6000 rpm is outside 2000–5500 rpm".into()));

        let bare = Status { caps: Caps::from_words("lighting"), untested: Caps::from_words("fans charge"), ..laptop() };
        assert!(on(&bare, "light off").is_ok());
        for command in ["fan max", "charge 80"] {
            assert!(on(&bare, command).expect_err(command).contains("omenctl untested allow"), "{command}");
        }
        assert_eq!(on(&bare, "cpu 45"), Err("this laptop offers no processor limit".into()));
        let absent = Status { module: false, ..Status::default() };
        assert!(on(&absent, "fan max").expect_err("no module").contains("kernel module"));
        assert!(on(&bare, "untested allow").expect("allowed").untested);
        assert!(on(&bare, "untested").is_err());
    }

    #[test]
    fn the_report_tells_what_was_never_tried() {
        let mut status = Status { untested: Caps::from_words("fans charge"), ..laptop() };
        let mut settings = Settings::default();
        let report = |settings: &Settings, status: &Status| {
            describe(&Machine::default(), &Sample::default(), Some(&(settings.clone(), status.clone())))
        };
        assert!(report(&settings, &status).contains("fans, charge limit: not used, because"));
        settings.untested = true;
        assert!(report(&settings, &status).contains("fans, charge limit: used all the same"));
        status.untested = Caps::default();
        assert!(!report(&settings, &status).contains("Untested"));
    }

    #[test]
    fn the_report_tells_who_decides_about_wifi() {
        let report = |wifi_saving| {
            let settings = Settings { wifi_saving, ..Settings::default() };
            describe(&Machine::default(), &Sample::default(), Some(&(settings, laptop())))
        };
        assert!(!report(None).contains("Wi-Fi"), "nothing of omenhub's");
        assert!(report(Some(true)).contains("Wi-Fi       sleeps between packets"));
        assert!(report(Some(false)).contains("Wi-Fi       stays awake between packets"));
    }

    #[test]
    fn json_is_json() {
        let status = Status { alert: Some("a \"quoted\" \\ thing\t".into()), ..Status::default() };
        let sample = Sample { cpu_temp: Some(50.0), ..Sample::default() };
        assert_eq!(
            json(&sample, Some(&(Settings::default(), status))),
            r#"{"cpu_temp": 50.0, "gpu": "absent", "alert": "a \"quoted\" \\ thing\u0009"}"#
        );
    }
}
