//! The pieces the pages are made of, to OpenCode Desktop's measurements.

pub mod chart;
pub mod cores;
pub mod curve;
pub mod flows;
pub mod gauge;
pub mod keyboard;
pub mod plot;
pub mod rotor;
pub mod tile;
pub mod wiring;

use rune::{Color, Cursor, El, Icon, ScrollSpec, col, el, icon, row, rule, text};
use rune_kit::Kit;
use rune_theme_opencode::icons as ic;

use crate::app::App;
use crate::theme::{CARD_TITLE, PAGE_ABOUT, SECTION};

/// The widest a page's content gets; a wider window leaves margins.
const PAGE_W: f32 = 1080.0;
const PAGE_X: f32 = 28.0;

/// A page's parts in one column that scrolls.
pub fn page(key: &'static str, parts: impl IntoIterator<Item = El>) -> El {
    let body = col().key("body").w_full().max_w(PAGE_W).px(PAGE_X).pt(20.0).pb(40.0).gap(20.0).children(parts);
    col().key(key).w_full().h_full().items_center().scroll(ScrollSpec::default()).child(body)
}

/// The width a page's parts have in a panel this wide.
pub fn content_width(panel: f32) -> f32 {
    panel.min(PAGE_W) - 2.0 * PAGE_X
}

/// A group of controls under its name, with what belongs at the end of that line.
pub fn section(k: &Kit, title: &str, end: Option<El>, content: El) -> El {
    let head = row()
        .key("head")
        .w_full()
        .min_h(20.0)
        .center_y()
        .gap(12.0)
        .child(text(title).font(SECTION).color(k.c.text_base).role("heading").truncate())
        .child(el().grow(1.0))
        .children(end);
    col().key(format!("section-{title}")).w_full().gap(10.0).child(head).child(content)
}

/// The surface everything sits on: a layer above the panel, with a hairline inside its edge.
pub fn card(k: &Kit) -> El {
    col().fill(k.c.layer_01).radius(k.radius.lg).border(0.5, k.c.border_muted)
}

/// The top line of a card: what it is about, and what belongs at its end.
pub fn card_head(k: &Kit, glyph: Option<&'static Icon>, title: &str, end: Option<El>) -> El {
    row()
        .key("head")
        .w_full()
        .min_h(20.0)
        .center_y()
        .gap(8.0)
        .children(glyph.map(|g| icon(g, 16.0).color(k.c.icon_muted)))
        .child(text(title).font(CARD_TITLE).color(k.c.text_base).truncate())
        .child(el().grow(1.0))
        .children(end)
}

/// Rows of settings on one card, split by hairlines.
pub fn list(k: &Kit, key: &'static str, rows: impl IntoIterator<Item = El>) -> El {
    let mut card = card(k).key(key).w_full().px(20.0);
    for (i, row) in rows.into_iter().enumerate() {
        if i > 0 {
            card = card.child(rule(0.5, k.c.border_base).key(format!("rule-{i}")));
        }
        card = card.child(row);
    }
    card
}

/// One setting: its name and what it does, and the control at the end of the row.
pub fn setting(k: &Kit, key: &str, title: &str, about: &str, control: El) -> El {
    setting_with(k, key, title, (!about.is_empty()).then(|| about_text(k, about)), control)
}

/// A setting whose description is more than one text.
pub fn setting_with(k: &Kit, key: &str, title: &str, about: Option<El>, control: El) -> El {
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(4.0)
        .child(text(title).font(CARD_TITLE).color(k.c.text_base).wrap())
        .children(about);
    row().key(key.to_owned()).w_full().gap(16.0).py(18.0).center_y().child(words).child(control)
}

pub fn about_text(k: &Kit, words: &str) -> El {
    text(words).font(PAGE_ABOUT.lh(18.0)).color(k.c.text_muted).wrap()
}

/// One of a few ways to do something, picked by pressing its card.
pub struct Choice<'a> {
    pub key: &'a str,
    pub glyph: &'static Icon,
    pub title: &'a str,
    pub about: &'a str,
    pub chosen: bool,
    pub enabled: bool,
    /// The colour of the icon while it is chosen.
    pub ink: Color,
}

impl Choice<'_> {
    pub fn build(self, k: &Kit, pick: impl Fn(&mut App) + 'static) -> El {
        let c = &k.c;
        let badge = el().size(16.0, 16.0).radius(8.0).center().fill(c.bg_accent).a11y_hidden();
        let badge = badge.child(icon(&ic::CHECK_SMALL, 16.0).color(c.text_contrast));
        let head = row()
            .key("head")
            .w_full()
            .h(16.0)
            .gap(8.0)
            .center_y()
            .child(icon(self.glyph, 16.0).color(if self.chosen { self.ink } else { c.icon_muted }))
            .child(text(self.title).font(CARD_TITLE).color(c.text_base).truncate())
            .child(el().grow(1.0))
            .children(self.chosen.then_some(badge));
        // Drawn over the card, so that choosing it does not move what is inside.
        let ring = |key: &'static str, color: Color, w: f32| {
            el().key(key).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(k.radius.lg).border(w, color)
        };
        let mut card = col()
            .key(self.key.to_owned())
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .px(16.0)
            .py(16.0)
            .gap(8.0)
            .radius(k.radius.lg)
            .fill(c.layer_01)
            .role("radio")
            .label(self.title.to_owned())
            .focusable(true)
            .focus_selected(self.chosen)
            .checked(self.chosen)
            .hover_group()
            .child(head)
            .child(about_text(k, self.about));
        card = if self.chosen {
            card.child(ring("chosen", c.border_strong, 2.0))
        } else {
            let rest = ring("ring", c.border_muted, 0.5).group_opacity(1.0, 0.0);
            card.child(rest).child(ring("hover", c.border_strong, 1.0).group_opacity(0.0, 1.0))
        };
        if self.enabled { card.cursor(Cursor::Pointer).on_press(move |s: &mut App| pick(s)) } else { card.aria_disabled(true).opacity(0.55) }
    }
}

/// A coloured dot beside a name, so that a colour never has to be recognised by itself.
pub fn swatch(color: Color) -> El {
    el().size(8.0, 8.0).radius(2.0).fill(color)
}
