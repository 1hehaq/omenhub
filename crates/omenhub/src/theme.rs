//! OpenCode Desktop's tokens, plus the few this app adds: colours for what a chart plots and
//! sizes for numbers that are read from a distance.

use std::sync::OnceLock;

use rune::{Color, TextStyle, color::hex};
use rune_kit::Kit;

/// The kit for one appearance, and the colours that mean something here.
pub struct Look {
    pub k: &'static Kit,
    /// The processor, wherever it appears.
    pub cpu: Color,
    /// The discrete graphics chip, wherever it appears.
    pub gpu: Color,
    /// A third thing beside those two: memory, or what is written rather than read.
    pub third: Color,
    /// OMEN's red. For heat and for the Performance mode, never for decoration.
    pub omen: Color,
}

/// All from the theme's own scales. Checked together against the panel colour for colour-blind
/// readers: the closest pair is 12.8 apart in dark and 11.5 in light, where 8 is enough.
const DARK: [&str; 3] = ["#0091ff", "#17bb0d", "#a753ae"];
const LIGHT: [&str; 3] = ["#007fef", "#008600", "#a753ae"];

impl Look {
    pub fn of(dark: bool) -> &'static Look {
        static LOOKS: [OnceLock<Look>; 2] = [const { OnceLock::new() }; 2];
        LOOKS[usize::from(dark)].get_or_init(|| {
            let [cpu, gpu, third] = if dark { DARK } else { LIGHT }.map(|c| hex(c).unwrap_or(Color::WHITE));
            // Segments as wide as their words, where equal ones would cut the longest off.
            let k = Kit { segments_fit_labels: true, ..rune_theme_opencode::kit(dark).clone() };
            Look { k: Box::leak(Box::new(k)), cpu, gpu, third, omen: rune_theme_opencode::brand(dark) }
        })
    }

    /// How a temperature reads: calm, warm or hot.
    pub fn heat(&self, heat: Heat) -> Color {
        match heat {
            Heat::Calm => self.k.c.text_base,
            Heat::Warm => self.k.c.warning.fg,
            Heat::Hot => self.omen,
        }
    }
}

/// Bands of temperature that get a colour of their own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Heat {
    #[default]
    Calm,
    Warm,
    Hot,
}

impl Heat {
    /// `warm` and `hot` are where the bands begin, in °C.
    pub fn of(temp: Option<f32>, warm: f32, hot: f32) -> Heat {
        match temp {
            Some(t) if t >= hot => Heat::Hot,
            Some(t) if t >= warm => Heat::Warm,
            _ => Heat::Calm,
        }
    }
}

/// Digits of one width, so a number that changes every second does not make its line jump.
const TABULAR: &str = "'tnum' 1, 'cv11' 0";

const fn style(size: f32, weight: f32, line: f32, tracking: f32) -> TextStyle {
    TextStyle::new(size, weight).lh(line).tracking(tracking)
}

/// The heading of a page.
pub const PAGE_TITLE: TextStyle = style(17.0, 600.0, 24.0, -0.12);
pub const PAGE_ABOUT: TextStyle = style(13.0, 440.0, 20.0, -0.04);
/// The heading of a group of cards.
pub const SECTION: TextStyle = style(13.0, 530.0, 16.0, -0.04);
/// The heading of a card.
pub const CARD_TITLE: TextStyle = style(13.0, 530.0, 16.0, -0.04);
/// The one number a card is about.
pub const FIGURE: TextStyle = style(34.0, 560.0, 38.0, -1.0).features(TABULAR);
/// A number beside others.
pub const READOUT: TextStyle = style(19.0, 560.0, 24.0, -0.35).features(TABULAR);
/// A number in a row or a table.
pub const NUMBER: TextStyle = style(13.0, 440.0, 20.0, -0.04).features(TABULAR);
pub const NUMBER_MEDIUM: TextStyle = style(13.0, 530.0, 20.0, -0.04).features(TABULAR);
/// The numbers along an axis.
pub const TICK: TextStyle = style(11.0, 440.0, 12.0, 0.05).features(TABULAR);
