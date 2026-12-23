use std::fs;
use std::path::Path;

use crate::chips::is_discrete;
use crate::sys::{Root, text};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Maker {
    Amd,
    Nvidia,
    #[default]
    Other,
}

/// A connector with a screen on it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    /// `eDP-1`, as compositors call it too.
    pub name: String,
    /// Whose GPU it is wired to, and whether that is the one next to the processor.
    pub gpu: Maker,
    pub discrete: bool,
    /// What the screen calls itself.
    pub model: Option<String>,
    /// The size of its picture, as it likes it best.
    pub size: Option<(u32, u32)>,
}

impl Output {
    /// The laptop's own panel.
    pub fn is_internal(&self) -> bool {
        ["eDP", "LVDS", "DSI"].iter().any(|kind| self.name.starts_with(kind))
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
            let device = dir.join("device/device");
            let gpu = match text(&device.join("vendor")).as_deref() {
                Some("0x1002") => Maker::Amd,
                Some("0x10de") => Maker::Nvidia,
                _ => Maker::Other,
            };
            Some(Output { name: name.to_owned(), gpu, discrete: is_discrete(&device), model: model(&dir), size: best_size(&dir) })
        })
        .collect();
    found.sort_by_key(|o| !o.is_internal());
    found
}

/// The name in the description that a screen sends (EDID), or else the panel's part number.
fn model(dir: &Path) -> Option<String> {
    let edid = fs::read(dir.join("edid")).ok()?;
    if !edid.starts_with(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]) {
        return None;
    }
    let blocks = edid.get(54..126)?.as_chunks::<18>().0;
    // 0xFC is the name, 0xFE any text, which laptop panels use for theirs.
    let block = |tag: u8| blocks.iter().filter(move |b| b[..5] == [0, 0, 0, tag, 0]).map(|b| words(&b[5..]));
    block(0xfc).chain(block(0xfe).next_back()).find(|name| !name.is_empty())
}

/// Text that ends with a line feed and is filled up with spaces.
fn words(text: &[u8]) -> String {
    let text = text.split(|b| *b == b'\n').next().unwrap_or_default();
    let plain: String = text.iter().filter(|b| b.is_ascii_graphic() || **b == b' ').map(|b| char::from(*b)).collect();
    plain.trim().to_owned()
}

fn best_size(dir: &Path) -> Option<(u32, u32)> {
    let (width, height) = text(&dir.join("modes"))?.lines().next()?.split_once('x').map(|(w, h)| (w.parse().ok(), h.parse().ok()))?;
    Some((width?, height?))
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
        // A Radeon of its own, which has no memory controller next to it.
        f.set("/sys/class/drm/card4-DP-8/status", "connected");
        f.set("/sys/class/drm/card4-DP-8/device/device/vendor", "0x1002");
        f.set("/sys/class/drm/card4-DP-8/device/device/hwmon/hwmon3/name", "amdgpu");
        f.set("/sys/class/drm/version", "drm 1.1.0 20060810");
        let output = |name: &str, gpu, discrete| Output { name: name.into(), gpu, discrete, ..Output::default() };
        let expected = [
            output("eDP-1", Maker::Amd, false),
            output("DP-1", Maker::Amd, false),
            output("DP-7", Maker::Nvidia, true),
            output("DP-8", Maker::Amd, true),
        ];
        assert_eq!(outputs(&f.root()), expected);
        assert!(expected[0].is_internal() && !expected[1].is_internal());
    }

    #[test]
    fn a_screen_says_what_it_is() {
        let f = Fixture::new();
        f.set("/sys/class/drm/card1-DP-1/status", "connected");
        f.set("/sys/class/drm/card1-DP-1/modes", "2560x1440\n2560x1440\n1920x1080\n");
        let mut edid = vec![0; 128];
        edid[..8].copy_from_slice(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]);
        edid[90..95].copy_from_slice(&[0, 0, 0, 0xfe, 0]);
        edid[95..108].copy_from_slice(b"LP161WF1-SPF1");
        let path = f.root().path("/sys/class/drm/card1-DP-1/edid");
        let screen = || outputs(&f.root()).into_iter().find(|o| o.name == "DP-1").expect("the screen");
        let model = |edid: &[u8]| {
            fs::write(&path, edid).expect("write");
            screen().model
        };
        assert_eq!(model(&edid).as_deref(), Some("LP161WF1-SPF1"));
        edid[72..77].copy_from_slice(&[0, 0, 0, 0xfc, 0]);
        edid[77..90].copy_from_slice(b"MSI MP2412\n  ");
        assert_eq!(model(&edid).as_deref(), Some("MSI MP2412"));
        assert_eq!(model(&edid[..100]), None, "cut short");
        assert_eq!(model(b""), None);
        assert_eq!(screen().size, Some((2560, 1440)));
    }
}
