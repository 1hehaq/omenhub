//! Keeps the keyboard the way the settings want it.

use std::time::{Duration, Instant};

use omen_core::{Effect, Lighting, Rgb, frame, is_animated};
use omen_hw::Controls;

/// Never more often than this, and never so often that writing takes more than a twentieth of
/// the time: a firmware call can stop every core while it runs.
const FASTEST: Duration = Duration::from_millis(33);
const SLOWEST: Duration = Duration::from_millis(500);
const SHARE: u32 = 20;

/// How much of a new temperature the heat light takes over, once a second. The CPU's own reading
/// jumps by ten degrees with every little task.
const HEAT_FOLLOWS: f32 = 0.25;

#[derive(Debug, Default)]
pub struct Light {
    colors: Option<[Rgb; 4]>,
    brightness: Option<u8>,
    /// The effect that is running, and since when.
    running: Option<(Effect, u8)>,
    started: Duration,
    heat: Option<f32>,
    next: Duration,
    cost: Duration,
}

impl Light {
    /// Everything is written again at the next step.
    pub fn forget(&mut self) {
        self.colors = None;
        self.brightness = None;
    }

    /// Takes in a new CPU temperature. Without one, the last stays.
    pub fn feel(&mut self, temp: Option<f32>) {
        if let Some(temp) = temp {
            let heat = self.heat.unwrap_or(temp);
            self.heat = Some(heat + (temp - heat) * HEAT_FOLLOWS);
        }
    }

    /// The brightness that was written last.
    pub fn brightness(&self) -> Option<u8> {
        self.brightness
    }

    /// Someone else changed the brightness.
    pub fn note_brightness(&mut self, percent: u8) {
        self.brightness = Some(percent);
    }

    /// When an animation wants its next frame.
    pub fn due(&self, light: &Lighting) -> Option<Duration> {
        (is_animated(light.effect) && light.brightness > 0).then_some(self.next)
    }

    /// Writes what differs from what the keyboard shows. `None` between two frames of an
    /// animation: nothing was asked, so nobody knows whether the keyboard would have agreed.
    pub fn step(&mut self, now: Duration, light: &Lighting, controls: &Controls) -> Option<Result<(), String>> {
        let same = self.running == Some((light.effect, light.speed));
        let between = same && self.due(light).is_some_and(|next| now < next);
        let result = self.write(now, light, controls);
        (!between || result.is_err()).then_some(result)
    }

    fn write(&mut self, now: Duration, light: &Lighting, controls: &Controls) -> Result<(), String> {
        let effect = Some((light.effect, light.speed));
        if self.running != effect {
            self.running = effect;
            self.started = now;
            self.next = now;
        }
        // Colours first: coming from dark, the old ones would flash.
        if light.brightness > 0 && (!is_animated(light.effect) || now >= self.next) {
            let seconds = now.saturating_sub(self.started).as_secs_f64();
            let colors = frame(light, seconds, self.heat.unwrap_or(0.0));
            // Before the write, so a keyboard that refuses is not asked again at once.
            self.next = now + (self.cost * SHARE).clamp(FASTEST, SLOWEST);
            if self.colors != Some(colors) {
                let before = Instant::now();
                controls.set_zone_colors(colors)?;
                // Follows a change within a few frames without jumping at every hiccup.
                self.cost = (self.cost * 3 + before.elapsed()) / 4;
                self.colors = Some(colors);
            }
        }
        if self.brightness != Some(light.brightness) {
            controls.set_backlight(light.brightness)?;
            self.brightness = Some(light.brightness);
        }
        Ok(())
    }

    /// Ends an animation with the plain colours, or it might end in the dark.
    pub fn settle(&mut self, light: &Lighting, controls: &Controls) -> Result<(), String> {
        if light.effect == Effect::Static || self.colors.is_none() {
            return Ok(());
        }
        self.colors = None;
        controls.set_zone_colors(light.colors)
    }
}
