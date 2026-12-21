//! A made-up module: the tides of a harbour, high and low.

/// One tide: its hour and its height in metres.
pub struct Tide {
    pub hour: u8,
    pub height: f32,
}

/// The highest tide of `day`, if it has any.
pub fn highest(day: &[Tide]) -> Option<&Tide> {
    day.iter().max_by(|a, b| a.height.total_cmp(&b.height))
}

fn main() {
    let day = [Tide { hour: 4, height: 1.2 }, Tide { hour: 16, height: 1.9 }];
    if let Some(tide) = highest(&day) {
        println!("high at {}h: {} m", tide.hour, tide.height);
    }
}
