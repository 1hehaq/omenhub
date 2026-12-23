//! Prints what the sampler sees once a second for a few seconds.

use std::thread::sleep;
use std::time::{Duration, Instant};

use omen_hw::{Machine, Root, Sampler};

fn main() {
    let root = Root::default();
    println!("{:#?}", Machine::read(&root));
    let mut sampler = Sampler::new(root);
    for i in 0..4 {
        let started = Instant::now();
        let sample = sampler.sample(started);
        let took = started.elapsed();
        if i == 3 {
            println!("{sample:#?}");
        }
        println!("sample {i} took {took:?}");
        sleep(Duration::from_secs(1));
    }
}
