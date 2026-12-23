//! The `key = value` text both the settings file and the socket use: readable in an editor,
//! printable in a log, and small enough to parse by hand.

use std::fmt::{Display, Write};

/// Every `key = value` line in order. Blank lines, `#` comments and lines without `=` are skipped.
pub fn pairs(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|line| {
        let line = line.trim();
        if line.starts_with('#') {
            return None;
        }
        let (key, value) = line.split_once('=')?;
        Some((key.trim(), value.trim()))
    })
}

/// Builds such a document.
#[derive(Default)]
pub(crate) struct Writer(String);

impl Writer {
    pub fn put(&mut self, key: impl Display, value: impl Display) {
        let start = self.0.len();
        // Writing to a String cannot fail.
        let _ = write!(self.0, "{key} = {value}");
        // A value is one line whatever it holds, so nothing in it can pose as another key.
        let line = self.0.split_off(start).replace(['\n', '\r'], " ");
        self.0.push_str(&line);
        self.0.push('\n');
    }

    /// Writes the pair only if there is a value.
    pub fn put_some(&mut self, key: impl Display, value: Option<impl Display>) {
        if let Some(value) = value {
            self.put(key, value);
        }
    }

    pub fn comment(&mut self, text: &str) {
        self.0.push_str("# ");
        self.0.push_str(text);
        self.0.push('\n');
    }

    pub fn finish(self) -> String {
        self.0
    }
}

pub(crate) fn yes_no(on: bool) -> &'static str {
    if on { "yes" } else { "no" }
}

pub(crate) fn parse_yes_no(s: &str) -> Result<bool, String> {
    match s {
        "yes" => Ok(true),
        "no" => Ok(false),
        _ => Err(format!("\"{s}\" is neither yes nor no")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_skip_comments_blanks_and_noise() {
        let text = "# a = 1\n\n b = 2 \nnoise\nc=3=4\n";
        assert_eq!(pairs(text).collect::<Vec<_>>(), [("b", "2"), ("c", "3=4")]);
    }

    #[test]
    fn a_value_cannot_smuggle_in_another_key() {
        let mut w = Writer::default();
        w.put("alert", "hot\nprofile = eco");
        assert_eq!(pairs(&w.finish()).collect::<Vec<_>>(), [("alert", "hot profile = eco")]);
    }
}
