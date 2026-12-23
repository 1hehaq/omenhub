# The parts of Rune that omenhub is built from

[Rune](https://github.com/anomalyco/rune) is the toolkit that draws omenhub's window. It is the work of its authors, under the MIT licence:
see [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). This copy is here so that building
omenhub needs nothing from the network.

It was made from commit [`d2a013388cea`](https://github.com/anomalyco/rune/tree/d2a013388cea7e5d9e11986ecf7d385a30f89bba) of 2026-12-23.

- Every source file is unchanged and lies where it lies in Rune's own repository. Files that the compiler does not
  read for omenhub were left out: other operating systems, switched-off features, Rune's own tests and examples.
- Every `Cargo.toml` was written anew. It names only the crates and features that are in use.
- `third-party/` holds the crates from other authors that Rune uses, cut down in the same way:

| Crate | Version | Licence |
| --- | --- | --- |
| [bytemuck](https://crates.io/crates/bytemuck/1.25.2) | 1.25.2 | Zlib OR Apache-2.0 OR MIT |
| [libc](https://crates.io/crates/libc/0.2.192) | 0.2.192 | MIT OR Apache-2.0 |
| [raw-window-handle](https://crates.io/crates/raw-window-handle/0.6.2) | 0.6.2 | MIT OR Apache-2.0 OR Zlib |

Please don't change anything here by hand. `tools/bring-rune.py` replaces the whole folder with a newer Rune.
