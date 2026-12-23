//! Looks at something again and again, away from the thread that draws, for as long as somebody wants
//! to know. What has not changed is not reported.

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rune::Waker;

#[derive(Debug, Default)]
struct Wanted {
    running: bool,
    /// Not to wait for the next time.
    now: bool,
    /// The window is gone.
    over: bool,
}

type Shared = Arc<(Mutex<Wanted>, Condvar)>;

#[derive(Debug)]
pub struct Lookout<T> {
    wanted: Shared,
    seen: Option<Receiver<T>>,
}

/// One that never sees anything.
impl<T> Default for Lookout<T> {
    fn default() -> Lookout<T> {
        Lookout { wanted: Shared::default(), seen: None }
    }
}

impl<T: Clone + PartialEq + Send + 'static> Lookout<T> {
    /// Starts at rest. See [`Lookout::want`].
    pub fn start(name: &str, every: Duration, wake: Waker, mut look: impl FnMut() -> T + Send + 'static) -> Lookout<T> {
        let wanted = Shared::default();
        let (tx, seen) = channel();
        let theirs = wanted.clone();
        let run = move || {
            let mut last = None;
            while wait(&theirs, every) {
                let now = look();
                if last.as_ref() != Some(&now) {
                    last = Some(now.clone());
                    if tx.send(now).is_err() {
                        return;
                    }
                    wake();
                }
            }
        };
        if let Err(e) = thread::Builder::new().name(name.into()).spawn(run) {
            eprintln!("omenhub: no thread for {name}: {e}");
        }
        Lookout { wanted, seen: Some(seen) }
    }
}

impl<T> Lookout<T> {
    /// Whether somebody wants to know. Who starts to is told at once.
    pub fn want(&self, running: bool) {
        self.change(|w| {
            w.now |= running && !w.running;
            w.running = running;
        });
    }

    /// Looks again without waiting, because something was changed.
    pub fn again(&self) {
        self.change(|w| w.now = true);
    }

    /// The newest there is, if that is news.
    pub fn news(&self) -> Option<T> {
        self.seen.as_ref()?.try_iter().last()
    }

    fn change(&self, f: impl FnOnce(&mut Wanted)) {
        f(&mut self.wanted.0.lock().unwrap_or_else(PoisonError::into_inner));
        self.wanted.1.notify_one();
    }
}

impl<T> Drop for Lookout<T> {
    fn drop(&mut self) {
        self.change(|w| w.over = true);
    }
}

/// Until the next look is due. False if there will be none.
fn wait((wanted, changed): &(Mutex<Wanted>, Condvar), every: Duration) -> bool {
    let due = Instant::now() + every;
    let mut wanted = wanted.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if wanted.over {
            return false;
        }
        if wanted.running {
            let left = if wanted.now { Duration::ZERO } else { due.saturating_duration_since(Instant::now()) };
            if left.is_zero() {
                wanted.now = false;
                return true;
            }
            wanted = changed.wait_timeout(wanted, left).unwrap_or_else(PoisonError::into_inner).0;
        } else {
            wanted = changed.wait(wanted).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    struct Counted {
        lookout: Lookout<u32>,
        looks: Arc<AtomicU32>,
        world: Arc<AtomicU32>,
        woken: Receiver<()>,
    }

    fn counted(every: Duration) -> Counted {
        let (looks, world) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(7)));
        let (tx, woken) = channel();
        let wake: Waker = Arc::new(move || {
            let _ = tx.send(());
        });
        let (count, seen) = (looks.clone(), world.clone());
        let look = move || {
            count.fetch_add(1, Ordering::SeqCst);
            seen.load(Ordering::SeqCst)
        };
        Counted { lookout: Lookout::start("test", every, wake, look), looks, world, woken }
    }

    const SOON: Duration = Duration::from_secs(5);
    const NEVER: Duration = Duration::from_millis(60);

    #[test]
    fn it_looks_only_while_somebody_wants_to_know() {
        let c = counted(Duration::from_millis(5));
        assert!(c.woken.recv_timeout(NEVER).is_err());
        assert_eq!(c.looks.load(Ordering::SeqCst), 0, "nobody asked");
        c.lookout.want(true);
        c.woken.recv_timeout(SOON).expect("told");
        assert_eq!(c.lookout.news(), Some(7));
        assert!(c.woken.recv_timeout(NEVER).is_err(), "nothing changed");
        assert!(c.looks.load(Ordering::SeqCst) > 2, "but it went on looking");
        c.world.store(8, Ordering::SeqCst);
        c.woken.recv_timeout(SOON).expect("told");
        assert_eq!((c.lookout.news(), c.lookout.news()), (Some(8), None));
        c.lookout.want(false);
        thread::sleep(NEVER);
        let looks = c.looks.load(Ordering::SeqCst);
        thread::sleep(NEVER);
        assert_eq!(c.looks.load(Ordering::SeqCst), looks, "at rest");
    }

    #[test]
    fn who_changed_something_does_not_wait() {
        let c = counted(Duration::from_secs(3600));
        c.lookout.want(true);
        c.woken.recv_timeout(SOON).expect("told at once");
        c.world.store(9, Ordering::SeqCst);
        c.lookout.want(true);
        assert!(c.woken.recv_timeout(NEVER).is_err(), "wanting it still is no reason to look");
        c.lookout.again();
        c.woken.recv_timeout(SOON).expect("told");
        assert_eq!(c.lookout.news(), Some(9));
        let looks = Arc::downgrade(&c.looks);
        drop(c);
        let end = Instant::now() + SOON;
        while looks.strong_count() > 0 && Instant::now() < end {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(looks.strong_count(), 0, "the thread goes with its owner");
    }
}
