<p align="center">
  <img src="crates/omenhub/assets/omen.svg" width="96" alt="">
</p>
<h1 align="center">omenhub</h1>
<p align="center">A control panel for HP OMEN and Victus laptops on Linux.</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="docs/images/overview-light.png">
    <img src="docs/images/overview-dark.png" width="900" alt="The Overview page: temperature, load and power of processor and graphics, both fans, the battery, and their history">
  </picture>
</p>

HP makes OMEN Gaming Hub for Windows only. omenhub does its job on Linux: performance modes, fans,
keyboard lighting, power limits and the graphics switch, with live readings from the laptop's own
sensors. It is written from scratch, down to the kernel module that talks to the firmware, and needs
no other OMEN tool.

*The pictures here show sample readings, so that every page has something on it. The app itself only
shows what it measured.*

## What it does

| | OMEN Gaming Hub | omenhub |
|---|---|---|
| Eco, Balanced, Performance | ✓ | ✓, in step with Fn+P and your desktop's own power menu |
| Fans | Auto, Max, Manual | Automatic, Curve, Manual, Maximum, for each mode |
| Processor power limit | ✓ | for each mode, where HP's own range is known |
| Graphics power boost | ✓ | ✓, for each mode |
| Keyboard zones and effects | ✓ | Still, Breathing, Cycle, Wave, Heat |
| Graphics switch | ✓ | Hybrid or Discrete only, after a restart |
| Readings | ✓ | the same and more, with a history of up to an hour |
| Battery charge limit | – | 50 to 95 % |
| Refresh rate | – | for each monitor, on [most desktops](#on-your-desktop) |
| Modes for charger and battery | – | ✓ |
| Network | a "booster" | signal, speed, delay to the router, which program uses it, addresses, Wi-Fi power saving |
| Command line | – | `omenctl` |

Not here, on purpose: the network booster, which holds programs back and makes no connection faster,
the background program killer, game library, rewards and OMEN AI, which are not about the laptop, and
undervolting, which can crash it.

<p align="center"><img src="docs/images/cooling-dark.png" width="900" alt="The Cooling page: both fans, the four ways to control them, and the curve editor with the current temperature on it"></p>
<p align="center"><img src="docs/images/lighting-dark.png" width="900" alt="The Lighting page: the keyboard with its four zones in their colours, the effects, and a colour picker"></p>
<p align="center"><img src="docs/images/network-dark.png" width="900" alt="The Network page: the signal, the speed and the delay to the router over time, the programs that use the connection, and the addresses"></p>

## Will it work on my laptop?

If it is an OMEN or a Victus, it should. How much of it works depends on the mainboard. This prints yours:

```bash
cat /sys/class/dmi/id/product_name /sys/class/dmi/id/board_name
```

| Mainboard | Modes, readings, keyboard | Fans, graphics power | Charge limit | Processor limit |
|---|---|---|---|---|
| **8BCD**, the OMEN 16-xd0xxx it was built on | ✓ | ✓ | ✓ | 30 to 60 W |
| 25 others that Linux's own driver controls the same way: 8902 8A3D 8A44 8A4D 8B2F 8BA9 8BAA 8BAB 8BB3 8BBE 8BC2 8BCA 8BD4 8BD5 8C76 8C77 8C78 8C99 8C9C 8D26 8D41 8D87 8D88 8DD6 8E35 | ✓ | ✓ | when you allow it | – |
| any other OMEN or Victus | ✓ | when you allow it | when you allow it | – |

omenhub itself has only run on the first of these so far. A ✓ on the others comes from Linux's own
driver, which sends them the same commands. *When you allow it* means that nobody is known to have tried
it there: the firmware keeps it until you say so under *Settings → Use untried controls*. Either way,
please [tell how it went](https://github.com/1hehaq/omenhub/issues/new/choose), so that the next one
knows.

Keyboards with one light for each key are driven over USB, not by the firmware, and are not supported.
On a laptop from another maker omenhub only shows readings.

omenhub is for Linux 6.1 or newer on a 64-bit processor from Intel or AMD. HP's own app takes care of
Windows, and other systems have no driver that omenhub could ask.

## Install

Take the package for your distribution from the [latest release](https://github.com/1hehaq/omenhub/releases/latest):

| Distribution | In the folder with the download |
|---|---|
| Debian 12, Ubuntu 22.04, Mint 21, Pop!_OS and newer | `sudo apt install ./omenhub_*_amd64.deb` |
| Fedora, Nobara, Bazzite and relatives | `sudo dnf install ./omenhub-*.rpm`, or `rpm-ostree install ./omenhub-*.rpm` where the system is read-only |
| openSUSE | `sudo zypper install --allow-unsigned-rpm ./omenhub-*.rpm` |
| Arch Linux, Manjaro, EndeavourOS and relatives | get this repository, then `cd packaging && makepkg -si` |
| any other with glibc 2.34 or newer | unpack `omenhub-*-x86_64.tar.gz`, then `sudo make install` in its folder |

Or build it yourself, with Rust 1.99 or newer. Everything omenhub is made of is in this repository, so
that downloads nothing:

```bash
make && sudo make install
```

**The kernel module is built on your laptop** when the service starts, for the kernel that runs. That
takes `gcc`, `make` and the headers of your kernel. If something is missing, the window names the
package. With Secure Boot the module is signed there, too, and
[you may have to make the key known once](docs/troubleshooting.md#secure-boot).

**Then open omenhub and press *Start service*.** The service is what controls the laptop; the window only
asks it to. Look around, and when everything is as it should be, switch on *Settings → Start with the
laptop*. Until then, any restart gives you the laptop as it was. The same by hand:

| | Start it now | Start it with the laptop |
|---|---|---|
| systemd | `sudo systemctl start omenhubd` | `sudo systemctl enable omenhubd` |
| OpenRC | `sudo rc-service omenhubd start` | `sudo rc-update add omenhubd` |
| runit | `sudo ln -s /etc/sv/omenhubd /var/service` | the same |
| anything else | as root, `/usr/local/libexec/omenhub/load-module`, then `omenhubd` | the same two in its start script |

`make install` finds out which one you have. `make install INIT=openrc` tells it.

**To remove it,** use your package manager, or `sudo make uninstall`. Both give the fans and the battery
back to the firmware first.

omenhub was built and tried on Arch Linux with systemd. The packages for the others are installed and
started by [a machine](.github/workflows/release.yml) before each release, but not on a laptop, and nobody
has tried OpenRC, runit and NixOS yet. If it does not work on yours, please
[say so](https://github.com/1hehaq/omenhub/issues).

## What keeps the laptop safe

- **The fans cannot be stopped.** Nothing in omenhub can ask for less than 2000 rpm.
- **Heat wins.** From 85 °C on either chip the fans run at 4500 rpm or more, whatever you set. After
  ten seconds at 95 °C they run at full speed until the laptop has cooled down.
- **A crash is harmless.** The firmware forgets a speed after two minutes, and the service has to
  repeat it. If omenhub dies, the fans go back to the firmware, first by a clean-up that systemd runs,
  and without that by themselves.
- **Only known commands.** The module checks every value again and has no way to say anything else. What
  nobody has tried on a model stays locked until you allow it. It never touches the embedded controller,
  processor registers or voltages.
- **A way out.** If the laptop goes down soon after loading the module, the next start leaves it out.
  `omenhub=off` on the kernel command line leaves out everything.
- **Nothing leaves it.** omenhub asks no server for anything and reports to nobody. All it ever sends is
  a short question to your own router, every two seconds while the Network page is open, to see how long
  the answer takes.

How and why is in [docs/architecture.md](docs/architecture.md).

## The command line

```text
omenctl                          what the laptop is doing
omenctl json                     the same for a status bar
omenctl profile performance
omenctl fan curve                or auto, max, or a speed such as 3500
omenctl cpu 45                   watts, or default
omenctl light static 00c0ff ffffff 3d7bff 6a4cff   left, WASD, centre, right
omenctl charge 80                percent, or off
omenctl wifi-saving off          or on, or system
omenctl key COMMAND              run a command when the OMEN key is pressed
```

`omenctl --help` lists the rest.

## On your desktop

omenhub looks the same everywhere and needs no particular desktop. These parts ask yours:

- **The OMEN key** opens omenhub once you switch that on under *Settings*. A small helper then waits for
  the key, and your desktop starts it at every login from `~/.config/autostart`. A window manager that
  starts nothing from there needs the line `omenctl key omenhub` in its own start file.
- **Refresh rates** can be set wherever the desktop lets other programs do that:

  | | |
  |---|---|
  | GNOME, Cinnamon | asks you whether to keep the change |
  | KDE Plasma | keeps it |
  | Hyprland, Sway, COSMIC, niri, labwc, Wayfire, river | until you log out |
  | X11 with any window manager | until you log out |
  | others on Wayland | shown, but not set |

- **The accent colour** you chose in your desktop is one of the ready-made colours for the keyboard.
- **Power modes** are the kernel's own, so the menu of your desktop, Fn+P and omenhub always agree. If
  your desktop remembers a mode for the charger and one for the battery, omenhub leaves that to it until
  you choose one under *Battery*, *Profile by power source*. From then on yours counts.

If your desktop runs a script when its theme changes, the keyboard can follow with one line in it:
`omenctl light static 3d7bff`.

## What it costs

Measured on a 16-xd0xxx, in per cent of one of the sixteen processor threads:

| | Processor | Memory |
|---|---|---|
| Window in use, on the Overview | 4.4 % | 64 MB, 16 of them its own |
| Window beside another one | 2.8 % | |
| Window hidden | 0 % | |
| Service, fans automatic and light still | under 0.1 % | 3.4 MB |

The first picture is there 30 ms after the start. The discrete graphics chip stays asleep all the
time: omenhub never wakes it, neither to read it nor to draw. The Network page looks around every two
seconds while it is open, which takes 2 ms.

## Working on it

```bash
cargo test --workspace
```

| | |
|---|---|
| `make check` | lints and all tests that run without a virtual machine |
| `make -C kernel test` | the module and the service on a pretend laptop in a virtual machine |
| `cargo run -p omenhub --features pictures -- --snap page.png --scene cooling` | a picture of a page |

- [docs/architecture.md](docs/architecture.md): the parts, who may do what, and why
- [docs/decisions.md](docs/decisions.md): what was decided, what it costs if it was wrong, and known gaps
- [docs/protocol.md](docs/protocol.md): how the firmware is asked
- [docs/hardware-checklist.md](docs/hardware-checklist.md): what to check on a real laptop
- [docs/troubleshooting.md](docs/troubleshooting.md): when something is wrong
- [CONTRIBUTING.md](CONTRIBUTING.md): how to help, above all with a model that nobody has tried
- [CHANGELOG.md](CHANGELOG.md): what is new

## Thanks

omenhub is drawn with [Rune](https://github.com/anomalyco/rune), a copy of which is in [rune/](rune), and
wears the theme of [OpenCode Desktop](https://opencode.ai). What it knows about the firmware was learned from the Linux
kernel, [OmenMon](https://github.com/OmenMon/OmenMon), [ohman](https://github.com/P4R1H/ohman) and
others named in [docs/protocol.md](docs/protocol.md#sources), without taking their code.

## Licence

omenhub is by haq ([@1hehaq](https://github.com/1hehaq)). The programs are under the [MIT licence](LICENSE),
the kernel module is under [GPL-2.0](kernel/LICENSE). Rune is under the MIT licence as well, and
[rune/README.md](rune/README.md) names what else is in it.

omenhub is not made, supported or approved by HP. OMEN and the OMEN logo are trademarks of HP Inc. and
are used here to say which laptops this is for. The logo file is from
[Wikimedia Commons](https://commons.wikimedia.org/wiki/File:HP_Omen_logo.svg).
