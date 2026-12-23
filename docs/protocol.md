# How an OMEN is controlled

This is what omenhub knows about the firmware of HP's OMEN and Victus laptops, and how it uses it. HP
documents none of it. Where a fact comes from is said at the end.

One board was looked at closely: `8BCD`, the OMEN 16-xd0xxx. Every command below was compared with
the disassembled BIOS F.25 of that laptop. Where the text says "this board", it means that one.

## Which laptops

HP writes one program for all of these laptops, OMEN Gaming Hub, and so their firmware takes the same
commands. What differs is which of them a model answers, the numbers of the thermal modes, and the
limits that make sense. The module asks the firmware for the first, and knows about the rest for as
many boards as somebody has looked at:

| Boards | Controls that work at once | Offered after "try them" in the settings |
|---|---|---|
| `8BCD` | all | |
| `8902` `8A3D` `8A44` `8A4D` `8B2F` `8BA9` `8BAA` `8BAB` `8BB3` `8BBE` `8BC2` `8BCA` `8BD4` `8BD5` `8C76` `8C77` `8C78` `8C99` `8C9C` `8D26` `8D41` `8D87` `8D88` `8DD6` `8E35` | fans, graphics power, keyboard, sensors. The kernel's own `hp-wmi` sends the same commands to these | the battery's charge switch |
| any other laptop with OMEN or Victus in its name | keyboard, sensors | what the firmware answers to: fans, graphics power, charge switch |

Performance profiles and the graphics switch come from `hp-wmi`, on every board it offers them for. A
processor limit in watts through the firmware needs a known range, so only `8BCD` has one; laptops
with an Intel processor get theirs from the kernel instead. Keyboards with a colour for every single
key are a USB device of their own and have nothing to do with this interface; omenhub cannot drive
them.

## One door for everything

HP's own Windows software, OMEN Gaming Hub, does not touch the hardware. It calls a method in the
BIOS through WMI, and the BIOS does the work, mostly by talking to the embedded controller. omenhub
goes through the same door, from a small kernel module of its own (`kernel/omenhub.c`). It never
writes to the embedded controller, to I/O ports or to processor registers itself.

| | |
|---|---|
| Method GUID | `5FB7F034-2C63-45E9-BE91-3D44E2C707E4`, instance 0 |
| Event GUID | `95F24279-4D7B-4334-9387-ACCDC67EF61C`, which the kernel's `hp-wmi` driver listens to |

A request is a header of four little-endian 32-bit numbers and at least 128 bytes of data:

| Offset | Content |
|---|---|
| 0 | the signature `0x55434553`, "SECU" |
| 4 | the command group |
| 8 | the type of the command |
| 12 | how many of the data bytes count |
| 16 | data |

The method number says how long the answer is:

| Method | 1 | 2 | 3 | 4 | 5 |
|---|---|---|---|---|---|
| Bytes of answer | 0 | 4 | 128 | 1024 | 4096 |

The answer is the signature, a result code, and the data. The codes are 0 for success, 2 for a wrong
signature, 3 for an unknown command, 4 for an unknown type, 5 for bad parameters and 6 for "accepted,
from the next start on".

**An empty request makes this firmware abort.** Commands without parameters are sent with four zero
bytes and a size of 4.

One request runs at a time: the method is guarded by a mutex of the firmware's own, and so are its
talks with the embedded controller. A command that has to wait for the controller sleeps in steps of
10 ms, for a second at most, so it holds up nobody else.

## Performance: group `0x20008`

| Type | Direction | Data | Meaning |
|---|---|---|---|
| `0x10` | get | | number of fans. Also starts two minutes in which the firmware accepts speeds from software |
| `0x1A` | set | `FF`, mode | thermal mode: `30` for eco and balanced, `31` for performance. This board looks at the lowest bit only |
| `0x21` | get | | graphics power: configurable TGP, Dynamic Boost, power state, slowdown temperature |
| `0x22` | set | the same four | |
| `0x23` | get | sensor | 0 is the keyboard deck, 1 the air inside |
| `0x26` | get | | 1 if both fans were asked for the last row of the table |
| `0x27` | set | 0 or 1 | 1 asks for the last row of the table, 0 does nothing |
| `0x28` | get | | what the laptop is able to do. Bytes 0 and 1: the watts of its charger. Byte 3: 1 if the thermal modes are numbered from `30`, 0 if from `00` |
| `0x29` | set | PL1, PL2, PL4, combined | processor power limits in watts. `FF` leaves one as it is, 0 restores the firmware's |
| `0x2A` | get | | byte 0: processor temperature, 2 and 3: its two short limits, 4: its lasting limit, 7: the budget it shares with the graphics chip |
| `0x2B` | get | | kind of keyboard |
| `0x2D` | get | | speed of both fans, in hundreds of rpm |
| `0x2E` | set | processor, graphics | the same, to set them |
| `0x2F` | get | | the firmware's own fan table: number of fans, number of rows, then in each row processor fan, graphics fan, noise |

omenhub never sends `0x32` and `0x35` to `0x37`.

### Fans

- A speed lasts two minutes. Then the firmware takes over again, unless the request is repeated. The
  service repeats it every 30 seconds, so if it ever dies, the fans do not stay where it left them.
- Speed 0 can stop the fans for minutes. The module refuses anything below 2000 rpm.
- Leaving full speed takes two steps. The fans only slow down with the next speed that is set.
- There is no command that gives the fans back. The two minutes have to pass, and until then the last
  speeds hold. So the module leaves 3000 rpm or more behind when it hands the fans back.
