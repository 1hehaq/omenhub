//! Everything the service does, without threads, sockets or clocks: those are in `main.rs`.
//! Time comes in as an argument, so days pass in a test in no time.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use omen_core::{Automation, Effect, FanMode, Gpu, GpuBoost, Lighting, Mux, Profile, Settings, Status};
use omen_hw::{Battery, Controls, FanCommand, GpuWatch, Machine, PackageMeter, Root, Sampler, WifiPower};

use crate::charge;
use crate::drive::FanDriver;
use crate::fan::{FanEngine, Order, Reading};
use crate::light::Light;
use crate::store::Store;

/// How often the machine is looked at while something depends on it, and while nothing does.
const TICK: Duration = Duration::from_secs(1);
const IDLE_TICK: Duration = Duration::from_secs(25);

/// How often the fan speeds are read when nobody is looking at them. Each time waits 25 ms on
/// the embedded controller.
const FAN_CHECK: Duration = Duration::from_secs(4);

const CHASSIS_CHECK: Duration = Duration::from_secs(10);

/// The LED core applies a brightness a moment after it was written.
const BACKLIGHT_SETTLES: Duration = Duration::from_millis(400);

/// `hp-wmi` puts the CPU limit back to the firmware's own when the charger comes or goes. This
/// is long enough to come after it.
const CHARGER_SETTLES: Duration = Duration::from_secs(2);

/// Desktops have a profile for each power source too and set theirs a moment after the charger came
/// or went. Until then the choice made here is made once more if it is undone.
const PROFILE_SETTLES: Duration = Duration::from_secs(5);

/// Dragging a slider changes the settings many times a second; the disk gets the last one.
const SAVE_AFTER: Duration = Duration::from_secs(1);

/// How long a charge switch that failed is left alone. Each try interrupts every core.
const CHARGE_RETRY: Duration = Duration::from_secs(60);

/// Where the module's loader writes why it did not load it.
const MODULE_NOTE: &str = "/run/omenhub-module/note";

/// Something that changed without the service doing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Fn+P, or another program, chose a performance profile.
    Profile,
    /// The charger or the battery said something.
    Power,
    /// Someone wrote the keyboard's brightness.
    Backlight,
    /// The omenhub module was loaded or unloaded.
    Module,
}

/// The parts of the hardware that can refuse a change, in the order their trouble matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Fans,
    Profile,
    CpuLimit,
    GpuBoost,
    Charging,
    Keyboard,
    Wifi,
}

fn refusal(part: Part, why: &str) -> String {
    let who = if part == Part::Wifi { "The Wi-Fi adapter" } else { "The firmware" };
    format!("{who} refused a change ({why}).")
}

#[derive(Debug)]
pub struct Service {
    controls: Controls,
    sampler: Sampler,
    package: PackageMeter,
    gpu: GpuWatch,
    root: Root,
    store: Store,
    settings: Settings,
    status: Status,

    engine: FanEngine,
    driver: FanDriver,
    light: Light,
    wifi: WifiPower,
    fans_read: Option<Duration>,
    chassis_read: Option<Duration>,
    on_ac: Option<bool>,

    /// The power limits that were sent last, and whether something has put them back to the
    /// firmware's own since.
    cpu_limit: Option<u8>,
    gpu_boost: GpuBoost,
    limits_lost: bool,

    last_tick: Option<Duration>,
    /// Things to do once at a later time.
    backlight_check: Option<Duration>,
    limits_check: Option<Duration>,
    save_at: Option<Duration>,
    charge_again: Option<Duration>,
    /// What the new power source asked for, and until when it is made sure of.
    profile_wanted: Option<(Profile, Duration)>,

    storage_problem: Option<String>,
    problems: BTreeMap<Part, String>,
}

