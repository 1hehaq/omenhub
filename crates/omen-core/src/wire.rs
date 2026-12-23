//! How the service and its clients talk: frames of `kind length\n` followed by `length` bytes of
//! text over a Unix socket.
//!
//! | From | Frame | Body | Meaning |
//! |---|---|---|---|
//! | client | `watch` | – | send `settings` and `status` now and whenever they change |
//! | client | `apply` | settings document | validate, store and apply it |
//! | client | `profile` | profile id | switch performance profile |
//! | client | `mux` | mux id | switch graphics at the next start |
//! | client | `key` | `yes` or `no` | tell this connection when the OMEN key is pressed, and no older one of the same user. `no`: none of them |
//! | service | `ok` | – | the last request was done |
//! | service | `error` | message | it was not |
//! | service | `settings`, `status` | document | the current state |
//! | service | `key` | – | the OMEN key was pressed |
//! | service | `bye` | – | from now on somebody else is told about the key, or nobody |
//! | service | `forbidden` | – | this user may not use the service. The connection ends |

use std::io::{self, BufRead, Read, Write};

use crate::text::{parse_yes_no, yes_no};
use crate::{Mux, Profile, Settings, Status};

pub const SOCKET: &str = "/run/omenhub/omenhub.sock";

/// Far above any real document, low enough that a stray client cannot make the service hoard
/// memory.
pub const MAX_BODY: usize = 64 * 1024;

const MAX_HEADER: u64 = 64;

/// What a client asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Watch,
    Apply(Settings),
    Profile(Profile),
    Mux(Mux),
    /// Whether to be told about the OMEN key.
    Key(bool),
}

/// What the service says.
#[derive(Clone, Debug, PartialEq)]
pub enum Report {
    /// The last request was done, or why not.
    Done(Result<(), String>),
    Settings(Settings),
    Status(Status),
    /// The OMEN key was pressed.
    Key,
    /// There will be no more of those.
    Bye,
    /// This user may not use the service, which says nothing else.
    Forbidden,
}

impl Request {
    pub fn write(&self, w: &mut impl Write) -> io::Result<()> {
        match self {
            Request::Watch => write_frame(w, "watch", ""),
            Request::Apply(settings) => write_frame(w, "apply", &settings.to_text()),
            Request::Profile(profile) => write_frame(w, "profile", profile.id()),
            Request::Mux(mux) => write_frame(w, "mux", mux.id()),
            Request::Key(on) => write_frame(w, "key", yes_no(*on)),
        }
    }

    /// The next request, or `None` at the end. A request that arrived whole but makes no sense is
    /// an inner error, and the one after it can still be read.
    pub fn read(r: &mut impl BufRead) -> io::Result<Option<Result<Request, String>>> {
        let Some((kind, body)) = read_frame(r)? else { return Ok(None) };
        Ok(Some(match kind.as_str() {
            "watch" => Ok(Request::Watch),
            "apply" => Settings::parse(&body).map(Request::Apply),
            "profile" => body.parse().map(Request::Profile),
            "mux" => body.parse().map(Request::Mux),
            "key" => parse_yes_no(&body).map(Request::Key),
            _ => Err(format!("\"{kind}\" is not a request")),
        }))
    }
}

impl Report {
    pub fn write(&self, w: &mut impl Write) -> io::Result<()> {
        match self {
            Report::Done(Ok(())) => write_frame(w, "ok", ""),
            Report::Done(Err(e)) => write_frame(w, "error", e),
            Report::Settings(settings) => write_frame(w, "settings", &settings.to_text()),
            Report::Status(status) => write_frame(w, "status", &status.to_text()),
            Report::Key => write_frame(w, "key", ""),
            Report::Bye => write_frame(w, "bye", ""),
            Report::Forbidden => write_frame(w, "forbidden", ""),
        }
    }

    /// The next report, or `None` at the end. Kinds a newer service may add are skipped.
    pub fn read(r: &mut impl BufRead) -> io::Result<Option<Report>> {
        let bad = |e: String| io::Error::new(io::ErrorKind::InvalidData, e);
        while let Some((kind, body)) = read_frame(r)? {
            return Ok(Some(match kind.as_str() {
                "ok" => Report::Done(Ok(())),
                "error" => Report::Done(Err(body)),
                "settings" => Report::Settings(Settings::parse(&body).map_err(bad)?),
                "status" => Report::Status(Status::parse(&body).map_err(bad)?),
                "key" => Report::Key,
                "bye" => Report::Bye,
                "forbidden" => Report::Forbidden,
                _ => continue,
            }));
        }
        Ok(None)
    }
}

pub fn write_frame(w: &mut impl Write, kind: &str, body: &str) -> io::Result<()> {
    // One write, so a frame is never split between two system calls by us.
    let mut out = Vec::with_capacity(kind.len() + body.len() + 8);
    writeln!(out, "{kind} {}", body.len())?;
    out.extend_from_slice(body.as_bytes());
    w.write_all(&out)?;
    w.flush()
}