- The top speed is in the table of `0x2F`. It is 6200 rpm on this board.
- People have reported that the firmware can hold both fans at about 5500 rpm and ignore speeds until
  the thermal mode is sent again. So on boards whose modes are known the module sends the mode when the
  fans change hands. Nothing in the BIOS explains it, so the controller would have to.
- Reading a speed through `hp-wmi` takes 25 ms, most of it waiting for the embedded controller.
  Nothing is read more often than once a second, and only while someone looks or a rule needs it.

### Power

| Profile | Mode | TGP, Boost | Processor limit set by OMEN Gaming Hub |
|---|---|---|---|
| Eco (`low-power`) | `30` | 0, 0 | 55 W |
| Balanced | `30` | 0, 1 | 55 W |
| Performance | `31` | 1, 1 | 60 W |

- Without a limit from software the firmware settles at about 45 W under a long load.
- `hp-wmi` puts the processor limit back to the firmware's own whenever the charger is plugged in or
  out. The service sends its limit again two seconds later.
- `hp-wmi` finds out the active profile from the two graphics switches when it loads. In mode `30`
  only the pairs (0, 0) and (0, 1) mean anything to it. With any other pair it offers no profiles
  until the next start. So the service puts the profile's own pair back whenever it stops.
- The firmware moves the switches on its own, too. It switches Dynamic Boost when the charger comes or
  goes, and on two signals of the controller. And the controller leaves mode `31` when the charger
  changes. If `hp-wmi` looks at that moment, it finds switches that belong to no profile, says `Failed to
  read current platform profile (-22)` and does nothing. That is harmless. The service sends a pair only
  when one is chosen, once after the charger came or went, and when it stops, so it never argues with the
  firmware about it.

## Keyboard: group `0x20009`

| Type | Direction | Data | Meaning |
|---|---|---|---|
| `0x01` | get | | bit 0: the keyboard has coloured zones |
| `0x02`, `0x03` | get, set | 128 bytes | the colour table |
| `0x04`, `0x05` | get, set | `E4` on, `64` off | the backlight: the highest bit switches it on, the others are its brightness in percent |

omenhub never sends `0x0B`. `0x06` and `0x07` exist and do nothing on this board.

The first byte of the colour table says how the rest is laid out. The firmware of this board knows four
layouts and has the third. Each zone takes three bytes, red, green and blue. All other bytes are sent
back as they were read.

| First byte | 1 | 2 | 3 | 4 |
|---|---|---|---|---|
| Zones | 1 | 4 | 4 | 4 |
| From byte | 1 | 3 | 25 | 1 |

The colours go straight into the controller's memory, without a wait and without wearing out a flash
chip, so they can change many times a second.

| Zone | Keys |
|---|---|
| 0 | right: Backspace, Enter, the right Shift and everything beyond |
| 1 | centre: up to F12, =, ], ', / and the right Alt |
| 2 | left: up to F5, 5, R, F, V and the left Alt |
| 3 | W, A, S, D |

There are no effects in this firmware. The service draws them by sending new colours, and it dims by
making the colours darker.

## Graphics switch and battery: groups `1` (read) and `2` (write)

| Type | Data | Meaning |
|---|---|---|
| `0x52` | 0 hybrid, 1 discrete | which chip drives the panel, from the next start on. The kernel's `hp-wmi` offers it as `gpu_mux_mode`, and omenhub uses that |
| `0x2B` | `0000` automatic, `0500` do not charge | the battery's charge switch. It stays as it is while the laptop is off |

The answer of `0x2B` is 0 for idle, 1 for charging, 2 for discharging on the charger, 3 for holding, 4
for not charging, and `FF` without a battery. Other values that can be written discharge the battery on
the charger or put the laptop in shipping mode. The module has no names for them, so nothing can ask for
them.

`0x52` is answered by the part of the firmware that stops all cores while it runs, for about 2.7 ms.
omenhub asks it once at the start and after a change, never in between. `0x2B` only talks to the
controller.

There is no charge limit in the firmware. The service makes one: at the limit it tells the battery not
to charge, and 5 % below it charging goes on. That works while Linux runs. If the laptop is switched off
with a limit set, the switch stays on "do not charge".

## Keys

| Event | Key |
|---|---|
| 29, code `0x21A5` | the OMEN key. `hp-wmi` turns it into `KEY_PROG2`, which desktops call `XF86Launch2` |
| 13 | the keyboard light: its key was pressed. The firmware has already switched it |
| Fn+P | the next profile. The kernel changes it and the service follows |

## Reading without waking the graphics chip

The NVIDIA chip sleeps without power most of the time. Asking its driver anything wakes it. So the
service first reads `power/runtime_status` of the PCI device, which does not, and only asks the driver
when the chip is awake anyway. After some time without load it stops asking, so that the chip can fall
asleep again. The driver's library runs in a process of its own without any rights, which is gone when
it is not needed.

## Sources

Everything above was put together from these, compared with each other, and then with the tables that
the BIOS F.25 of an OMEN 16-xd0xxx hands to the operating system. No code was taken from them.

- the Linux kernel's `drivers/platform/x86/hp/hp-wmi.c`, which knows the fans and profiles of 26 boards,
  and a patch for the keyboard on the platform-driver-x86 list
- [OmenMon](https://github.com/OmenMon/OmenMon) and its documentation, by Piotr Szczepański
- [ohman](https://github.com/P4R1H/ohman), its research notes and the reports of its users about `8BCD`
- [omen-space](https://github.com/omenspace/omen-space) and
  [omencore](https://github.com/theantipopau/omencore), issues about `8BCD`
- [hp-charge-limit-rs](https://github.com/kralonur/hp-charge-limit-rs) about the charge switch