impl Service {
    pub fn new(root: Root, state: impl Into<PathBuf>) -> Service {
        let store = Store::new(state);
        let (settings, storage_problem) = store.load();
        let mut controls = Controls::new(root.clone());
        controls.allow_untested(settings.untested);
        let status = Status {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            board: Machine::read(&root).board,
            ..Status::default()
        };
        Service {
            sampler: Sampler::new(root.clone()),
            package: PackageMeter::new(root.clone()),
            gpu: GpuWatch::new(root.clone()),
            engine: FanEngine::default(),
            driver: FanDriver::new(&controls),
            light: Light::default(),
            wifi: WifiPower::new(root.clone()),
            controls,
            root,
            store,
            settings,
            status,
            fans_read: None,
            chassis_read: None,
            on_ac: None,
            cpu_limit: None,
            gpu_boost: GpuBoost::Profile,
            limits_lost: false,
            last_tick: None,
            backlight_check: None,
            limits_check: None,
            save_at: None,
            charge_again: None,
            profile_wanted: None,
            storage_problem,
            problems: BTreeMap::new(),
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    /// Looks at the machine for the first time and makes it what the settings say.
    pub fn start(&mut self, now: Duration) {
        self.status.profile = self.controls.profile();
        self.on_ac = self.power().1;
        self.meet_module();
        self.tick(now, false);
    }

    // ---- time -----------------------------------------------------------------------------------

    /// How long nothing needs to be done.
    pub fn idle_for(&self, now: Duration, watched: bool) -> Duration {
        let tick = self.last_tick.map_or(now, |last| last + self.pace(now, watched));
        let frame = self.lighting().and_then(|l| self.light.due(&l));
        let once = [self.backlight_check, self.limits_check, self.save_at];
        let next = once.into_iter().chain([frame]).flatten().fold(tick, Duration::min);
        next.saturating_sub(now)
    }

    fn pace(&self, now: Duration, watched: bool) -> Duration {
        let follows_heat = self.lighting().is_some_and(|l| l.effect == Effect::Temperature);
        if watched || follows_heat || self.minds_fans(now) { TICK } else { IDLE_TICK }
    }

    /// Whether the fans need looking after: they are driven from here, or were until recently.
    fn minds_fans(&self, now: Duration) -> bool {
        self.status.caps.fans && !self.driver.is_at_rest(now)
    }

    /// Does whatever is due. Call it whenever [`Service::idle_for`] has passed, or sooner.
    pub fn run(&mut self, now: Duration, watched: bool) {
        if take_due(&mut self.limits_check, now) {
            self.limits_lost = true;
            self.apply_limits();
        }
        if take_due(&mut self.backlight_check, now) {
            self.follow_light(now);
        }
        if self.last_tick.is_none_or(|last| now >= last + self.pace(now, watched)) {
            self.tick(now, watched);
        } else {
            self.shine(now);
        }
        if take_due(&mut self.save_at, now) {
            self.save();
        }
    }

    /// Looks at the machine and acts on it.
    fn tick(&mut self, now: Duration, watched: bool) {
        self.last_tick = Some(now);
        if (self.controls.has_module(), self.controls.caps()) != (self.status.module, self.status.caps) {
            self.meet_module();
        }
        self.look(now, watched);
        self.act(now);
    }

    // ---- looking --------------------------------------------------------------------------------

    /// Finds out what can be controlled. The module can be loaded, replaced or removed while the
    /// service runs, and its attributes appear a moment after its device. This asks the firmware
    /// twice in the way that interrupts every core.
    fn meet_module(&mut self) {
        self.status.module = self.controls.has_module();
        let note = fs::read_to_string(self.root.path(MODULE_NOTE)).ok().filter(|_| !self.status.module);
        self.status.module_note = note.and_then(|n| n.lines().next().map(str::to_owned));
        self.status.caps = self.controls.caps();
        self.status.untested = self.controls.untested();
        self.status.fan_range = self.controls.fan_range();
        self.status.cpu_range = self.controls.cpu_range();
        self.settings.fit(&self.status);
        self.status.mux = self.controls.mux_now();
        self.status.mux_next = self.controls.mux_next();
        self.status.charge_held = self.controls.charging_held();
        self.see_light();
        if !self.status.caps.fans {
            self.status.fan_state = None;
            self.status.fan_target = None;
        }
        self.driver = FanDriver::new(&self.controls);
        self.light.forget();
        self.cpu_limit = None;
        self.gpu_boost = GpuBoost::Profile;
        self.limits_lost = true;
        self.problems.clear();
    }

    fn look(&mut self, now: Duration, watched: bool) {
        let due = |last: Option<Duration>, every| last.is_none_or(|at| now.saturating_sub(at) >= every);

        let cpu = self.sampler.cpu_temp();
        self.light.feel(cpu);

        self.status.cpu_watts = if watched { self.package.watts(now) } else { None };

        // Both chips count for the curves and for the heat rules.
        let mode = self.settings.tuning(self.status.active_profile()).fan_mode;
        if watched || (self.status.caps.fans && matches!(mode, FanMode::Curve | FanMode::Manual)) {
            self.status.gpu = self.gpu.poll(Instant::now());
        } else {
            self.gpu.rest();
        }

        let minds = self.minds_fans(now);
        if watched || (minds && due(self.fans_read, FAN_CHECK)) {
            self.status.fan_rpm = self.controls.fan_rpm();
            self.fans_read = Some(now);
        } else if !minds {
            self.status.fan_rpm = None;
        }
        if watched || self.settings.lighting.control {
            self.follow_light(now);
        }
        if watched && due(self.chassis_read, CHASSIS_CHECK) {
            self.status.chassis = self.controls.chassis_temps();
            self.chassis_read = Some(now);
        }

        let gpu = match self.status.gpu {
            Gpu::Awake(g) => g.temp.map(f32::from),
            _ => None,
        };
        // Fans that somebody else drives may rest as they like.
        let rpm = self.status.fan_rpm.filter(|_| self.status.caps.fans);
        self.engine.see(now, &Reading { cpu, gpu, rpm });
    }

    fn power(&self) -> (Option<Battery>, Option<bool>) {
        omen_hw::power(&self.root)
    }

    // ---- acting ---------------------------------------------------------------------------------

    /// Makes the machine what the settings say, given the last look at it.
    fn act(&mut self, now: Duration) {
        self.drive_fans(now);
        self.apply_limits();
        self.hold_charge(now);
        self.shine(now);
        // Whoever connects to a network sets this again, so once is not enough.
        let wifi = self.wifi.set(self.settings.wifi_saving);
        self.note(Part::Wifi, wifi);
        self.status.alert = (self.engine.alert().map(str::to_owned))
            .or_else(|| self.storage_problem.clone())
            .or_else(|| self.problems.first_key_value().map(|(part, why)| refusal(*part, why)));
    }

    fn drive_fans(&mut self, now: Duration) {
        let Some([_, top]) = self.status.fan_range.filter(|_| self.status.caps.fans) else { return };
        let profile = self.status.active_profile();
        let decision = self.engine.decide(now, self.settings.tuning(profile), top);
        if let Some(result) = self.driver.carry_out(&self.controls, now, profile, decision.order) {
            self.engine.carried_out(result.is_ok());
            self.note(Part::Fans, result);
        }
        self.status.fan_state = Some(decision.state);
        self.status.fan_target = match decision.order.in_steps() {
            Order::Speeds(s) => Some(s),
            _ => None,
        };
        self.limits_lost |= self.driver.take_mode_sent();
    }

    /// Sends the power limits of the current profile if they changed or were lost.
    fn apply_limits(&mut self) {
        let profile = self.status.active_profile();
        let lost = std::mem::take(&mut self.limits_lost);
        let tuning = self.settings.tuning(profile);
        let (limit, boost) = (tuning.cpu_limit, tuning.gpu_boost);
        if self.status.caps.cpu_limit && (limit != self.cpu_limit || (lost && limit.is_some())) {
            self.cpu_limit = limit;
            self.note(Part::CpuLimit, self.controls.set_cpu_limit(limit));
        }
        if self.status.caps.gpu_boost && (boost != self.gpu_boost || (lost && boost != GpuBoost::Profile)) {
            let (ctgp, ppab) = boost.levels().unwrap_or(profile.gpu_levels());
            self.gpu_boost = boost;
            self.note(Part::GpuBoost, self.controls.set_gpu_boost(ctgp, ppab));
        }
    }

    fn hold_charge(&mut self, now: Duration) {
        let Some(held) = self.status.charge_held.filter(|_| self.status.caps.charge) else { return };
        let limit = self.settings.battery.limit;
        // Without a limit and with the switch at rest there is nothing to look at.
        if (limit.is_none() && !held) || self.charge_again.is_some_and(|at| now < at) {
            return;
        }
        let Some(battery) = self.power().0 else { return };
        let Some(hold) = charge::hold(battery.percent, limit, held) else { return };
        let result = self.controls.hold_charging(hold);
        self.charge_again = result.is_err().then_some(now + CHARGE_RETRY);
        // Rare enough to be worth asking what became of it.
        self.status.charge_held = self.controls.charging_held().or(Some(held));
        self.note(Part::Charging, result);
    }

    /// The light, if there is a keyboard that follows it.
    fn lighting(&self) -> Option<Lighting> {
        Some(self.settings.lighting).filter(|l| l.control && self.status.caps.lighting)
    }

    fn shine(&mut self, now: Duration) {
        let Some(light) = self.lighting() else { return };
        if let Some(result) = self.light.step(now, &light, &self.controls) {
            self.note(Part::Keyboard, result);
        }
    }

    /// Leaves the keyboard lit, and forgets what it shows: from now on anybody may change it.
    fn leave_keyboard(&mut self, light: &Lighting) {
        let _ = self.light.settle(light, &self.controls);
        self.light.forget();
        self.problems.remove(&Part::Keyboard);
    }

    /// Finds out what the keyboard shows, and returns how bright it is.
    fn see_light(&mut self) -> Option<u8> {
        let colors = self.controls.zone_colors().filter(|c| self.status.caps.lighting && (1..=4).contains(&c.len()));
        let zones = colors.as_ref().map(Vec::len);
        self.light.set_zones(zones.unwrap_or(0));
        self.status.zones = zones.map(|n| n as u8);
        // A keyboard with one zone has its colour everywhere.
        let all = colors.map(|c| std::array::from_fn(|i| c[i.min(c.len() - 1)]));
        self.status.colors = all.filter(|_| !self.settings.lighting.control);
        let shown = zones.and_then(|_| self.controls.backlight());
        self.status.lit = shown.map(|percent| percent > 0);
        shown
    }

    /// Takes over what somebody else did to the light: a program, or the key on the keyboard,
    /// which the firmware obeys without telling anyone.
    fn follow_light(&mut self, now: Duration) {
        let Some(shown) = self.see_light() else { return };
        if !self.settings.lighting.control || !self.light.was_changed(now, shown) {
            return;
        }
        let light = &mut self.settings.lighting;
        // Whoever lights a dark keyboard gets back what was chosen. The rest are other brightnesses.
        if light.on && shown > 0 {
            light.brightness = shown;
        }
        light.on = shown > 0;
        self.save_at = Some(now + SAVE_AFTER);
    }

    /// Remembers what a part of the hardware refuses until it accepts something again.
    fn note(&mut self, part: Part, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.problems.remove(&part);
            }
            Err(e) => {
                self.problems.insert(part, e);
            }
        }
    }

