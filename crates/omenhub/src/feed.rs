//! The thread that reads the sensors, once a second and only while someone can see the window.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use omen_core::{Gpu, Profile};
use omen_hw::{Controls, GpuWatch, Root, Sample, Sampler};
use rune::Waker;

const EVERY: Duration = Duration::from_secs(1);

/// What was read at one moment.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    pub at: Option<Instant>,
    pub sample: Sample,
    /// What the service would otherwise know. Only read when it is not there: a fan read waits
    /// 25 ms for the embedded controller, and two programs watching the GPU keep it awake.
    pub fan_rpm: Option<[u16; 2]>,
    pub gpu: Gpu,
    pub profile: Option<Profile>,
}

#[derive(Debug, Default)]
struct Wanted {
    running: bool,
    alone: bool,
}

/// Starts, stops and steers the thread.
#[derive(Clone, Debug, Default)]
pub struct Feed {
    wanted: Arc<(Mutex<Wanted>, Condvar)>,
}

impl Feed {
    pub fn start(readings: Sender<Reading>, wake: Waker) -> Feed {
        let feed = Feed::default();
        let wanted = feed.wanted.clone();
        let run = move || read_for_ever(&wanted, &readings, &wake);
        if let Err(e) = thread::Builder::new().name("sensors".into()).spawn(run) {
            eprintln!("omenhub: no sensor thread: {e}");
        }
        feed
    }

    pub fn run(&self, running: bool) {
        self.change(|w| w.running = running);
    }

    /// Whether the service is absent, so that this has to read its share too.
    pub fn alone(&self, alone: bool) {
        self.change(|w| w.alone = alone);
    }

    fn change(&self, f: impl FnOnce(&mut Wanted)) {
        f(&mut self.wanted.0.lock().unwrap_or_else(PoisonError::into_inner));
        self.wanted.1.notify_one();
    }
}

fn read_for_ever(wanted: &(Mutex<Wanted>, Condvar), readings: &Sender<Reading>, wake: &Waker) {
    let mut sampler = Sampler::new(Root::default());
    let controls = Controls::new(Root::default());
    let mut gpu = GpuWatch::new(Root::default());
    let mut fan_rpm = None;
    let mut due = Instant::now();
    for tick in 0u32.. {
        // Until the next reading is due, or for as long as nobody looks.
        let lock = |r: Result<_, _>| r.unwrap_or_else(PoisonError::into_inner);
        let mut now_wanted = lock(wanted.0.lock());
        loop {
            if !now_wanted.running {
                gpu.rest();
                now_wanted = lock(wanted.1.wait(now_wanted));
                due = Instant::now();
                continue;
            }
            let left = due.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            now_wanted = wanted.1.wait_timeout(now_wanted, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        let alone = now_wanted.alone;
        drop(now_wanted);

        let now = Instant::now();
        due = now + EVERY;
        let mut reading = Reading { at: Some(now), sample: sampler.sample(now), ..Reading::default() };
        if alone {
            if tick % 2 == 0 {
                fan_rpm = controls.fan_rpm();
            }
            reading.fan_rpm = fan_rpm;
            reading.gpu = gpu.poll(now);
            reading.profile = controls.profile();
        } else {
            gpu.rest();
        }
        if readings.send(reading).is_err() {
            return;
        }
        wake();
    }
}
