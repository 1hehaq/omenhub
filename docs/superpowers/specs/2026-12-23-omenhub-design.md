# omenhub design

Date: 2026-12-23. Target machine: OMEN by HP Gaming Laptop 16-xd0xxx, board `8BCD`, BIOS F.25,
Ryzen 7 7840HS, RTX 4050 Laptop, Omarchy 4.6 (Arch), kernel 7.3, Hyprland on Wayland.

## Intent

HP ships OMEN Gaming Hub (OGH) for Windows only. On Linux the same laptop has no panel for its
performance modes, fans, keyboard lighting, power limits or graphics switch. omenhub is that
panel: one desktop app, built from scratch on [Rune](https://github.com/anomalyco/rune), in the
design language of OpenCode Desktop, showing live data from the machine and controlling
everything OGH controls that the hardware lets Linux reach.

The owner's words that shape every decision:

- "it should not depend on any thirdparty libraries for the omen16 APIs or things, you should
  build it from scratch into this app"
- "live statistics and all things must be made in high quality dynamic components not fake
  graphs or line graphs for just adjustment"
- "must be very optimized at the final version"
- "never crash my system :)"

## Goals

1. Every OGH hardware feature this board supports: performance modes, fan auto/max/manual/curve,
   CPU power limit, GPU power boost, four-zone keyboard lighting with effects, graphics switch.
2. Features OGH lacks but the firmware or Linux offers: battery charge limit, refresh-rate
   switch, AC/battery automation, keyboard colour from the desktop theme, a command-line client.
3. Live telemetry from the real sensors, with history that can be inspected.
4. Settings keep working with the window closed and after a reboot or a sleep.
5. Nothing omenhub does can leave the machine in an unsafe thermal state, including when omenhub
   itself is killed.

## Non-goals

- Undervolting, SMU tuning, fan-table replacement and any embedded-controller access. The
  register maps in circulation are known not to fit `8BCD`.
- OGH's cloud parts and what is not about the laptop: OMEN AI, rewards, games library, network
  booster, and the "Optimizer", which ends Windows background programs.
- Boards other than `8BCD` for anything our kernel module does. Features that come from the
  in-tree `hp-wmi` driver work wherever that driver offers them.

## Anti-goals

- Decorative charts. A chart exists only where the reader learns something from it, and every
  plotted value comes from a sensor read.
- Waking the NVIDIA GPU to show its temperature. The dGPU sleeps in D3cold on this laptop, and an
  app that keeps it awake costs more battery than all its features save.

## Approaches considered

| Approach | Trade-off | Verdict |
|---|---|---|
| Use the in-tree `hp-wmi` driver only | No new kernel code, but no keyboard RGB, no CPU limit, no GPU boost, no charge limit | Too little: lighting is a headline request |
| Generic `acpi_call` module plus userspace AML calls | Everything reachable, but it is third-party and lets any root process run any firmware method | Rejected on both the owner's rule and safety |
| Patch `hp-wmi` itself and ship the fork | One driver, but it must be rebased on every kernel and replaces a working in-tree driver | Rejected: fragile |
| **Own small module beside `hp-wmi`** | A few hundred lines that expose only the missing features, validated in the kernel | **Chosen** |

For the process split, one privileged GUI was rejected (a root GUI on Wayland is wrong and the
settings would stop when it closes). A root service plus an unprivileged app was chosen.

## Architecture

```
 user session                              root                                kernel
┌──────────────────────────┐  unix    ┌──────────────────────────┐  sysfs  ┌───────────────────────┐
│ omenhub    (Rune app)    │ socket   │ omenhubd (service)       │◄───────►│ hp-wmi (in-tree)      │
│  reads /proc and /sys    │◄────────►│  validates and applies   │         │  profile, MUX         │
│ omenctl    (CLI)         │          │  fan engine + guard      │◄───────►│ omenhub (ours, GPL-2) │
└──────────────────────────┘          │  lighting effects        │         │  RGB, limits, charge  │
                                      │  charge limiter          │         │  fans                 │
                                      └──────────────────────────┘         └───────────────────────┘
```

| Unit | Responsibility | Depends on |
|---|---|---|
| `crates/omen-core` | Domain types, validation, curve and effect maths, text format, wire protocol. No I/O. | std |
| `crates/omen-hw` | Reads sensors, writes controls. Every path hangs off an injectable root for tests. | std, `omen-core` |
| `crates/omenhubd` | The service and `omenctl`. | std, `omen-core`, `omen-hw` |
| `crates/omenhub` | The Rune app. | Rune, `omen-core`, `omen-hw` |
| `kernel/` | The `omenhub` module. | kernel API |

No crate outside Rune is used anywhere. libc calls the standard library lacks (`dlopen`,
`getsockopt`) go through our own `extern "C"` declarations.

The app is useful without the service: monitoring needs no privileges. Controls that need the
service or the module are shown disabled with the reason and the fix, never hidden.

## Kernel module `omenhub`

Binds only when DMI says `HP` + board `8BCD` and the HP BIOS WMI GUID
`5FB7F034-2C63-45E9-BE91-3D44E2C707E4` exists. Each feature is probed with a read-only query
first, and its attribute exists only when the firmware answered.

Under `/sys/devices/platform/omenhub/`:

| Attribute | Access | Format | Kernel-side validation |
|---|---|---|---|
| `fan_speed` | ro | `<cpu> <gpu>` in rpm | one firmware call; the in-tree driver needs two |
| `fan_control` | rw | `<cpu> <gpu>` in rpm, `max`, `firmware <profile>` or `software <profile>` | 2000 rpm up to the top of the BIOS fan table; no way to say 0 |
| `zone_colors` | rw | four `RRGGBB` words: right, centre, left, WASD | exactly four, hex |
| `cpu_power_limit` | rw | watts, `0` = firmware default | `0` or 30–60, the range OGH itself sends on this board |
| `gpu_power` | rw | `<ctgp> <ppab>`, each `0` or `1` | keeps the dState and temperature bytes as read |
| `charge_mode` | rw | `auto` or `inhibit` | only those two; ship and discharge modes cannot be expressed |
| `temperatures` | ro | `<ir> <ambient>` in °C | |

Plus one LED class device, `omenhub::kbd_backlight`, brightness 0–100. Its name is what
`brightnessctl`, UPower and Omarchy's keyboard-brightness keys look for. Brightness 0 turns the
backlight off; other values scale the zone colours, because the firmware only knows on and off.

Rules: one mutex around every firmware call; input never shorter than four bytes (this firmware
aborts on an empty one); output buffers length-checked; colour writes are read-modify-write of
the 128-byte table; no module parameter can widen what is accepted; no EC, port or MSR access.

### Why fans do not go through `hp-wmi`

The in-tree driver has `pwm1` and `pwm1_enable`, and omenhub leaves them alone:

- Its automatic mode writes the level pair `{0, 0}`. Measured on a sibling board, 0 means *off*:
  the fans stood still for minutes until the firmware's own curve came back.
- In manual mode it repeats the last speed every 90 s for as long as the kernel runs. If the
  service died at 2000 rpm, 2000 rpm it would stay.
- Its conversion from pwm to level rounds down twice, so most speeds land 100 rpm low.

The firmware forgets a speed it was given 120 s after the last request. The service repeats its
request every 30 s, so a service that hangs or dies loses the fans to the firmware without anyone
having to notice. Handing back on purpose uses the firmware's own "fans by BIOS" flag, as OGH does.

## Service `omenhubd`

- Runs as root under systemd with a watchdog. Socket `/run/omenhub/omenhub.sock`, mode 0660,
  group `wheel`.
- Holds one `Settings` document, persisted atomically in `/var/lib/omenhub/settings`. Clients
  send whole documents; the service validates, stores, applies, and pushes state back.
- Performance settings (fan mode and curve, CPU limit, GPU boost) are stored **per profile**, as
  in OGH. Switching profile, from the app, the CLI, Fn+P or `power-profiles-daemon`, applies that
  profile's set. The service follows `platform_profile`; it does not fight other writers.

### Fan engine

| Mode | What it does |
|---|---|
| Auto | The firmware's own control. The default everywhere. |
| Curve | Two curves from temperature to rpm, one for each chip, linear between points. Both fans run at the faster of the two, because they share their heat pipes. |
| Manual | Fixed rpm per fan. |
| Max | The firmware's full-speed switch. |

Safety rules, enforced in the service whatever the client sends. Rules 2 and 3 are for curve and
manual: in Auto the firmware decides, and Max has nothing above it.

1. **Floor 2000 rpm.** Level 0 can stop the fans, so nothing in omenhub can write it.
2. **Heat overrides quiet.** From 85 °C on either chip, curve and manual modes run at least 4500 rpm.
3. **Guard.** 95 °C for 10 s forces Max until both chips stay under 85 °C for 30 s.
4. **Blind means firmware.** After three failed temperature reads the fans go back to the
   firmware, which has sensors of its own, with a visible alert.
5. **Stopped means Max.** A fan reading 0 rpm for 10 s, or three failed writes, asks for full
   speed and raises an alert. This also holds in Auto: a hand-back is watched, not trusted.
6. **Leaving is safe.** Exit, crash, watchdog kill and sleep all hand back to the firmware: the
   service itself, `ExecStopPost=` after it, and the kernel module when the laptop goes to sleep
   or the module is removed. The speed written last is never a low one, because the firmware can
   return to it for minutes. The profile's own graphics switches are put back too: `hp-wmi` reads
   the profile from them when it loads.

Temperatures use the median of three samples. Speed rises at once and falls at most 300 rpm per
second after a 4 s hold, so the fans do not hunt.

### Lighting

Effects run in the service: static, breathing, colour cycle, wave and temperature. The firmware's
animation call has no effect on this board. The frame rate is set from the measured cost of one
colour write, at most 30 per second, and a static effect writes once.

### Battery

Charging stops at the limit (50–95 %) and resumes 5 % below it, using the firmware's inhibit
switch. With the limit off, or the service stopped, the switch returns to `auto`. Only when the
laptop is switched off with a limit set does it stay, so that the limit holds while it is off.

### NVIDIA telemetry

NVML is opened with our own `dlopen` binding only while
`/sys/bus/pci/devices/…/power/runtime_status` reads `active`. It runs in a helper process, as
nobody when the service starts it: the library is 30 MB, closed, and can hang with its driver, and
none of that belongs in a root service. After five idle samples the helper ends and the service
waits 20 s before the next look, so the GPU can fall asleep. The app gets GPU data from the service
and polls it itself only when the service is absent, so two pollers never keep the GPU awake
between them.

Drawing must not wake it either. The Vulkan loader asks every driver, so the app tells it to leave
NVIDIA's alone while another chip drives a screen.

## App

### Look

OpenCode Desktop's theme crate (`rune-theme-opencode`) as is: its tokens, Inter and IBM Plex
Mono, 13 pt text, near-black frame, 8 pt inset bordered panel, grouped setting rows with a title,
a muted description and the control on the right. The Rune revision is the one OpenCode Desktop
ships. The official OMEN diamond marks the app; OMEN red is reserved for heat, alerts and the
Performance mode, never for decoration.

### Pages

| Page | Content |
|---|---|
| Overview | Performance mode switch; CPU, GPU, fan and power gauges; temperature and load history |
| Performance | Mode cards, CPU power limit, GPU boost, per-core load and clock grid, power history |
| Cooling | Fan mode, rotors turning at the real measured speed, curve editor with the live operating point on it, manual speeds, guard state |
| Lighting | A drawn keyboard showing the four zones in their real colours, effect, colours, brightness, speed, theme match |
| Graphics | Which GPU drives the display, switch with restart notice, dGPU state and live load |
| Display | Refresh rate per monitor through Hyprland's socket, panel facts |
| Battery | Charge limit, health, cycle count, power flow history, AC/battery automation |
| Settings | OMEN key, appearance, units, component status, versions, about |

### Behaviour

- Sampling runs on a worker thread at 1 Hz and stops while the window is hidden.
- Moving parts (gauges, rotors, chart scroll) update through Rune's live values without
  rebuilding the view.
- Every chart has a hover readout; every control has a keyboard path and an accessible name.
- Dangerous or disruptive actions (graphics switch) need a confirming dialog that says what will
  happen.

### Budgets

| Measure | Limit | Measured |
|---|---|---|
| App CPU at rest on Overview | under 2 % of one core | 4.4 %, and 2.8 % beside another window. Missed: the fans turn all the time, and each picture costs Rune 0.9 ms |
| App CPU while hidden | 0 % | 0 % |
| Service CPU, auto fans, static light | under 0.3 % of one core | under 0.1 % |
| Service resident memory | under 8 MB | 3.4 MB |
| App start to first frame | under 400 ms | 30 ms |

## Verification

1. Unit tests for all of `omen-core`, and the service's engines against fake hardware with a
   simulated clock.
2. `omen-hw` against fixture trees copied from this laptop.
3. The kernel module in QEMU against an ACPI table that emulates the `8BCD` firmware, including
   its refusals and its abort on empty input, before it is ever loaded on the laptop.
4. Headless snapshots of every page in dark and light.
5. On the laptop, in rising order of risk: reads, lighting, profile, fans with a watcher (first of
   all what a hand-back really does on this board), limits,
   charge switch. The graphics switch is only read; using it stays the owner's decision.

## Left to the builder

Exact component geometry, icon drawing, chart windows, and the split of files inside each crate.