    fn save(&mut self) {
        self.storage_problem =
            self.store.save(&self.settings).err().map(|e| format!("The settings could not be saved ({e})."));
    }

    // ---- being told -----------------------------------------------------------------------------

    /// Takes over the profile the kernel reports, whoever chose it. Choosing one, even the same
    /// again, puts the power limits back to that profile's own.
    fn adopt_profile(&mut self, now: Duration) {
        self.status.profile = self.controls.profile();
        self.gpu_boost = GpuBoost::Profile;
        self.limits_lost = true;
        self.act(now);
    }

    pub fn changed(&mut self, now: Duration, change: Change) {
        match change {
            Change::Profile => {
                self.adopt_profile(now);
                if let Some((profile, until)) = self.profile_wanted
                    && self.status.profile != Some(profile)
                {
                    // Once, or two programs that both insist would go on forever.
                    self.profile_wanted = None;
                    if now < until {
                        self.follow_charger(now, profile);
                    }
                }
            }
            Change::Backlight => self.backlight_check = Some(now + BACKLIGHT_SETTLES),
            Change::Module => self.tick(now, false),
            Change::Power => {
                let on_ac = self.power().1;
                if on_ac != self.on_ac && self.on_ac.is_some() {
                    self.limits_check = Some(now + CHARGER_SETTLES);
                    let Automation { on_ac: plugged, on_battery } = self.settings.automation;
                    let profile = if on_ac == Some(true) { plugged } else { on_battery };
                    self.profile_wanted = profile.map(|p| (p, now + PROFILE_SETTLES));
                    if let Some(profile) = profile {
                        self.follow_charger(now, profile);
                    }
                }
                self.on_ac = on_ac;
                self.hold_charge(now);
            }
        }
    }

