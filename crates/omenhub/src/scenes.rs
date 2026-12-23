//! Named states for snapshots and tests: this laptop, as it was measured in a few situations.
//! Only with the feature `pictures`; the app that is installed shows nothing that was not read from
//! the machine.

use crate::app::App;

pub type Scene = (&'static str, fn(&mut App));

#[cfg(not(any(feature = "pictures", test)))]
pub const SCENES: &[Scene] = &[];

#[cfg(any(feature = "pictures", test))]
pub use sample::SCENES;

#[cfg(any(feature = "pictures", test))]
pub mod sample {
    use omen_core::{Caps, Effect, FanMode, FanState, Gpu, GpuSample, Lighting, Mux, Profile, Rgb, Settings, Status, Tuning};
    use omen_hw::{
        Adapter, Battery, Charge, Contact, Core, Delay, Igpu, Machine, Maker, Medium, Memory, Network, Output, Program, Rates, Sample,
        Temperatures, Wifi,
    };

    use super::{App, Scene};
    use crate::app::{Ask, Page, Service};
    use crate::desktop::Init;
    use crate::link::Absence;
    use crate::now::Now;
    use crate::screens::{Displays, Mode, Monitor, Screens, Way};

    pub const SCENES: &[Scene] = &[
        ("overview", |s| playing(s)),
        ("overview-idle", |s| idle(s)),
        ("overview-alone", |s| {
            idle(s);
            s.service = Service::Absent(Absence::Missing);
        }),
        ("overview-bare", |s| {
            idle(s);
            s.status.module = false;
            s.status.module_note = Some("The headers of the kernel 7.3.10 are not installed.".into());
            s.status.caps = Caps { profile: true, mux: true, ..Caps::default() };
        }),
        ("performance", |s| on(s, Page::Performance)),
        ("performance-plain", |s| {
            on(s, Page::Performance);
            plain(s);
        }),
        ("cooling", |s| on(s, Page::Cooling)),
        ("cooling-manual", by_hand),
        ("cooling-untried", |s| {
            on(s, Page::Cooling);
            untried(s);
        }),
        ("lighting", |s| on(s, Page::Lighting)),
        ("lighting-wave", moving),
        ("lighting-off", |s| {
            on(s, Page::Lighting);
            s.settings.lighting.on = false;
            s.status.lit = Some(false);
        }),
        ("lighting-untouched", |s| {
            on(s, Page::Lighting);
            s.settings.lighting.control = false;
            s.status.colors = Some(["ffffff", "fa8410", "fafa0f", "ff0000"].map(|c| c.parse().unwrap_or_default()));
        }),
        ("lighting-one-zone", |s| {
            on(s, Page::Lighting);
            s.settings.lighting.colors = [Rgb::new(0x30, 0x60, 0xff); 4];
            s.status.zones = Some(1);
        }),
        ("graphics", |s| on(s, Page::Graphics)),
        ("graphics-asking", |s| {
            on(s, Page::Graphics);
            s.asking = Some(Ask::Mux(Mux::Discrete));
        }),
        ("graphics-discrete", |s| {
            on(s, Page::Graphics);
            (s.status.mux, s.status.mux_next) = (Some(Mux::Discrete), Some(Mux::Hybrid));
            let outputs = s.displays.iter_mut().flat_map(|d| &mut d.outputs);
            outputs.filter(|o| o.is_internal()).for_each(|o| (o.gpu, o.discrete) = (Maker::Nvidia, true));
        }),
        ("display", |s| on(s, Page::Display)),
        ("display-elsewhere", |s| {
            on(s, Page::Display);
            s.displays.iter_mut().for_each(|d| d.screens = None);
        }),
        ("battery", |s| on(s, Page::Battery)),
        ("battery-plain", |s| {
            on(s, Page::Battery);
            plain(s);
        }),
        ("network", |s| on(s, Page::Network)),
        ("network-cable", |s| {
            on(s, Page::Network);
            let mut network = network();
            network.adapters.swap(0, 1);
            let [cable, wifi, ..] = &mut network.adapters[..] else { return };
            (cable.addresses, cable.router) = (std::mem::take(&mut wifi.addresses), wifi.router.take());
            (cable.contact, cable.speed, cable.received, cable.sent) = (Contact::Connected, Some(1000), 48_300_000_000, 2_140_000_000);
            (wifi.contact, wifi.wifi) = (Contact::None, None);
            (network.tunnel, network.delay) = (None, Some(Delay::Ms(0.42)));
            s.settings.wifi_saving = Some(false);
            s.meet(network);
        }),
        ("network-off", |s| {
            on(s, Page::Network);
            let mut network = Network { delay: None, tunnel: None, programs: vec![], ..network() };
            for adapter in &mut network.adapters {
                let contact = if adapter.medium == Medium::Wifi { Contact::Off } else { Contact::None };
                *adapter = Adapter { contact, wifi: None, addresses: vec![], router: None, ..adapter.clone() };
            }
            s.meet(network);
        }),
        ("settings", |s| on(s, Page::Settings)),
        ("settings-untried", |s| {
            on(s, Page::Settings);
            untried(s);
        }),
        ("settings-asking", |s| {
            on(s, Page::Settings);
            untried(s);
            s.asking = Some(Ask::Untested);
        }),
        ("settings-allowed", |s| {
            on(s, Page::Settings);
            untried(s);
            s.status.caps = Caps { fans: true, gpu_boost: true, charge: true, ..s.status.caps };
            s.settings.untested = true;
        }),
    ];

    /// On a laptop that nobody has tried omenhub on.
    fn untried(s: &mut App) {
        s.machine = Machine {
            product: "Victus by HP Gaming Laptop 15-fb1xxx".into(),
            board: "8C30".into(),
            cpu: "Ryzen 5 7535HS".into(),
            igpu: Some("Radeon 660M".into()),
            gpu: Some("GeForce RTX 2050".into()),
            ..machine()
        };
        s.status.caps = Caps { fans: false, cpu_limit: false, gpu_boost: false, charge: false, ..s.status.caps };
        s.status.untested = Caps { fans: true, gpu_boost: true, charge: true, ..Caps::default() };
        (s.status.fan_range, s.status.cpu_range) = (Some([2000, 5500]), None);
        s.status.fan_state = Some(FanState::Firmware);
        s.settings = Settings::default();
        s.settings.fit(&s.status);
    }

    /// On a laptop with the light and the fans, and without profiles and limits.
    fn plain(s: &mut App) {
        s.status.caps = Caps { lighting: true, fans: true, key: true, ..Caps::default() };
        (s.status.profile, s.status.cpu_range) = (None, None);
        s.settings = Settings::default();
    }

    fn on(s: &mut App, page: Page) {
        playing(s);
        s.page = page;
    }

    /// At home. The addresses are of the kinds that are set aside for private networks and for examples.
    fn network() -> Network {
        let ip = |s: &str| s.parse().unwrap_or(std::net::Ipv4Addr::LOCALHOST.into());
        let program = |name: &str, input, output| Program { name: name.into(), rates: Rates { input, output } };
        let wifi = Wifi {
            network: "Fernweh".into(),
            signal: Some(-58),
            frequency: Some(5220),
            width: Some(80),
            generation: Some(6),
            receives: Some(1200.9),
            sends: Some(1080.6),
        };
        let adapters = vec![
            Adapter {
                name: "wlan0".into(),
                medium: Medium::Wifi,
                model: Some("MT7922".into()),
                driver: Some("mt7921e".into()),
                contact: Contact::Connected,
                wifi: Some(wifi),
                saving: Some(true),
                hardware: Some("02:1a:7d:da:71:13".into()),
                addresses: vec![ip("192.168.1.23"), ip("2001:db8:4f2a:1c00:8d3e:52ff:fe07:6b91")],
                router: Some(ip("192.168.1.1")),
                received: 12_400_000_000,
                sent: 1_130_000_000,
                ..Adapter::default()
            },
            Adapter {
                name: "eno1".into(),
                model: Some("RTL8111/8168/8211/8411".into()),
                driver: Some("r8169".into()),
                hardware: Some("02:1a:7d:da:71:14".into()),
                ..Adapter::default()
            },
        ];
        Network {
            adapters,
            tunnel: Some("wg0".into()),
            name_servers: vec![ip("9.9.9.9"), ip("149.112.112.112")],
            delay: Some(Delay::Ms(1.7)),
            programs: vec![
                program("steam", 3_840_000.0, 61_000.0),
                program("firefox", 412_000.0, 38_500.0),
                program("discord", 21_400.0, 96_200.0),
                program("System services", 6_300.0, 2_100.0),
                program("thunderbird", 0.0, 0.0),
            ],
            rest: Some(Rates { input: 96_000.0, output: 71_000.0 }),
        }
    }

    /// Smooth and repeatable, for want of an hour of measurements.
    fn wave(t: f32, seed: f32) -> f32 {
        ((t * 0.21 + seed).sin() * 0.5 + (t * 0.057 + seed * 2.0).sin() * 0.35 + (t * 0.83 + seed).sin() * 0.15) * 0.5 + 0.5
    }

    fn machine() -> Machine {
        Machine {
            vendor: "HP".into(),
            product: "OMEN by HP Gaming Laptop 16-xd0xxx".into(),
            board: "8BCD".into(),
            bios: "F.25".into(),
            bios_date: "2024-07-23".into(),
            cpu: "Ryzen 7 7840HS".into(),
            igpu: Some("Radeon 780M".into()),
            gpu: Some("GeForce RTX 4050".into()),
            kernel: "7.3.10".into(),
            os: "Linux".into(),
        }
    }

    fn service(s: &mut App, profile: Profile, fan: FanState) {
        s.staged = true;
        s.machine = machine();
        s.service = Service::Here;
        s.status = Status {
            version: env!("CARGO_PKG_VERSION").into(),
            board: "8BCD".into(),
            module: true,
            caps: Caps { profile: true, fans: true, lighting: true, cpu_limit: true, gpu_boost: true, charge: true, mux: true, key: true },
            profile: Some(profile),
            fan_state: Some(fan),
            mux: Some(Mux::Hybrid),
            mux_next: Some(Mux::Hybrid),
            charge_held: Some(false),
            zones: Some(4),
            lit: Some(true),
            fan_range: Some([2000, 6200]),
            cpu_range: Some([30, 60]),
            ..Status::default()
        };
        s.settings = Settings::default();
        let colors = ["3060ff", "9030ff", "ff3090", "ff4020"].map(|c| c.parse().unwrap_or_default());
        s.settings.lighting = Lighting { control: true, colors, ..Lighting::default() };
        s.settings.tuning_mut(Profile::Performance).fan_mode = FanMode::Curve;
        s.settings.tuning_mut(Profile::Performance).cpu_limit = Some(55);
        s.settings.battery.limit = Some(80);
        s.accent = Some(Rgb::new(0xf3, 0x8d, 0x70));
        s.pick_zone(None);
        s.has_key = true;
        s.init = Some(Init::Systemd);
        s.at_boot = true;
        let output = |name: &str, model: &str| {
            Output { name: name.into(), gpu: Maker::Amd, discrete: false, model: Some(model.into()), size: Some((1920, 1080)) }
        };
        let outputs = vec![output("eDP-1", "LP161WF1-SPF1"), output("DP-1", "MSI MP2412")];
        let mode = |rate| Mode { width: 1920, height: 1080, rate };
        let monitors = vec![
            Monitor {
                name: "eDP-1".into(),
                model: "LG Display 0x076D".into(),
                mode: mode(165.0),
                scale: 1.0,
                vrr: true,
                modes: vec![mode(165.0), mode(60.0)],
            },
            Monitor {
                name: "DP-1".into(),
                model: "MSI MP2412".into(),
                mode: mode(85.0),
                scale: 1.0,
                modes: [100.0, 85.0, 75.0, 60.0, 50.0].map(mode).into(),
                ..Monitor::default()
            },
        ];
        s.displays = Some(Displays { screens: Some(Screens { way: Way::Wlr, monitors }), outputs });
    }

    fn sample(t: f32, busy: f32) -> Sample {
        let load = busy * (0.35 + 0.5 * wave(t, 0.3)) + 0.03;
        Sample {
            cpu_load: Some(load),
            cores: (0..16)
                .map(|i| Core {
                    core: i / 2,
                    load: (load * (0.55 + 0.9 * wave(t * 2.0, f32::from(i) * 1.7))).clamp(0.01, 1.0),
                    mhz: Some((1100.0 + 3900.0 * (0.2 + load) * wave(t, f32::from(i / 2))) as u16),
                })
                .collect(),
            cpu_temp: Some(44.0 + busy * (28.0 + 14.0 * wave(t * 0.6, 1.0))),
            package_watts: Some(6.0 + busy * (26.0 + 20.0 * wave(t, 0.3))),
            igpu: Some(Igpu { load: Some(0.08 + 0.1 * wave(t, 4.0)), mhz: Some(800), temp: Some(47.0) }),
            memory: Some(Memory {
                total: 15_995_000_000,
                used: (7.1e9 + 1.2e9 * f64::from(wave(t * 0.3, 2.0))) as u64,
                swap_total: 16_000_000_000,
                swap_used: 0,
            }),
            disk: Some(Rates { input: f64::from(3.0e7 * wave(t, 5.0).powi(4)), output: f64::from(1.4e7 * wave(t, 6.0).powi(3)) }),
            net: Some(Rates { input: f64::from(5.2e6 * wave(t, 7.0).powi(3)), output: f64::from(6.0e5 * wave(t, 8.0).powi(2)) }),
            battery: Some(Battery {
                percent: 78,
                charge: Charge::Charging,
                watts: Some(31.4 + 4.0 * wave(t * 0.4, 3.0)),
                volts: Some(16.4),
                energy: Some(49.4),
                energy_full: Some(63.3),
                energy_design: Some(83.0),
                cycles: None,
            }),
            on_ac: Some(true),
            temperatures: Temperatures { ssd: Some(43.0), wifi: Some(46.0), memory: vec![44.5, 45.0] },
        }
    }

    /// Fills the last ten minutes, second by second, through the same door as real readings.
    fn run(s: &mut App, now: impl Fn(f32) -> Now) {
        for t in 0..600u32 {
            let reading = now(t as f32);
            let row = reading.row(f64::from(t));
            s.now = reading;
            s.history.borrow_mut().push(row);
        }
        s.refresh();
        s.animate();
    }

    pub fn playing(s: &mut App) {
        service(s, Profile::Performance, FanState::Curve);
        run(s, |t| {
            let (sample, gpu_temp) = (sample(t, 1.0), 60.0 + 13.0 * wave(t * 0.5, 2.2));
            // As the service would run them, in the firmware's hundreds.
            let tuning = Tuning::builtin(Profile::Performance, 6200);
            let rpm = tuning.cpu_curve.rpm(sample.cpu_temp.unwrap_or(0.0)).max(tuning.gpu_curve.rpm(gpu_temp));
            let fan = rpm.div_ceil(100) * 100;
            Now {
                sample,
                fan_rpm: Some([fan, fan + 100]),
                fan_top: Some(6200),
                gpu: Gpu::Awake(GpuSample {
                    temp: Some(gpu_temp as u8),
                    load: Some((72.0 + 27.0 * wave(t, 2.0)) as u8),
                    watts: Some(58.0 + 34.0 * wave(t, 2.0)),
                    watt_limit: Some(110.0),
                    clock_mhz: Some((1850.0 + 520.0 * wave(t, 2.5)) as u16),
                    memory_used_mb: Some(3310),
                    memory_total_mb: Some(6141),
                }),
                chassis: Some([39, 41]),
                link: None,
                delay: Some(1.3 + 0.9 * wave(t * 3.0, 1.1) + 24.0 * wave(t * 1.3, 0.7).powi(14)),
            }
        });
        s.meet(network());
        s.status.fan_target = s.now.fan_rpm.map(|rpm| [rpm[0]; 2]);
    }

    /// The effect that moves, for a picture of it in between.
    fn moving(s: &mut App) {
        on(s, Page::Lighting);
        s.settings.lighting.effect = Effect::Wave;
    }

    fn by_hand(s: &mut App) {
        on(s, Page::Cooling);
        s.settings.tuning_mut(Profile::Performance).fan_mode = FanMode::Manual;
        s.status.fan_state = Some(FanState::HeatFloor);
    }

    pub fn idle(s: &mut App) {
        service(s, Profile::Balanced, FanState::Firmware);
        run(s, |t| Now {
            sample: sample(t, 0.06),
            fan_rpm: Some([0, 0]),
            fan_top: Some(6200),
            gpu: Gpu::Asleep,
            chassis: Some([33, 36]),
            ..Now::default()
        });
    }
}
