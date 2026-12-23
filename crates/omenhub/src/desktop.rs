//! What omenhub has to do with the desktop and the system around it. There are two places where the
//! desktop can call it: the OMEN key and the theme. Nothing is touched until the user switches one
//! on, and switching it off takes out exactly what was put in.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use omen_core::Rgb;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hook {
    OmenKey,
    Theme,
}

/// The line added to `~/.config/hypr/bindings.lua`. It carries the app's name, by which it is
/// found again.
const BINDING: &str = "o.bind(\"XF86Launch2\", \"OMEN control panel\", \"omenhub\") -- added by omenhub";

const THEME_COLOR: &str = ".local/state/omarchy/current/theme/keyboard.rgb";

const SCRIPT: &str = "\
#!/bin/bash
# Added by omenhub: colours the keyboard like the desktop theme.
color=$(cat \"$HOME/.local/state/omarchy/current/theme/keyboard.rgb\" 2>/dev/null) || exit 0
exec omenctl light static \"$color\"
";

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

/// For each [`Hook`], whether it is in place, or `None` where this desktop has no such thing.
pub fn hooks() -> [Option<bool>; 2] {
    home().map_or([None; 2], |home| [omen_key(&home), theme(&home)])
}

pub fn set(hook: Hook, on: bool) -> Result<(), String> {
    let home = home().ok_or("There is no home directory.")?;
    let (path, done) = match hook {
        Hook::OmenKey => (bindings(&home), bind(&home, on)),
        Hook::Theme => (script(&home), install(&home, on)),
    };
    done.map_err(|e| format!("{} could not be changed ({e}).", path.display()))
}

/// The colour that the desktop's theme has for keyboards.
pub fn theme_color() -> Option<Rgb> {
    fs::read_to_string(home()?.join(THEME_COLOR)).ok()?.trim().parse().ok()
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

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

fn bindings(home: &Path) -> PathBuf {
    home.join(".config/hypr/bindings.lua")
}

fn script(home: &Path) -> PathBuf {
    home.join(".config/omarchy/hooks/theme-set.d/50-omenhub")
}

fn omen_key(home: &Path) -> Option<bool> {
    let text = fs::read_to_string(bindings(home)).ok()?;
    Some(text.lines().any(|l| l == BINDING))
}

fn theme(home: &Path) -> Option<bool> {
    home.join(".config/omarchy").is_dir().then(|| script(home).exists())
}

fn bind(home: &Path, on: bool) -> io::Result<()> {
    // Where it really is, for people who keep their configuration elsewhere and link to it.
    let path = fs::canonicalize(bindings(home))?;
    let text = fs::read_to_string(&path)?;
    let mut lines: Vec<&str> = text.lines().filter(|l| *l != BINDING).collect();
    if on {
        lines.push(BINDING);
    }
    let mut text = lines.join("\n");
    text.push('\n');
    // Beside the file and then in its place, so that it is never half written.
    let next = path.with_extension("lua.omenhub");
    fs::write(&next, text)?;
    fs::set_permissions(&next, fs::metadata(&path)?.permissions())?;
    fs::rename(next, path)
}

fn install(home: &Path, on: bool) -> io::Result<()> {
    let path = script(home);
    if !on {
        return fs::remove_file(path);
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&path, SCRIPT)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Home {
            let dir = std::env::temp_dir().join(format!("omenhub-home-{}-{name}", std::process::id()));
            fs::create_dir_all(dir.join(".config/hypr")).expect("create");
            Home(dir)
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_binding_goes_in_and_out_and_leaves_the_rest_alone() {
        let home = Home::new("bind");
        let mine = "-- mine\no.bind(\"SUPER + E\", \"Files\", \"flea\")\n";
        assert_eq!(omen_key(&home.0), None, "no such file on another desktop");
        fs::write(bindings(&home.0), mine).expect("write");
        assert_eq!(omen_key(&home.0), Some(false));
        for _ in 0..2 {
            bind(&home.0, true).expect("bind");
        }
        let text = fs::read_to_string(bindings(&home.0)).expect("read");
        assert_eq!(text, format!("{mine}{BINDING}\n"), "added once");
        assert_eq!(omen_key(&home.0), Some(true));
        bind(&home.0, false).expect("unbind");
        assert_eq!(fs::read_to_string(bindings(&home.0)).expect("read"), mine);
    }

    #[test]
    fn whether_the_service_starts_with_the_laptop() {
        let root = Home::new("boot");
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

    #[test]
    fn the_theme_hook_is_a_program_of_its_own() {
        let home = Home::new("theme");
        assert_eq!(theme(&home.0), None);
        fs::create_dir_all(home.0.join(".config/omarchy")).expect("create");
        assert_eq!(theme(&home.0), Some(false));
        install(&home.0, true).expect("install");
        assert_eq!(theme(&home.0), Some(true));
        let mode = fs::metadata(script(&home.0)).expect("there").permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
        install(&home.0, false).expect("remove");
        assert_eq!(theme(&home.0), Some(false));
    }
}
