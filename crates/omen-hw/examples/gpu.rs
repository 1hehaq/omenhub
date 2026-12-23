//! Prints the discrete GPU once a second for a while. Run it with the GPU asleep and it must stay
//! asleep; wake the GPU meanwhile, with `nvidia-smi` for example, and it must fall asleep again.

use std::thread::sleep;
use std::time::{Duration, Instant};

use omen_hw::{GpuWatch, Root, serve_gpu_helper};

fn main() {
    if serve_gpu_helper() {
        return;
    }
    let seconds = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(40);
    let mut watch = GpuWatch::new(Root::default());
    for i in 0..seconds {
        let started = Instant::now();
        let gpu = watch.poll(started);
        println!("{i:3} s  {:>8.2?}  {gpu:?}", started.elapsed());
        sleep(Duration::from_secs(1));
    }
}
