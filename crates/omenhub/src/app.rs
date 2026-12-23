//! The window and its state.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use omen_core::wire::{self, Report, Request};
use omen_core::{CPU_RANGE, Effect, FAN_RANGE, Gpu, Lighting, Mux, Profile, Rgb, Settings, Status, Zone, frame, is_animated};
use omen_hw::{Charge, Delay, Machine, Network, NetworkWatch, Root, outputs};
use rune::{AppSpec, Cx, El, KeyEvent, PrewarmEffects, Tx, Waker, col, row};
use rune_kit::shell::{PaneState, Sidebar, SidebarRow, SidebarToggle, SplitView, Toolbar};
use rune_kit::{ColorInputState, ControlSize, CopyButtonState, Hsv, Kit, SelectState};
use rune_theme_opencode::icons as ic;

use crate::desktop::{self, Init};
use crate::feed::{Feed, Reading};
use crate::history::{History, Series};
use crate::link::{Absence, Link, News, Outbox};
use crate::lookout::Lookout;
use crate::now::{Now, Readouts};
use crate::prefs::Prefs;
use crate::screens::{self, Displays};
use crate::theme::{Heat, Look, PAGE_TITLE};
use crate::ui::chart::{Chart, Ink};
use crate::ui::cores::Cores;
use crate::ui::curve::Editor;
use crate::ui::flows::Flows;
use crate::ui::keyboard::Keyboard;
use crate::ui::rotor::Rotor;
use crate::ui::tile::Spark;
use crate::{icons, pages};

/// The sidebar's width, and the least and the most it can be dragged to.
pub const SIDEBAR: (f32, f32, f32) = (232.0, 180.0, 340.0);
pub const SIZE: (f32, f32) = (1180.0, 780.0);
pub const MIN_SIZE: (f32, f32) = (880.0, 600.0);
/// The least a page gets: what the usual sidebar leaves of the smallest window.
const PANEL_MIN: f32 = MIN_SIZE.0 - SIDEBAR.0 - FRAME_INSET;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Overview,
    Performance,
    Cooling,
    Lighting,
    Graphics,
    Display,
    Battery,
    Network,
    Settings,
}

impl Page {
    pub const ALL: [Page; 9] = [
        Page::Overview,
        Page::Performance,
        Page::Cooling,
        Page::Lighting,
        Page::Graphics,
        Page::Display,
        Page::Battery,
        Page::Network,
        Page::Settings,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Page::Overview => "Overview",
            Page::Performance => "Performance",
            Page::Cooling => "Cooling",
            Page::Lighting => "Lighting",
            Page::Graphics => "Graphics",
            Page::Display => "Display",
            Page::Battery => "Battery",
            Page::Network => "Network",
            Page::Settings => "Settings",
        }
    }

    fn icon(self) -> &'static rune::Icon {
        match self {
            Page::Overview => &icons::GAUGE,
            Page::Performance => &icons::BOLT,
            Page::Cooling => &icons::FAN,
            Page::Lighting => &icons::LIGHTS,
            Page::Graphics => &icons::GRAPHICS,
            Page::Display => &ic::MONITOR,
            Page::Battery => &icons::BATTERY,
            Page::Network => &icons::NETWORK,
            Page::Settings => &ic::SETTINGS_GEAR,
        }
    }
}

/// Whether there is a service to ask for things.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Service {
    /// Nothing heard yet, or not everything.
    #[default]
    Calling,
    Here,
    Absent(Absence),
}

/// What the user is asked before it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Another wiring from the next start on.
    Mux(Mux),
    /// Using what nobody has tried on this model.
    Untested,
}

/// What decides how the pages are built, apart from what the user does. Everything else that
/// changes with a reading goes through live handles.
#[derive(Clone, Debug, Default, PartialEq)]
struct Outline {
    service: Service,
    /// Without the numbers in it.
    status: Status,
    heats: [Heat; 2],
    battery: Option<Charge>,
    on_ac: Option<bool>,
}

