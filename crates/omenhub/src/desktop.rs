//! What omenhub has to do with the desktop and the system around it. It puts one thing into the
//! user's session, and only when asked: a small helper that waits for the OMEN key. Desktops start
//! what lies in the autostart folder, so this works in all of them.

use std::env::var_os;
use std::fs;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

/// The helper and what it starts.
const HELPER: [&str; 3] = ["omenctl", "key", crate::ID];

const ENTRY: &str = "omenhub-key.desktop";

pub const SERVICE: &str = "omenhubd.service";

/// Whether the service is on this laptop at all.
pub fn installed(root: &Path) -> bool {
    ["usr/lib/systemd/system", "etc/systemd/system"].iter().any(|dir| root.join(dir).join(SERVICE).exists())
}

/// Whether the service starts with the laptop, or `None` if there is none.
pub fn at_boot(root: &Path) -> Option<bool> {
    let wanted = root.join("etc/systemd/system/multi-user.target.wants").join(SERVICE);
    installed(root).then(|| wanted.is_symlink())
}

/// Whether the OMEN key opens omenhub from the next login on.
pub fn has_key() -> bool {
    autostart().is_some_and(|dir| dir.join(ENTRY).exists())
}

/// Makes the OMEN key open omenhub, now and after every login, or no longer after the next one. The
/// helper that runs ends when the service tells it to.
pub fn set_key(on: bool) -> Result<(), String> {
    let dir = autostart().ok_or("There is no home directory.")?;
    enter(&dir, on).map_err(|e| format!("{} could not be changed ({e}).", dir.join(ENTRY).display()))?;
    if !on {
        return Ok(());
    }
    let [program, args @ ..] = HELPER;
    let mut helper = Command::new(program);
    helper.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // It outlives the window, and what is typed into the window's terminal is not for it.
    let mut helper = helper.process_group(0).spawn().map_err(|e| format!("{program}: {e}"))?;
    thread::spawn(move || helper.wait());
    Ok(())
}

/// Runs a program to its end. Its own words are the error.
pub fn command(program: &str, args: &[&str]) -> Result<(), String> {
    let out = Command::new(program).args(args).output().map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&out.stderr);
    Err(why.lines().next().map_or_else(|| format!("{program} failed."), str::to_owned))
}

fn autostart() -> Option<PathBuf> {
    let dir = |name| var_os(name).map(PathBuf::from).filter(|dir| dir.is_absolute());
    Some(dir("XDG_CONFIG_HOME").or_else(|| Some(dir("HOME")?.join(".config")))?.join("autostart"))
}

fn enter(dir: &Path, on: bool) -> io::Result<()> {
    let path = dir.join(ENTRY);
    if !on {
        return fs::remove_file(path).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) });
    }
    fs::create_dir_all(dir)?;
    let words = [
        "[Desktop Entry]",
        "Type=Application",
        "Name=omenhub key",
        "Comment=Opens omenhub when the OMEN key is pressed",
        &format!("Exec={}", HELPER.join(" ")),
        "Icon=omenhub",
        "NoDisplay=true",
        "",
    ];
    fs::write(path, words.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("omenhub-home-{}-{name}", std::process::id()));
            fs::create_dir_all(&dir).expect("create");
            Dir(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_helper_goes_into_the_autostart_folder_and_out_again() {
        let home = Dir::new("key");
        let dir = home.0.join("config/autostart");
        enter(&dir, false).expect("nothing to take out");
        assert!(!dir.exists(), "and nothing made for it");
        enter(&dir, true).expect("in");
        enter(&dir, true).expect("in again");
        let entry = fs::read_to_string(dir.join(ENTRY)).expect("there");
        assert!(entry.starts_with("[Desktop Entry]\n") && entry.contains("\nExec=omenctl key omenhub\n"), "{entry}");
        enter(&dir, false).expect("out");
        assert_eq!(fs::read_dir(&dir).expect("the folder may stay").count(), 0);
    }

    #[test]
    fn whether_the_service_starts_with_the_laptop() {
        let root = Dir::new("boot");
        assert_eq!(at_boot(&root.0), None, "not installed");
        for dir in ["usr/lib/systemd/system", "etc/systemd/system/multi-user.target.wants"] {
            fs::create_dir_all(root.0.join(dir)).expect("create");
        }
        fs::write(root.0.join("usr/lib/systemd/system/omenhubd.service"), "").expect("write");
        assert_eq!(at_boot(&root.0), Some(false));
        // As systemctl makes it: a link that is right on the laptop, not in this directory.
        let link = root.0.join("etc/systemd/system/multi-user.target.wants/omenhubd.service");
        std::os::unix::fs::symlink("/usr/lib/systemd/system/omenhubd.service", link).expect("link");
        assert_eq!(at_boot(&root.0), Some(true));
    }
}
