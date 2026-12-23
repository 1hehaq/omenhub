//! Tells the graphics chip that sits next to the processor from the one inside it.

use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use crate::sys::{Root, text};

const NVIDIA: &str = "0x10de";
const AMD: &str = "0x1002";

/// Where distributions keep the names of all PCI devices, if they have them.
const NAMES: [&str; 3] = ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids", "/usr/share/pci.ids"];

/// Whether the display device behind this directory is a chip of its own.
pub(crate) fn is_discrete(device: &Path) -> bool {
    match text(&device.join("vendor")).as_deref() {
        Some(NVIDIA) => true,
        // Only one inside a processor measures the voltage of the memory controller next to it.
        Some(AMD) => sensors(device).is_some_and(|dir| !dir.join("in1_label").exists()),
        _ => false,
    }
}

/// The sensors that a device's driver passes on to the kernel. NVIDIA's own driver has none.
pub(crate) fn sensors(device: &Path) -> Option<PathBuf> {
    Some(fs::read_dir(device.join("hwmon")).ok()?.next()?.ok()?.path())
}

/// The PCI device of the graphics chip next to the processor.
pub(crate) fn discrete(root: &Root) -> Option<PathBuf> {
    displays(root).find(|device| is_discrete(device))
}

/// The PCI device of the one inside it.
pub(crate) fn integrated(root: &Root) -> Option<PathBuf> {
    displays(root).find(|device| !is_discrete(device))
}

fn displays(root: &Root) -> impl Iterator<Item = PathBuf> + use<> {
    let class = |device: &PathBuf| text(&device.join("class")).is_some_and(|class| class.starts_with("0x03"));
    root.list("/sys/bus/pci/devices").into_iter().filter(class)
}

/// The name a chip is sold by, for drivers that do not know it.
pub(crate) fn name(root: &Root, device: &Path) -> Option<String> {
    let line = listed(root, device)?;
    // "AD107M [GeForce RTX 4050 Max-Q / Mobile]"
    let known = line.split_once('[').and_then(|(_, rest)| rest.split_once(']')).map(|(name, _)| name.to_owned());
    Some(known.unwrap_or(line))
}

/// How a PCI device is listed.
pub(crate) fn listed(root: &Root, device: &Path) -> Option<String> {
    let id = |file: &str| text(&device.join(file))?.strip_prefix("0x").map(str::to_owned);
    let (vendor, device) = (id("vendor")?, id("device")?);
    let list = NAMES.iter().find_map(|path| File::open(root.path(path)).ok())?;
    // A vendor stands at the start of a line, its devices follow after a tab each.
    let mut lines = BufReader::new(list).lines().map_while(Result::ok).skip_while(|line| !line.starts_with(&vendor)).skip(1);
    let found = lines.by_ref().take_while(|line| line.starts_with(['\t', '#']));
    let line = found.into_iter().find_map(|line| line.strip_prefix('\t')?.strip_prefix(&device).map(str::to_owned))?;
    Some(line.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;

    const CHIP: &str = "/sys/bus/pci/devices/0000:03:00.0";

    #[test]
    fn a_radeon_next_to_the_processor_is_not_taken_for_the_one_inside() {
        let f = Fixture::new();
        f.remove("/sys/bus/pci/devices/0000:01:00.0");
        assert_eq!(discrete(&f.root()), None, "the processor's own is not one");
        assert_eq!(integrated(&f.root()), Some(f.root().path("/sys/bus/pci/devices/0000:05:00.0")));
        f.set("/sys/bus/pci/devices/0000:05:00.0/hwmon/hwmon4/in1_label", "vddnb");
        f.set(&format!("{CHIP}/vendor"), AMD);
        f.set(&format!("{CHIP}/class"), "0x038000");
        assert_eq!(discrete(&f.root()), None, "its driver is not there yet");
        f.set(&format!("{CHIP}/hwmon/hwmon3/name"), "amdgpu");
        assert_eq!(discrete(&f.root()), Some(f.root().path(CHIP)));
        assert_eq!(integrated(&f.root()), Some(f.root().path("/sys/bus/pci/devices/0000:05:00.0")));
    }

    #[test]
    fn names_come_from_the_list_of_pci_devices() {
        let f = Fixture::new();
        let device = f.root().path("/sys/bus/pci/devices/0000:01:00.0");
        assert_eq!(name(&f.root(), &device), None, "there is no list");
        let id = |file: &str| text(&device.join(file)).expect("an id")[2..].to_owned();
        let list = format!(
            "# a comment\n0ffe  Somebody\n\t{0}  Not this one\n{1}  Its maker\n\t0008  NV1\n\t\t1043 0c60  A laptop\n\t{0}  AD107M [GeForce RTX 4050 Max-Q / Mobile]\n{0}  Somebody else\n",
            id("device"),
            id("vendor"),
        );
        f.set("/usr/share/misc/pci.ids", &list);
        assert_eq!(name(&f.root(), &device).as_deref(), Some("GeForce RTX 4050 Max-Q / Mobile"));
        f.set("/usr/share/hwdata/pci.ids", &format!("{}  Its maker\n\t{}  Plain name\n", id("vendor"), id("device")));
        assert_eq!(name(&f.root(), &device).as_deref(), Some("Plain name"));
        f.set("/usr/share/hwdata/pci.ids", &format!("{}  Its maker\n0ffe  Somebody\n\t{}  Wrong\n", id("vendor"), id("device")));
        assert_eq!(name(&f.root(), &device), None);
    }
}
