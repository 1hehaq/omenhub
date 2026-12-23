use crate::sys::{Root, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Amd,
    Nvidia,
    Other,
}

/// A connector with a screen on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// `eDP-1`, as compositors call it too.
    pub name: String,
    /// Whose GPU it is wired to.
    pub gpu: Maker,
}

impl Output {
    /// The laptop's own panel.
    pub fn is_internal(&self) -> bool {
        self.name.starts_with("eDP") || self.name.starts_with("LVDS")
    }
}

/// The screens that are connected, the laptop's own first. The kernel answers from what it
/// remembers, so this does not wake a sleeping GPU.
pub fn outputs(root: &Root) -> Vec<Output> {
    let mut found: Vec<Output> = root
        .list("/sys/class/drm")
        .into_iter()
        .filter(|dir| text(&dir.join("status")).as_deref() == Some("connected"))
        .filter_map(|dir| {
            let (_card, name) = dir.file_name()?.to_str()?.split_once('-')?;
            let gpu = match text(&dir.join("device/device/vendor")).as_deref() {
                Some("0x1002") => Maker::Amd,
                Some("0x10de") => Maker::Nvidia,
                _ => Maker::Other,
            };
            Some(Output { name: name.to_owned(), gpu })
        })
        .collect();
    found.sort_by_key(|o| !o.is_internal());
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;

    #[test]
    fn connected_screens_with_their_gpu() {
        let f = Fixture::new();
        for (connector, status, vendor) in [
            ("card1-HDMI-A-1", "disconnected", "0x10de"),
            ("card2-DP-1", "connected", "0x1002"),
            ("card2-eDP-1", "connected", "0x1002"),
            ("card3-DP-7", "connected", "0x10de"),
            ("card2-Writeback-1", "unknown", "0x1002"),
        ] {
            f.set(&format!("/sys/class/drm/{connector}/status"), status);
            f.set(&format!("/sys/class/drm/{connector}/device/device/vendor"), vendor);
        }
        f.set("/sys/class/drm/version", "drm 1.1.0 20060810");
        let output = |name: &str, gpu| Output { name: name.into(), gpu };
        let expected = [output("eDP-1", Maker::Amd), output("DP-1", Maker::Amd), output("DP-7", Maker::Nvidia)];
        assert_eq!(outputs(&f.root()), expected);
        assert!(expected[0].is_internal() && !expected[1].is_internal());
    }
}
