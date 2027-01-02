//! The commit ranges behind the code city: a repository's newest commits over equal steps of time, the
//! newest on the right, as two rows of blocks in a ring round it. The front is as tall as the lines changed, the back as the
//! number of commits.

use std::collections::HashSet;
use std::f32::consts::TAU;

use crate::space::{Camera, Fit, View, dot, sub, unit};

/// The most commits read, and the bars they are shared over.
pub const COMMITS: usize = 400;
pub const BARS: usize = 168;

/// A commit: when (seconds since 1970), the lines it added and removed, and whether it touched the
/// change on show (`touching`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Commit {
    pub at: u64,
    pub added: u64,
    pub removed: u64,
    pub related: bool,
}

/// A commit's lines and files, as git counts them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counted {
    pub added: u64,
    pub removed: u64,
    /// Its paths; none kept past `MOST_FILES`.
    pub files: Vec<String>,
}

/// A commit of more paths than this (a renamed file has two) is a sweep: it says nothing of any one of them.
const MOST_FILES: usize = 100;

/// A bar's time: its commits, their lines, and how tall it stands (0 to 1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bar {
    pub commits: u32,
    pub added: u64,
    pub removed: u64,
    pub height: f32,
    /// Those of its commits that touched the change on show.
    pub related: u32,
}

/// A bar of the front row, or of the back one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum At {
    Lines(usize),
    Commits(usize),
}

/// What a bar's lines say: more added, more removed, or about as many of each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Grew,
    Shrank,
    Even,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ranges {
    /// Oldest first: `BARS` by lines, and half as many by commits.
    pub lines: Vec<Bar>,
    pub commits: Vec<Bar>,
    /// No commit touched the change's files: `related` counts those that touched its folders.
    pub by_folder: bool,
    /// The first and last commit's time.
    pub span: (u64, u64),
}

impl Bar {
    pub fn tone(&self) -> Tone {
        let (all, net) = (self.added + self.removed, self.added.abs_diff(self.removed));
        // Under a fifth of what changed: neither.
        match self.added > self.removed {
            _ if net * 5 <= all => Tone::Even,
            true => Tone::Grew,
            false => Tone::Shrank,
        }
    }
}

/// Which of `commits` (their files) touched one of the files of `change`; where none did (new files alone), one of
/// their folders, and says so. A file at the top has no folder: all are in it.
pub fn touching(commits: &[&[String]], change: &[&str]) -> (Vec<bool>, bool) {
    let any = |of: &dyn Fn(&str) -> bool| -> Vec<bool> {
        commits.iter().map(|files| files.iter().any(|file| of(file))).collect()
    };
    let files: HashSet<&str> = change.iter().copied().collect();
    let same = any(&|file| files.contains(file));
    if same.contains(&true) {
        return (same, false);
    }
    fn folder(file: &str) -> Option<&str> {
        file.rsplit_once('/').map(|(folder, _)| folder)
    }
    let folders: HashSet<&str> = change.iter().filter_map(|file| folder(file)).collect();
    (any(&|file| folder(file).is_some_and(|folder| folders.contains(folder))), true)
}

/// The ranges of `commits`, in any order. None for fewer than two times: no range to draw.
pub fn ranges(commits: &[Commit]) -> Option<Ranges> {
    let from = commits.iter().map(|c| c.at).min()?;
    let to = commits.iter().map(|c| c.at).max().filter(|to| *to > from)?;
    let row = |bars: usize, size: &dyn Fn(&Bar) -> f32| {
        let mut row = vec![Bar::default(); bars];
        for commit in commits {
            let share = (commit.at - from) as f64 / (to - from) as f64;
            let bar = &mut row[((share * bars as f64) as usize).min(bars - 1)];
            bar.commits += 1;
            bar.related += u32::from(commit.related);
            bar.added = bar.added.saturating_add(commit.added);
            bar.removed = bar.removed.saturating_add(commit.removed);
        }
        stand(&mut row, size);
        row
    };
    Some(Ranges {
        lines: row(BARS, &|bar| bar.added.saturating_add(bar.removed) as f32),
        commits: row(BARS / 2, &|bar| bar.commits as f32),
        by_folder: false,
        span: (from, to),
    })
}