/// Around the panel that holds the page.
const FRAME_INSET: f32 = 8.0;
/// Between two looks at the screens, and at the network.
const SCREENS_EVERY: Duration = Duration::from_secs(3);
const NETWORK_EVERY: Duration = Duration::from_secs(2);
/// Between two pictures of a moving light.
const FRAME: Duration = Duration::from_millis(42);

/// Which chart is which, in [`App::sparks`].
pub const MEMORY: usize = 0;
pub const DISK: usize = 1;
pub const NETWORK: usize = 2;

/// How something that a button started came out, and why if it failed.
type Outcome = Result<(), String>;

pub struct App {
    pub page: Page,
    pub sidebar: PaneState,
    pub prefs: Prefs,
    pub machine: Machine,
    pub now: Now,
    pub history: Rc<RefCell<History>>,
    pub readouts: Readouts,
    pub charts: [Chart; 7],
    pub rotors: [Rotor; 2],
    pub cores: Cores,
    pub sparks: [Spark; 3],
    pub editor: Editor,
    pub keyboard: Keyboard,
    /// The lighting zone being coloured; without one, all of them.
    pub zone: Option<Zone>,
    /// What the colour picker shows. Kept apart from the colour itself, which forgets the hue
    /// of a grey.
    pub hsv: Hsv,
    /// The same colour, as it is typed.
    pub typed: ColorInputState,
    /// The accent colour of the desktop, where it has one.
    pub accent: Option<Rgb>,
    /// `None` until somebody has looked.
    pub displays: Option<Displays>,
    pub network: Option<Network>,
    pub flows: Flows,
    /// Whether the OMEN key opens this window.
    pub has_key: bool,
    /// What starts the service here, or `None` if there is none.
    pub init: Option<Init>,
    /// Whether it does so with the laptop.
    pub at_boot: bool,
    /// The question that is open.
    pub asking: Option<Ask>,
    /// Whether the menus of this page are open, by their keys. See `pages::menu`.
    pub menus: BTreeMap<String, SelectState>,
    /// What the buttons that copy something say, by their keys. See `pages::copy_button`.
    pub copies: BTreeMap<String, CopyButtonState>,
    /// Something started by a button is still running.
    pub busy: bool,
    pub service: Service,
    /// Whether this connection has told the settings.
    told: bool,
    pub status: Status,
    pub settings: Settings,
    /// Why the last request was refused, until it is dismissed.
    pub trouble: Option<String>,
    /// Shows a scene, and so neither reads the machine nor changes anything on it.
    pub staged: bool,
    outline: Outline,
    /// A hand is on a control, so its value here is newer than the service's.
    editing: bool,
    /// The effect the drawn keyboard runs, and since when.
    effect: (Effect, u8, Instant),
    outbox: Outbox,
    visible: bool,
    feed: Feed,
    look: Lookout<Displays>,
    network_look: Lookout<Network>,
    link: Link,
    readings: Option<Receiver<Reading>>,
    news: Option<Receiver<News>>,
    jobs: (Sender<Outcome>, Receiver<Outcome>),
    wake: Option<Waker>,
    epoch: Instant,
}

