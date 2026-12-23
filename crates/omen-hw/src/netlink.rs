//! Asks the kernel over a netlink socket, as `ip`, `iw` and `ss` do: a request goes in, and
//! messages with lists of attributes come out. Everything is in the byte order of the machine.

use std::ffi::c_int;
use std::io;
use std::os::fd::FromRawFd;
use std::os::unix::net::UnixDatagram;
use std::time::Duration;

unsafe extern "C" {
    fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int;
}

/// Who in the kernel is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Desk {
    /// Addresses and routes.
    Route = 0,
    /// Open connections.
    Sockets = 4,
    /// Everybody who came later, each under a number that has to be asked for. See [`family`].
    Generic = 16,
}

const REQUEST: u16 = 0x1;
const ACK: u16 = 0x4;
const DUMP: u16 = 0x300;

const ERROR: u16 = 2;
const DONE: u16 = 3;

/// Length, kind, flags, number of the request, and who sent it.
const HEADER: usize = 16;

/// The kernel answers at once or never.
const PATIENCE: Duration = Duration::from_millis(500);

/// A new socket of any kind. The standard library only makes a few, but can use all of them.
pub(crate) fn open<S: FromRawFd>(domain: c_int, protocol: c_int) -> io::Result<S> {
    const SOCK_DGRAM: c_int = 2;
    const SOCK_CLOEXEC: c_int = 0o2000000;
    // SAFETY: plain values in, a descriptor or an error out.
    let fd = unsafe { socket(domain, SOCK_DGRAM | SOCK_CLOEXEC, protocol) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the kernel just returned this descriptor to us, so nobody else owns it.
    Ok(unsafe { S::from_raw_fd(fd) })
}

/// What came back, one entry for each message, without its header.
pub(crate) type Answers = io::Result<Vec<Vec<u8>>>;

#[derive(Debug)]
pub(crate) struct Netlink {
    socket: UnixDatagram,
    asked: u32,
}

impl Netlink {
    pub fn open(desk: Desk) -> io::Result<Netlink> {
        const AF_NETLINK: c_int = 16;
        let socket: UnixDatagram = open(AF_NETLINK, desk as c_int)?;
        socket.set_read_timeout(Some(PATIENCE))?;
        Ok(Netlink { socket, asked: 0 })
    }

    /// Has something done, or asks about one thing.
    pub fn ask(&mut self, kind: u16, body: &[u8]) -> Answers {
        self.send(kind, REQUEST | ACK, body)
    }

    /// Asks for everything there is of a kind.
    pub fn list(&mut self, kind: u16, body: &[u8]) -> Answers {
        self.send(kind, REQUEST | DUMP, body)
    }

    fn send(&mut self, kind: u16, flags: u16, body: &[u8]) -> Answers {
        self.asked = self.asked.wrapping_add(1);
        self.socket.send(&message(kind, flags, self.asked, body))?;
        let (mut answers, mut buffer) = (Vec::new(), vec![0; 64 * 1024]);
        loop {
            let n = self.socket.recv(&mut buffer)?;
            if let Some(result) = take(&buffer[..n], self.asked, &mut answers) {
                return result.map(|()| answers);
            }
        }
    }
}

fn message(kind: u16, flags: u16, number: u32, body: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(HEADER + body.len());
    m.extend(((HEADER + body.len()) as u32).to_ne_bytes());
    m.extend(kind.to_ne_bytes());
    m.extend(flags.to_ne_bytes());
    m.extend(number.to_ne_bytes());
    m.extend([0; 4]);
    m.extend(body);
    m
}

/// Collects the answers to request `number` out of what arrived at once. Says how it ended when it
/// has: late answers to an earlier request that ran out of time are not taken for that.
fn take(mut rest: &[u8], number: u32, answers: &mut Vec<Vec<u8>>) -> Option<io::Result<()>> {
    while let (Some(length), Some(kind), Some(to)) = (u32_at(rest, 0), u16_at(rest, 4), u32_at(rest, 8)) {
        let body = rest.get(HEADER..length as usize)?;
        rest = rest.get((length as usize).next_multiple_of(4)..).unwrap_or_default();
        match kind {
            _ if to != number => {}
            // Both end with a number: nothing, or an error as the C library would have it, negative.
            ERROR | DONE => {
                let code = u32_at(body, 0).unwrap_or(0) as i32;
                return Some(if code < 0 { Err(io::Error::from_raw_os_error(-code)) } else { Ok(()) });
            }
            _ => answers.push(body.to_vec()),
        }
    }
    None
}

/// Appends an attribute to a request.
pub(crate) fn put(body: &mut Vec<u8>, kind: u16, value: &[u8]) {
    body.extend((4 + value.len() as u16).to_ne_bytes());
    body.extend(kind.to_ne_bytes());
    body.extend(value);
    body.resize(body.len().next_multiple_of(4), 0);
}

/// The attributes in an answer. What is cut short ends the list.
pub(crate) fn attributes(mut rest: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    // The two highest bits only tell how the value is packed.
    const KIND: u16 = 0x3fff;
    std::iter::from_fn(move || {
        let (length, kind) = (u16_at(rest, 0)? as usize, u16_at(rest, 2)?);
        let value = rest.get(4..length)?;
        rest = rest.get(length.next_multiple_of(4)..).unwrap_or_default();
        Some((kind & KIND, value))
    })
}

/// One attribute out of a list of them.
pub(crate) fn find(list: &[u8], kind: u16) -> Option<&[u8]> {
    attributes(list).find(|a| a.0 == kind).map(|a| a.1)
}

pub(crate) fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_ne_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

pub(crate) fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

pub(crate) fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_ne_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// The number that a part of the kernel goes by at the generic desk. It is another one after every
/// start.
pub(crate) fn family(netlink: &mut Netlink, name: &str) -> io::Result<u16> {
    const CONTROLLER: u16 = 0x10;
    const GET_FAMILY: u8 = 3;
    const ID: u16 = 1;
    const NAME: u16 = 2;
    let mut body = command(GET_FAMILY);
    put(&mut body, NAME, format!("{name}\0").as_bytes());
    let answers = netlink.ask(CONTROLLER, &body)?;
    let id = answers.first().and_then(|a| u16_at(find(a.get(4..)?, ID)?, 0));
    id.ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// How a request to the generic desk begins.
pub(crate) fn command(command: u8) -> Vec<u8> {
    const VERSION: u8 = 1;
    vec![command, VERSION, 0, 0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_end_where_the_kernel_says_so() {
        let number = 7;
        let code = |code: i32| code.to_ne_bytes();
        let mut packet = message(20, 2, 6, b"late");
        packet.extend(message(20, 2, number, b"one!"));
        packet.extend(message(20, 2, number, b"three"));
        packet.resize(packet.len().next_multiple_of(4), 0);
        let mut answers = Vec::new();
        assert!(take(&packet, number, &mut answers).is_none(), "there is more to come");
        assert_eq!(answers, [b"one!".to_vec(), b"three".to_vec()]);
        assert!(take(&message(DONE, 2, number, &code(0)), number, &mut answers).is_some_and(|r| r.is_ok()));
        assert!(take(&message(ERROR, 0, number, &code(0)), number, &mut answers).is_some_and(|r| r.is_ok()), "done as asked");
        let refused = take(&message(ERROR, 0, number, &code(-1)), number, &mut answers).expect("an end").expect_err("an error");
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        assert!(take(&message(ERROR, 0, 6, &code(-1)), number, &mut answers).is_none(), "to an earlier one");
    }

    #[test]
    fn attributes_come_out_as_they_went_in() {
        let mut body = Vec::new();
        put(&mut body, 3, &77u32.to_ne_bytes());
        put(&mut body, 0x8000 | 52, b"cafe!");
        put(&mut body, 9, &[]);
        assert_eq!(body.len(), 8 + 12 + 4);
        assert_eq!(attributes(&body).collect::<Vec<_>>(), [(3, &77u32.to_ne_bytes()[..]), (52, b"cafe!"), (9, b"")]);
        assert_eq!(find(&body, 52), Some(&b"cafe!"[..]));
        assert_eq!(find(&body, 4), None);
        for cut in 0..body.len() {
            assert!(attributes(&body[..cut]).count() <= 3, "a list that ends early is only shorter");
        }
        assert_eq!(attributes(&[2, 0, 1, 0, 0, 0]).count(), 0, "shorter than its own head");
    }

    #[test]
    fn the_kernel_answers() {
        const GET_LINK: u16 = 18;
        let mut netlink = Netlink::open(Desk::Route).expect("a socket");
        let links = netlink.list(GET_LINK, &[0; 16]).expect("a list");
        const NAME: u16 = 3;
        assert!(links.iter().any(|l| find(&l[16..], NAME) == Some(b"lo\0")), "every machine has a loopback");
        assert!(netlink.ask(0x7fff, &[0; 16]).is_err(), "no such request");
        assert_eq!(netlink.list(GET_LINK, &[0; 16]).expect("a list").len(), links.len(), "and it goes on");
    }
}
