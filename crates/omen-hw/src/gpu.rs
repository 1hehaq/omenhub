use std::fmt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use omen_core::{Gpu, GpuSample};

use crate::gpu_helper::Helper;
use crate::sys::{Root, text};

/// How many samples in a row an awake GPU may sit idle before it is given the chance to sleep.
const IDLE_SAMPLES: u8 = 5;

/// How long it gets. The driver powers it off a few seconds after the last user is gone.
const LEFT_ALONE: Duration = Duration::from_secs(20);

/// How long a silent helper is believed to be merely slow.
const SILENCE: Duration = Duration::from_secs(4);

/// Something that reads the GPU for as long as it exists. The tests have their own.
pub(crate) trait Reader: fmt::Debug + Send {
    fn latest(&mut self) -> Answer;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Answer {
    New(GpuSample),
    NothingNew,
    /// There is no library, or the driver is being replaced.
    Gone,
}

type Open = fn(&str) -> Option<Box<dyn Reader>>;

/// Watches the NVIDIA GPU without being the reason it is awake.
///
/// Asking it anything through NVML powers it on and keeps it on, at 10 W or so. So it is only
/// asked while the kernel says something else already woke it, and when it then does nothing for
/// a few seconds the reader is ended to see whether it falls asleep.
#[derive(Debug)]
pub struct GpuWatch {
    root: Root,
    device: Option<PathBuf>,
    open: Open,
    reader: Option<Box<dyn Reader>>,
    /// The last sample, and when the reader last said something.
    last: GpuSample,
    heard: Option<Instant>,
    idle: u8,
    leave_until: Option<Instant>,
}

impl GpuWatch {
    pub fn new(root: Root) -> GpuWatch {
        GpuWatch::with(root, |address| Helper::start(address).map(|h| Box::new(h) as Box<dyn Reader>))
    }

    fn with(root: Root, open: Open) -> GpuWatch {
        let device = root.display_device("0x10de");
        GpuWatch { root, device, open, reader: None, last: GpuSample::default(), heard: None, idle: 0, leave_until: None }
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

        if self.reader.is_none() {
            let address = device.file_name().unwrap_or_default().to_string_lossy();
            self.reader = (self.open)(&address);
            self.last = GpuSample::default();
            self.heard = Some(now);
        }
        match self.reader.as_mut().map_or(Answer::Gone, |r| r.latest()) {
            Answer::New(sample) => {
                self.last = sample;
                self.heard = Some(now);
                self.idle = if sample.load == Some(0) { self.idle + 1 } else { 0 };
                if self.idle >= IDLE_SAMPLES {
                    self.leave(now);
                }
                Gpu::Awake(sample)
            }
            Answer::NothingNew if self.heard.is_some_and(|at| now.saturating_duration_since(at) < SILENCE) => {
                Gpu::Awake(self.last)
            }
            // Do not try again every second.
            Answer::NothingNew | Answer::Gone => {
                self.leave(now);
                Gpu::Awake(GpuSample::default())
            }
        }
    }

    /// Lets go of the GPU, so that nothing here keeps it on.
    pub fn rest(&mut self) {
        self.reader = None;
        self.idle = 0;
        self.leave_until = None;
    }

    fn leave(&mut self, now: Instant) {
        self.rest();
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
        fn latest(&mut self) -> Answer {
            Answer::New(GpuSample { temp: Some(50), load: Some(LOAD.get()), ..GpuSample::default() })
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
    fn a_busy_gpu_is_sampled_every_time_by_one_reader() {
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
        assert_eq!((OPENED.get(), OPEN_NOW.get()), (1, 0), "the reader holds the GPU awake");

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
    fn falling_asleep_ends_the_reader() {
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
    fn a_reader_that_falls_silent_is_ended_and_its_last_words_are_not_repeated_for_ever() {
        #[derive(Debug)]
        struct Hangs(bool);
        impl Reader for Hangs {
            fn latest(&mut self) -> Answer {
                let first = !std::mem::replace(&mut self.0, true);
                let sample = GpuSample { temp: Some(70), ..GpuSample::default() };
                if first { Answer::New(sample) } else { Answer::NothingNew }
            }
        }
        let f = Fixture::new();
        f.set(STATUS, "active");
        let mut watch = GpuWatch::with(f.root(), |_| Some(Box::new(Hangs(false))));
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        assert!(matches!(watch.poll(at(0)), Gpu::Awake(s) if s.temp == Some(70)));
        assert!(matches!(watch.poll(at(2)), Gpu::Awake(s) if s.temp == Some(70)), "merely slow");
        assert_eq!(watch.poll(at(5)), Gpu::Awake(GpuSample::default()));
        assert!(watch.reader.is_none());
        assert_eq!(watch.poll(at(6)), Gpu::Idle);
    }

    #[test]
    fn a_machine_without_one_has_none() {
        let f = Fixture::new();
        f.remove("/sys/bus/pci/devices/0000:01:00.0");
        assert_eq!(GpuWatch::with(f.root(), fake).poll(Instant::now()), Gpu::Absent);
    }
}
