//! The commits behind a city (`ottospace_core::ranges`): read on a thread of their own once the city
//! has its files, so they never hold it up, and the label of the bar under the pointer.
use super::*;
use ottospace_core::ranges::{self, COMMITS, Commit, Ranges};

type Job = (String, Vec<String>);

/// The newest commits of each checkout on show, read again when its files are.
pub(crate) struct Commits {
    jobs: Sender<Job>,
    reads: Receiver<(Job, Option<Option<Ranges>>)>,
    asked: HashSet<String>,
    held: HashMap<String, Arc<Ranges>>,
}

impl Commits {
    pub(crate) fn new() -> Self {
        let mut known = Known::default();
        let (jobs, reads) = latest_each(
            |job: &Job| job.0.clone(),
            move |(dir, roots)| read(Path::new(dir), roots, &mut known),
            ottospace_mac::wake::post,
        );
        Self { jobs, reads, asked: HashSet::new(), held: HashMap::new() }
    }

    /// Asks for the commits of each of `dirs` (its files on show), once, and again when it is in `again`.
    pub(crate) fn ask<'a>(&mut self, dirs: impl Iterator<Item = &'a String>, again: &[String], roots: &[String]) {
        let dirs: HashSet<String> = dirs.cloned().collect();
        for dir in &dirs {
            if !self.asked.contains(dir) || again.contains(dir) {
                let _ = self.jobs.send((dir.clone(), roots.to_vec()));
            }
        }
        self.held.retain(|dir, _| dirs.contains(dir));
        self.asked = dirs;
    }

    /// Takes the reads that came: whether one changed what is drawn.
    pub(crate) fn take(&mut self) -> bool {
        let mut changed = false;
        for ((dir, _), read) in self.reads.try_iter() {
            // One replaced by a newer ask, or of a folder no longer on show.
            let Some(read) = read.filter(|_| self.asked.contains(&dir)) else { continue };
            if self.held.get(&dir).map(|held| &**held) == read.as_ref() {
                continue;
            }
            changed = true;
            match read {
                Some(ranges) => drop(self.held.insert(dir, Arc::new(ranges))),
                None => drop(self.held.remove(&dir)),
            }
        }
        changed
    }

    pub(crate) fn of(&self, dir: &str) -> Option<&Arc<Ranges>> {
        self.held.get(dir)
    }
}

/// What the reads before found: each commit's lines, by its hash and the folder of the repository
/// they were counted in. Worktrees share them: a commit is counted once.
#[derive(Default)]
struct Known {
    lines: HashMap<(String, String), (u64, u64)>,
}

/// The most commits' lines kept, and how long a read may take.
const MOST_KNOWN: usize = 20_000;
const LIMIT: Duration = Duration::from_secs(20);

/// The ranges of the checkout at `dir`: its newest commits of the past year. Only those not known yet
/// have their lines counted (the slow part: git reads each of their files).
fn read(dir: &Path, roots: &[String], known: &mut Known) -> Option<Ranges> {
    let top =
        dir.canonicalize().ok().filter(|top| top.to_str().is_some_and(|top| status_bar::reads_changes(top, roots)))?;
    let git = |args: &[&str]| {
        let mut git = crate::child::git_read(&top);
        // A partial clone's missing files are never fetched: such a commit has no lines.
        git.args(args).env("GIT_NO_LAZY_FETCH", "1");
        git
    };
    let whole = |args: &[&str]| crate::child::run(git(args), LIMIT, LOG_BYTES).ok().filter(|s| s.ok).map(|s| s.out);
    let prefix = whole(&["rev-parse", "--show-prefix"])?;
    let most = COMMITS.to_string();
    let list = ["log", "--since=12.months", "-n", &most, "--no-show-signature", "--format=%H %ct", "HEAD"];
    let list = whole(&[&list[..], &["--", "."]].concat())?;
    let list: Vec<(String, u64)> = (list.lines())
        .filter_map(|line| line.split_once(' ').and_then(|(hash, at)| Some((hash.to_string(), at.parse().ok()?))))
        .collect();
    let key = |hash: &str| (prefix.clone(), hash.to_string());
    let new: Vec<&str> =
        list.iter().map(|(hash, _)| hash.as_str()).filter(|h| !known.lines.contains_key(&key(h))).collect();
    if !new.is_empty() {
        let count = ["log", "--no-walk=unsorted", "--stdin", "--numstat", "--no-renames", "--format=%x01%H"];
        let plain = ["--no-ext-diff", "--no-textconv", "--no-show-signature", "--no-color", "--", "."];
        let said = crate::child::run_with(git(&[&count[..], &plain].concat()), new.join("\n") + "\n", LIMIT, LOG_BYTES);
        let mut counted = said.as_ref().map(|said| ranges::numstat(&said.out)).unwrap_or_default();
        // Cut short: its last commit's lines may be cut too.
        if !said.is_ok_and(|said| said.ok) {
            counted.pop();
        }
        if known.lines.len() + counted.len() > MOST_KNOWN {
            known.lines.clear();
        }
        known.lines.extend(counted.into_iter().map(|(hash, added, removed)| (key(&hash), (added, removed))));
    }
    let commits: Vec<Commit> = (list.iter())
        .map(|(hash, at)| {
            let (added, removed) = known.lines.get(&key(hash)).copied().unwrap_or_default();
            Commit { at: *at, added, removed }
        })
        .collect();
    ranges::ranges(&commits)
}

