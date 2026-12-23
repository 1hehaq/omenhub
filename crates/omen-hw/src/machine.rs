use std::path::PathBuf;

use crate::chips;
use crate::sys::{Root, text};

/// What the machine is. None of this changes while it runs, so it is read once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Machine {
    pub vendor: String,
    pub product: String,
    /// The board's four-character code. Firmware features follow this, not the product name.
    pub board: String,
    pub bios: String,
    /// `YYYY-MM-DD`
    pub bios_date: String,
    pub cpu: String,
    /// The GPU inside the processor, and the one next to it. Neither is woken for its name.
    pub igpu: Option<String>,
    pub gpu: Option<String>,
    pub kernel: String,
    pub os: String,
}

impl Machine {
    pub fn read(root: &Root) -> Machine {
        let dmi = |name: &str| text(&root.path(&format!("/sys/class/dmi/id/{name}"))).unwrap_or_default();
        let field = |file: &str, key: &str, separator: char| {
            let content = text(&root.path(file))?;
            let line = content.lines().find(|l| l.starts_with(key))?;
            Some(line.split_once(separator)?.1.trim().trim_matches('"').to_owned())
        };
        let processor = field("/proc/cpuinfo", "model name", ':').unwrap_or_default();
        let nvidias_own = || {
            let info = text(&root.list("/proc/driver/nvidia/gpus").first()?.join("information"))?;
            Some(short_gpu(info.lines().find_map(|l| l.strip_prefix("Model:"))?))
        };
        let listed = |device: Option<PathBuf>| chips::name(root, &device?);
        Machine {
            vendor: dmi("sys_vendor"),
            product: dmi("product_name"),
            board: dmi("board_name"),
            bios: dmi("bios_version"),
            bios_date: iso_date(&dmi("bios_date")),
            cpu: short_cpu(&processor),
            igpu: inner_gpu(&processor).or_else(|| listed(chips::integrated(root))),
            gpu: nvidias_own().or_else(|| listed(chips::discrete(root))),
            kernel: text(&root.path("/proc/sys/kernel/osrelease")).unwrap_or_default(),
            os: field("/etc/os-release", "PRETTY_NAME", '=').unwrap_or_default(),
        }
    }
}

/// "AMD Ryzen 7 7840HS w/ Radeon 780M Graphics" is a "Ryzen 7 7840HS", and
/// "13th Gen Intel(R) Core(TM) i7-13700HX" is a "Core i7-13700HX".
fn short_cpu(name: &str) -> String {
    let name = name.replace("(R)", "").replace("(TM)", "");
    let name = [" w/ ", " with ", " @ "].iter().fold(name.as_str(), |name, end| name.split(end).next().unwrap_or(name));
    let name = name.split_once("Intel ").map_or(name, |(_, name)| name);
    name.trim_start_matches("AMD ").trim_end_matches(" Processor").trim_end_matches(" CPU").to_owned()
}

/// The graphics that AMD names along with the processor: "Radeon 780M", or just "Radeon Graphics".
fn inner_gpu(processor: &str) -> Option<String> {
    let (_, gpu) = processor.split_once(" w/ ").or_else(|| processor.split_once(" with "))?;
    let short = gpu.trim_end_matches(" Graphics");
    Some(if short.contains(' ') { short } else { gpu }.to_owned())
}

/// "NVIDIA GeForce RTX 4050 Laptop GPU" is a "GeForce RTX 4050".
fn short_gpu(name: &str) -> String {
    name.trim().trim_start_matches("NVIDIA ").trim_end_matches(" Laptop GPU").to_owned()
}

/// Firmware writes dates as `MM/DD/YYYY`.
fn iso_date(date: &str) -> String {
    match date.split('/').collect::<Vec<_>>()[..] {
        [month, day, year] => format!("{year}-{month}-{day}"),
        _ => date.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;

    #[test]
    fn the_laptop() {
        let f = Fixture::new();
        f.set("/proc/driver/nvidia/gpus/0000:01:00.0/information", "Model: \t\t NVIDIA GeForce RTX 4050 Laptop GPU\nIRQ:   \t\t 49\n");
        let m = Machine::read(&f.root());
        assert_eq!((m.vendor.as_str(), m.board.as_str()), ("HP", "8BCD"));
        assert_eq!((m.cpu.as_str(), m.igpu.as_deref()), ("Ryzen 7 7840HS", Some("Radeon 780M")));
        assert_eq!(m.gpu.as_deref(), Some("GeForce RTX 4050"));
        assert_eq!((m.bios.as_str(), m.bios_date.as_str()), ("F.25", "2024-07-23"));
        assert!(m.kernel.starts_with("7.3"));
        assert!(!m.os.is_empty() && !m.os.contains('"'));
    }

    #[test]
    fn processors_go_by_the_name_people_use() {
        for (long, short, gpu) in [
            ("AMD Ryzen 9 7940HX", "Ryzen 9 7940HX", None),
            ("AMD Ryzen 7 5800H with Radeon Graphics", "Ryzen 7 5800H", Some("Radeon Graphics")),
            ("AMD Ryzen AI 9 HX 370 w/ Radeon 890M", "Ryzen AI 9 HX 370", Some("Radeon 890M")),
            ("AMD Ryzen 5 7535HS Processor", "Ryzen 5 7535HS", None),
            ("13th Gen Intel(R) Core(TM) i7-13700HX", "Core i7-13700HX", None),
            ("Intel(R) Core(TM) i7-10750H CPU @ 2.60GHz", "Core i7-10750H", None),
            ("Intel(R) Core(TM) Ultra 9 275HX", "Core Ultra 9 275HX", None),
        ] {
            assert_eq!((short_cpu(long).as_str(), inner_gpu(long).as_deref()), (short, gpu));
        }
    }

    #[test]
    fn a_bare_machine_can_be_read() {
        assert_eq!(Machine::read(&Root::at("/nonexistent")), Machine::default());
    }
}
