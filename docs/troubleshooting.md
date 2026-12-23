# When something is wrong

## The laptop does not start properly any more

**It went down within a minute after omenhub started:** restart it. The module is left out the next
time, and the window says so.

**It goes down later:** start it once without omenhub, in one of these ways:

- Add `omenhub=off` to the kernel command line, if your boot menu lets you edit an entry.
- Choose a snapshot from before the installation, if your boot menu offers them.

Then keep it off until you know more:

```bash
sudo systemctl disable omenhubd.service
```

As long as *Settings → Start with the laptop* is off, any restart is enough.

## "Watching only"

The window cannot reach the service.

| It says | Do this |
|---|---|
| the service is not installed | Install the package. Running `omenhub` from the source directory alone only shows readings. |
| until the omenhub service runs | Press *Start service*, or run `sudo systemctl start omenhubd`. To have it after every restart, switch on *Settings → Start with the laptop*. |
| only whoever is logged in at the laptop itself may change how it runs | You are connected from elsewhere, or somebody else has the screen. To let an account in from anywhere, run `sudo groupadd -f omenhub` and `sudo usermod -aG omenhub <name>`, then log in again. Without logind (systemd or elogind) nobody can tell who sits at the laptop, and this is the way for everybody. |

## "The kernel module is not loaded"

The window says why.

| Reason | Do this |
|---|---|
| The headers of the kernel are not installed | Install the package that the window names. If there is none for the kernel that runs, your system has been updated since the last start: restart first. |
| It has to be built on this laptop | Install the compiler and the tools that the window names, then restart. |
| It could not be built | `/var/lib/omenhub-module/build.log` has the compiler's words. A new kernel may have changed something the module uses. |
| Secure Boot only lets modules in that are signed | See [Secure Boot](#secure-boot). |
| This is not an OMEN or Victus laptop | The module is written for these and stays out of all others. |
| The mark that keeps a crash from repeating could not be written | The disk is full or can only be read. Without that mark the module is not loaded. |
| The laptop went down within a minute | Look at `journalctl -b -1 -k` first. To try again, delete `/var/lib/omenhub-module/loading` and restart. |

After you fixed it, this loads the module without a restart:

```bash
sudo systemctl restart omenhub-module.service
```

### Secure Boot

With Secure Boot the kernel takes only modules that are signed with a key the laptop knows. If your
system has made such a key for other modules, as Ubuntu, Debian and Fedora do for the NVIDIA driver,
omenhub signs with that one and you will not notice anything. If not, it makes its own, which only root
can read and which is good for kernel modules and nothing else. The laptop has to be told about it
once, by you and not by a program:

```bash
sudo mokutil --import /var/lib/omenhub-module/omenhub.der
```

Choose any password; it is used once. Restart, pick *Enroll MOK* on the blue screen that comes up, then
*Continue* and *Yes*, and type the password. If the screen does not come up, your boot loader does not
use *shim*. Then Secure Boot has to be switched off in the BIOS, or omenhub shows readings only.

To take the key back later: `sudo mokutil --delete /var/lib/omenhub-module/omenhub.der`.

## "Not tried on this model yet"

omenhub knows the commands, but nobody has reported whether they work on this mainboard. *Settings → Use
untried controls* uses them all the same. Try the fans first: choose *Maximum* under *Cooling* and
listen, then go back to *Automatic*. If anything behaves oddly, switch the permission off, which gives
everything back to the firmware, and please [report it](#reporting-a-problem). If it works, please
report that, too, and the next version will not ask any more.

## Fans

**The fans stay loud after I chose Automatic.** The firmware takes a few minutes to return to its own
curve after software has set speeds.

**The fans are faster than my curve.** From 85 °C on they never run slower than 4500 rpm, and after ten
seconds at 95 °C they run at full speed. The Cooling page says when this is so.

**The fans do not follow at all.** The firmware can take them over when the laptop gets hot. Change the
profile and back.

**"Back to automatic".** The temperature could not be read three times in a row, so the firmware got the
fans. `journalctl -u omenhubd` says more.

## Keyboard

**The colours are on the wrong keys.** The order of the four zones was put together from reports. Please
say which key has which colour, and what `cat /sys/class/dmi/id/board_name` prints.

**Another program changes the colours.** The last one to write wins. Switch the other one off, or let go
of the keyboard with `omenctl light release`.

## Battery

**It stays at the limit, although I switched omenhub off.** With a limit set, the laptop keeps the
battery from charging while it is off. Switch the limit off, or run `omenctl charge off`, before you
shut down. Removing the package does it, too.

**It does not charge, and omenhub is gone.** This gives the battery back to the firmware, as long as the
module is loaded:

```bash
echo auto | sudo tee /sys/devices/platform/omenhub/charge_mode
```

## Graphics

**The discrete chip never sleeps.** omenhub does not wake it and stops asking when it idles. `omenctl`
shows its state. What uses one from NVIDIA is listed by `nvidia-smi`, which wakes it too.

**The screen stays black after switching to Discrete only.** The desktop did not find that chip. Press
Ctrl+Alt+F3 for a text console, log in, run `omenctl graphics hybrid`, and restart.

## Messages in the kernel log

**`hp_wmi: Failed to read current platform profile (-22)`.** This comes from Linux's own driver for HP
laptops. When the charger is plugged in or pulled out, it looks up which profile the firmware is in. If
that is none of the three it knows, it says so and changes nothing. On the development laptop it came
when the charger was pulled out in Performance, and again when it was plugged back in. Choosing a profile
puts the firmware back into a state the driver knows.

## Reporting a problem

*Settings → About → Copy details* puts the versions, the laptop's type and its controls on the clipboard.
It has no serial numbers. These say what the service and the module did since the start:

```bash
journalctl -b -u omenhubd -u omenhub-module
```
