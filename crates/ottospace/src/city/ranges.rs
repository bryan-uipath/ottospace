//! The commits behind a city (`ottospace_core::ranges`): read on a thread of their own once the city
//! has its files, so they never hold it up, and the label of the bar under the pointer.
use super::*;
use ottospace_core::ranges::{self, COMMITS, Commit, Counted, Ranges};

type Job = (String, Vec<String>);

/// The newest commits of each checkout on show, read again when its files are.
pub(crate) struct Commits {
    jobs: Sender<Job>,
    reads: Receiver<(Job, Option<Vec<Counts>>)>,
    asked: HashSet<String>,
    held: HashMap<String, Held>,
}

/// A commit as read: its time, its lines and files.
type Counts = (u64, Arc<Counted>);

/// A checkout's commits, and their ranges for the change last on show there.
struct Held {
    commits: Vec<Counts>,
    ranges: std::cell::RefCell<Option<(Changes, Option<Arc<Ranges>>)>>,
}

impl Commits {
    pub(crate) fn new() -> Self {
        let mut known = Known::default();
        let (jobs, reads) = latest_each(
            |job: &Job| job.0.clone(),
            move |(dir, roots)| read(Path::new(dir), roots, &mut known).unwrap_or_default(),
            ottospace_mac::wake::post,
        );
        Self { jobs, reads, asked: HashSet::new(), held: HashMap::new() }
    }

    /// Asks for the commits of each of `dirs` (its files on show), as it comes and when it is in `again`.
    pub(crate) fn ask(&mut self, dirs: HashSet<String>, again: &[String], roots: &[String]) {
        for dir in &dirs {
            if !self.asked.contains(dir) || again.contains(dir) {
                let _ = self.jobs.send((dir.clone(), roots.to_vec()));
            }
        }
        // A city left keeps its own a while: back again, its picture is the one made already.
        if self.held.len() > KEPT {
            self.held.retain(|dir, _| dirs.contains(dir));
        }
        self.asked = dirs;
    }

    /// Takes the reads that came: whether one changed what is drawn.
    pub(crate) fn take(&mut self) -> bool {
        let mut changed = false;
        for ((dir, _), read) in self.reads.try_iter() {
            // One replaced by a newer ask, or of a folder no longer on show.
            let Some(read) = read.filter(|_| self.asked.contains(&dir)) else { continue };
            if self.held.get(&dir).is_some_and(|held| held.commits == read) {
                continue;
            }
            changed = true;
            self.held.insert(dir, Held { commits: read, ranges: Default::default() });
        }
        changed
    }

    /// The ranges of `dir`, those that touched `changes` lit: made once a change.
    pub(crate) fn of(&self, dir: &str, changes: &Changes) -> Option<Arc<Ranges>> {
        let held = self.held.get(dir)?;
        let mut made = held.ranges.borrow_mut();
        if let Some((_, ranges)) = made.as_ref().filter(|(of, _)| of == changes) {
            return ranges.clone();
        }
        let files: Vec<&[String]> = held.commits.iter().map(|(_, counted)| &counted.files[..]).collect();
        let paths: Vec<&str> =
            changes.files.iter().flat_map(|f| f.from.iter().chain([&f.path])).map(String::as_str).collect();
        let (related, by_folder) = ranges::touching(&files, &paths);
        let commits: Vec<Commit> = (held.commits.iter().zip(related))
            .map(|((at, of), related)| Commit { at: *at, added: of.added, removed: of.removed, related })
            .collect();
        let ranges = ranges::ranges(&commits).map(|ranges| Arc::new(Ranges { by_folder, ..ranges }));
        *made = Some((changes.clone(), ranges.clone()));
        ranges
    }
}

/// What the reads before found: each commit's lines and files, by its hash and the folder of the repository
/// they were counted in. Worktrees share them: a commit is counted once.
type Known = HashMap<(String, String), Arc<Counted>>;

