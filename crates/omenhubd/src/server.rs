//! Connects the [service](crate::service) to its clients and to time. One thread owns the
//! service; every client has a thread that only reads, and everything meets in one queue.

use std::io::{self, BufReader, ErrorKind};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use omen_core::wire::{Report, Request};
use omen_core::{Settings, Status};

use crate::notify::Notifier;
use crate::service::{Change, Service};
use crate::sys::{self, Peer};

/// More than any desktop has panels and widgets.
const MAX_CLIENTS: usize = 32;

/// A client that does not read for this long is dropped, so it cannot hold up the fans.
const PATIENCE: Duration = Duration::from_millis(100);

/// Readers only copy bytes.
const READER_STACK: usize = 128 * 1024;

/// Something the service has to react to.
#[derive(Debug)]
pub enum Event {
    /// A program of this user has connected.
    Joined(UnixStream, u32),
    Said(u64, Result<Request, String>),
    Left(u64),
    Changed(Change),
    /// The OMEN key was pressed.
    Key,
    /// The clock was set, or the machine woke up.
    ClockSet,
    Stop,
}

#[derive(Debug)]
struct Client {
    id: u64,
    user: u32,
    stream: UnixStream,
    /// Whether it is told about the OMEN key.
    has_key: bool,
    /// What it was sent last, once it has asked to watch.
    seen: Option<(Option<Arc<Settings>>, Status)>,
    /// Counts the client in for as long as either of its halves lives.
    _place: Arc<()>,
}

impl Client {
    fn send(&mut self, report: &Report) -> io::Result<()> {
        report.write(&mut self.stream)
    }

    /// Sends what is new since the last time.
    fn update(&mut self, settings: &Arc<Settings>, status: &Status) -> io::Result<()> {
        let Some((seen_settings, seen_status)) = &mut self.seen else { return Ok(()) };
        if seen_settings.as_ref().is_none_or(|s| s != settings) {
            Report::Settings(Settings::clone(settings)).write(&mut self.stream)?;
            *seen_settings = Some(settings.clone());
        }
        if seen_status != status {
            Report::Status(status.clone()).write(&mut self.stream)?;
            seen_status.clone_from(status);
        }
        Ok(())
    }
}

/// The queue everything meets in. It is short, so a client that floods the service waits.
pub fn queue() -> (SyncSender<Event>, Receiver<Event>) {
    sync_channel(64)
}

/// Lets clients in, if they may. Runs on its own thread until the process ends.
pub fn accept(listener: UnixListener, events: SyncSender<Event>, may_enter: impl Fn(&Peer) -> bool) {
    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                let Ok(peer) = sys::peer_of(&stream) else { continue };
                if !may_enter(&peer) {
                    // This fits into the connection's empty buffer, so nobody can make it wait.
                    let _ = Report::Forbidden.write(&mut stream);
                    continue;
                }
                if events.send(Event::Joined(stream, peer.user)).is_err() {
                    return;
                }
            }
            // Out of descriptors, most likely. Trying again at once would not help.
            Err(_) => thread::sleep(Duration::from_secs(1)),
        }
    }
}

