# Helping omenhub

## You have an OMEN or a Victus

That is what helps most, and it takes no programming. omenhub knows which controls work on 26 mainboards,
but only one of them was in front of its author. Open
[a report about your laptop](https://github.com/1hehaq/omenhub/issues/new?template=laptop.yml) and say
what works and what does not. *Settings → About → Copy details* has everything the report asks for, and
no serial numbers.

If omenhub says that something was not tried on your model, the
[checks on the laptop](docs/hardware-checklist.md) show how to try it, with the harmless steps first.

## Something is wrong

Look at [when something is wrong](docs/troubleshooting.md) first, then open
[a report](https://github.com/1hehaq/omenhub/issues/new?template=problem.yml).

Please never attach a dump of the firmware (`acpidump`, `*.dat`, `*.aml`). It can hold the licence key of
your Windows and serial numbers.

## You want to change the code

```bash
cargo test --workspace
```

- [docs/architecture.md](docs/architecture.md) says which part does what. The window changes nothing on
  the laptop, the service does, and the kernel module knows what is safe to ask.
- `make check` has to pass. It needs `desktop-file-validate`, `appstreamcli` and the headers of your
  kernel. After a change to the module or the service, run `make -C kernel test` as well: it tries both on a
  pretend laptop in a virtual machine, never on yours.
- Please write the test first, and see it fail.
- The code is laid out by hand, so do not run `cargo fmt`.
- What is in `rune/` comes from [Rune](https://github.com/anomalyco/rune) and is not changed here.
- No new dependencies: omenhub builds without a network, and what talks to the laptop is its own.

**What talks to the firmware needs a source.** A wrong command can do harm that no restart repairs. Say
where a command comes from: Linux's own driver, or the disassembled firmware of a laptop. Write it into
[docs/protocol.md](docs/protocol.md), and give it a place in `kernel/test/firmware.asl`.

**A new mainboard** goes into the list in `kernel/omenhub.c` once somebody has done the
[checks](docs/hardware-checklist.md) on it.

Your changes come under the licence of the part they change: MIT, or GPL-2.0 for the kernel module.