impl Ranges {
    /// When a bar begins and ends.
    pub fn time(&self, at: At) -> (u64, u64) {
        let (i, bars) = match at {
            At::Lines(i) => (i, self.lines.len()),
            At::Commits(i) => (i, self.commits.len()),
        };
        let at = |i: usize| self.span.0 + ((self.span.1 - self.span.0) as u128 * i as u128 / bars as u128) as u64;
        (at(i), at(i + 1))
    }

    pub fn bar(&self, at: At) -> Bar {
        match at {
            At::Lines(i) => self.lines[i],
            At::Commits(i) => self.commits[i],
        }
    }
}

/// Where the ranges stand: on the ground in a ring round the city, fixed there as its buildings are. The ring
/// holds them twice, half of it each, so one is behind the city from any side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    pub middle: [f32; 3],
    /// The front row's inner faces'.
    pub radius: f32,
    /// The share of its part each of the ring's ranges fills.
    filled: f32,
    /// The repository's mark stands over it: not where an agent at no file floats.
    pub mark: bool,
}

/// How many times the ring holds the ranges, and the most and least of its part each fills: a gap parts the
/// newest commits from the oldest, wider where a narrow picture would cut both off.
pub const TURNS: usize = 2;
const FILLED: (f32, f32) = (0.96, 0.3);
/// Its radius, in the city's (its middle to a corner), and its tallest bar, in its own.
const ROUND: f32 = 1.22;
const HIGH: f32 = 0.17;
/// How far the back row stands behind the front one's faces, in radii.
const BACK: f32 = 0.055;
/// How deep a bar is, in radii.
pub const DEEP: f32 = 0.03;
/// How squarely a bar's inside is seen where it starts to show, and where it is whole: those between the
/// camera and the city are not drawn, those at its sides fade.
const FACING: (f32, f32) = (0.02, 0.3);

/// One of the ring's bars: which of its ranges, and which bar of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stood {
    pub turn: usize,
    pub at: At,
}

impl Ring {
    /// The ring of a city fitted as `fit` in a picture `aspect` wide to 1 tall: the same from any side.
    pub fn of(fit: &Fit, aspect: f32, mark: bool) -> Ring {
        let [x, _, z] = fit.target;
        let mut ring = Ring { middle: [x, 0., z], radius: x.hypot(z) * ROUND, filled: FILLED.0, mark };
        // All of it in the picture as the city is first seen.
        let first = fit.camera(&View::default(), aspect);
        let out = |ring: &Ring| {
            let at = first.project(ring.point(0, 1., 0., ring.row(At::Commits(0))));
            at.is_none_or(|(x, _)| x > 0.98)
        };
        while ring.filled > FILLED.1 && out(&ring) {
            ring.filled -= 0.02;
        }
        ring
    }

    /// The share of its ranges as long as its tallest bar is high.
    pub fn square(&self) -> f32 {
        HIGH / (PART * self.filled)
    }

    fn high(&self) -> f32 {
        self.radius * HIGH
    }

    /// The radius a row's inner faces stand at.
    pub fn row(&self, at: At) -> f32 {
        self.radius * if matches!(at, At::Commits(_)) { 1. + BACK } else { 1. }
    }

    /// The point `along` ranges `turn` (0 the oldest, on the left seen from the city), `up` of the tallest
    /// bar, at `radius`.
    pub fn point(&self, turn: usize, along: f32, up: f32, radius: f32) -> [f32; 3] {
        let (sin, cos) = (middle(turn) - (along - 0.5) * PART * self.filled).sin_cos();
        [self.middle[0] + sin * radius, up * self.high(), self.middle[2] + cos * radius]
    }