    /// The laptop slept. The module gave the fans back before, and the firmware may have
    /// forgotten the rest.
    pub fn woke_up(&mut self, now: Duration, watched: bool) {
        self.driver.forget();
        self.light.forget();
        self.status.charge_held = self.controls.charging_held();
        self.adopt_profile(now);
        self.tick(now, watched);
    }

    /// Replaces the settings and makes the machine follow. Settings that are not for this laptop
    /// change nothing. Any other error is what the firmware refuses now, and they are kept.
    pub fn apply(&mut self, now: Duration, settings: Settings) -> Result<(), String> {
        settings.check(&self.status)?;
        if settings != self.settings {
            let lit = self.lighting();
            let before = std::mem::replace(&mut self.settings, settings);
            self.save_at = Some(now + SAVE_AFTER);
            self.charge_again = None;
            if let Some(light) = lit
                && !self.settings.lighting.control
            {
                self.leave_keyboard(&light);
            }
            if before.untested != self.settings.untested {
                self.allow_untested(self.settings.untested);
            }
        }
        self.act(now);
        self.problems.values().next().map_or(Ok(()), |e| Err(e.clone()))
    }

    /// Opens or locks what nobody has tried on this model. Nothing of it stays behind a lock.
    fn allow_untested(&mut self, allow: bool) {
        if !allow {
            release(&self.controls, false);
        }
        self.controls.allow_untested(allow);
        self.meet_module();
    }

