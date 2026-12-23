//! A made-up module: when the tide turns.

use std::time::Duration;

/// Each turn of the tide in `heights`, one an hour.
pub fn turns(heights: &[f32]) -> Vec<Duration> {
    let rises = |pair: &[f32]| pair[1] > pair[0];
    let steps: Vec<bool> = heights.windows(2).map(rises).collect();
    let turned = steps.windows(2).enumerate().filter(|(_, s)| s[0] != s[1]);
    turned.map(|(hour, _)| Duration::from_secs(3600 * (hour as u64 + 1))).collect()
}

fn main() {
    for turn in turns(&[0.4, 1.1, 1.9, 1.2, 0.3, 0.8]) {
        println!("turns after {} h", turn.as_secs() / 3600);
    }
}
