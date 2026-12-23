//! The machine: what it is, what its sensors say, and the few things that can be changed.
//!
//! Every path goes through [`Root`], so tests run against a captured copy of the laptop's sysfs
//! and procfs instead of the real ones.

mod battery;
mod cpu;
#[cfg(any(test, feature = "fixture"))]
pub mod fixture;
mod machine;
mod rates;
mod sampler;
mod sys;

pub use battery::{Battery, Charge};
pub use cpu::Core;
pub use machine::Machine;
pub use rates::Rates;
pub use sampler::{Igpu, Memory, Sample, Sampler, Temperatures};
pub use sys::Root;