/// The most commits kept, how many git counts at once, and how long a read may take.
const MOST_KNOWN: usize = 20_000;
const BATCH: usize = 50;
const LIMIT: Duration = Duration::from_secs(20);

/// The newest commits of the checkout at `dir`, of the past year; none where git fails. Only those not known yet
/// have their lines counted (the slow part: git reads each of their files).
fn read(dir: &Path, roots: &[String], known: &mut Known) -> Option<Vec<Counts>> {
    let top = crate::explorer_pane::listed_top(dir.to_str()?, roots)?;
    let git = |args: &[&str]| {
        let mut git = crate::child::git_read(&top);
        // A partial clone's missing files are never fetched.
        git.args(args).env("GIT_NO_LAZY_FETCH", "1");
        git
    };
    let whole = |args: &[&str]| crate::child::run(git(args), LIMIT, LOG_BYTES).ok().filter(|s| s.ok).map(|s| s.out);
    let about = whole(&["rev-parse", "--is-shallow-repository", "--show-prefix"])?;
    let (shallow, prefix) = about.split_once('\n').map(|(is, prefix)| (is == "true", prefix.to_string()))?;
    let most = COMMITS.to_string();
    let list = ["log", "--since=12.months", "-n", &most, "--no-merges", "--no-show-signature", "--format=%H %ct %P"];
    // A folder of a larger repository: the commits that touch it. A whole one: all, empty ones too.
    let within: &[&str] = if prefix.trim().is_empty() { &["HEAD", "--"] } else { &["HEAD", "--", "."] };
    let list = whole(&[&list[..], within].concat())?;
    // Each one's hash and time, and whether a shallow clone ends there: git counts its whole tree as added.
    let list: Vec<(String, u64, bool)> = (list.lines())
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?.to_string(), words.next()?.parse().ok()?, shallow && words.next().is_none()))
        })
        .collect();
    if known.len() > MOST_KNOWN {
        known.clear();
    }
    let key = |hash: &str| (prefix.clone(), hash.to_string());
    let mut new: Vec<&str> = list
        .iter()
        .filter(|(hash, _, end)| !end && !known.contains_key(&key(hash)))
        .map(|(h, ..)| h.as_str())
        .collect();
    // A partial clone lacks most files: git would search long, count none and say so.
    if whole(&["config", "--get-regexp", r"^remote\..*\.promisor$"]).is_some() {
        new.clear();
    }
    let until = Instant::now() + LIMIT;
    // A few at a time, each kept: one read too long or cut short leaves the next less to count.
    while !new.is_empty() && Instant::now() < until {
        let batch = &new[..new.len().min(BATCH)];
        let count = ["log", "-z", "--no-walk=unsorted", "--stdin", "--numstat", "--no-renames"];
        let plain = [
            "--relative",
            "--format=%x01%H",
            "--no-ext-diff",
            "--no-textconv",
            "--no-show-signature",
            "--no-color",
            "--",
            ".",
        ];
        let left = until.saturating_duration_since(Instant::now());
        let said =
            crate::child::run_with(git(&[&count[..], &plain].concat()), batch.join("\n") + "\n", left, LOG_BYTES);
        let mut counted = said.as_ref().map(|said| ranges::numstat(&said.out)).unwrap_or_default();
        let ok = said.is_ok_and(|said| said.ok);
        // Cut short: its last commit's lines may be cut too.
        if !ok {
            counted.pop();
        }
        known.extend(counted.into_iter().map(|(hash, counted)| (key(&hash), Arc::new(counted))));
        // One git cannot count (a file missing, too long) has no lines: never asked again.
        let failed = batch.iter().filter(|hash| !known.contains_key(&key(hash))).take(if ok { BATCH } else { 1 });
        let failed: Vec<_> = failed.map(|hash| (key(hash), Arc::default())).collect();
        known.extend(failed);
        new.retain(|hash| !known.contains_key(&key(hash)));
    }
    Some(list.iter().map(|(hash, at, _)| (*at, known.get(&key(hash)).cloned().unwrap_or_default())).collect())
}

