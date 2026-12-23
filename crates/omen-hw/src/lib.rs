//! The machine: what it is, what its sensors say, and the few things that can be changed.
//!
//! Every path goes through [`Root`], so tests run against a captured copy of the laptop's sysfs
//! and procfs instead of the real ones.

mod battery;
mod chips;
mod controls;
mod cpu;
mod gpu;
mod gpu_helper;
#[cfg(any(test, feature = "fixture"))]
pub mod fixture;
mod igpu;
mod key;
mod machine;
mod nvml;
mod outputs;
mod package;
mod rates;
mod sampler;
mod sys;

pub use battery::{Battery, Charge, power};
pub use controls::{Controls, FanCommand};
pub use cpu::Core;
pub use gpu::GpuWatch;
pub use gpu_helper::serve_gpu_helper;
pub use igpu::Igpu;
pub use key::{is_pressed, omen_key};
pub use machine::Machine;
pub use outputs::{Maker, Output, outputs};
pub use package::PackageMeter;
pub use rates::Rates;
pub use sampler::{Memory, Sample, Sampler, Temperatures};
pub use sys::Root;
