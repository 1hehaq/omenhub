//! How the service and its clients talk: frames of `kind length\n` followed by `length` bytes of
//! text over a Unix socket.
//!
//! | From | Frame | Body | Meaning |
//! |---|---|---|---|
//! | client | `watch` | – | send `settings` and `status` now and whenever they change |
//! | client | `apply` | settings document | validate, store and apply it |
//! | client | `profile` | profile id | switch performance profile |
//! | client | `mux` | mux id | switch graphics at the next start |
//! | client | `suspend`, `resume` | – | the machine is about to sleep, or woke up |
//! | service | `ok` | – | the last request was done |
//! | service | `error` | message | it was not |
//! | service | `settings`, `status` | document | the current state |

use std::io::{self, BufRead, Read, Write};

pub const SOCKET: &str = "/run/omenhub/omenhub.sock";

/// Far above any real document, low enough that a stray client cannot make the service hoard
/// memory.
pub const MAX_BODY: usize = 64 * 1024;

const MAX_HEADER: u64 = 64;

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
