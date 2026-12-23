# Architecture

omenhub is four programs and a kernel module. Each has one job and as few rights as that job needs.

```
 your session                             root                                kernel
┌───────────────────────────┐  socket ┌──────────────────────────┐  /sys  ┌──────────────────────┐
│ omenhub    the window     │◄───────►│ omenhubd   the service   │◄──────►│ hp-wmi   (Linux's)   │
│   reads /proc and /sys    │         │   checks and applies     │        │   profile, graphics  │
│ omenctl    command line   │◄───────►│   fans, light, charging  │◄──────►│ omenhub  (this one)  │
└───────────────────────────┘         └────────────┬─────────────┘        │   everything else    │
                                                   │ pipe                 └──────────────────────┘
                                      ┌────────────▼─────────────┐
                                      │ helper, as nobody        │
                                      │   asks NVIDIA's library  │
                                      └──────────────────────────┘
```

| Part | Job | Lives in |
|---|---|---|
| `omen-core` | What settings, curves, colours and messages are, and what is valid. No input or output. | `crates/omen-core` |
| `omen-hw` | Reads sensors and writes controls. Can be pointed at a copy of `/sys` for tests. | `crates/omen-hw` |
| `omenhubd`, `omenctl` | The service and the command line. | `crates/omenhubd` |
| `omenhub` | The window, built with [Rune](https://github.com/anomalyco/rune) and OpenCode's theme. | `crates/omenhub` |
| the module | The firmware calls Linux does not offer. | `kernel/omenhub.c` |
| Rune | Draws the window. The only part that was not written for omenhub. | `rune` |

Everything it is built from lies in this repository, so a build needs Rust and a C compiler, and nothing
from the network. `rune/` holds the parts of Rune that are used, with not one source file changed, and
three small crates that those need. `tools/bring-rune.py` replaces them with a newer Rune. Our own crates
use nothing but Rust's standard library, and declare the few system calls it does not offer by hand.

While it runs, the window opens the libraries that every desktop has: the one for Wayland or the ones for
X11, `libxkbcommon`, `fontconfig` and the Vulkan driver. The service and `omenctl` need nothing beyond the C library and `libgcc`.

## Who does what

**The window needs no rights and is not needed.** It shows what `/proc` and `/sys` say, with or
without the service, and on the Network page what the kernel answers to the questions that `ip`, `iw`
and `ss` ask it, too. What you change goes to the service, which keeps it and carries it out whether
the window is open or not.

**The service is the only one that writes.** It listens on `/run/omenhub/omenhub.sock`. A client sends
the whole settings; the service checks them, stores them in `/var/lib/omenhub/settings`, applies them
and tells every client. The settings and the messages are lines of text and are described in
`crates/omen-core/src/settings.rs` and `wire.rs`.

**Whoever sits at the laptop may use it.** That is the rule Linux desktops have for the brightness of
the screen and the power modes, too, and it needs no group that some distributions do not have. From
elsewhere, over SSH for example, the administrators may (groups `wheel` and `sudo`), and whoever is in
the group `omenhub`. The service asks the kernel who has connected, logind's file about the seat who
is in front of the screen, and `/etc/group`. Everybody else is told that they may not, and nothing
more. `crates/omenhubd/src/access.rs` has the rule.

**The module only knows what is safe to ask.** Every value is checked again in the kernel. Speeds
below 2000 rpm or above what the BIOS names as the fans' top, power limits outside the range that HP
gave the model, and the battery modes that switch the laptop off cannot be expressed. It loads on HP's
OMEN and Victus laptops and nowhere else.

**What nobody has tried stays locked.** The module knows which controls work on which mainboard, and
names the others in the file `untested`. The service leaves those to the firmware until you allow them
in the settings, and gives everything back if you take that back. Reading is harmless and always
allowed. The lock sits in `crates/omen-hw/src/controls.rs`, which every write has to pass.

**The desktop is only asked.** Each kind of desktop has its own way to see and set its screens, and
`crates/omenhub/src/screens` speaks four of them. For the OMEN key the service reads that one input
device and tells a helper, `omenctl key`, which runs in your session and opens the window. Of several
helpers of one user only the newest is told, so that one press does one thing.

**The profile belongs to the kernel.** Eco, Balanced and Performance are Linux's own
`platform_profile`. Fn+P, `power-profiles-daemon`, your desktop and omenhub all change the same
thing, and omenhub follows whoever did it. What you set for fans, processor and graphics is kept for
each profile.

**The service has four rights of the administrator.** systemd takes the others from it, and the tests
run it with these and no more: to start and stop the helper as nobody, which takes three, and to tell a
Wi-Fi adapter whether it may sleep, for which Linux wants the right to change the network.
It opens no connection and listens to none but its own socket.

## Network

The page shows what is there and does not make anything faster. What the numbers mean:

| | |
|---|---|
| Signal | full from -50 dBm, where more does not help any more, and nothing at -100 dBm |
| Speed | what the adapter moves, which is counted by the kernel |
| Carries, receives, sends up to | what both ends of the cable or the radio have agreed on. Over Wi-Fi a transfer usually gets about half of it |
| Delay | how long the router takes to answer an echo request. The line behind the router is not in it |
| Programs | what the kernel counts for each TCP connection, added up for the program that holds it. It keeps no such account for UDP, so that is the rest |

Your own programs can be named without any rights. Those of others are "System services" and "Other
programs". The page asks every two seconds, and only while it is open.

## Fans

The service looks at the temperatures once a second and decides on one of three orders: let the
firmware do it, full speed, or two speeds. `crates/omenhubd/src/fan.rs` decides, without touching
anything, so that every rule is tested with a simulated clock. `drive.rs` carries it out.

| Rule | |
|---|---|
| Never below 2000 rpm | in the module, too |
| 85 °C and above, on either chip | at least 4500 rpm, or all that slower fans have, whatever the curve or you say |
| 95 °C for 10 seconds | full speed, until it has been below 85 °C for 30 seconds |
| No temperature three times in a row | back to the firmware, which has sensors of its own |
| A warm fan stands still for 10 seconds, or three writes fail | full speed and a warning |
| The service ends in any way | the firmware gets the fans |
| The laptop goes to sleep | the module gives them back first |

The second and third rule hold for Curve and Manual. In Automatic the firmware decides, and the
service only watches that the fans turn after it handed them over.

The firmware drops a speed after two minutes. The service repeats it every 30 seconds. So even if the
service is killed and nothing cleans up after it, the fans go back to the firmware by themselves.

Speeds rise at once. They fall after four seconds, by at most 300 rpm per second, so that the fans do
not go up and down with every little task.

## What it costs

A tool that watches the laptop should not be what keeps it busy.

- Nothing is read while nobody looks and no rule needs it. With automatic fans and a steady light the
  service wakes up every 25 seconds.
- The commands that stop every core for 2.7 ms are sent once at the start and after a change.
- The graphics chip is never woken. Its state is read without it, its driver is only asked while it is
  awake anyway, and the window is drawn by the other chip.
- Keyboard effects measure how long the firmware takes for a colour change. They spend about a
  twentieth of the time on it, and never send more than 30 changes a second.
- The window's charts are drawn once for each reading and are a picture in between. It draws 30 times a
  second while something moves, 15 while another window has the focus, at the display's own rate under
  your pointer, and not at all while it is hidden.

The numbers are in the [README](../README.md#what-it-costs).

## The kernel module and updates

A kernel module fits one kernel. `omenhub-module.service` builds it from `/usr/src/omenhub` when the
laptop starts with a kernel it has no module for, which takes a few seconds, and loads it. It keeps one
for each installed kernel.

If the laptop goes down within a minute after loading the module, the module is left out at the next
start. If it cannot be loaded, everything else works, and the window says why it is missing.

## Tests

| What | How | |
|---|---|---|
| Rules, settings, messages, sensors | against copied files and a simulated clock | `cargo test --workspace` |
| The window, worked by hand | `hands.rs` presses every control of every page and checks that all words fit, at every width | `cargo test -p omenhub` |
| How the window looks | pictures of every page in both themes | `cargo run -p omenhub --features pictures -- --snap page.png --scene cooling` |
| The module and the service together | in a virtual machine with this kernel, a copy of the firmware's behaviour, including its faults, and a Wi-Fi adapter made of nothing. The service has the rights there that its unit names | `make -C kernel test` |
| The module's loader | with the system's commands replaced | `packaging/test-load-module` |
| Your desktop's screens | asks the desktop you are on, changes nothing | `cargo test -p omenhub this_ -- --ignored --nocapture` |
| The laptop | by hand, in rising order of risk | [hardware-checklist.md](hardware-checklist.md) |

The virtual machine needs `qemu` and `acpica`. It changes nothing on the laptop.
