//! The few system calls the standard library does not offer, declared by hand. Constants are
//! those of Linux on x86-64, the only place this service runs.

use std::ffi::{CString, c_int, c_short, c_uint, c_ulong, c_void};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: c_short,
    revents: c_short,
}

#[repr(C)]
struct SockaddrNl {
    family: u16,
    pad: u16,
    pid: u32,
    groups: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Timespec {
    seconds: i64,
    nanoseconds: i64,
}

/// glibc's `sigset_t`: 1024 bits, signal `n` at bit `n - 1`.
#[repr(C)]
struct SigSet([u64; 16]);

#[repr(C)]
struct Ucred {
    pid: c_int,
    uid: c_uint,
    gid: c_uint,
}

unsafe extern "C" {
    fn getsockopt(fd: c_int, level: c_int, name: c_int, value: *mut c_void, length: *mut c_uint) -> c_int;
    fn poll(fds: *mut PollFd, count: c_ulong, timeout: c_int) -> c_int;
    fn pthread_sigmask(how: c_int, set: *const SigSet, old: *mut SigSet) -> c_int;
    fn signalfd(fd: c_int, mask: *const SigSet, flags: c_int) -> c_int;
    fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int;
    fn bind(fd: c_int, address: *const SockaddrNl, length: c_uint) -> c_int;
    fn inotify_init1(flags: c_int) -> c_int;
    fn clock_gettime(clock: c_int, time: *mut Timespec) -> c_int;
    fn timerfd_create(clock: c_int, flags: c_int) -> c_int;
    fn timerfd_settime(fd: c_int, flags: c_int, new: *const [Timespec; 2], old: *mut [Timespec; 2]) -> c_int;
    fn inotify_add_watch(fd: c_int, path: *const std::ffi::c_char, mask: u32) -> c_int;
}

const POLLIN: c_short = 0x001;
const POLLPRI: c_short = 0x002;
const CLOEXEC: c_int = 0o2000000;

/// Wraps a new descriptor, or the error the call left behind.
fn owned(fd: c_int) -> io::Result<File> {
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the kernel just returned this descriptor to us, so nobody else owns it.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// A descriptor that becomes readable when the process is asked to stop. From here on SIGINT and
/// SIGTERM do nothing else, in this thread and every one it starts.
pub fn stop_signals() -> io::Result<File> {
    const SIG_BLOCK: c_int = 0;
    const SIGINT: u32 = 2;
    const SIGTERM: u32 = 15;
    let mut set = SigSet([0; 16]);
    set.0[0] = 1 << (SIGINT - 1) | 1 << (SIGTERM - 1);
    // SAFETY: `set` is a valid signal set for both calls, and the old mask is not wanted.
    unsafe {
        if pthread_sigmask(SIG_BLOCK, &set, std::ptr::null_mut()) != 0 {
            return Err(io::Error::other("cannot block signals"));
        }
        owned(signalfd(-1, &set, CLOEXEC))
    }
}

/// The kernel's announcements about devices, among them chargers and batteries.
pub fn device_events() -> io::Result<File> {
    const AF_NETLINK: c_int = 16;
    const SOCK_DGRAM: c_int = 2;
    const NETLINK_KOBJECT_UEVENT: c_int = 15;
    // SAFETY: plain values in, a descriptor or an error out.
    let file = owned(unsafe { socket(AF_NETLINK, SOCK_DGRAM | CLOEXEC, NETLINK_KOBJECT_UEVENT) })?;
    let address = SockaddrNl { family: AF_NETLINK as u16, pad: 0, pid: 0, groups: 1 };
    // SAFETY: the address is a sockaddr_nl of exactly the length given.
    let bound = unsafe { bind(file.as_raw_fd(), &address, size_of::<SockaddrNl>() as c_uint) };
    if bound == 0 { Ok(file) } else { Err(io::Error::last_os_error()) }
}

/// Becomes readable when any program writes to the file.
pub fn writes_to(path: &Path) -> io::Result<File> {
    const IN_MODIFY: u32 = 0x2;
    // SAFETY: plain value in, a descriptor or an error out.
    let file = owned(unsafe { inotify_init1(CLOEXEC) })?;
    let path = CString::new(path.as_os_str().as_encoded_bytes())?;
    // SAFETY: the path is a C string that lives until the call returns.
    let watch = unsafe { inotify_add_watch(file.as_raw_fd(), path.as_ptr(), IN_MODIFY) };
    if watch >= 0 { Ok(file) } else { Err(io::Error::last_os_error()) }
}

/// Who is at the other end of a connection: the user of the program that opened it, and the groups
/// it ran with.
#[derive(Debug)]
pub struct Peer {
    pub user: u32,
    pub groups: Vec<u32>,
}

pub fn peer_of(stream: &UnixStream) -> io::Result<Peer> {
    const SOL_SOCKET: c_int = 1;
    const SO_PEERCRED: c_int = 17;
    const SO_PEERGROUPS: c_int = 59;
    const ERANGE: i32 = 34;
    let ask = |name, value: *mut c_void, length: &mut c_uint| {
        // SAFETY: both callers below pass as many bytes of their own as `length` says.
        let got = unsafe { getsockopt(stream.as_raw_fd(), SOL_SOCKET, name, value, length) };
        if got == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    };

    let mut peer = Ucred { pid: 0, uid: 0, gid: 0 };
    ask(SO_PEERCRED, (&raw mut peer).cast(), &mut (size_of::<Ucred>() as c_uint))?;
    // Enough for nearly everybody. If not, the kernel says how much it takes.
    let mut others = vec![0u32; 32];
    loop {
        let mut length = size_of_val(others.as_slice()) as c_uint;
        let got = ask(SO_PEERGROUPS, others.as_mut_ptr().cast(), &mut length);
        let count = length as usize / size_of::<u32>();
        match got {
            Err(e) if e.raw_os_error() == Some(ERANGE) && count > others.len() => others.resize(count, 0),
            Err(e) => return Err(e),
            Ok(()) => {
                others.truncate(count);
                others.push(peer.gid);
                return Ok(Peer { user: peer.uid, groups: others });
            }
        }
    }
}

/// How long the machine has slept since it was started.
pub fn slept() -> Duration {
    const CLOCK_MONOTONIC: c_int = 1;
    const CLOCK_BOOTTIME: c_int = 7;
    let read = |clock| {
        let mut time = Timespec { seconds: 0, nanoseconds: 0 };
        // SAFETY: `time` is a valid timespec. Both clocks exist on every kernel this runs on.
        unsafe { clock_gettime(clock, &mut time) };
        Duration::new(time.seconds as u64, time.nanoseconds as u32)
    };
    // Only the second one goes on while the machine sleeps.
    let awake = read(CLOCK_MONOTONIC);
    read(CLOCK_BOOTTIME).saturating_sub(awake)
}

/// Becomes readable when the clock is set, which the kernel also does after a sleep.
pub fn clock_changes() -> io::Result<File> {
    const CLOCK_REALTIME: c_int = 0;
    const ABSTIME_CANCEL_ON_SET: c_int = 1 | 2;
    // SAFETY: plain values in, a descriptor or an error out.
    let file = owned(unsafe { timerfd_create(CLOCK_REALTIME, CLOEXEC) })?;
    let never = [Timespec { seconds: 0, nanoseconds: 0 }, Timespec { seconds: i64::MAX / 1_000_000_000, nanoseconds: 0 }];
    // SAFETY: two timespecs are an itimerspec: interval, then value. The old one is not wanted.
    let set = unsafe { timerfd_settime(file.as_raw_fd(), ABSTIME_CANCEL_ON_SET, &never, std::ptr::null_mut()) };
    if set == 0 { Ok(file) } else { Err(io::Error::last_os_error()) }
}

/// Something to wait for.
#[derive(Debug)]
pub enum Source {
    /// A descriptor that has something to read.
    Readable(File),
    /// A sysfs attribute that announces its changes.
    Attribute(File),
}

impl Source {
    pub fn attribute(path: &Path) -> io::Result<Source> {
        let source = Source::Attribute(File::open(path)?);
        // Until it has been read once, it counts as changed.
        source.take(&mut [0; 64])?;
        Ok(source)
    }

    fn poll_fd(&self) -> PollFd {
        match self {
            Source::Readable(f) => PollFd { fd: f.as_raw_fd(), events: POLLIN, revents: 0 },
            Source::Attribute(f) => PollFd { fd: f.as_raw_fd(), events: POLLPRI, revents: 0 },
        }
    }

    /// Takes what there is, so the next wait is for something new.
    fn take(&self, buffer: &mut [u8]) -> io::Result<usize> {
        const ECANCELED: i32 = 125;
        match self {
            Source::Readable(f) => match (&mut &*f).read(buffer) {
                // How a timer says that the clock was set.
                Err(e) if e.raw_os_error() == Some(ECANCELED) => Ok(0),
                result => result,
            },
            Source::Attribute(f) => std::os::unix::fs::FileExt::read_at(f, buffer, 0),
        }
    }
}

/// What a source said, or why it says nothing any more.
type News<'b> = io::Result<&'b [u8]>;

/// Waits until one of the sources has news, takes it, and returns which one and what it said.
pub fn wait<'b>(sources: &[Source], buffer: &'b mut [u8]) -> io::Result<(usize, News<'b>)> {
    loop {
        let mut fds: Vec<PollFd> = sources.iter().map(Source::poll_fd).collect();
        // SAFETY: `fds` is an array of that many pollfd structures.
        if unsafe { poll(fds.as_mut_ptr(), fds.len() as c_ulong, -1) } < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if let Some(i) = fds.iter().position(|fd| fd.revents != 0) {
            let taken = sources[i].take(buffer);
            return Ok((i, taken.map(|n| &buffer[..n])));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc;
    use std::thread;

    use super::*;

    #[test]
    fn a_write_by_someone_else_is_noticed() {
        let path = std::env::temp_dir().join(format!("omenhub-inotify-{}", std::process::id()));
        fs::write(&path, "1").expect("create");
        let source = Source::Readable(writes_to(&path).expect("inotify"));
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut buffer = [0; 256];
            tx.send(wait(&[source], &mut buffer).map(|(i, _)| i)).expect("send");
        });
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err(), "nothing has happened yet");
        fs::OpenOptions::new().write(true).open(&path).and_then(|mut f| io::Write::write_all(&mut f, b"2")).expect("write");
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).expect("noticed").expect("wait"), 0);
        fs::remove_file(&path).expect("remove");
    }

    #[test]
    fn the_other_end_is_known_with_all_its_groups() {
        let (here, _there) = UnixStream::pair().expect("pair");
        let peer = peer_of(&here).expect("known");
        // What the kernel says about this very process, in its own words.
        let status = fs::read_to_string("/proc/self/status").expect("status");
        let ids = |name: &str| -> Vec<u32> {
            let line = status.lines().find_map(|l| l.strip_prefix(name)).expect(name);
            line.split_whitespace().map(|id| id.parse().expect("a number")).collect()
        };
        // Real, effective, saved, and for files.
        assert_eq!(peer.user, ids("Uid:")[1]);
        let mut expected = ids("Groups:");
        expected.push(ids("Gid:")[1]);
        assert_eq!(peer.groups, expected);
    }

    #[test]
    fn device_events_can_be_listened_to() {
        device_events().expect("netlink socket");
    }

    #[test]
    fn nothing_is_heard_from_a_clock_that_just_runs_or_an_attribute_that_stays() {
        let mut sources = vec![Source::Readable(clock_changes().expect("timer"))];
        // Any machine has this one; it changes only when a profile is chosen.
        sources.extend(Source::attribute(Path::new("/sys/firmware/acpi/platform_profile")));
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || tx.send(wait(&sources, &mut [0; 256]).map(|(i, _)| i)));
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn time_asleep_does_not_pass_while_awake() {
        let before = slept();
        thread::sleep(Duration::from_millis(20));
        assert!(slept().saturating_sub(before) < Duration::from_millis(5));
    }
}