    /// How much of a bar standing at `foot` shows to `eye`: all behind the city, none before it.
    pub fn shown(&self, foot: [f32; 3], eye: [f32; 3]) -> f32 {
        let (out, look) = (unit(sub(foot, self.middle)), unit(sub(foot, [eye[0], 0., eye[2]])));
        let t = ((dot(out, look) - FACING.0) / (FACING.1 - FACING.0)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }

    /// The bar of `ranges` seen at a point of the picture, its front or its roof: a front one, a back one
    /// over it, or a low front one the point is just over. The hair between two is the nearer one's.
    pub fn bar(&self, ranges: &Ranges, camera: &Camera, x: f32, y: f32) -> Option<Stood> {
        let (ray, eye) = (camera.ray(x, y), sub(camera.eye, self.middle));
        let (a, b) = (ray[0] * ray[0] + ray[2] * ray[2], eye[0] * ray[0] + eye[2] * ray[2]);
        // How far along the ray it leaves the ring at `radius`; none for one that passes beside it (NaN).
        let leaves = |radius: f32| {
            let far = ((b * b - a * (eye[0] * eye[0] + eye[2] * eye[2] - radius * radius)).sqrt() - b) / a;
            (far > 0. && far.is_finite()).then_some(far)
        };
        let up = |far: f32| (eye[1] + ray[1] * far) / self.high();
        // The bar whose bearing that is, if it is no gap's.
        let bearing = |of: fn(usize) -> At, far: f32| {
            let (x, z) = (eye[0] + ray[0] * far, eye[2] + ray[2] * far);
            let part = (middle(0) + PART / 2. - x.atan2(z)).rem_euclid(TAU) / PART;
            let along = (part.fract() - 0.5) / self.filled + 0.5;
            let bars = if matches!(of(0), At::Lines(_)) { ranges.lines.len() } else { ranges.commits.len() };
            let foot = self.point(part as usize % TURNS, along, 0., self.radius);
            let seen = (0. ..1.).contains(&along) && self.shown(foot, camera.eye) > 0.2;
            seen.then(|| Stood { turn: part as usize % TURNS, at: of((along * bars as f32) as usize) })
        };
        let row = |of: fn(usize) -> At| {
            let (near, deep) = (leaves(self.row(of(0)))?, leaves(self.row(of(0)) + self.radius * DEEP)?);
            let face = bearing(of, near).filter(|bar| (0. ..=ranges.bar(bar.at).height).contains(&up(near)));
            // Down through the top of one.
            let roof = || {
                [bearing(of, near), bearing(of, deep)].into_iter().flatten().find(|bar| {
                    let far = (ranges.bar(bar.at).height * self.high() - eye[1]) / ray[1];
                    ray[1] < 0. && (near..=deep).contains(&far) && bearing(of, far) == Some(*bar)
                })
            };
            face.or_else(roof).filter(|bar| ranges.bar(bar.at).height > 0.)
        };
        let low = || {
            let near = leaves(self.radius)?;
            bearing(At::Lines, near).filter(|bar| (0. ..=0.25).contains(&up(near)) && ranges.bar(bar.at).commits > 0)
        };
        row(At::Lines).or_else(|| row(At::Commits)).or_else(low)
    }
}

/// A part of the ring, in radians.
const PART: f32 = TAU / TURNS as f32;

/// The bearing of the middle of ranges `turn`: the first's behind the city as it is first seen.
fn middle(turn: usize) -> f32 {
    View::default().yaw.to_radians() + turn as f32 * PART
}

/// Each bar's height by its `size`, on a log scale (one huge commit does not flatten the rest), half its
/// own and half its neighbourhood's: spikes stand in ranges, quiet hours in valleys. The fewer the bars
/// with a commit, the wider the neighbourhood and the more it counts: hills, not lone spikes.
fn stand(row: &mut [Bar], size: &dyn Fn(&Bar) -> f32) {
    let busy = row.iter().filter(|bar| bar.commits > 0).count().max(1);
    let gap = row.len() as f32 / busy as f32;
    let (wide, alone) = (gap.max(2.5), 0.5 / gap.max(1.));
    let reach = (wide * 2.5) as isize;
    let own: Vec<f32> = row.iter().map(|bar| (1. + size(bar)).ln()).collect();
    let weight = |by: isize| (-((by * by) as f32) / (2. * wide * wide)).exp();
    let around = |i: usize| {
        let near = (-reach..=reach).filter_map(|by| Some((own.get(i.checked_add_signed(by)?)?, weight(by))));
        let (sum, all) = near.fold((0., 0.), |(sum, all), (h, w)| (sum + h * w, all + w));
        sum / all
    };
    let mixed: Vec<f32> = own.iter().enumerate().map(|(i, h)| h * alone + around(i) * (1. - alone)).collect();
    let most = mixed.iter().copied().fold(0., f32::max);
    for (bar, h) in row.iter_mut().zip(mixed) {
        bar.height = if most > 0. { h / most } else { 0. };
    }
}

/// From `git log -z --numstat --format=%x01%H`: each commit's hash, the lines it added and removed and its
/// files. A binary file (`-`) has no lines. `-z`: paths as they are, none quoted.
pub fn numstat(log: &str) -> Vec<(String, Counted)> {
    let mut all: Vec<(String, Counted)> = Vec::new();
    for said in log.split('\0') {
        // The new line is git's, before a commit's first file.
        let said = said.strip_prefix('\n').unwrap_or(said);
        if let Some(hash) = said.strip_prefix('\x01') {
            all.push((hash.to_string(), Counted::default()));
        } else if let (Some((_, commit)), Some((file, lines))) = (all.last_mut(), crate::atlas::numstat_record(said)) {
            let (added, removed) = lines.unwrap_or_default();
            commit.added = commit.added.saturating_add(added);
            commit.removed = commit.removed.saturating_add(removed);
            // One past the most says it is over it.
            if commit.files.len() <= MOST_FILES {
                commit.files.push(file.to_string());
            }
        }
    }
    for (_, commit) in all.iter_mut().filter(|(_, commit)| commit.files.len() > MOST_FILES) {
        commit.files = Vec::new();
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(at: u64, added: u64, removed: u64) -> Commit {
        Commit { at, added, removed, related: false }
    }

    #[test]
    fn commits_share_out_over_equal_steps_of_time() {
        assert_eq!(ranges(&[]), None);
        assert_eq!(ranges(&[commit(5, 1, 0), commit(5, 2, 0)]), None, "one moment is no range");
        let r = ranges(&[commit(1680, 9, 1), commit(0, 3, 0), commit(1, 0, 4), commit(840, 5, 5)]).unwrap();
        assert_eq!((r.lines.len(), r.commits.len(), r.span), (BARS, BARS / 2, (0, 1680)));
        let first = r.lines[0];
        assert_eq!((first.commits, first.added, first.removed), (2, 3, 4));
        assert_eq!((r.lines[84].added, r.lines[BARS - 1].added), (5, 9), "the last commit is in the last bar");
        assert_eq!(r.commits.iter().map(|b| b.commits).sum::<u32>(), 4);
        let time = |i| r.time(At::Lines(i));
        assert_eq!((time(0), time(BARS - 1).1, r.time(At::Commits(1))), ((0, 10), 1680, (20, 40)));
    }

    #[test]
    fn bars_stand_from_nothing_to_one_in_ranges() {
        let mut all = vec![commit(0, 1, 0), commit(840, 1_000_000, 0), commit(1680, 20, 0)];
        // A commit in every bar: narrow ranges.
        all.extend((0..168).map(|i| commit(i * 10, 0, 0)));
        let r = ranges(&all).unwrap();
        let h = |i: usize| r.lines[i].height;
        assert!(r.lines.iter().all(|b| (0. ..=1.).contains(&b.height)));
        assert!(h(84) == 1. && h(80) > 0. && h(80) < h(82) && h(60) == 0., "a peak with slopes, a valley past them");
        assert!(h(BARS - 1) > 0.1, "a small commit is seen beside a huge one");
        let few = ranges(&all[..3]).unwrap();
        assert!(few.lines.iter().all(|b| b.height > 0.), "three commits: hills with no gap");
        // Commits of no lines (empty ones): no height, none not a number.
        let r = ranges(&[commit(0, 0, 0), commit(9, 0, 0)]).unwrap();
        assert!(r.lines.iter().all(|b| b.height == 0.) && r.commits[0].height == 1.);
    }

    #[test]
    fn a_bars_tone_is_what_it_mostly_did() {
        let tone = |added, removed| Bar { added, removed, ..Bar::default() }.tone();
        assert_eq!(
            [tone(10, 2), tone(2, 10), tone(10, 9), tone(0, 0)],
            [Tone::Grew, Tone::Shrank, Tone::Even, Tone::Even]
        );
    }

    /// A made-up city's fit, as its scene has it.
    fn fit() -> Fit {
        let files: Vec<(String, u64)> = (0..60).map(|i| (format!("d{}/f{i}.rs", i % 7), 900)).collect();
        let plan = crate::atlas::atlas(&crate::atlas::repo(&files));
        crate::scene::scene(&plan, &[], 1.5, &View::default()).fit.unwrap()
    }

    /// The bars are things on the ground: a turned, panned or zoomed camera moves none.
    #[test]
    fn a_ridge_is_behind_the_city_from_any_side_and_none_before_it() {
        let fit = fit();
        let ring = Ring::of(&fit, 1.5, true);
        for yaw in (0..360).step_by(15) {
            let view = View { yaw: yaw as f32, ..View::default() };
            let camera = fit.camera(&view, 1.5);
            let (sin, cos) = view.yaw.to_radians().sin_cos();
            let toward = |by: f32| [ring.middle[0] + sin * by, 0., ring.middle[2] + cos * by];
            let shown = |by: f32| ring.shown(toward(by), camera.eye);
            assert_eq!((shown(ring.radius), shown(-ring.radius)), (1., 0.), "{yaw}");
            // Over the city in the picture, in it.
            let (behind, corner) = (camera.project(toward(ring.radius)).unwrap(), fit.target[0].hypot(fit.target[2]));
            assert!(behind.1 > 0.02 && behind.1 < camera.project(toward(corner)).unwrap().1, "{yaw} {behind:?}");
        }
        assert!(ring.radius > fit.target[0].hypot(fit.target[2]), "past its corners");
        let inside = fit.camera(&View { zoom: 0.2, ..View::default() }, 1.5);
        let all = (0..36).map(|i| ring.shown(ring.point(i % 2, i as f32 / 36., 0., ring.radius), inside.eye));
        assert!(all.into_iter().all(|shown| shown > 0.), "from inside the ring, all of it");
        // A narrow picture has its ends in it too.
        for aspect in [0.7, 1., 1.5, 2.4] {
            let (ring, camera) = (Ring::of(&fit, aspect, true), fit.camera(&View::default(), aspect));
            let end = |along: f32| camera.project(ring.point(0, along, 0., ring.radius)).unwrap().0;
            assert!(end(0.) > 0. && end(0.) < 0.3 && end(1.) < 1. && end(1.) > 0.7, "{aspect}");
        }
    }

    #[test]
    fn a_point_on_a_bar_finds_it() {
        let mut all = vec![commit(0, 1, 0), commit(840, 900, 0), commit(1680, 20, 0)];
        all.extend((0..168).map(|i| commit(i * 10, 0, 0)));
        let (r, fit) = (ranges(&all).unwrap(), fit());
        let ring = Ring::of(&fit, 1.5, true);
        for (turn, yaw) in [(0, 0.), (1, 180.)] {
            let camera = fit.camera(&View { yaw: View::default().yaw + yaw, ..View::default() }, 1.5);
            let at = |row: At, bar: f32, up: f32| {
                let (x, y) = camera.project(ring.point(turn, (bar + 0.5) / BARS as f32, up, ring.row(row))).unwrap();
                ring.bar(&r, &camera, x, y)
            };
            let (lines, commits) = (At::Lines(0), At::Commits(0));
            let stood = |at| Some(Stood { turn, at });
            assert_eq!(at(lines, 84., 0.9), stood(At::Lines(84)));
            for bar in (0..BARS).filter(|bar| r.lines[*bar].height > 0.1 && (30..140).contains(bar)) {
                let up = r.lines[bar].height / 2.;
                assert_eq!(at(lines, bar as f32, up), stood(At::Lines(bar)), "{up}");
            }
            // Its roof, from any height: never the one behind it.
            for pitch in [25., 38., 60., 80.] {
                let camera = fit.camera(&View { yaw: View::default().yaw + yaw, pitch, ..View::default() }, 1.5);
                let bar = r.lines[84];
                let roof = ring.point(turn, 84.5 / BARS as f32, bar.height, ring.radius * (1. + DEEP / 2.));
                let (x, y) = camera.project(roof).unwrap();
                assert_eq!(ring.bar(&r, &camera, x, y), stood(At::Lines(84)), "{pitch}");
            }
            // No lines there: its commits, behind, are what is seen.
            assert_eq!((at(commits, 60.5, 0.5), at(commits, 60.5, 1.3)), (stood(At::Commits(30)), None));
            assert_eq!(at(lines, 84., -0.1), None, "the ground");
            let left = camera.project(ring.point(turn, 0.4, 0., ring.radius)).unwrap().0;
            assert!(
                left < camera.project(ring.point(turn, 0.6, 0., ring.radius)).unwrap().0,
                "the newest on the right"
            );
        }
        // The camera's own side has none to point at.
        let camera = fit.camera(&View::default(), 1.5);
        let (x, y) = camera.project(ring.point(1, 0.5, 0.5, ring.radius)).unwrap_or((0.5, 1.4));
        assert_eq!(ring.bar(&r, &camera, x, y), None);
    }

    #[test]
    fn numstat_adds_up_a_commits_files() {
        let log = "\x01aa\0\n3\t1\tsrc/a.rs\0-\t-\tlogo.png\02\t0\ta \"b\"\t\n\\c\0\x01bb\0\x01cc\0\n0\t7\tb\0";
        let of = |added, removed, files: &[&str]| Counted {
            added,
            removed,
            files: files.iter().map(|file| file.to_string()).collect(),
        };
        let first = of(5, 1, &["src/a.rs", "logo.png", "a \"b\"\t\n\\c"]);
        assert_eq!(numstat(log), [("aa".into(), first), ("bb".into(), of(0, 0, &[])), ("cc".into(), of(0, 7, &["b"]))]);
        // A sweep keeps its lines, no file.
        let sweep = |n: usize| "\x01aa\0\n".to_string() + &"1\t0\tf\0".repeat(n);
        let kept = |n| numstat(&sweep(n)).remove(0).1;
        assert_eq!((kept(MOST_FILES).files.len(), kept(MOST_FILES + 1)), (MOST_FILES, of(101, 0, &[])));
    }

    /// A commit is related by a file of the change, by a folder only where no commit has one of its files.
    #[test]
    fn commits_that_touched_the_change_are_related() {
        let commits: Vec<Vec<String>> = [&["src/a.rs", "x"][..], &["src/b.rs"], &["docs/c.md"], &[]]
            .map(|files| files.iter().map(|f| f.to_string()).collect())
            .to_vec();
        let commits: Vec<&[String]> = commits.iter().map(|files| &files[..]).collect();
        let related = |change: &[&str]| touching(&commits, change);
        assert_eq!(related(&["src/a.rs", "src/new.rs"]), (vec![true, false, false, false], false));
        assert_eq!(related(&["src/new.rs"]), (vec![true, true, false, false], true), "a new file: its folder's");
        assert_eq!((related(&["new.rs"]).0, related(&[]).0), (vec![false; 4], vec![false; 4]));

        let mut all = vec![commit(0, 3, 0), commit(840, 5, 5), commit(1680, 9, 1)];
        all[1].related = true;
        let r = ranges(&all).unwrap();
        assert_eq!((r.lines[84].related, r.lines[0].related), (1, 0));
        assert_eq!(r.commits.iter().map(|bar| bar.related).sum::<u32>(), 1);
    }
}
