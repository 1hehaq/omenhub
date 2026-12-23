use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// The file system as omenhub sees it: `/` on a real machine, a captured tree in tests.
#[derive(Clone, Debug)]
pub struct Root(PathBuf);

impl Default for Root {
    fn default() -> Root {
        Root::at("/")
    }
}

impl Root {
    pub fn at(dir: impl Into<PathBuf>) -> Root {
        Root(dir.into())
    }

    /// Where an absolute path really is.
    pub fn path(&self, absolute: &str) -> PathBuf {
        self.0.join(absolute.trim_start_matches('/'))
    }

    /// The entries of a directory in name order; none if it cannot be read.
    pub fn list(&self, dir: &str) -> Vec<PathBuf> {
        let mut entries: Vec<PathBuf> =
            fs::read_dir(self.path(dir)).into_iter().flatten().flatten().map(|e| e.path()).collect();
        entries.sort();
        entries
    }

    /// The directory of the hwmon device with this name. Their numbers change from boot to boot
    /// and when a driver is reloaded, so only the name identifies one.
    pub fn hwmon(&self, name: &str) -> Option<PathBuf> {
        self.hwmons(name).into_iter().next()
    }

    pub fn hwmons(&self, name: &str) -> Vec<PathBuf> {
        let mut found = self.list("/sys/class/hwmon");
        found.retain(|dir| text(&dir.join("name")).as_deref() == Some(name));
        found
    }

    /// The PCI device of the first display controller made by `vendor`.
    pub fn display_device(&self, vendor: &str) -> Option<PathBuf> {
        self.list("/sys/bus/pci/devices").into_iter().find(|dev| {
            text(&dev.join("vendor")).as_deref() == Some(vendor)
                && text(&dev.join("class")).is_some_and(|class| class.starts_with("0x03"))
        })
    }
}

/// A small text file without its final newline, or `None` if it is missing or refuses to be read.
pub fn text(path: &Path) -> Option<String> {
    let mut s = fs::read_to_string(path).ok()?;
    s.truncate(s.trim_end().len());
    Some(s)
}

/// A file that holds one number.
pub fn number<T: FromStr>(path: &Path) -> Option<T> {
    text(path)?.parse().ok()
}

/// A file that holds one number in millionths or thousandths of what it means.
pub fn scaled(path: &Path, unit: f64) -> Option<f32> {
    number::<f64>(path).map(|v| (v / unit) as f32)
}
