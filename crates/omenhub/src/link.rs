//! The connection to `omenhubd`: a thread that reads what the service says and comes back after
//! it was away, and a queue that asks for one thing at a time.

use std::io::{BufReader, ErrorKind};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use omen_core::wire::{Report, Request};
use omen_core::{Mux, Profile, Settings};
use rune::Waker;

use crate::desktop::Init;

/// How long to leave an absent service alone before the next look.
const RETRY: Duration = Duration::from_secs(2);

/// Requests are small and the service reads at once, so a write that takes this long will not
/// end at all.
const WRITE_TIMEOUT: Duration = Duration::from_millis(250);

/// Why there is no service to talk to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Absence {
    /// It is not installed.
    Missing,
    /// It is installed but does not run.
    Stopped,
    /// It does not talk to this user.
    Forbidden,
}

/// One or two a second, so their size does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Connected,
    Lost(Absence),
    Report(Report),
}

#[derive(Debug, Default)]
struct Shared {
    running: bool,
    stream: Option<UnixStream>,
}

#[derive(Clone, Debug, Default)]
pub struct Link {
    shared: Arc<(Mutex<Shared>, Condvar)>,
}

impl Link {
    pub fn start(socket: PathBuf, news: Sender<News>, wake: Waker) -> Link {
        let link = Link::default();
        let inner = link.clone();
        let run = move || inner.listen_for_ever(&socket, &news, &wake);
        if let Err(e) = thread::Builder::new().name("service".into()).spawn(run) {
            eprintln!("omenhub: no service thread: {e}");
        }
        link
    }

    /// Hangs up while nobody looks, so that the service can go back to rest, and calls again.
    pub fn run(&self, running: bool) {
        let mut shared = self.lock();
        shared.running = running;
        if !running && let Some(stream) = shared.stream.take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        self.shared.1.notify_one();
    }

    /// Sends a request. If that fails the connection is over, which the thread reports.
    pub fn send(&self, request: &Request) {
        let mut shared = self.lock();
        if let Some(stream) = &mut shared.stream
            && request.write(stream).is_err()
        {
            let _ = stream.shutdown(Shutdown::Both);
            shared.stream = None;
        }
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn listen_for_ever(&self, socket: &Path, news: &Sender<News>, wake: &Waker) {
        let tell = |n: News| {
            let heard = news.send(n).is_ok();
            wake();
            heard
        };
        let mut said = None;
        loop {
            let shared = self.lock();
            drop(self.shared.1.wait_while(shared, |s| !s.running).unwrap_or_else(PoisonError::into_inner));

            let absence = match UnixStream::connect(socket) {
                Ok(stream) => {
                    let mut met = false;
                    let first = |n: News| (std::mem::replace(&mut met, true) || tell(News::Connected)) && tell(n);
                    let Some(absence) = self.listen(stream, first) else { return };
                    if met {
                        said = None;
                    }
                    absence
                }
                Err(e) if e.kind() == ErrorKind::PermissionDenied => Absence::Forbidden,
                Err(e) if e.kind() == ErrorKind::NotFound && Init::find(Path::new("/")).is_none() => Absence::Missing,
                Err(_) => Absence::Stopped,
            };
            let shared = self.lock();
            // Hanging up on purpose is not a loss.
            if !shared.running {
                continue;
            }
            if said.replace(absence) != Some(absence) && !tell(News::Lost(absence)) {
                return;
            }
            let _ = self.shared.1.wait_timeout_while(shared, RETRY, |s| s.running);
        }
    }

    /// Passes on what the service says until the connection ends, and returns why it did, or `None`
    /// once nobody listens.
    fn listen(&self, stream: UnixStream, mut tell: impl FnMut(News) -> bool) -> Option<Absence> {
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
        let Ok(mut writer) = stream.try_clone() else { return Some(Absence::Stopped) };
        // If the service has hung up already, it may have said why.
        let _ = Request::Watch.write(&mut writer);
        self.lock().stream = Some(writer);
        let mut reader = BufReader::new(stream);
        let end = loop {
            let report = match Report::read(&mut reader) {
                Ok(Some(Report::Forbidden)) => break Absence::Forbidden,
                Ok(Some(report)) => report,
                Ok(None) | Err(_) => break Absence::Stopped,
            };
            if !tell(News::Report(report)) {
                return None;
            }
        };
        self.lock().stream = None;
        Some(end)
    }
}

/// Requests waiting for the service to finish the one before. Only the newest of a kind is worth
/// sending: a slider that was dragged has one end position.
#[derive(Debug, Default)]
pub struct Outbox {
    busy: bool,
    profile: Option<Profile>,
    mux: Option<Mux>,
    settings: Option<Settings>,
    key: Option<bool>,
    watch: bool,
}

impl Outbox {
    /// A new connection answers the thread's own request to watch first.
    pub fn connected(&mut self) {
        *self = Outbox { busy: true, ..Outbox::default() };
    }

    pub fn put(&mut self, request: Request) {
        match request {
            Request::Watch => self.watch = true,
            Request::Apply(settings) => self.settings = Some(settings),
            Request::Profile(profile) => self.profile = Some(profile),
            Request::Mux(mux) => self.mux = Some(mux),
            Request::Key(on) => self.key = Some(on),
        }
    }

    /// The service has answered the last request.
    pub fn answered(&mut self) {
        self.busy = false;
    }

    /// Whether settings are still on their way, so that the service's copy is older than ours.
    pub fn is_ahead(&self) -> bool {
        self.busy || self.settings.is_some()
    }