/// A checkout's ranges as a picture's key holds them (compared by where they are: made once a read and a change), and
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
            .and_then(|()| crate::config::save_value("city_commits", &serde_json::json!(layers.commits)))
            .and_then(|()| crate::config::save_value("city_prs", &serde_json::json!(layers.prs)))
            .and_then(|()| crate::config::save_value("city_changes", &serde_json::json!(layers.changes)))
            .and_then(|()| crate::config::save_value("city_unchanged", &serde_json::json!(layers.rest)));
        if let Err(why) = saved {
            self.broke(format!("The city's layers were not saved: {why}"));
        }
    }
}

/// The bar under `pointer`, whatever stands before it.
pub(super) fn bar_under(made: &Made, pointer: Point<Pixels>, bounds: Bounds<Pixels>) -> Option<ranges::At> {
    stood_under(made, pointer, bounds).map(|stood| stood.at)
}

fn stood_under(made: &Made, pointer: Point<Pixels>, bounds: Bounds<Pixels>) -> Option<ranges::Stood> {
    let (ranges, ring) = made.scene.ranges.as_ref()?;
    let [x, y] = shares(bounds, pointer);
    ring.bar(ranges, &made.scene.camera?, x, y)
}

/// The bar under `pointer`, lit, with its time, commits and lines beside it.
pub(super) fn name_bar(
    made: &Made,
    pointer: Point<Pixels>,
    bounds: Bounds<Pixels>,
    clear: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut gpui::App,
    shape: &dyn Fn(&str, Hsla, f32, &mut Window) -> gpui::ShapedLine,
) -> Option<ranges::At> {
    let ((ranges, ring), camera) = (made.scene.ranges.as_ref()?, made.scene.camera?);
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let ranges::Stood { turn, at: hit } = stood_under(made, pointer, bounds)?;
    let bar = ranges.bar(hit);
    let (i, bars) = match hit {
        ranges::At::Lines(i) => (i, ranges.lines.len()),
        ranges::At::Commits(i) => (i, ranges.commits.len()),
    };
    let at = |along: f32, up: f32| {
        let (x, y) = camera.project(ring.point(turn, along, up, ring.row(hit)))?;
        Some(bounds.origin + point(px(x * w), px(y * h)))
    };
    let step = 1. / bars as f32;
    let (from, to) = (i as f32 * step, (i + 1) as f32 * step);
    let left = at(from, bar.height)?;
    let mut face = PathBuilder::fill();
    face.move_to(left);
    for corner in [at(to, bar.height)?, at(to, 0.)?, at(from, 0.)?] {
        face.line_to(corner);
    }
    face.close();
    if let Ok(face) = face.build() {
        window.paint_path(face, Hsla::from(rgb(crate::city_gpu::tone(bar.tone()))).opacity(0.4));
    }
    let (from, to) = ranges.time(hit);
    let line = format!("{}  {}", when(from, to), said(&bar, ranges.by_folder));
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
    Some(hit)
}

