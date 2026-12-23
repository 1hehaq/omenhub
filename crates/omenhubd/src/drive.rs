//! Carries out what the [fan engine](crate::fan) decides, with as few firmware calls as possible.

use std::time::Duration;

use omen_core::Profile;
use omen_hw::{Controls, FanCommand};

use crate::fan::Order;

/// The firmware forgets speeds and full speed two minutes after the last request.
const REPEAT: Duration = Duration::from_secs(30);

/// How long the fans are still watched after going back to the firmware, which can take minutes
/// to use its own curve again.
const RELEASE_WATCH: Duration = Duration::from_secs(8 * 60);

/// What the fans get when something ends that left them at an unknown or impossible speed.
const HEALTHY: [u16; 2] = [3000, 3000];

/// What the firmware was told last.
#[derive(Clone, Copy, Debug)]
struct Sent {
    order: Order,
    profile: Profile,
    at: Duration,
}

/// What is known about who drives the fans.
#[derive(Debug)]
enum Known {
    /// Nobody has touched them since the machine started.
    Untouched,
    /// Somebody has, or a request failed halfway.
    Unclear,
    Sent(Sent),
}

#[derive(Debug)]
pub struct FanDriver {
    known: Known,
    /// The profile the fans were taken with, while they are taken.
    taken: Option<Profile>,
    mode_sent: bool,
}

impl FanDriver {
    /// Continues from where another service, or another driver, may have left the fans.
    pub fn new(controls: &Controls) -> FanDriver {
        let known = if controls.fans_taken() { Known::Unclear } else { Known::Untouched };
        FanDriver { known, taken: None, mode_sent: false }
    }

    /// What was sent no longer holds: the module gives the fans back when the laptop sleeps.
    pub fn forget(&mut self) {
        if !matches!(self.known, Known::Untouched) {
            self.known = Known::Unclear;
        }
        self.taken = None;
    }

    /// Whether the thermal mode was sent, which puts the power limits back to that mode's own.
    /// Asking resets it.
    pub fn take_mode_sent(&mut self) -> bool {
        std::mem::take(&mut self.mode_sent)
    }

    /// Whether the firmware has had the fans for so long that nobody needs to look after them.
    pub fn is_at_rest(&self, now: Duration) -> bool {
        match self.known {
            Known::Untouched => true,
            Known::Unclear => false,
            Known::Sent(sent) => sent.order == Order::Firmware && now.saturating_sub(sent.at) >= RELEASE_WATCH,
        }
    }

    /// Sends the order if the firmware does not already follow it. `None` means nothing was sent.
    pub fn carry_out(
        &mut self,
        controls: &Controls,
        now: Duration,
        profile: Profile,
        order: Order,
    ) -> Option<Result<(), String>> {
        // The firmware counts in hundreds; anything finer would be sent for nothing.
        let order = match order {
            Order::Speeds(s) => Order::Speeds(s.map(|rpm| rpm.div_ceil(100) * 100)),
            other => other,
        };
        let followed = match (&self.known, order) {
            (Known::Untouched, Order::Firmware) => true,
            // A profile brings its own thermal mode, so once is enough.
            (Known::Sent(sent), Order::Firmware) => sent.order == order,
            (Known::Sent(sent), _) => {
                sent.order == order && sent.profile == profile && now.saturating_sub(sent.at) < REPEAT
            }
            _ => false,
        };
        if followed {
            return None;
        }
        let result = self.send(controls, profile, order);
        self.known = match result {
            Ok(()) => Known::Sent(Sent { order, profile, at: now }),
            // Whatever half of it arrived, start over next time.
            Err(_) => Known::Unclear,
        };
        if result.is_err() {
            self.taken = None;
        }
        Some(result)
    }

    fn send(&mut self, controls: &Controls, profile: Profile, order: Order) -> Result<(), String> {
        if controls.quiet_hp_wmi() == Ok(true) {
            // That asked for speed 0. Undo it before anything else can fail.
            self.take(controls, profile)?;
            controls.fan(FanCommand::Speeds(HEALTHY))?;
        }
        match order {
            Order::Firmware => {
                controls.fan(FanCommand::Firmware(profile))?;
                self.taken = None;
                self.mode_sent = true;
                Ok(())
            }
            Order::Max => {
                // Full speed works without taking the fans, and matters more.
                let _ = self.take(controls, profile);
                controls.fan(FanCommand::Max)
            }
            Order::Speeds(speeds) => {
                self.take(controls, profile)?;
                controls.fan(FanCommand::Speeds(speeds))
            }
        }
    }

    fn take(&mut self, controls: &Controls, profile: Profile) -> Result<(), String> {
        if self.taken != Some(profile) {
            controls.fan(FanCommand::Software(profile))?;
            self.taken = Some(profile);
            self.mode_sent = true;
        }
        Ok(())
    }
}
