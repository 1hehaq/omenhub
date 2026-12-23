# Security

omenhub has a service that runs as root, and a kernel module. If you find a way to misuse them, please do
not open a public issue. Use [Report a vulnerability](https://github.com/1hehaq/omenhub/security/advisories/new)
instead, which only the author can read.

Worth reporting is everything that lets somebody

- change how the laptop runs without sitting at it, being an administrator or being in the group `omenhub`,
- make the service read, write or run something it should not,
- get a value past the checks of the kernel module.

Only the newest version gets fixes. [docs/architecture.md](docs/architecture.md#who-does-what) says who may do
what.
