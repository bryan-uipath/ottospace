//! Test support for the property tests: a seeded generator, hostile strings, a shrinker. No
//! crate for it: the core depends on std and serde only, and this is 100 lines.

use std::cell::Cell;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;

/// splitmix64: the same numbers for the same seed, on every machine.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 0 up to, not including, `n`. `n` 0: 0.
    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    /// A number from `from` up to `to`.
    pub(crate) fn within(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// True one time in `n`.
    pub(crate) fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    pub(crate) fn coin(&mut self) -> bool {
        self.one_in(2)
    }

    pub(crate) fn pick<T: Clone>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())].clone()
    }

    /// `some()` half the time.
    pub(crate) fn maybe<T>(&mut self, some: impl FnOnce(&mut Self) -> T) -> Option<T> {
        self.coin().then(|| some(self))
    }

    /// Up to `most` of `one()`.
    pub(crate) fn some<T>(&mut self, most: usize, mut one: impl FnMut(&mut Self) -> T) -> Vec<T> {
        (0..self.below(most + 1)).map(|_| one(self)).collect()
    }
}

/// Pieces of text that break code which counts bytes, splits at spaces or trusts a name.
pub(crate) const HOSTILE: &[&str] = &[
    "👨‍👩‍👧‍👦",
    "🏳️‍🌈",
    "e\u{301}",
    "a\u{300}\u{301}\u{302}",
    "שלום",
    "مرحبا",
    "\u{202e}abc",
    "\0",
    "\u{1b}[31m",
    "\r\n",
    "\t",
    "\u{7f}",
    " ",
    "  ",
    "\\ ",
    "\\",
    "/",
    "~/",
    "/src/export,",
    "../..",
    "#x",
    ">y",
    "@z",
    "/p",
    "$s",
    "p1",
    "#",
    ">",
    "@",
    "$",
    "#123",
    "ß",
    "İ",
    "ǅ",
    "\u{feff}",
    "\u{200b}",
    "a",
    "S",
    "q",
    "\"",
    "'",
    ".",
    ",",
];

/// A hostile string: empty one time in 8, very long one in 16, else a few pieces.
pub(crate) fn hostile(rng: &mut Rng) -> String {
    match rng.below(16) {
        0 | 1 => String::new(),
        2 => rng.pick(HOSTILE).repeat(600 + rng.below(600)),
        _ => (0..1 + rng.below(4)).map(|_| rng.pick(HOSTILE)).collect(),
    }
}

/// `run`'s result, or the message of its panic. Nothing is printed for the panic: a shrink
/// makes hundreds.
pub(crate) fn caught<R>(run: impl FnOnce() -> R) -> Result<R, String> {
    thread_local!(static QUIET: Cell<bool> = const { Cell::new(false) });
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let before = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if !QUIET.with(Cell::get) {
                before(info);
            }
        }));
    });
    QUIET.with(|quiet| quiet.set(true));
    let result = panic::catch_unwind(AssertUnwindSafe(run));
    QUIET.with(|quiet| quiet.set(false));
    result.map_err(|panic| {
        let text =
            panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()));
        format!("panicked: {}", text.unwrap_or_default())
    })
}

/// The steps of `steps` that still fail: runs of them are dropped, long runs first, while
/// `fails` goes on saying so. Not the least possible, but every step left is needed.
pub(crate) fn shrink<T: Clone>(mut steps: Vec<T>, fails: impl Fn(&[T]) -> bool) -> Vec<T> {
    let mut run = (steps.len() / 2).max(1);
    loop {
        let (mut at, mut dropped) = (0, false);
        while at < steps.len() {
            let end = (at + run).min(steps.len());
            let without = [&steps[..at], &steps[end..]].concat();
            if fails(&without) {
                (steps, dropped) = (without, true);
            } else {
                at = end;
            }
        }
        if run == 1 && !dropped {
            return steps;
        }
        run = (run / 2).max(1);
    }
}

/// How many sequences run at once: `OTTOSPACE_PROP_WORKERS` (1 up to every core), else every core in
/// CI and a quarter of them elsewhere, so a local run leaves the machine usable.
pub(crate) fn workers() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let asked = std::env::var("OTTOSPACE_PROP_WORKERS").ok().and_then(|n| n.parse::<usize>().ok());
    workers_of(cores, asked, std::env::var_os("CI").is_some())
}

/// `workers`, of what the machine and the environment say.
fn workers_of(cores: usize, asked: Option<usize>, ci: bool) -> usize {
    let default = if ci { cores } else { cores.div_ceil(4) };
    asked.filter(|n| *n > 0).map_or(default, |n| n.min(cores))
}

/// Runs `one(seed)` for `count` seeds from `first`, on `workers()` threads. The failure of the lowest
/// seed, if any failed.
pub(crate) fn each_seed<F: Send>(first: u64, count: u64, one: impl Fn(u64) -> Option<F> + Sync) -> Option<F> {
    let workers = workers() as u64;
    let failures: Vec<(u64, F)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|worker| {
                let one = &one;
                scope.spawn(move || {
                    let seeds = (0..count).filter(|n| n % workers == worker).map(|n| first + n);
                    seeds.filter_map(|seed| Some((seed, one(seed)?))).next()
                })
            })
            .collect();
        // A worker that panicked (in `one`, or in making its report) fails the run: it is not
        // a seed that passed.
        let joined =
            handles.into_iter().map(|handle| handle.join().unwrap_or_else(|panic| panic::resume_unwind(panic)));
        joined.flatten().collect()
    });
    failures.into_iter().min_by_key(|(seed, _)| *seed).map(|(_, failure)| failure)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_run_takes_a_quarter_of_the_cores() {
        assert_eq!((workers_of(14, None, false), workers_of(1, None, false)), (4, 1));
        assert_eq!(workers_of(14, None, true), 14, "CI takes every core");
        // What is asked for wins, up to every core; 0 asks for nothing.
        assert_eq!((workers_of(14, Some(9), false), workers_of(14, Some(99), false)), (9, 14));
        assert_eq!(workers_of(14, Some(0), false), 4);
    }

    #[test]
    fn a_seed_that_panics_fails_the_run() {
        let run = || {
            each_seed(0, 40, |seed| -> Option<u64> {
                if seed == 7 { panic!("seed {seed}") } else { None }
            })
        };
        assert_eq!(caught(run), Err("panicked: seed 7".to_string()));
        // The failure of the lowest seed, and none when every seed passes.
        assert_eq!(each_seed(0, 40, |seed| (seed % 10 == 3).then_some(seed)), Some(3));
        assert_eq!(each_seed(0, 40, |_| None::<u64>), None);
    }
}
