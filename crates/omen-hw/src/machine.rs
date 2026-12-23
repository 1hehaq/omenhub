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
    /// The GPU inside the processor.
    pub igpu: Option<String>,
    /// The NVIDIA GPU's name, which its driver keeps without waking it.
    pub gpu: Option<String>,
    pub kernel: String,
    pub os: String,
}

/// The board omenhub's firmware protocol was worked out on.
pub const SUPPORTED_BOARD: &str = "8BCD";

impl Machine {
    pub fn read(root: &Root) -> Machine {
        let dmi = |name: &str| text(&root.path(&format!("/sys/class/dmi/id/{name}"))).unwrap_or_default();
        let field = |file: &str, key: &str, separator: char| {
            let content = text(&root.path(file))?;
            let line = content.lines().find(|l| l.starts_with(key))?;
            Some(line.split_once(separator)?.1.trim().trim_matches('"').to_owned())
        };
        let processor = field("/proc/cpuinfo", "model name", ':').unwrap_or_default();
        Machine {
            vendor: dmi("sys_vendor"),
            product: dmi("product_name"),
            board: dmi("board_name"),
            bios: dmi("bios_version"),
            bios_date: iso_date(&dmi("bios_date")),
            cpu: short_cpu(&processor),
            igpu: processor.split_once(" w/ ").map(|(_, gpu)| gpu.trim_end_matches(" Graphics").to_owned()),
            gpu: root
                .list("/proc/driver/nvidia/gpus")
                .first()
                .and_then(|dir| text(&dir.join("information")))
                .and_then(|info| Some(short_gpu(info.lines().find_map(|l| l.strip_prefix("Model:"))?))),
            kernel: text(&root.path("/proc/sys/kernel/osrelease")).unwrap_or_default(),
            os: field("/etc/os-release", "PRETTY_NAME", '=').unwrap_or_default(),
        }
    }

    pub fn is_supported(&self) -> bool {
        self.vendor == "HP" && self.board == SUPPORTED_BOARD
    }
}

/// "AMD Ryzen 7 7840HS w/ Radeon 780M Graphics" is a "Ryzen 7 7840HS".
fn short_cpu(name: &str) -> String {
    let name = name.split(" w/ ").next().unwrap_or(name);
    name.trim_start_matches("AMD ").trim_end_matches(" Processor").to_owned()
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
        assert!(m.is_supported());
        assert_eq!(m.cpu, "Ryzen 7 7840HS");
        assert_eq!(m.gpu.as_deref(), Some("GeForce RTX 4050"));
        assert_eq!((m.bios.as_str(), m.bios_date.as_str()), ("F.25", "2024-07-23"));
        assert!(m.kernel.starts_with("7.3"));
        assert!(!m.os.is_empty() && !m.os.contains('"'));
    }

    #[test]
    fn a_bare_machine_is_unsupported_but_readable() {
        let m = Machine::read(&Root::at("/nonexistent"));
        assert_eq!(m, Machine::default());
        assert!(!m.is_supported());
    }
}
