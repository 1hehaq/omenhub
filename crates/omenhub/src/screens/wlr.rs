//! A Wayland client that knows one protocol, `wlr-output-management-unstable-v1`. The numbers of its
//! messages are their places in the protocol's definition.
//!
//! Every call is a connection of its own: ask what there is, read it, perhaps ask for a change.

use std::collections::BTreeMap;
use std::env::var_os;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use super::{Mode, Monitor, PATIENCE, full_name};

const INTERFACE: &str = "zwlr_output_manager_v1";
/// The newest version whose messages are known here.
const VERSION: u32 = 4;

/// The objects this client makes, by the numbers it gives them. The server's begin far above.
const DISPLAY: u32 = 1;
const REGISTRY: u32 = 2;
const GLOBALS_SENT: u32 = 3;
const MANAGER: u32 = 4;
const CONFIGURATION: u32 = 5;
const HEADS_FROM: u32 = 6;

/// What to do with a configuration.
const APPLY: u16 = 2;

pub fn read() -> Result<Vec<Monitor>, String> {
    Client::connect()?.monitors()
}

pub fn set(name: &str, mode: Mode) -> Result<(), String> {
    Client::connect()?.ask_for(name, mode, APPLY)
}

/// A message being written: who it is for, what it is, and what goes with it.
struct Request(Vec<u8>);

impl Request {
    fn new(object: u32, opcode: u16) -> Request {
        let mut bytes = object.to_ne_bytes().to_vec();
        bytes.extend(u32::from(opcode).to_ne_bytes());
        Request(bytes)
    }

    fn uint(mut self, value: u32) -> Request {
        self.0.extend(value.to_ne_bytes());
        self
    }

    fn text(mut self, value: &str) -> Request {
        self = self.uint(value.len() as u32 + 1);
        self.0.extend(value.as_bytes());
        self.0.push(0);
        self.0.resize(self.0.len().next_multiple_of(4), 0);
        self
    }

    /// The second word holds the size as well.
    fn bytes(mut self) -> Vec<u8> {
        let opcode = u32::from_ne_bytes([self.0[4], self.0[5], self.0[6], self.0[7]]);
        let head = (self.0.len() as u32) << 16 | opcode;
        self.0[4..8].copy_from_slice(&head.to_ne_bytes());
        self.0
    }
}

struct Event {
    object: u32,
    opcode: u32,
    body: Vec<u8>,
    at: usize,
}

impl Event {
    fn uint(&mut self) -> Result<u32, String> {
        let word = self.body.get(self.at..self.at + 4).and_then(|w| w.try_into().ok());
        self.at += 4;
        word.map(u32::from_ne_bytes).ok_or_else(|| "The compositor's message is cut short.".to_owned())
    }

    fn text(&mut self) -> Result<String, String> {
        let len = self.uint()? as usize;
        let text = self.body.get(self.at..self.at.saturating_add(len)).ok_or("The compositor's message is cut short.")?;
        let text = String::from_utf8_lossy(text.strip_suffix(&[0]).unwrap_or(text)).into_owned();
        self.at += len.next_multiple_of(4);
        Ok(text)
    }
}

#[derive(Debug, Default)]
struct Head {
    object: u32,
    name: String,
    make: String,
    model: String,
    enabled: bool,
    vrr: bool,
    scale: f32,
    current: u32,
    modes: Vec<u32>,
}

#[derive(Debug)]
struct Client {
    stream: UnixStream,
    heads: Vec<Head>,
    modes: BTreeMap<u32, Mode>,
    /// Which state of the screens this is. A change has to name it.
    serial: u32,
}

impl Client {
    fn connect() -> Result<Client, String> {
        let display = var_os("WAYLAND_DISPLAY").ok_or("There is no Wayland here.")?;
        let runtime = var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_default();
        // A full path stays one.
        let stream = UnixStream::connect(runtime.join(display)).map_err(|e| format!("The compositor does not answer ({e})."))?;
        Client::on(stream)
    }

