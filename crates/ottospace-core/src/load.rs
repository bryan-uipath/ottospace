//! A machine's load, this Mac's or a worker's: how busy each core is, and memory in bytes.

/// The most cores a machine is said to have: a worker's own count, so held to a number that draws.
pub const MAX_CORES: usize = 1024;

/// The percent busy of all the cores together, then of each, from its ticks since the reading
/// before (`(busy, all)`). `None`: no tick passed.
pub fn busy(cores: &[(u64, u64)]) -> Option<(u8, Vec<u8>)> {
    let (busy, all) = cores.iter().fold((0, 0), |(b, a), (busy, all)| (b + busy, a + all));
    (all > 0).then(|| (share(busy, all), cores.iter().map(|(busy, all)| share(*busy, *all)).collect()))
}

/// `part` of `whole` in percent, at most 100; of nothing, 0.
pub fn share(part: u64, whole: u64) -> u8 {
    (u128::from(part.min(whole)) * 100).checked_div(u128::from(whole)).unwrap_or(0) as u8
}

/// How pegged a core is, as its dot is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heat {
    /// Under 10%.
    Idle,
    /// Under 60%.
    Working,
    /// Under 90%.
    Busy,
    Pegged,
}

impl Heat {
    pub fn of(percent: u8) -> Self {
        match percent {
            90.. => Heat::Pegged,
            60.. => Heat::Busy,
            10.. => Heat::Working,
            _ => Heat::Idle,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Heat::Idle => "idle",
            Heat::Working => "working",
            Heat::Busy => "busy",
            Heat::Pegged => "pegged",
        }
    }
}

/// Memory used of all there is: `22.4/36 GB`. As memory is sold, 1 GB = 2³⁰ here, unlike a disk's.
pub fn ram_text((used, total): (u64, u64)) -> String {
    let gb = |bytes: u64| format!("{:.1}", bytes as f64 / (1u64 << 30) as f64);
    let whole = gb(total);
    format!("{}/{} GB", gb(used), whole.strip_suffix(".0").unwrap_or(&whole))
}

/// `1 core`, `8 cores`.
pub fn cores_text(n: usize) -> String {
    if n == 1 { "1 core".into() } else { format!("{n} cores") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_is_weighed_by_ticks_and_each_core_has_its_own_share() {
        assert_eq!(busy(&[(100, 100), (0, 100), (50, 100), (10, 100)]), Some((40, vec![100, 0, 50, 10])));
        assert_eq!(busy(&[(9, 10), (0, 0)]), Some((90, vec![90, 0])), "a core with no tick is idle");
        assert_eq!((busy(&[(0, 0)]), busy(&[])), (None, None));
        assert_eq!((share(u64::MAX, u64::MAX), share(5, 0), share(9, 3)), (100, 0, 100));
    }

    #[test]
    fn a_core_heats_from_idle_to_pegged() {
        let at = |p| Heat::of(p).word();
        assert_eq!([at(0), at(9), at(10), at(59)], ["idle", "idle", "working", "working"]);
        assert_eq!([at(60), at(89), at(90), at(255)], ["busy", "busy", "pegged", "pegged"]);
    }

    #[test]
    fn memory_is_said_as_it_is_sold() {
        let gb = 1u64 << 30;
        assert_eq!(ram_text((gb * 224 / 10, 36 * gb)), "22.4/36 GB");
        assert_eq!(ram_text((2 * gb, gb * 76 / 10)), "2.0/7.6 GB");
        assert_eq!((cores_text(1), cores_text(8)), ("1 core".into(), "8 cores".into()));
    }
}
