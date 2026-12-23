use std::fmt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use omen_core::{Gpu, GpuSample};

use crate::nvml::Session;
use crate::sys::{Root, text};

/// How many samples in a row an awake GPU may sit idle before it is given the chance to sleep.
const IDLE_SAMPLES: u8 = 5;

/// How long it gets. The driver powers it off a few seconds after the last user is gone.
const LEFT_ALONE: Duration = Duration::from_secs(20);

/// What a session with the GPU can be asked. The tests have their own.
trait Reader: fmt::Debug + Send {
    fn sample(&self) -> Option<GpuSample>;
}

impl Reader for Session {
    fn sample(&self) -> Option<GpuSample> {
        Session::sample(self)
    }
}

type Open = fn(&str) -> Option<Box<dyn Reader>>;

/// Watches the NVIDIA GPU without being the reason it is awake.
///
/// Asking it anything through NVML powers it on and keeps it on, at 10 W or so. So it is only
/// asked while the kernel says something else already woke it, and when it then does nothing for
/// a few seconds the session is closed to see whether it falls asleep.
#[derive(Debug)]
pub struct GpuWatch {
    root: Root,
    device: Option<PathBuf>,
    open: Open,
    session: Option<Box<dyn Reader>>,
    idle: u8,
    leave_until: Option<Instant>,
}

impl GpuWatch {
    pub fn new(root: Root) -> GpuWatch {
        GpuWatch::with(root, |address| Session::open(address).map(|s| Box::new(s) as Box<dyn Reader>))
    }

    fn with(root: Root, open: Open) -> GpuWatch {
        let device = root.display_device("0x10de");
        GpuWatch { root, device, open, session: None, idle: 0, leave_until: None }
    }

    pub fn poll(&mut self, now: Instant) -> Gpu {
        // The graphics switch can take the GPU off the bus, and a boot can bring it back late.
        if self.device.as_ref().is_none_or(|d| !d.exists()) {
            self.rest();
            self.device = self.root.display_device("0x10de");
        }
        let Some(device) = &self.device else { return Gpu::Absent };

        // `runtime_status` is the kernel's own bookkeeping; reading it does not touch the GPU.
        if text(&device.join("power/runtime_status")).as_deref() != Some("active") {
            self.rest();
            return Gpu::Asleep;
        }
        if self.leave_until.is_some_and(|until| now < until) {
            return Gpu::Idle;
        }
        self.leave_until = None;

        if self.session.is_none() {
            let address = device.file_name().unwrap_or_default().to_string_lossy();
            self.session = (self.open)(&address);
        }
        match self.session.as_ref().and_then(|s| s.sample()) {
            Some(sample) => {
                self.idle = if sample.load == Some(0) { self.idle + 1 } else { 0 };
                if self.idle >= IDLE_SAMPLES {
                    self.leave(now);
                }
                Gpu::Awake(sample)
            }
            // No library, or the driver is being replaced. Do not try every second.
            None => {
                self.leave(now);
                Gpu::Awake(GpuSample::default())
            }
        }
    }

    /// Lets go of the GPU, so that nothing here keeps it on.
    pub fn rest(&mut self) {
        self.session = None;
        self.idle = 0;
        self.leave_until = None;
    }

    fn leave(&mut self, now: Instant) {
        self.session = None;
        self.idle = 0;
        self.leave_until = Some(now + LEFT_ALONE);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::fixture::Fixture;

    const STATUS: &str = "/sys/bus/pci/devices/0000:01:00.0/power/runtime_status";

    thread_local! {
        static OPENED: Cell<u32> = const { Cell::new(0) };
        static OPEN_NOW: Cell<u32> = const { Cell::new(0) };
        static LOAD: Cell<u8> = const { Cell::new(0) };
    }

    #[derive(Debug)]
    struct Fake;

    impl Reader for Fake {
        fn sample(&self) -> Option<GpuSample> {
            Some(GpuSample { temp: Some(50), load: Some(LOAD.get()), ..GpuSample::default() })
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            OPEN_NOW.set(OPEN_NOW.get() - 1);
        }
    }

    fn fake(address: &str) -> Option<Box<dyn Reader>> {
        assert_eq!(address, "0000:01:00.0");
        OPENED.set(OPENED.get() + 1);
        OPEN_NOW.set(OPEN_NOW.get() + 1);
        Some(Box::new(Fake))
    }

    /// Polls once a second and returns the time after the last poll.
    fn run(watch: &mut GpuWatch, from: Instant, seconds: u64) -> Instant {
        for i in 0..seconds {
            watch.poll(from + Duration::from_secs(i));
        }
        from + Duration::from_secs(seconds)
    }

    #[test]
    fn gpu_asleep_never_opens_nvml() {
        let f = Fixture::new();
        let mut watch = GpuWatch::with(f.root(), |_| panic!("woke a sleeping GPU"));
        for status in ["suspended", "suspending", "resuming", "error"] {
            f.set(STATUS, status);
            assert_eq!(watch.poll(Instant::now()), Gpu::Asleep, "{status}");
        }
    }

    #[test]
    fn a_busy_gpu_is_sampled_every_time_through_one_session() {
        let f = Fixture::new();
        f.set(STATUS, "active");
        LOAD.set(60);
        let mut watch = GpuWatch::with(f.root(), fake);
        run(&mut watch, Instant::now(), 60);
        assert_eq!((OPENED.get(), OPEN_NOW.get()), (1, 1));
    }

    #[test]
    fn idle_gpu_is_left_alone_for_a_while() {
        let f = Fixture::new();
        f.set(STATUS, "active");
        LOAD.set(0);
        let mut watch = GpuWatch::with(f.root(), fake);
        let start = Instant::now();
        let after = run(&mut watch, start, u64::from(IDLE_SAMPLES));
        assert_eq!((OPENED.get(), OPEN_NOW.get()), (1, 0), "the session holds the GPU awake");

        // Someone else keeps it on, and nothing is asked.
        assert_eq!(watch.poll(after), Gpu::Idle);
        let after = run(&mut watch, after, LEFT_ALONE.as_secs() - 1);
        assert_eq!(OPENED.get(), 1);

        // Then look again.
        LOAD.set(30);
        run(&mut watch, after, 10);
        assert_eq!((OPENED.get(), OPEN_NOW.get()), (2, 1));
    }

    #[test]
    fn falling_asleep_closes_the_session() {
        let f = Fixture::new();
        f.set(STATUS, "active");
        LOAD.set(10);
        let mut watch = GpuWatch::with(f.root(), fake);
        run(&mut watch, Instant::now(), 2);
        f.set(STATUS, "suspended");
        assert_eq!(watch.poll(Instant::now()), Gpu::Asleep);
        assert_eq!(OPEN_NOW.get(), 0);
    }

    #[test]
    fn a_driver_that_does_not_answer_is_asked_rarely() {
        thread_local!(static TRIES: Cell<u32> = const { Cell::new(0) });
        let f = Fixture::new();
        f.set(STATUS, "active");
        let mut watch = GpuWatch::with(f.root(), |_| {
            TRIES.set(TRIES.get() + 1);
            None
        });
        let start = Instant::now();
        assert_eq!(watch.poll(start), Gpu::Awake(GpuSample::default()));
        run(&mut watch, start, 60);
        assert_eq!(TRIES.get(), 3);
    }

    #[test]
    fn a_machine_without_one_has_none() {
        let f = Fixture::new();
        f.remove("/sys/bus/pci/devices/0000:01:00.0");
        assert_eq!(GpuWatch::with(f.root(), fake).poll(Instant::now()), Gpu::Absent);
    }
}