/// `3 commits  +120 −8  2 touch this change` (or `its folders`); no lines for none, or where they are not known.
fn said(bar: &ranges::Bar, by_folder: bool) -> String {
    let ranges::Bar { commits, added, removed, related, .. } = *bar;
    let what = if by_folder { "this change's folders" } else { "this change" };
    let lines = if (added, removed) == (0, 0) { String::new() } else { format!("  +{added} −{removed}") };
    let related = match related {
        0 => String::new(),
        1 => format!("  1 touches {what}"),
        n => format!("  {n} touch {what}"),
    };
    match commits {
        0 => "no commits".into(),
        1 => format!("1 commit{lines}{related}"),
        n => format!("{n} commits{lines}{related}"),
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
    let hour = |at: u64| ottospace_core::calendar::clock(at * 1000, 0);
    // Before the clocks' change: set back, a bar may end at an earlier hour than it began.
    let long = to.saturating_sub(from);
    let (from, to) = (local(from), local(to));
    match (day(from), day(to)) {
        (a, _) if long < 86_400 => format!("{a}, {}–{}", hour(from), hour(to)),
        (a, b) if a == b => a,
        (a, b) => format!("{a} – {b}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test's folder, gone when it ends.
    struct Folder(std::path::PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_bar_says_what_its_commits_touched() {
        let bar = |related| ranges::Bar { commits: 3, added: 12, removed: 8, related, height: 1. };
        assert_eq!(said(&bar(0), false), "3 commits  +12 −8");
        assert_eq!(said(&bar(1), false), "3 commits  +12 −8  1 touches this change");
        assert_eq!(said(&bar(2), true), "3 commits  +12 −8  2 touch this change's folders");
    }

    #[test]
    fn a_bar_across_the_clocks_change_has_a_label() {
        // Half an hour from each half hour of two years: some zone's changes are among them.
        for half in 0..35_040 {
            let from = 1_735_689_600 + half * 1800;
            assert!(when(from, from + 1800).contains('–'));
        }
    }

    #[test]
    fn a_repositorys_empty_commit_counts_and_one_no_longer_drawn_is_asked_again() {
        let dir = std::env::temp_dir().join(format!("ottospace-ranges-{}", std::process::id()));
        let _folder = Folder(dir.clone());
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let git = |ago: u64, args: &[&str]| {
            let who = ["-c", "user.name=a", "-c", "user.email=a@example.com", "-c", "commit.gpgsign=false"];
            let mut git = std::process::Command::new("git");
            git.env("GIT_COMMITTER_DATE", format!("{} +0000", now - ago));
            let ran = git.arg("-C").arg(&dir).args(who).args(args).output().unwrap();
            assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
        };
        git(0, &["init", "-q"]);
        std::fs::write(dir.join("sub/a"), "1\n2\n").unwrap();
        git(0, &["add", "."]);
        git(86_400, &["commit", "-qm", "one"]);
        git(0, &["commit", "-qm", "two", "--allow-empty"]);
        let roots = [dir.to_string_lossy().into_owned(), dir.canonicalize().unwrap().to_string_lossy().into_owned()];
        let count = |dir: &Path| {
            let read = read(dir, &roots, &mut Known::default()).unwrap_or_default();
            (read.len() > 1).then(|| (read.len(), read.iter().map(|(_, of)| of.added).sum::<u64>()))
        };
        assert_eq!(count(&dir), Some((2, 2)));
        // A file named as the commit is, and a shallow clone's last commit, whose parent is not there.
        std::fs::write(dir.join("HEAD"), "1\n").unwrap();
        assert_eq!(count(&dir), Some((2, 2)));
        std::fs::write(dir.join("sub/\"b\""), "1\n2\n3\n").unwrap();
        git(0, &["add", "sub"]);
        git(0, &["commit", "-qm", "three"]);
        let edge =
            std::process::Command::new("git").arg("-C").arg(&dir).args(["rev-parse", "HEAD~2"]).output().unwrap();
        std::fs::write(dir.join(".git/shallow"), edge.stdout).unwrap();
        assert_eq!(count(&dir), Some((3, 3)));
        git(0, &["config", "remote.origin.promisor", "true"]);
        assert_eq!(count(&dir), Some((3, 0)), "a partial clone's lines are not counted");

        // A listed folder of it: its own files alone, by their paths there, as its city's are.
        let sub = [roots[0].clone() + "/sub", roots[1].clone() + "/sub"];
        git(0, &["config", "--unset", "remote.origin.promisor"]);
        let files = read(&dir.join("sub"), &sub, &mut Known::default()).unwrap();
        assert_eq!(files.first().map(|(_, of)| of.files.clone()), Some(vec!["\"b\"".to_string()]));

        let mut commits = Commits::new();
        commits.ask(HashSet::from([roots[0].clone()]), &[], &roots);
        assert!(commits.asked.contains(&roots[0]));
        commits.ask(HashSet::new(), &[], &roots);
        assert!(commits.asked.is_empty());
    }
}
