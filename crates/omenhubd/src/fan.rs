//! Decides what the fans should do. Pure: time, temperatures and speeds come in, one order comes
//! out, so every safety rule is tested with a simulated clock.

use std::time::Duration;

use omen_core::{FanMode, FanState, HEAT_FLOOR, Tuning};

/// From here on the fans never run slower than [`HOT_RPM`], or as fast as they can if that is not
/// as much, whatever the curve or the user says.
const HOT: f32 = HEAT_FLOOR.0 as f32;
const HOT_RPM: u16 = HEAT_FLOOR.1;

/// This hot for this long forces full speed, until it has been cooler than [`HOT`] for a while.
const DANGER: f32 = 95.0;
const DANGER_FOR: Duration = Duration::from_secs(10);
const COOL_FOR: Duration = Duration::from_secs(30);

/// How long a wish for less speed must last before it is followed, and how fast then.
const HOLD: Duration = Duration::from_secs(4);
const FALL_PER_SECOND: f32 = 300.0;

/// A fan that reads 0 rpm for this long has stopped. Spinning up takes one or two seconds.
const STALLED_FOR: Duration = Duration::from_secs(10);

/// Below this the firmware may well have stopped the fans on purpose.
const WARM: f32 = 70.0;

/// Failures in a row before they count.
const PATIENCE: u8 = 3;

/// What one look at the machine gave.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reading {
    /// °C
    pub cpu: Option<f32>,
    /// °C, or `None` while the NVIDIA GPU sleeps or idles.
    pub gpu: Option<f32>,
    /// CPU fan and GPU fan.
    pub rpm: Option<[u16; 2]>,
}

/// What the fans should be doing from now on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Firmware,
    Max,
    Speeds([u16; 2]),
}

