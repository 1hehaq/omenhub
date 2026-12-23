//! What every thread of the processor is doing: a pair of bars for each core.

use omen_hw::Core;
use rune::{Align, El, Live, LiveText, col, el, row, text};

use super::gauge::GLIDE;
use crate::theme::{Look, TICK};

const HEIGHT: f32 = 72.0;

#[derive(Debug, Default)]
pub struct Cores {
    cores: Vec<Bars>,
}

#[derive(Debug)]
struct Bars {
    id: u16,
    threads: Vec<Live<f32>>,
    clock: LiveText,
}

impl Cores {
    /// Takes in a reading. True if it has other cores or threads than the one before.
    pub fn refresh(&mut self, threads: &[Core]) -> bool {
        let mut cores: Vec<(u16, Vec<f32>, Option<u16>)> = Vec::new();
        for t in threads {
            match cores.iter_mut().find(|c| c.0 == t.core) {
                Some(core) => {
                    core.1.push(t.load);
                    core.2 = core.2.max(t.mhz);
                }
                None => cores.push((t.core, vec![t.load], t.mhz)),
            }
        }
        let same = self.cores.len() == cores.len()
            && self.cores.iter().zip(&cores).all(|(a, b)| a.id == b.0 && a.threads.len() == b.1.len());
        if !same {
            let bars = |c: &(u16, Vec<f32>, Option<u16>)| Bars {
                id: c.0,
                threads: c.1.iter().map(|_| Live::new(0.0)).collect(),
                clock: LiveText::new(""),
            };
            self.cores = cores.iter().map(bars).collect();
        }
        for (bars, (_, loads, mhz)) in self.cores.iter().zip(&cores) {
            for (live, load) in bars.threads.iter().zip(loads) {
                live.set(load.clamp(0.0, 1.0));
            }
            bars.clock.set(mhz.map_or(String::new(), |m| format!("{:.1}", f32::from(m) / 1000.0)));
        }
        !same
    }

    pub fn view(&self, look: &Look) -> El {
        let k = look.k;
        let mut all = row().key("cores").w_full().gap(10.0);
        for (i, core) in self.cores.iter().enumerate() {
            let mut bars = row().key("threads").w_full().h(HEIGHT).gap(2.0);
            for (j, load) in core.threads.iter().enumerate() {
                let fill = el().key("fill").w_full().h_full().radius(3.0).fill(look.cpu).origin(0.5, 1.0);
                let fill = fill.live_h_frac(load.smooth(GLIDE));
                let track = el().key(format!("t{j}")).grow(1.0).w(0.0).h_full();
                bars = bars.child(track.radius(3.0).clip_rounded(3.0).fill(k.c.layer_02).child(fill));
            }
            let clock = text(core.clock.get().to_string()).live_text(&core.clock).font(TICK).color(k.c.text_muted);
            all = all.child(
                col()
                    .key(format!("core-{}", core.id))
                    .grow(1.0)
                    .w(0.0)
                    .gap(6.0)
                    .items_center()
                    .role("img")
                    .label(format!("Core {}", i + 1))
                    .child(bars)
                    .child(clock.w_full().align(Align::Center))
                    .child(text((i + 1).to_string()).font(TICK).color(k.c.text_faint)),
            );
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threads_are_grouped_by_core_and_only_new_cores_rebuild() {
        let t = |core, load, mhz| Core { core, load, mhz: Some(mhz) };
        let mut cores = Cores::default();
        // Threads of a core are not next to each other in /proc/stat.
        assert!(cores.refresh(&[t(0, 0.1, 400), t(1, 0.2, 500), t(0, 0.3, 4900), t(1, 1.4, 600)]));
        assert_eq!(cores.cores.len(), 2);
        assert_eq!(cores.cores[0].threads.iter().map(Live::get).collect::<Vec<_>>(), [0.1, 0.3]);
        assert_eq!(cores.cores[1].threads[1].get(), 1.0);
        assert_eq!(cores.cores[0].clock.get().to_string(), "4.9");
        assert!(!cores.refresh(&[t(0, 0.5, 400), t(1, 0.2, 500), t(0, 0.3, 400), t(1, 0.4, 600)]));
        assert_eq!(cores.cores[0].threads[0].get(), 0.5);
        assert!(cores.refresh(&[]));
    }
}
