# Checks on the laptop

Everything else is tested without touching the hardware. These steps are not, so they come in rising
order of risk, and each one says what to expect and when to stop. Do them in this order after changing
the kernel module, and once for every new BIOS version.

Results are for the OMEN 16-xd0xxx, board `8BCD`. A step without a result has not been done. On
another model this is also the way to find out whether its controls do what they should; please
[tell us](https://github.com/1hehaq/omenhub/issues) how it went.

| | Step | Expect | Stop if | Result, BIOS F.25 |
|---|---|---|---|---|
| 0 | `sudo tools/dump-firmware.sh <dir>`, disassemble `DSDT.aml` with `iasl -d`, and compare method `WMAA` with `kernel/test/firmware.asl` for every command in [protocol.md](protocol.md) | the same commands, sizes and meanings | a command omenhub uses does something else | done: every command does what it should and none writes to a flash chip. What was new is in protocol.md: the third byte of `0x1A` means nothing, the first byte of the colour table names its layout, and the backlight's value holds a brightness |
| 1 | `sudo systemctl start omenhubd`, then `journalctl -b -n 30`. With its first settings the service only looks | "Loaded for the kernel", nothing new from ACPI | an error, or the desktop stutters | as expected, loaded after 2.7 s |
| 2 | `cat` every file in `/sys/devices/platform/omenhub/` | speeds like those in `sensors`, `firmware`, two temperatures between 20 and 60, `auto` | a value makes no sense | as expected |
| 3 | `omenctl light static ff0000 00ff00 0000ff ffffff` | left red, WASD green, centre blue, right white | the light flickers or a key other than the light changes | one colour for the whole keyboard works, the order of the zones is still to be looked at |
| 4 | `omenctl light wave`, watch `omenctl` and the desktop for a minute | steady, no stutter | the pointer stutters | |
| 5 | `omenctl light brightness 30`, then the keyboard's light key twice | dimmer, off, on | | |
| 6 | `omenctl profile performance`, then `eco`, then `balanced`; then Fn+P | each time the fans change after a while and `omenctl` agrees | | Performance and Eco agree, the rest is open |
| 6a | in Performance pull out the charger, then `journalctl -k -n 5`. Once more after `sudo systemctl stop omenhubd` | the same both times, see [Messages in the kernel log](troubleshooting.md#messages-in-the-kernel-log) | | with the service running, the message came, and again when the charger was plugged back in |
| 7 | `sudo tools/watch-handover.sh` | the script says what the fans did after they were given back | it stops by itself at 80 °C | |
| 8 | `omenctl fan 3000`, for three minutes | 3000 rpm within 10 seconds, and still after three minutes | the fans stand still | |
| 9 | `omenctl fan max`, then `omenctl fan auto` | full speed, then slower again within some minutes | | |
| 10 | `sudo systemctl kill -s KILL omenhubd` with fixed speeds | the service comes back and the fans were never still | | |
| 11 | sleep and wake up with fixed speeds | the speed returns within 10 seconds of waking up | | |
| 12 | `omenctl cpu 35` with all cores busy, then `omenctl cpu default` | the power on the Performance page settles at 35 W, then higher | | |
| 13 | `omenctl gpu max` in Balanced with a game running | the limit in `nvidia-smi` rises | | |
| 14 | `omenctl charge 60` with the charger and more than 60 % in the battery | the battery stops charging, `omenctl charge off` starts it again | | |
| 15 | switch the graphics and restart | only when you want to: it changes how the next start looks | | |
