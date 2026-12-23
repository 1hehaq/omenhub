use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::PathBuf;

use omen_core::Settings;

/// The settings on disk.
#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Store {
        Store { dir: dir.into() }
    }

    /// The stored settings. A file that cannot be understood is put aside, not overwritten, and
    /// the second value says so.
    pub fn load(&self) -> (Settings, Option<String>) {
        let path = self.dir.join("settings");
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return (Settings::default(), None),
            Err(e) => return (Settings::default(), Some(format!("The settings could not be read ({e})."))),
        };
        match Settings::parse(&text) {
            Ok(settings) => (settings, None),
            Err(e) => {
                let aside = path.with_file_name("settings.bad");
                let _ = fs::rename(&path, &aside);
                (Settings::default(), Some(format!("The settings were damaged ({e}). Defaults are in use; the old file is {}.", aside.display())))
            }
        }
    }

    /// Replaces the file in one step, so a power cut leaves either the old or the new one.
    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let new = self.dir.join("settings.new");
        let mut file = File::create(&new)?;
        file.write_all(settings.to_text().as_bytes())?;
        file.sync_all()?;
        fs::rename(&new, self.dir.join("settings"))
    }
}