    /// Finds the protocol and reads all it says.
    fn on(stream: UnixStream) -> Result<Client, String> {
        let _ = stream.set_read_timeout(Some(PATIENCE));
        let mut client = Client { stream, heads: Vec::new(), modes: BTreeMap::new(), serial: 0 };
        client.send(&[Request::new(DISPLAY, 1).uint(REGISTRY), Request::new(DISPLAY, 0).uint(GLOBALS_SENT)])?;
        let mut found = None;
        loop {
            let mut event = client.next()?;
            match (event.object, event.opcode) {
                (REGISTRY, 0) => {
                    let global = event.uint()?;
                    if event.text()? == INTERFACE {
                        found = Some((global, event.uint()?.min(VERSION)));
                    }
                }
                (GLOBALS_SENT, 0) => break,
                _ => {}
            }
        }
        let (global, version) = found.ok_or("This compositor does not let other programs set its screens.")?;
        client.send(&[Request::new(REGISTRY, 0).uint(global).text(INTERFACE).uint(version).uint(MANAGER)])?;
        loop {
            let event = client.next()?;
            if client.hear(event)? {
                return Ok(client);
            }
        }
    }

    fn send(&mut self, requests: &[Request]) -> Result<(), String> {
        let bytes: Vec<u8> = requests.iter().flat_map(|r| Request(r.0.clone()).bytes()).collect();
        self.stream.write_all(&bytes).map_err(|e| format!("The compositor does not listen ({e})."))
    }

    fn next(&mut self) -> Result<Event, String> {
        let mut read = |bytes: &mut [u8]| {
            self.stream.read_exact(bytes).map_err(|e| match e.kind() {
                ErrorKind::WouldBlock | ErrorKind::TimedOut => "The compositor does not answer.".to_owned(),
                _ => format!("The compositor hung up ({e})."),
            })
        };
        let mut head = [0; 8];
        read(&mut head)?;
        let [a, b, c, d, e, f, g, h] = head;
        let (object, word) = (u32::from_ne_bytes([a, b, c, d]), u32::from_ne_bytes([e, f, g, h]));
        let mut body = vec![0; (word >> 16).saturating_sub(8) as usize];
        read(&mut body)?;
        let mut event = Event { object, opcode: word & 0xffff, body, at: 0 };
        if (object, event.opcode) == (DISPLAY, 0) {
            let (_about, _code) = (event.uint()?, event.uint()?);
            return Err(format!("The compositor refused: {}.", event.text()?));
        }
        Ok(event)
    }

    /// Takes in what is said about the screens. True once it has all been said.
    fn hear(&mut self, mut event: Event) -> Result<bool, String> {
        match (event.object, event.opcode) {
            (MANAGER, 0) => self.heads.push(Head { object: event.uint()?, scale: 1.0, ..Head::default() }),
            (MANAGER, 1) => {
                self.serial = event.uint()?;
                return Ok(true);
            }
            (MANAGER, 2) => return Err("The compositor has given up its screens.".to_owned()),
            (object, opcode) => {
                if let Some(head) = self.heads.iter_mut().find(|h| h.object == object) {
                    match opcode {
                        0 => head.name = event.text()?,
                        3 => {
                            let mode = event.uint()?;
                            head.modes.push(mode);
                            self.modes.insert(mode, Mode::default());
                        }
                        4 => head.enabled = event.uint()? != 0,
                        5 => head.current = event.uint()?,
                        // A number with 8 bits behind the point.
                        8 => head.scale = event.uint()?.cast_signed() as f32 / 256.0,
                        10 => head.make = event.text()?,
                        11 => head.model = event.text()?,
                        13 => head.vrr = event.uint()? != 0,
                        _ => {}
                    }
                } else if let Some(mode) = self.modes.get_mut(&object) {
                    match opcode {
                        0 => (mode.width, mode.height) = (event.uint()?, event.uint()?),
                        1 => mode.rate = event.uint()? as f32 / 1000.0,
                        _ => {}
                    }
                }
            }
        }
        Ok(false)
    }

    fn monitors(&self) -> Result<Vec<Monitor>, String> {
        let mode = |object: &u32| self.modes.get(object).copied();
        let on = self.heads.iter().filter(|h| h.enabled);
        Ok(on
            .map(|h| Monitor {
                name: h.name.clone(),
                model: full_name(&h.make, &h.model),
                mode: mode(&h.current).unwrap_or_default(),
                scale: h.scale,
                vrr: h.vrr,
                modes: h.modes.iter().filter_map(mode).collect(),
            })
            .collect())
    }

