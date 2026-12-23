//! What the app itself remembers. Everything about the laptop is the service's to keep.

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

use omen_core::pairs;

use crate::now::Degrees;
use crate::ui::chart::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    pub fn id(self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Appearance::System => system_dark,
            Appearance::Light => false,
            Appearance::Dark => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prefs {
    pub appearance: Appearance,
    pub degrees: Degrees,
    pub range: Range,
    pub sidebar: f32,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            appearance: Appearance::default(),
            degrees: Degrees::default(),
            range: Range::default(),
            sidebar: crate::app::SIDEBAR.0,
        }
    }
}

impl Prefs {
    pub fn load() -> Prefs {
        path().and_then(|p| fs::read_to_string(p).ok()).map(|t| Prefs::parse(&t)).unwrap_or_default()
    }

    /// Losing a preference is no reason to interrupt anyone, so this only logs.
    pub fn save(&self) {
        let Some(path) = path() else { return };
        let write = || {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            // A full disk must not leave half a file behind.
            let new = path.with_extension("new");
            fs::write(&new, self.text())?;
            fs::rename(&new, &path)
        };
        if let Err(e) = write() {
            eprintln!("omenhub: {}: {e}", path.display());
        }
    }

    fn parse(text: &str) -> Prefs {
        let mut prefs = Prefs::default();
        for (key, value) in pairs(text) {
            match key {
                "appearance" => pick(&mut prefs.appearance, Appearance::ALL, |a| a.id() == value),
                "degrees" => pick(&mut prefs.degrees, Degrees::ALL, |d| d.id() == value),
                "range" => pick(&mut prefs.range, Range::ALL, |r| r.id() == value),
                "sidebar" => {
                    if let Some(width) = value.parse().ok().filter(|w| (SIDEBAR_MIN..=SIDEBAR_MAX).contains(w)) {
                        prefs.sidebar = width;
                    }
                }
                _ => {}
            }
        }
        prefs
    }

    fn text(&self) -> String {
        let mut text = String::new();
        let mut put = |key: &str, value: &dyn std::fmt::Display| {
            // Writing to a String cannot fail.
            let _ = writeln!(text, "{key} = {value}");
        };
        put("appearance", &self.appearance.id());
        put("degrees", &self.degrees.id());
        put("range", &self.range.id());
        put("sidebar", &self.sidebar.round());
        text
    }
}

const SIDEBAR_MIN: f32 = crate::app::SIDEBAR.1;
const SIDEBAR_MAX: f32 = crate::app::SIDEBAR.2;

fn pick<T>(slot: &mut T, all: impl IntoIterator<Item = T>, f: impl FnMut(&T) -> bool) {
    if let Some(value) = all.into_iter().find(f) {
        *slot = value;
    }
}

/// Where they are kept.
pub fn path() -> Option<PathBuf> {
    let absolute = |v: &str| std::env::var_os(v).map(PathBuf::from).filter(|p| p.is_absolute());
    let config = absolute("XDG_CONFIG_HOME").or_else(|| Some(absolute("HOME")?.join(".config")))?;
    Some(config.join("omenhub/app.conf"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_survive_a_round_trip() {
        let prefs = Prefs {
            appearance: Appearance::Light,
            degrees: Degrees::Fahrenheit,
            range: Range::Hour,
            sidebar: 260.0,
        };
        assert_eq!(Prefs::parse(&prefs.text()), prefs);
    }

    #[test]
    fn nonsense_is_ignored() {
        let text = "appearance = plaid\ndegrees = kelvin\nrange = decade\nsidebar = 9000\nsidebar = NaN\nother = 1";
        assert_eq!(Prefs::parse(text), Prefs::default());
    }
}
