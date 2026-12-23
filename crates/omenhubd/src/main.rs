//! omenhubd, the omenhub service. `docs/architecture.md` has the overview.

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, chown};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::thread;

use omen_core::wire::SOCKET;
use omen_hw::{Controls, Root, serve_gpu_helper};
use omenhubd::notify::Notifier;
use omenhubd::service::{Service, release};
use omenhubd::store::Store;
use omenhubd::{server, sys, watch};

const HELP: &str = "\
omenhubd - the service behind omenhub

Usage: omenhubd [OPTIONS]

Options:
      --release        give the fans back to the firmware, let the battery charge, and exit
      --socket <PATH>  where clients connect [default: /run/omenhub/omenhub.sock]
      --state <DIR>    where the settings are kept [default: /var/lib/omenhub]
      --root <DIR>     look for /sys and /proc in this directory instead, for development
  -V, --version        print the version
  -h, --help           print this text";

/// Who may use the service, by the first of these groups that exists.
const GROUPS: [&str; 2] = ["wheel", "sudo"];

struct Options {
    release: bool,
    socket: PathBuf,
    state: PathBuf,
    root: Root,
}

impl Options {
    /// `None` when the answer was already printed.
    fn parse(args: impl IntoIterator<Item = String>) -> Result<Option<Options>, String> {
        let mut options = Options {
            release: false,
            socket: SOCKET.into(),
            state: "/var/lib/omenhub".into(),
            root: Root::default(),
        };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
            match arg.as_str() {
                "--release" => options.release = true,
                "--socket" => options.socket = value()?.into(),
                "--state" => options.state = value()?.into(),
                "--root" => options.root = Root::at(value()?),
                "-V" | "--version" => {
                    println!("omenhubd {}", env!("CARGO_PKG_VERSION"));
                    return Ok(None);
                }
                "-h" | "--help" => {
                    println!("{HELP}");
                    return Ok(None);
                }
                _ => return Err(format!("\"{arg}\" is not an option of omenhubd; try --help")),
            }
        }
        Ok(Some(options))
    }
}

fn main() -> ExitCode {
    if serve_gpu_helper() {
        return ExitCode::SUCCESS;
    }
    let result = Options::parse(std::env::args().skip(1)).and_then(|options| match options {
        None => Ok(()),
        Some(options) if options.release => {
            let settings = Store::new(options.state).load().0;
            let mut controls = Controls::new(options.root);
            controls.allow_untested(settings.untested);
            release(&controls, settings.battery.limit.is_some() && is_switching_off());
            Ok(())
        }
        Some(options) => run(options),
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("omenhubd: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(options: Options) -> Result<(), String> {
    // Before any thread exists, so that all of them leave the signals alone.
    let stop = sys::stop_signals().map_err(|e| format!("signals: {e}"))?;
    let listener = listen(&options.socket).map_err(|e| format!("{}: {e}", options.socket.display()))?;
    let notifier = Notifier::from_env();
    let (events, queue) = server::queue();
    let mut service = Service::new(options.root.clone(), options.state);

    let clients = events.clone();
    let news = events.clone();
    let spawn = |name: &str, work: Box<dyn FnOnce() + Send>| {
        thread::Builder::new().name(name.into()).spawn(work).map_err(|e| format!("thread: {e}"))
    };
    spawn("accept", Box::new(move || server::accept(listener, clients)))?;
    spawn(
        "listen",
        Box::new(move || {
            if let Err(e) = watch::listen(&options.root, stop, &news) {
                // Without this nobody hears the signal to stop, so better stop now.
                eprintln!("omenhubd: cannot listen to the system: {e}");
                let _ = news.send(server::Event::Stop);
            }
        }),
    )?;

    server::run(&mut service, &queue, &events, &notifier);
    notifier.stopping();
    let _ = fs::remove_file(&options.socket);
    service.stop(is_switching_off());
    Ok(())
}

/// Opens the socket for root and the administrators.
fn listen(path: &Path) -> std::io::Result<UnixListener> {
    if UnixStream::connect(path).is_ok() {
        return Err(std::io::Error::other("another omenhubd is running"));
    }
    // Left behind by one that died.
    let _ = fs::remove_file(path);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let listener = UnixListener::bind(path)?;
    // Until here only the owner can write to it, and so connect.
    if let Some(group) = fs::read_to_string("/etc/group").ok().and_then(|groups| admin_group(&groups)) {
        chown(path, None, Some(group))?;
    }
    fs::set_permissions(path, Permissions::from_mode(0o660))?;
    Ok(listener)
}

/// The number of the administrators' group in the text of `/etc/group`.
fn admin_group(groups: &str) -> Option<u32> {
    GROUPS.iter().find_map(|wanted| {
        groups.lines().find_map(|line| {
            let mut fields = line.split(':');
            (fields.next() == Some(wanted)).then(|| fields.nth(1)?.parse().ok())?
        })
    })
}

/// Whether the machine is going down, as opposed to only this service.
fn is_switching_off() -> bool {
    let state = Command::new("systemctl").arg("is-system-running").output();
    state.is_ok_and(|o| o.stdout.starts_with(b"stopping"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_administrators_group_is_found() {
        let groups = "root:x:0:\nsudo:x:27:\nwheel:x:998:someone\n";
        assert_eq!(admin_group(groups), Some(998));
        assert_eq!(admin_group("sudo:x:27:\n"), Some(27));
        assert_eq!(admin_group("wheelers:x:5:\nroot:x:0:\n"), None);
    }

    #[test]
    fn options_are_understood_or_refused() {
        let parse = |args: &[&str]| Options::parse(args.iter().map(|a| (*a).to_owned()));
        let o = parse(&["--socket", "/tmp/s", "--release"]).expect("valid").expect("runs");
        assert_eq!((o.release, o.socket), (true, PathBuf::from("/tmp/s")));
        assert!(parse(&["--socket"]).is_err());
        assert!(parse(&["--releese"]).is_err(), "a typo must not start a second service");
    }
}
