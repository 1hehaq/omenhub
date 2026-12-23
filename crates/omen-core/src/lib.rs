//! What the omenhub service, its command-line client and the app agree on: performance profiles,
//! fan curves, lighting, the settings document, the status report and the socket framing.
//!
//! Nothing here touches the machine. That keeps every rule about what is allowed testable without
//! hardware, and lets the service refuse a bad request with the same code the app uses to avoid
//! making one.

#![forbid(unsafe_code)]

mod curve;
mod effects;
mod rgb;
mod settings;
mod status;
mod text;
pub mod wire;

pub use curve::{Curve, MAX_POINTS, MIN_POINTS, Point, TEMP_MAX, TEMP_MIN};
pub use effects::{ZONE_POSITION, frame, is_animated};
pub use rgb::Rgb;
pub use settings::{
    Automation, Battery, CHARGE_LIMIT, CPU_LIMIT_WATTS, Effect, FanMode, GpuBoost, Lighting, Profile, Settings,
    Tuning, Zone,
};
pub use status::{Caps, FanState, Gpu, GpuSample, Mux, Status};
pub use text::pairs;

/// The slowest speed omenhub ever asks for. Level 0 stops the fans on board `8BCD`, and they stay
/// stopped after the firmware's own keep-alive lapses, so there is no "off".
pub const RPM_FLOOR: u16 = 2000;

/// The fastest speed that can be set by hand. The driver takes its ceiling from the fan table in the
/// BIOS, which is 6200 or 6300 rpm depending on the version; [`FanMode::Max`] has no ceiling.
pub const RPM_TOP: u16 = 6200;

/// From this many °C on, the service never runs the fans slower than this, whatever was asked.
pub const HEAT_FLOOR: (u8, u16) = (85, 4500);
