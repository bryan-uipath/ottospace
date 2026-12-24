//! The commit ranges behind the code city: a repository's newest commits over equal steps of time, the
//! newest on the right, as two rows of bars. The front is as tall as the lines changed, the back as the
//! number of commits.

use std::collections::HashSet;

use crate::scene::{Camera, Fit, View, cross, dot, sub, unit};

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

/// Where the ranges stand: behind the city, its foot on the ground, square to the camera wherever it
/// goes: its bars are upright in the picture. `up` is its tallest bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wall {
    pub left: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    /// How much it shows: none once the camera is near the city.
    pub shown: f32,
    /// The repository's mark stands over it: not where an agent at no file floats.
    pub mark: bool,
}

/// Its foot and height in the whole city's picture, as shares of the picture's height.
const FOOT: f32 = 0.28;
const HIGH: f32 = 0.125;
/// How far behind the city's middle it may stand: past its corners, not lost in the distance.
const BEHIND: (f32, f32) = (1., 2.);
/// The share of the picture's width it leaves on each side.
const SIDE: f32 = 0.04;
/// The zooms it starts to show at and shows whole.
const NEAR: (f32, f32) = (0.3, 0.75);

impl Wall {
    /// The wall of `view` of a city fitted as `fit`. Its size and place are the whole city's from this
    /// side, so a zoom goes past it as past the city. A pan does not: it would swing across the picture
    /// as the city turned about the point panned to. None too near to show it.
    pub fn of(fit: &Fit, view: &View, aspect: f32) -> Option<Wall> {
        let t = ((view.zoom - NEAR.0) / (NEAR.1 - NEAR.0)).clamp(0., 1.);
        let shown = t * t * (3. - 2. * t);
        if shown == 0. {
            return None;
        }
        let whole = fit.camera(&View { yaw: view.yaw, pitch: view.pitch, ..View::default() }, aspect);
        let (sin, cos) = view.yaw.to_radians().sin_cos();
        let (away, across) = ([sin, 0., cos], [-cos, 0., sin]);
        let middle = [whole.target[0], 0., whole.target[2]];
        let far = whole.ground(0.5, FOOT).map_or(BEHIND.1, |[x, z]| dot(sub([x, 0., z], middle), away));
        let by =
            |from: [f32; 3], axis: [f32; 3], n: f32| -> [f32; 3] { std::array::from_fn(|i| from[i] + axis[i] * n) };
        let foot = by(middle, away, far.clamp(BEHIND.0, BEHIND.1));
        // Its size where it stands: the height of the whole city's picture there, from the lens.
        let tall = 2. * (whole.fov / 2.).tan() * dot(sub(foot, whole.eye), unit(sub(whole.target, whole.eye)));
        let half = (0.5 - SIDE) * tall * aspect;
        let up = cross(across, unit(sub(whole.target, whole.eye)));
        let up = by([0.; 3], up, HIGH * tall);
        // Moved with the camera; then as far behind the city as before, larger: the same picture.
        let camera = fit.camera(view, aspect);
        let forward = unit(sub(camera.target, camera.eye));
        let depth = |p: [f32; 3]| dot(sub(p, camera.eye), forward);
        let foot = [foot[0] + view.pan[0], foot[1] + view.elevation, foot[2] + view.pan[1]];
        let larger = (depth(by(middle, away, BEHIND.0)) / depth(foot)).max(1.);
        let foot = by(camera.eye, sub(foot, camera.eye), larger);
        let (half, up) = (half * larger, up.map(|v| v * larger));
        Some(Wall { left: by(foot, across, -half), right: by(foot, across, half), up, shown, mark: true })
    }

    /// Where a point of the picture is on it: along its foot and up its bars, as shares.
    pub fn at(&self, camera: &Camera, x: f32, y: f32) -> Option<[f32; 2]> {
        let along = sub(self.right, self.left);
        let ray = camera.ray(x, y);
        let normal = cross(along, self.up);
        let t = dot(sub(self.left, camera.eye), normal) / dot(ray, normal);
        let p: [f32; 3] = (t.is_finite() && t > 0.).then(|| std::array::from_fn(|i| camera.eye[i] + ray[i] * t))?;
        let share = |axis: [f32; 3]| dot(sub(p, self.left), axis) / dot(axis, axis);
        Some([share(along), share(self.up)])
    }

    /// How much of its foot is as long as its bars are high, in the whole city's picture.
    pub fn square(&self, aspect: f32) -> f32 {
        HIGH / ((1. - 2. * SIDE) * aspect)
    }

