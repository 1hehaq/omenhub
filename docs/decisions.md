# Decisions

What was decided while omenhub was built, why, and what it costs if it turns out to be wrong. How the
parts work is in [architecture.md](architecture.md); this page is for whoever wants to change them.

## Fans

| Decision | Why | If it is wrong |
|---|---|---|
| Fans are driven through omenhub's own module, not through the `pwm` files of Linux's `hp-wmi` | `hp-wmi`'s "automatic" sets both speeds to 0, which switched the fans of a sibling board off for minutes, and it repeats the last speed for ever if the program that set it dies. Ours run out after two minutes, in the firmware itself | without our module there is no fan control where `hp-wmi` alone might have done |
| Automatic is not trusted blindly. After giving the fans back, the service watches whether they turn. A stopped fan or a failed write gets full speed, not Automatic | see above | some noise |
| In Automatic both fans at 0 rpm only count as stopped from 70 °C on, and one of them from 85 °C on | the firmware may rest cool fans on purpose, and on some models one fan is all it takes for a while | a failed hand-over is noticed at 70 °C instead of at once, a single broken fan at 85 °C |
| The heat rules hold for Curve and Manual, not for Automatic | 95 °C is normal under full load, and the firmware protects itself | the laptop is as it would be without omenhub |
| Both chips count for the heat rules. The discrete chip is read for that while it is awake, and never woken | they share their heat pipes | one reading a second while that chip works |
| In Curve mode both fans run at one speed, the one the hotter chip asks for | shared heat pipes | a little more noise |
| Manual without a temperature reading goes back to the firmware | nobody would be watching the heat | the manual speed is gone while a sensor is missing |
| A changed manual speed is followed at once; only the curve and the heat rule slow down gently | a hand on a slider wants an answer | – |
| The top speed is the highest in the fan table of the BIOS, 6200 rpm on board 8BCD | it is the only place where a model tells it | some rpm that only Maximum reaches |
| A laptop without performance profiles uses the settings of Balanced | fans and limits must not depend on a kernel that knows the model | – |
| When the service has ended, the clean-up does not check whether the fans turn | what this board does after a hand-over has not been measured yet, see step 7 of the [checklist](hardware-checklist.md) | the fans could stay slow for a while |
| Speeds and the graphics switch are read by the service only, and the window is told | a fan reading waits 25 ms for the embedded controller, and reading the switch stops every core for 2.7 ms | – |
| There is no extra step before sleep: the module gives the fans back by itself, and the service notices that time has jumped | one moving part less | the fans keep your speed in sleep |

## Power, battery and graphics

| Decision | Why | If it is wrong |
|---|---|---|
| The processor's power is read from the graphics driver of AMD's chips, and elsewhere from the counter that Intel and AMD share | on AMD's chips the first is the power of the whole package, and anybody may read it. The counter is for the administrator only, so the service reads it and tells the window | the number includes the graphics part of the processor |
| When the service ends, the two graphics switches go back to what the profile wants | `hp-wmi` offers no profiles after a start that finds any other combination | two needless calls |
| The profile you chose for a power source is set once more if something else changes it within five seconds | some desktops remember a profile for each power source, too, and set theirs about a second after the charger came or went | whoever presses Fn+P in those five seconds has to press it twice |
| The battery's switch stays on "do not charge" only when the laptop is switched off with a limit set | a stopped service would otherwise leave charging off | after a crash the battery may charge past the limit |
| The first power reading of the NVIDIA chip after it wakes is left out if it is above 1.5 times its limit | it says 588 W, also in `nvidia-smi` | a real peak above 165 W is missing for a second |
| NVIDIA's library is asked by a small process without rights | inside the service it took 27 MB, and a hang would have stopped the fan control | one process start each time the chip wakes |
| The dialog for the graphics switch has no restart button | restarting is yours to do | one step more |
| `omenctl cpu` and `omenctl charge` instead of one `limit` | there are two limits | – |

## Keyboard

| Decision | Why | If it is wrong |
|---|---|---|
| The drawn keyboard was put together from photos and reviews | HP publishes no drawing | a key may be drawn in the neighbouring zone until it was checked on the laptop |
| Switching the light off makes the keyboard dark and keeps it so, also after a restart. Colours, effect and brightness stay in the settings | that is what the switch says, and nobody wants to mix colours twice | the firmware would light it again at every start |
| Until the light is changed for the first time, the keyboard is left alone. The page shows the light it has, and the first change starts from it | installing a program should not change the look of a laptop | – |
| The light key on the keyboard counts as the switch in the app | the firmware obeys that key by itself and tells nobody, so the service looks once a second while someone watches and twice a minute otherwise | switch and keyboard would disagree |

