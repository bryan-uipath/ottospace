//! Made-up tide tables.

pub struct Tide {
    pub at: u32,
    pub metres: f32,
}

/// The next high tide after `now`.
pub fn next(tides: &[Tide], now: u32) -> Option<&Tide> {
    tides.iter().find(|tide| tide.at > now)
}

pub fn highest(tides: &[Tide]) -> Option<&Tide> {
    tides.iter().max_by(|a, b| a.metres.total_cmp(&b.metres))
}
