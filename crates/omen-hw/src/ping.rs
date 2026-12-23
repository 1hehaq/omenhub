//! How long the router takes to answer. Asked with an echo request, as `ping` does, over the kind of
//! socket that Linux gives to everybody for it.

use std::ffi::c_int;
use std::io;
use std::net::{IpAddr, SocketAddr, SocketAddrV6, UdpSocket};
use std::time::{Duration, Instant};

use crate::netlink::open;

/// After this long the answer is as good as lost.
const PATIENCE: Duration = Duration::from_millis(900);

/// What became of a question to the router.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Delay {
    /// It was answered after so many milliseconds.
    Ms(f32),
    /// It was not.
    Lost,
}

/// Echo requests and their answers have the same few fields in both versions of the protocol.
struct Kind {
    domain: c_int,
    protocol: c_int,
    question: u8,
    answer: u8,
}

const V4: Kind = Kind { domain: 2, protocol: 1, question: 8, answer: 0 };
const V6: Kind = Kind { domain: 10, protocol: 58, question: 128, answer: 129 };

/// Waits for the answer. An error if this machine lets nobody ask. `index` is the number of the
/// adapter: addresses like `fe80::1` say nothing without it.
pub(crate) fn ask(router: IpAddr, index: u32, number: u16) -> io::Result<Delay> {
    let (kind, to) = match router {
        IpAddr::V4(_) => (V4, SocketAddr::new(router, 0)),
        IpAddr::V6(v6) => (V6, SocketAddrV6::new(v6, 0, 0, index).into()),
    };
    // Not UDP, but a socket whose messages come and go in the same way.
    let socket: UdpSocket = open(kind.domain, kind.protocol)?;
    socket.connect(to)?;
    let [high, low] = number.to_be_bytes();
    let mut question = [0; 32];
    // The kernel fills in the checksum and whom the answer is for.
    (question[0], question[6], question[7]) = (kind.question, high, low);
    let start = Instant::now();
    socket.send(&question)?;
    let mut answer = [0; 64];
    while let Some(left) = PATIENCE.checked_sub(start.elapsed()).filter(|left| !left.is_zero()) {
        socket.set_read_timeout(Some(left))?;
        match socket.recv(&mut answer) {
            Ok(n) if n >= 8 && answer[0] == kind.answer && answer[6..8] == [high, low] => {
                return Ok(Delay::Ms(start.elapsed().as_secs_f32() * 1000.0));
            }
            Ok(_) => {}
            // Out of time, or something on the way says that nobody is there.
            Err(_) => break,
        }
    }
    Ok(Delay::Lost)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not where the administrator keeps everybody from asking.
    #[test]
    fn this_machine_answers_itself() {
        for address in ["127.0.0.1", "::1"] {
            let Ok(delay) = ask(address.parse().expect("an address"), 1, 7) else { continue };
            assert!(matches!(delay, Delay::Ms(ms) if ms < 500.0), "{address}: {delay:?}");
        }
    }
}