    pub fn next(&mut self) -> Option<Request> {
        if self.busy {
            return None;
        }
        let profile = self.profile.take().map(Request::Profile);
        let request = profile
            .or_else(|| self.settings.take().map(Request::Apply))
            .or_else(|| self.mux.take().map(Request::Mux))
            .or_else(|| self.key.take().map(Request::Key))
            .or_else(|| std::mem::take(&mut self.watch).then_some(Request::Watch));
        self.busy = request.is_some();
        request
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::{Receiver, channel};

    use omen_core::Status;

    use super::*;

    #[test]
    fn one_request_at_a_time_and_only_the_newest_of_a_kind() {
        let mut out = Outbox::default();
        assert_eq!(out.next(), None);
        let limited = |limit| {
            let mut s = Settings::default();
            s.battery.limit = Some(limit);
            s
        };
        out.put(Request::Apply(limited(60)));
        assert_eq!(out.next(), Some(Request::Apply(limited(60))));
        assert!(out.is_ahead());
        out.put(Request::Apply(limited(70)));
        out.put(Request::Apply(limited(80)));
        out.put(Request::Profile(Profile::Eco));
        assert_eq!(out.next(), None, "the first is not answered yet");
        out.answered();
        assert_eq!(out.next(), Some(Request::Profile(Profile::Eco)));
        assert!(out.is_ahead());
        out.answered();
        assert_eq!(out.next(), Some(Request::Apply(limited(80))));
        out.answered();
        assert!(!out.is_ahead());
        assert_eq!(out.next(), None);
    }

    #[test]
    fn looking_again_waits_for_everything_else() {
        let mut out = Outbox::default();
        out.put(Request::Watch);
        out.put(Request::Mux(Mux::Discrete));
        assert_eq!(out.next(), Some(Request::Mux(Mux::Discrete)));
        out.answered();
        assert_eq!(out.next(), Some(Request::Watch));
        out.answered();
        assert_eq!(out.next(), None);
    }

    #[test]
    fn a_new_connection_forgets_what_the_old_one_was_asked() {
        let mut out = Outbox::default();
        out.put(Request::Mux(Mux::Discrete));
        out.connected();
        assert_eq!(out.next(), None);
        out.answered();
        assert_eq!(out.next(), None);
    }

    fn start(name: &str) -> (PathBuf, Link, Receiver<News>) {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("omenhub-link-{}-{n}-{name}", std::process::id()));
        let (tx, rx) = channel();
        let link = Link::start(path.clone(), tx, Arc::new(|| {}));
        (path, link, rx)
    }

    fn hear(rx: &Receiver<News>) -> News {
        rx.recv_timeout(Duration::from_secs(5)).expect("news")
    }

    #[test]
    fn it_calls_only_while_wanted_and_comes_back() {
        let (path, link, rx) = start("comes-back");
        let listener = UnixListener::bind(&path).expect("bind");
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err(), "nobody looks yet");

        link.run(true);
        let (mut server, _) = listener.accept().expect("accept");
        let mut reader = BufReader::new(server.try_clone().expect("clone"));
        assert_eq!(Request::read(&mut reader).expect("read"), Some(Ok(Request::Watch)));
        let status = Report::Status(Status { board: "8BCD".into(), ..Status::default() });
        status.write(&mut server).expect("write");
        assert_eq!(hear(&rx), News::Connected);
        assert_eq!(hear(&rx), News::Report(status));
        link.send(&Request::Profile(Profile::Eco));
        assert_eq!(Request::read(&mut reader).expect("read"), Some(Ok(Request::Profile(Profile::Eco))));

        // Hidden: it hangs up without a word.
        link.run(false);
        assert_eq!(Request::read(&mut reader).expect("read"), None);
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());

        // Shown again, and then the service goes away.
        link.run(true);
        let (mut server, _) = listener.accept().expect("accept again");
        Report::Done(Ok(())).write(&mut server).expect("write");
        assert_eq!(hear(&rx), News::Connected);
        assert_eq!(hear(&rx), News::Report(Report::Done(Ok(()))));
        drop(listener);
        std::fs::remove_file(&path).expect("remove");
        drop(server);
        assert_eq!(hear(&rx), News::Lost(Absence::Stopped));
    }

    #[test]
    fn whoever_may_not_use_the_service_hears_it_once_and_is_let_in_later() {
        let (path, link, rx) = start("forbidden");
        let listener = UnixListener::bind(&path).expect("bind");
        link.run(true);
        for _ in 0..2 {
            let (mut server, _) = listener.accept().expect("accept");
            Report::Forbidden.write(&mut server).expect("write");
        }
        assert_eq!(hear(&rx), News::Lost(Absence::Forbidden), "and never that it was connected");
        let (mut server, _) = listener.accept().expect("accept");
        Report::Done(Ok(())).write(&mut server).expect("write");
        assert_eq!(hear(&rx), News::Connected);
        assert_eq!(hear(&rx), News::Report(Report::Done(Ok(()))));
        std::fs::remove_file(&path).expect("remove");
    }

    #[test]
    fn a_refusal_is_heard_even_if_the_service_hung_up_first() {
        let (here, mut there) = UnixStream::pair().expect("pair");
        Report::Forbidden.write(&mut there).expect("write");
        drop(there);
        assert_eq!(Link::default().listen(here, |news| panic!("{news:?}")), Some(Absence::Forbidden));
    }

    #[test]
    fn a_missing_service_is_reported_once() {
        let (_, link, rx) = start("missing");
        link.run(true);
        assert!(matches!(hear(&rx), News::Lost(Absence::Missing | Absence::Stopped)));
        link.send(&Request::Watch);
        assert!(rx.recv_timeout(RETRY + Duration::from_millis(300)).is_err());
    }
}
