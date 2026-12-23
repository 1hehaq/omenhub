//! Icons this app needs and OpenCode's catalogue does not have, drawn to its rules: a 16-point
//! box, one-point strokes in the text's colour, round joins, whole or half coordinates.
//! Everything else comes from [`rune_theme_opencode::icons`].

use rune::Icon;

macro_rules! icons {
    ($($name:ident = $id:literal $body:literal;)+) => {
        $(pub static $name: Icon = Icon { name: $id, view: 16.0, body: $body };)+
        /// For the gallery scene.
        #[cfg(test)]
        pub static ALL: &[&Icon] = &[$(&$name),+];
    };
}

icons! {
    GAUGE = "omenhub-gauge"
        r#"<path d="M3.4 12.5A6 6 0 1 1 12.6 12.5" stroke="currentColor" stroke-linecap="round"/><path d="M8 9 10.5 6.25" stroke="currentColor" stroke-linecap="round"/><circle cx="8" cy="9" r="1" fill="currentColor"/>"#;
    BOLT = "omenhub-bolt"
        r#"<path d="M8.75 1.75 3.5 9H7.5L7.25 14.25 12.5 7H8.5L8.75 1.75Z" stroke="currentColor" stroke-linejoin="round"/>"#;
    FAN = "omenhub-fan"
        r#"<path d="M7.25 6.6C6.1 5.2 6.35 2 8.9 2 11.2 2 11 5.1 8.95 6.75M9.587 8.05C11.375 7.755 14.021 9.571 12.746 11.779 11.596 13.771 9.011 12.048 8.608 9.448M7.163 9.35C6.525 11.045 3.629 12.429 2.354 10.221 1.204 8.229 3.989 6.852 6.442 7.802" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/><circle cx="8" cy="8" r="1.5" stroke="currentColor"/>"#;
    LIGHTS = "omenhub-lights"
        r#"<path d="M1.5 6.5H14.5V13.5H1.5V6.5Z" stroke="currentColor" stroke-linejoin="round"/><path d="M4 9H4.01M6.67 9H6.68M9.33 9H9.34M12 9H12.01M5.5 11.25H10.5" stroke="currentColor" stroke-linecap="round"/><path d="M8 1.5V3.5M4 2.25 5 4M12 2.25 11 4" stroke="currentColor" stroke-linecap="round"/>"#;
    GRAPHICS = "omenhub-graphics"
        r#"<path d="M1.5 3V13.5" stroke="currentColor" stroke-linecap="round"/><path d="M1.5 4.5H14.5V11.5H1.5" stroke="currentColor" stroke-linejoin="round"/><circle cx="10" cy="8" r="2" stroke="currentColor"/><path d="M4 11.5V13.5H8.5V11.5M4 7H5.5M4 9H5.5" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#;
    BATTERY = "omenhub-battery"
        r#"<path d="M1.5 4.5H12.5V11.5H1.5V4.5Z" stroke="currentColor" stroke-linejoin="round"/><path d="M14.5 6.75V9.25" stroke="currentColor" stroke-linecap="round"/><path d="M3.5 6.5H8V9.5H3.5V6.5Z" fill="currentColor"/>"#;
    CHIP = "omenhub-chip"
        r#"<path d="M4.5 4.5H11.5V11.5H4.5V4.5Z" stroke="currentColor" stroke-linejoin="round"/><path d="M6.5 6.5H9.5V9.5H6.5V6.5Z" stroke="currentColor" stroke-linejoin="round"/><path d="M6 2V4.5M10 2V4.5M6 11.5V14M10 11.5V14M2 6H4.5M2 10H4.5M11.5 6H14M11.5 10H14" stroke="currentColor" stroke-linecap="round"/>"#;
    MEMORY = "omenhub-memory"
        r#"<path d="M1.5 4.5H14.5V7A1 1 0 0 0 14.5 9V11.5H1.5V9A1 1 0 0 0 1.5 7V4.5Z" stroke="currentColor" stroke-linejoin="round"/><path d="M4.5 6.5V9.5M8 6.5V9.5M11.5 6.5V9.5" stroke="currentColor" stroke-linecap="round"/>"#;
    DISK = "omenhub-disk"
        r#"<path d="M3.5 2.5H12.5L14.5 9.5V13.5H1.5V9.5L3.5 2.5Z" stroke="currentColor" stroke-linejoin="round"/><path d="M1.5 9.5H14.5M4 11.5H7M12 11.5H12.01" stroke="currentColor" stroke-linecap="round"/>"#;
    NETWORK = "omenhub-network"
        r#"<path d="M5 13.5V2.5M5 2.5 2.5 5M5 2.5 7.5 5M11 2.5V13.5M11 13.5 8.5 11M11 13.5 13.5 11" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#;
    WIFI = "omenhub-wifi"
        r#"<path d="M1.5 6.25A9.25 9.25 0 0 1 14.5 6.25M3.75 8.75A6 6 0 0 1 12.25 8.75M6 11.25A3 3 0 0 1 10 11.25" stroke="currentColor" stroke-linecap="round"/><circle cx="8" cy="13.25" r="1" fill="currentColor"/>"#;
    WIFI_OFF = "omenhub-wifi-off"
        r#"<path d="M1.5 6.25A9.25 9.25 0 0 1 4.25 4.35M7.5 3.6A9.25 9.25 0 0 1 14.5 6.25M3.75 8.75A6 6 0 0 1 6.75 7.1M10.25 7.45A6 6 0 0 1 12.25 8.75M6 11.25A3 3 0 0 1 9 10.55" stroke="currentColor" stroke-linecap="round"/><circle cx="8" cy="13.25" r="1" fill="currentColor"/><path d="M2.5 1.75 13.5 13.75" stroke="currentColor" stroke-linecap="round"/>"#;
    CABLE = "omenhub-cable"
        r#"<path d="M1.5 2.5H14.5V13.5H1.5V2.5Z" stroke="currentColor" stroke-linejoin="round"/><path d="M4.5 5.5H11.5V9H10V11H6V9H4.5V5.5Z" stroke="currentColor" stroke-linejoin="round"/><path d="M6.5 5.5V7M8 5.5V7M9.5 5.5V7" stroke="currentColor" stroke-linecap="round"/>"#;
    MOBILE = "omenhub-mobile"
        r#"<path d="M2.5 13.5V11.5M6.17 13.5V9M9.83 13.5V6M13.5 13.5V2.5" stroke="currentColor" stroke-linecap="round"/>"#;
    LEAF = "omenhub-leaf"
        r#"<path d="M3 13.5C3 13.5 3.25 11.5 4.5 10M4.5 10C3 6.5 5.5 2.5 13.5 2.5 13.5 10.5 9.5 13 6 11.75 5.25 11.5 4.75 10.75 4.5 10ZM4.5 10C5.75 8.25 7.5 7 9.5 6.25" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#;
    BALANCE = "omenhub-balance"
        r#"<path d="M8 2V13.5M5 13.5H11M3 4.5H13M3 4.5 1.25 9H4.75L3 4.5ZM13 4.5 11.25 9H14.75L13 4.5Z" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#;
    MOON = "omenhub-moon"
        r#"<path d="M13.25 9.75A5.75 5.75 0 0 1 6.25 2.75 5.75 5.75 0 1 0 13.25 9.75Z" stroke="currentColor" stroke-linejoin="round"/>"#;
    PLUG = "omenhub-plug"
        r#"<path d="M5.5 1.75V4.5M10.5 1.75V4.5M3.5 4.5H12.5V7A4.5 4.5 0 0 1 3.5 7V4.5ZM8 11.5V14.25" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#;
    THERMOMETER = "omenhub-thermometer"
        r#"<path d="M9.75 8.75V3.25A1.75 1.75 0 0 0 6.25 3.25V8.75A3.25 3.25 0 1 0 9.75 8.75Z" stroke="currentColor" stroke-linejoin="round"/><path d="M8 6V11.25" stroke="currentColor" stroke-linecap="round"/><circle cx="8" cy="11.5" r="1.25" fill="currentColor"/>"#;
    CURVE = "omenhub-curve"
        r#"<path d="M2 13.5H14M2 11 5.5 9.5 9 6 13.5 3" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/><circle cx="5.5" cy="9.5" r="1.25" fill="currentColor"/><circle cx="9" cy="6" r="1.25" fill="currentColor"/>"#;
    HAND = "omenhub-hand"
        r#"<path d="M2.5 5H7M11 5H13.5M2.5 11H5M9 11H13.5" stroke="currentColor" stroke-linecap="round"/><circle cx="9" cy="5" r="2" stroke="currentColor"/><circle cx="7" cy="11" r="2" stroke="currentColor"/>"#;
    DROP = "omenhub-drop"
        r#"<path d="M8 1.75C8 1.75 3.5 6.5 3.5 9.75A4.5 4.5 0 0 0 12.5 9.75C12.5 6.5 8 1.75 8 1.75Z" stroke="currentColor" stroke-linejoin="round"/>"#;
    BREATH = "omenhub-breath"
        r#"<circle cx="8" cy="8" r="2" stroke="currentColor"/><path d="M4.1 4.1A5.5 5.5 0 0 0 4.1 11.9M11.9 4.1A5.5 5.5 0 0 1 11.9 11.9" stroke="currentColor" stroke-linecap="round"/>"#;
    CYCLE = "omenhub-cycle"
        r#"<path d="M13.5 6.5A5.75 5.75 0 0 0 3 5M2.5 9.5A5.75 5.75 0 0 0 13 11M3 2.25V5H5.75M13 13.75V11H10.25" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#;
    WAVE = "omenhub-wave"
        r#"<path d="M1.5 6.25C3.1 3.75 4.75 3.75 6.4 6.25 8 8.75 9.6 8.75 11.25 6.25 12.1 5 13.25 4.5 14.5 4.75M1.5 11C3.1 8.5 4.75 8.5 6.4 11 8 13.5 9.6 13.5 11.25 11 12.1 9.75 13.25 9.25 14.5 9.5" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#;
    SHIELD = "omenhub-shield"
        r#"<path d="M8 1.75 13 3.5V7.5C13 10.75 10.75 13.25 8 14.25 5.25 13.25 3 10.75 3 7.5V3.5L8 1.75Z" stroke="currentColor" stroke-linejoin="round"/><path d="M5.75 7.75 7.5 9.5 10.5 6.25" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#;

    // What is printed on the keys of the keyboard.
    POWER = "omenhub-power"
        r#"<path d="M5 4.25A5 5 0 1 0 11 4.25M8 2V7.5" stroke="currentColor" stroke-linecap="round"/>"#;
    CALCULATOR = "omenhub-calculator"
        r#"<path d="M3.5 1.5H12.5V14.5H3.5V1.5Z" stroke="currentColor" stroke-linejoin="round"/><path d="M5.5 4H10.5V6H5.5V4Z" stroke="currentColor" stroke-linejoin="round"/><path d="M5.75 9H5.76M8 9H8.01M10.25 9H10.26M5.75 12H5.76M8 12H8.01M10.25 12H10.26" stroke="currentColor" stroke-linecap="round"/>"#;
    SUPER = "omenhub-super"
        r#"<path d="M2.5 2.5H7.5V7.5H2.5V2.5ZM8.5 2.5H13.5V7.5H8.5V2.5ZM2.5 8.5H7.5V13.5H2.5V8.5ZM8.5 8.5H13.5V13.5H8.5V8.5Z" fill="currentColor"/>"#;
    MENU_KEY = "omenhub-menu-key"
        r#"<path d="M2.5 2.5H13.5V13.5H2.5V2.5Z" stroke="currentColor" stroke-linejoin="round"/><path d="M5 5.5H11M5 8H11M5 10.5H11" stroke="currentColor" stroke-linecap="round"/>"#;
    OMEN_KEY = "omenhub-omen-key"
        r#"<path d="M8 2.5 13.5 8 8 13.5 2.5 8Z" fill="currentColor"/>"#;
    KEY_RETURN = "omenhub-return"
        r#"<path d="M13.5 4V9H3M6 6 3 9 6 12" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#;
    KEY_UP = "omenhub-up"
        r#"<path d="M3.5 10.5 8 5.5 12.5 10.5" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#;
    KEY_DOWN = "omenhub-down"
        r#"<path d="M3.5 5.5 8 10.5 12.5 5.5" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#;
    KEY_LEFT = "omenhub-left"
        r#"<path d="M10.5 3.5 5.5 8 10.5 12.5" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#;
    KEY_RIGHT = "omenhub-right"
        r#"<path d="M5.5 3.5 10.5 8 5.5 12.5" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#;
}