/// A checkout's ranges as a picture's key holds them (compared by where they are, one read each), and
/// whether the repository's mark stands over them.
#[derive(Clone)]
pub(super) struct Ranged(pub(super) Arc<Ranges>, pub(super) bool);

impl PartialEq for Ranged {
    fn eq(&self, other: &Self) -> bool {
        self.1 == other.1 && Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Ranged {}

impl std::hash::Hash for Ranged {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (Arc::as_ptr(&self.0), self.1).hash(state);
    }
}

impl Workspace {
    /// `Effect::SaveCityLayers`: the user's pick, in the settings file.
    pub(crate) fn save_city_layers(&mut self, layers: ottospace_core::city_layers::Layers) {
        let saved = crate::config::save_value("city_layer", &serde_json::json!(layers.ground))
            .and_then(|()| crate::config::save_value("city_commits", &serde_json::json!(layers.commits)));
        if let Err(why) = saved {
            self.broke(format!("The city's layers were not saved: {why}"));
        }
    }
}

/// The front bar under `pointer`, whatever stands before it.
pub(super) fn bar_under(made: &Made, pointer: Point<Pixels>, bounds: Bounds<Pixels>) -> Option<usize> {
    let (ranges, wall) = made.scene.ranges.as_ref()?;
    let [x, y] = shares(bounds, pointer);
    ranges.bar_at(wall.at(&made.scene.camera?, x, y)?)
}

/// The front bar under `pointer`, lit, with its time, commits and lines beside it: its number.
pub(super) fn name_bar(
    made: &Made,
    pointer: Point<Pixels>,
    bounds: Bounds<Pixels>,
    clear: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut gpui::App,
    shape: &dyn Fn(&str, Hsla, f32, &mut Window) -> gpui::ShapedLine,
) -> Option<usize> {
    let ((ranges, wall), camera) = (made.scene.ranges.as_ref()?, made.scene.camera?);
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let i = bar_under(made, pointer, bounds)?;
    let bar = ranges.lines[i];
    let at = |along: f32, up: f32| {
        let (x, y) = camera.project(wall.point(along, up))?;
        Some(bounds.origin + point(px(x * w), px(y * h)))
    };
    let step = 1. / ranges.lines.len() as f32;
    let (left, right) = (at(i as f32 * step, bar.height)?, at((i + 1) as f32 * step, 0.)?);
    window.paint_quad(fill(
        Bounds::from_corners(left, right),
        Hsla::from(rgb(crate::city_gpu::tone(bar.tone()))).opacity(0.4),
    ));
    let (from, to) = ranges.time(i);
    let line = format!("{}  {}", when(from, to), said(bar.commits, bar.added, bar.removed));
    let line = shape(&line, rgb(theme::TEXT).into(), theme::TEXT_XS, window);
    let size = gpui::size(line.width + px(12.), px(20.));
    // After the bar; before it where that would cover the hints or leave the city.
    let y = (left.y - px(26.)).max(bounds.top() + px(4.));
    let after = Bounds { origin: point(left.x + px(8.), y), size };
    let free = after.right() <= bounds.right() - px(4.) && !after.intersects(&clear);
    let x = if free { after.left() } else { (left.x - size.width).max(bounds.left() + px(4.)) };
    let label = Bounds { origin: point(x, y), size };
    window.paint_quad(fill(label, Hsla::from(rgb(theme::BACKGROUND)).opacity(0.85)).corner_radii(px(theme::RADIUS_MD)));
    let _ = line.paint(label.origin + point(px(6.), px(2.)), px(16.), window, cx);
    Some(i)
}

/// `3 commits  +120 −8`; no lines for none.
fn said(commits: u32, added: u64, removed: u64) -> String {
    match commits {
        0 => "no commits".into(),
        1 => format!("1 commit  +{added} −{removed}"),
        n => format!("{n} commits  +{added} −{removed}"),
    }
}

/// A bar's time, on this Mac's clock: its day, its days, or with less than a day its hours too.
fn when(from: u64, to: u64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let local = |at: u64| at.saturating_add_signed(ottospace_mac::time::utc_offset(at as i64));
    let day = |at: u64| {
        let (_, month, day) = ottospace_core::ics::civil((at / 86_400) as i64);
        format!("{} {day}", MONTHS[(month as usize).clamp(1, 12) - 1])
    };
    let hour = |at: u64| format!("{:02}:{:02}", at / 3600 % 24, at / 60 % 60);
    let (from, to) = (local(from), local(to));
    match (day(from), day(to)) {
        (a, _) if to - from < 86_400 => format!("{a}, {}–{}", hour(from), hour(to)),
        (a, b) if a == b => a,
        (a, b) => format!("{a} – {b}"),
    }
}