/// Runs the service until it is told to stop. The caller decides what stopping means.
pub fn run(service: &mut Service, queue: &Receiver<Event>, events: &SyncSender<Event>, notifier: &Notifier) {
    let started = Instant::now();
    let now = || started.elapsed();
    let mut clients: Vec<Client> = Vec::new();
    let mut next_id = 0;
    let mut slept = sys::slept();
    let places = Arc::new(());
    let mut settings = Arc::new(service.settings().clone());

    service.start(now());
    notifier.ready();
    let mut alive = Instant::now();
    loop {
        let watched = clients.iter().any(|c| c.seen.is_some());
        let mut wait = service.idle_for(now(), watched);
        if let Some(interval) = notifier.interval() {
            wait = wait.min(interval.saturating_sub(alive.elapsed()));
        }
        let mut event = match queue.recv_timeout(wait) {
            Ok(event) => Some(event),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        while let Some(this) = event {
            match this {
                Event::Joined(stream, user) => {
                    if Arc::strong_count(&places) <= 2 * MAX_CLIENTS {
                        next_id += 1;
                        clients.extend(welcome(stream, user, next_id, events.clone(), places.clone()));
                    }
                }
                Event::Said(id, request) => {
                    if let Ok(Request::Key(on)) = request {
                        give_key(&mut clients, id, on);
                    }
                    let watch = matches!(request, Ok(Request::Watch));
                    let result = request.and_then(|r| serve(service, now(), r));
                    if let Some(client) = clients.iter_mut().find(|c| c.id == id) {
                        if watch {
                            // A status nobody has, so that whoever asks is always told.
                            client.seen = Some((None, Status::default()));
                        }
                        if client.send(&Report::Done(result)).is_err() {
                            drop_client(&mut clients, id);
                        }
                    }
                }
                Event::Left(id) => drop_client(&mut clients, id),
                Event::Changed(change) => service.changed(now(), change),
                Event::Key => {
                    let gone: Vec<u64> =
                        clients.iter_mut().filter(|c| c.has_key).filter_map(|c| c.send(&Report::Key).is_err().then_some(c.id)).collect();
                    gone.into_iter().for_each(|id| drop_client(&mut clients, id));
                }
                Event::ClockSet => {}
                Event::Stop => return,
            }
            event = queue.try_recv().ok();
        }

        // A sleep is noticed at the next event, whatever that is.
        let slept_now = sys::slept();
        let watched = clients.iter().any(|c| c.seen.is_some());
        if slept_now > slept + Duration::from_secs(1) {
            service.woke_up(now(), watched);
        }
        slept = slept_now;
        service.run(now(), watched);

        if *settings != *service.settings() {
            settings = Arc::new(service.settings().clone());
        }
        let gone: Vec<u64> = clients
            .iter_mut()
            .filter_map(|c| c.update(&settings, service.status()).is_err().then_some(c.id))
            .collect();
        gone.into_iter().for_each(|id| drop_client(&mut clients, id));

        if notifier.interval().is_some_and(|i| alive.elapsed() >= i) {
            notifier.alive();
            alive = Instant::now();
        }
    }
}

fn serve(service: &mut Service, now: Duration, request: Request) -> Result<(), String> {
    match request {
        Request::Watch | Request::Key(_) => Ok(()),
        Request::Apply(settings) => service.apply(now, settings),
        Request::Profile(profile) => service.choose_profile(now, profile),
        Request::Mux(mux) => service.choose_mux(mux),
    }
}

/// Tells one client of a user about the OMEN key from now on, or none, so that one press never does
/// two things.
fn give_key(clients: &mut [Client], id: u64, on: bool) {
    let Some(user) = clients.iter().find(|c| c.id == id).map(|c| c.user) else { return };
    for client in clients.iter_mut().filter(|c| c.user == user) {
        let had = std::mem::replace(&mut client.has_key, on && client.id == id);
        if had && !client.has_key {
            // If it is gone, its reader says so.
            let _ = client.send(&Report::Bye);
        }
    }
}

/// Starts to listen to a new client.
fn welcome(stream: UnixStream, user: u32, id: u64, events: SyncSender<Event>, place: Arc<()>) -> Option<Client> {
    stream.set_write_timeout(Some(PATIENCE)).ok()?;
    let reader = stream.try_clone().ok()?;
    let held = place.clone();
    let listen = move || {
        let _held = held;
        let mut reader = BufReader::new(reader);
        loop {
            match Request::read(&mut reader) {
                Ok(Some(request)) => {
                    if events.send(Event::Said(id, request)).is_err() {
                        return;
                    }
                }
                Err(e) if e.kind() == ErrorKind::InvalidData => {
                    // Where the next frame starts is anybody's guess now.
                    let _ = events.send(Event::Said(id, Err(e.to_string())));
                    break;
                }
                Ok(None) | Err(_) => break,
            }
        }
        let _ = events.send(Event::Left(id));
    };
    thread::Builder::new().name("client".into()).stack_size(READER_STACK).spawn(listen).ok()?;
    Some(Client { id, user, stream, has_key: false, seen: None, _place: place })
}

fn drop_client(clients: &mut Vec<Client>, id: u64) {
    clients.retain(|c| {
        if c.id == id {
            // Ends its reader too.
            let _ = c.stream.shutdown(Shutdown::Both);
        }
        c.id != id
    });
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};

    use omen_core::{FanMode, Gpu, Profile};
    use omen_hw::fixture::Fixture;

    use super::*;

    /// A service on a captured laptop with a real socket.
    struct Rig {
        f: Fixture,
        socket: PathBuf,
        /// Whether the next client may come in.
        open: Arc<AtomicBool>,
        events: SyncSender<Event>,
        engine: Option<thread::JoinHandle<()>>,
    }

    impl Rig {
        fn new() -> Rig {
            let f = Fixture::new();
            f.set("/sys/firmware/acpi/platform_profile", "balanced");
            let socket = f.root().path("/omenhub.sock");
            let listener = UnixListener::bind(&socket).expect("bind");
            let (events, received) = queue();
            let mut service = Service::new(f.root(), f.root().path("/state"));
            let accepting = events.clone();
            let open = Arc::new(AtomicBool::new(true));
            let door = open.clone();
            thread::spawn(move || accept(listener, accepting, |_| door.load(Ordering::SeqCst)));
            let sender = events.clone();
            let engine = thread::spawn(move || {
                run(&mut service, &received, &sender, &Notifier::from_env());
                service.stop(false);
            });
            Rig { f, socket, open, events, engine: Some(engine) }
        }

        fn stop(&mut self) {
            if let Some(engine) = self.engine.take() {
                self.events.send(Event::Stop).expect("running");
                engine.join().expect("a clean end");
            }
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            if !thread::panicking() {
                self.stop();
            }
        }
    }

    struct Friend {
        reader: BufReader<UnixStream>,
        stream: UnixStream,
    }

    impl Friend {
        fn new(socket: &Path) -> Friend {
            let stream = UnixStream::connect(socket).expect("connect");
            stream.set_read_timeout(Some(Duration::from_secs(5))).expect("timeout");
            Friend { reader: BufReader::new(stream.try_clone().expect("clone")), stream }
        }

        fn hear(&mut self) -> Report {
            Report::read(&mut self.reader).expect("readable").expect("still connected")
        }

        /// Asks and returns the answer, skipping news that arrive before it.
        fn ask(&mut self, request: &Request) -> Result<(), String> {
            request.write(&mut self.stream).expect("write");
            loop {
                if let Report::Done(result) = self.hear() {
                    return result;
                }
            }
        }

        fn hear_status(&mut self, wanted: impl Fn(&Status) -> bool) -> Status {
            loop {
                if let Report::Status(status) = self.hear()
                    && wanted(&status)
                {
                    return status;
                }
            }
        }
    }

    #[test]
    fn a_watcher_gets_everything_and_then_the_news() {
        let rig = Rig::new();
        let mut a = Friend::new(&rig.socket);
        assert_eq!(a.ask(&Request::Watch), Ok(()));
        assert_eq!(a.hear(), Report::Settings(Settings::default()));
        let status = a.hear_status(|s| s.fan_rpm.is_some());
        assert_eq!((status.board.as_str(), status.profile, &status.gpu), ("8BCD", Some(Profile::Balanced), &Gpu::Asleep));

        // Another client changes something, and the watcher hears of it.
        let mut settings = Settings::default();
        settings.tuning_mut(Profile::Balanced).fan_mode = FanMode::Max;
        assert_eq!(Friend::new(&rig.socket).ask(&Request::Apply(settings.clone())), Ok(()));
        while a.hear() != Report::Settings(settings.clone()) {}
        assert_eq!(Friend::new(&rig.socket).ask(&Request::Profile(Profile::Eco)), Ok(()));
        a.hear_status(|s| s.profile == Some(Profile::Eco));
    }

    #[test]
    fn who_asks_again_is_told_everything_again() {
        let rig = Rig::new();
        let mut a = Friend::new(&rig.socket);
        a.ask(&Request::Watch).expect("ok");
        a.hear_status(|_| true);
        // Nothing has changed since, so without asking there would be no news.
        a.ask(&Request::Watch).expect("ok");
        assert_eq!(a.hear(), Report::Settings(Settings::default()));
        a.hear_status(|s| s.board == "8BCD");
    }

    #[test]
    fn a_change_on_the_machine_reaches_the_watcher() {
        let rig = Rig::new();
        let mut a = Friend::new(&rig.socket);
        a.ask(&Request::Watch).expect("ok");
        rig.f.set("/sys/firmware/acpi/platform_profile", "performance");
        rig.events.send(Event::Changed(Change::Profile)).expect("send");
        a.hear_status(|s| s.profile == Some(Profile::Performance));
    }

    #[test]
    fn one_press_of_the_key_reaches_one_listener() {
        let rig = Rig::new();
        let press = || rig.events.send(Event::Key).expect("running");
        let [mut old, mut new, mut switch] = [(); 3].map(|()| Friend::new(&rig.socket));
        old.ask(&Request::Key(true)).expect("listening");
        press();
        assert_eq!(old.hear(), Report::Key);
        new.ask(&Request::Key(true)).expect("listening");
        assert_eq!(old.hear(), Report::Bye);
        press();
        assert_eq!(new.hear(), Report::Key);
        switch.ask(&Request::Key(false)).expect("off");
        assert_eq!(new.hear(), Report::Bye);
        press();
        // Nobody is told, and nobody has been told more than that.
        for friend in [&mut old, &mut new, &mut switch] {
            friend.ask(&Request::Key(false)).expect("still served");
            friend.stream.set_read_timeout(Some(Duration::from_millis(30))).expect("timeout");
            assert!(Report::read(&mut friend.reader).is_err(), "something else was said");
        }
        assert_eq!(rig.f.writes(), Vec::<String>::new());
    }

    #[test]
    fn garbage_gets_an_error_and_costs_nobody_else_anything() {
        let rig = Rig::new();
        let mut good = Friend::new(&rig.socket);
        good.ask(&Request::Watch).expect("ok");

        let mut bad = Friend::new(&rig.socket);
        bad.stream.write_all(b"\xFF\xFE GET / HTTP/1.1\r\n\r\n").expect("write");
        assert!(matches!(bad.hear(), Report::Done(Err(_))));
        assert!(matches!(Report::read(&mut bad.reader), Ok(None) | Err(_)), "nothing more to say to it");

        let mut unsafe_wish = Friend::new(&rig.socket);
        omen_core::wire::write_frame(&mut unsafe_wish.stream, "apply", "eco.fan.manual = 0 0").expect("write");
        let Report::Done(Err(e)) = unsafe_wish.hear() else { panic!("accepted") };
        assert!(e.contains("eco.fan.manual"), "{e}");
        assert_eq!(unsafe_wish.ask(&Request::Profile(Profile::Eco)), Ok(()), "the connection survives");
        good.hear_status(|s| s.profile == Some(Profile::Eco));
    }

    #[test]
    fn a_client_that_never_reads_is_dropped_and_the_service_goes_on() {
        let rig = Rig::new();
        let mut deaf = UnixStream::connect(&rig.socket).expect("connect");
        deaf.set_write_timeout(Some(Duration::from_millis(500))).expect("timeout");
        // Answers pile up until its buffer is full.
        for _ in 0..20_000 {
            if Request::Watch.write(&mut deaf).is_err() {
                break;
            }
        }
        assert_eq!(Friend::new(&rig.socket).ask(&Request::Profile(Profile::Eco)), Ok(()));
    }

    #[test]
    fn a_crowd_is_kept_out_and_lets_the_next_in_when_it_goes() {
        let rig = Rig::new();
        let mut crowd: Vec<Friend> = (0..MAX_CLIENTS).map(|_| Friend::new(&rig.socket)).collect();
        for friend in &mut crowd {
            friend.ask(&Request::Watch).expect("ok");
        }
        let mut late = Friend::new(&rig.socket);
        assert!(!matches!(Report::read(&mut late.reader), Ok(Some(_))), "let in");
        drop(crowd);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let stream = UnixStream::connect(&rig.socket).expect("connect");
            let _ = Request::Watch.write(&mut &stream);
            if matches!(Report::read(&mut BufReader::new(stream)), Ok(Some(Report::Done(Ok(()))))) {
                break;
            }
            assert!(Instant::now() < deadline, "nobody gets in any more");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn who_may_not_come_in_is_told_so_and_changes_nothing() {
        let rig = Rig::new();
        rig.open.store(false, Ordering::SeqCst);
        for _ in 0..3 * MAX_CLIENTS {
            let mut stranger = Friend::new(&rig.socket);
            // The door may be shut before this is said.
            let _ = Request::Profile(Profile::Eco).write(&mut stranger.stream);
            assert_eq!(stranger.hear(), Report::Forbidden);
            assert!(!matches!(Report::read(&mut stranger.reader), Ok(Some(_))), "and nothing more");
        }
        rig.open.store(true, Ordering::SeqCst);
        let mut friend = Friend::new(&rig.socket);
        assert_eq!(friend.ask(&Request::Watch), Ok(()), "they took nobody's place");
        assert_eq!(rig.f.get("/sys/firmware/acpi/platform_profile"), "balanced");
    }

    #[test]
    fn stopping_hands_the_fans_back() {
        let mut rig = Rig::new();
        let mut settings = Settings::default();
        settings.tuning_mut(Profile::Balanced).fan_mode = FanMode::Manual;
        Friend::new(&rig.socket).ask(&Request::Apply(settings)).expect("ok");
        rig.f.clear_writes();
        rig.stop();
        assert_eq!(rig.f.writes(), ["fan_control=firmware balanced"]);
    }
}
