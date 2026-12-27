//! Opens the microphone for a few seconds, as dictation does, and prints its rate, its level and
//! what the on-device recogniser heard. Asks for the microphone the first time.
//!
//! `cargo run -p ottospace-mac --example mic_check -- [seconds]`

use std::sync::{Arc, Mutex};

fn main() {
    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(4);
    let level = Arc::new(Mutex::new((0f32, 0usize)));
    let into = level.clone();
    let fed: Arc<Mutex<Option<Arc<ottospace_mac::speech::Recogniser>>>> = Arc::default();
    let feed = fed.clone();
    let mic = ottospace_mac::mic::Mic::open(
        move |samples, _| {
            if let Some(recogniser) = feed.lock().unwrap().as_ref() {
                recogniser.feed(samples);
            }
            let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt();
            let mut level = into.lock().unwrap();
            *level = (level.0.max(rms), level.1 + 1);
        },
        |rate, ms| println!("the input changed: heard again after {ms} ms, from {rate} Hz"),
        || println!("the input was lost"),
    )
    .expect("the microphone");
    println!("rate {}", mic.rate);
    let recogniser =
        ottospace_mac::speech::Recogniser::new(None, mic.rate, |heard| println!("{heard:?}")).expect("the recogniser");
    *fed.lock().unwrap() = Some(Arc::new(recogniser));
    for _ in 0..secs * 2 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let (peak, buffers) = std::mem::take(&mut *level.lock().unwrap());
        println!("buffers {buffers} peak {peak:.4}");
    }
    drop(mic);
    drop(fed.lock().unwrap().take());
    std::thread::sleep(std::time::Duration::from_secs(2));
}