impl Order {
    /// As the firmware can take it. It counts in hundreds, and anything finer would be sent for
    /// nothing.
    pub fn in_steps(self) -> Order {
        match self {
            Order::Speeds(s) => Order::Speeds(s.map(|rpm| rpm.div_ceil(100) * 100)),
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub order: Order,
    pub state: FanState,
}

/// The middle one of the last three readings: a single wild one moves nothing.
#[derive(Debug, Default)]
struct Median([Option<f32>; 3]);

impl Median {
    fn push(&mut self, value: Option<f32>) -> Option<f32> {
        // Without a new reading the old ones say nothing about now.
        let Some(value) = value else {
            self.0 = [None; 3];
            return None;
        };
        self.0.rotate_left(1);
        self.0[2] = Some(value);
        let mut known: Vec<f32> = self.0.iter().flatten().copied().collect();
        known.sort_by(f32::total_cmp);
        // Of two, the hotter.
        Some(known[known.len() / 2])
    }
}

/// Since when something has been true.
#[derive(Debug, Default)]
struct Since(Option<Duration>);

impl Since {
    /// How long it has been true by now, or `None` if it is not.
    fn update(&mut self, holds: bool, now: Duration) -> Option<Duration> {
        self.0 = if holds { self.0.or(Some(now)) } else { None };
        self.0.map(|start| now.saturating_sub(start))
    }

    fn lasted(&mut self, holds: bool, now: Duration, long: Duration) -> bool {
        self.update(holds, now).is_some_and(|d| d >= long)
    }
}

/// Lets a speed rise at once and fall slowly, so the fans do not hunt.
#[derive(Debug, Default)]
struct Slew {
    rpm: Option<f32>,
    lower: Since,
    last: Option<Duration>,
}

impl Slew {
    fn step(&mut self, now: Duration, target: u16) -> u16 {
        let target = f32::from(target);
        let elapsed = self.last.replace(now).map_or(0.0, |last| now.saturating_sub(last).as_secs_f32());
        let current = self.rpm.unwrap_or(target);
        let held = self.lower.update(target < current, now);
        let next = match held {
            None => target,
            Some(held) if held < HOLD => current,
            Some(_) => (current - FALL_PER_SECOND * elapsed).max(target),
        };
        self.rpm = Some(next);
        next.round() as u16
    }
}

#[derive(Debug, Default)]
pub struct FanEngine {
    samples: [Median; 2],
    /// The steadied temperatures of the CPU and the GPU.
    cpu: Option<f32>,
    gpu: Option<f32>,
    slew: [Slew; 2],
    mode: Option<FanMode>,
    manual: Option<[u16; 2]>,
    danger: Since,
    cool: Since,
    guard: bool,
    stopped: Since,
    stalled: bool,
    blind: u8,
    failures: u8,
    failed: bool,
}

impl FanEngine {
    /// Takes in one look at the machine, normally once a second. `now` is any clock that only
    /// moves forward.
    pub fn see(&mut self, now: Duration, reading: &Reading) {
        self.blind = if reading.cpu.is_some() { 0 } else { self.blind.saturating_add(1) };
        self.cpu = self.samples[0].push(reading.cpu);
        self.gpu = self.samples[1].push(reading.gpu);

        let hottest = self.hottest();
        if self.danger.lasted(hottest.is_some_and(|t| t >= DANGER), now, DANGER_FOR) {
            self.guard = true;
        }
        let cool = self.cpu.is_some() && hottest.is_some_and(|t| t < HOT);
        if self.cool.lasted(cool, now, COOL_FOR) {
            self.guard = false;
        }
        // Speeds are never asked for below the floor, so a fan that stands still under them is
        // broken. Under the firmware it may only be resting, unless it is warm.
        let stopped = reading.rpm.is_some_and(|rpm| {
            // One of them may be all it takes for longer than none.
            let resting = if rpm == [0, 0] { WARM } else { HOT };
            rpm.contains(&0) && !(self.mode == Some(FanMode::Auto) && self.cpu.is_some_and(|t| t < resting))
        });
        if self.stopped.lasted(stopped, now, STALLED_FOR) {
            self.stalled = true;
        }
    }

    /// What the fans should do about the last look, with these settings. They reach `top` rpm.
    pub fn decide(&mut self, now: Duration, tuning: &Tuning, top: u16) -> Decision {
        if self.mode.replace(tuning.fan_mode) != Some(tuning.fan_mode) {
            // Choosing a mode is also how one says "try again".
            self.slew = Default::default();
            self.stalled = false;
            self.stopped = Since::default();
            self.failures = 0;
            self.failed = false;
        }
        if self.manual.replace(tuning.manual) != Some(tuning.manual) {
            // Someone moved the slider and wants to hear the difference.
            self.slew = Default::default();
        }

        let max = |state| Decision { order: Order::Max, state };
        if self.stalled || self.failed {
            return max(FanState::Fallback);
        }
        match tuning.fan_mode {
            // The firmware has its own protection and sees more sensors, so the guard stays out
            // of its way.
            FanMode::Auto => return Decision { order: Order::Firmware, state: FanState::Firmware },
            FanMode::Max => return max(FanState::Max),
            FanMode::Curve | FanMode::Manual if self.guard => return max(FanState::Guard),
            // Someone who can still see should drive.
            FanMode::Curve | FanMode::Manual if self.is_blind() => {
                return Decision { order: Order::Firmware, state: FanState::Fallback };
            }
            FanMode::Curve | FanMode::Manual => {}
        }

        let (wanted, state) = if tuning.fan_mode == FanMode::Manual {
            (tuning.manual, FanState::Manual)
        } else if let Some(cpu) = self.cpu {
            // Both fans sit on heat pipes shared by both chips, so each runs for whichever of the
            // two asks for more.
            let gpu = self.gpu.map_or(0, |t| tuning.gpu_curve.rpm(t));
            ([tuning.cpu_curve.rpm(cpu).max(gpu); 2], FanState::Curve)
        } else {
            // One or two missing readings: carry on as before.
            return match self.slew.each_ref().map(|s| s.rpm) {
                [Some(a), Some(b)] => Decision {
                    order: Order::Speeds([a.round() as u16, b.round() as u16]),
                    state: FanState::Curve,
                },
                _ => Decision { order: Order::Firmware, state: FanState::Fallback },
            };
        };
        let floor = if self.hottest().is_some_and(|t| t >= HOT) { HOT_RPM.min(top) } else { 0 };
        let target = wanted.map(|rpm| rpm.max(floor));
        let state = if target == wanted { state } else { FanState::HeatFloor };
        let mut speeds = [0; 2];
        for (speed, (slew, target)) in speeds.iter_mut().zip(self.slew.iter_mut().zip(target)) {
            *speed = slew.step(now, target);
        }
        Decision { order: Order::Speeds(speeds), state }
    }

    /// The chips share their heat pipes, so one that is hot is enough.
    fn hottest(&self) -> Option<f32> {
        self.cpu.into_iter().chain(self.gpu).reduce(f32::max)
    }

    fn is_blind(&self) -> bool {
        self.blind >= PATIENCE
    }

    /// Whether the last order could be carried out.
    pub fn carried_out(&mut self, ok: bool) {
        self.failures = if ok { 0 } else { self.failures.saturating_add(1) };
        if self.failures >= PATIENCE {
            self.failed = true;
        }
    }

    /// What to tell the user, if something is wrong.
    pub fn alert(&self) -> Option<&'static str> {
        let ours = matches!(self.mode, Some(FanMode::Curve | FanMode::Manual));
        if self.stalled {
            Some("A fan stopped turning, so both were set to full speed. Choose a fan mode to try again.")
        } else if self.failed {
            Some("The firmware refuses fan speeds, so full speed was requested. Choose a fan mode to try again.")
        } else if self.guard && ours {
            Some("The processor or the graphics chip stayed above 95 °C. The fans run at full speed until it is cool.")
        } else if self.is_blind() && ours {
            Some("The CPU temperature cannot be read, so the firmware controls the fans.")
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use omen_core::Profile;

    use super::*;

    const TOP: u16 = 6200;

    struct Sim {
        engine: FanEngine,
        tuning: Tuning,
        now: Duration,
        reading: Reading,
    }

    impl Sim {
        fn new(mode: FanMode) -> Sim {
            let mut tuning = Tuning::builtin(Profile::Balanced, TOP);
            tuning.fan_mode = mode;
            tuning.cpu_curve = "40:2000 60:3000 80:5000 90:6200".parse().expect("curve");
            tuning.gpu_curve = "40:2000 60:3500 80:6000".parse().expect("curve");
            tuning.manual = [2000, 2200];
            let reading = Reading { cpu: Some(50.0), gpu: None, rpm: Some([2500, 2500]) };
            Sim { engine: FanEngine::default(), tuning, now: Duration::from_secs(100), reading }
        }

        fn step(&mut self) -> Decision {
            self.now += Duration::from_secs(1);
            self.engine.see(self.now, &self.reading);
            self.engine.decide(self.now, &self.tuning, TOP)
        }

        /// Runs for some seconds and returns the last decision.
        fn run(&mut self, seconds: u32) -> Decision {
            (0..seconds).map(|_| self.step()).last().expect("at least a second")
        }
    }

    fn speeds(d: Decision) -> [u16; 2] {
        match d.order {
            Order::Speeds(s) => s,
            other => panic!("expected speeds, got {other:?}"),
        }
    }

    #[test]
    fn automatic_leaves_the_firmware_alone_even_when_hot() {
        let mut sim = Sim::new(FanMode::Auto);
        sim.reading.cpu = Some(99.0);
        let d = sim.run(60);
        assert_eq!(d, Decision { order: Order::Firmware, state: FanState::Firmware });
        assert_eq!(sim.engine.alert(), None);
    }

    #[test]
    fn the_firmware_may_rest_cool_fans_but_not_warm_ones() {
        let mut sim = Sim::new(FanMode::Auto);
        sim.reading.rpm = Some([0, 0]);
        assert_eq!(sim.run(600).order, Order::Firmware);
        assert_eq!(sim.engine.alert(), None);
        sim.reading.cpu = Some(75.0);
        sim.run(5);
        sim.reading.cpu = Some(60.0);
        assert_eq!(sim.run(60).order, Order::Firmware, "it cooled down without them");
        sim.reading.cpu = Some(75.0);
        sim.reading.rpm = Some([2600, 0]);
        assert_eq!(sim.run(600).order, Order::Firmware, "one of them is all it takes");
        sim.reading.rpm = Some([0, 0]);
        assert_eq!(sim.run(13).order, Order::Max);
    }

    #[test]
    fn a_manual_speed_is_followed_down_at_once() {
        let mut sim = Sim::new(FanMode::Manual);
        sim.tuning.manual = [5000, 5000];
        sim.run(5);
        sim.tuning.manual = [2100, 3000];
        assert_eq!(speeds(sim.step()), [2100, 3000]);
        // The heat floor still ends slowly.
        sim.reading.cpu = Some(90.0);
        assert_eq!(speeds(sim.run(3)), [4500, 4500]);
        sim.reading.cpu = Some(60.0);
        assert_eq!(speeds(sim.run(4)), [4500, 4500]);
        assert_eq!(speeds(sim.run(20)), [2100, 3000]);
    }

    #[test]
    fn changing_settings_does_not_count_a_reading_twice() {
        let mut sim = Sim::new(FanMode::Manual);
        sim.run(5);
        sim.reading.cpu = Some(94.0);
        sim.step();
        for rpm in [2500, 2600, 2700, 2800] {
            sim.tuning.manual = [rpm; 2];
            assert_eq!(speeds(sim.engine.decide(sim.now, &sim.tuning, TOP)), [rpm; 2]);
        }
    }

    #[test]
    fn a_manual_speed_needs_a_temperature_too() {
        let mut sim = Sim::new(FanMode::Manual);
        sim.run(5);
        sim.reading.cpu = None;
        assert_eq!(speeds(sim.run(2)), [2000, 2200]);
        assert_eq!(sim.step(), Decision { order: Order::Firmware, state: FanState::Fallback });
        assert!(sim.engine.alert().is_some());
    }

    #[test]
    fn the_curve_is_followed() {
        let mut sim = Sim::new(FanMode::Curve);
        assert_eq!(sim.run(5), Decision { order: Order::Speeds([2500, 2500]), state: FanState::Curve });
        sim.reading.cpu = Some(70.0);
        assert_eq!(speeds(sim.run(3)), [4000, 4000]);
    }

    #[test]
    fn whichever_chip_asks_for_more_wins() {
        let mut sim = Sim::new(FanMode::Curve);
        sim.reading.gpu = Some(70.0);
        assert_eq!(speeds(sim.run(5)), [4750, 4750], "the GPU is hotter than the CPU needs");
        sim.reading.gpu = None;
        assert_eq!(speeds(sim.run(30)), [2500, 2500], "asleep, it asks for nothing");
    }

    #[test]
    fn one_wild_reading_moves_nothing() {
        let mut sim = Sim::new(FanMode::Curve);
        sim.run(5);
        sim.reading.cpu = Some(94.0);
        assert_eq!(speeds(sim.step()), [2500, 2500]);
        sim.reading.cpu = Some(50.0);
        assert_eq!(speeds(sim.run(5)), [2500, 2500]);
    }

    #[test]
    fn speed_rises_at_once_and_falls_slowly() {
        let mut sim = Sim::new(FanMode::Curve);
        sim.reading.cpu = Some(80.0);
        assert_eq!(speeds(sim.run(3)), [5000, 5000]);
        sim.reading.cpu = Some(60.0);
        // Two steps until the median follows, then the hold.
        assert_eq!(speeds(sim.run(5)), [5000, 5000]);
        let mut last = 5000;
        for _ in 0..40 {
            let [now, _] = speeds(sim.step());
            assert!(now <= last && last - now <= 300, "from {last} to {now} in a second");
            last = now;
        }
        assert_eq!(last, 3000);
    }

    #[test]
    fn a_short_dip_does_not_slow_the_fans() {
        let mut sim = Sim::new(FanMode::Curve);
        sim.reading.cpu = Some(80.0);
        sim.run(5);
        for _ in 0..10 {
            sim.reading.cpu = Some(70.0);
            assert_eq!(speeds(sim.run(3)), [5000, 5000]);
            sim.reading.cpu = Some(80.0);
            assert_eq!(speeds(sim.run(3)), [5000, 5000]);
        }
    }

    #[test]
    fn heat_overrides_a_quiet_manual_speed() {
        let mut sim = Sim::new(FanMode::Manual);
        assert_eq!(sim.run(3), Decision { order: Order::Speeds([2000, 2200]), state: FanState::Manual });
        sim.reading.cpu = Some(85.0);
        assert_eq!(sim.run(3), Decision { order: Order::Speeds([4500, 4500]), state: FanState::HeatFloor });
        sim.tuning.manual = [5000, 5000];
        assert_eq!(sim.run(3), Decision { order: Order::Speeds([5000, 5000]), state: FanState::Manual });
    }

    #[test]
    fn a_hot_graphics_chip_counts_like_a_hot_cpu() {
        let mut sim = Sim::new(FanMode::Manual);
        sim.reading.gpu = Some(86.0);
        assert_eq!(sim.run(3), Decision { order: Order::Speeds([4500, 4500]), state: FanState::HeatFloor });
        sim.reading.gpu = Some(96.0);
        assert_eq!(sim.run(14), Decision { order: Order::Max, state: FanState::Guard });
        sim.reading.gpu = Some(88.0);
        assert_eq!(sim.run(120).order, Order::Max, "cooler, but not cool");
        sim.reading.gpu = None;
        assert_eq!(sim.run(60), Decision { order: Order::Speeds([2000, 2200]), state: FanState::Manual }, "it sleeps");
    }

    #[test]
    fn an_unknown_temperature_is_no_cool_one() {
        let mut sim = Sim::new(FanMode::Curve);
        sim.reading.cpu = Some(96.0);
        assert_eq!(sim.run(15).state, FanState::Guard);
        sim.reading = Reading { cpu: None, gpu: Some(50.0), rpm: Some([6200, 6200]) };
        assert_eq!(sim.run(120).order, Order::Max);
    }

    #[test]
    fn the_guard_takes_over_and_lets_go() {
        for mode in [FanMode::Curve, FanMode::Manual] {
            let mut sim = Sim::new(mode);
            sim.reading.cpu = Some(96.0);
            assert_ne!(sim.run(10).order, Order::Max, "a short peak is normal for this CPU");
            assert_eq!(sim.run(5), Decision { order: Order::Max, state: FanState::Guard });
            assert!(sim.engine.alert().is_some_and(|a| a.contains("95 °C")));
            // Cooler, but not cool.
            sim.reading.cpu = Some(88.0);
            assert_eq!(sim.run(120).order, Order::Max);
            sim.reading.cpu = Some(70.0);
            assert_eq!(sim.run(28).order, Order::Max);
            assert_ne!(sim.run(8).order, Order::Max);
            assert_eq!(sim.engine.alert(), None);
        }
    }

    #[test]
    fn two_missing_readings_change_nothing_and_three_hand_back() {
        let mut sim = Sim::new(FanMode::Curve);
        sim.reading.cpu = Some(70.0);
        sim.run(5);
        sim.reading.cpu = None;
        assert_eq!(speeds(sim.run(2)), [4000, 4000]);
        assert_eq!(sim.step(), Decision { order: Order::Firmware, state: FanState::Fallback });
        assert!(sim.engine.alert().is_some());
        sim.reading.cpu = Some(70.0);
        assert_eq!(speeds(sim.run(3)), [4000, 4000], "and it recovers by itself");
        assert_eq!(sim.engine.alert(), None);
    }

    #[test]
    fn readings_from_before_a_gap_do_not_count_after_it() {
        let mut sim = Sim::new(FanMode::Curve);
        sim.run(5);
        sim.reading.cpu = None;
        sim.step();
        sim.reading.cpu = Some(80.0);
        assert_eq!(speeds(sim.step()), [5000, 5000], "it got hot while nobody could see");
    }

    #[test]
    fn choosing_a_mode_ends_the_alarm_about_a_stalled_fan() {
        let mut sim = Sim::new(FanMode::Manual);
        sim.reading.rpm = Some([0, 0]);
        assert_eq!(sim.run(15).order, Order::Max);
        sim.reading.rpm = Some([3000, 3000]);
        sim.tuning.fan_mode = FanMode::Auto;
        assert_eq!(sim.run(20).order, Order::Firmware);
        assert_eq!(sim.engine.alert(), None);
    }

    #[test]
    fn a_curve_without_any_reading_starts_with_the_firmware() {
        let mut sim = Sim::new(FanMode::Curve);
        sim.reading.cpu = None;
        assert_eq!(sim.step().order, Order::Firmware);
    }

    #[test]
    fn a_stalled_fan_gets_full_speed_in_every_mode() {
        for &mode in FanMode::ALL {
            let mut sim = Sim::new(mode);
            sim.run(3);
            sim.reading.rpm = Some([2500, 0]);
            sim.reading.cpu = Some(86.0);
            sim.run(12);
            assert_eq!(sim.run(2).order, Order::Max, "in {mode}");
            assert!(sim.engine.alert().is_some_and(|a| a.contains("stopped")));
            // It turns again, but only because of the full speed. That is no reason to go back.
            sim.reading.rpm = Some([6200, 6200]);
            assert_eq!(sim.run(60).order, Order::Max, "in {mode}");
        }
    }

    #[test]
    fn a_fan_spinning_up_is_not_stalled() {
        let mut sim = Sim::new(FanMode::Manual);
        sim.reading.rpm = Some([0, 0]);
        sim.run(8);
        sim.reading.rpm = Some([1800, 1900]);
        assert_ne!(sim.run(20).order, Order::Max);
    }

    #[test]
    fn refused_orders_end_in_full_speed_until_a_mode_is_chosen_again() {
        let mut sim = Sim::new(FanMode::Manual);
        for _ in 0..2 {
            sim.step();
            sim.engine.carried_out(false);
        }
        assert_ne!(sim.step().order, Order::Max);
        sim.engine.carried_out(false);
        assert_eq!(sim.step(), Decision { order: Order::Max, state: FanState::Fallback });
        sim.engine.carried_out(true);
        assert_eq!(sim.step().order, Order::Max);
        sim.tuning.fan_mode = FanMode::Curve;
        assert_eq!(sim.step().state, FanState::Curve);
    }

    #[test]
    fn refusals_only_count_in_a_row() {
        let mut sim = Sim::new(FanMode::Manual);
        for _ in 0..PATIENCE {
            sim.step();
            sim.engine.carried_out(false);
            sim.step();
            sim.engine.carried_out(true);
        }
        assert_eq!(sim.step().state, FanState::Manual);
    }

    #[test]
    fn choosing_a_mode_again_is_a_fresh_start() {
        let mut sim = Sim::new(FanMode::Manual);
        for _ in 0..PATIENCE {
            sim.step();
            sim.engine.carried_out(false);
        }
        assert_eq!(sim.step().state, FanState::Fallback);
        sim.tuning.fan_mode = FanMode::Curve;
        sim.step();
        sim.engine.carried_out(false);
        assert_eq!(sim.step().state, FanState::Curve, "one refusal is no reason to give up");

        sim.reading.rpm = Some([0, 2500]);
        assert_eq!(sim.run(15).state, FanState::Fallback);
        sim.tuning.fan_mode = FanMode::Manual;
        assert_eq!(sim.run(5).state, FanState::Manual, "it gets the time to start turning");
    }

    #[test]
    fn no_order_is_ever_below_the_floor() {
        for mode in [FanMode::Curve, FanMode::Manual] {
            let mut sim = Sim::new(mode);
            for i in 0..600u32 {
                // A temperature that wanders over the whole range, with gaps.
                let t = 60.0 + 45.0 * (f64::from(i) * 0.13).sin() as f32;
                sim.reading.cpu = (i % 37 != 0).then_some(t);
                sim.reading.gpu = (i % 5 != 0).then_some(t - 10.0);
                if let Order::Speeds(s) = sim.step().order {
                    assert!(s.iter().all(|r| (omen_core::RPM_FLOOR..=TOP).contains(r)), "{s:?} at {t} °C");
                }
            }
        }
    }
}