## The kernel module

| Decision | Why | If it is wrong |
|---|---|---|
| It is built at the first start of each kernel by a script of its own, not by DKMS | nothing more to install, and the script can leave out a module that crashed | without the kernel's headers there is no module, and the window says so |
| A mark lies on the disk during the first minute after loading. If the next start finds it, the module stays out. If the mark cannot be written, too | a crash must not repeat at every start | a power cut in that minute leaves the module out until the mark is deleted |
| The script may compile and load this one module and nothing else | it runs as root | if a future kernel needs more for that, most controls are missing until its rights are widened |
| It is signed with a key that is on the laptop already, or with one of its own that a person has to make known | with Secure Boot nothing else is loaded, and only a person in front of the laptop can add a key. The key is good for modules only | whoever becomes root could sign a module with it. The keys of DKMS and akmods have the same weakness |
| It names the package with the kernel's headers for seven families of distributions, and asks in general words elsewhere | that package is what most often is missing, and it has another name everywhere | a wrong name, where a distribution has changed it |
| `omenhub=off` on the kernel command line leaves out module and service | a way out that works before anything runs | – |
| It is not unloaded at shutdown | it gives the fans back in its own shutdown step | – |

## The window

| Decision | Why | If it is wrong |
|---|---|---|
| It is drawn by the chip that drives a screen. NVIDIA's Vulkan driver is switched off for this one program | merely listing the drivers wakes that chip | no picture where only the NVIDIA chip can draw but another one owns the screen. `VK_DRIVER_FILES` overrides it |
| It may use 4.4 % of a thread. The goal was 2 % | the fans turn all the time, 30 pictures a second, and each picture costs 0.9 ms in Rune | about 0.3 % of the whole processor. With fans that stand still the goal would be met |
| The fans turn 150 times slower than the real ones, and at 15 pictures a second on battery or beside another window | closer to the real speed they seem to turn backwards; half the pictures cost half | less smooth on battery |
| Only the lines of the charts are kept as pictures, not whole cards | it was measured: keeping the cards is slower | – |
| Rune is built for speed, although its own settings say size | 8 MB smaller, but about 0.5 % of a thread more, all the time | 8 MB of disk |
| Link-time optimisation is "thin" | "fat" takes about 10 GB of memory and most of an hour | a few per cent of size |
| Only the parts of Rune that are used are built in | smaller, and 16 pages came out the same to the pixel | something switched off by mistake would do nothing, silently |
| Nothing can be changed before the saved settings and the state of the laptop are known | a change sends all settings, so an early one would replace the saved ones | a few milliseconds at the start |
| *Start service* starts it now. Starting it with the laptop is a switch of its own | nobody should get it at every start without having asked | one click more |
| The title of a page stands in the bar at the top, and Ctrl+B closes the sidebar | OpenCode Desktop does it this way | – |
| The line of the heat rule in the curve editor comes from the same numbers the service uses | the picture must not promise something else | – |
| The tests press every control of every page and measure every word, in windows from 880 to 1720 points wide | the first evening on the laptop brought up two menus that never opened and numbers that ran out of their box | whether a page looks right is still for eyes to judge |
| A window that shows a scene saves nothing and starts nothing | the tests and pictures press buttons that would otherwise change your settings | – |
| In a narrow window the sidebar gives way, whatever width it was dragged to | every page is laid out for a least width | – |
| Refresh rates that have no room side by side come as a menu | some screens have a dozen | – |
| Dragging a curve is tested through its functions, and by hand with a real pointer on an invisible desktop | the shape of a drag is hard to judge from numbers | a wrong grip area would be seen, not tested |
| Screens are asked in the way of the desktop that runs: a Wayland protocol that many share, the services of GNOME and Cinnamon, the commands of KDE and X11. Whoever answers is taken | no single way reaches them all, and none of them needs to be named by the user | a desktop with a way of its own shows its screens but no rates |
| A refresh rate counts as set when the desktop says that it runs | a screen goes dark for a moment and may come back as it was | – |
| Screens are read every three seconds, only on the pages that show them, and on a thread of their own | a desktop that takes its time must not hold up the window | a change made elsewhere shows up three seconds later |
| The service listens to the OMEN key, and a helper in your session is told | reading keys needs rights that no window should have; a shortcut would have to be written into the settings of every desktop there is | with two helpers only the one started last is told |
| The helper is started by the autostart folder | all desktops know it | small window managers without it need one line in their own start file |
| No page for the "optimizer" of OMEN Gaming Hub | it manages Windows programs, not the laptop | a page less |
| The Network page shows and does not "boost" | a connection is slow because of the signal, the router or the line, and holding other programs back changes none of them. The page tells which it is | whoever wants to hold a program back needs another tool |
| The delay is measured to the router and no further | omenhub asks no server on the internet for anything | a slow line behind the router does not show in it |
| Programs are counted for TCP only, and the page says so | Linux keeps no account of UDP that a program without rights could read | calls and games are in "Everything else" |
| The service sets Wi-Fi power saving again whenever it looks | NetworkManager sets its own value with each new connection | up to 25 seconds in which it is as the system had it |
| Whoever sits at the laptop may use the service, read from logind's file about the seat. From elsewhere only administrators and the group `omenhub` | desktops treat brightness and power modes the same way, and on some distributions a normal user is in no group of administrators | logind says that its file is private. If it changes, only the groups count until omenhub follows |
| The service has the right to change the network, for this one switch | Linux asks for it even to keep an adapter awake | who takes over the service could do that, too. It has no other way in than its socket |