    fn follow_charger(&mut self, now: Duration, profile: Profile) {
        let result = self.set_profile(now, profile);
        self.note(Part::Profile, result);
    }

    /// A person's choice, which comes before that of a power source.
    pub fn choose_profile(&mut self, now: Duration, profile: Profile) -> Result<(), String> {
        self.profile_wanted = None;
        self.set_profile(now, profile)
    }

    fn set_profile(&mut self, now: Duration, profile: Profile) -> Result<(), String> {
        self.controls.set_profile(profile)?;
        self.adopt_profile(now);
        Ok(())
    }

    pub fn choose_mux(&mut self, mux: Mux) -> Result<(), String> {
        let result = self.controls.set_mux(mux);
        self.status.mux_next = self.controls.mux_next();
        result
    }

    /// Leaves the machine to the firmware. `switching_off` keeps the charge switch as it is, or
    /// a laptop that is off on its charger would fill up past its limit.
    pub fn stop(&mut self, switching_off: bool) {
        if self.save_at.take().is_some() {
            self.save();
        }
        self.gpu.rest();
        if let Some(light) = self.lighting() {
            let _ = self.light.settle(&light, &self.controls);
        }
        let _ = self.wifi.set(None);
        release(&self.controls, switching_off && self.settings.battery.limit.is_some());
    }
}

/// Whether the time for something has come; then it is forgotten.
fn take_due(at: &mut Option<Duration>, now: Duration) -> bool {
    at.take_if(|at| now >= *at).is_some()
}

/// Leaves fans, power limits and charging the way a machine without omenhub has them. Also run
/// after the service has died, so it relies on nothing but the machine itself.
pub fn release(controls: &Controls, keep_charge: bool) {
    let profile = controls.profile().unwrap_or(Profile::Balanced);
    if controls.fans_taken() {
        let _ = controls.fan(FanCommand::Firmware(profile));
    }
    if controls.cpu_limit().is_some() {
        let _ = controls.set_cpu_limit(None);
    }
    // At the next start `hp-wmi` tells the profiles apart by these switches, and offers none at
    // all if it finds a combination that belongs to no profile.
    let own = profile.gpu_levels();
    if controls.gpu_boost().is_some_and(|now| now != own) {
        let _ = controls.set_gpu_boost(own.0, own.1);
    }
    if !keep_charge && controls.charging_held() == Some(true) {
        let _ = controls.hold_charging(false);
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