    /// The point `along` its foot and `up` its bars.
    pub fn point(&self, along: f32, up: f32) -> [f32; 3] {
        std::array::from_fn(|i| self.left[i] + (self.right[i] - self.left[i]) * along + self.up[i] * up)
    }
}

impl Ranges {
    /// The bar seen at `[along, up]` its wall: the front one, the back one over it, or a low front one
    /// the point is just over.
    pub fn bar_at(&self, [along, up]: [f32; 2]) -> Option<At> {
        if !(0. ..1.).contains(&along) || up < 0. {
            return None;
        }
        let front = (along * self.lines.len() as f32) as usize;
        let back = (along * self.commits.len() as f32) as usize;
        let line = self.lines[front];
        match () {
            _ if up <= line.height => Some(At::Lines(front)),
            _ if up <= self.commits[back].height => Some(At::Commits(back)),
            _ => (up <= 0.25 && line.commits > 0).then_some(At::Lines(front)),
        }
    }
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

    #[test]
    fn the_wall_stands_behind_the_city_facing_the_camera_from_any_side() {
        let fit = fit();
        for yaw in [34., 120., 275.] {
            let view = View { yaw, ..View::default() };
            let (camera, wall) = (fit.camera(&view, 1.5), Wall::of(&fit, &view, 1.5).unwrap());
            let (left, right) = (camera.project(wall.left).unwrap(), camera.project(wall.right).unwrap());
            assert!((left.0 - SIDE).abs() < 1e-3 && (right.0 - 1. + SIDE).abs() < 1e-3, "{left:?} {right:?}");
            assert!((left.1 - right.1).abs() < 1e-3 && left.1 < 0.4, "level, over the city");
            let top = camera.project(wall.point(0.5, 1.)).unwrap();
            assert!((left.1 - top.1 - HIGH).abs() < 1e-3 && wall.shown == 1.);
            // A point of the picture is found on it again.
            let [along, up] = wall.at(&camera, top.0, top.1).unwrap();
            assert!((along - 0.5).abs() < 1e-3 && (up - 1.).abs() < 1e-3);
        }
        let near = |zoom| Wall::of(&fit, &View { zoom, ..View::default() }, 1.5);
        assert!(near(0.2).is_none() && near(0.5).unwrap().shown < 1.);
    }

    /// Turned about a point off the city's middle, it stays where it is in the picture, behind the city.
    #[test]
    fn the_wall_holds_still_as_the_city_turns_about_any_point() {
        let fit = fit();
        for (zoom, pan) in [(1., [0., 0.]), (0.8, [0.4, -0.3]), (0.5, [-0.7, 0.45])] {
            let at = |yaw: f32| {
                let view = View { yaw, zoom, pan, elevation: 0.1, ..View::default() };
                let (camera, wall) = (fit.camera(&view, 1.5), Wall::of(&fit, &view, 1.5).unwrap());
                let (sin, cos) = yaw.to_radians().sin_cos();
                let forward = unit(sub(camera.target, camera.eye));
                let depth = |p: [f32; 3]| dot(sub(p, camera.eye), forward);
                let rear = [fit.target[0] + sin * BEHIND.0, 0., fit.target[2] + cos * BEHIND.0];
                assert!(depth(wall.point(0.5, 0.)) >= depth(rear) - 1e-3, "behind the city at {yaw}");
                [wall.point(0., 0.), wall.point(1., 0.), wall.point(0., 1.)].map(|p| camera.project(p).unwrap())
            };
            let first = at(0.);
            for yaw in (10..360).step_by(10) {
                for ((x, y), (was_x, was_y)) in at(yaw as f32).into_iter().zip(first) {
                    assert!((x - was_x).abs() < 1e-3 && (y - was_y).abs() < 1e-3, "{zoom} {pan:?} {yaw}");
                }
            }
        }
    }

    #[test]
    fn a_point_on_a_bar_finds_it() {
        let mut all = vec![commit(0, 1, 0), commit(840, 900, 0), commit(1680, 20, 0)];
        all.extend((0..168).map(|i| commit(i * 10, 0, 0)));
        let r = ranges(&all).unwrap();
        let at = |bar: f32, up: f32| r.bar_at([(bar + 0.5) / 168., up]);
        assert_eq!(at(84., 0.9), Some(At::Lines(84)));
        // No lines there: its commits, behind, are what is seen.
        assert_eq!((at(60., 0.5), at(60., 1.1)), (Some(At::Commits(30)), None));
        assert_eq!((at(-1., 0.1), at(168., 0.1), at(84., -0.1)), (None, None, None));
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