impl App {
    pub fn new(machine: Machine, prefs: Prefs) -> App {
        let history = Rc::new(RefCell::new(History::default()));
        let spark = |lines, top| Spark::new(&history, lines, top);
        App {
            page: Page::default(),
            sidebar: PaneState::new(SIDEBAR.0).range(SIDEBAR.1, SIDEBAR.2).with_width(prefs.sidebar),
            prefs,
            machine,
            now: Now::default(),
            readouts: Readouts::default(),
            charts: Chart::all(&history),
            rotors: Default::default(),
            cores: Cores::default(),
            sparks: [
                spark(&[(Series::Memory, Ink::Third)], Some(1.0)),
                spark(&[(Series::DiskRead, Ink::Muted), (Series::DiskWrite, Ink::Third)], None),
                spark(&[(Series::NetDown, Ink::Muted), (Series::NetUp, Ink::Third)], None),
            ],
            editor: Editor::new(&history),
            history,
            keyboard: Keyboard::default(),
            zone: None,
            hsv: Hsv::new(0.0, 1.0, 1.0),
            typed: ColorInputState::new(Hsv::new(0.0, 1.0, 1.0)),
            accent: None,
            displays: None,
            network: None,
            flows: Flows::default(),
            has_key: false,
            init: None,
            at_boot: false,
            asking: None,
            menus: BTreeMap::new(),
            copies: BTreeMap::new(),
            busy: false,
            service: Service::default(),
            told: false,
            status: Status::default(),
            settings: Settings::default(),
            trouble: None,
            staged: false,
            outline: Outline::default(),
            editing: false,
            effect: (Effect::Static, 0, Instant::now()),
            outbox: Outbox::default(),
            visible: false,
            feed: Feed::default(),
            look: Lookout::default(),
            network_look: Lookout::default(),
            link: Link::default(),
            readings: None,
            news: None,
            jobs: channel(),
            wake: None,
            epoch: Instant::now(),
        }
    }

    /// Starts reading and listening.
    fn start(&mut self, wake: Waker) {
        if self.staged {
            return;
        }
        self.wake = Some(wake.clone());
        self.look_around();
        self.look = Lookout::start("screens", SCREENS_EVERY, wake.clone(), {
            let mut way = None;
            move || {
                let screens = screens::read(way);
                way = screens.as_ref().map(|s| s.way);
                Displays { screens, outputs: outputs(&Root::default()) }
            }
        });
        self.network_look = Lookout::start("network", NETWORK_EVERY, wake.clone(), {
            let mut watch = NetworkWatch::new(Root::default());
            move || watch.look(Instant::now())
        });
        let (tx, rx) = channel();
        self.readings = Some(rx);
        self.feed = Feed::start(tx, wake.clone());
        let (tx, rx) = channel();
        self.news = Some(rx);
        self.link = Link::start(PathBuf::from(wire::SOCKET), tx, wake);
        self.show(true);
    }

    fn show(&mut self, visible: bool) {
        self.visible = visible;
        self.feed.run(visible);
        self.link.run(visible);
        self.attend();
    }

    /// Has only that looked at which the page shows.
    fn attend(&mut self) {
        self.look.want(self.visible && matches!(self.page, Page::Graphics | Page::Display));
        self.network_look.want(self.shows_network());
        if !self.shows_network() {
            // It would be drawn on as if somebody still measured it.
            self.now.delay = None;
        }
    }

    fn shows_network(&self) -> bool {
        self.visible && self.page == Page::Network
    }

    /// Takes in a look at the network.
    pub fn meet(&mut self, network: Network) {
        self.now.link = pages::network::link(&network);
        self.now.delay = match network.delay {
            Some(Delay::Ms(ms)) => Some(ms),
            _ => None,
        };
        self.flows.follow(pages::network::flows(&network));
        self.network = Some(network);
        self.readouts.refresh(&self.now, self.prefs.degrees);
    }

    /// Opens a page.
    pub fn open(&mut self, page: Page) {
        self.page = page;
        self.menus.clear();
        self.copies.clear();
        self.look_around();
        self.attend();
    }

    /// Reads what only changes when somebody sets it elsewhere.
    fn look_around(&mut self) {
        if self.staged {
            return;
        }
        let system = Path::new("/");
        self.init = Init::find(system);
        match self.page {
            Page::Lighting => self.accent = accent(),
            Page::Settings => {
                self.at_boot = self.init.is_some_and(|init| init.at_boot(system));
                self.has_key = desktop::has_key();
            }
            _ => {}
        }
    }

    /// Whether the OMEN key is to open this window.
    pub fn set_key(&mut self, on: bool) {
        self.has_key = on;
        if !on {
            // The helper that runs ends when somebody else speaks up.
            self.outbox.put(Request::Key(false));
            self.flush();
        }
        self.run(move || desktop::set_key(on));
    }