    /// Asks for another mode. All screens have to be named. What is not said about them stays as
    /// it is.
    fn ask_for(&mut self, name: &str, mode: Mode, what: u16) -> Result<(), String> {
        let mut requests = vec![Request::new(MANAGER, 0).uint(CONFIGURATION).uint(self.serial)];
        let mut found = false;
        for (head, object) in self.heads.iter().zip(HEADS_FROM..) {
            if !head.enabled {
                requests.push(Request::new(CONFIGURATION, 1).uint(head.object));
                continue;
            }
            requests.push(Request::new(CONFIGURATION, 0).uint(object).uint(head.object));
            if head.name == name
                && let Some(wanted) = head.modes.iter().find(|m| self.modes.get(m) == Some(&mode))
            {
                requests.push(Request::new(object, 0).uint(*wanted));
                found = true;
            }
        }
        if !found {
            return Err(format!("{name} has changed in the meantime."));
        }
        requests.push(Request::new(CONFIGURATION, what));
        self.send(&requests)?;
        loop {
            let event = self.next()?;
            match (event.object, event.opcode) {
                (CONFIGURATION, 0) => return Ok(()),
                (CONFIGURATION, 1) => return Err(format!("The compositor does not run {name} at {:.0} Hz.", mode.rate)),
                (CONFIGURATION, 2) => return Err("The screens changed at the same moment. Please try again.".to_owned()),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::read as read_screens;
    use super::*;

    /// Asks whether it would work, and changes nothing.
    const TRY: u16 = 3;

    const HEAD: u32 = 0xff00_0000;
    const OTHER: u32 = HEAD + 1;
    const FAST: u32 = HEAD + 2;
    const SLOW: u32 = HEAD + 3;

    /// What a compositor with two screens says, one of them switched off.
    fn state() -> Vec<Request> {
        let event = Request::new;
        vec![
            event(MANAGER, 0).uint(HEAD),
            event(HEAD, 0).text("eDP-1"),
            event(HEAD, 1).text("LG Display 0x076D (eDP-1)"),
            event(HEAD, 2).uint(360).uint(200),
            event(HEAD, 3).uint(FAST),
            event(FAST, 0).uint(1920).uint(1080),
            event(FAST, 1).uint(165_004),
            event(FAST, 2),
            event(HEAD, 3).uint(SLOW),
            event(SLOW, 0).uint(1920).uint(1080),
            event(SLOW, 1).uint(60_000),
            event(HEAD, 4).uint(1),
            event(HEAD, 5).uint(FAST),
            event(HEAD, 8).uint(320),
            event(HEAD, 10).text("LG Display"),
            event(HEAD, 11).text("0x076D"),
            event(HEAD, 13).uint(1),
            event(MANAGER, 0).uint(OTHER),
            event(OTHER, 0).text("DP-1"),
            event(OTHER, 4).uint(0),
            event(MANAGER, 1).uint(77),
        ]
    }

    /// Reads requests until `last` words of them came.
    fn read(stream: &mut UnixStream, words: usize) -> Vec<u32> {
        let mut bytes = vec![0; words * 4];
        stream.read_exact(&mut bytes).expect("requests");
        bytes.as_chunks().0.iter().map(|word| u32::from_ne_bytes(*word)).collect()
    }

    fn say(stream: &mut UnixStream, events: Vec<Request>) {
        let bytes: Vec<u8> = events.into_iter().flat_map(Request::bytes).collect();
        // In pieces, as a socket may deliver them.
        for piece in bytes.chunks(37) {
            stream.write_all(piece).expect("events");
        }
    }

    /// A compositor that knows the protocol, up to where all screens are described.
    fn compositor(mut stream: UnixStream) -> UnixStream {
        assert_eq!(read(&mut stream, 6), [DISPLAY, 12 << 16 | 1, REGISTRY, DISPLAY, 12 << 16, GLOBALS_SENT]);
        let global = |name: u32, interface: &str, version| Request::new(REGISTRY, 0).uint(name).text(interface).uint(version);
        say(&mut stream, vec![global(1, "wl_compositor", 6), global(9, INTERFACE, 7), Request::new(GLOBALS_SENT, 0).uint(1)]);
        let bind = read(&mut stream, 2 + 1 + 1 + 6 + 2);
        assert_eq!((bind[0], bind[2], bind[3]), (REGISTRY, 9, INTERFACE.len() as u32 + 1));
        assert_eq!(bind[10..], [VERSION, MANAGER], "not a version it does not know");
        say(&mut stream, state());
        stream
    }

    fn client(compositor: impl FnOnce(UnixStream) + Send + 'static) -> Result<Client, String> {
        let (ours, theirs) = UnixStream::pair().expect("a pair");
        thread::spawn(move || compositor(theirs));
        Client::on(ours)
    }

    #[test]
    fn reads_the_screens_that_are_on() {
        let found = client(|s| drop(compositor(s))).expect("connected").monitors().expect("read");
        let mode = |rate| Mode { width: 1920, height: 1080, rate };
        let panel = Monitor {
            name: "eDP-1".into(),
            model: "LG Display 0x076D".into(),
            mode: mode(165.004),
            scale: 1.25,
            vrr: true,
            modes: vec![mode(165.004), mode(60.0)],
        };
        assert_eq!(found, [panel]);
    }

    #[test]
    fn a_change_names_every_screen_and_waits_for_the_answer() {
        let answers = [(0, None), (1, Some("does not run")), (2, Some("try again"))];
        for (answer, says) in answers {
            let mut client = client(move |s| {
                let mut s = compositor(s);
                let asked = read(&mut s, 4 + 4 + 3 + 3 + 2);
                assert_eq!(asked[..4], [MANAGER, 16 << 16, CONFIGURATION, 77]);
                assert_eq!(asked[4..8], [CONFIGURATION, 16 << 16, HEADS_FROM, HEAD]);
                assert_eq!(asked[8..11], [HEADS_FROM, 12 << 16, SLOW]);
                assert_eq!(asked[11..14], [CONFIGURATION, 12 << 16 | 1, OTHER], "what is off stays off");
                assert_eq!(asked[14..], [CONFIGURATION, 8 << 16 | 2]);
                say(&mut s, vec![Request::new(HEAD, 5).uint(SLOW), Request::new(CONFIGURATION, answer)]);
            })
            .expect("connected");
            let result = client.ask_for("eDP-1", Mode { width: 1920, height: 1080, rate: 60.0 }, APPLY);
            assert_eq!(result.as_ref().err().map(|e| e.contains(says.unwrap_or("nothing"))), says.map(|_| true), "{result:?}");
        }
    }

    #[test]
    #[ignore = "asks the compositor that runs this"]
    fn this_compositor_would_run_every_mode() {
        for monitor in read_screens().expect("screens") {
            for mode in &monitor.modes {
                let answer = Client::connect().expect("still there").ask_for(&monitor.name, *mode, TRY);
                println!("{} {mode:?}: {answer:?}", monitor.name);
                assert!(answer.is_ok());
            }
        }
    }

    #[test]
    fn a_compositor_without_the_protocol_is_asked_once() {
        let result = client(|mut s| {
            read(&mut s, 6);
            say(&mut s, vec![Request::new(REGISTRY, 0).uint(1).text("wl_compositor").uint(6), Request::new(GLOBALS_SENT, 0).uint(1)]);
        });
        assert!(result.is_err_and(|e| e.contains("does not let")));
    }

    #[test]
    fn a_refusal_and_a_silence_are_errors() {
        let refused = client(|mut s| {
            read(&mut s, 6);
            say(&mut s, vec![Request::new(DISPLAY, 0).uint(2).uint(1).text("invalid object")]);
        });
        assert!(refused.is_err_and(|e| e.contains("invalid object")));
        assert!(client(drop).is_err());
        let silent = client(|s| {
            thread::sleep(PATIENCE * 2);
            drop(s);
        });
        assert!(silent.is_err_and(|e| e.contains("does not answer")));
    }
}
