//! The few calls of NVIDIA's management library omenhub needs, loaded at run time so nothing
//! depends on the driver being installed.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::fmt;
use std::ptr;
use std::sync::OnceLock;

use omen_core::GpuSample;

unsafe extern "C" {
    fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

const RTLD_NOW: c_int = 2;
const TEMPERATURE_GPU: c_uint = 0;
const CLOCK_GRAPHICS: c_uint = 0;

type Handle = *mut c_void;
type Status = c_int;

#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: c_uint,
    memory: c_uint,
}

#[repr(C)]
#[derive(Default)]
struct Memory {
    total: u64,
    free: u64,
    used: u64,
}

/// Declares the functions of the library once: the field, the symbol and the type nvml.h gives it.
macro_rules! library {
    ($($field:ident = $symbol:literal: $type:ty;)+) => {
        /// The functions of `libnvidia-ml` used here.
        struct Library {
            $($field: $type,)+
        }

        impl Library {
            /// Loads the library the first time and keeps it. Loading alone does not touch the GPU.
            fn get() -> Option<&'static Library> {
                static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
                // A missing library is remembered too: it will not appear while we run.
                LIBRARY.get_or_init(Library::load).as_ref()
            }

            fn load() -> Option<Library> {
                // SAFETY: the name is a C string and the flag is one glibc defines. The library's
                // own initialisers have no requirements towards the program loading it.
                let library = unsafe { dlopen(c"libnvidia-ml.so.1".as_ptr(), RTLD_NOW) };
                if library.is_null() {
                    return None;
                }
                let symbol = |name: &CStr| {
                    // SAFETY: `library` came from dlopen and is never closed; the name is a C string.
                    let f = unsafe { dlsym(library, name.as_ptr()) };
                    (!f.is_null()).then_some(f)
                };
                Some(Library {
                    // SAFETY: the pointer is the exported function of that name, and NVML keeps
                    // these functions as nvml.h declares them.
                    $($field: unsafe { std::mem::transmute::<*mut c_void, $type>(symbol($symbol)?) },)+
                })
            }
        }
    };
}

library! {
    init = c"nvmlInit_v2": unsafe extern "C" fn() -> Status;
    shutdown = c"nvmlShutdown": unsafe extern "C" fn() -> Status;
    handle = c"nvmlDeviceGetHandleByPciBusId_v2": unsafe extern "C" fn(*const c_char, *mut Handle) -> Status;
    temperature = c"nvmlDeviceGetTemperature": unsafe extern "C" fn(Handle, c_uint, *mut c_uint) -> Status;
    utilization = c"nvmlDeviceGetUtilizationRates": unsafe extern "C" fn(Handle, *mut Utilization) -> Status;
    power = c"nvmlDeviceGetPowerUsage": unsafe extern "C" fn(Handle, *mut c_uint) -> Status;
    power_limit = c"nvmlDeviceGetEnforcedPowerLimit": unsafe extern "C" fn(Handle, *mut c_uint) -> Status;
    clock = c"nvmlDeviceGetClockInfo": unsafe extern "C" fn(Handle, c_uint, *mut c_uint) -> Status;
    memory = c"nvmlDeviceGetMemoryInfo": unsafe extern "C" fn(Handle, *mut Memory) -> Status;
}

/// An open session with one GPU. While it exists, the GPU cannot power off.
pub(crate) struct Session {
    library: &'static Library,
    device: Handle,
}

// SAFETY: NVML is documented as thread-safe, and device handles are valid in every thread.
unsafe impl Send for Session {}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Session")
    }
}

impl Session {
    /// Opens the GPU at this PCI address, like `0000:01:00.0`. Wakes it up.
    pub fn open(address: &str) -> Option<Session> {
        let library = Library::get()?;
        let address = CString::new(address).ok()?;
        // SAFETY: init takes nothing, and every successful one is paired with the shutdown in
        // `drop`.
        if unsafe { (library.init)() } != 0 {
            return None;
        }
        let mut session = Session { library, device: ptr::null_mut() };
        // SAFETY: the address is a C string and the handle a place for one pointer. On failure
        // `session` is dropped, which shuts NVML down again.
        let status = unsafe { (library.handle)(address.as_ptr(), &mut session.device) };
        (status == 0 && !session.device.is_null()).then_some(session)
    }

    /// `None` if the GPU no longer answers. A value this GPU does not report is absent.
    pub fn sample(&self) -> Option<GpuSample> {
        let (l, device) = (self.library, self.device);
        let number = |ask: &dyn Fn(*mut c_uint) -> Status| {
            let mut value = 0;
            (ask(&mut value) == 0).then_some(value)
        };
        let mut load = Utilization::default();
        let mut memory = Memory::default();
        // SAFETY for all of these: `device` is a live handle of this session, and every pointer
        // is to a local of the type nvml.h asks for that outlives the call.
        let temp = number(&|v| unsafe { (l.temperature)(device, TEMPERATURE_GPU, v) })?;
        let has_load = unsafe { (l.utilization)(device, &mut load) } == 0;
        let has_memory = unsafe { (l.memory)(device, &mut memory) } == 0;
        let watts = |milliwatts: c_uint| milliwatts as f32 / 1000.0;
        let megabytes = |bytes: u64| (bytes >> 20) as u32;
        let watt_limit = number(&|v| unsafe { (l.power_limit)(device, v) }).map(watts);
        Some(GpuSample {
            temp: u8::try_from(temp).ok(),
            load: has_load.then_some(load.gpu.min(100) as u8),
            watts: number(&|v| unsafe { (l.power)(device, v) }).map(watts).filter(|&w| believable(w, watt_limit)),
            watt_limit,
            clock_mhz: number(&|v| unsafe { (l.clock)(device, CLOCK_GRAPHICS, v) }).map(|c| c as u16),
            memory_used_mb: has_memory.then(|| megabytes(memory.used)),
            memory_total_mb: has_memory.then(|| megabytes(memory.total)),
        })
    }
}

/// Whether the GPU can be using this much. For the first second after it woke up, this driver says
/// 588 W.
fn believable(watts: f32, limit: Option<f32>) -> bool {
    // No laptop gives its GPU 200 W.
    watts <= limit.unwrap_or(200.0) * 1.5
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: pairs with the successful init in `open`. The handle is not used afterwards.
        unsafe { (self.library.shutdown)() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_power_reported_right_after_waking_up_is_not_believed() {
        assert!(!believable(588.206, Some(110.0)));
        assert!(!believable(588.206, None));
        assert!(believable(3.9, Some(110.0)));
        assert!(believable(3.9, None));
        assert!(believable(124.0, Some(110.0)), "short peaks above the limit are real");
    }
}
