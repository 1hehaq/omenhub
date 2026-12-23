//! A private copy of the captured sensor tree, for one test to change as it likes.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use omen_core::Caps;

use crate::Root;

const JOURNAL: &str = "writes";

#[derive(Debug)]
pub struct Fixture(PathBuf);

impl Fixture {
    /// The OMEN 16 with board `8BCD` and omenhub's module loaded, idle on its charger, with the
    /// NVIDIA GPU asleep.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Fixture {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("omenhub-fixture-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(name);
        copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/8bcd"), &dir);
        let f = Fixture(dir);
        // The capture is from before the module existed.
        for (file, value) in [
            ("untested", ""),
            ("fan_speed", "2600 2900"),
            ("fan_range", "2000 6200"),
            ("fan_control", "firmware"),
            ("zone_colors", "FF0000 FF0000 FF0000 FF0000"),
            ("cpu_power_limit", "0"),
            ("cpu_power_range", "30 60"),
            ("gpu_power", "0 1"),
            ("charge_mode", "auto"),
            ("temperatures", "34 39"),
        ] {
            f.set(&format!("/sys/devices/platform/omenhub/{file}"), value);
        }
        f.set("/sys/class/leds/omenhub::kbd_backlight/brightness", "100");
        f
    }

    /// Everything that can be controlled on it.
    pub fn all() -> Caps {
        Caps {
            profile: true,
            fans: true,
            lighting: true,
            cpu_limit: true,
            gpu_boost: true,
            charge: true,
            mux: true,
            key: false,
        }
    }

    pub fn root(&self) -> Root {
        Root::at(&self.0)
    }

    /// Writes a file, creating it if the capture did not have it.
    pub fn set(&self, path: &str, content: &str) {
        let path = self.root().path(path);
        fs::create_dir_all(path.parent().expect("a file has a directory")).expect("create fixture directory");
        fs::write(&path, content).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }

    pub fn get(&self, path: &str) -> String {
        let path = self.root().path(path);
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())).trim_end().to_owned()
    }

    /// Every value omenhub has written so far, in order, as `file=value`.
    pub fn writes(&self) -> Vec<String> {
        fs::read_to_string(self.0.join(JOURNAL)).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    /// Forgets the writes so far.
    pub fn clear_writes(&self) {
        let _ = fs::remove_file(self.0.join(JOURNAL));
    }

    /// Removes a file or a directory with all it holds.
    pub fn remove(&self, path: &str) {
        let path = self.root().path(path);
        let gone = if path.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
        gone.unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }

    pub fn rename(&self, from: &str, to: &str) {
        fs::rename(self.root().path(from), self.root().path(to)).expect("rename in fixture");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Remembers a write for [`Fixture::writes`].
pub(crate) fn note(root: &Path, write: String) {
    let journal = fs::File::options().create(true).append(true).open(root.join(JOURNAL));
    writeln!(journal.expect("open journal"), "{write}").expect("write journal");
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create fixture directory");
    for entry in fs::read_dir(from).expect("read fixture") {
        let entry = entry.expect("fixture entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("fixture file type").is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("copy fixture file");
        }
    }
}