/// The next frame, or `None` when the other side has closed the connection between frames.
pub fn read_frame(r: &mut impl BufRead) -> io::Result<Option<(String, String)>> {
    let mut header = Vec::new();
    r.take(MAX_HEADER).read_until(b'\n', &mut header)?;
    if header.is_empty() {
        return Ok(None);
    }
    let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_owned());
    let header = header.strip_suffix(b"\n").ok_or_else(|| bad("the frame header is cut short or too long"))?;
    let header = std::str::from_utf8(header).map_err(|_| bad("the frame header is not text"))?;
    let (kind, length) = header.split_once(' ').ok_or_else(|| bad("the frame header has no length"))?;
    if kind.is_empty() || !kind.bytes().all(|b| b.is_ascii_lowercase()) {
        return Err(bad("the frame kind is not a lowercase word"));
    }
    let length: usize = length.parse().map_err(|_| bad("the frame length is not a number"))?;
    if length > MAX_BODY {
        return Err(bad("the frame is too large"));
    }
    let mut body = vec![0; length];
    r.read_exact(&mut body)?;
    let body = String::from_utf8(body).map_err(|_| bad("the frame body is not text"))?;
    Ok(Some((kind.to_owned(), body)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(mut bytes: &[u8]) -> io::Result<Option<(String, String)>> {
        read_frame(&mut bytes)
    }

    #[test]
    fn frames_round_trip_back_to_back() {
        let mut wire = Vec::new();
        write_frame(&mut wire, "apply", "a = 1\nb = °C\n").expect("write");
        write_frame(&mut wire, "watch", "").expect("write");
        let mut r = wire.as_slice();
        assert_eq!(read_frame(&mut r).expect("one"), Some(("apply".into(), "a = 1\nb = °C\n".into())));
        assert_eq!(read_frame(&mut r).expect("two"), Some(("watch".into(), String::new())));
        assert_eq!(read_frame(&mut r).expect("end"), None);
    }

    #[test]
    fn requests_and_reports_round_trip() {
        let mut settings = Settings::default();
        settings.battery.limit = Some(80);
        let requests = [
            Request::Watch,
            Request::Apply(settings.clone()),
            Request::Profile(Profile::Eco),
            Request::Mux(Mux::Discrete),
            Request::Key(true),
            Request::Key(false),
        ];
        let mut wire = Vec::new();
        requests.iter().for_each(|r| r.write(&mut wire).expect("write"));
        let mut r = wire.as_slice();
        for request in requests {
            assert_eq!(Request::read(&mut r).expect("read"), Some(Ok(request)));
        }
        assert_eq!(Request::read(&mut r).expect("end"), None);

        let reports = [
            Report::Done(Ok(())),
            Report::Done(Err("no".into())),
            Report::Settings(settings),
            Report::Status(Status { board: "8BCD".into(), ..Status::default() }),
            Report::Key,
            Report::Bye,
            Report::Forbidden,
        ];
        let mut wire = Vec::new();
        reports.iter().for_each(|r| r.write(&mut wire).expect("write"));
        let mut r = wire.as_slice();
        for report in reports {
            assert_eq!(Report::read(&mut r).expect("read"), Some(report));
        }
    }

    #[test]
    fn a_senseless_request_does_not_cost_the_next_one() {
        let mut wire = Vec::new();
        write_frame(&mut wire, "explode", "").expect("write");
        write_frame(&mut wire, "profile", "turbo").expect("write");
        write_frame(&mut wire, "apply", "battery.limit = 3").expect("write");
        Request::Watch.write(&mut wire).expect("write");
        let mut r = wire.as_slice();
        for _ in 0..3 {
            assert!(matches!(Request::read(&mut r), Ok(Some(Err(_)))));
        }
        assert_eq!(Request::read(&mut r).expect("read"), Some(Ok(Request::Watch)));
    }

    #[test]
    fn an_older_client_skips_what_it_does_not_know() {
        let mut wire = Vec::new();
        write_frame(&mut wire, "gossip", "hm").expect("write");
        Report::Done(Ok(())).write(&mut wire).expect("write");
        assert_eq!(Report::read(&mut wire.as_slice()).expect("read"), Some(Report::Done(Ok(()))));
    }

    #[test]
    fn oversized_frame_is_refused() {
        assert!(read(format!("apply {}\n", MAX_BODY + 1).as_bytes()).is_err());
        assert!(read(b"apply 99999999999999999999999\n").is_err());
        assert!(read(&[b'a'; 4096]).is_err(), "a header with no end must not be read for ever");
    }

    #[test]
    fn truncated_frame_is_an_error() {
        assert!(read(b"apply 10\nshort").is_err());
        assert!(read(b"apply").is_err());
    }

    #[test]
    fn nonsense_is_refused() {
        for bytes in [&b"\n"[..], b" 3\nabc", b"GET / 3\nabc", b"apply -1\n", b"apply 2\n\xFF\xFF", b"\xFF 1\na"] {
            assert!(read(bytes).is_err(), "{bytes:?} was accepted");
        }
    }
}