    /// Does something slow without holding up the window. What goes wrong is shown.
    pub fn run(&mut self, job: impl FnOnce() -> Result<(), String> + Send + 'static) {
        self.busy = true;
        if self.staged {
            return;
        }
        let (done, wake) = (self.jobs.0.clone(), self.wake.clone());
        thread::spawn(move || {
            // Nobody listens any more once the window is gone.
            let _ = done.send(job());
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    /// Lights the drawn keyboard as the real one is lit now. How long until its next frame, if
    /// it moves.
    pub fn animate(&mut self) -> Option<Duration> {
        let light = self.light();
        if !self.status.caps.lighting {
            self.keyboard.show(Default::default(), 0.0);
            return None;
        }
        if (self.effect.0, self.effect.1) != (light.effect, light.speed) {
            self.effect = (light.effect, light.speed, Instant::now());
        }
        let colors = frame(&light, self.effect.2.elapsed().as_secs_f64(), self.now.sample.cpu_temp.unwrap_or(0.0));
        self.keyboard.show(colors, f32::from(light.level()) / 100.0);
        (is_animated(light.effect) && light.level() > 0).then_some(FRAME)
    }

    /// Takes in everything that arrived. True if the page has to be built again for it.
    fn catch_up(&mut self, tx: &mut Tx) -> bool {
        let news: Vec<News> = self.news.iter().flat_map(|r| r.try_iter()).collect();
        let readings: Vec<Reading> = self.readings.iter().flat_map(|r| r.try_iter()).collect();
        let mut rebuild = false;
        for n in news {
            rebuild |= self.hear(n);
        }
        for r in readings {
            rebuild |= self.read(r);
        }
        if let Some(displays) = self.look.news() {
            self.displays = Some(displays);
            rebuild = true;
        }
        // One that was on its way when the page was left comes too late.
        if let Some(network) = self.network_look.news().filter(|_| self.shows_network()) {
            self.meet(network);
            rebuild = true;
        }
        for copied in self.copies.values_mut() {
            rebuild |= copied.poll(tx.clock());
        }
        while let Ok(result) = self.jobs.1.try_recv() {
            self.busy = false;
            self.trouble = result.err().or(self.trouble.take());
            self.look_around();
            self.look.again();
            rebuild = true;
        }
        if self.page == Page::Lighting
            && let Some(next) = self.animate()
        {
            tx.wake_after(next);
        }
        let outline = self.outline();
        if self.outline != outline {
            self.outline = outline;
            rebuild = true;
        }
        rebuild
    }

    pub fn hear(&mut self, news: News) -> bool {
        match news {
            News::Connected => {
                self.service = Service::Calling;
                self.told = false;
                self.outbox.connected();
                self.feed.alone(false);
            }
            News::Lost(absence) => {
                self.service = Service::Absent(absence);
                self.editing = false;
                self.status = Status::default();
                self.now.chassis = None;
                self.feed.alone(true);
            }
            News::Report(Report::Settings(settings)) => {
                self.told = true;
                // While something of ours is on its way, theirs is the older one.
                if !self.outbox.is_ahead() && !self.editing && self.settings != settings {
                    self.settings = settings;
                    self.show_color();
                    return true;
                }
            }
            News::Report(Report::Status(status)) => {
                // Not without the settings: a change sends all of them, so it has to start from the
                // saved ones.
                if self.told {
                    self.service = Service::Here;
                }
                self.now.fan_rpm = status.fan_rpm;
                self.now.fan_top = status.fan_range.map(|r| r[1]);
                self.now.gpu = status.gpu;
                self.now.chassis = status.chassis;
                self.status = status;
            }
            News::Report(Report::Done(result)) => {
                self.outbox.answered();
                if let Err(why) = result {
                    self.trouble = Some(why);
                    // What the page shows did not happen.
                    self.outbox.put(Request::Watch);
                }
                self.flush();
                return self.trouble.is_some();
            }
            // For the helper that waits for the key.
            News::Report(Report::Key | Report::Bye | Report::Forbidden) => {}
        }
        false
    }

    pub fn read(&mut self, reading: Reading) -> bool {
        if self.service != Service::Here {
            self.now.fan_rpm = reading.fan_rpm;
            self.now.gpu = reading.gpu;
            self.status.profile = reading.profile;
        }
        self.now.sample = reading.sample;
        // Some processors tell only the administrator what they draw.
        let watts = &mut self.now.sample.package_watts;
        *watts = watts.or(self.status.cpu_watts);
        let at = reading.at.map_or(0.0, |at| at.saturating_duration_since(self.epoch).as_secs_f64());
        let row = self.now.row(at);
        self.history.borrow_mut().push(row);
        self.refresh()
    }

    /// Puts what is known on the screen. True if the page has to be built again for it.
    pub fn refresh(&mut self) -> bool {
        self.readouts.refresh(&self.now, self.prefs.degrees);
        let mut rebuild = self.cores.refresh(&self.now.sample.cores);
        for chart in &self.charts {
            rebuild |= chart.refresh(self.prefs.range, self.prefs.degrees);
        }
        for spark in &self.sparks {
            spark.refresh();
        }
        self.editor.refresh();
        let rpm = self.now.fan_rpm.unwrap_or_default();
        for (rotor, rpm) in self.rotors.iter_mut().zip(rpm) {
            rebuild |= rotor.follow(rpm);
        }
        rebuild
    }

    fn outline(&self) -> Outline {
        let gpu = match self.now.gpu {
            Gpu::Awake(_) => Gpu::Awake(Default::default()),
            other => other,
        };
        Outline {
            service: self.service,
            status: Status { gpu, fan_rpm: None, fan_target: None, chassis: None, cpu_watts: None, ..self.status.clone() },
            heats: [self.now.cpu_heat(), self.now.gpu_heat()],
            battery: self.now.sample.battery.map(|b| b.charge),
            on_ac: self.now.sample.on_ac,
        }
    }

    /// Changes what the service keeps, here at once and there as soon as it listens.
    pub fn change(&mut self, f: impl FnOnce(&mut Settings)) {
        self.edit(f);
        self.commit();
    }

    /// Changes it here only, while a hand is still on the control.
    pub fn edit(&mut self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings);
        self.editing = true;
        self.show_color();
    }

    /// Tells the service what was edited.
    pub fn commit(&mut self) {
        self.editing = false;
        self.ask(Request::Apply(self.settings.clone()));
    }

    /// The keyboard's light, whoever lit it.
    pub fn light(&self) -> Lighting {
        self.settings.light_now(&self.status)
    }

    /// Changes the light. From then on it is omenhub's.
    pub fn change_light(&mut self, f: impl FnOnce(&mut Lighting)) {
        let mut light = self.light();
        f(&mut light);
        light.control = true;
        self.change(|settings| settings.lighting = light);
    }

    /// Goes on colouring another zone, from the colour it has.
    pub fn pick_zone(&mut self, zone: Option<Zone>) {
        self.zone = zone;
        self.show_color();
    }

    /// Lets the colour picker show the colour of its zone, whoever set it. If it does already it is
    /// left alone, because it knows a hue that black and grey have none of.
    fn show_color(&mut self) {
        let color = pages::zone_color(&self.light(), self.zone);
        let color = [color.r, color.g, color.b];
        if self.hsv.to_srgb8() != color {
            self.hsv = Hsv::from_srgb8(color).keep_hue(self.hsv);
            self.typed.sync(self.hsv);
        }
    }

    pub fn on_battery(&self) -> bool {
        self.now.sample.on_ac == Some(false)
    }

    pub fn battery_is_low(&self) -> bool {
        self.now.sample.battery.is_some_and(|b| b.charge == Charge::Discharging && b.percent <= 15)
    }

    pub fn ask(&mut self, request: Request) {
        if self.service == Service::Here {
            self.outbox.put(request);
            self.flush();
        }
    }

    fn flush(&mut self) {
        if let Some(request) = self.outbox.next() {
            self.link.send(&request);
        }
    }

    pub fn change_prefs(&mut self, f: impl FnOnce(&mut Prefs)) {
        f(&mut self.prefs);
        if !self.staged {
            self.prefs.save();
        }
        self.refresh();
    }

    /// The profile whose settings the pages show and change: the one that is running.
    pub fn profile(&self) -> Profile {
        self.status.active_profile()
    }

    /// The speeds the fans can be set to, in rpm. It is a guess until the service has told.
    pub fn fan_range(&self) -> [u16; 2] {
        self.status.fan_range.unwrap_or(FAN_RANGE)
    }

    /// The limits the processor can be given, in watts. It is a guess until the service has told.
    pub fn cpu_range(&self) -> [u8; 2] {
        self.status.cpu_range.unwrap_or(CPU_RANGE)
    }
}

pub fn spec() -> AppSpec<App> {
    let init = || App::new(Machine::read(&Root::default()), Prefs::load());
    AppSpec {
        min_size: Some(MIN_SIZE),
        scenes: crate::scenes::SCENES,
        fonts: rune_theme_opencode::FONTS,
        families: rune_theme_opencode::FAMILIES,
        setup: Some(|s, wake| s.start(wake)),
        poll: Some(|s, _, tx| s.catch_up(tx)),
        on_key: Some(on_key),
        ..AppSpec::new("omenhub", SIZE, init, view)
    }
}

pub fn window() -> rune::App<App> {
    rune::App::new(spec())
        .app_id(crate::ID)
        .on_visibility(|s, visible, _| s.show(visible))
        // The fans turn all the time. Under the pointer everything runs at the display's own rate.
        .ambient_fps(crate::ui::rotor::FPS)
        .unfocused_fps(crate::ui::rotor::FPS_ASIDE)
        .frame_latency(1)
        .prewarm_effects(PrewarmEffects::NONE)
        .release_gpu_when_minimized(Duration::from_secs(30))
        .trim_c_heap_at_rest(true)
}

fn on_key(s: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.is_command('b') {
        s.sidebar.toggle();
        return true;
    }
    if event.is_command('q') || event.is_command('w') {
        tx.quit();
        return true;
    }
    if event.is_command(',') {
        s.open(Page::Settings);
        return true;
    }
    for (page, digit) in Page::ALL.into_iter().zip('1'..='9') {
        if event.is_command(digit) {
            s.open(page);
            return true;
        }
    }
    false
}

/// The colour that the desktop paints its own controls with, if the user can choose one there.
fn accent() -> Option<Rgb> {
    let accent = rune::system_accent();
    let [r, g, b] = Hsv::from_color(accent.accent(false)).to_srgb8();
    (accent != rune::SystemAccent::DEFAULT).then_some(Rgb::new(r, g, b))
}

fn view(s: &App, cx: &mut Cx<App>) -> El {
    let look = Look::of(s.prefs.appearance.is_dark(cx.system_dark()));
    let k = look.k;
    cx.foreground(k.c.text_base);
    cx.focus_ring(2.0, 2.0, k.c.border_focus);
    cx.help_look(rune_kit::TooltipStyle::from_kit(k, rune_kit::TooltipAppearance::Compact).help_look());
    let across = cx.window_width();
    let pane = fitted(s.sidebar, across);
    // The open sidebar takes the place of the frame on its side.
    let start = if pane.is_open() { pane.width() } else { FRAME_INSET };
    let panel = across - start - FRAME_INSET;

    let mut overlays = Vec::new();
    let page = pages::view(s, look, panel, &mut overlays);
    let title = rune::text(s.page.title()).key("title").font(PAGE_TITLE).color(k.c.text_base).role("heading").pl(16.0);
    let toolbar = Toolbar::new().leading(title).label(s.page.title()).trailing(pages::toolbar(s, look, panel));
    let toggle = SidebarToggle::new().size(ControlSize::Large).past_lights(16.0).edge(18.0).gap(4.0).in_header();
    let window = SplitView::new(page)
        .sidebar(
            &pane,
            move |s: &mut App| {
                // A hand on its edge takes hold of what is shown.
                s.sidebar = fitted(s.sidebar, across);
                &mut s.sidebar
            },
            sidebar(s, k),
        )
        .on_sidebar_width_change(|s: &mut App, width| s.change_prefs(|p| p.sidebar = width))
        .toolbar(toolbar)
        .titlebar_inset(cx.titlebar_inset())
        .frame_inset(FRAME_INSET)
        .toolbar_in_panel()
        .sidebar_padding(18.0, 10.0)
        .sidebar_toggle(toggle)
        .reduced_motion(cx.is_reduced_motion())
        .build(k);
    rune_kit::root(window, overlays)
}

/// The sidebar in a window this wide: it gives way before the page gets too narrow for what is on it.
fn fitted(pane: PaneState, across: f32) -> PaneState {
    let most = (across - PANEL_MIN - FRAME_INSET).clamp(SIDEBAR.1, SIDEBAR.2);
    pane.range(SIDEBAR.1, most).with_width(pane.width())
}

fn sidebar(s: &App, k: &Kit) -> El {
    let entry = |page: Page| {
        SidebarRow::new(page.title())
            .icon(page.icon())
            .height(32.0)
            .selected(s.page == page)
            .on_select(move |s: &mut App, _| s.open(page))
            .build(k)
            .key(page.title())
    };
    let (last, main) = Page::ALL.split_last().unwrap_or((&Page::Settings, &[]));
    let bar = Sidebar::new().label("Pages").inset(0.0).header_gap(4.0).header_padding(0.0, 12.0).row_gap(2.0);
    main.iter().fold(bar.header(brand(k)), |bar, &page| bar.child(entry(page))).footer(entry(*last)).build(k)
}

/// Beside the button that closes the sidebar, in the band where a title bar would be.
fn brand(k: &Kit) -> El {
    row()
        .key("brand")
        .h(36.0)
        .mt(-42.0)
        .px(8.0)
        .gap(9.0)
        .center_y()
        .child(rune::icon(&icons::OMEN, 20.0))
        .child(col().child(rune::text("omenhub").font(k.ty.body_medium).color(k.c.text_base)))
}

#[cfg(test)]
mod tests {
    use omen_core::{Lighting, Rgb};

    use super::*;

    const GREEN: Rgb = Rgb::new(0x20, 0xc0, 0x40);

    /// The first words of every connection.
    fn connected() -> App {
        let mut s = App::new(Machine::default(), Prefs::default());
        s.hear(News::Connected);
        s.hear(News::Report(Report::Done(Ok(()))));
        s
    }

    /// Everything is known.
    fn served(settings: Settings) -> App {
        let mut s = connected();
        s.hear(News::Report(Report::Settings(settings)));
        s.hear(News::Report(Report::Status(Status { profile: Some(Profile::Eco), ..Status::default() })));
        s
    }

    fn lit(color: Rgb) -> Settings {
        Settings { lighting: Lighting { control: true, colors: [color; 4], ..Lighting::default() }, ..Settings::default() }
    }

    fn picked(s: &App) -> Rgb {
        let [r, g, b] = s.hsv.to_srgb8();
        Rgb::new(r, g, b)
    }

    /// Tests and pictures press buttons too, on machines that are none of their business.
    #[test]
    fn a_window_that_shows_a_scene_changes_nothing_outside_itself() {
        let mut s = served(Settings::default());
        s.staged = true;
        let outside = || (crate::prefs::path().map(std::fs::read), desktop::has_key());
        let before = format!("{:?}", outside());

        s.change_prefs(|p| p.sidebar = 333.0);
        assert_eq!(s.prefs.sidebar, 333.0);
        let on = !s.has_key;
        s.set_key(on);
        assert_eq!(s.has_key, on, "the switch itself moves");
        s.run(|| Err("It ran.".into()));
        assert!(s.busy);
        assert!(s.jobs.1.recv_timeout(Duration::from_millis(100)).is_err());
        assert_eq!(format!("{:?}", outside()), before);
    }

    #[test]
    fn the_colour_picker_shows_the_colour_the_keyboard_has() {
        let mut s = served(lit(GREEN));
        assert_eq!(picked(&s), GREEN, "from the service");
        s.change(|settings| settings.lighting = Lighting::default());
        assert_eq!(picked(&s), Lighting::default().colors[Zone::Left as usize], "from a ready-made set");
    }

    #[test]
    fn the_colour_picker_remembers_the_hue_that_black_forgets() {
        let mut s = connected();
        let dark = Hsv::new(120.0, 1.0, 0.0);
        s.hsv = dark;
        s.change(|settings| *settings = lit(Rgb::new(0, 0, 0)));
        assert_eq!(s.hsv, dark);
    }

    #[test]
    fn nothing_can_be_changed_before_the_saved_settings_are_known() {
        let mut s = connected();
        assert_ne!(s.service, Service::Here, "a change now would replace them all with the defaults");
        s.hear(News::Report(Report::Settings(lit(GREEN))));
        s.hear(News::Report(Report::Status(Status { module: true, ..Status::default() })));
        assert_eq!(s.service, Service::Here);
        s.change(|settings| settings.battery.limit = Some(80));
        assert_eq!(s.settings.lighting, lit(GREEN).lighting);
    }

    #[test]
    fn the_service_reads_the_power_that_the_window_may_not() {
        let mut s = served(Settings::default());
        let outline = s.outline();
        s.hear(News::Report(Report::Status(Status { cpu_watts: Some(31.5), ..s.status.clone() })));
        assert_eq!(s.outline(), outline, "a number that changes every second does not build the page again");
        s.read(Reading::default());
        assert_eq!(s.now.sample.package_watts, Some(31.5));
        let sample = omen_hw::Sample { package_watts: Some(12.0), ..Default::default() };
        s.read(Reading { sample, ..Reading::default() });
        assert_eq!(s.now.sample.package_watts, Some(12.0), "what it reads itself is newer");
    }

    #[test]
    fn nothing_is_said_to_be_missing_before_the_status_is_known() {
        let mut s = connected();
        s.hear(News::Report(Report::Settings(Settings::default())));
        assert_ne!(s.service, Service::Here, "the page would say that there is no module");
    }

    #[test]
    fn after_a_refusal_the_window_asks_how_things_really_are() {
        let mut s = served(Settings::default());
        s.ask(Request::Profile(Profile::Performance));
        assert!(s.hear(News::Report(Report::Done(Err("no".into())))), "the page says so");
        assert!(s.outbox.is_ahead(), "nothing was asked");
    }

    #[test]
    fn a_drag_that_the_service_did_not_survive_is_forgotten() {
        let mut s = served(lit(GREEN));
        s.edit(|settings| settings.battery.limit = Some(70));
        s.hear(News::Lost(Absence::Stopped));
        s.hear(News::Connected);
        s.hear(News::Report(Report::Done(Ok(()))));
        s.hear(News::Report(Report::Settings(lit(GREEN))));
        assert_eq!(s.settings, lit(GREEN), "the next change would send the rest of it");
    }

    #[test]
    fn what_a_hand_is_moving_does_not_jump_back() {
        let mut s = served(Settings::default());
        s.edit(|settings| *settings = lit(GREEN));
        assert!(!s.hear(News::Report(Report::Settings(Settings::default()))));
        assert_eq!(s.settings, lit(GREEN));
        s.commit();
        assert!(!s.hear(News::Report(Report::Settings(Settings::default()))), "it is still on its way");
        assert_eq!(s.settings, lit(GREEN));
    }
}