## Other models

| Decision | Why | If it is wrong |
|---|---|---|
| The module loads on every OMEN and Victus, not on a list of known ones | the commands are the same for all of them, and a list would always be behind | a model that means something else by them. That is why nothing is written there before its owner allows it |
| Whether a control was tried is a matter of the mainboard, and one permission counts for all that was not | ten questions would not make anybody wiser | whoever wants the fans has to allow the charge limit, too, but it does nothing before it is set |
| 25 boards count as known although nobody ran omenhub on them | Linux's own driver sends them the same commands and has a list of them | a wrong entry there is a wrong entry here |
| A limit for the processor exists only for board 8BCD | nothing in the firmware tells the range, and Linux has no list of them | one control less on all others |
| What a laptop does not have is not shown. What is only locked is shown, with the reason | a switch that can never work is noise, one that could is news | – |
| Settings are brought into the range of the laptop when the service first sees it | the same file may come from another model | a speed above what the fans reach is lowered for good |
| The keyboard is always drawn as that of an OMEN 16 | only that one could be measured. The zones are the same on all of them | keys lie elsewhere on other models, and the page says so |

## Building

| Decision | Why | If it is wrong |
|---|---|---|
| Rune lies in `rune/` as a copy, Cargo does not download it | a build needs no network, and nobody's server or account can break it. Only what the compiler reads is there, a quarter of the whole | the repository is 14 MB larger, and a newer Rune comes only when somebody brings it |
| Not one source file of that copy was changed, but every `Cargo.toml` in it is written by the tool that makes it | whoever compares it with the original finds no difference. The original manifests name hundreds of crates that omenhub does not use, and Cargo would want to see them all | a change in Rune that we need has to be made in Rune |
| The package tests what touches the laptop. The window's tests are in `make check` | they would need everything compiled a second time | a broken window would be found later |
| Rune is optimised a little for the tests, too | they take 6 seconds instead of 30 | the first build of the tests takes some minutes |
| The code is laid out by hand, there is no `rustfmt.toml` | wide lines, short functions | `cargo fmt` rewrites everything, so do not run it |

## Known gaps

Small things that are known and were left as they are:

- With the keyboard, the focus can land on the mode switch while it is disabled.
- Refresh rates: reading was tried on Hyprland and X11, setting on Sway without a real screen. GNOME and
  Cinnamon were tried against a stand-in, KDE Plasma against a copy of its answer.
- The copy of the README in `/usr/share/doc` has no pictures next to it.
- Only Arch Linux with systemd has been tried on a laptop. The packages for the others are installed and
  started in containers before a release, where no kernel module can be loaded. So these are from
  knowledge, not from trying: OpenRC, runit, the label for SELinux, the names of the packages with the
  headers, and a laptop with Secure Boot. Signing itself was tried with the kernel's own tools, making a
  key known to a laptop was not.
- On the other 25 known boards and on Victus laptops nobody has run omenhub yet.
- If the window is hidden in the very moment it connects, the service keeps looking once a second until
  the window is shown and hidden again.
- If the mode changes by itself in the middle of dragging a curve, the curve ends up in the new mode.