/// The OMEN diamond, HP's trademark, from omen.com by way of Wikimedia Commons.
pub static OMEN: Icon = Icon {
    name: "omen",
    view: 100.0,
    body: r##"<defs><linearGradient id="omen" x1="0" y1="0.79232" x2="0.97998" y2="0.39421"><stop stop-color="#FF55E1" offset="0"/><stop stop-color="#FF0402" offset="0.46078"/><stop stop-color="#FFB402" offset="0.99916"/></linearGradient></defs><path fill="url(#omen)" fill-rule="evenodd" d="M50 0 100 50 50 100 0 50 50 0ZM24.15 44.118A5.679 5.679 0 0 0 18.477 49.79 5.679 5.679 0 0 0 24.15 55.463 5.679 5.679 0 0 0 29.822 49.79 5.679 5.679 0 0 0 24.15 44.118ZM80.274 44.781H70.597V55.291H72.457V46.641H78.413V55.291H80.273V44.781ZM63.39 44.781H53.712V55.291H63.39V53.431H55.573V50.966H61.659V49.106H55.573V46.641H63.39V44.781ZM46.288 44.708 41.032 46.81 35.777 44.708V55.292H37.637V47.455L41.032 48.813 44.427 47.455V55.292H46.287V44.708ZM24.149 46.019A3.776 3.776 0 0 1 27.921 49.79 3.776 3.776 0 0 1 24.149 53.562 3.776 3.776 0 0 1 20.379 49.79 3.776 3.776 0 0 1 24.149 46.02Z"/>"##,
};

#[cfg(test)]
mod tests {
    #[test]
    fn names_are_unique_and_drawings_follow_the_text_colour() {
        let mut names: Vec<&str> = super::ALL.iter().map(|i| i.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), super::ALL.len());
        assert!(super::ALL.iter().all(|i| i.body.contains("currentColor") && !i.body.contains('#')));
    }
}
