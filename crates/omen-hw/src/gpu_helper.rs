//! NVIDIA's management library in a process of its own.
//!
//! The library takes 25 MB, is known to hang when the driver is in trouble, and has no business
//! inside a root process that looks after the fans. So the program starts itself again with one
//! argument, as nobody, and reads one line a second from it. The process exists only while
//! something else keeps the GPU awake, and ending it lets go of the GPU for certain.

use std::fmt;
use std::io::{ErrorKind, Read, Write, stdout};
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::str::FromStr;
use std::thread;
use std::time::Duration;

use omen_core::GpuSample;

use crate::gpu::{Answer, Reader};
use crate::nvml::Session;

const ARGUMENT: &str = "--read-nvidia-gpu";
const NOBODY: u32 = 65534;

/// Runs the helper if this process was started as one, and returns whether it was. Every program
/// that uses [`GpuWatch`](crate::GpuWatch) calls this first.
pub fn serve_gpu_helper() -> bool {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(ARGUMENT) {
        return false;
    }
    if let Some(session) = args.next().and_then(|address| Session::open(&address)) {
        while let Some(sample) = session.sample() {
            // Nobody listening any more is the normal end.
            if stdout().write_all(line(&sample).as_bytes()).is_err() {
                break;
            }
            thread::sleep(Duration::from_secs(1));
        }
    }
    true
}

/// The parent's side.
pub(crate) struct Helper {
    /// `None` only while being dropped.
    child: Option<Child>,
    pipe: UnixStream,
    /// The beginning of a line that has not fully arrived.
    rest: String,
}

impl fmt::Debug for Helper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Helper({:?})", self.child.as_ref().map(Child::id))
    }
}

impl Helper {
    pub fn start(address: &str) -> Option<Helper> {
        // This link works even after an update has replaced the file.
        let mut command = Command::new("/proc/self/exe");
        command.args([ARGUMENT, address]).current_dir("/").env_clear();
        if std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0) {
            command.uid(NOBODY).gid(NOBODY);
        }
        Helper::with(command)
    }

    fn with(mut command: Command) -> Option<Helper> {
        let (pipe, theirs) = UnixStream::pair().ok()?;
        pipe.set_nonblocking(true).ok()?;
        let child =
            command.stdin(Stdio::null()).stdout(OwnedFd::from(theirs)).stderr(Stdio::null()).spawn().ok()?;
        Some(Helper { child: Some(child), pipe, rest: String::new() })
    }
}

impl Reader for Helper {
    fn latest(&mut self) -> Answer {
        let mut buffer = [0; 1024];
        let ended = loop {
            match self.pipe.read(&mut buffer) {
                Ok(0) => break true,
                Ok(n) => self.rest.push_str(&String::from_utf8_lossy(&buffer[..n])),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => break e.kind() != ErrorKind::WouldBlock,
            }
        };
        let Some((lines, rest)) = self.rest.rsplit_once('\n') else {
            return if ended { Answer::Gone } else { Answer::NothingNew };
        };
        let sample = lines.lines().last().and_then(parse);
        self.rest = rest.to_owned();
        sample.map_or(Answer::Gone, Answer::New)
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            // One that hangs in the driver dies when the driver lets it. Nobody waits for that
            // but a thread of its own.
            let _ = thread::Builder::new().name("reaper".into()).stack_size(64 * 1024).spawn(move || child.wait());
        }
    }
}

/// `temp load watts limit clock used total`, with `-` for what this GPU does not tell.
fn line(s: &GpuSample) -> String {
    fn word(value: Option<impl ToString>) -> String {
        value.map_or_else(|| "-".to_owned(), |v| v.to_string())
    }
    let words = [
        word(s.temp),
        word(s.load),
        word(s.watts),
        word(s.watt_limit),
        word(s.clock_mhz),
        word(s.memory_used_mb),
        word(s.memory_total_mb),
    ];
    words.join(" ") + "\n"
}

fn parse(line: &str) -> Option<GpuSample> {
    fn value<T: FromStr>(word: Option<&str>) -> Option<Option<T>> {
        match word? {
            "-" => Some(None),
            word => word.parse().ok().map(Some),
        }
    }
    let mut words = line.split(' ');
    let sample = GpuSample {
        temp: value(words.next())?,
        load: value(words.next())?,
        watts: value(words.next())?,
        watt_limit: value(words.next())?,
        clock_mhz: value(words.next())?,
        memory_used_mb: value(words.next())?,
        memory_total_mb: value(words.next())?,
    };
    words.next().is_none().then_some(sample)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    const FULL: GpuSample = GpuSample {
        temp: Some(61),
        load: Some(97),
        watts: Some(78.25),
        watt_limit: Some(110.0),
        clock_mhz: Some(2370),
        memory_used_mb: Some(1024),
        memory_total_mb: Some(6141),
    };

    fn shell(script: &str) -> Helper {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        Helper::with(command).expect("started")
    }

    /// The first answer that says something, within a few seconds.
    fn wait_for_news(helper: &mut Helper) -> Answer {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            match helper.latest() {
                Answer::NothingNew => thread::sleep(Duration::from_millis(5)),
                news => return news,
            }
        }
        Answer::NothingNew
    }

    #[test]
    fn samples_survive_the_pipe() {
        for sample in [FULL, GpuSample::default(), GpuSample { load: None, ..FULL }] {
            assert_eq!(parse(line(&sample).trim_end()), Some(sample));
        }
        for bad in ["", "61", "61 97 78 110 2370 1024", "61 97 78 110 2370 1024 6141 9", "x 97 78 110 2370 1024 6141"] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_newest_whole_line_counts() {
        let mut helper = shell("printf '50 1 2 3 4 5 6\\n51 1 2 3 4 5 6\\n52 1 2'; sleep 5");
        let Answer::New(sample) = wait_for_news(&mut helper) else { panic!("no news") };
        assert_eq!(sample.temp, Some(51));
        assert_eq!(helper.latest(), Answer::NothingNew);
    }

    #[test]
    fn a_helper_that_ends_or_talks_nonsense_is_gone() {
        assert_eq!(wait_for_news(&mut shell("exit 1")), Answer::Gone);
        assert_eq!(wait_for_news(&mut shell("echo no such library; sleep 5")), Answer::Gone);
    }

    #[test]
    fn letting_go_ends_the_process_at_once() {
        let helper = shell("trap '' TERM HUP; sleep 30");
        let pid = helper.child.as_ref().expect("child").id();
        let start = Instant::now();
        drop(helper);
        assert!(start.elapsed() < Duration::from_millis(100), "waited for it");
        while std::path::Path::new(&format!("/proc/{pid}")).exists() {
            assert!(start.elapsed() < Duration::from_secs(5), "still there");
            thread::sleep(Duration::from_millis(5));
        }
    }
}
