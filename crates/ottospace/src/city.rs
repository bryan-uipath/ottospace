//! The code city behind an empty place: an empty tab or pane draws the
//! checkout it is of (`Model::city_at`). Each folder on show is read once, off the main thread;
//! each picture (a folder, its lit files, a size) is rendered once off it (`city_gpu`), and every
//! empty place of that folder and size paints it. Where each file stands and the camera are the
//! core's (`ottospace_core::atlas`, `ottospace_core::scene`). Design: `docs/ai/code-city/plan.md`.

mod arcs;
mod controls;
mod motions;
pub(crate) mod pins;
pub(crate) mod pulls;
pub(crate) mod ranges;
mod roof;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, Corners, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder, Pixels,
    Point, RenderImage, ScrollDelta, ScrollWheelEvent, SharedString, TextRun, Window, WindowId, canvas, div, fill,
    point, prelude::*, px,
};
use ottospace_agents::driver::lock;
use ottospace_core::Action;
use ottospace_core::activity::{FileAct, Station};
use ottospace_core::atlas::{self, Atlas};
use ottospace_core::beacon;
use ottospace_core::city_colours::{self, FolderColours};
use ottospace_core::city_filter;
use ottospace_core::city_kinds;
use ottospace_core::city_labels::{self, Candidate, Tier};
use ottospace_core::city_walls::{self, Sign, WALL_TIERS, tier_of};
use ottospace_core::empty::{self, Backdrop};
use ottospace_core::lod;
use ottospace_core::model::Origin;
use ottospace_core::model::city::{
    At, CameraStep, Glimpse, Reviewed, SPIN_STEPS, TOUR_PATH, TOUR_STOPS, TOUR_TRAIL, Who,
};
use ottospace_core::motion::{Anim, Why};
use ottospace_core::review::Status;
use ottospace_core::scene::{self, Block, Kind, Layout, RowOf, Scene};
use ottospace_core::settings::expand_home;
use ottospace_core::space::{self, Camera, View};
use ottospace_core::stats::rank;
use ottospace_core::tasks::{Group, TaskId};
use ottospace_core::transcript::{Mood, Work};
use ottospace_core::{status_bar, strata, theme};

use crate::boxes_gpu::{Gpu, Picture};
use crate::city_gpu::Boxes;
use crate::city_text::Label;
use crate::home::Floor;
use crate::look::rgb;
use crate::motion::Clock;
use crate::{Workspace, rect};

/// A drag of a city's camera: the place, the button, where it began and was last, and whether
/// it moved past a click (a left press is a click until then).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CityDrag {
    floor: Floor,
    at: At,
    button: MouseButton,
    from: Point<Pixels>,
    last: Point<Pixels>,
    moving: bool,
}

/// A press that moves less than this (points) is a click: it focuses, never turns the camera.
pub(crate) const CLICK_SLOP: f32 = 4.;
/// Degrees the camera turns per point of a left drag, or of a trackpad's ⌥ scroll.
pub(crate) const ORBIT_PER_POINT: f32 = 0.4;
/// A mouse wheel's line zooms by this; a trackpad's ⌘ scroll by the second, per point.
pub(crate) const ZOOM_PER_LINE: f32 = 1.15;
pub(crate) const ZOOM_PER_POINT: f32 = 1.006;
/// A reset eases back over this long; at once under Reduce Motion.
const EASE: Duration = Duration::from_millis(200);
/// A new task's city glides into its pane over this long; at once under Reduce Motion.
const GLIDE_IN: Duration = Duration::from_millis(450);
/// A new task's city held at its glide's start this long after its first picture, before it eases.
const GLIDE_HOLD: Duration = Duration::from_millis(100);
/// A glide not started this long after its worktree is made is given up: its city shows as it would.
const GLIDE_WAIT: Duration = Duration::from_secs(5);

/// How long `git ls-files` may take, how much it may say, and how many files a city has. Past
/// any of them there is no city: half of one would put files where the whole one does not.
const TIMEOUT: Duration = Duration::from_secs(60);
const MOST_BYTES: u64 = 64 << 20;
const MOST_FILES: usize = 600_000;
/// A file is read for its lines no further than the most a file weighs (`atlas::MOST`), nor than
/// this many bytes; a NUL in its first `BINARY` bytes makes it binary.
const MOST_LINES: u64 = atlas::MOST;
const MOST_READ: u64 = 4 << 20;
const BINARY: usize = 8000;
/// A city's commits: a year's, at most this many (the owner's city's cap), said in this much.
const COMMITS: &str = "20000";
const LOG_BYTES: u64 = 32 << 20;
/// What git's count of a commit's lines may say: a `ls-tree -l` line is ~60 bytes and a name.
const COUNT_BYTES: u64 = 2 * MOST_BYTES;
const KEEP_LOG: Duration = Duration::from_secs(3600);
/// git's empty tree (SHA-1): lines from it to a commit are the commit's lines.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// Cities kept, by folder: a task's tab shown again draws at once.
const KEPT: usize = 8;
/// A label whose box is hidden behind another is drawn this opaque, on top.
pub(crate) const DIMMED: f32 = 0.4;
/// Names are shaped for this many things at most, the largest: a few placed of each.
const SHAPED: usize = 4 * city_labels::MOST;
/// A hovered file's kind's swatch, points a side (`city_kinds`).
const SWATCH: f32 = 8.;
/// A beam's label sits this many points beside its dot; the hovered beam fades in over this long.
const BESIDE: f32 = 6.;
const FADE: Duration = Duration::from_millis(120);
/// A place's first city, after its lattice waited for it, rises over this long (its buildings
/// grow, district by district); where a frame of the rise renders slower than `RISE_BUDGET_US`,
/// its standing picture fades in over `FADE_IN` instead.
const RISE: Duration = Duration::from_millis(400);
const RISE_BUDGET_US: u64 = 16_000;
const FADE_IN: Duration = Duration::from_millis(250);
/// The longest the picture the rail's city came with stays over the next.
const GHOST: Duration = Duration::from_secs(1);
/// A live layer whose hole closed hides, or goes, this long after: by then the window's frame
/// without the hole is on screen. Hidden at once, the old frame's hole showed through (a flicker).
const UNCOVER: Duration = Duration::from_millis(100);
/// Pictures no place shows, kept so a tab come back shows its city at once: the newest this many.
const KEPT_PICTURES: usize = 2;
/// An agent's icon's side, in points.
pub(crate) const ICON: f32 = 32.;
/// A message sent to an agent draws in to its icon this long: as long as it shows (`SENT_MS`).
const MOOD_SENT: Duration = Duration::from_millis(ottospace_core::transcript::SENT_MS);
/// The station's dot at an icon's corner, and the height of its call's line under it, in points.
const STATION: f32 = 16.;
/// How far a network call's waves rise over its icon, in points.
const WAVES: f32 = 18.;
const CAPTION: f32 = 20.;
/// The most characters of what an agent asks written beside it.
const ASKS: usize = 40;
/// And of its call: at the most, and where that has no room.
const LINE: usize = 44;
const SHORT: usize = 18;
/// From an agent at no file down to the highest roof, in points.
const HOVER_GAP: f32 = 14.;
/// The gap between icons fanned side by side, in points.
const FAN_GAP: f32 = 4.;
/// The most of a hovered icon's name drawn, in characters.
const NAMED: usize = 60;
/// A glide's least and most time: a longer way takes longer, so it reads as one move, not a jump.
const GLIDE: Duration = Duration::from_millis(280);
const GLIDE_MOST: Duration = Duration::from_millis(480);
/// The part of a glide to another place after which its cone opens on the roof it comes to.
const LANDS: f32 = 0.7;
/// How far over its roof a disc stands: a share of the picture, in points at least and at most; a
/// sub-agent's a share of that.
const RISES: (f32, f32, f32) = (0.115, 56., 100.);
const SUB_RISES: f32 = 0.6;
/// How bright its light's middle line is while a drop falls down it.
const FALLS: f32 = 0.3;
/// How bright the light of one at no file is, over the file it was last at.
const RESTS: f32 = 0.35;
/// How much shows of an agent whose turn is over.
const OVER: f32 = 0.45;
/// The lines from an agent to the files it touched: faint, under everything it does now.
const TRAIL: f32 = 0.55;
/// How much shows of a changed file's beam and dot once the user read it.
const READ: f32 = 0.5;
/// The most sub-agents drawn for an agent, each a small icon this wide, this far apart in a row.
const SUBS: usize = 8;
const SUB_ICON: f32 = 18.;
const SUB_GAP: f32 = 4.;
/// Room kept between a name and the empty tab's hints, in points.
const CLEAR: f32 = 12.;
/// The hints' backing fades out over this many points, in this many layers: no edge to see.
const FEATHER: f32 = 40.;
const LAYERS: usize = 16;
/// The hints' black panel reaches this far round them, in points.
const HINTS_PAD: f32 = 10.;

/// What a folder's read was asked with: the folders git may run in, `Rules` as written
/// (its keys resolved on the read's thread), and the files lit then, each with whether its call
/// ran (a file an agent wrote may be new, once the call ends).
type Asked = (Vec<String>, Rules, Vec<(String, bool)>);

/// `city_exclude`, and `city_draw`'s folders drawn small: by checkout key (`*`, or a path), entries.
#[derive(Clone, Debug, Default, PartialEq)]
struct Rules {
    layer: Option<strata::Layer>,
    exclude: Vec<(String, Vec<String>)>,
    small: Vec<(String, Vec<String>)>,
}

impl Rules {
    /// As the settings are now.
    fn live(layer: Option<strata::Layer>) -> Rules {
        let settings = crate::config::live();
        let exclude = settings.city_exclude.clone().unwrap_or_default().into_iter().collect();
        Rules { layer, exclude, small: settings.city_draw.as_ref().map(city_filter::small).unwrap_or_default() }
    }
}

/// A thread of its own that answers each job with `work`, in order: of the jobs waiting, only
/// the last of each `key` (a newer ask for the same thing replaces the older), the others answered
/// `None`. Each job comes back with its answer, and `answered` is called after each.
/// A view as a picture's key holds it.
fn bits(view: &View) -> [u32; 7] {
    [view.yaw, view.pitch, view.zoom, view.pan[0], view.pan[1], view.lift, view.elevation].map(f32::to_bits)
}

pub(crate) fn latest_each<J, K, R>(
    key: fn(&J) -> K,
    mut work: impl FnMut(&J) -> R + Send + 'static,
    answered: impl Fn() + Send + 'static,
) -> (Sender<J>, Receiver<(J, Option<R>)>)
where
    J: Send + 'static,
    K: PartialEq + 'static,
    R: Send + 'static,
{
    let (jobs, inbox) = std::sync::mpsc::channel::<J>();
    let (done, answers) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(job) = inbox.recv() {
            let waiting: Vec<J> = std::iter::once(job).chain(inbox.try_iter()).collect();
            let keys: Vec<K> = waiting.iter().map(key).collect();
            for (i, job) in waiting.into_iter().enumerate() {
                let newer = keys[i + 1..].contains(&keys[i]);
                let answer = (!newer).then(|| work(&job));
                if done.send((job, answer)).is_err() {
                    return;
                }
                answered();
            }
        }
    });
    (jobs, answers)
}

/// A folder's read: the folder, the folders git may run in, and `Rules`.
type ReadJob = (String, Vec<String>, Rules);

/// Reads checkouts' files on a thread of its own: a folder when it comes on show, or the files
/// its agents are at change, once each (`latest_each`). No timer of its own.
pub struct Reader {
    jobs: Sender<ReadJob>,
    reads: Receiver<(ReadJob, Option<Option<(Option<Atlas>, u64)>>)>,
    asked: HashMap<String, Asked>,
    /// The folders on show, as the read's thread sees them: a read of one no longer on show
    /// (its tab closed) stops.
    wanted: Arc<std::sync::Mutex<HashSet<String>>>,
    held: HashMap<String, Arc<Atlas>>,
    /// How many reads came, and how long the last took (µs): for the state of a test run.
    came: usize,
    read_us: Option<u64>,
    /// The commits behind them.
    commits: ranges::Commits,
}

impl Reader {
    pub fn new() -> Self {
        let wanted: Arc<std::sync::Mutex<HashSet<String>>> = Arc::default();
        let on_show = wanted.clone();
        let mut kept: HashMap<String, Kept> = HashMap::new();
        let (jobs, reads) = latest_each(
            |job: &ReadJob| job.0.clone(),
            move |(dir, roots, exclude): &ReadJob| {
                let started = Instant::now();
                let gone = || on_show.lock().is_ok_and(|wanted| !wanted.contains(dir));
                if kept.len() >= KEPT && !kept.contains_key(dir) {
                    kept.clear();
                }
                let atlas = read(Path::new(dir), roots, exclude, kept.entry(dir.clone()).or_default(), &gone);
                // Stopped (its place closed): no answer, so a city held for it is kept.
                (atlas.is_some() || !gone()).then(|| (atlas, started.elapsed().as_micros() as u64))
            },
            ottospace_mac::wake::post,
        );
        let commits = ranges::Commits::new();
        Self { jobs, reads, asked: HashMap::new(), wanted, held: HashMap::new(), came: 0, read_us: None, commits }
    }

    /// The folders on show, each with what it is asked with: one new, or whose roots changed or
    /// that has a file lit anew, is read (again). A folder no longer on show is forgotten, and read again
    /// when it comes back.
    fn ask(&mut self, on_show: HashMap<String, Asked>) {
        // Published first: a read sent below must find its folder wanted.
        if let Ok(mut wanted) = self.wanted.lock() {
            *wanted = on_show.keys().cloned().collect();
        }
        for (dir, asked) in &on_show {
            // A lit file let go (its hold over) made no file: only one lit anew, or ended, reads again.
            let same = self.asked.get(dir).is_some_and(|was| {
                (&was.0, &was.1) == (&asked.0, &asked.1) && asked.2.iter().all(|lit| was.2.contains(lit))
            });
            if !same {
                let _ = self.jobs.send((dir.clone(), asked.0.clone(), asked.1.clone()));
            }
        }
        self.asked = on_show;
    }

    /// The checkouts whose city is on show.
    pub(crate) fn on_show(&self) -> impl Iterator<Item = &str> {
        self.asked.keys().map(String::as_str)
    }

    /// The plan of the checkout at `dir`, if read and kept.
    pub(crate) fn plan(&self, dir: &str) -> Option<&Arc<Atlas>> {
        self.held.get(dir)
    }

    /// Takes the reads that came: their folders.
    fn take(&mut self) -> Vec<String> {
        let came: Vec<(String, (Option<Atlas>, u64))> =
            self.reads.try_iter().filter_map(|((dir, ..), read)| Some((dir, read.flatten()?))).collect();
        let dirs = came.iter().map(|(dir, _)| dir.clone()).collect();
        for (dir, (read, us)) in came {
            (self.came, self.read_us) = (self.came + 1, Some(us));
            // Too many kept: those of folders not on show go, never one on show.
            if self.held.len() >= KEPT && !self.held.contains_key(&dir) {
                self.held.retain(|kept, _| self.asked.contains_key(kept));
            }
            match read {
                // The same plan read again keeps its `Arc`: its picture is not made again.
                Some(atlas) if self.held.get(&dir).is_some_and(|held| **held == atlas) => {}
                Some(atlas) => drop(self.held.insert(dir, Arc::new(atlas))),
                None => drop(self.held.remove(&dir)),
            };
        }
        dirs
    }
}

/// `city_exclude`'s entries for the checkout at `dir`: every checkout's and its own (a key is its
/// path as written, `~` for the home folder, matched resolved). On the read's thread: a key on a
/// slow disk never holds up a frame.
fn exclude_for(dir: &Path, setting: &[(String, Vec<String>)]) -> Vec<String> {
    let setting: std::collections::BTreeMap<String, Vec<String>> = setting.iter().cloned().collect();
    let home = crate::config::user_home();
    let resolved = |path: &str| std::fs::canonicalize(expand_home(path, &home)).ok();
    let here = std::fs::canonicalize(dir).ok();
    city_filter::entries_for(&setting, |key| here.is_some() && resolved(key) == here)
}

/// The place of `plan` an agent floats over: the one file its label names (a label two files
/// share, `a/src/main.rs` and `b/src/main.rs`: none), else the first path its shell line names
/// (`near`) that is a building or a plinth. None: over the middle of the city.
pub(crate) fn placed(plan: Option<&Atlas>, folder: &str, at: Option<&str>, near: &[String]) -> Option<String> {
    let plan = plan?;
    let at = at.and_then(|label| {
        let mut places = plan.labelled(label, folder);
        let one = places.next()?.id.clone();
        places.next().is_none().then_some(one)
    });
    at.or_else(|| near.iter().find(|path| plan.index(path).is_some()).cloned())
}

/// The atlas place `agent` stands over, and whether it only rests there (its light low).
fn stands(plan: &Atlas, agent: &ottospace_core::model::city::Agent) -> (bool, Option<String>) {
    let folder = &ottospace_core::repos::name_of(agent.from);
    if let Some(at) = placed(Some(plan), folder, agent.at, &agent.near) {
        return (false, Some(at));
    }
    // One that waits on the person is at its last file, its light whole.
    let last = agent.last.iter().find_map(|label| placed(Some(plan), folder, Some(label), &[]));
    last.map_or((false, None), |at| (!agent.needs, Some(at)))
}

/// The plan of the checkout at `dir` (canonical), as its city reads it, the settings'
/// `city_exclude` left out and `city_draw` drawn: for `city-replay`.
pub(crate) fn plan_of(dir: &Path) -> Option<Atlas> {
    let roots = [dir.to_string_lossy().into_owned()];
    read(dir, &roots, &Rules::live(crate::config::live().city_layer), &mut Kept::default(), &|| false)
}

/// What a checkout's last read found, so the next (its agents moved on) reads only what changed:
/// each file's lines by its size in bytes, and the commits by the commit checked out.
#[derive(Default)]
struct Kept {
    lines: HashMap<String, (u64, u64)>,
    committed: Option<(String, Arc<HashMap<String, (u64, u64)>>)>,
    log: Option<(String, Arc<strata::History>, Instant)>,
}

/// The plan of the checkout at `dir` (`checkout_files`), less the folders `rules` leaves out
/// for it (`city_filter`): dropped before the count and the layout, an untracked one never
/// listed by git. Each file sized by its lines, as tall as its commits; a folder `rules` draws
/// small, quieted (`atlas::quieted`). What `kept` has of the last read is not read again. `None`: no city, or `gone` (its place closed) said to stop.
fn read(
    dir: &Path,
    roots: &[String],
    rules: &Rules,
    kept: &mut Kept,
    gone: &(dyn Fn() -> bool + Sync),
) -> Option<Atlas> {
    let rule = city_filter::Exclude::new(&exclude_for(dir, &rules.exclude));
    let keep = |name: &str| !rule.excludes(name);
    let limits = (MOST_FILES, MOST_BYTES, TIMEOUT);
    let (files, _) = checkout_files(dir, roots, limits, true, &rule.git_patterns(), &keep, gone)?;
    // The list has its limit; the lines and the log another as long.
    let late = Instant::now() + TIMEOUT;
    let top = dir.canonicalize().ok().filter(|_| !files.is_empty())?;
    let head = head(&top, late, gone);
    // Kept for its commit, an hour at most: a commit a year old falls out of the year.
    let kept_log = kept.log.as_ref().filter(|(was, _, at)| Some(was) == head.as_ref() && at.elapsed() < KEEP_LOG);
    let kept_log = kept_log.map(|(_, commits, _)| commits.clone());
    // The log runs beside the lines' count: two gits at once, the first picture sooner.
    let (lined, log) = std::thread::scope(|scope| {
        let log = kept_log.is_none().then(|| scope.spawn(|| history(&top, head.as_deref(), late, gone)));
        let lined = count_lines(&top, files, head.as_ref(), kept, late, gone);
        (lined, log.and_then(|log| log.join().ok()))
    });
    // Its place closed while git ran: no answer.
    let lined = lined.filter(|_| !gone())?;
    let commits = match (kept_log, log) {
        (Some(commits), _) => commits,
        (None, log) => {
            let (commits, whole) = log.unwrap_or_default();
            let commits = Arc::new(commits);
            kept.log = head.filter(|_| whole).map(|head| (head, commits.clone(), Instant::now()));
            commits
        }
    };
    let (small, plan) = (exclude_for(dir, &rules.small), atlas::repo_with(&lined, &commits));
    let small = (!small.is_empty()).then(|| city_filter::Exclude::only(&small));
    let mut atlas = atlas::atlas(&match small {
        Some(small) => atlas::quieted(plan, &|folder| small.holds(folder)),
        None => plan,
    });
    if let Some(layer) = rules.layer {
        atlas.highlight(&commits, layer);
    }
    Some(atlas)
}

/// Each of `files` (path, bytes) with its lines: git's count of the commit checked out (`head`)
/// where a file's size is its blob's, else read here, with what `kept` has of the last read.
/// None past the read's limit, or once `gone` (the lines counted are kept for the next).
fn count_lines(
    top: &Path,
    files: Vec<(String, u64)>,
    head: Option<&String>,
    kept: &mut Kept,
    late: Instant,
    gone: &dyn Fn() -> bool,
) -> Option<Vec<(String, u64)>> {
    // git counts the lines of what it tracks (quick: its own code, each blob once), with a limit
    // of its own; a file it does not know, or whose size is not the commit's, is read here.
    let known = kept.committed.as_ref().filter(|(was, _)| Some(was) == head).map(|(_, lines)| lines.clone());
    let committed = known.or_else(|| {
        let head = head?;
        let lines = Arc::new(committed_lines(top, head, late, gone)?);
        kept.committed = Some((head.clone(), lines.clone()));
        Some(lines)
    });
    let mut lined = Vec::with_capacity(files.len());
    let mut sized = HashMap::with_capacity(files.len());
    for (name, bytes) in files {
        // A slow disk, or its place closed: no city; the lines counted are kept for the next.
        if Instant::now() > late || gone() {
            kept.lines.extend(sized);
            return None;
        }
        let at = committed.as_ref().and_then(|c| c.get(&name)).filter(|(size, _)| *size == bytes);
        // git's count is of lines ended by a new line; the owner's city counts one more (`a\nb\n` is 3).
        let by_git = at.map(|(_, lines)| if *lines > 0 { lines + 1 } else { 0 });
        let count = by_git.unwrap_or_else(|| {
            let known = kept.lines.get(&name).filter(|(was, _)| *was == bytes).map(|(_, lines)| *lines);
            let count = known.unwrap_or_else(|| if bytes == 0 { 0 } else { lines(&top.join(&name)) });
            sized.insert(name.clone(), (bytes, count));
            count
        });
        lined.push((name, count));
    }
    kept.lines = sized;
    Some(lined)
}

/// Each file of commit `head` at `top`: its size in bytes and its lines, as git counts
/// them (`--numstat` from the empty tree, `ls-tree -l`); none for a file git calls binary (a NUL,
/// or its attributes) or will not count. Nothing of the working tree is read (no filter runs).
/// None if git fails (no commit yet, a SHA-256 repository) or is late.
fn committed_lines(
    top: &Path,
    head: &str,
    late: Instant,
    gone: &dyn Fn() -> bool,
) -> Option<HashMap<String, (u64, u64)>> {
    let git = |args: &[&str]| {
        let mut git = crate::child::git_read(top);
        git.args(args).env("GIT_NO_LAZY_FETCH", "1");
        let left = late.saturating_duration_since(Instant::now());
        let said = crate::child::run_until(git, left, COUNT_BYTES, gone).ok()?;
        said.ok.then_some(said.out)
    };
    let diff = ["diff", "--numstat", "-z", "--no-renames", "--relative", "--no-ext-diff", "--no-textconv"];
    let counts = atlas::numstat(&git(&[&diff[..], &[EMPTY_TREE, head, "--", "."]].concat())?);
    let sizes = atlas::tree_sizes(&git(&["ls-tree", "-r", "-l", "-z", head, "--", "."])?);
    let both = counts.into_iter().filter_map(|(path, n)| Some((sizes.get(&path).copied()?, n?.0, path)));
    Some(both.map(|(size, lines, path)| (path, (size, lines))).collect())
}

/// The commit checked out at `top`, if any: what the commits read last are good for.
fn head(top: &Path, late: Instant, gone: &dyn Fn() -> bool) -> Option<String> {
    let mut head = crate::child::git_read(top);
    head.args(["rev-parse", "--verify", "-q", "HEAD"]);
    let said = crate::child::run_until(head, late.saturating_duration_since(Instant::now()), 256, gone).ok()?;
    Some(said.out.trim().to_string()).filter(|head| said.ok && !head.is_empty())
}

/// A file's lines as the owner's city counts them (`a\nb\n` is 3), read no further than
/// `MOST_LINES` (or `MOST_READ` bytes). None if it is empty, cannot be read, or is binary (a NUL in
/// its first 8,000 bytes, as git judges). A link is not followed.
fn lines(path: &Path) -> u64 {
    use std::io::{BufRead, BufReader, Read};
    use std::os::unix::fs::OpenOptionsExt;
    let open = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path);
    let Ok(file) = open else { return 0 };
    let mut file = BufReader::with_capacity(64 << 10, file.take(MOST_READ));
    match file.fill_buf() {
        Ok(head) if !head.is_empty() && !head[..head.len().min(BINARY)].contains(&0) => {}
        _ => return 0,
    }
    // A line at a time through std's own search (`read_until`): quick in a build not optimised too.
    let (mut lines, mut line) = (1, Vec::new());
    while lines <= MOST_LINES && file.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        lines += u64::from(line.last() == Some(&b'\n'));
        line.clear();
    }
    lines
}

/// The commits of the past year (at most `COMMITS`) that touched each file of the checkout at
/// `top`, each with its time and kind (`strata`), from one `git log`, read-only and hardened as
/// the file list. None if git fails or the read's limit (`late`) comes first: every building is
/// then a stub. Paths are the checkout's own (a folder inside a larger repository: relative to
/// it). Never fetches a missing object (a partial clone). With it, whether git said all (else
/// its newest commits, cut at `LOG_BYTES`).
fn history(top: &Path, head: Option<&str>, late: Instant, gone: &dyn Fn() -> bool) -> (strata::History, bool) {
    let Some(head) = head else { return (strata::History::default(), false) };
    let mut log = crate::child::git_read(top);
    log.args(["log", "--since=12.months", "-n", COMMITS, "--no-renames", "--root", "--relative", "--name-only"]);
    log.args(["-z", "--format=%x01%ct%x09%s", "--no-show-signature", "--no-color", head, "--", "."]);
    log.env("GIT_NO_LAZY_FETCH", "1");
    match crate::child::run_until(log, late.saturating_duration_since(Instant::now()), LOG_BYTES, gone) {
        // Cut at `LOG_BYTES` (git may still end well): its last path may be cut too (`src/a` of
        // `src/abc`), so it is dropped.
        Ok(said) if said.out.len() as u64 >= LOG_BYTES => {
            (strata::history(&said.out[..said.out.rfind('\0').map_or(0, |at| at + 1)]), false)
        }
        Ok(said) if said.ok => (strata::history(&said.out), true),
        _ => (strata::History::default(), false),
    }
}

/// The files git lists in the checkout at `dir` (tracked, and new ones it does not ignore), each
/// with its size, within `(most, most_bytes, timeout)`: at most `most` files, and true if there
/// were more (or more than `most_bytes` of names), all of it within `timeout`; `whole`: a list that was cut is none. Hardened as the status bar's read
/// (`child::git_read`), and only in a folder that, resolved, is one of `roots`
/// (`status_bar::reads_changes`). A link is no file, and nothing under a folder that is a link is
/// one: nothing outside the checkout is looked at. Git lists no untracked file under `skip`
/// (its `--exclude` patterns), and only names `keep` keeps are counted or looked at. `None`: not
/// such a checkout, git failed or took too long, or `gone` said to stop (looked at every 1,024 files).
pub(crate) fn checkout_files(
    dir: &Path,
    roots: &[String],
    (most, most_bytes, timeout): (usize, u64, Duration),
    whole: bool,
    skip: &[String],
    keep: &dyn Fn(&str) -> bool,
    gone: &dyn Fn() -> bool,
) -> Option<(Vec<(String, u64)>, bool)> {
    let top =
        dir.canonicalize().ok().filter(|top| top.to_str().is_some_and(|top| status_bar::reads_changes(top, roots)))?;
    let mut list = crate::child::git_read(&top);
    list.args(["ls-files", "-z", "--cached", "--others", "--exclude-standard"]);
    list.args(skip.iter().map(|pattern| format!("--exclude={pattern}")));
    if gone() {
        return None;
    }
    let late = Instant::now() + timeout;
    let said = crate::child::run_until(list, timeout, most_bytes, gone).ok()?;
    // Cut at `most_bytes`: git stops on the closed pipe, and the last name may be half of one.
    let full = said.out.len() as u64 >= most_bytes;
    if !said.ok && !full {
        return None;
    }
    let mut names: Vec<&str> = said.out.split('\0').filter(|name| !name.is_empty()).collect();
    if full {
        names.pop();
    }
    names.retain(|name| keep(name));
    let cut = full || names.len() > most;
    if cut && whole {
        return None;
    }
    names.truncate(most);
    // Each folder on the way, asked once: a real folder, not a link to one elsewhere.
    let mut folders: HashMap<&Path, bool> = HashMap::new();
    let real = |folder: &Path| std::fs::symlink_metadata(top.join(folder)).is_ok_and(|at| at.is_dir());
    let mut files: Vec<(String, u64)> = Vec::new();
    for (i, name) in names.into_iter().enumerate() {
        // A slow disk: the limit is the whole read's, not git's alone.
        if Instant::now() > late || (i % 1024 == 0 && gone()) {
            return None;
        }
        let mut over = Path::new(name).ancestors().skip(1).filter(|folder| !folder.as_os_str().is_empty());
        if !over.all(|folder| *folders.entry(folder).or_insert_with(|| real(folder))) {
            continue;
        }
        if let Some(file) = std::fs::symlink_metadata(top.join(name)).ok().filter(|file| file.is_file()) {
            files.push((name.to_string(), file.len()));
        }
    }
    Some((files, cut))
}

/// A picture asked for: the folder, its plan, the lit files (place ids, colours), the size in
/// pixels and whether its buildings are glass. Empty places with one key share one picture.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    /// The theme it is drawn in (`look::id`).
    theme: usize,
    dir: String,
    plan: usize,
    lit: Vec<(String, u32)>,
    size: (u32, u32),
    glass: bool,
    /// How much shows of the files its change leaves alone (`city_layers`).
    rest: ottospace_core::city_layers::Rest,
    synthwave: bool,
    /// How far through its rise, in thousandths: 1000 standing.
    rise: u16,
    /// The camera's view, as bits: yaw, pitch, zoom, pan, lift, elevation.
    view: [u32; 7],
    /// How far below the picture's middle the fitted city's is, as bits (`space::LOWER`).
    lower: u32,
    /// The shares of its height kept clear over its top (under a tall tab's hints) and bottom
    /// (the new-task box), as bits.
    room: [u32; 2],
    /// `city_folder_colors`: folder name to colour name.
    folders: Vec<(String, String)>,
    /// The user's drag (or a reset's ease) moves its camera: rendered at half size, unnamed.
    moving: bool,
    /// While its level of detail changes (`Made::settling`), the frame it is drawn for (a 16 ms
    /// step); 0 at rest. Under Reduce Motion (`calm`) a level changes at once.
    detail_at: u64,
    calm: bool,
    /// Drawn straight to its place's live layer (`city_live_layer`), not read back as an image.
    live: bool,
    /// Names drawn in the picture (`city_wall_names`).
    walls: bool,
    /// The window's scale, in hundredths.
    scale: u32,
    /// As near as it fits whichever way it turns (`Layout::close`): the Curtain's, read from across a room.
    close: bool,
    /// Roof caps by kind of file (`city_kinds`).
    kinds: bool,
    /// A change too small to see is a dot, and a changed building's footprint glows (`change_dots` flag);
    /// off, a closed folder glows for the change under it.
    dots: bool,
    /// Its checkout's change from its base (`review`): changed files lit by kind, the rest glass.
    changes: Changes,
    /// The places its agents are over (place ids) and their colours: each a beam from its roof
    /// up to the icon, and its roof glowing (a page: `worked`), in the picture (depth tested), the first agent's.
    perched: Vec<(String, u32)>,
    /// The places whose files its agents and their sub-agents read or edit: rows on their roofs.
    worked: Vec<(String, u32, [RowOf; scene::ROWS])>,
    /// The open roof's file (a place id) and its lines (`Roof`), drawn on it once near.
    open: Option<(String, ByRead<[scene::Bar]>)>,
    /// Its commits, drawn behind it (`city_commits`).
    ranges: Option<ranges::Ranged>,
    /// A layer's heat, its buildings' colours (`own_layers`): it recolours the plan there is, read again for none.
    heat: Option<ByRead<ottospace_core::model::own_layers::Heat>>,
}

/// An open roof's lines, or a layer's heat, as a picture's key holds them: compared by where they are, one read each.
struct ByRead<T: ?Sized>(Arc<T>);

impl<T: ?Sized> Clone for ByRead<T> {
    fn clone(&self) -> Self {
        ByRead(self.0.clone())
    }
}

impl<T: ?Sized> PartialEq for ByRead<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T: ?Sized> Eq for ByRead<T> {}

impl<T: ?Sized> std::hash::Hash for ByRead<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).cast::<()>().hash(state);
    }
}

/// A checkout's change as a picture's key holds it: copied once a change (the core's files, by
/// where they are), compared and hashed by that, not file by file each frame.
#[derive(Clone, Default)]
pub(crate) struct Changes {
    at: usize,
    files: Arc<[ottospace_core::review::File]>,
}

impl Changes {
    /// The core's `files`, the copy kept if it is of them.
    pub(crate) fn of(files: &[ottospace_core::review::File], kept: Option<&Changes>) -> Changes {
        let at = files.as_ptr() as usize;
        match kept {
            Some(kept) if kept.at == at && kept.files.len() == files.len() => kept.clone(),
            _ => {
                let mut files = files.to_vec();
                files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
                Changes { at, files: files.into() }
            }
        }
    }

    pub(crate) fn file(&self, id: &str) -> Option<&ottospace_core::review::File> {
        let path = id.strip_suffix('/').unwrap_or(id);
        let i = self.files.binary_search_by(|f| f.path.as_str().cmp(path)).ok()?;
        self.files.get(i)
    }

    /// A file under folder `id` changed, or was moved out of it.
    fn within(&self, id: &str) -> bool {
        let folder = format!("{}/", id.trim_end_matches('/'));
        let i = self.files.partition_point(|f| f.path.as_str() < folder.as_str());
        self.files.get(i).is_some_and(|f| f.path.starts_with(&folder))
            || self.files.iter().any(|f| f.from.as_ref().is_some_and(|from| from.starts_with(&folder)))
    }

    /// How much of itself folder `id` keeps, its plinth and its name: whole with no change, or one in it.
    pub(crate) fn kept(&self, id: &str, rest: ottospace_core::city_layers::Rest) -> f32 {
        if self.is_empty() || self.within(id) { 1. } else { rest.folder() }
    }

    fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

impl PartialEq for Changes {
    fn eq(&self, other: &Self) -> bool {
        (self.at, self.files.len()) == (other.at, other.files.len())
    }
}

impl Eq for Changes {}

impl std::hash::Hash for Changes {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (self.at, self.files.len()).hash(state);
    }
}

/// The plan of a place whose folder is not read yet: no files, its grid alone, which its city
/// then rises from (`Key::grid`).
static EMPTY: std::sync::LazyLock<Arc<Atlas>> = std::sync::LazyLock::new(Arc::default);

impl Key {
    /// A picture of the grid alone, its folder not read yet.
    fn grid(&self) -> bool {
        self.plan == Arc::as_ptr(&EMPTY) as usize
    }

    fn view(&self) -> View {
        let [yaw, pitch, zoom, x, z, lift, elevation] = self.view.map(f32::from_bits);
        View { yaw, pitch, zoom, pan: [x, z], lift, elevation }
    }
}

impl Key {
    /// The same picture standing (not a frame of its rise).
    fn standing(&self) -> Key {
        Key { rise: 1000, ..self.clone() }
    }

    /// What its layout depends on (`scene::Layout`): not its camera, rise or motion. A camera
    /// move lays nothing out again.
    fn laid(&self) -> Key {
        Key {
            rise: 1000,
            view: [0; 7],
            moving: false,
            detail_at: 0,
            calm: false,
            synthwave: false,
            live: false,
            walls: false,
            perched: Vec::new(),
            worked: Vec::new(),
            open: None,
            ranges: None,
            ..self.clone()
        }
    }

    /// Rendered at half size while it moves or rises: a quarter of the GPU's work, the copy out
    /// and the upload, stretched for a moment; standing, at full size.
    fn render_size(&self) -> (u32, u32) {
        let (w, h) = self.size;
        // A live layer draws nothing to copy: full size always.
        if self.live {
            return (w, h);
        }
        if self.moving || self.rise < 1000 { ((w / 2).max(1), (h / 2).max(1)) } else { (w, h) }
    }
}

/// A thing the picture may name (`city_labels`): its place, how it is named, its name, its
/// bounds and the middle of its top (where its name is centred), in shares of the picture.
struct Mark {
    place: usize,
    tier: Tier,
    text: String,
    bounds: [f32; 4],
    top: (f32, f32),
    face: [(f32, f32); 4],
}

/// A picture made: where, in shares of it, the lit buildings and the things it may name are;
/// the scene and plan it shows, for what the pointer is over.
struct Made {
    key: Key,
    image: Arc<RenderImage>,
    lit: Vec<([f32; 4], (f32, f32))>,
    marks: Vec<Mark>,
    /// The names it drew on plinths (`city_wall_names`).
    signs: Vec<Sign>,
    scene: Scene,
    plan: Arc<Atlas>,
    places: usize,
    groups: usize,
    render_us: u64,
    /// The GPU's part of it: what a rise's frame costs once the city is laid out.
    gpu_us: u64,
    /// When a place last painted it: the newest unused are kept (`KEPT_PICTURES`).
    used: Instant,
    /// When it was made, and whether it was painted yet: its wait to be painted is timed once
    /// (`Drawn::waits`).
    made_at: Instant,
    painted: bool,
    /// When its place asked for it: its wait to be shown is timed from then (`Drawn::waits`).
    asked_at: Instant,
    /// Presented on its place's live layer: there is no image to paint.
    live: bool,
    /// The layer it was presented on, by address (0: none): one replaced since holds none of it.
    layer: usize,
    /// Its levels of detail (`lod`): the ladder, and whether a level still changes (or waits to),
    /// so more pictures are asked for until it settles.
    tree: Arc<lod::Tree>,
    settling: bool,
    /// Its highest top (`Scene::beam_height`): measured once a picture, not each paint.
    tall: f32,
}

/// What a city pane waiting to glide shows and asks for (`Place::glide`).
#[derive(Clone, Copy, PartialEq)]
enum Hold {
    /// Not its own folder's city yet (its worktree made): the grid alone, no picture asked.
    Hidden,
    /// Its own folder's: a picture made for its fit alone, none shown.
    Fit,
    /// Only pictures at the glide's start, asked and shown.
    At([u32; 7]),
}

/// The next frame of a place's first city's rise, in thousandths: forward only, so it plays once a
/// folder. It waits at its start until a frame of it can show (`ready`): a slow layout or a glide's
/// hold uses up none of it. Over at once with its city already `standing` (it would fall to rise), or `calm`.
fn rise_next(rise: &mut Clock, ready: bool, standing: bool, calm: bool, now: Instant) -> u16 {
    if !rise.playing() && !rise.done() {
        if standing {
            rise.stop(Why::Shown);
        } else if ready {
            rise.begin(now);
        }
    }
    rise.step(now, calm).map_or(1000, |share| (share * 100.) as u16 * 10)
}

/// A city's camera on its way to the model's: whose, and the view it eases from.
pub(crate) struct Ease {
    at: At,
    from: View,
    clock: Clock,
}

/// Whether cities are lights in the dark, their ground black.
pub(crate) fn synthwave() -> bool {
    crate::config::live().city_synthwave.unwrap_or(true) && !crate::look::theme().is_light()
}

/// An empty place in its controls' names: `tab`, `rail`, or its pane's id.
pub(crate) fn place_id(at: At) -> String {
    match at {
        At::Tab(_) => "tab".into(),
        At::Rail => "rail".into(),
        At::Curtain => "curtain".into(),
        At::Pane(id) => id.to_string(),
    }
}

/// `bounds` grown about its middle to the shape of a picture of `size`.
fn covering(bounds: Bounds<Pixels>, (w, h): (u32, u32)) -> Bounds<Pixels> {
    let made = gpui::size(gpui::DevicePixels(w.max(1) as i32), gpui::DevicePixels(h.max(1) as i32));
    let over = gpui::ObjectFit::Cover.get_bounds(bounds, made);
    // As made, to the pixel's rounding: where it is.
    let off = (over.size.width - bounds.size.width).max(over.size.height - bounds.size.height);
    if off < px(1.) { bounds } else { over }
}

/// The pane a floor is.
fn pane_of(floor: Floor) -> Option<ottospace_core::PaneId> {
    match floor {
        Floor::Pane(pane) => Some(pane),
        Floor::Main | Floor::Rail | Floor::Curtain => None,
    }
}

/// One empty place's city, as the last frame drew it.
#[derive(Default)]
struct Place {
    roof: Option<roof::Roof>,
    tiles: Vec<roof::Tile>,
    /// The picture it asks for, and the one it painted last (shown, stretched, until the asked
    /// one is made).
    asked: Option<Key>,
    shown: Option<Key>,
    /// Too small for a city (`empty::CITY_LEAST`): its lattice instead. Measured: a frame laid
    /// it out (a folder is read only for a place measured and not too small).
    small: bool,
    measured: bool,
    /// The scale of the window it is in.
    scale: f32,
    /// Of the last paint: where, in window points, in which window, and its names (by place,
    /// where); kept first by the next (`city_labels::place`).
    bounds: Bounds<Pixels>,
    /// The new-task box's room over its bottom: the picture's, not the pointer's.
    foot: Pixels,
    window: Option<WindowId>,
    names: Vec<(usize, Tier, Bounds<Pixels>)>,
    /// The box the user's pointer is over (an index into the scene's blocks), where that pointer
    /// was (found again in a new picture), and its beam as the last paint drew it.
    hovered: Option<usize>,
    pointer: Option<Point<Pixels>>,
    beacon: Option<Beacon>,
    /// The bar of its commits under the pointer.
    bar: Option<ottospace_core::ranges::At>,
    /// The box whose beam fades in, and since when.
    fading: Option<(usize, Instant)>,
    /// The lit buildings' beams the last paint drew: foot and end.
    lit_beams: Vec<[f32; 4]>,
    /// A review list's cursor's beam as drawn (foot and end), if any.
    cursor_beam: Option<[f32; 4]>,
    /// The number of a review's stop, if drawn.
    stop: Option<usize>,
    /// The changes layer's dots the last paint drew (`lod::Tree::change_dots`), window points.
    change_dots: Vec<(lod::Dot, [f32; 2])>,
    /// Of `pins`: how many of files read, and how many comments they say.
    pin_marks: [usize; 2],
    /// The changed files' names the last paint drew on beams (`city_labels::pins`), and whose
    /// (each pin's strongest file): placed first in the next paint.
    pins: usize,
    pin_keys: Vec<lod::Member>,
    /// Go-to's lit boxes (`city_goto`), their beams as drawn, and its highlighted one's.
    goto_lit: usize,
    goto_beams: Vec<[f32; 4]>,
    goto_selected: Option<[f32; 4]>,
    /// When it was first laid out; how long after that its first picture painted (ms); whether
    /// it painted without one first (its lattice waited); since when its first picture fades in.
    since: Option<Instant>,
    /// The newest picture made for it: painted until the one asked for comes.
    newest: Option<Key>,
    first_ms: Option<u64>,
    waited: bool,
    fade: Option<Clock>,
    /// Its first city's rise: none before its folder is read.
    rise: Option<Clock>,
    /// The folder its first show (timed, faded, risen) is of: another starts it again.
    of: Option<String>,
    /// Its lattice shown for a failed picture: kept until a picture paints, never a blank place
    /// while a failed GPU is tried again.
    fell_back: bool,
    /// The agents' icons the last paint drew, and the one under the user's pointer (its key).
    icons: Vec<Icon>,
    hovered_agent: Option<String>,
    /// The pull requests' discs the last paint drew.
    pulls: Vec<pulls::PullIcon>,
    /// The dots of `config.ts`'s layers the last paint drew.
    own_pins: Vec<pins::PinDot>,
    /// Its agents' reads and searches playing (`glimmer`).
    glimmer: Glimmer,
    /// A picked function's callers and uses, on the rail's.
    arcs: std::rc::Rc<std::cell::RefCell<arcs::Arcs>>,
    /// Behind its tab's panes (`city_behind`): no names, no hints, no pointer.
    behind: bool,
    /// While it glides, the whole city's size: its one picture is made at that, not at each size between.
    goal: Option<gpui::Size<Pixels>>,
    /// Its picture on that way, over the next one: whole until that shows, then it fades (`Drawn::ghost`).
    ghost: Option<(Arc<gpui::RenderImage>, String, Clock)>,
    /// The size of the picture its live layer holds: the rail's, whose size changes at a click.
    layer: Option<(u32, u32)>,
    /// A glide's hold (`city_glide_start`): never a picture at its end shows, to jump back from.
    glide: Option<Hold>,
}

impl Place {
    /// A frame of its rise was too slow or failed: its city's standing picture fades in instead.
    fn no_rise(&mut self, floor: Floor, why: Why) {
        self.rise.get_or_insert_with(|| Clock::new(Anim::CityRise, pane_of(floor), RISE)).stop(why);
        self.newest = None;
    }

    /// `at` is on the picture and not over the new-task box's room.
    fn hit(&self, at: Point<Pixels>) -> bool {
        // On its way to another size it is drawn past its bounds, and moves: nothing is under the pointer.
        self.goal.is_none() && self.bounds.contains(&at) && at.y < self.bounds.bottom() - self.foot
    }

    /// Its standing picture made: that one is its newest, no older one. Kept as newest, it is
    /// painted after the camera moved on (a spin's next step asks another before it paints).
    /// One asking for none (too small) shows none.
    fn forget_older(&mut self, made: impl Fn(&Key) -> bool) {
        if self.newest != self.asked && self.asked.as_ref().is_none_or(made) {
            self.newest = self.asked.clone();
        }
    }
}

/// A read's flash, a search's sweep, and the files a search's result named, lit: this long each.
const FLASH: Duration = Duration::from_millis(450);
const SWEEP: Duration = Duration::from_millis(800);
const FOUND: Duration = Duration::from_millis(1500);
/// Glimpses this close together play as one: a burst of 20 reads is one ripple, not 20.
const TOGETHER: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, PartialEq)]
enum Play {
    Flash,
    Sweep,
    Found,
}

impl Play {
    fn length(self) -> Duration {
        match self {
            Play::Flash => FLASH,
            Play::Sweep => SWEEP,
            Play::Found => FOUND,
        }
    }
}

/// One effect playing: over these boxes (a sweep over `whole`: the ground), in this colour.
struct Effect {
    play: Play,
    blocks: Vec<usize>,
    whole: bool,
    colour: theme::Token,
    since: Instant,
}

/// The glimpses a place has played (by id; a search's result as `<id>#found`), and what plays.
/// Those there at its first paint are taken as played: opening a city replays nothing.
#[derive(Default)]
struct Glimmer {
    seen: HashSet<String>,
    order: std::collections::VecDeque<String>,
    began: bool,
    effects: Vec<Effect>,
}

/// The most glimpses a place remembers as played: the oldest are forgotten first.
const SEEN: usize = 8192;

impl Glimmer {
    /// Whether `key` is new: then it is played, and remembered.
    fn see(&mut self, key: String) -> bool {
        if self.seen.contains(&key) {
            return false;
        }
        if self.order.len() == SEEN
            && let Some(old) = self.order.pop_front()
        {
            self.seen.remove(&old);
        }
        self.order.push_back(key.clone());
        self.seen.insert(key)
    }
}

/// An agent working in the city, to draw: its task (none: a session no task has) and a key
/// that tells it from the others, its colour, badge letters (a session's: its runner's glyph),
/// title (its hover's) and the place it is at (an atlas id), if any.
#[derive(Clone)]
struct Floating {
    task: Option<TaskId>,
    key: String,
    colour: theme::Token,
    mono: String,
    title: String,
    at: Option<String>,
    /// It is at no file: `at` is the one it was last at (`Agent::last`), its light low there.
    rests: bool,
    /// What its call does to that file (`Agent::work`): the rows on its roof.
    work: Option<Work>,
    /// A call of it runs: its building, or the icon at no file, pulses (`PULSE`).
    busy: bool,
    /// The sub-agents it runs: their icons under it or over their files (`SUBS` at most, then `+n`).
    subagents: usize,
    /// The call it runs: its icon (by `act`, on files) at the agent's corner, its line (the sidebar's) under it.
    station: Option<ottospace_core::activity::Station>,
    act: Option<FileAct>,
    line: Option<String>,
    /// A session followed by its file, caught up (`Agent::followed`).
    followed: bool,
    /// Its context window used, and its level (`Agent::context`).
    context: Option<(f32, ottospace_core::activity::Level)>,
    /// What it does between calls (`Agent::mood`), and when the message `Sent` shows was sent.
    mood: Option<Mood>,
    sent_at: Option<u64>,
    /// Its sub-agents at work, each a small icon tied to it (`Agent::subs`).
    subs: Vec<FloatSub>,
    /// It needs the person (`Agent::needs`): its radar pings round it.
    needs: bool,
    /// Its turn is over (`Agent::over`): dimmed, no light on its file.
    over: bool,
    /// The files it was at (`Agent::last`): a faint line to each it is not at now.
    trail: Vec<String>,
    /// The lines its edit adds and removes, after its line (`Agent::edited`).
    edited: Option<(usize, usize)>,
    /// How far through the glow of the answer just given it from here (`Effect::CityGlow`).
    glow: Option<f32>,
    /// The worktree it works in, by its branch, where that is not the city's own checkout.
    tree: Option<String>,
}

impl Floating {
    /// Its title as a hover says it, with its worktree.
    fn named(&self) -> String {
        self.tree.as_ref().map_or_else(|| self.title.clone(), |tree| in_tree(&self.title, tree))
    }

    /// The colour of its disc and its light: its own, amber while it needs the person.
    fn light(&self) -> theme::Token {
        if self.needs { theme::task(Group::NeedsYou) } else { self.colour }
    }
}

/// A sub-agent to draw: its key (its call's id), the place it is at (a building), its station.
#[derive(Clone)]
struct FloatSub {
    key: String,
    at: Option<String>,
    work: Option<Work>,
    station: Option<Station>,
    act: Option<FileAct>,
}

/// An agent's icon as a paint drew it: its centre and glide (window points), its box, whether its cone shines on a building, its place in a fan (`k` of `n`).
#[derive(Clone)]
struct Icon {
    task: Option<TaskId>,
    key: String,
    glided: Glided,
    rect: Bounds<Pixels>,
    cone: bool,
    /// At no file: over the one it was last at (`Floating::rests`).
    rests: bool,
    fan: (usize, usize),
    pulsing: bool,
    subagents: usize,
    /// Its call's station (its icon drawn at its corner where it fits), and where its call's
    /// line was drawn (never its words).
    station: Option<ottospace_core::activity::Station>,
    caption: Option<Bounds<Pixels>>,
    followed: bool,
    /// What its call draws round it: a shell line's beam, a network call's antenna.
    effect: Option<Around>,
    context: Option<(f32, ottospace_core::activity::Level)>,
    mood: Option<Mood>,
    /// Its sub-agents' icons as drawn.
    subs: Vec<SubIcon>,
    /// The keys of all it runs, drawn or not (off the picture): none flies out of it again.
    started: Vec<String>,
    /// It needs the person: its radar pings (`motions::Marks::radar`).
    needs: bool,
    /// Its call's icon (`dial::tool`).
    tool: Option<&'static str>,
    /// The green and red rows of code on its roof; none with no rows there.
    rows: Option<[usize; 2]>,
    /// Its turn is over, and how many faint lines run to files it touched.
    over: bool,
    trail: usize,
    /// It works in another worktree of the city's repository.
    elsewhere: bool,
}

impl Icon {
    /// `at` is on it or on one of its sub-agents'.
    fn hit(&self, at: Point<Pixels>) -> bool {
        self.rect.contains(&at) || self.subs.iter().any(|sub| sub.rect.contains(&at))
    }
}

/// A sub-agent's small icon as a paint drew it: where it is and its glide, its rect, whether it is over a building, its station.
#[derive(Clone)]
struct SubIcon {
    key: String,
    glided: Glided,
    rect: Bounds<Pixels>,
    cone: bool,
    station: Option<Station>,
    tool: Option<&'static str>,
    rows: Option<[usize; 2]>,
}

/// What an agent's running call draws round its icon (`agents`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Around {
    Beam,
    Antenna,
}

/// A hovered box's beacon as drawn: whether a file's, whether lit; a file's beam (foot and end)
/// or a folder's outline (its top face's corners); its label.
#[derive(Clone, Copy)]
struct Beacon {
    file: bool,
    lit: bool,
    beam: Option<[f32; 4]>,
    outline: Option<[[f32; 2]; 4]>,
    label: Bounds<Pixels>,
    /// A file's kind, named in its label (`city_kinds`).
    kind: Option<city_kinds::FileKind>,
}

/// The pictures made and what each empty place drew: for the state of a test run, no name or
/// path in it.
#[derive(Default)]
pub struct Drawn {
    pictures: HashMap<Key, Made>,
    /// Sent to the picture's thread and not answered yet: never sent twice.
    sent: HashSet<Key>,
    /// Why a picture could not be made (no GPU, a failed render): not asked for again until a
    /// failed GPU may open again (`Backoff`). Its places draw the lattice.
    failed: HashMap<Key, String>,
    /// The GPU's opens seen (`Painter::retry`).
    opens_seen: u64,
    places: HashMap<Floor, Place>,
    renders: usize,
    paints: usize,
    /// Frames the hovered beam's fade asked for: none under Reduce Motion.
    beam_frames: u64,
    /// Frames a first picture's fade-in asked for: none at rest, none under Reduce Motion.
    fade_frames: u64,
    /// Frames a first city's rise painted: none at rest, none under Reduce Motion.
    rise_frames: u64,
    /// Rises started: one per folder a place shows, none under Reduce Motion.
    rises: u64,
    /// Frames an agent's icon gliding to another file asked for: none at rest or under Reduce Motion.
    agent_frames: u64,
    /// Frames a read's flash, a search's sweep or its result's light asked for: none once they
    /// end, none under Reduce Motion.
    glimmer_frames: u64,
    /// Pictures no place shows: GPUI keeps each in the window's atlas until it is dropped.
    retired: Vec<Arc<RenderImage>>,
    /// While a spin runs: its place, and each new picture's wait there from made to painted and
    /// from asked to painted, in ms.
    waits: Option<(Floor, Vec<(f32, f32)>)>,
    /// While a spin runs: the pictures made for its place, and its place's paints.
    spin_made: usize,
    spin_paints: usize,
    /// Each place's live layer (`city_live_layer`), the folder it draws and its window, and the windows made
    /// transparent over one.
    live_views: HashMap<Floor, (ottospace_mac::live_layer::LiveLayer, String, WindowId)>,
    transparent: HashSet<WindowId>,
    /// The picture last presented on each place's live layer.
    presented: HashMap<Floor, Key>,
    /// Where this frame placed a live layer showing a picture of its own: the only rectangles the
    /// background of the window drawn leaves open (`background_around`). Emptied each frame.
    live_shown: HashMap<Floor, Bounds<Pixels>>,
    /// Since when each place's live layer has had its hole closed, while it waits to hide (`UNCOVER`).
    unshown: HashMap<Floor, Instant>,
    /// Live layers of places gone, each since when: dropped `UNCOVER` later.
    leaving: Vec<(ottospace_mac::live_layer::LiveLayer, Instant)>,
}

pub type Shared = Rc<RefCell<Drawn>>;

/// A picture asked for by a place.
type PaintJob = (Floor, Key, Arc<Atlas>, Instant);

/// Each place's live layer as the main thread placed it: its `CAMetalLayer`, held, and its size in
/// pixels. The picture's thread draws to it (`city_live_layer`).
pub(crate) type LiveTargets =
    Arc<std::sync::Mutex<HashMap<Floor, (ottospace_mac::live_layer::MetalLayer, (u32, u32))>>>;

/// What the pictures of the place spinning (`spinning`) did: its layer's presents, each one's wait
/// from asked to presented and each picture's render (ms).
#[derive(Default)]
pub(crate) struct LiveStats {
    presents: std::sync::atomic::AtomicU64,
    spinning: std::sync::Mutex<Option<Floor>>,
    shown: std::sync::Mutex<Vec<f32>>,
    render: std::sync::Mutex<Vec<f32>>,
}

/// Renders pictures on a thread of its own, the newest each place asked for only (a camera or a
/// size that moved on is skipped: `latest_each`). The GPU is opened at the first, or before it
/// (`warm`), and kept; none (or `OTTOSPACE_CITY_NO_GPU` in a test run) and every picture fails
/// until it opens again (`Backoff`). A device lost is opened anew.
pub struct Painter {
    /// Rung for each picture made: the main thread takes it at once (`Bell::rung`), not at the
    /// loop's next tick, so a turn's picture is painted on the next frame.
    pub(crate) bell: Arc<ottospace_mac::wake::Bell>,
    jobs: Sender<PaintJob>,
    made: Receiver<(PaintJob, Option<Result<Made, String>>)>,
    /// The live layers placed, and what their pictures did.
    pub(crate) live: LiveTargets,
    pub(crate) stats: Arc<LiveStats>,
    gpu: Locked<Option<Result<Gpu, String>>>,
    /// When a GPU that failed to open opens again. Its own lock, held only briefly: the main
    /// thread takes it.
    backoff: Locked<Backoff>,
    /// The device was lost (`Gpu::on_lost`): the next picture opens a new one.
    lost: Arc<std::sync::atomic::AtomicBool>,
    /// The GPU's early opening was started (`warm`): once, never waited on.
    warming: Arc<std::sync::atomic::AtomicBool>,
}

/// Owned by the picture's thread and, while it opens the GPU early, the warming one.
type Locked<T> = Arc<std::sync::Mutex<T>>;

/// A failed open's first wait, doubled at each failure after it, to `RETRY_MOST`.
const RETRY_FIRST: Duration = Duration::from_secs(5);
const RETRY_MOST: Duration = Duration::from_secs(300);

/// When a GPU that failed to open is opened again: 5 s after, doubling to 5 min; at once after
/// the displays change. Only a picture asked for opens it.
#[derive(Default)]
pub(crate) struct Backoff {
    /// Failed opens since the last that opened.
    tries: u32,
    /// Failures since the last display change: the wait doubles with them.
    doubled: u32,
    /// None: it may open now.
    next: Option<Instant>,
    /// The displays' last change.
    displays: Option<Instant>,
    /// Opens that opened: a failure cached before one is stale.
    opens: u64,
}

impl Backoff {
    /// Whether a failed GPU may open again at `now`. None failed: no.
    pub(crate) fn due(&self, now: Instant) -> bool {
        self.tries > 0 && self.next.is_none_or(|at| now >= at)
    }

    /// An open, started when the displays had last changed at `since`, failed at `now`: the tries
    /// so far. A display change while it ran keeps the next at once.
    fn failed(&mut self, now: Instant, since: Option<Instant>) -> u32 {
        let wait = RETRY_FIRST.saturating_mul(1 << self.doubled.min(16)).min(RETRY_MOST);
        let next = (self.displays == since).then_some(now + wait);
        (self.tries, self.doubled, self.next) = (self.tries + 1, self.doubled + 1, next);
        self.tries
    }

    fn opened(&mut self) {
        (self.tries, self.doubled, self.next, self.opens) = (0, 0, None, self.opens + 1);
    }

    /// The displays changed at `now`: a failed GPU opens at the next picture, its wait from 5 s again.
    pub(crate) fn displays_changed(&mut self, now: Instant) {
        (self.doubled, self.next, self.displays) = (0, None, Some(now));
    }
}

/// wgpu's words for the log: its first line, ASCII, at most 200 chars. They name backends,
/// features and limits, never a path or anything of the user's.
fn words(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    line.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(200).collect()
}

/// Opens made in this run, for `OTTOSPACE_CITY_NO_GPU=<n>`.
static OPENS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A test run's refusal (`OTTOSPACE_CITY_NO_GPU`): a number above 1 fails the first that many
/// opens; any other value, every one.
fn refused() -> bool {
    let n = OPENS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    let Some(value) = std::env::var_os("OTTOSPACE_E2E").and(std::env::var_os("OTTOSPACE_CITY_NO_GPU")) else {
        return false;
    };
    value.to_str().and_then(|v| v.parse::<u32>().ok()).filter(|first| *first > 1).is_none_or(|first| n <= first)
}

/// The GPU, opened and warmed (`Gpu::new`, `Gpu::warm`); or why not, logged (`city_gpu_failed`)
/// at a streak's 1st, 2nd, 4th.. failure. A panic opening it is a failure, never a poisoned lock.
fn open_gpu(backoff: &Locked<Backoff>, lost: &Arc<std::sync::atomic::AtomicBool>) -> Result<Gpu, String> {
    let since = lock(backoff).displays;
    let opened = if refused() {
        Err(crate::boxes_gpu::NoGpu { stage: "test", error: "no GPU (test)".into(), adapter: None })
    } else {
        std::panic::catch_unwind(Gpu::new).unwrap_or_else(|_| {
            Err(crate::boxes_gpu::NoGpu { stage: "panic", error: "opening the GPU panicked".into(), adapter: None })
        })
    };
    let now = Instant::now();
    let mut backoff = lock(backoff);
    let no = match opened {
        Ok(gpu) => {
            backoff.opened();
            drop(backoff);
            lost.store(false, std::sync::atomic::Ordering::Relaxed);
            let flag = lost.clone();
            // `Destroyed` is a `Gpu` of ours dropped: no loss.
            gpu.on_lost(move |reason, said| {
                if reason == wgpu::DeviceLostReason::Unknown {
                    flag.store(true, std::sync::atomic::Ordering::Relaxed);
                    crate::event_log::event("city_gpu_lost", serde_json::json!({ "error": words(&said) }));
                }
            });
            gpu.warm();
            return Ok(gpu);
        }
        Err(no) => no,
    };
    let tries = backoff.failed(now, since);
    let display_ms = backoff.displays.map(|at| now.duration_since(at).as_millis() as u64);
    // The log's write waits for its file: not while the main thread may wait for this lock.
    drop(backoff);
    if tries.is_power_of_two() {
        let info = no.adapter.as_ref();
        crate::event_log::event(
            "city_gpu_failed",
            serde_json::json!({
                "stage": no.stage,
                "error": words(&no.error),
                "adapter": info.map(|i| words(&i.name)),
                "backend": info.map(|i| i.backend.to_str()),
                "device_type": info.map(|i| format!("{:?}", i.device_type)),
                "driver": info.map(|i| words(&i.driver)),
                "tries": tries,
                "display_ms": display_ms,
            }),
        );
    }
    Err(no.to_string())
}

/// Drops the GPU held if it was lost, or failed and its wait is over (`Backoff`), and opens one
/// if none is held: whether it opened one, and the GPU held.
fn reopen<'a>(
    slot: &'a mut Option<Result<Gpu, String>>,
    backoff: &Locked<Backoff>,
    lost: &Arc<std::sync::atomic::AtomicBool>,
) -> (bool, &'a Result<Gpu, String>) {
    let stale = match slot {
        Some(Ok(_)) => lost.swap(false, std::sync::atomic::Ordering::Relaxed),
        Some(Err(_)) => lock(backoff).due(Instant::now()),
        None => true,
    };
    if stale {
        *slot = None;
    }
    (stale, slot.get_or_insert_with(|| open_gpu(backoff, lost)))
}

impl Painter {
    pub fn new() -> Self {
        let gpu: Locked<Option<Result<Gpu, String>>> = Arc::default();
        let (backoff, lost) = (Locked::<Backoff>::default(), Arc::<std::sync::atomic::AtomicBool>::default());
        let (held, backoff_held, lost_held) = (gpu.clone(), backoff.clone(), lost.clone());
        // The layouts made and their colours, by what they depend on, the newest last: a rise's
        // frames and a camera's moves lay one out once (two places of one checkout, two sizes).
        let mut last: Layouts = Vec::new();
        let mut details = Details::new();
        // Each place's billboards named last (`city_walls::billboards`), by its plan.
        let mut picks: HashMap<(Floor, usize), Vec<usize>> = HashMap::new();
        let bell = Arc::new(ottospace_mac::wake::Bell::default());
        let ring = bell.clone();
        let (live, stats) = (LiveTargets::default(), Arc::new(LiveStats::default()));
        let (targets, counted) = (live.clone(), stats.clone());
        // Each place's surface over its live layer, made on this thread: its layer and size.
        let mut surfaces: HashMap<Floor, (usize, (u32, u32), wgpu::Surface<'static>)> = HashMap::new();
        let mut opens = 0;
        let mut paint = move |(floor, key, plan, asked): &PaintJob| {
            let mut gpu = lock(&held);
            let (fresh, opened) = reopen(&mut gpu, &backoff_held, &lost_held);
            // A new GPU makes its own surfaces, opened here or for a factory's floor (`SharedGpu`).
            let now = lock(&backoff_held).opens;
            if std::mem::replace(&mut opens, now) != now || fresh {
                surfaces.clear();
            }
            // A panic in the GPU's code fails this picture, and the GPU is opened again next time.
            let picture = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                opened.as_ref().map_err(Clone::clone).and_then(|gpu| {
                    let detail = details.remove(&(*floor, key.plan));
                    let target = (targets.lock().ok())
                        .and_then(|t| {
                            // A surface whose layer is gone or replaced goes: each holds its layer.
                            surfaces.retain(|of, (at, ..)| t.get(of).is_some_and(|(l, _)| l.as_ptr() as usize == *at));
                            t.get(floor).cloned()
                        })
                        .filter(|_| key.live);
                    let surface = match &target {
                        Some((layer, size)) => {
                            if !surfaces.contains_key(floor) {
                                // SAFETY: `target` holds the layer until the surface holds it.
                                let made = unsafe { gpu.live_surface(layer.as_ptr()) }?;
                                surfaces.insert(*floor, (layer.as_ptr() as usize, (0, 0), made));
                            }
                            let entry = surfaces.get_mut(floor).ok_or("no surface")?;
                            let size = *size;
                            if entry.1 != size {
                                gpu.configure(&entry.2, size.0, size.1);
                                entry.1 = size;
                            }
                            Some(&entry.2)
                        }
                        None => None,
                    };
                    let spun = counted.spinning.lock().is_ok_and(|of| *of == Some(*floor));
                    let picked = picks.entry((*floor, key.plan)).or_default();
                    let counted = spun.then_some(&*counted);
                    let made = make(gpu, key, plan, &mut last, detail, surface, *asked, counted, picked);
                    // A layer that gave no drawable (resized, lost) gets a new surface next time.
                    if made.is_err() && target.is_some() {
                        surfaces.remove(floor);
                    }
                    made.map(|(mut made, detail)| {
                        made.layer = target.as_ref().map_or(0, |(layer, _)| layer.as_ptr() as usize);
                        details.retain(|(of, _), _| of != floor);
                        details.insert((*floor, key.plan), detail);
                        made
                    })
                })
            }));
            picture.unwrap_or_else(|_| {
                // The next GPU makes its own surfaces.
                (*gpu, surfaces) = (None, HashMap::new());
                Err("the render panicked".into())
            })
        };
        let (jobs, made) = latest_each(
            |job: &PaintJob| job.0,
            move |job: &PaintJob| ottospace_mac::live_layer::committed(|| paint(job)),
            move || {
                ottospace_mac::wake::post();
                ring.ring();
            },
        );
        Self { bell, jobs, made, live, stats, gpu, backoff, lost, warming: Arc::default() }
    }

    /// Opens the GPU on a thread of its own, if not yet: a city on show asks before its first
    /// picture, so that picture waits for no device nor first draw.
    /// Never waits: the main thread takes no lock the picture's thread holds while it renders.
    pub fn warm(&self) {
        if !self.warming.swap(true, std::sync::atomic::Ordering::Relaxed) {
            let (gpu, backoff, lost) = (self.gpu.clone(), self.backoff.clone(), self.lost.clone());
            std::thread::spawn(move || {
                lock(&gpu).get_or_insert_with(|| open_gpu(&backoff, &lost));
            });
        }
    }

    /// Its GPU, for another thread's pictures (`factory_floor`).
    pub(crate) fn shared(&self) -> SharedGpu {
        SharedGpu { gpu: self.gpu.clone(), backoff: self.backoff.clone(), lost: self.lost.clone() }
    }

    /// The displays changed: a GPU that failed opens at the next picture.
    pub(crate) fn displays_changed(&self, now: Instant) {
        lock(&self.backoff).displays_changed(now);
    }

    /// Whether pictures that failed are asked for again: a failed GPU may open again, the device
    /// was lost, or a GPU opened since `seen` opens (a failure that came before it is stale).
    pub(crate) fn retry(&self, now: Instant, seen: &mut u64) -> bool {
        let backoff = lock(&self.backoff);
        let opened = std::mem::replace(seen, backoff.opens) != backoff.opens;
        backoff.due(now) || opened || self.lost.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// The painter's GPU, taken one picture at a time.
pub(crate) struct SharedGpu {
    gpu: Locked<Option<Result<Gpu, String>>>,
    backoff: Locked<Backoff>,
    lost: Arc<std::sync::atomic::AtomicBool>,
}

impl SharedGpu {
    /// `draw` with the GPU, opened if none is held. A panic in its code fails this picture, and it opens
    /// again next time.
    pub(crate) fn with<R>(&self, draw: impl FnOnce(&Gpu) -> Result<R, String>) -> Result<R, String> {
        let mut gpu = lock(&self.gpu);
        let (_, opened) = reopen(&mut gpu, &self.backoff, &self.lost);
        let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            opened.as_ref().map_err(Clone::clone).and_then(draw)
        }));
        drawn.unwrap_or_else(|_| {
            *gpu = None;
            Err("the render panicked".into())
        })
    }
}

/// Layouts kept, newest last, with their folders' colours, boxes and ladder: by `Key::laid`.
type Layouts = Vec<(
    Key,
    Layout,
    Vec<Option<(u32, u32)>>,
    Vec<Option<ottospace_core::review::Status>>,
    Arc<Boxes>,
    Arc<lod::Tree>,
)>;

/// Each place's levels of detail, by its plan: its own camera's, kept across a new lit file or
/// colour (the boxes' order is the plan's).
type Details = HashMap<(Floor, usize), lod::Detail>;

/// Layouts kept for camera moves: a place or two of one checkout, at their sizes.
const KEPT_LAYOUTS: usize = 4;

/// A wheel or trackpad step moves its city's camera this long: its pictures are small and
/// unnamed until the steps stop.
pub(crate) const WHEELING: Duration = Duration::from_millis(150);

/// The scene of `plan` and its picture, on the picture's thread.
#[allow(clippy::too_many_arguments)] // A picture's inputs, its target and what it reports to.
fn make(
    gpu: &Gpu,
    key: &Key,
    plan: &Arc<Atlas>,
    last: &mut Layouts,
    detail: Option<lod::Detail>,
    live: Option<&wgpu::Surface<'static>>,
    asked_at: Instant,
    stats: Option<&LiveStats>,
    picks: &mut Vec<usize>,
) -> Result<(Made, lod::Detail), String> {
    let started = Instant::now();
    let (w, h) = key.size;
    let laid = key.laid();
    let kept = last.iter().position(|(was, ..)| *was == laid).map(|at| last.remove(at));
    let (layout, tints, changed, boxes, tree) = match kept {
        Some((_, layout, tints, changed, boxes, tree)) => (layout, tints, changed, Some(boxes), Some(tree)),
        None => {
            let lit: Vec<(&str, u32)> = key.lit.iter().map(|(id, colour)| (id.as_str(), *colour)).collect();
            let layout = scene::layout_over(
                plan,
                &lit,
                w as f32 / h as f32,
                f32::from_bits(key.lower),
                key.room.map(f32::from_bits),
            );
            let layout = if key.close { layout.close() } else { layout };
            // Each building in its folder's colour (`city_colours`).
            let user = key.folders.iter().cloned().collect();
            let rule = FolderColours::new(&user).unwrap_or_else(|_| FolderColours::built_in());
            let tints = match &key.heat {
                Some(heat) => city_colours::heated(plan, &layout.blocks, &heat.0),
                None => city_colours::tints(plan, &layout.blocks, &rule),
            };
            let changed = match key.changes.is_empty() {
                true => Vec::new(),
                false => ottospace_core::review::block_changes(plan, &layout.blocks, &key.changes.files),
            };
            (layout, tints, changed, None, None)
        }
    };
    // A frame of its rise: its camera eased from the grid's it rises from (`Layout::rising`).
    let mut scene = match key.rise {
        1000 => layout.scene(&key.view()),
        rise => layout.rising(&key.view(), f32::from(rise) / 1000.),
    };
    // The changes layer (`review`): each changed building's kind, by block, once a layout.
    scene.changes = changed;
    // Its boxes' colours and delays, once a layout: a camera move only places them.
    let boxes = boxes.unwrap_or_else(|| {
        scene.tints = tints.clone();
        scene.caps = if key.kinds { city_kinds::caps(plan, &scene.blocks) } else { Vec::new() };
        Arc::new(Boxes::for_city(
            &scene,
            (key.glass, key.rest, key.heat.is_some()),
            plan,
            &key.changes,
            &layout.blocks,
            key.dots,
        ))
    });
    let tree = tree.unwrap_or_else(|| {
        let tree = lod::Tree::new(plan, &layout.blocks).with_files(plan, &layout.blocks, &key.changes.files);
        // Flag off: a closed folder glows for the change under it, as before dots.
        Arc::new(if key.dots || scene.changes.is_empty() { tree } else { tree.with_changes(&scene.changes) })
    });
    // Its levels of detail for this camera: boxes too small on screen stand for their contents.
    let (now, fade) = (crate::loop_ms(), if key.calm { 0 } else { lod::FADE_MS });
    let camera = scene.camera.ok_or("no camera")?;
    let (detail, waits) = tree.select(&camera, h as f32, now, detail.as_ref());
    (scene.shown, scene.glow) = tree.apply(&mut scene.blocks, &detail, now, fade);
    let settling = waits || tree.changing(&detail, now, fade);
    // The agents' places, by the box drawn for each (a closed one stands for its files): their
    // tint and glowing roofs, standing (none while the city rises).
    let block = |id: &str| {
        let place = plan.index(id)?;
        let mut i = scene.blocks.iter().position(|block| block.place == Some(place))?;
        while !scene.is_shown(i) {
            i = tree.parent(i)?;
        }
        Some(i)
    };
    let perched = key.perched.iter().filter(|_| key.rise == 1000);
    let perched: Vec<_> = perched.filter_map(|(id, colour)| Some((block(id)?, *colour))).collect();
    let worked = key.worked.iter().filter(|_| key.rise == 1000);
    let worked: Vec<_> = worked.filter_map(|(id, colour, rows)| Some((block(id)?, *colour, *rows))).collect();
    scene.perched = perched;
    scene.work_on(worked);
    let open = key.open.as_ref().filter(|_| key.rise == 1000).and_then(|(id, lines)| {
        let file = plan.index(id).filter(|place| !plan.places[*place].group)?;
        let block = scene.blocks.iter().position(|b| b.place == Some(file)).filter(|i| scene.is_shown(*i))?;
        Some(scene::Open { block, lines: lines.0.clone(), height: 100. * h as f32 / key.scale as f32 })
    });
    scene.open = open;
    let ranged = key.ranges.as_ref().zip(scene.fit);
    scene.ranges =
        ranged.map(|(of, fit)| (of.0.clone(), ottospace_core::ranges::Ring::of(&fit, w as f32 / h as f32, of.1)));
    scene.rows_room = ROWS_ROOM * key.scale as f32 / (100. * h as f32);
    // Leave room for the lower row, its cone and a shell call's drop even in a short split.
    let (share, least, most) = RISES;
    let points = 100. * h as f32 / key.scale as f32;
    scene.agent_room = (share * points).clamp(least, most) / points;
    last.push((laid, layout, tints, scene.changes.clone(), boxes.clone(), tree.clone()));
    if last.len() > KEPT_LAYOUTS {
        last.remove(0);
    }
    // Names drawn in the picture (`city_wall_names`): they turn with it, and a building in front
    // hides them. The top folders on their plinths; deeper folders and files on billboards, picked
    // at rest, the same ones moved while the camera moves, none while the city rises.
    let rising = key.rise < 1000;
    let name = |place: usize| {
        let place = plan.places.get(place)?;
        let label = if place.group { place.label.to_uppercase() } else { place.label.clone() };
        (!label.contains(char::is_control)).then_some(label)
    };
    let view = [w as f32, h as f32];
    let mut signs = Vec::new();
    if key.walls {
        let scale = key.scale as f32 / 100.;
        signs = city_walls::signs(&scene, |place| gpu.measure(&name(place)?), view, scale);
        if rising {
            picks.clear();
        } else {
            // A review's change with `change_dots`: no file named here, its pins name the changed ones.
            let pinned = key.dots && !key.changes.is_empty();
            let boards = city_walls::billboards(
                &scene,
                |place| {
                    gpu.measure(&name(place).filter(|_| !pinned || plan.places.get(place).is_some_and(|p| p.group))?)
                },
                view,
                scale,
                picks,
                key.moving,
                &signs,
            );
            // Picked again only at rest: a label moved off the picture mid-drag comes back with it.
            if !key.moving {
                *picks = boards.iter().map(|s| s.place).collect();
            }
            // No file's over its page of code: it is what to see there.
            let paged = |i: usize| {
                !matches!(scene.blocks[i].kind, Kind::Plate(_))
                    && (scene.opened(i) > 0. || scene.worked.iter().any(|(at, ..)| *at == i))
            };
            signs.extend(boards.into_iter().filter(|s| !paged(s.block)));
        }
    }
    let ink = |hex, a: f32| {
        let [r, g, b] = crate::boxes_gpu::rgb(hex);
        [r, g, b, a]
    };
    let rgba = |token, a| ink(crate::look::hex(token), a);
    let day = crate::look::theme().is_light();
    // By day a wall in the shade is a mid grey: its name as dark as reads there.
    let on_wall = |tier, a| match day {
        true => ink(
            ottospace_core::palette::readable(crate::look::hex(theme::TEXT), crate::city_gpu::shaded(tier), false),
            1.,
        ),
        false => rgba(theme::TEXT, a),
    };
    let labels: Vec<Label> = (signs.iter())
        .filter_map(|s| {
            let (origin, across, up, em) = (s.origin, s.across, s.up, s.em);
            // Brightest the top tier, then the second; labels as GPUI drew names, on a pill, on top,
            // dimmed where a box stands in front of what they name.
            // By day a grey name fades into its pale pill.
            let quiet = if day { theme::TEXT } else { theme::MUTED };
            let (colour, on_top) = match scene.blocks[s.block].kind {
                Kind::Plate(1) => (on_wall(1, 0.95), false),
                Kind::Plate(t) if t <= WALL_TIERS => (on_wall(t, 0.8), false),
                Kind::Plate(_) => (rgba(quiet, 1.), true),
                _ => (rgba(quiet, 0.9), true),
            };
            let dim = if on_top && city_walls::hidden(&scene, s) { DIMMED } else { 1. };
            // Rising, only plinths' names, which appear with their districts (delay 0).
            let dim = dim * scene::appeared(f32::from(key.rise) / 1000., 0.);
            // A folder none of whose files changed: its name as faint as its plinth.
            let folder = plan.places.get(s.place).filter(|place| place.group);
            let dim = dim * folder.map_or(1., |place| key.changes.kept(&place.id, key.rest));
            let colour = [colour[0], colour[1], colour[2], colour[3] * dim];
            let backing = on_top.then(|| rgba(theme::BACKGROUND, 0.78 * dim));
            Some(Label { text: name(s.place)?, origin, across, up, em, colour, on_top, backing })
        })
        .collect();
    let scene_us = started.elapsed().as_micros() as u64;
    let (rw, rh) = key.render_size();
    let rise = f32::from(key.rise) / 1000.;
    let picture = match live {
        Some(surface) => gpu.render_into(surface, &scene, &boxes, rise, key.synthwave, &labels)?,
        None => gpu.render_boxes(&scene, &boxes, rw, rh, rise, key.synthwave, &labels)?,
    };
    let Picture { width, height, bgra, gpu_us, copy_us, prep_us, boxes_us, alloc_us } = picture;
    // The place spinning: its presents, waits and renders.
    if let Some(stats) = stats {
        if live.is_some() {
            stats.presents.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if let Ok(mut shown) = stats.shown.lock() {
                shown.push(asked_at.elapsed().as_secs_f32() * 1e3);
            }
        }
        if let Ok(mut render) = stats.render.lock() {
            render.push(started.elapsed().as_secs_f32() * 1e3);
        }
    }
    let made_at = Instant::now();
    // A live layer's picture is on its layer already: a pixel stands in for the image.
    let (width, height, bgra) = if live.is_some() { (1, 1, vec![0; 4]) } else { (width, height, bgra) };
    let image = image::RgbaImage::from_raw(width, height, bgra).ok_or("a picture of the wrong size")?;
    let image = Arc::new(RenderImage::new([image::Frame::new(image)]));
    // Where a picture's time goes, for the bench (`scripts/bench`'s city motion): numbers only.
    let image_us = made_at.elapsed().as_micros() as u64;
    let drawn = scene.shown.iter().filter(|s| **s).count();
    let fields = serde_json::json!({ "boxes": drawn, "scene_us": scene_us, "prep_us": prep_us, "boxes_us": boxes_us, "alloc_us": alloc_us, "gpu_us": gpu_us, "copy_us": copy_us, "image_us": image_us, "rise": key.rise, "w": rw, "h": rh });
    crate::trace::record("city_picture", fields);
    // Each lit building's bounds, and the middle of its top (never hidden).
    let lit = (scene.blocks.iter().enumerate())
        .filter(|(i, b)| matches!(b.kind, Kind::Lit(_)) && scene.is_shown(*i))
        .map(|(_, b)| b)
        .filter_map(|b| {
            let [x, y, w, h] = camera.bounds(b)?;
            let (tx, ty) = camera.project(b.top())?;
            Some(([x, y, w, h], (tx, ty)))
        })
        .collect();
    // What may be named: the top two folder tiers on their front wall, deeper folders and files
    // over their top (folders in capitals). None while the city rises or its camera moves, nor
    // when the picture names them (`city_wall_names`).
    let unnamed = rising || key.moving || key.walls;
    let marks_at = Instant::now();
    let marks: Vec<Mark> = (scene.blocks.iter().enumerate())
        .filter(|(i, _)| !unnamed && scene.is_shown(*i))
        .filter_map(|(i, b)| {
            let place = b.place?;
            let tier = tier_of(b.kind)?;
            let top = camera.project(b.top())?;
            let label = &plan.places[place].label;
            let text = if tier == Tier::File { label.clone() } else { label.to_uppercase() };
            Some(Mark { place, tier, text, bounds: camera.bounds(b)?, top, face: scene.outline(i)? })
        })
        .collect();
    if !unnamed {
        crate::trace::record("city_marks", serde_json::json!({ "us": marks_at.elapsed().as_micros() as u64 }));
    }
    let groups = plan.places.iter().filter(|p| p.group).count();
    let render_us = started.elapsed().as_micros() as u64;
    let (places, plan, used) = (plan.places.len(), plan.clone(), Instant::now());
    let made = Made {
        tall: scene.beam_height(),
        key: key.clone(),
        image,
        lit,
        marks,
        signs,
        scene,
        plan,
        places,
        groups,
        render_us,
        gpu_us,
        used,
        made_at: used,
        painted: false,
        asked_at,
        live: live.is_some(),
        layer: 0,
        tree,
        settling,
    };
    Ok((made, detail))
}

impl Drawn {
    /// The picture `place` paints: the one it asks for once made, else the one it showed, if of
    /// the same folder. None with no GPU, or a place too small.
    fn picture(&self, place: &Place) -> Option<&Made> {
        self.picture_held(place, place.glide)
    }

    /// `picture`, a glide's hold aside: for its layout's fit alone.
    fn fitted(&self, place: &Place) -> Option<&Made> {
        self.picture_held(place, None)
    }

    fn picture_held(&self, place: &Place, glide: Option<Hold>) -> Option<&Made> {
        let dir = &place.asked.as_ref()?.dir;
        // The one asked for, else the newest made for it (a rise's or a drag's frame, while a
        // newer is on its way), else the one shown.
        let made = [&place.asked, &place.newest, &place.shown].into_iter().flatten();
        let held = |made: &&Made| glide.is_none_or(|hold| made.key.grid() || hold == Hold::At(made.key.view));
        // A live one kept from another size is not on the layer.
        let on_layer = |key: &&Key| !key.live || place.layer.is_none_or(|size| size == key.size);
        let mut made = made.filter(on_layer).filter_map(|key| self.pictures.get(key));
        let made = made.find(|made| made.key.dir == *dir && held(made));
        made.filter(|_| !place.small && self.failure(place).is_none())
    }

    /// The picture the rail's city glided with, and its opacity, over the next one until that is on show and
    /// has come through. Asked once that is asked for.
    fn ghost(&mut self, floor: Floor, window: &Window) -> Option<(Arc<gpui::RenderImage>, f32)> {
        let place = self.places.get(&floor).filter(|place| place.ghost.is_some())?;
        let (size, dir) = place.asked.as_ref().map(|key| (key.size, key.dir.clone()))?;
        let on = |made: &Made| made.key.size == size && (!made.live || self.live_shown.contains_key(&floor));
        let shown = self.picture(place).is_some_and(on);
        let place = self.places.get_mut(&floor)?;
        let (image, _, clock) = place.ghost.as_mut().filter(|(_, of, _)| *of == dir)?;
        if shown && clock.anim() != Anim::CityFade {
            clock.end();
            *clock = Clock::new(Anim::CityFade, None, FADE_IN);
            clock.begin(Instant::now());
        }
        let fades = clock.anim() == Anim::CityFade;
        match clock.frame(window) {
            Some(share) => Some((image.clone(), if fades { 1. - share } else { 1. })),
            // Its wait over, the next never made: gone, as if there had been none.
            None => {
                place.ghost = None;
                None
            }
        }
    }

    /// `picture`, but not the grid alone (its folder not read yet): no city's.
    fn city_picture(&self, place: &Place) -> Option<&Made> {
        self.picture(place).filter(|made| !made.key.grid())
    }

    /// The pictures a place asks for or shows, not the grid alone: not those kept for a place to
    /// come back.
    fn in_use(&self) -> usize {
        let used = |key: &Key| {
            self.places.values().any(|p| [&p.asked, &p.newest, &p.shown].iter().any(|k| k.as_ref() == Some(key)))
        };
        self.pictures.keys().filter(|key| !key.grid() && used(key)).count()
    }

    /// Why `place`'s picture could not be made, if it could not.
    fn failure(&self, place: &Place) -> Option<&String> {
        self.failed.get(&place.asked.as_ref()?.standing())
    }

    /// Whether `floor`'s picture is not yet of the view asked for.
    fn is_behind(&self, floor: Floor) -> bool {
        let place = self.places.get(&floor);
        let views = place.and_then(|place| Some((&place.asked.as_ref()?.view, &self.picture(place)?.key.view)));
        views.is_some_and(|(asked, made)| asked != made)
    }

    /// The box under `at` (window points) in `floor`'s picture, by its index; none over the
    /// hints, off the picture, or with no picture.
    fn under(&self, floor: Floor, at: Point<Pixels>, hints: Bounds<Pixels>) -> Option<usize> {
        let place = self.places.get(&floor)?;
        let (hints, bounds) = (hints.dilate(px(CLEAR)), place.bounds);
        if !place.hit(at) || (hints.size.width > px(0.) && hints.contains(&at)) {
            return None;
        }
        let made = self.picture(place)?;
        let [x, y] = shares(bounds, at);
        made.scene.hit(x, y)
    }

    /// For the state of a test run: `floor`'s counts, its picture's size, where it and the lit
    /// buildings are, in window points.
    fn snapshot(&self, floor: Floor, reads: usize) -> serde_json::Value {
        let place = self.places.get(&floor);
        let made = place.and_then(|place| self.city_picture(place));
        let (scale, failed) = (place.map(|place| place.scale), place.and_then(|place| self.failure(place)));
        let [x, y, w, h] = rect(place.map(|place| place.bounds).unwrap_or_default());
        let lit: Vec<[f32; 4]> = (made.iter().flat_map(|made| &made.lit))
            .map(|(r, _)| [x + r[0] * w, y + r[1] * h, r[2] * w, r[3] * h])
            .collect();
        let tops: Vec<[f32; 2]> =
            (made.iter().flat_map(|made| &made.lit)).map(|(_, (tx, ty))| [x + tx * w, y + ty * h]).collect();
        let beacon = place.and_then(|place| place.beacon);
        let hovered = beacon
            .map(|b| serde_json::json!({ "file": b.file, "lit": b.lit, "beam": b.beam, "outline": b.outline, "beacon": rect(b.label), "kind": b.kind.map(|k| k.name()) }));
        let lit_beams = place.map(|place| place.lit_beams.clone()).unwrap_or_default();
        let agents: Vec<serde_json::Value> = (place.iter().flat_map(|place| &place.icons))
            .map(|i| {
                let hovered = place.is_some_and(|place| place.hovered_agent.as_ref() == Some(&i.key));
                serde_json::json!({
                    "task": i.task, "rect": rect(i.rect), "cone": i.cone, "rests": i.rests, "fan": [i.fan.0, i.fan.1], "hovered": hovered,
                    "over": i.over, "elsewhere": i.elsewhere, "trail": i.trail, "pulsing": i.pulsing, "subagents": i.subagents, "needs": i.needs, "tool": i.tool, "rows": i.rows,
                    "station": i.station.map(|station| station.id()), "caption": i.caption.map(rect), "followed": i.followed,
                    "effect": i.effect.map(|effect| match effect { Around::Beam => "beam", Around::Antenna => "antenna" }),
                    "context": i.context.map(|(used, _)| f64::from((used * 100.).round()) / 100.),
                    "context_level": i.context.map(|(_, level)| level),
                    "mood": i.mood,
                    "subs": i.subs.iter().map(|sub| serde_json::json!({
                        "rect": rect(sub.rect), "cone": sub.cone, "station": sub.station.map(|st| st.id()), "tool": sub.tool, "rows": sub.rows,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let tier = |t: Tier| match t {
            Tier::Wall => "wall",
            Tier::Folder => "folder",
            Tier::File => "file",
        };
        let mut names: Vec<_> = (place.iter().flat_map(|place| &place.names))
            .map(
                |(_, t, r)| serde_json::json!({ "tier": tier(*t), "rect": rect(*r), "plinth": false, "hidden": false }),
            )
            .collect();
        // Those the picture drew, on plinths and buildings: hidden where a box stands in front.
        names.extend(made.iter().flat_map(|made| made.signs.iter().map(move |s| (made, s))).map(|(made, s)| {
            let [rx, ry, rw, rh] = s.rect;
            let at = [x + rx * w, y + ry * h, rw * w, rh * h];
            let of = tier_of(made.scene.blocks[s.block].kind).unwrap_or(Tier::File);
            let hidden = city_walls::hidden(&made.scene, s);
            serde_json::json!({ "tier": tier(of), "rect": at, "plinth": true, "hidden": hidden })
        }));
        serde_json::json!({
            "on": on(floor), "places": made.map(|made| made.places), "groups": made.map(|made| made.groups),
            "picture": made.map(|made| made.key.render_size()), "bounds": [x, y, w, h], "scale": scale,
            "lit": lit, "labels": names.len(), "names": names, "spots": made.map(|made| spots(made, [x, y, w, h])), "failed": failed, "reads": reads,
            "renders": self.renders, "paints": self.paints, "render_us": made.map(|made| made.render_us),
            "prs": place.iter().flat_map(|place| &place.pulls).map(pulls::PullIcon::said).collect::<Vec<_>>(),
            "heat": made.and_then(|made| made.key.heat.as_ref()).map(|heat| heat.0.files.len()),
            "own_pins": place.iter().flat_map(|place| &place.own_pins).map(pins::PinDot::said).collect::<Vec<_>>(),
            "hovered": hovered, "lit_tops": tops, "lit_beams": lit_beams, "pictures": self.in_use(),
            "first_ms": place.and_then(|place| place.first_ms),
            "glass": made.map(|made| made.key.glass),
            "agents": agents,
            "glimmer": place.map(|place| {
                let n = |play: Play| place.glimmer.effects.iter().filter(|e| e.play == play).count();
                serde_json::json!({ "flash": n(Play::Flash), "sweep": n(Play::Sweep), "found": n(Play::Found) })
            }),
            "lower": made.map(|made| f32::from_bits(made.key.lower)),
            "folder_colors": made.map(|made| made.key.folders.len()),
            "kinds": made.filter(|made| made.key.kinds).map(kinds),
            // The commits behind it: the front row's bars, those that touched the change; the one under the pointer.
            "ranges": made.and_then(|made| made.scene.ranges.as_ref()).map(|(ranges, ring)| serde_json::json!({
                "bars": ranges.lines.len(),
                "commits": ranges.lines.iter().map(|bar| bar.commits).sum::<u32>(),
                "related": ranges.lines.iter().map(|bar| bar.related).sum::<u32>(),
                "hovered": place.and_then(|place| place.bar),
                // Where to point for one of the front row: the newest in the picture with nothing before it.
                "bar": made.and_then(|made| {
                    let camera = made.scene.camera?;
                    let mut all = (0..ranges.lines.len()).rev().flat_map(|i| (0..ottospace_core::ranges::TURNS).map(move |turn| (turn, i)));
                    let (px, py) = all.find_map(|(turn, i)| {
                        let along = (i as f32 + 0.5) / ranges.lines.len() as f32;
                        let at = camera.project(ring.point(turn, along, ranges.lines[i].height / 2., ring.radius))?;
                        let inside = (0. ..1.).contains(&at.0) && (0. ..1.).contains(&at.1);
                        let stood = Some(ottospace_core::ranges::Stood { turn, at: ottospace_core::ranges::At::Lines(i) });
                        let seen = ring.bar(ranges, &camera, at.0, at.1) == stood;
                        (inside && seen && made.scene.hit(at.0, at.1).is_none()).then_some(at)
                    })?;
                    Some([x + px * w, y + py * h])
                }),
            })),
            "roof": place.zip(made).and_then(|(place, made)| roof::state(place, made)),
            "goto": place.filter(|place| place.goto_lit > 0).map(|place| {
                serde_json::json!({ "lit": place.goto_lit, "beams": place.goto_beams, "selected": place.goto_selected })
            }),
            "stop": place.and_then(|place| place.stop),
            "changes": made.filter(|made| !made.key.changes.is_empty()).map(|made| {
                let painted = place.map_or(&[][..], |place| &place.change_dots[..]);
                let pins = place.map_or((0, [0, 0]), |place| (place.pins, place.pin_marks));
                changes(made, [x, y, w, h], place.and_then(|place| place.cursor_beam), painted, pins)
            }),
        })
    }
}

/// The changes layer as drawn (`review`), never a path: the change's files by kind, the buildings
/// lit by kind, the dots of those too small to see (`lod::Tree::change_dots`), how many names on
/// beams, a point over each lit building's top (window
/// points, for a test's click) and the list's cursor's beam.
fn changes(
    made: &Made,
    [x, y, w, h]: [f32; 4],
    cursor: Option<[f32; 4]>,
    painted: &[(lod::Dot, [f32; 2])],
    (pins, [read, comments]): (usize, [usize; 2]),
) -> serde_json::Value {
    use ottospace_core::review::Status;
    let count = |of: &[Status], status: Status| of.iter().filter(|s| **s == status).count();
    let listed: Vec<Status> = made.key.changes.files.iter().map(|f| f.status).collect();
    let camera = made.scene.camera;
    let lit: Vec<(Status, [f32; 2])> = (made.scene.changes.iter().enumerate())
        .filter(|(i, _)| made.scene.is_shown(*i))
        .filter_map(|(i, status)| {
            let (tx, ty) = camera?.project(made.scene.blocks[i].top())?;
            Some(((*status)?, [x + tx * w, y + ty * h]))
        })
        .collect();
    let drawn: Vec<Status> = lit.iter().map(|(s, _)| *s).collect();
    let glows = (0..made.scene.blocks.len())
        .filter(|i| made.scene.is_shown(*i) && made.scene.glows(*i).is_some_and(ottospace_core::review::change_colour))
        .count();
    let dots: Vec<serde_json::Value> =
        (painted.iter()).map(|(d, at)| serde_json::json!({ "kind": d.status, "at": at, "files": d.files })).collect();
    let by = |of: &[Status]| serde_json::json!({ "added": count(of, Status::Added), "modified": count(of, Status::Modified), "renamed": count(of, Status::Renamed), "removed": count(of, Status::Removed) });
    serde_json::json!({
        "listed": by(&listed), "lit": by(&drawn), "glows": glows, "dots": dots, "pins": pins, "read": read, "comments": comments,
        "spots": lit.iter().map(|(s, at)| serde_json::json!({ "kind": s, "at": at })).collect::<Vec<_>>(),
        "cursor": cursor,
    })
}

/// How many buildings drawn each kind's cap (`city_kinds`), by its name: never a path.
fn kinds(made: &Made) -> serde_json::Value {
    let caps = city_kinds::caps(&made.plan, &made.scene.blocks);
    let shown = caps
        .iter()
        .enumerate()
        .filter(|(i, _)| made.scene.is_shown(*i) && made.scene.changes.get(*i).is_none_or(Option::is_none));
    let mut counts = serde_json::Map::new();
    for kind in city_kinds::ALL {
        counts.insert(kind.name().into(), shown.clone().filter(|(_, c)| **c == Some(kind)).count().into());
    }
    counts.into()
}

impl Workspace {
    /// The empty place drawn on `floor`: a pane's, or the tab on show's.
    pub(crate) fn at_of(&self, floor: Floor) -> At {
        match floor {
            Floor::Pane(id) => At::Pane(id),
            Floor::Main => At::Tab(self.model.tabs[self.model.active].id),
            Floor::Rail => At::Rail,
            Floor::Curtain => At::Curtain,
        }
    }

    /// Where an empty place is drawn.
    fn floor_of(&self, at: At) -> Floor {
        match at {
            At::Pane(id) => Floor::Pane(id),
            At::Tab(_) => Floor::Main,
            At::Rail => Floor::Rail,
            At::Curtain => Floor::Curtain,
        }
    }

    /// Asks for the folders of the empty places on show, on the titles' cadence; takes the
    /// pictures made; forgets the places gone and drops the pictures none shows. Redraws when
    /// a read or a picture came.
    pub(crate) fn read_city(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut roots = None;
        let exclude = Rules::live(self.model.city_layers.ground);
        let mut on_show: HashMap<String, Asked> = HashMap::new();
        let mut floors = HashSet::new();
        // The folders whose commits stand behind them: on show, and not only behind a tab's panes.
        let mut ranged = HashSet::new();
        for at in self.city_places() {
            let Some(city) = self.city_for(at) else { continue };
            let floor = self.floor_of(at);
            floors.insert(floor);
            // Read only for a place a frame laid out large enough for a city; a place not laid
            // out yet (a tab that became a pane) keeps its folder's read, not asked again.
            let drawn = self.city_drawn.borrow();
            let place = drawn.places.get(&floor).filter(|place| place.measured);
            let kept = place.is_none() && self.city.asked.contains_key(city.dir);
            if !(place.is_some_and(|place| !place.small) || kept) {
                continue;
            }
            drop(drawn);
            if self.city_ranged(at) {
                ranged.insert(city.dir.to_string());
            }
            let roots = roots.get_or_insert_with(|| self.model.checkout_roots()).clone();
            let exclude = exclude.clone();
            let lit = &mut on_show.entry(city.dir.to_string()).or_insert_with(|| (roots, exclude, Vec::new())).2;
            // A worktree's own file is not in this checkout: a call there never reads its files again.
            for one in city.lit.iter().filter(|one| one.from == city.dir) {
                let one = (one.label.to_string(), one.running);
                if !lit.contains(&one) {
                    lit.push(one);
                }
            }
        }
        // A checkout read with files to show: its GPU opens before its first picture is asked.
        if on_show.keys().any(|dir| self.city.held.contains_key(dir)) {
            self.city_painter.warm();
        }
        // The repository of a factory on show: its city stands in the factory's (`factory_floor`).
        for repo in self.model.factory_repos() {
            let roots = roots.get_or_insert_with(|| self.model.checkout_roots()).clone();
            on_show.entry(repo.to_string()).or_insert_with(|| (roots, exclude.clone(), Vec::new()));
        }
        // A checkout whose city a remote device follows is read too, on show or not, and again
        // when a file is lit anew there; no picture is made of it.
        for dir in self.model.remote_city_dirs() {
            let roots = roots.get_or_insert_with(|| self.model.checkout_roots()).clone();
            let lit = &mut on_show.entry(dir.to_string()).or_insert_with(|| (roots, exclude.clone(), Vec::new())).2;
            for (label, running) in self.model.remote_city_asked(dir) {
                let one = (label.to_string(), running);
                if !lit.contains(&one) {
                    lit.push(one);
                }
            }
        }
        self.city.ask(on_show);
        let read = self.city.take();
        self.refresh_roofs(&floors, &read, cx);
        let mut redraw = !read.is_empty();
        // The rail's own picture changed or went: its panel does not wait for the typing to pause.
        let mut rail = false;
        // The commits behind each city on show, once its files are: they never hold it up.
        ranged.retain(|dir| self.city.held.contains_key(dir));
        self.city.commits.ask(ranged, &read, roots.as_deref().unwrap_or_default());
        redraw |= self.city.commits.take();
        let hints = self.home.clone();
        let mut drawn = self.city_drawn.borrow_mut();
        let made: Vec<(PaintJob, Option<Result<Made, String>>)> = self.city_painter.made.try_iter().collect();
        let spins = self.model.curtain_spins(crate::dial::calm());
        for ((floor, key, ..), picture) in made {
            drawn.sent.remove(&key);
            // A step of the Curtain's turn is on its layer already: drawing it again here would ask for the
            // next at once, and draw the main window too.
            let step = spins && floor == Floor::Curtain && key.live && key.rise == 1000;
            redraw |= !(step && drawn.presented.get(&floor).is_some_and(|last| last.dir == key.dir));
            rail |= floor == Floor::Rail;
            // Skipped: a newer picture of that place was asked for.
            let Some(picture) = picture else { continue };
            if let (Ok(_), Some(place)) = (&picture, drawn.places.get_mut(&floor)) {
                // Not a frame of a rise turned off (too slow, or failed): its lattice waits instead.
                if key.rise == 1000 || !place.rise.as_ref().is_some_and(Clock::done) {
                    place.newest = Some(key.clone());
                }
            }
            drawn.renders += 1;
            if picture.as_ref().is_ok_and(|_| drawn.waits.as_ref().is_some_and(|(of, _)| *of == floor)) {
                drawn.spin_made += 1;
            }
            match picture {
                Ok(made) => {
                    // Presented on the place's layer of now: one replaced since (a workspace switched
                    // and back) holds none of it, and the picture is asked for again.
                    let layer = drawn.live_views.get(&floor).map(|(l, ..)| l.metal_layer().as_ptr() as usize);
                    if key.live && layer == Some(made.layer) {
                        drawn.presented.insert(floor, key.clone());
                        if let Some(place) = drawn.places.get_mut(&floor).filter(|_| floor == Floor::Rail) {
                            place.layer = Some(key.size);
                        }
                    }
                    if let Some(old) = drawn.pictures.insert(key, made) {
                        drawn.retired.push(old.image);
                    }
                    // Another scene: the box under each pointer, found again in it.
                    let found: Vec<(Floor, Option<usize>)> = (drawn.places.iter())
                        .map(|(floor, place)| {
                            (
                                *floor,
                                place.pointer.and_then(|at| drawn.under(*floor, at, hints.borrow().hints_at(*floor))),
                            )
                        })
                        .collect();
                    for (floor, hovered) in found {
                        if let Some(place) = drawn.places.get_mut(&floor) {
                            place.hovered = hovered;
                        }
                    }
                }
                // A frame of a rise failed: no rise, its standing picture is tried instead.
                Err(_) if key.rise < 1000 => {
                    if let Some(place) = drawn.places.get_mut(&floor) {
                        place.no_rise(floor, Why::Failed);
                    }
                }
                // No drawable from a live layer (covered, resized): asked again, not failed.
                Err(why) if key.live && why.starts_with(crate::boxes_gpu::NO_DRAWABLE) => {}
                // The standing picture failed: the place says why, and none of its frames is asked again.
                Err(why) => drop(drawn.failed.insert(key, why)),
            }
        }
        // Places gone are forgotten; a picture or failure no place asks for or shows is dropped.
        drawn.places.retain(|floor, _| floors.contains(floor));
        // So is its camera's ease, cut now: nothing steps it, and it would be said to end much later.
        let places = self.city_places();
        self.city_ease.borrow_mut().take_if(|on| !places.contains(&on.at));
        // A live layer of a place gone (its tab switched away, a pane over it) goes with it, and
        // the window is drawn again without its rectangle.
        let Drawn { live_views, presented, live_shown, unshown, leaving, .. } = &mut *drawn;
        let gone: Vec<Floor> = live_views.keys().filter(|floor| !floors.contains(floor)).copied().collect();
        redraw |= !gone.is_empty();
        rail |= gone.contains(&Floor::Rail);
        leaving
            .extend(gone.into_iter().filter_map(|floor| live_views.remove(&floor)).map(|(l, ..)| (l, Instant::now())));
        leaving.retain(|(_, since)| since.elapsed() < UNCOVER);
        unshown.retain(|floor, _| live_views.contains_key(floor));
        presented.retain(|floor, _| live_views.contains_key(floor));
        live_shown.retain(|floor, _| live_views.contains_key(floor));
        if let Ok(mut targets) = self.city_painter.live.lock() {
            targets.retain(|floor, _| live_views.contains_key(floor));
        }
        // A place whose standing picture is made needs no older one (two panes split to one size
        // share a picture made for the other: the first's full-size one is not kept). Not in a
        // rise: its frame shows until the next comes.
        let Drawn { places, pictures, .. } = &mut *drawn;
        let made = |k: &Key| k.rise == 1000 && pictures.contains_key(k);
        for place in places.values_mut() {
            place.forget_older(made);
        }
        let used: HashSet<Key> = (drawn.places.values())
            .flat_map(|place| [place.asked.clone(), place.newest.clone(), place.shown.clone()])
            .flatten()
            .collect();
        // A frame of a rise or of a level of detail changing is never kept; nor a picture of
        // another view of a city on show (its levels of detail may be stale by now).
        let passing = |key: &Key, made: &Made| {
            let other_view = |u: &Key| u.dir == key.dir && u.size == key.size && u.view != key.view;
            key.rise < 1000 || made.settling || used.iter().any(other_view)
        };
        let mut unused: Vec<(Instant, Key)> = (drawn.pictures.iter())
            .filter(|(key, made)| !used.contains(*key) && !passing(key, made))
            .map(|(key, made)| (made.used, key.clone()))
            .collect();
        // The newest few stay: a tab shown again paints its city at once, with no fade.
        unused.sort_by(|a, b| b.0.cmp(&a.0));
        let rises: Vec<Key> = (drawn.pictures.iter())
            .filter(|(key, made)| !used.contains(*key) && passing(key, made))
            .map(|(key, _)| key.clone())
            .collect();
        for key in unused.into_iter().skip(KEPT_PICTURES).map(|(_, key)| key).chain(rises) {
            if let Some(old) = drawn.pictures.remove(&key) {
                drawn.retired.push(old.image);
            }
        }
        drawn.failed.retain(|key, _| used.iter().any(|used| used.standing() == *key));
        // A GPU that failed to open is tried again once its wait is over, a lost one at once: its
        // places ask again.
        if self.city_painter.retry(Instant::now(), &mut drawn.opens_seen) && !drawn.failed.is_empty() {
            drawn.failed.clear();
            redraw = true;
        }
        let retired = std::mem::take(&mut drawn.retired);
        drop(drawn);
        for image in retired {
            // This window too: `None` misses the one being updated, and its texture stays for good.
            cx.drop_image(image, Some(&mut *window));
        }
        if redraw {
            cx.notify();
        }
        if rail {
            self.redraw_backdrop(cx);
        }
    }

    /// The backdrop of an empty place: the city of its folder once its picture is made, with
    /// districts named and the hints backed; `lattice` until then, or with no city, no GPU, or a
    /// pane too small for one (`empty::CITY_LEAST`). Asks for a picture when the plan, the lit
    /// files or the size changed; one of a folder, lit files and size already made, for another
    /// place, is painted at once.
    pub(crate) fn render_city(&self, floor: Floor, at: At, lattice: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let Some(mut city) = self.city_for(at) else { return lattice };
        let behind_tab = self.model.behind_tab();
        // The Curtain's too is a picture alone: no names, no pointer.
        let behind = at == At::Curtain || behind_tab.is_some_and(|tab| at == At::Tab(tab));
        // An empty pane over its tab's city paints as an image: GPUI's beams and icons of the city
        // behind would show over a live layer of its own.
        let over_behind = matches!(at, At::Pane(pane) if behind_tab.is_some() && self.model.tab_of(pane) == behind_tab);
        self.city_glide_start(floor, at);
        let view = self.eased_view(at, city.view);
        let view = if at == At::Curtain { view.orbited(self.curtain_yaw(), 0.) } else { view };
        let easing = self.city_easing(at);
        // Its camera moving: the user's drag of it that has moved, a reset easing back, or a
        // wheel or trackpad step under `WHEELING` ago (`city_wheel` draws again after it).
        let wheeled = self.city_wheeled.get().is_some_and(|(of, when)| of == at && when.elapsed() < WHEELING);
        let moving = easing || wheeled || self.model.camera_moving(at);
        // Not read yet (or too large): the place is still laid out, so its size is known.
        let plan = self.city.held.get(city.dir).cloned();
        // Not read yet: its grid alone (`EMPTY`), where its city will rise.
        let read = plan.is_some();
        let plan = plan.unwrap_or_else(|| EMPTY.clone());
        // A checkout's own name: a file in its root is labelled with it, an agent's by the one it works in.
        let folder_of = ottospace_core::repos::name_of;
        let mut lit: Vec<(String, u32)> = (city.lit.iter())
            .flat_map(|lit| {
                let colour = crate::look::on_dark::hex(theme::identity(lit.colour));
                let folder = folder_of(lit.from);
                let places = plan.labelled(lit.label, &folder);
                places.map(move |place| (place.id.clone(), colour)).collect::<Vec<_>>()
            })
            .collect();
        // Those a call is at now, not one just left.
        let running: Vec<String> = (city.lit.iter().filter(|lit| lit.running))
            .flat_map(|lit| {
                let folder = folder_of(lit.from);
                plan.labelled(lit.label, &folder).map(|place| place.id.clone()).collect::<Vec<_>>()
            })
            .collect();
        let trail = self.model.tour(at);
        let markers = trail.unwrap_or_default().to_vec();
        let stop = self.model.city_stop(at).map(|(n, file)| (n, file.to_string()));
        let changes = {
            let mut kept = self.city_changes.borrow_mut();
            let changes = Changes::of(city.changes, kept.get(city.dir));
            if changes.is_empty() {
                kept.remove(city.dir);
            } else {
                kept.insert(city.dir.to_string(), changes.clone());
            }
            changes
        };
        let pulls = {
            let mut kept = self.city_pulls.borrow_mut();
            let pulls = pulls::Pulls::of(&city.prs, kept.get(city.dir));
            match city.prs.is_empty() {
                true => kept.remove(city.dir),
                false => kept.insert(city.dir.to_string(), pulls.clone()),
            };
            pulls
        };
        // Not over the side rail's files, where the city is a map.
        let shows = at != At::Rail || self.city_ranges_fit(at);
        let layered = if shows { self.city_pins(city.dir) } else { Default::default() };
        let heat = self.model.city_heat(city.dir).filter(|_| shows).cloned().map(ByRead);
        let lines = if behind || !shows { None } else { self.city_pin_lines(at, city.dir, &layered, &plan, cx) };
        let cursor = city.cursor.map(String::from);
        let dots = self.on(ottospace_core::features::Feature::ChangeDots);
        let reviewed = if dots { self.model.city_reviewed(city.dir, city.changes) } else { Reviewed::new() };
        let goto: Vec<String> = city.goto.files.iter().map(|file| file.to_string()).collect();
        let goto_selected = city.goto.selected.map(String::from);
        let glow = self.city_glow(at);
        let glows = glow.is_some();
        let badges = self.badges.borrow();
        let glimpses = std::mem::take(&mut city.glimpses);
        let mut floating: Vec<Floating> = (city.agents.iter())
            .filter_map(|agent| {
                let tree = (agent.from != city.dir).then(|| self.model.checkout_label(agent.from)).flatten();
                let folder = folder_of(agent.from);
                let (rests, at) = stands(&plan, agent);
                // One whose work is over, none of its files in the city: nowhere to stand.
                if agent.over && at.is_none() {
                    return None;
                }
                let touched = agent.last.iter().filter_map(|label| placed(Some(&plan), &folder, Some(label), &[]));
                // None on the Curtain: lines across a large city hide where each is.
                let trail: Vec<String> = touched.filter(|_| floor != Floor::Curtain).collect();
                let (over, edited) = (agent.over, agent.edited);
                let (busy, subagents) = (agent.busy, agent.subagents);
                let (station, line, followed, context) =
                    (agent.station, agent.line.clone(), agent.followed, agent.context);
                let (mood, sent_at, needs) = (agent.mood, agent.sent_at, agent.needs);
                // Each sub-agent's file, placed as its agent's is; one counted but not known (a
                // terminal session's at no file) is a blank icon in the row.
                let known = (agent.subs.iter()).map(|sub| FloatSub {
                    key: sub.id.to_string(),
                    at: placed(Some(&plan), &folder, sub.at, &[]),
                    work: sub.work,
                    station: sub.station,
                    act: sub.act,
                });
                let unknown = (agent.subs.len()..subagents).map(|n| FloatSub {
                    key: format!("#{n}"),
                    at: None,
                    work: None,
                    station: None,
                    act: None,
                });
                let subs: Vec<FloatSub> = known.chain(unknown).take(SUBS).collect();
                Some(match agent.who {
                    Who::Task(task) => {
                        let subject = ottospace_core::talk::Subject::Task(task);
                        let mono = badges.iter().find(|(of, _)| *of == subject)?.1.clone();
                        let title = self.model.tasks.live(task)?.title.clone();
                        // Never on the Curtain, where anyone reads it.
                        let question = self.model.question_shown(task).filter(|_| needs && floor != Floor::Curtain);
                        let line = question.map(|text| crate::conversation::asked(text).replace('\n', " ")).or(line);
                        let (key, colour) = (format!("task:{task}"), theme::identity(agent.colour));
                        Floating {
                            task: Some(task),
                            key,
                            colour,
                            mono,
                            title,
                            at,
                            rests,
                            work: agent.work,
                            busy,
                            subagents,
                            station,
                            act: agent.act,
                            line,
                            followed,
                            context,
                            mood,
                            sent_at,
                            subs,
                            needs,
                            over,
                            trail,
                            edited,
                            glow: glow.filter(|(of, _)| *of == task).map(|(_, t)| t),
                            tree: tree.map(String::from),
                        }
                    }
                    // An agent CLI in a pane, by its process: its runner's glyph, no title of its own.
                    Who::Pane { pane, runner } => {
                        let spec = ottospace_core::runner::RunnerId::named(runner)?.spec();
                        let (key, colour) = (format!("pane:{pane}"), theme::task(Group::Running));
                        let (mono, title) = (spec.glyph.to_string(), spec.display.to_string());
                        Floating {
                            task: None,
                            key,
                            colour,
                            mono,
                            title,
                            at,
                            rests,
                            work: agent.work,
                            busy,
                            subagents,
                            station,
                            act: agent.act,
                            line,
                            followed,
                            context,
                            mood,
                            sent_at,
                            subs,
                            needs,
                            over,
                            trail,
                            edited,
                            glow: None,
                            tree: tree.map(String::from),
                        }
                    }
                    // A session no task has: its runner's glyph, in the colour of work going on.
                    Who::Session { runner, id, title } => {
                        let spec = ottospace_core::runner::RunnerId::named(runner)?.spec();
                        let title = title.unwrap_or(spec.display).to_string();
                        let (key, colour) = (format!("session:{runner}:{id}"), theme::task(Group::Running));
                        Floating {
                            task: None,
                            key,
                            colour,
                            mono: spec.glyph.to_string(),
                            title,
                            at,
                            rests,
                            work: agent.work,
                            busy,
                            subagents,
                            station,
                            act: agent.act,
                            line,
                            followed,
                            context,
                            mood,
                            sent_at,
                            subs,
                            needs,
                            over,
                            trail,
                            edited,
                            glow: None,
                            tree: tree.map(String::from),
                        }
                    }
                })
            })
            .collect();
        drop(badges);
        // Of those whose work is over, the newest tasks' alone.
        let mut past = floating.iter().filter(|a| a.over).count().saturating_sub(ottospace_core::model::city::MAX_OVER);
        floating.retain(|a| {
            let gone = a.over && past > 0;
            past -= usize::from(gone);
            !gone
        });
        // Each place once, one agent's colour (as `perches` draws it): one more there renders nothing.
        let mut perched: Vec<(String, u32)> = Vec::new();
        // One that needs the person first: its amber wins a shared roof.
        // One that rests lights no roof.
        // On the Curtain one that rests does, and each sub-agent: nothing else there says where it is.
        let curtain = floor == Floor::Curtain;
        let lights = |a: &&Floating| !a.needs && (!a.rests || curtain);
        let waiting = floating.iter().filter(|a| a.needs).chain(floating.iter().filter(lights));
        let waiting = waiting.filter_map(|a| Some((a.at.clone()?, a.light())));
        let subs = floating.iter().filter(|_| curtain).flat_map(|a| a.subs.iter().map(|sub| (sub, a.colour)));
        for (at, colour) in waiting.chain(subs.filter_map(|(sub, colour)| Some((sub.at.clone()?, colour)))) {
            if !perched.iter().any(|(p, _)| *p == at) {
                perched.push((at, crate::look::on_dark::hex(colour)));
            }
        }
        let own = floating.iter().filter_map(|a| Some((a.at.clone()?, a.colour, a.work?)));
        let subs = (floating.iter())
            .flat_map(|a| a.subs.iter().filter_map(|sub| Some((sub.at.clone()?, a.colour, sub.work?))));
        let worked =
            own.chain(subs).map(|(at, colour, work)| (at, crate::look::on_dark::hex(colour), scene::row_kinds(work)));
        let worked: Vec<(String, u32, [RowOf; scene::ROWS])> = worked.filter(|_| !curtain).collect();
        // On the Curtain each agent's whole building glows (one that needs the person: amber), not its rows.
        if curtain {
            // First: a place's first light is the one drawn.
            lit.splice(0..0, perched.iter().cloned());
        }
        // None behind panes, as no names are.
        let ranges = self.city.commits.of(city.dir, &changes).filter(|_| self.city_ranged(at));
        let ranges = ranges.map(|all| ranges::Ranged(all, floating.iter().all(|a| a.at.is_some())));
        let surface = floor.surface(&self.model);
        let (dir, drawn, jobs) = (city.dir.to_string(), self.city_drawn.clone(), self.city_painter.jobs.clone());
        // Drawn on a live layer of its own.
        let main = self.main_window;
        let targets = self.city_painter.live.clone();
        let (home, hints) = (self.home.clone(), self.home.clone());
        // The new-task box at the place's foot: the city fits above it, its grid runs under it.
        let foot = if self.has_foot(floor) { px(crate::home::FOOT_ROOM) } else { px(0.) };
        // Its picture made, or (the folder changed: a workspace switched) the one it will ask for
        // kept: no lattice for a frame before it.
        let shows = {
            let drawn = drawn.borrow();
            let place = drawn.places.get(&floor);
            let bits = bits(&view);
            let kept = |asked: &Key| {
                let (dir, plan, lit) = (dir.clone(), Arc::as_ptr(&plan) as usize, lit.clone());
                let (perched, worked) = (perched.clone(), worked.clone());
                let want = Key {
                    theme: crate::look::id(),
                    dir,
                    plan,
                    lit,
                    perched,
                    worked,
                    view: bits,
                    rise: 1000,
                    moving,
                    detail_at: 0,
                    ranges: ranges.clone(),
                    heat: heat.clone(),
                    ..asked.clone()
                };
                drawn.pictures.contains_key(&want)
            };
            place.and_then(|place| drawn.picture(place)).is_some_and(|made| made.key.dir == dir)
                || place.and_then(|place| place.asked.as_ref()).is_some_and(|asked| asked.dir != dir && kept(asked))
        };
        // Its grid comes from the GPU (`EMPTY`) and its city rises from it: no flat lattice before
        // it, which it would replace in a jump. The lattice only where no picture can be made: a
        // place too small, or no GPU.
        let lattice = {
            let mut drawn = drawn.borrow_mut();
            let failed = drawn.places.get(&floor).is_some_and(|place| drawn.failure(place).is_some());
            let place = drawn.places.get_mut(&floor);
            match place.map(|place| (place.small, place.fell_back || failed)) {
                Some((small, fell_back)) if small || fell_back => {
                    drawn.places.entry(floor).or_default().fell_back = fell_back;
                    lattice
                }
                _ => div().into_any_element(),
            }
        };
        // A city pane has no hints over it: its city in the middle, not low under them.
        let centred = at == At::Rail || self.model.dedicated_city(at);
        // The code view in the main window's own place (`code_flip`).
        let here = self.model.code_here();
        let rest = self.model.city_layers.rest;
        let picture = canvas(
            move |floor_bounds, window, cx| {
                if easing || glows {
                    window.request_animation_frame();
                }
                let hints = if behind { Bounds::default() } else { hints.borrow().hints_at(floor) };
                let (bounds, head) = (floor_bounds, head_room(floor_bounds, hints));
                let mut held = drawn.borrow_mut();
                let goal = held.places.get(&floor).and_then(|place| place.goal).unwrap_or(bounds.size);
                // Too small for a city: the place's whole floor.
                let room = (f32::from(goal.width), f32::from(goal.height));
                let small = empty::empty(surface, room, true, false).backdrop != Backdrop::City;
                let (w, h) = room;
                // Pixels, as the window draws them: the picture is never scaled.
                let scale = window.scale_factor();
                let size = |v: f32| (v * scale).round() as u32;
                // A level of detail still changing: a picture each frame until it settles.
                let settling =
                    held.places.get(&floor).and_then(|place| held.picture(place)).is_some_and(|m| m.settling);
                let detail_at = if settling { crate::loop_ms() / 16 + 1 } else { 0 };
                if settling {
                    window.request_animation_frame();
                }
                let place = held.places.entry(floor).or_default();
                // A city that became too small, or large enough: the frame after shows its lattice.
                if place.measured && place.small != small {
                    window.refresh();
                }
                (place.bounds, place.foot, place.small, place.measured, place.scale) =
                    (bounds, foot, small, true, scale);
                place.behind = behind;
                // Its live layer under GPUI's view, on its rectangle; the window transparent there.
                let id = window.window_handle().window_id();
                let in_main = window.window_handle() == main;
                // The rail's and the Curtain's have windows of their own (a test run draws them over the main
                // one's content).
                let live = in_main == (!floor.apart() || here) && !small && !over_behind;
                held.live_shown.remove(&floor);
                // Another folder (a workspace switched): a new layer over the old, which goes
                // `UNCOVER` later. Drawn into, the old one showed the new city through the last
                // frame's hole before that frame was replaced.
                // So has another window (the rail's closed and opened again).
                if live && held.live_views.get(&floor).is_some_and(|(_, of, on)| *of != dir || *on != id) {
                    let Drawn { live_views, leaving, presented, .. } = &mut *held;
                    leaving.extend(live_views.remove(&floor).map(|(old, ..)| (old, Instant::now())));
                    presented.remove(&floor);
                }
                if live && !held.live_views.contains_key(&floor) {
                    // SAFETY: this window's own view, alive while it draws.
                    let made = crate::ns_view(window)
                        .and_then(|view| unsafe { ottospace_mac::live_layer::LiveLayer::below(view) });
                    if let Some(layer) = made {
                        held.live_views.insert(floor, (layer, dir.clone(), id));
                    }
                }
                if live && held.transparent.insert(id) {
                    window.set_background_appearance(gpui::WindowBackgroundAppearance::Transparent);
                }
                let live = live && held.live_views.contains_key(&floor);
                // On its way to another size it is an image: only the page's own room is open to a layer.
                let gliding = held.places.get(&floor).is_some_and(|place| place.goal.is_some());
                // Its rectangle opens only while the picture shown is a live one of this folder and
                // the layer holds a present of it: never onto an empty layer, nor another folder's.
                let open = (held.places.get(&floor).and_then(|place| held.picture(place)))
                    .is_some_and(|made| made.live && made.key.dir == dir)
                    && held.presented.get(&floor).is_some_and(|key| key.dir == dir);
                let made_at = held.presented.get(&floor).map(|key| key.size);
                let Drawn { live_views, unshown, .. } = &mut *held;
                if let Some((layer, ..)) = live_views.get(&floor) {
                    // Made at another size, it covers its hole: never stretched.
                    let over = made_at.filter(|_| floor == Floor::Rail).map_or(bounds, |made| covering(bounds, made));
                    let r = rect(over).map(f64::from);
                    // Shown once it holds a present of its folder: the frame its hole opens. Hidden
                    // `UNCOVER` after its hole closed, never in the frame that closes it.
                    if live && shows && open {
                        layer.place(r, f64::from(scale));
                        unshown.remove(&floor);
                    } else if unshown.entry(floor).or_insert_with(Instant::now).elapsed() >= UNCOVER {
                        layer.hide()
                    } else {
                        window.request_animation_frame();
                    }
                    if let Some(mut targets) = targets.lock().ok().filter(|_| !gliding) {
                        targets.insert(floor, (layer.metal_layer(), (size(w), size(h))));
                    }
                    if live && shows && open {
                        held.live_shown.insert(floor, bounds);
                    }
                }
                let place = held.places.entry(floor).or_default();
                place.since.get_or_insert_with(Instant::now);
                let view = bits(&view);
                // `developer.city_frame`: where the fitted city's middle sits, a share of the room
                // between the head and the foot; `lower` is of the whole picture's.
                let frame = crate::config::live().developer.city_frame;
                let middle = frame.filter(|f| (0.3..=0.8).contains(f)).unwrap_or(match () {
                    // Over its repository's name.
                    _ if floor == Floor::Curtain => 0.45,
                    _ if centred => 0.5,
                    _ if foot > px(0.) => 0.5 + space::FOOT_LOWER,
                    _ => 0.5 + space::LOWER,
                });
                let share = |v: Pixels| f32::from(v) / h.max(1.);
                let (lower, room) = space::framed(middle, share(head), share(foot));
                // Not the roof of the folder it showed before, a file of that name there.
                let same = place.of.as_ref() == Some(&dir);
                let open = place.roof.as_ref().filter(|_| same).and_then(roof::Roof::lined);
                let mut key = Some(Key {
                    theme: crate::look::id(),
                    dir,
                    plan: Arc::as_ptr(&plan) as usize,
                    lit,
                    size: (size(w), size(h)),
                    rise: 1000,
                    view,
                    lower: lower.to_bits(),
                    room: room.map(f32::to_bits),
                    folders: crate::config::live().city_folder_colors.clone().unwrap_or_default().into_iter().collect(),
                    glass: !crate::config::live().developer.city_opaque,
                    rest,
                    // Lights in the dark: none by day.
                    synthwave: synthwave(),
                    moving,
                    detail_at,
                    calm: crate::dial::calm(),
                    live: live && !gliding,
                    // None behind panes.
                    walls: !behind,
                    scale: (scale * 100.).round() as u32,
                    close: floor == Floor::Curtain,
                    // Under heat a roof is its heat's (`Boxes::for_city`).
                    kinds: heat.is_none(),
                    dots,
                    changes: changes.clone(),
                    perched: perched.clone(),
                    worked: worked.clone(),
                    open,
                    ranges: ranges.clone(),
                    heat: heat.clone(),
                });
                key = key.filter(|key| !small && key.size.0 > 0 && key.size.1 > 0);
                // Another folder in the same place (the main window's tab switched): its own first
                // picture, timed, risen or faded, again.
                // Once, at the switch: also after a grid alone (no first picture yet).
                if let Some(key) = key.as_ref().filter(|key| place.of.as_ref() != Some(&key.dir)) {
                    (place.first_ms, place.fade, place.rise, place.waited) = (None, None, None, false);
                    (place.since, place.of) = (Some(Instant::now()), Some(key.dir.clone()));
                    // The roof open in the other folder's city: not this one's file of that name.
                    (place.roof, place.tiles) = (None, Vec::new());
                }
                // Its plan come after its lattice waited: its city rises, once (none under Reduce
                // Motion, nor after a frame of it was too slow).
                // The rail's opens on a click, most often read by then: it rises too.
                let first = (place.waited || floor.apart()) && place.first_ms.is_none() && place.rise.is_none();
                if read && key.is_some() && first && !crate::dial::calm() {
                    place.rise = Some(Clock::new(Anim::CityRise, pane_of(floor), RISE));
                }
                let ready = (held.places.get(&floor).and_then(|place| held.picture(place)))
                    .is_some_and(|made| made.key.rise < 1000);
                let place = held.places.entry(floor).or_default();
                if let (Some(rise), Some(key)) = (place.rise.as_mut(), key.as_mut()) {
                    let (standing, played) = (place.first_ms.is_some(), rise.playing());
                    key.rise = rise_next(rise, ready, standing, crate::dial::calm(), Instant::now());
                    held.rises += u64::from(!played && rise.playing());
                }
                let place = held.places.entry(floor).or_default();
                place.asked = key.clone();
                // Each picture asked for once: not made, not on its way, not failed. A camera
                // that moved on leaves the picture of where it was to be skipped (`latest_each`).
                // A city held for its glide asks for none at its end (a live layer would show it).
                let asks = |key: &Key| match place.glide {
                    Some(Hold::Hidden) => key.grid(),
                    Some(Hold::At(start)) => key.grid() || key.view == start,
                    Some(Hold::Fit) | None => true,
                };
                if let Some(key) = key.filter(asks) {
                    // A live picture made already but not the one this place's layer holds (made for
                    // another place, or before its layer was made again): presented again.
                    let stale = key.live && held.presented.get(&floor) != Some(&key);
                    let new =
                        (!held.pictures.contains_key(&key) || stale) && !held.failed.contains_key(&key.standing());
                    if new && held.sent.insert(key.clone()) && jobs.send((floor, key, plan, Instant::now())).is_err() {
                        held.sent.clear();
                    }
                }
                let ghost = held.ghost(floor, window);
                drop(held);
                let ghost = ghost.map(|(image, opacity)| {
                    let image = gpui::img(image).size_full().object_fit(gpui::ObjectFit::Cover);
                    let mut ghost =
                        div().size_full().overflow_hidden().opacity(opacity).child(image).into_any_element();
                    let room = bounds.size.map(gpui::AvailableSpace::Definite);
                    ghost.prepaint_as_root(bounds.origin, room, window, cx);
                    ghost
                });
                (drawn, ghost)
            },
            // The hints as this frame laid them out.
            move |_, (drawn, ghost): (Shared, Option<AnyElement>), window, cx| {
                let hints = if behind { Bounds::default() } else { home.borrow().hints_at(floor) };
                let cursor = cursor.as_deref();
                let goto = (&goto[..], goto_selected.as_deref());
                with_asked_camera(&drawn, floor, || {
                    paint(
                        &drawn,
                        floor,
                        hints,
                        &floating,
                        (&pulls, &layered),
                        &running,
                        &glimpses,
                        (cursor, &reviewed),
                        goto,
                        (&markers, stop.as_ref().map(|(n, file)| (*n, file.as_str()))),
                        ghost,
                        window,
                        cx,
                    )
                })
            },
        );
        // Behind panes it takes no mouse.
        if behind {
            let picture = div().absolute().size_full().child(picture.absolute().size_full());
            return if shows {
                picture.into_any_element()
            } else {
                div().size_full().child(lattice).child(picture).into_any_element()
            };
        }
        // A press on an agent's icon or a pull request's disc (`city_click`).
        let picture = div().absolute().size_full().child(picture.absolute().size_full()).on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| this.city_click(at, e, window, cx)),
        );
        let backdrop = if shows {
            picture.into_any_element()
        } else {
            div().size_full().child(lattice).child(picture).into_any_element()
        };
        // The user's pointer moves its camera: a middle drag pans, a left drag past a click
        // turns it, the wheel zooms. A moved one has a quiet way back at its corner. A double
        // click opens the file or folder under it.
        let id = place_id(at);
        let moved = self.model.city_view(at) != View::default();
        let own = self.model.dedicated_city(at);
        let small = self.city_drawn.borrow().places.get(&floor).is_none_or(|place| place.small);
        let tools =
            (own || moved || !small && self.city_ranges_fit(at)).then(|| self.city_tools(at, &id, own, moved, cx));
        let tour = if own { self.city_tour(at, &id, trail, cx) } else { None };
        div()
            .id(SharedString::from(format!("city-{floor:?}")))
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| this.city_press(floor, at, e, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| this.city_press(floor, at, e, window, cx)),
            )
            .on_scroll_wheel(
                cx.listener(move |this, e: &ScrollWheelEvent, window, cx| this.city_wheel(floor, at, e, window, cx)),
            )
            .child(backdrop)
            .children(tour)
            .children(tools)
            .children(lines)
            .children(self.roof_controls(floor, at, cx))
            .children(self.city_card_body(at, cx))
            .into_any_element()
    }

    /// The city panes waiting to glide in: each one's wait counts from its worktree made, its place
    /// on show or not (`render`, so after every change of the model).
    pub(crate) fn city_glide_waits(&self) {
        let making = |pane| {
            let tab = self.model.tab_of(pane).and_then(|tab| self.model.tabs.iter().find(|t| t.id == tab));
            tab.and_then(|tab| tab.space.task()).is_some_and(|task| self.model.worktree_making(task))
        };
        self.city_glide.borrow_mut().retain_mut(|(pane, since)| {
            if since.is_none() && !making(*pane) {
                *since = Some(std::time::Instant::now());
            }
            let late = since.is_some_and(|since| since.elapsed() >= GLIDE_WAIT);
            let why = match self.model.pane(*pane) {
                Some(p) if p.kind == ottospace_core::Kind::City => late.then_some(Why::Late),
                _ => Some(Why::Gone),
            };
            // Held at its start already, it plays all the same: not given up.
            let held = self.city_easing(At::Pane(*pane)) && why == Some(Why::Late);
            if let Some(why) = why.filter(|_| !held) {
                crate::motion::gave_up(Anim::CityGlide, Some(*pane), why);
            }
            why.is_none()
        });
    }

    /// A new task's city pane: its camera eases in from where the city stood across the workspace,
    /// nearer and over the conversation, to its own. Its own folder's city is held at that start
    /// (none at its end shows, to jump back from) until its first picture paints, then eased.
    /// Given up `GLIDE_WAIT` after its worktree is made (`city_glide_waits`): the city shows as it would.
    fn city_glide_start(&self, floor: Floor, at: At) {
        let hold = |glide| {
            if let Some(place) = self.city_drawn.borrow_mut().places.get_mut(&floor) {
                place.glide = glide;
            }
        };
        let At::Pane(pane) = at else { return };
        if !self.city_glide.borrow().iter().any(|(p, _)| *p == pane) {
            return hold(None);
        }
        // Its own city: not the checkout's while its new worktree is made (none shows meanwhile).
        let task = self.model.tab_of(pane).and_then(|tab| self.model.tabs.iter().find(|t| t.id == tab));
        let task = task.and_then(|tab| tab.space.task());
        let own = task.and_then(|task| self.model.tasks.get(task)?.dir().cloned());
        let shows = self.city_for(at).map(|city| city.dir.to_string());
        let making = task.is_some_and(|task| self.model.worktree_making(task))
            || own.is_some_and(|own| shows.as_ref().is_none_or(|shows| !std::path::Path::new(&own).starts_with(shows)));
        if making {
            return hold(Some(Hold::Hidden));
        }
        let Some(from) = self.city_glide_from(floor, at, pane) else { return hold(Some(Hold::Fit)) };
        hold(Some(Hold::At(bits(&from))));
        // Its clock not started (`eased_view` at `from` exactly: one picture, not one a frame).
        let soon = std::time::Instant::now() + GLIDE_HOLD;
        self.city_ease_on(Anim::CityGlide, at, from, soon, GLIDE_IN);
        let painted = (self.city_drawn.borrow().places.get(&floor))
            .is_some_and(|place| place.first_ms.is_some() && place.of.is_some() && place.of == shows);
        if painted {
            self.city_glide.borrow_mut().retain(|(p, _)| *p != pane);
            self.city_glides.set(self.city_glides.get() + 1);
            hold(None);
        }
    }

    /// Where a city pane's glide starts: the city as it would stand across its whole workspace.
    fn city_glide_from(&self, floor: Floor, at: At, pane: ottospace_core::PaneId) -> Option<View> {
        let to = self.model.city_view(at);
        // Its camera at rest, not where the glide holds it: from there the start changed each
        // frame, and a picture made for one was never the next's.
        let (camera, b, _) = self.city_camera_of(floor, &to)?;
        let tab = self.model.tab_of(pane);
        let cells = (self.model.panes.iter())
            .filter(|p| self.model.tab_of(p.id) == tab)
            .filter_map(|p| self.cells.get(&p.id).map(|cell| cell.get()))
            .filter(|cell| cell.size.width > px(1.));
        let all = cells.reduce(|a, b| a.union(&b))?;
        // As near as the whole workspace was wider: the city filled it.
        let near = (f32::from(b.size.width) / f32::from(all.size.width)).clamp(0.3, 1.);
        let here = ground(&camera, b, b.center())?;
        let there = ground(&camera, b, all.center())?;
        // Its middle drawn where the workspace's was: the ground moved by what lies between, nearer.
        let pan = [to.pan[0] + (here[0] - there[0]) * near, to.pan[1] + (here[1] - there[1]) * near];
        Some(View { zoom: to.zoom * near, pan, ..to }.clamped())
    }

    /// The view a place's picture is made from: the model's, or on the way back to it after a
    /// reset or a glide in (eased, frames asked and counted; none under Reduce Motion).
    fn eased_view(&self, at: At, to: View) -> View {
        let mut ease = self.city_ease.borrow_mut();
        let Some(on) = ease.as_mut().filter(|on| on.at == at) else { return to };
        let Some(t) = on.clock.step(Instant::now(), crate::dial::calm()) else {
            *ease = None;
            return to;
        };
        self.city_frames.set(self.city_frames.get() + 1);
        on.from.towards(to, t)
    }

    /// Whether `at`'s camera is on its way to the model's.
    pub(crate) fn city_easing(&self, at: At) -> bool {
        self.city_ease.borrow().as_ref().is_some_and(|on| on.at == at)
    }

    /// `at`'s camera eases to the model's from `from`, now.
    fn city_ease_from(&self, at: At, from: View) {
        self.city_ease_on(Anim::CityCamera, at, from, Instant::now(), EASE);
    }

    /// `at`'s camera eases from `from`, starting at `since`: the same ease begun again, else a new
    /// one in place of any other (one at a time).
    fn city_ease_on(&self, anim: Anim, at: At, from: View, since: Instant, over: Duration) {
        let mut ease = self.city_ease.borrow_mut();
        if ease.as_ref().is_none_or(|on| on.at != at || on.clock.anim() != anim) {
            *ease = Some(Ease { at, from, clock: Clock::new(anim, pane_of(self.floor_of(at)), over) });
        }
        if let Some(on) = ease.as_mut() {
            on.from = from;
            on.clock.begin(since);
        }
    }

    /// The camera a place's picture shows, where it is, and its fit: for the ground under the pointer.
    fn city_camera(&self, floor: Floor, at: At) -> Option<(Camera, Bounds<Pixels>, space::Fit)> {
        self.city_camera_of(floor, &self.eased_view(at, self.model.city_view(at)))
    }

    /// `city_camera`, seen from `view`.
    fn city_camera_of(&self, floor: Floor, view: &View) -> Option<(Camera, Bounds<Pixels>, space::Fit)> {
        let drawn = self.city_drawn.borrow();
        let place = drawn.places.get(&floor)?;
        let fit = drawn.fitted(place)?.scene.fit?;
        let b = place.bounds;
        let aspect = f32::from(b.size.width) / f32::from(b.size.height);
        Some((fit.camera(view, aspect), b, fit))
    }

    /// The point of the plan under `p` (window points), as the camera now sees it.
    fn city_ground(&self, floor: Floor, at: At, p: Point<Pixels>) -> Option<[f32; 2]> {
        let (camera, b, _) = self.city_camera(floor, at)?;
        ground(&camera, b, p)
    }

    pub(crate) fn city_visit(
        &mut self,
        pane: ottospace_core::PaneId,
        caller: ottospace_core::tasks::Caller,
        path: &str,
        trail: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        let at = At::Pane(pane);
        if !self.model.may_guide(at, caller) {
            return Err("a visible city pane is required");
        }
        let drawn = self.city_drawn.borrow();
        let made = drawn
            .places
            .get(&Floor::Pane(pane))
            .and_then(|p| drawn.city_picture(p))
            .filter(|m| m.key.rise == 1000 && Some(m.key.dir.as_str()) == self.model.empty_folder(at))
            .ok_or("city is loading")?;
        if path.len() > TOUR_PATH || trail.len() > TOUR_TRAIL || trail.lines().count() > TOUR_STOPS {
            return Err("use a path up to 1024 bytes and at most 8 frames within 4096 bytes");
        }
        let was = self.model.city_view(at);
        let view = made.scene.folder_view(&made.plan, path, was).ok_or("unknown city path")?;
        let paths: Vec<&str> = if trail.is_empty() { vec![path] } else { trail.lines().collect() };
        let wanted: HashSet<&str> = paths.iter().copied().collect();
        let mut indices = HashMap::new();
        for (i, block) in made.scene.blocks.iter().enumerate() {
            let Some(place) = block.place.and_then(|at| made.plan.places.get(at)) else { continue };
            if !place.group && wanted.contains(place.id.as_str()) {
                indices.insert(place.id.as_str(), i);
            }
        }
        let mut frames = Vec::new();
        for file in paths {
            if file.chars().any(char::is_control) {
                return Err("invalid trail file");
            }
            if let Some(&i) = indices.get(file) {
                frames.push((file.to_string(), i));
            } else if !trail.is_empty() {
                return Err("unknown trail file");
            }
        }
        drop(drawn);
        let from = self.eased_view(at, was);
        // Not the agents' to guide yet: an offer on the city, which plays this once the user says Show.
        if !self.model.can_visit(at, caller) {
            let step = CameraStep::Ask { caller, path: path.into(), trail: trail.into() };
            self.dispatch(Action::CityCamera { at, step }, Origin::Socket, window, cx);
            cx.notify();
            // Asked after: the dispatch tells the model the time, by which a "not now" ends.
            return Err(match self.model.tour_asked(at) {
                Some(asked) if (asked.caller, &*asked.path, &*asked.trail) == (caller, path, trail) => {
                    "offered on the city: it plays when the user chooses Show. Do not ask again until they have"
                }
                Some(_) => "another offer waits on this city for the user's answer",
                None => "the user said not now: stop",
            });
        }
        let action = Action::CityCamera { at, step: CameraStep::Visit { caller, view, trail: frames } };
        if let Some(reason) = self.model.refusal(&action, Origin::Socket) {
            return Err(reason);
        }
        self.dispatch(action, Origin::Socket, window, cx);
        if self.model.city_view(at) != was {
            self.city_ease_from(at, from);
            cx.notify();
        }
        Ok(())
    }

    pub(crate) fn follow_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let Some((at @ At::Pane(id), terminal, last)) = self.model.city_terminal() else { return };
        let Some(cwd) = self.terminals.get(&terminal).and_then(|t| t.shell_cwd()) else { return };
        let Some(root) = self.model.empty_folder(at) else { return };
        let Some(folder) = Path::new(&cwd).strip_prefix(root).ok().and_then(Path::to_str) else { return };
        let drawn = self.city_drawn.borrow();
        let Some(made) = drawn.places.get(&Floor::Pane(id)).and_then(|place| drawn.city_picture(place)) else { return };
        if made.key.dir != root || made.key.rise != 1000 {
            return;
        }
        // Only resolve the folder again when the terminal, directory, plan or pane size changed.
        let mut hash = DefaultHasher::new();
        (terminal, &cwd, made.key.plan, made.key.size).hash(&mut hash);
        let stamp = hash.finish();
        if last == Some(stamp) {
            return;
        }
        let was = self.model.city_view(at);
        // A folder the plan has not (ignored, or empty) frames the nearest one above that it has.
        let above = Path::new(folder).ancestors().filter_map(Path::to_str);
        let view = above.into_iter().find_map(|folder| made.scene.folder_view(&made.plan, folder, was));
        drop(drawn);
        let from = self.eased_view(at, was);
        self.dispatch(Action::CityCamera { at, step: CameraStep::Tracked { stamp, view } }, Origin::System, window, cx);
        if self.model.city_view(at) != was {
            self.city_ease_from(at, from);
            cx.notify();
        }
    }

    /// The city goes to the stop of a review's tour the user went to, once its picture is there: its building in
    /// the middle, the city round it still seen. A file with none: the camera stays.
    pub(crate) fn city_stop_go(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some((at, file)) = self.model.city_stop_due() else { return };
        let was = self.model.city_view(at);
        let view = {
            let drawn = self.city_drawn.borrow();
            let made = drawn.places.get(&self.floor_of(at)).and_then(|place| drawn.city_picture(place));
            let Some(made) =
                made.filter(|made| made.key.rise == 1000 && Some(made.key.dir.as_str()) == self.model.empty_folder(at))
            else {
                return;
            };
            building_of(made, file).and_then(|i| made.scene.beside_view(i, was, [0.5, 0.6]))
        };
        let from = self.eased_view(at, was);
        self.dispatch(Action::CityCamera { at, step: CameraStep::Stop { view } }, Origin::System, window, cx);
        if self.model.city_view(at) != was {
            self.city_ease_from(at, from);
        }
        cx.notify();
    }

    /// A review's tour gave the camera back: from where it is drawn now, on its way to `from` or there.
    pub(crate) fn city_back(&self, at: At, from: View) {
        self.city_ease_from(at, self.eased_view(at, from));
    }

    fn city_step(&mut self, at: At, step: CameraStep, window: &Window, cx: &mut Context<Self>) {
        // Not at a press (`Grab`): one that moves nothing leaves the ease, and a follow, as they are.
        if matches!(step, CameraStep::Pan { .. } | CameraStep::Zoom { .. } | CameraStep::Orbit { .. })
            && self.city_easing(at)
        {
            let view = self.eased_view(at, self.model.city_view(at));
            *self.city_ease.borrow_mut() = None;
            self.dispatch(Action::CityCamera { at, step: CameraStep::Frame(view) }, self.input, window, cx);
        }
        if matches!(step, CameraStep::Reset | CameraStep::Follow | CameraStep::Tour)
            && let Some(place) = self.city_drawn.borrow_mut().places.get_mut(&self.floor_of(at))
        {
            place.roof = None;
        }
        self.dispatch(Action::CityCamera { at, step }, self.input, window, cx);
    }

    /// Whether `at` is over `floor`'s hints (and the room kept around them).
    fn over_hints(&self, floor: Floor, at: Point<Pixels>) -> bool {
        let hints = self.home.borrow().hints_at(floor).dilate(px(CLEAR));
        hints.size.width > px(0.) && hints.contains(&at)
    }

    /// A press on a city: over the hints, theirs. A middle press grabs it to pan; a left press is
    /// a click (the pane takes focus) until it moves past `CLICK_SLOP`; a second one, a
    /// double-click, opens the file or folder under it (`Action::CityOpen`).
    fn city_press(&mut self, floor: Floor, at: At, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.input != Origin::User || self.over_hints(floor, e.position) || self.city_spin.is_some() {
            return;
        }
        // Over its lattice (no picture: no GPU, too small, not read yet) there is no camera.
        let on = self.city_camera(floor, at).is_some();
        let hit = self.city_drawn.borrow().places.get(&floor).is_some_and(|place| place.hit(e.position));
        if !on || !hit {
            return;
        }
        if e.button == MouseButton::Left && e.modifiers.alt {
            self.inspect_roof(floor, e.position, window, roof::Look::Chosen, cx);
            cx.stop_propagation();
            return;
        }
        // A double-click opens what is under it: a building's file, a district's folder. On the
        // ground, a press as any other.
        let target = (e.button == MouseButton::Left && e.click_count == 2).then(|| self.city_target(floor, e.position));
        // A changed building's first click opened its diff (`city_release`): the second, nothing more.
        // So did an edit's on a roof.
        let (scope, edit) = match target.as_ref().and_then(|_| self.city_tile(floor, e.position)) {
            Some(roof::Spot::Section(lines)) => (Some(lines), false),
            spot => (None, spot.is_some()),
        };
        let target = target
            .flatten()
            .filter(|(id, folder)| *folder || scope.is_some() || !(edit || self.model.city_changed(at, id)));
        if let Some((id, folder)) = target {
            cx.stop_propagation();
            let lines = scope;
            self.dispatch(Action::CityOpen { at, id, folder, lines }, self.input, window, cx);
            return;
        }
        let moving = e.button == MouseButton::Middle;
        self.city_drag = Some(CityDrag { floor, at, button: e.button, from: e.position, last: e.position, moving });
        if moving {
            self.city_step(at, CameraStep::Grab, window, cx);
        }
    }

    /// The place under `at` in `floor`'s city, as drawn: its id and whether it is a folder. None
    /// over the hints, the ground or no picture.
    fn city_target(&self, floor: Floor, at: Point<Pixels>) -> Option<(String, bool)> {
        let drawn = self.city_drawn.borrow();
        // A dot's file, as its hover names it: never the box under it. A removed file's, none.
        if let Some(place) = drawn.places.get(&floor)
            && let Some(d) = dot_under(&place.change_dots, at)
            && let Some(made) = drawn.picture(place)
        {
            let file = place.change_dots[d].0.members.iter().find_map(|m| match m {
                lod::Member::File(i) => Some(*i),
                lod::Member::Removed(_) => None,
            })?;
            let place = made.plan.places.get(made.scene.blocks.get(file)?.place?)?;
            return Some((place.id.clone(), place.group));
        }
        let block = drawn.under(floor, at, self.home.borrow().hints_at(floor))?;
        let made = drawn.picture(drawn.places.get(&floor)?)?;
        let place = made.plan.places.get(made.scene.blocks.get(block)?.place?)?;
        Some((place.id.clone(), place.group))
    }

    /// The pointer moved with a city's drag held: a left drag turns the camera (past a click),
    /// a middle one moves the ground under the pointer with it.
    pub(crate) fn city_drag_move(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut drag) = self.city_drag else { return };
        if e.pressed_button != Some(drag.button) {
            return self.city_release(window, cx);
        }
        let (dx, dy) = (f32::from(e.position.x - drag.last.x), f32::from(e.position.y - drag.last.y));
        let far = (e.position - drag.from).magnitude() as f32;
        if !drag.moving && far > CLICK_SLOP {
            drag.moving = true;
            self.city_step(drag.at, CameraStep::Grab, window, cx);
        }
        if drag.moving {
            let step = match drag.button {
                MouseButton::Middle => {
                    let Some(step) = self.city_pan(drag.floor, drag.at, drag.last, e.position - drag.last) else {
                        drag.last = e.position;
                        self.city_drag = Some(drag);
                        return;
                    };
                    step
                }
                _ => CameraStep::Orbit { yaw: -dx * ORBIT_PER_POINT, pitch: dy * ORBIT_PER_POINT },
            };
            self.city_step(drag.at, step, window, cx);
        }
        drag.last = e.position;
        self.city_drag = Some(drag);
    }

    /// The button went up: the drag ends where it is. A left click that never moved on a
    /// building asks for its diff (`review`: the core opens it if the file is in the change).
    pub(crate) fn city_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.floor_release(window, cx);
        match self.city_drag.take() {
            Some(drag) if drag.moving => self.city_step(drag.at, CameraStep::Let, window, cx),
            Some(drag) if drag.button == MouseButton::Left => {
                if let Some((id, false)) = self.city_target(drag.floor, drag.from) {
                    let hunk = match self.city_tile(drag.floor, drag.from) {
                        Some(roof::Spot::Section(lines)) => {
                            if let Some(roof) =
                                self.city_drawn.borrow_mut().places.get_mut(&drag.floor).and_then(|p| p.roof.as_mut())
                            {
                                roof.selected = Some(lines);
                                cx.notify();
                            }
                            return;
                        }
                        // Not committed: no diff has it but the code view's, so its file, there.
                        Some(roof::Spot::Edit(lines, None))
                            if drag.at != At::Rail || !self.model.city_changed(At::Rail, &id) =>
                        {
                            let open = Action::CityOpen { at: drag.at, id, folder: false, lines: Some(lines) };
                            self.dispatch(open, self.input, window, cx);
                            return;
                        }
                        Some(roof::Spot::Edit(_, hunk)) => hunk,
                        None => None,
                    };
                    self.dispatch(Action::CityDiff { at: drag.at, id, hunk }, self.input, window, cx);
                }
            }
            _ => {}
        }
    }

    /// Esc during a drag of a city: the camera back where the drag began. The user's key only.
    pub(crate) fn city_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.city_drag.filter(|drag| drag.moving && self.input == Origin::User) else { return false };
        self.city_drag = None;
        self.city_step(drag.at, CameraStep::Cancel, window, cx);
        true
    }

    /// The wheel over a city: a mouse wheel's lines zoom (`View::zoomed`); a
    /// trackpad's scroll pans (the city follows the fingers), with ⌥ turns, with ⌘ zooms (GPUI
    /// 0.2.2 delivers no pinch or rotate gesture).
    fn city_wheel(&mut self, floor: Floor, at: At, e: &ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Over the hints, theirs, as a press.
        if self.input != Origin::User || self.over_hints(floor, e.position) {
            return;
        }
        let about = |this: &Self| this.city_about(floor, at, e.position);
        let step = match e.delta {
            ScrollDelta::Lines(d) => {
                about(self).map(|about| CameraStep::Zoom { factor: ZOOM_PER_LINE.powf(-d.y), about })
            }
            ScrollDelta::Pixels(d) => {
                let (dx, dy) = (f32::from(d.x), f32::from(d.y));
                if e.modifiers.alt {
                    Some(CameraStep::Orbit { yaw: -dx * ORBIT_PER_POINT, pitch: dy * ORBIT_PER_POINT })
                } else if e.modifiers.platform {
                    about(self).map(|about| CameraStep::Zoom { factor: ZOOM_PER_POINT.powf(-dy), about })
                } else {
                    self.city_pan(floor, at, e.position, d)
                }
            }
        };
        if let Some(step) = step {
            self.city_stepped(at, e.position, step, window, cx);
            cx.stop_propagation();
        }
    }

    /// A pan by `by` (points) from `from`: across, the ground under the pointer follows it; up and
    /// down, the picture slides as far (`View::lift`), the perspective kept.
    fn city_pan(&self, floor: Floor, at: At, from: Point<Pixels>, by: Point<Pixels>) -> Option<CameraStep> {
        let (_, bounds, fit) = self.city_camera(floor, at)?;
        let up = -f32::from(by.y) / f32::from(bounds.size.height);
        let across = point(by.x, px(0.));
        let a = self.city_ground(floor, at, from);
        let b = self.city_ground(floor, at, from + across);
        let [dx, dz] = a.zip(b).map_or([0., 0.], |(a, b)| [a[0] - b[0], a[1] - b[1]]);
        Some(CameraStep::Pan { dx, dz, up, lower: fit.lower })
    }

    /// The point a zoom in keeps where it is: of the building or ground under `position`, in plan units
    /// from the city's middle; above the horizon (a low pitch), the point looked at, kept.
    fn city_about(&self, floor: Floor, at: At, position: Point<Pixels>) -> Option<[f32; 3]> {
        let (camera, b, fit) = self.city_camera(floor, at)?;
        let drawn = self.city_drawn.borrow();
        let [x, y] = shares(b, position);
        let struck = drawn.fitted(drawn.places.get(&floor)?)?.scene.struck(&camera, x, y).map(|(_, p)| p);
        let ground = || camera.ground(x, y).map(|[x, z]| [x, camera.target[1], z]);
        let p = struck.or_else(ground).unwrap_or(camera.target);
        Some([p[0] - fit.target[0], p[1], p[2] - fit.target[2]])
    }

    /// A step of the wheel or a pinch: moving until the steps stop, then drawn once more, full size
    /// and named.
    fn city_stepped(
        &mut self,
        at: At,
        position: Point<Pixels>,
        step: CameraStep,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let when = Instant::now();
        let closer = matches!(step,CameraStep::Zoom {factor,..} if factor<1.);
        self.city_wheeled.set(Some((at, when)));
        self.city_step(at, step, window, cx);
        let view = self.model.city_view(at);
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            // Not while its picture is of a step before (a slow one): two seconds at most.
            for _ in 0..12 {
                cx.background_executor().timer(WHEELING + Duration::from_millis(20)).await;
                let behind = handle.update(cx, |_, window, cx| {
                    this.update(cx, |this, cx| {
                        let floor = this.floor_of(at);
                        // Nothing moved the camera since.
                        let last = this.city_wheeled.get() == Some((at, when))
                            && this.at_of(floor) == at
                            && this.model.city_view(at) == view;
                        let behind = this.city_drawn.borrow().is_behind(floor);
                        if closer && last && !behind {
                            this.inspect_roof(floor, position, window, roof::Look::Stopped, cx);
                        }
                        cx.notify();
                        closer && last && behind
                    })
                });
                if !matches!(behind, Ok(Ok(true))) {
                    break;
                }
            }
        })
        .detach();
        // Read on the way in: its page fades in as it nears, not once the wheel stops.
        if closer {
            self.inspect_roof(self.floor_of(at), position, window, roof::Look::Passing, cx);
        }
    }

    /// A pinch at `position`, `nearer` times nearer (the native hook's: GPUI has none), over the
    /// city of this window it is on, not over its hints. The user's alone.
    pub(crate) fn city_pinch(&mut self, position: Point<Pixels>, nearer: f32, window: &Window, cx: &mut Context<Self>) {
        if self.floor_pinch(position, nearer, window, cx) {
            return;
        }
        let id = window.window_handle().window_id();
        let found = {
            let drawn = self.city_drawn.borrow();
            let over = |(_, place): &(&Floor, &Place)| !place.behind && place.window == Some(id) && place.hit(position);
            drawn.places.iter().find(over).map(|(floor, _)| *floor)
        };
        let Some(floor) = found.filter(|floor| self.input == Origin::User && !self.over_hints(*floor, position)) else {
            return;
        };
        let at = self.at_of(floor);
        // The city's zoom is a share of the distance: under 1, nearer.
        if let Some(about) = self.city_about(floor, at, position) {
            self.city_stepped(at, position, CameraStep::Zoom { factor: nearer.recip(), about }, window, cx);
        }
    }

    /// The pointer moved: the box under it, if it is the user's, in the empty place of this
    /// window it is over, not over the hints (they win). Redraws when that changed; nothing is
    /// rendered again.
    pub(crate) fn city_hover(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let id = window.window_handle().window_id();
        let user = self.input == Origin::User;
        let home = self.home.clone();
        let mut drawn = self.city_drawn.borrow_mut();
        let floors: Vec<Floor> = drawn.places.keys().copied().collect();
        let mut changed = false;
        for floor in floors {
            let Some(place) = drawn.places.get(&floor) else { continue };
            let pointer = (user && !place.behind && place.window == Some(id) && place.hit(at)).then_some(at);
            // An icon over the sky is no box: its name comes and goes by the icon under the pointer.
            let icon = |at: Option<Point<Pixels>>| {
                at.and_then(|at| place.icons.iter().rev().position(|icon| icon.rect.contains(&at)))
            };
            let tile = |p: Option<Point<Pixels>>| p.and_then(|p| place.tiles.iter().rposition(|t| t.contains(p)));
            let dot = |p: Option<Point<Pixels>>| p.and_then(|p| dot_under(&place.change_dots, p));
            let made = drawn.picture(place);
            let bar = |p: Option<Point<Pixels>>| p.and_then(|p| ranges::bar_under(made?, p, place.bounds));
            let pull = |p: Option<Point<Pixels>>| p.and_then(|p| pulls::under(&place.pulls, p));
            let own = |p: Option<Point<Pixels>>| p.and_then(|p| pins::under(&place.own_pins, p));
            let icon_changed = icon(place.pointer) != icon(pointer)
                || own(place.pointer) != own(pointer)
                || pull(place.pointer) != pull(pointer)
                || tile(place.pointer) != tile(pointer)
                || dot(place.pointer) != dot(pointer)
                || bar(place.pointer) != bar(pointer);
            let hovered = pointer.and_then(|at| drawn.under(floor, at, home.borrow().hints_at(floor)));
            if let Some(place) = drawn.places.get_mut(&floor) {
                place.pointer = pointer;
                changed |= std::mem::replace(&mut place.hovered, hovered) != hovered || icon_changed;
            }
        }
        if changed {
            cx.notify();
        }
    }

    /// A press in `city`: on an agent's icon, what the core says a click there does (the user's own goes to its
    /// task, or opens its card); on a pull request's disc, its page (⌘: in the browser).
    fn city_click(&mut self, city: At, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (floor, at) = (self.floor_of(city), e.position);
        // An icon under the hints is behind them: the press is theirs.
        if self.over_hints(floor, at) {
            return;
        }
        let icon = (self.city_drawn.borrow().places.get(&floor)).and_then(|place| {
            place.icons.iter().rev().find(|icon| icon.rect.contains(&at)).map(|icon| (icon.task, icon.key.clone()))
        });
        let Some((task, key)) = icon else {
            let pull = (self.city_drawn.borrow().places.get(&floor)).and_then(|p| {
                let over = p.icons.iter().any(|icon| icon.hit(at));
                Some(p.pulls[pulls::under(&p.pulls, at).filter(|_| !over)?].number)
            });
            if let Some((number, repo)) = pull.zip(self.city_for(self.at_of(floor)).map(|city| city.dir.to_string())) {
                cx.stop_propagation();
                self.dispatch(
                    Action::CityPrOpen { repo, number, browser: e.modifiers.platform },
                    self.input,
                    window,
                    cx,
                );
                return;
            }
            // A dot of a layer of `config.ts`: its page or file; of several, a menu of them.
            if let Some(act) = self.city_pin_click(city, at, e.modifiers.platform) {
                cx.stop_propagation();
                match act {
                    Action::RowMenu { row, .. } => self.open_row_menu_at(row, at, window, cx),
                    act => drop(self.dispatch(act, self.input, window, cx)),
                }
            }
            return;
        };
        cx.stop_propagation();
        // A session's icon is keyed `session:<runner>:<id>`; a pane's agent has none of these.
        let session = key.strip_prefix("session:").and_then(|rest| rest.split_once(':'));
        let who = match (task, session) {
            (Some(task), _) => Who::Task(task),
            (None, Some((runner, id))) => Who::Session { runner, id, title: None },
            (None, None) => Who::Pane { pane: 0, runner: "" },
        };
        let cards = self.city_card_opens();
        if let Some(action) = self.model.city_agent_click(city, cards, who, self.input) {
            self.dispatch(action, self.input, window, cx);
        }
        cx.notify();
    }

    /// The size of the place drawing the city at `at`, once laid out.
    pub(crate) fn city_place(&self, at: At) -> Option<[f32; 2]> {
        let drawn = self.city_drawn.borrow();
        let place = drawn.places.get(&self.floor_of(at)).filter(|place| place.measured)?;
        Some([f32::from(place.bounds.size.width), f32::from(place.bounds.size.height)])
    }

    /// Where `task`'s icon was painted last in the city at `at`, from its place's corner; none off the picture.
    pub(crate) fn city_icon(&self, at: At, task: TaskId) -> Option<[f32; 4]> {
        let drawn = self.city_drawn.borrow();
        let place = drawn.places.get(&self.floor_of(at))?;
        let icon = place.icons.iter().find(|icon| icon.task == Some(task))?;
        Some(rect(Bounds { origin: icon.rect.origin - place.bounds.origin, ..icon.rect }))
    }

    /// A task's agent that needs the user stands in a city on show: its card may open.
    pub(crate) fn city_waits(&self) -> bool {
        let drawn = self.city_drawn.borrow();
        let waits = |at| {
            drawn.places.get(&self.floor_of(at)).is_some_and(|p| p.icons.iter().any(|i| i.needs && i.task.is_some()))
        };
        self.model.empty_places().into_iter().any(waits)
    }

    /// The camera goes to `task`'s building, room beside it for a card of `size`. False: its city is not
    /// drawn yet. At no file it floats over the city, and nothing moves.
    pub(crate) fn city_go(
        &mut self,
        at: At,
        task: TaskId,
        size: [f32; 2],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(room) = self.city_place(at) else { return false };
        let view = {
            let Some(city) = self.city_for(at) else { return true };
            let drawn = self.city_drawn.borrow();
            let place = drawn.places.get(&self.floor_of(at));
            let made = place.and_then(|place| drawn.city_picture(place));
            let Some(made) = made.filter(|made| made.key.rise == 1000 && made.key.dir == city.dir) else {
                return false;
            };
            let agent = city.agents.iter().find(|agent| agent.who == Who::Task(task));
            let on = agent.and_then(|agent| stands(&made.plan, agent).1);
            let to = ottospace_core::model::city_card::stand(ICON, size, room);
            on.and_then(|id| made.scene.beside_view(block_of(made, &id)?, self.model.city_view(at), to))
        };
        if let Some(view) = view {
            let from = self.eased_view(at, self.model.city_view(at));
            self.dispatch(Action::CityCamera { at, step: CameraStep::Card(view) }, Origin::User, window, cx);
            self.city_ease_from(at, from);
        }
        true
    }

    /// For the state of a test run: the city of the first empty place on show that draws one
    /// (the tab, else its empty panes by id, else the side rail's code backdrop); null with none.
    pub(crate) fn city_snapshot(&self) -> serde_json::Value {
        let mut floors: Vec<(Floor, At)> = (self.city_places().into_iter())
            .filter(|at| self.city_for(*at).is_some_and(|city| self.city.held.contains_key(city.dir)))
            .map(|at| (self.floor_of(at), at))
            .collect();
        floors.sort_by_key(|(floor, _)| match floor {
            Floor::Main => (0, 1),
            Floor::Pane(id) => (1, *id),
            Floor::Rail => (2, 0),
            // Over all the rest.
            Floor::Curtain => (0, 0),
        });
        // The first that drew a picture, else the first laid out.
        let drawn = self.city_drawn.borrow();
        let painted = |(floor, _): &&(Floor, At)| {
            drawn.places.get(floor).is_some_and(|place| drawn.city_picture(place).is_some())
        };
        let first =
            floors.iter().find(painted).or_else(|| floors.iter().find(|(floor, _)| drawn.places.contains_key(floor)));
        let Some((floor, at)) = first else { return serde_json::Value::Null };
        let mut snapshot = drawn.snapshot(*floor, self.city.came);
        snapshot["layers"] = self.city_layers_json(*at);
        snapshot["read_us"] = self.city.read_us.into();
        // The places too small for a city, drawing their lattice.
        let small = floors.iter().filter(|(floor, _)| drawn.places.get(floor).is_some_and(|place| place.small));
        snapshot["small"] = small.map(|(floor, _)| on(*floor)).collect::<Vec<_>>().into();
        // Its camera, as the core keeps it, and whether a drag of one is in flight.
        let v = self.model.city_view(*at);
        snapshot["view"] =
            serde_json::json!({ "yaw": v.yaw, "pitch": v.pitch, "zoom": v.zoom, "pan": v.pan, "lift": v.lift });
        snapshot["grabbed"] = self.model.camera_grabbed().into();
        snapshot["spin"] = serde_json::json!({ "running": self.city_spin.is_some(), "result": self.city_spun });
        // Behind its tab's panes: each that lets it show, at its opacity.
        let behind = self.model.behind_tab().filter(|tab| *at == At::Tab(*tab)).map(|_| {
            let open = self.model.see_through_panes().into_iter();
            open.map(|(pane, opacity)| serde_json::json!({ "pane": pane, "opacity": opacity })).collect::<Vec<_>>()
        });
        snapshot["behind"] = behind.into();
        snapshot
    }

    /// Tells the core which empty panes a frame measured too small for a city (they draw its
    /// lattice): none of them hides the city behind its tab's panes. Every tick; sent on a change.
    pub(crate) fn sync_city_small(&mut self, window: &Window, cx: &mut Context<Self>) {
        let mut panes: Vec<ottospace_core::PaneId> = (self.city_drawn.borrow().places.iter())
            .filter(|(_, place)| place.measured && place.small)
            .filter_map(|(floor, _)| pane_of(*floor))
            .collect();
        panes.sort_unstable();
        if panes != self.model.city_small() {
            self.dispatch(Action::CitySmall { panes }, Origin::System, window, cx);
        }
    }

    /// File lists read so far, a city on show or not: for the counts of a test run.
    pub(crate) fn city_reads(&self) -> usize {
        self.city.came
    }

    /// Frames the hovered beam's fade asked for: for the counts of a test run.
    pub(crate) fn city_beam_frames(&self) -> u64 {
        self.city_drawn.borrow().beam_frames
    }

    /// Frames a first picture's fade-in asked for: for the counts of a test run.
    pub(crate) fn city_fade_frames(&self) -> u64 {
        self.city_drawn.borrow().fade_frames
    }

    /// Frames a first city's rise painted: for the counts of a test run.
    pub(crate) fn city_rise_frames(&self) -> u64 {
        self.city_drawn.borrow().rise_frames
    }

    /// Rises started: for the counts of a test run.
    pub(crate) fn city_rises(&self) -> u64 {
        self.city_drawn.borrow().rises
    }

    /// Frames an agent's icon gliding asked for: for the counts of a test run.
    pub(crate) fn city_agent_frames(&self) -> u64 {
        self.city_drawn.borrow().agent_frames
    }

    /// The marks the live layers' motions move now (`motion_layer`): for the state of a test run.
    pub(crate) fn city_motions(&self) -> usize {
        self.city_drawn.borrow().live_views.values().map(|(view, ..)| view.moving()).sum()
    }

    /// Frames the reads' and searches' effects asked for: for the counts of a test run.
    pub(crate) fn city_glimmer_frames(&self) -> u64 {
        self.city_drawn.borrow().glimmer_frames
    }
}

/// A spin in flight (the developer's timed turn, `CameraStep::Spin`): its place, the steps made,
/// when the last frame began, each frame's time from the one before (ms), how many frames showed
/// the picture the frame before showed, and the picture shown then.
pub(crate) struct Spin {
    floor: Floor,
    at: At,
    step: usize,
    /// Its frames are asked for (`city_spin_frames`), from the frame after it began.
    asked: bool,
    last: Option<Instant>,
    frames: Vec<f32>,
    repeats: usize,
    shown: Option<Key>,
    /// Its city on a live layer: a frame shows a new picture when the layer presented one since
    /// the frame before (`LiveStats::presents`), else when GPUI painted a new image.
    live: bool,
    presents: u64,
}

/// A spin's numbers, as the toast, the event log and a test run's state give them: no name or path.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct Spun {
    pub(crate) steps: usize,
    pub(crate) done: bool,
    pub(crate) frames: usize,
    pub(crate) mean: f32,
    pub(crate) p50: f32,
    pub(crate) p95: f32,
    pub(crate) p99: f32,
    pub(crate) max: f32,
    pub(crate) over_16: usize,
    pub(crate) over_33: usize,
    /// Frames that showed the same picture as the frame before, while the camera turned.
    pub(crate) repeats: usize,
    /// A new picture's wait from made to painted (ms): median, p95 and the longest. None on a live
    /// layer: presented as made.
    pub(crate) wait_p50: f32,
    pub(crate) wait_p95: f32,
    pub(crate) wait_max: f32,
    /// A new picture's wait from its place asking (the step's frame) to it being shown: painted
    /// by GPUI, or presented on the live layer (ms): median, p95 and p99.
    pub(crate) shown_p50: f32,
    pub(crate) shown_p95: f32,
    pub(crate) shown_p99: f32,
    /// Each picture's render on its thread (ms): median and p95.
    pub(crate) render_p50: f32,
    pub(crate) render_p95: f32,
    /// Drawn on a live layer (`city_live_layer`), not painted as an image.
    pub(crate) live: bool,
    /// Pictures made for its place, its place's paints, and the new pictures seen there (on a
    /// live layer its presents: two may land between frames).
    pub(crate) made: usize,
    pub(crate) paints: usize,
    pub(crate) new: usize,
    pub(crate) boxes: usize,
}

impl Workspace {
    /// Spins the city on show once round, a step a frame, timing each frame: the user's own
    /// (the palette's Developer command; a test run's `city_spin`). Esc stops it.
    pub(crate) fn city_spin_start(&mut self, origin: Origin, window: &Window, cx: &mut Context<Self>) {
        if origin != Origin::User || self.city_spin.is_some() || self.city_drag.is_some() {
            return;
        }
        let mut places = self.city_places().into_iter().map(|at| (self.floor_of(at), at));
        // Not one behind panes: its camera stays.
        let first = places.find(|(floor, _)| {
            let drawn = self.city_drawn.borrow();
            drawn.places.get(floor).is_some_and(|place| !place.behind && drawn.city_picture(place).is_some())
        });
        let Some((floor, at)) = first else {
            self.told = Some(("No city on show to spin".into(), Instant::now()));
            return cx.notify();
        };
        self.dispatch(Action::CityCamera { at, step: CameraStep::Grab }, origin, window, cx);
        let mut drawn = self.city_drawn.borrow_mut();
        (drawn.waits, drawn.spin_made, drawn.spin_paints) = (Some((floor, Vec::new())), 0, 0);
        drop(drawn);
        // On its live layer: the picture shown was presented there.
        let live = {
            let drawn = self.city_drawn.borrow();
            drawn.places.get(&floor).and_then(|place| drawn.picture(place)).is_some_and(|made| made.live)
        };
        let stats = &self.city_painter.stats;
        for list in [&stats.shown, &stats.render] {
            if let Ok(mut list) = list.lock() {
                list.clear();
            }
        }
        if let Ok(mut spinning) = stats.spinning.lock() {
            *spinning = Some(floor);
        }
        let presents = stats.presents.load(std::sync::atomic::Ordering::Relaxed);
        let spin = Spin {
            floor,
            at,
            step: 0,
            asked: false,
            last: None,
            frames: Vec::new(),
            repeats: 0,
            shown: None,
            live,
            presents,
        };
        self.city_spin = Some(spin);
        cx.notify();
    }

    /// A spin begun: its first frame asked for, from a frame's render (which has the window).
    pub(crate) fn city_spin_frames(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(spin) = self.city_spin.as_mut().filter(|spin| !spin.asked) {
            spin.asked = true;
            cx.on_next_frame(window, |this, window, cx| this.city_spin_frame(window, cx));
        }
    }

    /// A frame of a spin: its time from the last, whether the last showed a new picture, then
    /// the next step; after the last, the camera back where it was and the numbers told.
    fn city_spin_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut spin) = self.city_spin.take() else { return };
        // A frame asked for by a spin Esc ended: the new one asks its own.
        if !spin.asked {
            self.city_spin = Some(spin);
            return;
        }
        let now = Instant::now();
        if let Some(last) = spin.last {
            spin.frames.push((now - last).as_secs_f32() * 1e3);
        }
        spin.last = Some(now);
        let shown = self.city_drawn.borrow().places.get(&spin.floor).and_then(|place| place.shown.clone());
        let presents = self.city_painter.stats.presents.load(std::sync::atomic::Ordering::Relaxed);
        // The frame before showed what the one before it did: the turn stood still on screen.
        let same = if spin.live { presents == spin.presents } else { shown.is_some() && shown == spin.shown };
        if spin.step > 1 && same {
            spin.repeats += 1;
        }
        (spin.shown, spin.presents) = (shown, presents);
        // Its city covered (a pane opened over it) or gone: stopped, not done.
        if self.city_for(spin.at).is_none() {
            return self.city_spin_end(spin, false, window, cx);
        }
        if spin.step == SPIN_STEPS {
            return self.city_spin_end(spin, true, window, cx);
        }
        spin.step += 1;
        self.dispatch(Action::CityCamera { at: spin.at, step: CameraStep::Spin }, Origin::User, window, cx);
        self.city_spin = Some(spin);
        cx.on_next_frame(window, |this, window, cx| this.city_spin_frame(window, cx));
        cx.notify();
    }

    /// A spin ends (all its steps, or Esc): its camera back, its numbers in a toast, the event
    /// log and a test run's state.
    fn city_spin_end(&mut self, spin: Spin, done: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Action::CityCamera { at: spin.at, step: CameraStep::Cancel }, Origin::User, window, cx);
        let mut frames = spin.frames;
        frames.sort_by(f32::total_cmp);
        let (painted, made, paints) = {
            let mut drawn = self.city_drawn.borrow_mut();
            let waits = drawn.waits.take().map(|(_, waits)| waits).unwrap_or_default();
            (waits, std::mem::take(&mut drawn.spin_made), std::mem::take(&mut drawn.spin_paints))
        };
        let stats = &self.city_painter.stats;
        if let Ok(mut spinning) = stats.spinning.lock() {
            *spinning = None;
        }
        let taken =
            |list: &std::sync::Mutex<Vec<f32>>| list.lock().map(|mut l| std::mem::take(&mut *l)).unwrap_or_default();
        let (mut waits, mut shown): (Vec<f32>, Vec<f32>) = painted.into_iter().unzip();
        if spin.live {
            shown = taken(&stats.shown);
        }
        // New pictures seen: painted for the first time, or presented on the live layer.
        let new = if spin.live { shown.len() } else { waits.len() };
        waits.sort_by(f32::total_cmp);
        shown.sort_by(f32::total_cmp);
        let mut render = taken(&stats.render);
        render.sort_by(f32::total_cmp);
        let boxes = {
            let drawn = self.city_drawn.borrow();
            drawn
                .places
                .get(&spin.floor)
                .and_then(|place| drawn.picture(place))
                .map_or(0, |made| made.scene.blocks.len())
        };
        let n = frames.len();
        let spun = Spun {
            steps: spin.step,
            done,
            frames: n,
            mean: if n == 0 { 0. } else { frames.iter().sum::<f32>() / n as f32 },
            p50: rank(&frames, 50),
            p95: rank(&frames, 95),
            p99: rank(&frames, 99),
            max: frames.last().copied().unwrap_or(0.),
            over_16: frames.iter().filter(|f| **f > 16.7).count(),
            over_33: frames.iter().filter(|f| **f > 33.).count(),
            repeats: spin.repeats,
            wait_p50: rank(&waits, 50),
            wait_p95: rank(&waits, 95),
            wait_max: waits.last().copied().unwrap_or(0.),
            shown_p50: rank(&shown, 50),
            shown_p95: rank(&shown, 95),
            shown_p99: rank(&shown, 99),
            render_p50: rank(&render, 50),
            render_p95: rank(&render, 95),
            live: spin.live,
            made,
            paints,
            new,
            boxes,
        };
        let text = format!(
            "Spin{}: {n} frames, mean {:.1} ms, p95 {:.1}, p99 {:.1}, max {:.1}; over 16.7 ms {}, over 33 ms {}; {} repeated",
            if done { "" } else { " stopped" },
            spun.mean,
            spun.p95,
            spun.p99,
            spun.max,
            spun.over_16,
            spun.over_33,
            spun.repeats
        );
        crate::event_log::event("city_spin", serde_json::to_value(&spun).unwrap_or_default());
        self.told = Some((text, Instant::now()));
        self.city_spun = Some(spun);
        cx.notify();
    }

    /// Esc during a spin stops it, the camera back where it was.
    pub(crate) fn city_spin_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(spin) = self.city_spin.take_if(|_| self.input == Origin::User) else { return false };
        self.city_spin_end(spin, false, window, cx);
        true
    }
}

/// The window's background, painted everywhere but the rectangles this frame's live layers show
/// in (`Drawn::live_shown`, read as it paints: after every place placed its layer), behind the
/// rest of its content: a live layer shows through them, and nothing else does.
fn background_around(drawn: Shared) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let holes: Vec<Bounds<Pixels>> = drawn.borrow().live_shown.values().copied().collect();
            paint_around(bounds, &holes, Hsla::from(rgb(theme::BACKGROUND)), window);
        },
    )
    .absolute()
    .size_full()
    .into_any_element()
}

/// `colour` over `bounds` but its `holes`.
fn paint_around(bounds: Bounds<Pixels>, holes: &[Bounds<Pixels>], colour: Hsla, window: &mut Window) {
    // Bands between the holes' top and bottom edges; in each, the spans no hole covers.
    let mut ys: Vec<Pixels> = holes.iter().flat_map(|h| [h.top(), h.bottom()]).collect();
    ys.extend([bounds.top(), bounds.bottom()]);
    ys.sort_by(|a, b| f32::from(*a).total_cmp(&f32::from(*b)));
    ys.dedup();
    for band in ys.windows(2) {
        let (top, bottom) = (band[0].max(bounds.top()), band[1].min(bounds.bottom()));
        if bottom <= top {
            continue;
        }
        let mut covered: Vec<(Pixels, Pixels)> =
            (holes.iter()).filter(|h| h.top() <= top && h.bottom() >= bottom).map(|h| (h.left(), h.right())).collect();
        covered.sort_by(|a, b| f32::from(a.0).total_cmp(&f32::from(b.0)));
        let mut x = bounds.left();
        for (left, right) in covered.into_iter().chain([(bounds.right(), bounds.right())]) {
            if left > x {
                window.paint_quad(fill(Bounds::from_corners(point(x, top), point(left, bottom)), colour));
            }
            x = x.max(right);
        }
    }
}

impl Workspace {
    /// The places that draw a city: the empty ones, and in a test run the pane a city stands
    /// under (`city_under`).
    pub(crate) fn city_places(&self) -> Vec<At> {
        let mut places = self.model.empty_places();
        places.extend(self.city_under.map(|(pane, _)| At::Pane(pane)).filter(|at| !places.contains(at)));
        places.extend(self.model.behind_tab().map(At::Tab));
        places.extend(self.curtain_lifting_city().map(|_| At::Curtain));
        places
    }

    /// The rail's city glides, its picture made at `goal`; or it is at rest, at its own size.
    pub(crate) fn city_goal(&self, goal: Option<gpui::Size<Pixels>>) {
        let mut drawn = self.city_drawn.borrow_mut();
        let there = goal.is_none() && drawn.places.get(&Floor::Rail).is_some_and(|place| place.goal.is_some());
        let last = drawn.places.get(&Floor::Rail).filter(|_| there).and_then(|place| drawn.picture(place));
        let last = last.filter(|made| !made.live).map(|made| {
            let mut wait = Clock::new(Anim::RailMap, None, GHOST);
            wait.begin(Instant::now());
            (made.image.clone(), made.key.dir.clone(), wait)
        });
        let place = drawn.places.entry(Floor::Rail).or_default();
        place.goal = goal;
        if there || goal.is_some() {
            place.ghost = last;
        }
    }

    /// The arcs over the rail's city, of file `of`; and in a test run how many it drew.
    pub(crate) fn city_arcs(&self, of: &str, all: Vec<ottospace_core::model::rail_uses::Arc>) {
        let mut drawn = self.city_drawn.borrow_mut();
        drawn.places.entry(Floor::Rail).or_default().arcs.borrow_mut().set(of, all);
    }

    pub(crate) fn city_arcs_drawn(&self) -> usize {
        self.city_drawn.borrow().places.get(&Floor::Rail).map_or(0, |place| place.arcs.borrow().drawn)
    }

    /// Whether the city at `at` has a layers menu, and commits behind it: not one behind panes, nor the side
    /// rail's as a map over the files.
    pub(super) fn city_ranges_fit(&self, at: At) -> bool {
        match at {
            At::Tab(tab) => self.model.behind_tab() != Some(tab),
            At::Rail => self.model.rail_page() == Some(ottospace_core::model::rail_review::Page::City),
            At::Pane(_) => true,
            At::Curtain => false,
        }
    }

    fn city_ranged(&self, at: At) -> bool {
        // On its way to the map or back it is the whole city's picture, all along.
        let glides = || self.city_drawn.borrow().places.get(&Floor::Rail).is_some_and(|place| place.goal.is_some());
        self.model.city_layers.commits && (self.city_ranges_fit(at) || at == At::Rail && glides())
    }

    /// The city `at` draws: an empty place's, or the one under a test run's pane.
    pub(crate) fn city_for(&self, at: At) -> Option<ottospace_core::model::city::City<'_>> {
        let under = |pane| self.city_under.filter(|(of, _)| *of == pane).and_then(|_| self.model.city_under(pane));
        self.model.city_at(at).or_else(|| match at {
            At::Pane(pane) => under(pane),
            At::Tab(tab) if self.model.behind_tab() == Some(tab) => self.model.city_behind().map(|(_, city)| city),
            At::Curtain => self.curtain_lifting_city().map(|(_, dir)| self.model.city_in(at, dir)),
            At::Tab(_) | At::Rail => None,
        })
    }

    /// The city behind the main window's tab's panes (`city_behind`), and over it the window's
    /// background: opaque, but over the body of a pane that lets the city show at that pane's
    /// opacity (one quad: the dark background is the dim).
    pub(crate) fn render_city_behind(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = At::Tab(self.model.behind_tab()?);
        let city = self.render_city(Floor::Main, at, div().into_any_element(), cx);
        // Each body's bounds as this frame lays it out (set before this paints).
        let open: Vec<(Rc<std::cell::Cell<Bounds<Pixels>>>, f32)> = (self.model.see_through_panes().into_iter())
            .filter_map(|(id, opacity)| Some((self.cells.get(&id)?.clone(), opacity)))
            .collect();
        let over = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let colour = Hsla::from(rgb(theme::BACKGROUND));
                let bodies: Vec<(Bounds<Pixels>, f32)> =
                    open.iter().map(|(at, opacity)| (at.get(), *opacity)).collect();
                let holes: Vec<Bounds<Pixels>> = bodies.iter().map(|(b, _)| *b).collect();
                paint_around(bounds, &holes, colour, window);
                for (body, opacity) in bodies {
                    window.paint_quad(fill(body, colour.opacity(opacity)));
                }
            },
        );
        Some(div().absolute().size_full().child(city).child(over.absolute().size_full()).into_any_element())
    }

    /// The main window's background while a live layer made it transparent (`city_live_layer`):
    /// painted round the rectangles this frame's places open (`Drawn::live_shown`). None while
    /// opaque: the root fills as ever.
    pub(crate) fn city_background(&self, window: &Window) -> Option<AnyElement> {
        let mut drawn = self.city_drawn.borrow_mut();
        // Opened again by this frame's places, as they place their layers.
        drawn.live_shown.clear();
        let transparent = drawn.transparent.contains(&window.window_handle().window_id());
        transparent.then(|| background_around(self.city_drawn.clone()))
    }

    /// The side rail's backdrop's, or the Curtain's, in its own window. None in the main one (a test run).
    pub(crate) fn rail_background(&self, window: &Window) -> Option<AnyElement> {
        // Opened again by this frame's city, if it draws one.
        self.city_drawn.borrow_mut().live_shown.clear();
        (window.window_handle() != self.main_window).then(|| background_around(self.city_drawn.clone()))
    }

    /// The rail's city is hidden: nothing on its layer moves, and no glide of it is left.
    pub(crate) fn rail_city_still(&self, window: &Window) {
        let mut drawn = self.city_drawn.borrow_mut();
        if let Some(place) = drawn.places.get_mut(&Floor::Rail) {
            (place.goal, place.ghost) = (None, None);
        }
        if let Some((layer, ..)) = drawn.live_views.get(&Floor::Rail) {
            layer.show(&[], f64::from(window.scale_factor()));
        }
    }

    /// Whether the rail's city on show is on its live layer: no image to glide yet.
    pub(crate) fn rail_city_live(&self) -> bool {
        let drawn = self.city_drawn.borrow();
        drawn.places.get(&Floor::Rail).and_then(|place| drawn.picture(place)).is_some_and(|made| made.live)
    }
}

/// For the state of a test run: a point of the picture (window points) over a folder's own
/// ground (an outer district's), and one over a building's top, for a test's pointer; each null
/// with none. A few of each are tried: the state is asked often.
fn spots(made: &Made, [x, y, w, h]: [f32; 4]) -> serde_json::Value {
    let s = &made.scene;
    let hits = |i: usize, (px, py): (f32, f32)| (s.hit(px, py) == Some(i)).then(|| [x + px * w, y + py * h]);
    let folder = (s.blocks.iter().enumerate()).filter(|(_, b)| b.kind == Kind::Plate(1)).take(8).find_map(|(i, _)| {
        // From the middle of its near edge toward its middle: the kerb first.
        let [l, r] = s.front_edge(i)?;
        let o = s.outline(i)?;
        let mid = (o.iter().map(|p| p.0).sum::<f32>() / 4., o.iter().map(|p| p.1).sum::<f32>() / 4.);
        let near = ((l.0 + r.0) / 2., (l.1 + r.1) / 2.);
        (1..10).find_map(|k| {
            let t = k as f32 / 20.;
            hits(i, (near.0 + (mid.0 - near.0) * t, near.1 + (mid.1 - near.1) * t))
        })
    });
    let camera = s.camera;
    let file = (s.blocks.iter().enumerate()).filter(|(_, b)| b.kind == Kind::Building).take(64).find_map(|(i, b)| {
        let (tx, ty) = camera?.project(b.top())?;
        hits(i, (tx, ty + 1. / h))
    });
    serde_json::json!({ "folder": folder, "file": file })
}

/// Where a place is, for the state of a test run: `"tab"` or `{"pane": id}`.
fn on(floor: Floor) -> serde_json::Value {
    match floor {
        Floor::Pane(id) => serde_json::json!({ "pane": id }),
        Floor::Main => serde_json::json!("tab"),
        Floor::Rail => serde_json::json!("rail"),
        Floor::Curtain => serde_json::json!("curtain"),
    }
}

/// The room the city keeps clear over the floor's top: down to below the hints when that band is
/// no wider than the plan's shape (a tall tab: the city is as large there, and no building is
/// behind them); else none. The picture, its grid, takes all of the floor.
fn head_room(floor: Bounds<Pixels>, hints: Bounds<Pixels>) -> Pixels {
    let below = Bounds::from_corners(point(floor.left(), hints.bottom() + px(CLEAR)), floor.bottom_right());
    let tall = below.size.height > px(0.) && below.size.width <= below.size.height * 1.6;
    if hints.size.width > px(0.) && tall { below.top() - floor.top() } else { px(0.) }
}

/// The point of the plan under `p` (window points), as `camera` sees it over `b`.
fn ground(camera: &Camera, b: Bounds<Pixels>, p: Point<Pixels>) -> Option<[f32; 2]> {
    let [x, y] = shares(b, p);
    camera.ground(x, y)
}

/// `p` as shares of `b`, from its top left.
pub(crate) fn shares(b: Bounds<Pixels>, p: Point<Pixels>) -> [f32; 2] {
    let share = |v: Pixels, from: Pixels, size: Pixels| f32::from(v - from) / f32::from(size);
    [share(p.x, b.left(), b.size.width), share(p.y, b.top(), b.size.height)]
}

/// A live picture is on its layer as soon as made, before GPUI's next frame: `paint` draws over
/// it with the camera this frame asked for, which the layer shows at the same refresh. Put back
/// after: the picture may be another place's too, and its hit tests are its own camera's.
fn with_asked_camera(drawn: &Shared, floor: Floor, paint: impl FnOnce()) {
    let swap = |drawn: &mut Drawn| {
        let place = drawn.places.get(&floor)?;
        let view = place.asked.as_ref()?.view();
        let key = drawn.picture(place).filter(|made| made.live)?.key.clone();
        let made = drawn.pictures.get_mut(&key)?;
        let (fit, own) = (made.scene.fit?, made.scene.camera?);
        made.scene.camera = Some(fit.camera(&view, own.aspect));
        Some((key, own))
    };
    let swapped = swap(&mut drawn.borrow_mut());
    paint();
    if let Some((key, own)) = swapped {
        if let Some(made) = drawn.borrow_mut().pictures.get_mut(&key) {
            made.scene.camera = Some(own);
        }
    }
}

/// The picture made for this folder, as large as its area (a stale one stretched until the new
/// one comes); a backing behind the hints, so they read over any building; and the root's
/// folders' names, none behind the hints.
#[allow(clippy::too_many_arguments)] // A place's paint: its picture, overlays and what they follow.
fn paint(
    drawn: &Shared,
    floor: Floor,
    hints: Bounds<Pixels>,
    floating: &[Floating],
    (pulls, own): (&pulls::Pulls, &pins::Pins),
    running: &[String],
    glimpses: &[Glimpse],
    (cursor, reviewed): (Option<&str>, &Reviewed),
    goto: (&[String], Option<&str>),
    (markers, stop): (&[(String, usize)], Option<(usize, &str)>),
    mut ghost: Option<AnyElement>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let mut drawn = drawn.borrow_mut();
    let Some(place) = drawn.places.get_mut(&floor) else { return };
    // Nothing of an earlier paint is on show until this one draws it.
    let kept: Vec<usize> = place.names.drain(..).map(|(key, ..)| key).collect();
    (place.beacon, place.window) = (None, Some(window.window_handle().window_id()));
    place.tiles.clear();
    place.lit_beams.clear();
    (place.goto_lit, place.goto_beams, place.goto_selected) = (0, Vec::new(), None);
    let behind = place.behind;
    let (bounds, hovered, pointer) = (place.bounds, place.hovered, place.pointer);
    // Behind panes the pointer is theirs.
    let (hovered, pointer) = if behind { (None, None) } else { (hovered, pointer) };
    let asked_view = place.asked.as_ref().map(|key| key.view);
    let was = std::mem::take(&mut place.icons);
    place.pulls.clear();
    place.own_pins.clear();
    let mut glimmer = std::mem::take(&mut place.glimmer);
    let arcs = place.arcs.clone();
    let (waited, mut fade, first_ms, laid) = (place.waited, place.fade.take(), place.first_ms, place.since);
    let drawn = &mut *drawn;
    let made = drawn.places.get(&floor).and_then(|place| drawn.picture(place));
    // A frame of the rise rendered too slowly: no rise for this city, its standing picture fades in.
    // The GPU's time: the layout (made once, before the first frame) and names (none while it
    // rises) are no frame's cost.
    let slow = made.is_some_and(|made| made.key.rise < 1000 && made.gpu_us > RISE_BUDGET_US);
    // A live picture whose layer still holds another folder's (a workspace switched): nothing
    // over its closed rectangle, no names on the background, until its present opens it.
    if made.is_some_and(|made| made.live && !slow) && !drawn.live_shown.contains_key(&floor) {
        if let Some(place) = drawn.places.get_mut(&floor) {
            // No icons: the last folder's are not to be clicked on this one's empty rectangle.
            (place.glimmer, place.fade) = (glimmer, fade);
        }
        if let Some(mut ghost) = ghost {
            ghost.paint(window, cx);
        }
        return;
    }
    let Some(made) = made.filter(|_| !slow) else {
        // Its lattice shows while it waits: its first picture will rise, or fade in.
        if let Some(place) = drawn.places.get_mut(&floor) {
            (place.waited, place.fade) = (true, fade);
            if slow {
                place.no_rise(floor, Why::Slow);
                window.refresh();
            }
        }
        return;
    };
    let rising = made.key.rise < 1000;
    if rising {
        window.request_animation_frame();
    }
    // Made at another size (its place grows or shrinks): it covers that, never stretched.
    let bounds = if floor == Floor::Rail { covering(bounds, made.key.size) } else { bounds };
    let shown = made.key.clone();
    // Its first paint: a picture shown again (kept, a tab come back) is no new one.
    let new = !made.painted;
    let live_made = made.live;
    let wait = made.made_at.elapsed().as_secs_f32() * 1e3;
    // From its place asking to its first paint: the wait a turn's step has to be seen.
    let asked = made.asked_at.elapsed().as_secs_f32() * 1e3;
    let painted = Instant::now();
    // A live layer's picture is under the window, seen through its transparent rectangle.
    if !made.live {
        let _ = window.paint_image(bounds, Corners::default(), made.image.clone(), 0, false);
    }
    // Under the names and icons: those stay as the city comes to rest.
    if let Some(ghost) = &mut ghost {
        ghost.paint(window, cx);
    }
    let us = painted.elapsed().as_micros() as u64;
    crate::trace::record("city_paint", serde_json::json!({ "us": us, "new": new, "wait_us": (wait * 1e3) as u64 }));

    // A first picture after the lattice waited fades in from the background; one made already
    // (a tab come back) shows at once, as under Reduce Motion.
    if fade.is_none() && waited && first_ms.is_none() && !rising {
        let mut clock = Clock::new(Anim::CityFade, pane_of(floor), FADE_IN);
        clock.begin(Instant::now());
        fade = Some(clock);
    }
    let faded = fade.as_mut().and_then(|fade| fade.frame(window)).unwrap_or(1.);
    let fading_in = faded < 1.;
    if fading_in {
        window.paint_quad(fill(bounds, Hsla::from(rgb(theme::BACKGROUND)).opacity(1. - faded * faded)));
    }
    // The grid alone is no first picture: its city's, rising from it, is.
    let grid = shown.grid();
    let first_ms =
        if grid { first_ms } else { first_ms.or_else(|| laid.map(|laid| laid.elapsed().as_millis() as u64)) };
    let clear = hints.dilate(px(CLEAR));
    if hints.size.width > px(0.) {
        // Faint wide pills under tighter ones: about 0.5 dark over the hints, so the city dims
        // there and still shows; nothing at the edge.
        for i in 0..=LAYERS {
            let d = FEATHER * (1. - i as f32 / LAYERS as f32);
            let pill = px(d) + hints.size.height / 2.;
            window.paint_quad(
                fill(hints.dilate(px(d)), Hsla::from(rgb(theme::BACKGROUND)).opacity(0.04)).corner_radii(pill),
            );
        }
        // And a black panel round the caps, so they read against any building; the ground's by day, when
        // the hints' words are dark.
        let panel = match crate::look::theme().is_light() {
            true => Hsla::from(rgb(theme::BACKGROUND)).opacity(0.5),
            false => Hsla::from(rgb(crate::boxes_gpu::on_ground(0))).opacity(0.25),
        };
        window.paint_quad(fill(hints.dilate(px(HINTS_PAD)), panel).corner_radii(px(theme::RADIUS_MD)));
    }
    // The grid alone: nothing over it (no names, beams or agents). Its city waited for its read,
    // and rises from it.
    if grid {
        drawn.fade_frames += u64::from(fading_in);
        if let Some(made) = drawn.pictures.get_mut(&shown) {
            (made.used, made.painted) = (Instant::now(), true);
        }
        if let Some(place) = drawn.places.get_mut(&floor) {
            (place.shown, place.fade, place.waited, place.glimmer) = (Some(shown), fade, true, glimmer);
            place.fell_back = false;
        }
        return;
    }
    let style = window.text_style();
    let shape_in = |font: gpui::Font| {
        move |text: &str, color: Hsla, size: f32, window: &mut Window| {
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window.text_system().shape_line(text.to_string().into(), px(size), &[run], None)
        }
    };
    let shape = shape_in(style.font());
    // An agent's letters and line, as on the website.
    let medium = shape_in(gpui::Font { weight: gpui::FontWeight::MEDIUM, ..style.font() });
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    // Names by `city_labels`: the things large enough on screen, the largest shaped, placed with
    // no overlap and clear of the hints. One with a line break is not named: `shape_line` takes one.
    let at = |(x, y): (f32, f32)| [x * w, y * h];
    let local = |b: Bounds<Pixels>| {
        let o = b.origin - bounds.origin;
        [f32::from(o.x), f32::from(o.y), f32::from(b.size.width), f32::from(b.size.height)]
    };
    let avoid: Vec<[f32; 4]> = (hints.size.width > px(0.)).then(|| local(clear)).into_iter().collect();
    // A live picture drawn over with a camera that moved on (`with_asked_camera`): its names are
    // where its own camera put them, so none until the next picture, as while the camera moves.
    let moved = made.live && asked_view.is_some_and(|view| view != made.key.view);
    // Behind panes, no names: text under text is noise.
    let moved = moved || behind;
    let tiles = if behind { Vec::new() } else { roof::paint(&drawn.places[&floor], made, window, cx, &shape) };
    let mut marks: Vec<(&Mark, [f32; 4])> = (made.marks.iter())
        .filter(|_| !moved)
        .filter(|m| !m.text.contains(char::is_control))
        .map(|m| (m, [m.bounds[0] * w, m.bounds[1] * h, m.bounds[2] * w, m.bounds[3] * h]))
        .filter(|(_, b)| city_labels::sized(*b, [w, h]))
        .collect();
    // A review's change with `change_dots`: its files are named by their pins, no other file is.
    let pinned = made.key.dots && made.key.rise == 1000 && !made.key.changes.is_empty();
    marks.retain(|(m, _)| !(pinned && m.tier == Tier::File));
    let extent = |b: &[f32; 4]| b[2].max(b[3]);
    // A review's changed files first (`city_labels::place_first`), then the largest, whatever its tier.
    let changed: std::collections::HashSet<usize> =
        (made.scene.blocks.iter().zip(&made.scene.changes)).filter_map(|(b, c)| c.and(b.place)).collect();
    let first = |m: &Mark| changed.contains(&m.place);
    marks.sort_by(|a, b| {
        first(b.0).cmp(&first(a.0)).then(extent(&b.1).total_cmp(&extent(&a.1))).then(a.0.place.cmp(&b.0.place))
    });
    marks.truncate(SHAPED);
    let style_of = |tier: Tier| match tier {
        Tier::Wall => (theme::TEXT_XS, Hsla::from(rgb(theme::MUTED))),
        Tier::Folder => (theme::TEXT_2XS, Hsla::from(rgb(theme::MUTED))),
        Tier::File => (theme::TEXT_2XS, Hsla::from(rgb(theme::MUTED)).opacity(0.8)),
    };
    let lines: Vec<gpui::ShapedLine> =
        marks.iter().map(|(m, _)| shape(&m.text, style_of(m.tier).1, style_of(m.tier).0, window)).collect();
    let candidates: Vec<Candidate> = (marks.iter().zip(&lines))
        .map(|((m, b), line)| Candidate {
            key: m.place,
            tier: m.tier,
            bounds: *b,
            top: at(m.top),
            face: m.face.map(at),
            size: [f32::from(line.width), style_of(m.tier).0 + 4.],
        })
        .collect();
    let mut names = Vec::new();
    for (key, r) in city_labels::place_first(&candidates, [w, h], &avoid, &kept, &|key| changed.contains(&key)) {
        let Some(i) = candidates.iter().position(|c| c.key == key) else { continue };
        let origin = bounds.origin + point(px(r[0]), px(r[1]));
        if lines[i].paint(origin, px(r[3]), window, cx).is_ok() {
            names.push((key, candidates[i].tier, Bounds { origin, size: gpui::size(px(r[2]), px(r[3])) }));
        }
    }
    let to_window = |p: [f32; 3]| {
        let (x, y) = made.scene.camera?.project(p)?;
        Some(bounds.origin + point(px(x * w), px(y * h)))
    };
    let height = std::cell::OnceCell::new();
    let beam_of = |i: usize| {
        let (foot, end) = made.scene.beam_at(i, *height.get_or_init(|| made.scene.beam_height()))?;
        Some((to_window(foot)?, to_window(end)?))
    };
    // The changes layer's dots: each changed file too small to see, or in a closed folder, at its
    // own place (`lod::Tree::change_dots`); under the agents' beams. Sized by lines changed.
    // None while the city rises: its boxes grow on the GPU, the dots would float over them.
    let mut change_dots = Vec::new();
    let mark_of = |m: &lod::Member| -> (bool, usize) {
        if reviewed.is_empty() {
            return (false, 0);
        }
        member_path(made, *m).and_then(|path| reviewed.get(path).copied()).unwrap_or_default()
    };
    let dots =
        if !made.key.dots || made.key.rise < 1000 { Vec::new() } else { made.tree.change_dots(&made.scene, [w, h]) };
    for dot in dots {
        let at = bounds.origin + point(px(dot.at[0] * w), px(dot.at[1] * h));
        let r = dot_radius(&dot);
        // The bigger, the more see-through: a large one never hides the city under it.
        // And fading as its building comes near (`lod::DOT_FADE_PT`): the building takes over.
        // One whose files are all read steps back.
        let read = dot.members.iter().all(|m| mark_of(m).0);
        let alpha = (0.95 - (r - 3.) / 6. * 0.45) * dot.fade * if read { READ } else { 1. };
        let colour = Hsla::from(rgb(crate::look::change(dot.status)));
        crate::dial::disc(window, at, r * 2.6, colour.opacity(0.22 * alpha));
        crate::dial::disc(window, at, r, colour.opacity(alpha));
        change_dots.push((dot, [f32::from(at.x), f32::from(at.y)]));
    }
    // Each changed file's name on a beam from its place, the largest changes first, clear of the
    // names already drawn; where none fits, its dot alone (a hover names it).
    let mut named_pins = Vec::new();
    // Of those named: how many read, and their comments.
    let mut pin_marks = [0, 0];
    // Painted after every beam (the cursor's too): no beam crosses a name.
    let mut pin_labels: Vec<(gpui::ShapedLine, [f32; 4])> = Vec::new();
    // Also while the camera moves, as the dots: a name never blinks out mid-zoom.
    // The picture's names (plinths, folders' billboards), which these keep clear of.
    let signs = || {
        (made.signs.iter().filter(|s| !city_walls::hidden(&made.scene, s)))
            .map(|s| [s.rect[0] * w, s.rect[1] * h, s.rect[2] * w, s.rect[3] * h])
    };
    if pinned && !behind {
        // The review list's selected file first, its own name even among others; then the largest.
        let selected = cursor.and_then(|id| cursor_member(made, id));
        let has = |d: &lod::Dot| selected.is_some_and(|m| d.members.contains(&m));
        // Those named last paint keep their place in line: a name stays while it still fits.
        let was: Vec<lod::Member> = drawn.places.get(&floor).map(|p| p.pin_keys.clone()).unwrap_or_default();
        let kept = |d: &lod::Dot| d.members.first().is_some_and(|m| was.contains(m));
        let mut wanted = made.tree.change_pins(&made.scene, [w, h]);
        // An open roof's file is named over the city: no pin on its code.
        let open = |m: &lod::Member| matches!(m, lod::Member::File(i) if made.scene.opened(*i) > 0.);
        wanted.retain(|d| !d.members.iter().any(open));
        let of = |d: &lod::Dot| d.members.first().map(mark_of).unwrap_or_default();
        // One still to be read before one that was.
        wanted.sort_by_cached_key(|d| (!has(d), of(d).0, !kept(d), std::cmp::Reverse(d.lines)));
        wanted.truncate(SHAPED);
        let lines: Vec<gpui::ShapedLine> = (wanted.iter())
            .map(|d| {
                let path = d.members.first().and_then(|m| member_path(made, *m)).unwrap_or_default();
                let text = pin_text(path.rsplit('/').next().unwrap_or_default(), of(d));
                shape(&text, rgb(if of(d).0 { theme::MUTED } else { theme::TEXT }).into(), theme::TEXT_2XS, window)
            })
            .collect();
        let anchors: Vec<([f32; 2], [f32; 2])> = (wanted.iter().zip(&lines))
            .map(|(d, line)| ([d.at[0] * w, d.at[1] * h], [f32::from(line.width) + 8., theme::TEXT_2XS + 4.]))
            .collect();
        // Clear of the names drawn, the hints and every dot (a name never hides a change).
        let dot_rects = change_dots.iter().map(|(d, at)| {
            let r = dot_radius(d);
            let o = [at[0] - f32::from(bounds.origin.x), at[1] - f32::from(bounds.origin.y)];
            [o[0] - r, o[1] - r, 2. * r, 2. * r]
        });
        let taken: Vec<[f32; 4]> = (avoid.iter().copied())
            .chain(names.iter().map(|(.., b)| local(*b)))
            .chain(dot_rects)
            .chain(signs())
            .collect();
        let placed: Vec<_> = (wanted.iter().zip(&lines).zip(city_labels::pins(&anchors, [w, h], &taken)))
            .filter_map(|((d, line), r)| Some((d, line, r?)))
            .collect();
        // Every beam under every name: a later beam never crosses an earlier name.
        for (d, _, r) in &placed {
            let foot = bounds.origin + point(px(d.at[0] * w), px(d.at[1] * h));
            let end = bounds.origin + point(px(r[0] + r[2] / 2.), px(r[1] + r[3]));
            let (read, comments) = of(d);
            let strength = if read { 0.6 * READ } else { 0.6 };
            paint_beam(
                window,
                foot,
                end,
                Hsla::from(rgb(crate::look::change(d.status))).opacity(strength),
                1.,
                0.,
                false,
            );
            pin_marks[0] += usize::from(read);
            pin_marks[1] += comments;
        }
        named_pins = placed.iter().filter_map(|(d, ..)| d.members.first().copied()).collect();
        pin_labels = placed.into_iter().map(|(_, line, r)| (line.clone(), r)).collect();
    }
    // Each lit building's beam, steady and thin in its task's colour (a hovered one's over it).
    let sub_boxes: Vec<Vec<Option<usize>>> =
        (floating.iter()).map(|a| a.subs.iter().map(|sub| block_of(made, sub.at.as_deref()?)).collect()).collect();
    // Those whose discs surely have room: near an edge one may be left out, and the beam stays.
    let roomy = |i: usize| {
        let inner = bounds.dilate(px(-2. * ICON));
        made.scene.agent_tip(i).and_then(to_window).is_some_and(|at| inner.contains(&at))
    };
    let lit_by_sub: HashSet<usize> = (floating.iter().zip(&sub_boxes))
        .filter(|(a, _)| a.at.as_deref().and_then(|id| block_of(made, id)).is_none_or(roomy))
        .flat_map(|(_, boxes)| boxes.iter().flatten().copied().filter(|i| roomy(*i)))
        .collect();
    let at_work: HashSet<usize> = running.iter().filter_map(|id| block_of(made, id)).collect();
    let mut lit_beams = Vec::new();
    for (i, block) in made.scene.blocks.iter().enumerate().filter(|(i, _)| made.scene.is_shown(*i)) {
        // A lit file's, or a closed folder's standing for one (not one glowing for a change).
        let colour = match (block.kind, made.scene.glows(i)) {
            (Kind::Lit(colour), _) => colour,
            (_, Some(colour)) if !ottospace_core::review::change_colour(colour) => colour,
            _ => continue,
        };
        // An agent's place or a sub-agent's: its disc's light is there.
        if made.scene.perched.iter().any(|(at, _)| *at == i) || lit_by_sub.contains(&i) {
            continue;
        }
        // One its agent has left, still lit a while: a beam here would read as another agent.
        if !at_work.contains(&i) {
            continue;
        }
        let Some((foot, end)) = beam_of(i) else { continue };
        // Under the hints as its agent's icon is: its dot stays where the icon stands.
        if let Some((end, _)) = fit_beam(foot, end, None, bounds, Bounds::default()) {
            paint_beam(window, foot, end, Hsla::from(rgb(crate::look::by_day(colour))).opacity(0.85), 1., 2., false);
            lit_beams.push([foot.x, foot.y, end.x, end.y].map(f32::from));
        }
    }
    // A review list's cursor: its file's beam, in its change's colour, from its own footprint (its
    // dot's place, also inside a closed box), as high as the box standing for it; a removed
    // file's from its folder's middle.
    let mut cursor_beam = None;
    // A file that shares a folder's name has `/` after its id (`atlas::repo`).
    // With `change_dots` off, or its base out of sight, on the box standing for it, as before.
    let based = cursor.filter(|_| made.key.dots).and_then(|id| {
        let (b, status, top) = match cursor_member(made, id)? {
            lod::Member::File(i) => {
                let (_, top) = made.scene.beam_at(shown_for(made, i)?, made.scene.beam_height())?;
                (*made.scene.blocks.get(i)?, made.scene.changes.get(i).copied().flatten(), top[1])
            }
            lod::Member::Removed(k) => {
                let b = made.tree.removed_ground(&made.scene, k)?;
                (b, Some(ottospace_core::review::Status::Removed), b.min[1] + made.scene.beam_height())
            }
        };
        let middle = |y: f32| [(b.min[0] + b.max[0]) / 2., y, (b.min[2] + b.max[2]) / 2.];
        let foot = to_window(middle(b.min[1]))?;
        let (end, _) = fit_beam(foot, to_window(middle(top))?, None, bounds, Bounds::default())?;
        Some((foot, end, status))
    });
    let roofed = || {
        let i = cursor.and_then(|id| block_of(made, id).or_else(|| block_of(made, &format!("{id}/"))))?;
        let (foot, end) = beam_of(i)?;
        let (end, _) = fit_beam(foot, end, None, bounds, Bounds::default())?;
        Some((foot, end, made.scene.changes.get(i).copied().flatten()))
    };
    if let Some((foot, end, status)) = based.or_else(roofed) {
        let colour = status.map_or(crate::look::hex(theme::TEXT), crate::look::change);
        paint_beam(window, foot, end, Hsla::from(rgb(colour)), 1.5, 3., true);
        cursor_beam = Some([foot.x, foot.y, end.x, end.y].map(f32::from));
    }
    if !rising && !moved {
        // On its way into the map it is drawn at the size it goes to.
        let small = bounds.size.width < px(480.);
        arcs::paint(&mut arcs.borrow_mut(), made, small, bounds, clear, window, cx, &shape);
    }
    let pins = pin_labels.len();
    let layered = !own.is_empty() && !behind && made.key.rise >= 1000;
    // What the layers' names keep clear of: every name drawn. With none on, no sign is looked at.
    let named: Vec<[f32; 4]> = match layered {
        true => (avoid.iter().copied())
            .chain(names.iter().map(|(.., b)| local(*b)))
            .chain(pin_labels.iter().map(|(_, r)| *r))
            .chain(signs())
            .collect(),
        false => Vec::new(),
    };
    for (line, r) in pin_labels {
        let label = Bounds { origin: bounds.origin + point(px(r[0]), px(r[1])), size: gpui::size(px(r[2]), px(r[3])) };
        window.paint_quad(
            fill(label, Hsla::from(rgb(theme::BACKGROUND)).opacity(0.8)).corner_radii(px(theme::RADIUS_MD)),
        );
        let _ = line.paint(label.origin + point(px(4.), px(1.)), px(r[3] - 2.), window, cx);
    }
    // Overlay the existing roofs. A tour never raises a building or invalidates the layout.
    for (n, (path, index)) in markers.iter().enumerate().rev() {
        let Some(place) = made.scene.blocks.get(*index).and_then(|b| b.place).and_then(|i| made.plan.places.get(i))
        else {
            continue;
        };
        if place.id != *path {
            continue;
        }
        let Some(i) = shown_for(made, *index) else { continue };
        let colour = Hsla::from(rgb(theme::identity(Some(n as u8))));
        if let Some(face) = made.scene.outline(i) {
            fill_face(&face.map(|(x, y)| bounds.origin + point(px(x * w), px(y * h))), colour.opacity(0.85), window);
        }
        if let Some((foot, end)) = beam_of(i)
            && let Some((end, _)) = fit_beam(foot, end, None, bounds, Bounds::default())
        {
            paint_beam(window, foot, end, colour, 1.5, 3., true);
        }
    }
    // A review's stop: its number at its building's foot, clear of its name and of an agent's icon, both up its
    // beam.
    let stopped = stop.and_then(|(n, file)| {
        let i = shown_for(made, building_of(made, file)?)?;
        let colour = Hsla::from(rgb(theme::PRIMARY));
        let b = made.scene.blocks[i];
        let foot = to_window([(b.min[0] + b.max[0]) / 2., b.min[1], (b.min[2] + b.max[2]) / 2.])?;
        let line = shape(&n.to_string(), Hsla::from(rgb(theme::BACKGROUND)), theme::TEXT_SM, window);
        let size = gpui::size((line.width + px(10.)).max(px(20.)), px(20.));
        let label = Bounds { origin: foot - point(size.width / 2., size.height / 2.), size };
        if !bounds.contains(&label.origin) || !bounds.contains(&label.bottom_right()) || label.intersects(&clear) {
            return None;
        }
        window.paint_quad(fill(label, colour).corner_radii(px(10.)));
        let _ = line.paint(point(label.center().x - line.width / 2., label.top() + px(2.)), px(16.), window, cx);
        Some(n)
    });
    let (goto_lit, goto_beams, goto_selected) = goto_lights(made, goto, bounds, window);
    let glimmering = glance(&mut glimmer, made, glimpses, bounds, window);
    // The last painted is on top; under the hints, the hints are (an icon there is behind them).
    let pointer = pointer.filter(|at| !clear.dilate(px(CLEAR)).contains(at));
    // The pull requests, under the agents: none behind panes, nor over a city still rising.
    let open = pointer.filter(|at| !was.iter().any(|icon| icon.hit(*at)));
    // Under those, the pins of `config.ts`'s layers.
    let own_pins = match layered {
        true => pins::paint(drawn.places.get(&floor), made, own, open, &named, bounds, window, cx, &shape),
        false => Vec::new(),
    };
    let (pull_icons, pull_name) = match !behind && made.key.rise >= 1000 {
        true => pulls::paint(made, pulls, open, bounds, window, cx, &shape),
        false => Default::default(),
    };
    let live_view = drawn.live_views.get(&floor).filter(|_| live_made).map(|(view, ..)| view);
    let (icons, gliding) = agents(made, floating, &sub_boxes, &was, live_view, bounds, clear, window, cx, &medium);
    let over_icon = pointer.and_then(|at| icons.iter().rev().find(|icon| icon.rect.contains(&at)));
    let hovered_agent = over_icon.map(|icon| icon.key.clone());
    if let Some(icon) = over_icon {
        let title = floating.iter().find(|f| f.key == icon.key).map(Floating::named).unwrap_or_default();
        name_agent(icon.rect, &title, icon.caption, bounds, window, cx, &shape);
    }
    let over_pull = pull_icons.iter().find(|pull| pull.hovered).filter(|_| hovered_agent.is_none());
    if let Some((pull, name)) = over_pull.zip(pull_name) {
        name_agent(pull.rect, &name, None, bounds, window, cx, &shape);
    }
    let over_own = own_pins.iter().find(|dot| dot.hovered()).filter(|_| hovered_agent.is_none() && over_pull.is_none());
    if let Some(dot) = over_own {
        pins::name(own, dot, bounds, window, cx, &shape);
    }
    // Either wins over what is under it.
    let over_pull = over_pull.is_some() || over_own.is_some();
    // A dot under the pointer names its files, over the box under it.
    let over_dot = pointer.and_then(|p| dot_under(&change_dots, p)).filter(|_| hovered_agent.is_none() && !over_pull);
    if let Some((dot, at)) = over_dot.and_then(|k| change_dots.get(k)) {
        let r = px(dot_radius(dot));
        let rect = Bounds::from_corners(point(px(at[0]) - r, px(at[1]) - r), point(px(at[0]) + r, px(at[1]) + r));
        name_agent(rect, &dot_names(made, dot), None, bounds, window, cx, &shape);
    }
    // An icon under the pointer wins over the box under it.
    let hovered = hovered.filter(|_| {
        hovered_agent.is_none()
            && !over_pull
            && over_dot.is_none()
            && !pointer.is_some_and(|p| tiles.iter().any(|t| t.contains(p)))
    });
    // The hovered box's beam fades in, at once under Reduce Motion.
    let since = match (hovered, drawn.places.get(&floor).and_then(|place| place.fading)) {
        (Some(i), Some((was, since))) if was == i => Some((i, since)),
        (Some(i), _) => Some((i, Instant::now())),
        (None, _) => None,
    };
    let shown_for = since.map_or(FADE, |(_, since)| since.elapsed());
    let alpha = if crate::dial::calm() { 1. } else { (shown_for.as_secs_f32() / FADE.as_secs_f32()).min(1.) };
    // A folder's has no beam: none worked out for it.
    let folder = |i: usize| made.scene.blocks.get(i).is_some_and(|b| matches!(b.kind, Kind::Plate(_)));
    let beacon = hovered.and_then(|i| {
        let beam = if folder(i) { None } else { beam_of(i) };
        beacon(made, i, beam, pointer, alpha, bounds, clear, window, cx, &shape)
    });
    // The sky's: a bar of the commits, only with nothing of the city under the pointer.
    let clear_sky = hovered.is_none() && hovered_agent.is_none() && !over_pull && over_dot.is_none();
    let bar = pointer.filter(|p| clear_sky && !moved && bounds.contains(p));
    let bar = bar.and_then(|p| ranges::name_bar(made, p, bounds, clear, window, cx, &shape));
    let fades = beacon.is_some() && alpha < 1.;
    let animating = fades || gliding || glimmering;
    if animating {
        window.request_animation_frame();
    }
    drawn.paints += 1;
    drawn.spin_paints += usize::from(drawn.waits.as_ref().is_some_and(|(of, _)| *of == floor));
    // A live layer's pictures are timed where they are presented (`LiveStats`).
    if let Some((_, waits)) = drawn.waits.as_mut().filter(|(of, _)| new && !live_made && *of == floor) {
        waits.push((wait, asked));
    }
    drawn.beam_frames += u64::from(fades);
    drawn.fade_frames += u64::from(fading_in);
    drawn.rise_frames += u64::from(rising);
    drawn.agent_frames += u64::from(gliding);
    drawn.glimmer_frames += u64::from(glimmering);
    if let Some(made) = drawn.pictures.get_mut(&shown) {
        (made.used, made.painted) = (Instant::now(), true);
    }
    if let Some(place) = drawn.places.get_mut(&floor) {
        (place.tiles, place.bar) = (tiles, bar);
        (place.names, place.beacon, place.shown) = (names, beacon, Some(shown));
        (place.fading, place.lit_beams, place.cursor_beam) = (since, lit_beams, cursor_beam);
        place.stop = stopped;
        (place.change_dots, place.pins, place.pin_keys, place.pin_marks) = (change_dots, pins, named_pins, pin_marks);
        (place.goto_lit, place.goto_beams, place.goto_selected) = (goto_lit, goto_beams, goto_selected);
        (place.fade, place.first_ms, place.fell_back) = (fade, first_ms, false);
        (place.icons, place.hovered_agent, place.glimmer) = (icons, hovered_agent, glimmer);
        (place.pulls, place.own_pins) = (pull_icons, own_pins);
    }
}

/// The box of the atlas place `id` in a picture's scene: a building, or a folder's plinth.
fn block_of(made: &Made, id: &str) -> Option<usize> {
    shown_for(made, box_of(made, id)?)
}

/// The box drawn for box `i`: itself, or the closed box it is inside (`lod`).
fn shown_for(made: &Made, mut i: usize) -> Option<usize> {
    while !made.scene.is_shown(i) {
        i = made.tree.parent(i)?;
    }
    Some(i)
}

/// The box of the atlas place `id`, drawn or not: an effect keeps it, and is drawn on whatever
/// box stands for it then (`shown_for`).
fn box_of(made: &Made, id: &str) -> Option<usize> {
    box_at(made, made.plan.index(id)?)
}

/// `box_of`, of the atlas place at `at`.
fn box_at(made: &Made, at: usize) -> Option<usize> {
    // The folders' boxes (the ground first), then the buildings, each in the places' order (`scene::layout`).
    let folder = |place: usize| made.plan.places[place].group;
    let blocks = &made.scene.blocks;
    let split = blocks.partition_point(|block| block.place.is_none_or(folder));
    let (from, half) = if folder(at) { (0, &blocks[..split]) } else { (split, &blocks[split..]) };
    half.binary_search_by_key(&Some(at), |block| block.place).ok().map(|i| from + i)
}

/// The box of the file `file`, never of a folder that stands where it was: one that shares a folder's name has
/// `/` after its id (`atlas::repo`).
fn building_of(made: &Made, file: &str) -> Option<usize> {
    box_at(made, file_at(&made.plan, file)?)
}

/// `building_of`, its place in the plan.
fn file_at(plan: &Atlas, file: &str) -> Option<usize> {
    let ids = [file, &format!("{file}/")].map(|id| plan.index(id));
    ids.into_iter().flatten().find(|at| !plan.places[*at].group)
}

/// The agents' reads and searches (`Glimpse`), each played once, on the picture as it is (no
/// render): a read flashes its building's top; a search sweeps a band of light across what it
/// covers (its folders' plinths, the whole ground when unscoped), and the files its result names
/// stay lit a moment. Glimpses `TOGETHER` play as one; one sweep at a time; none under Reduce
/// Motion. Returns whether one still plays.
fn glance(g: &mut Glimmer, made: &Made, glimpses: &[Glimpse], bounds: Bounds<Pixels>, window: &mut Window) -> bool {
    let (now, calm) = (Instant::now(), crate::dial::calm());
    // A folder with no plinth of its own (its one child stands for it): its buildings'.
    let blocks_of = |path: &str| -> Vec<usize> {
        let one = box_of(made, path);
        let under = |id: &str| id.strip_prefix(path).is_some_and(|rest| rest.starts_with('/'));
        let inside = (made.plan.places.iter().filter(|place| !place.group && under(&place.id)))
            .filter_map(|place| box_of(made, &place.id));
        one.map_or_else(|| inside.collect(), |one| vec![one])
    };
    g.effects.retain(|e| now.checked_duration_since(e.since).is_none_or(|d| d < e.play.length()));
    for glimpse in glimpses {
        let search = if glimpse.search { Play::Sweep } else { Play::Flash };
        let whole = glimpse.search && glimpse.scope.is_empty();
        let found = format!("{}#found", glimpse.id);
        for (key, play, paths, whole) in
            [(glimpse.id.clone(), search, &glimpse.scope, whole), (found, Play::Found, &glimpse.found, false)]
        {
            // A result not known yet is not played yet.
            if play == Play::Found && paths.is_empty() {
                continue;
            }
            if !g.see(key) || !g.began || calm {
                continue;
            }
            // A result names files: its paths exactly (a folder's buildings only for a scope).
            let mut blocks: Vec<usize> = match play {
                Play::Found => paths.iter().filter_map(|path| box_of(made, path)).collect(),
                _ => paths.iter().flat_map(|path| blocks_of(path)).collect(),
            };
            blocks.sort_unstable();
            blocks.dedup();
            if blocks.is_empty() && !whole {
                continue;
            }
            let colour = theme::identity(glimpse.colour);
            // One ripple: the same play, in the same colour, begun `TOGETHER` ago at most.
            let together = |e: &Effect| {
                e.play == play
                    && e.colour == colour
                    && now.checked_duration_since(e.since).is_some_and(|d| d < TOGETHER)
            };
            if let Some(e) = g.effects.iter_mut().find(|e| together(e)) {
                e.blocks.extend(blocks);
                e.blocks.sort_unstable();
                e.blocks.dedup();
                e.whole |= whole;
                continue;
            }
            // One sweep at a time: the next begins as the last ends (at most one waits).
            let last = g.effects.iter().filter(|e| e.play == Play::Sweep).map(|e| e.since + SWEEP).max();
            let since = if play == Play::Sweep { last.map_or(now, |end| end.max(now)) } else { now };
            if play == Play::Sweep && g.effects.iter().filter(|e| e.play == Play::Sweep).count() >= 2 {
                continue;
            }
            g.effects.push(Effect { play, blocks, whole, colour, since });
        }
    }
    g.began = true;
    // Reduce Motion turned on mid-play: nothing more plays.
    if calm {
        g.effects.clear();
    }
    let Some(camera) = made.scene.camera else { return false };
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let at = |(x, y): (f32, f32)| bounds.origin + point(px(x * w), px(y * h));
    let face = |i: usize| made.scene.outline(i).map(|corners| corners.map(at));
    let ground = || {
        let b = made.scene.blocks.iter().find(|b| b.kind == Kind::Ground)?;
        let corners =
            [[b.min[0], 0., b.min[2]], [b.max[0], 0., b.min[2]], [b.max[0], 0., b.max[2]], [b.min[0], 0., b.max[2]]];
        let [a, b, c, d] = corners.map(|p| camera.project(p).map(at));
        Some([a?, b?, c?, d?])
    };
    // A found file's light: full, then fading over its last 40%.
    let fading = |t: f32| 1. - ((t - 0.6) / 0.4).clamp(0., 1.);
    let to_window = |p: [f32; 3]| camera.project(p).map(at);
    for e in &g.effects {
        // A sweep waiting its turn draws nothing yet.
        let Some(run) = now.checked_duration_since(e.since) else { continue };
        let t = (run.as_secs_f32() / e.play.length().as_secs_f32()).min(1.);
        let colour = Hsla::from(rgb(e.colour));
        // Each on the box drawn for it now: a file inside a closed folder lights that folder.
        let mut drawn: Vec<usize> = e.blocks.iter().filter_map(|i| shown_for(made, *i)).collect();
        drawn.sort_unstable();
        drawn.dedup();
        let faces = drawn.iter().filter_map(|i| face(*i)).chain(ground().filter(|_| e.whole));
        for f in faces {
            match e.play {
                Play::Flash => fill_face(&f, colour.opacity(0.6 * (1. - t)), window),
                Play::Found => fill_face(&f, colour.opacity(0.45 * fading(t)), window),
                // A band across the face, from one side to the other, brightest midway.
                Play::Sweep => {
                    let (s0, s1) = ((t * 1.2 - 0.2).clamp(0., 1.), (t * 1.2).clamp(0., 1.));
                    let lerp = |p: Point<Pixels>, q: Point<Pixels>, s: f32| p + (q - p) * s;
                    let band = [lerp(f[0], f[1], s0), lerp(f[0], f[1], s1), lerp(f[3], f[2], s1), lerp(f[3], f[2], s0)];
                    fill_face(&band, colour.opacity(0.4 * (t * std::f32::consts::PI).sin()), window);
                }
            }
        }
        // A found file's top alone is a few pixels at most zooms: it gets a lit file's steady beam.
        if e.play == Play::Found {
            // Buildings only: a lit one has its beam already, a folder none.
            let building = |i: usize| made.scene.blocks.get(i).is_some_and(|b| b.kind == Kind::Building);
            for &i in drawn.iter().filter(|i| building(**i)) {
                let Some((foot, end)) = made.scene.beam(i) else { continue };
                let (Some(foot), Some(end)) = (to_window(foot), to_window(end)) else { continue };
                if let Some((end, _)) = fit_beam(foot, end, None, bounds, Bounds::default()) {
                    paint_beam(window, foot, end, colour.opacity(0.85 * fading(t)), 1., 2., false);
                }
            }
        }
    }
    !g.effects.is_empty()
}

/// Four corners (window points), filled: a box's top face.
fn fill_face(face: &[Point<Pixels>; 4], colour: Hsla, window: &mut Window) {
    let mut path = PathBuilder::fill();
    path.move_to(face[0]);
    for corner in &face[1..] {
        path.line_to(*corner);
    }
    path.close();
    crate::dial::stroke(window, path, colour);
}

/// Go-to's matches (`city_goto`): a found file's light (its top filled, its beam), steady while
/// ⌘P lists them, in the palette's colour; the highlighted one brighter. How many boxes are lit
/// (a closed folder stands for its files), and their beams as drawn.
fn goto_lights(
    made: &Made,
    (files, selected): (&[String], Option<&str>),
    bounds: Bounds<Pixels>,
    window: &mut Window,
) -> (usize, Vec<[f32; 4]>, Option<[f32; 4]>) {
    let (mut beams, mut chosen) = (Vec::new(), None);
    let Some(camera) = made.scene.camera.filter(|_| !files.is_empty()) else { return (0, beams, chosen) };
    // One pass over the files, not one a match: a file that shares a folder's name has `/` after its id.
    let wanted: HashSet<&str> = files.iter().map(String::as_str).chain(selected).collect();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for (i, place) in made.plan.places.iter().enumerate().filter(|(_, place)| !place.group) {
        let id = place.id.strip_suffix('/').unwrap_or(&place.id);
        if wanted.contains(id) {
            at.entry(id).or_insert(i);
        }
    }
    let boxes: HashMap<usize, usize> =
        (made.scene.blocks.iter().enumerate()).filter_map(|(i, b)| Some((b.place?, i))).collect();
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let to_window = |(x, y): (f32, f32)| bounds.origin + point(px(x * w), px(y * h));
    let colour = Hsla::from(rgb(theme::COMMAND));
    let selected = selected.and_then(|id| at.get(id)).and_then(|p| boxes.get(p)).and_then(|i| shown_for(made, *i));
    let mut drawn: Vec<usize> = (files.iter().filter_map(|id| at.get(id.as_str())))
        .filter_map(|p| shown_for(made, *boxes.get(p)?))
        .chain(selected)
        .collect();
    drawn.sort_unstable();
    drawn.dedup();
    let height = made.scene.beam_height();
    for &i in &drawn {
        let bright = Some(i) == selected;
        if let Some(face) = made.scene.outline(i).map(|corners| corners.map(to_window)) {
            fill_face(&face, colour.opacity(if bright { 0.75 } else { 0.45 }), window);
        }
        // Buildings only: a closed folder standing for one has no beam.
        let building = matches!(made.scene.blocks[i].kind, Kind::Building | Kind::Lit(_));
        let Some((foot, end)) = made.scene.beam_at(i, height).filter(|_| building) else { continue };
        let (Some(foot), Some(end)) = (camera.project(foot).map(to_window), camera.project(end).map(to_window)) else {
            continue;
        };
        let Some((end, _)) = fit_beam(foot, end, None, bounds, Bounds::default()) else { continue };
        let beam = [foot.x, foot.y, end.x, end.y].map(f32::from);
        if bright {
            paint_beam(window, foot, end, colour, 1.5, 3., true);
            chosen = Some(beam);
        } else {
            paint_beam(window, foot, end, colour.opacity(0.85), 1., 2., false);
        }
        beams.push(beam);
    }
    (drawn.len(), beams, chosen)
}

/// A change dot's radius (points), by its lines changed on a log scale: 1 line 3, 40 about
/// 6.5, a thousand 9.
fn dot_radius(dot: &lod::Dot) -> f32 {
    (2.5 + 1.1 * (1. + dot.lines as f32).ln()).clamp(3., 9.)
}

/// The dot (index into `dots`, window points) under `at`: the nearest within its reach, 10 points
/// at the least (the last drawn on a tie).
fn dot_under(dots: &[(lod::Dot, [f32; 2])], at: Point<Pixels>) -> Option<usize> {
    let (x, y) = (f32::from(at.x), f32::from(at.y));
    let reach = |d: &lod::Dot| (dot_radius(d) + 6.).max(10.);
    let far = |p: &[f32; 2]| (x - p[0]).powi(2) + (y - p[1]).powi(2);
    (dots.iter().enumerate())
        .filter(|(_, (d, p))| far(p) <= reach(d).powi(2))
        .min_by(|(i, (_, a)), (j, (_, b))| far(a).total_cmp(&far(b)).then(j.cmp(i)))
        .map(|(i, _)| i)
}

/// The changed file a review list's row names: a removed one first (a folder may now stand where
/// it was), else its box (a file sharing a folder's name has `/` after its id, `atlas::repo`).
fn cursor_member(made: &Made, id: &str) -> Option<lod::Member> {
    let removed = (0..).map_while(|k| made.tree.removed_path(k).map(|p| (k, p))).find(|(_, p)| *p == id);
    (removed.map(|(k, _)| lod::Member::Removed(k)))
        .or_else(|| box_of(made, id).or_else(|| box_of(made, &format!("{id}/"))).map(lod::Member::File))
}

/// A dot's file's path from the checkout's top.
fn member_path(made: &Made, m: lod::Member) -> Option<&str> {
    match m {
        lod::Member::File(i) => (made.scene.blocks.get(i).and_then(|b| b.place))
            .and_then(|p| made.plan.places.get(p))
            .map(|p| p.id.trim_end_matches('/')),
        lod::Member::Removed(k) => made.tree.removed_path(k),
    }
}

/// A changed file's name as its pin says it: `✓ store.rs  2 comments`.
fn pin_text(name: &str, (read, comments): (bool, usize)) -> String {
    let tick = if read { "✓ " } else { "" };
    match comments {
        0 => format!("{tick}{name}"),
        n => format!("{tick}{name}  {}", ottospace_core::model::pr_post::counted(n)),
    }
}

/// What a dot stands for: one file's path, else how many and their names, strongest first.
fn dot_names(made: &Made, dot: &lod::Dot) -> String {
    let name = |m: &lod::Member| {
        let path = member_path(made, *m)?;
        Some(if matches!(m, lod::Member::Removed(_)) { format!("deleted {path}") } else { path.to_string() })
    };
    let names: Vec<String> = dot.members.iter().filter_map(name).collect();
    match &names[..] {
        [one] => one.clone(),
        _ => {
            let short: Vec<&str> = names.iter().map(|n| n.rsplit('/').next().unwrap_or(n)).collect();
            // Two `index.ts`: their paths, so each is told apart.
            let same = short.iter().enumerate().any(|(i, a)| short[..i].contains(a));
            let shown: Vec<&str> = if same { names.iter().map(String::as_str).collect() } else { short };
            format!("{} files: {}", names.len(), shown.join(", "))
        }
    }
}

/// The hovered icon's name: its task's title beside it, right of it or else left, on a backing; past
/// its call's line (`caption`), above it where neither side has room.
fn name_agent(
    icon: Bounds<Pixels>,
    title: &str,
    caption: Option<Bounds<Pixels>>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut gpui::App,
    shape: &dyn Fn(&str, Hsla, f32, &mut Window) -> gpui::ShapedLine,
) {
    let title: String = title.chars().map(|c| if c.is_control() { ' ' } else { c }).take(NAMED).collect();
    let line = shape(&title, Hsla::from(rgb(theme::TEXT)), theme::TEXT_XS, window);
    let size = gpui::size(line.width + px(12.), px(18.));
    let y = icon.center().y - size.height / 2.;
    let right = Bounds { origin: point(icon.right() + px(BESIDE / 2.), y), size };
    let left = Bounds { origin: point(icon.left() - px(BESIDE / 2.) - size.width, y), size };
    let clear = |at: &Bounds<Pixels>| caption.is_none_or(|line| !line.intersects(at));
    let above = Bounds { origin: point(icon.center().x - size.width / 2., icon.top() - size.height - px(4.)), size };
    let label = match bounds.contains(&right.bottom_right()) && clear(&right) {
        true => right,
        false if clear(&left) && (caption.is_none() || bounds.contains(&left.origin)) => left,
        false => above,
    };
    window.paint_quad(fill(label, Hsla::from(rgb(theme::BACKGROUND)).opacity(0.8)).corner_radii(px(theme::RADIUS_MD)));
    let _ = line.paint(label.origin + point(px(6.), px(2.)), px(14.), window, cx);
}

/// What an icon stands at, whatever the camera: its file, the box drawn for it (none: a row), and its
/// place there: how far down the beam (at no file: why it floats where it does), how far aside, of how many.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    of: Option<String>,
    on: Option<String>,
    place: (usize, i32, usize),
}

/// An icon's glide: the spot it goes to, how far off it began, when and for how long, and where it
/// was last drawn.
#[derive(Clone)]
struct Glided {
    spot: Spot,
    off: Point<Pixels>,
    since: Instant,
    over: Duration,
    shown: Point<Pixels>,
    /// It goes to another place, not aside at its own.
    far: bool,
    /// How far its cone is open: shut on the way to another place (its light would sweep the city), a
    /// thin line to that roof in its stead.
    open: f32,
}

/// Where an icon is drawn now, gliding to `to` from where it was (`was`), at once under Reduce
/// Motion. Only another spot starts a glide: `to` moved by the camera takes the icon with it. One
/// moved to another place at its box on the way there still ends when it would have. A folder's box
/// opened or closed by the zoom is no move to another place: its file is the same.
fn glide(was: Option<&Glided>, spot: Spot, to: Point<Pixels>, now: Instant, calm: bool) -> Glided {
    let none = point(px(0.), px(0.));
    let (off, since, over, far) = match was {
        Some(was) if was.spot == spot => (was.off, was.since, was.over, was.far),
        Some(was) => {
            let left = (was.since + was.over).saturating_duration_since(now);
            let same = was.spot.on == spot.on || (spot.of.is_some() && was.spot.of == spot.of);
            let off = was.shown - to;
            let way = Duration::from_millis(240 + (0.4 * off.magnitude()) as u64).clamp(GLIDE, GLIDE_MOST);
            let on_the_way = same && !left.is_zero();
            (off, now, if on_the_way { left } else { way }, !same || on_the_way && was.far)
        }
        None => (none, now, Duration::ZERO, false),
    };
    let gone = now.duration_since(since);
    if calm || gone >= over {
        return Glided { spot, off: none, since, over, shown: to, far, open: 1. };
    }
    // On its way to the same place still: never shut again by a step aside there.
    let least = was.filter(|was| was.far && was.spot.on == spot.on).map_or(0., |was| was.open);
    let smooth = |t: f32| t * t * (3. - 2. * t);
    let t = gone.as_secs_f32() / over.as_secs_f32();
    let open = if far { smooth(((t - LANDS) / (1. - LANDS)).clamp(0., 1.)).max(least) } else { 1. };
    Glided { spot, off, since, over, shown: to + off * (1. - smooth(t)), far, open }
}

/// `at`, moved so an icon of `side` there is all inside `bounds` (a camera moved while it glides).
fn within(at: Point<Pixels>, bounds: Bounds<Pixels>, side: gpui::Size<Pixels>) -> Point<Pixels> {
    let half = point(side.width / 2., side.height / 2.);
    at.max(&(bounds.origin + half)).min(&(bounds.bottom_right() - half))
}

/// An agent's title with the worktree it works in: `fix the login · fix-login`. A long title is cut for
/// the worktree, never the other way round.
fn in_tree(title: &str, tree: &str) -> String {
    let tree = ottospace_core::ax::truncate(tree, NAMED / 2);
    let room = NAMED - tree.chars().count() - 4;
    format!("{} · {tree}", ottospace_core::ax::truncate(title, room))
}

/// From one icon of a fan of `n` to the next, in a picture `wide` across: all of them inside it.
fn fan_step(n: usize, wide: f32) -> f32 {
    let room = (wide - 2. - ICON) / (n.max(2) - 1) as f32;
    room.clamp(1., ICON + FAN_GAP)
}

/// The room an agent's sub-agents' row takes under its icon, when it has one.
fn row_below(agent: &Floating) -> Pixels {
    if agent.subagents > 0 || !agent.subs.is_empty() { px(4. + SUB_ICON) } else { px(0.) }
}

/// Each agent's icon (`Scene::marks`): over the building it is at, a cone of
/// its colour from the icon down onto the building's top; fanned beside others there; at no file,
/// hovering just over the highest roof in the picture, with no cone, at the top edge if the hints would cover it.
/// Lowered along the beam until inside the picture, else not drawn. One at a file is never moved for the hints:
/// they are drawn over it, so an icon stays where its work is whether they show or not. One that moves glides there (at once under Reduce Motion).
/// A busy agent pulses (none under Reduce Motion): the pool on its building, or at no file a
/// halo round its icon, swelling and fading once every `PULSE`.
/// A running call draws round it: a shell line's beam, a network or MCP call's antenna.
/// Returns the icons drawn, whether one still glides, whether one pulses, and whether a call's
/// beam or antenna moves.
fn agents(
    made: &Made,
    floating: &[Floating],
    sub_boxes: &[Vec<Option<usize>>],
    was: &[Icon],
    live: Option<&ottospace_mac::live_layer::LiveLayer>,
    bounds: Bounds<Pixels>,
    hints: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut gpui::App,
    shape: &dyn Fn(&str, Hsla, f32, &mut Window) -> gpui::ShapedLine,
) -> (Vec<Icon>, bool) {
    let Some(camera) = made.scene.camera else { return (Vec::new(), false) };
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let to_window = |p: [f32; 3]| camera.project(p).map(|(x, y)| bounds.origin + point(px(x * w), px(y * h)));
    let on = |agent: &Floating| block_of(made, agent.at.as_deref()?);
    // One whose work is over gives its roof to one at work there.
    let taken: HashSet<usize> = floating.iter().filter(|a| !a.over).filter_map(on).collect();
    let stays = |agent: &Floating| !agent.over || on(agent).is_some_and(|i| !taken.contains(&i));
    let shown: Vec<(&Floating, &Vec<Option<usize>>)> =
        floating.iter().zip(sub_boxes).filter(|(agent, _)| stays(agent)).collect();
    let boxes: Vec<Option<usize>> = shown.iter().map(|(agent, _)| on(agent)).collect();
    let (calm, now) = (crate::dial::calm(), Instant::now());
    let side = gpui::size(px(ICON), px(ICON));
    let mut gliding = false;
    let mut icons = Vec::new();
    // Each agent's motions: under the window on the live layer, which plays them with no frame here.
    let mut moves = Vec::new();
    // With no live layer the window paints the marks, still.
    let still = calm || live.is_none();
    let marks = made.scene.marks(&boxes);
    // How far aside of its place an icon in a fan stands: closer, one over the next, where a row of many
    // would run out of the picture.
    let aside = |(k, n): (usize, usize)| point(px((k as f32 - (n as f32 - 1.) / 2.) * fan_step(n, w)), px(0.));
    // An icon's own box at `at`, its sub-agents' row under it in it (its height alone for one in a fan).
    let room = |agent: &Floating, blocks: &[Option<usize>], fan: (usize, usize), at: Point<Pixels>| {
        let row = blocks.iter().filter(|b| b.is_none() && fan.1 == 1).count().min(SUBS) as f32;
        let wide = px(ICON.max(row * (SUB_ICON + SUB_GAP)));
        let origin = at + aside(fan) - point(wide / 2., px(ICON / 2.));
        Bounds::new(origin, gpui::size(wide, px(ICON) + row_below(agent)))
    };
    let (at_files, at_none): (Vec<_>, Vec<_>) = shown.iter().zip(&marks).partition(|(_, mark)| mark.over.is_some());
    // Where those at no file float: just over the highest roof in the picture and the agents at files; at
    // the picture's top edge where the hints would cover them, or with no roof in it. And why there (`Spot`).
    let hover = at_none.first().and_then(|(_, mark)| {
        let end = to_window(mark.at)?;
        let own = at_none.iter().map(|((agent, blocks), mark)| room(agent, blocks, mark.fan, end));
        let own = own.reduce(|a, b| a.union(&b))?;
        // The whole fan inside the picture's sides (a city panned aside), if it has the room.
        let half = own.size.width / 2.;
        let (left, right) = (bounds.left() + half + px(1.), bounds.right() - half - px(1.));
        let x = if left <= right { end.x.clamp(left, right) } else { end.x };
        // Room above it for its station's dot and a network call's waves (`rise`).
        let edge = bounds.top() + px(WAVES + 2.);
        let taken = at_files.iter().filter_map(|((agent, blocks), mark)| {
            Some(room(agent, blocks, mark.fan, to_window(mark.at)?).dilate(px(FAN_GAP)))
        });
        let taken: Vec<Bounds<Pixels>> = taken.collect();
        let high = own.size.height;
        let at = |top: Pixels| Bounds::new(point(x - half, top), own.size);
        let mut top = made.scene.roofline().map_or(edge, |y| bounds.top() + px(y * h - HOVER_GAP) - high);
        let mut over = 0;
        while let Some(icon) = taken.iter().find(|icon| icon.intersects(&at(top))) {
            (top, over) = (icon.top() - high - px(1.), 1);
        }
        let top = top.min(bounds.bottom() - high - px(1.)).max(edge);
        let covered = hints.intersects(&at(top));
        let top = if covered { edge } else { top };
        // Its row come or gone, an agent come under it: a glide there, not a jump.
        let why = usize::from(high > px(ICON)) + 2 * over + 4 * usize::from(covered);
        Some((point(x, top + px(ICON / 2.)), why))
    });
    // The place id of the box drawn: a layout made again numbers its blocks anew.
    let stands_on = |i: usize| Some(made.plan.places.get(made.scene.blocks.get(i)?.place?)?.id.clone());
    // A ring this wide on a box's top (its glowing slab's or page's, if it has one), and its middle.
    let on_roof = |i: usize, wide: f32| {
        let b = made.scene.blocks.get(i)?;
        let slab = made.scene.perched.iter().any(|(at, _)| *at == i) || made.scene.page(i).is_some();
        let c = [b.top()[0], if slab { crate::city_gpu::roof_top(b) } else { b.max[1] }, b.top()[2]];
        Some((to_window(c)?, roof_ring(c, (b.max[0] - b.min[0]).max(b.max[2] - b.min[2]), wide, &to_window)?))
    };
    // A roof's rows: how many are green and red, and each one's top in the window. None under
    // its file's own lines (`Key::open`).
    let rows_on = |i: usize| {
        let rows = crate::city_gpu::row_blocks(&made.scene, i).filter(|_| made.scene.opened(i) <= 0.)?;
        let count = |of| rows.iter().filter(|(_, is)| *is == of).count();
        let counts = [Status::Added, Status::Removed].map(|of| count(Some(of)));
        let top = |b: &Block| {
            let ([x0, _, z0], [x1, y, z1]) = (b.min, b.max);
            let [p, q, r, s] = [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]].map(to_window);
            Some([p?, q?, r?, s?])
        };
        let faces: Option<Vec<_>> = rows.iter().map(|(b, _)| top(b)).collect();
        Some((counts, faces?))
    };
    let paged = |i: Option<usize>| i.is_some_and(|i| made.scene.page(i).is_some());
    // Every disc over every light: painted once all are placed. Under them the lights' dots, then the glows,
    // all after the last path: a quad between paths splits gpui's batch, each a pass over the whole window.
    let mut dots: Vec<(f32, Point<Pixels>, Hsla)> = Vec::new();
    let mut glows: Vec<(Bounds<Pixels>, Hsla)> = Vec::new();
    let mut discs: Vec<Box<dyn FnOnce(&mut Window, &mut gpui::App) + '_>> = Vec::new();
    // Each icon's line to write, and where its sub-agents' row ends.
    let mut lines: Vec<(usize, &Floating, &str, Pixels)> = Vec::new();
    // Sub-agents already put beside each building: the next goes past them.
    let mut beside: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for ((agent, blocks), mark) in shown.iter().copied().zip(&marks) {
        let Some(end) = to_window(mark.at) else { continue };
        let block = mark.over.and_then(|i| made.scene.blocks.get(i));
        let foot = block.and_then(|block| to_window(block.top()));
        let offset = aside(mark.fan);
        let below = row_below(agent);
        let fits = |at: Point<Pixels>| {
            let rect = Bounds::centered_at(at, side);
            let rect = Bounds { size: gpui::size(rect.size.width, rect.size.height + below), ..rect };
            (bounds.contains(&rect.origin) && bounds.contains(&rect.bottom_right())).then_some(at)
        };
        let to = match foot {
            // Down its beam while it is off the picture.
            Some(f) => (0..4).find_map(|n| Some((n, fits(f + (end - f) * (1. - 0.25 * n as f32) + offset)?))),
            None => hover.and_then(|(at, why)| Some((why, fits(at + offset)?))),
        };
        let Some((down, to)) = to else { continue };
        let before = was.iter().find(|icon| icon.key == agent.key);
        let on = mark.over.filter(|_| foot.is_some()).and_then(stands_on);
        let spot = Spot { of: agent.at.clone(), on, place: (down, f32::from(offset.x) as i32, mark.fan.1) };
        let mut glided = glide(before.map(|icon| &icon.glided), spot, to, now, calm);
        glided.shown = within(glided.shown, bounds, side);
        gliding |= glided.shown != to;
        // On the pixel grid: its ring as sharp all round, its letters still in it.
        let shown = on_grid(glided.shown, window);
        let rect = Bounds::centered_at(shown, side);
        let colour = Hsla::from(rgb(agent.colour));
        // Its glowing roof is in the picture (`city_gpu::perches`).
        let mut motion =
            motions::Marks { out: &mut moves, key: format!("{:?}", agent.key), calm: still, origin: bounds.origin };
        // Its light on its roof, amber when it needs the person.
        let lit = Hsla::from(rgb(agent.light()));
        // A faint line to each file it touched (one whose work is over: to its own too), under every light.
        let mut ends: Vec<usize> = agent.trail.iter().filter_map(|id| block_of(made, id)).collect();
        ends.sort_unstable();
        ends.dedup();
        ends.retain(|i| agent.over || Some(*i) != mark.over);
        let ends = ends.into_iter().filter_map(|i| to_window(made.scene.blocks[i].top()));
        let ends: Vec<Point<Pixels>> = ends.filter(|end| bounds.contains(end)).collect();
        let faint = colour.opacity(if agent.over { TRAIL * OVER } else { TRAIL });
        let mut lines_out = PathBuilder::stroke(px(1.));
        for end in &ends {
            lines_out.move_to(shown);
            lines_out.line_to(*end);
            crate::dial::disc(window, *end, 2.5, faint);
        }
        if !ends.is_empty() {
            crate::dial::stroke(window, lines_out, faint);
        }
        let page = paged(mark.over);
        let wide = if page { POOL } else { RING };
        let light = mark.over.filter(|_| !agent.over).and_then(|i| on_roof(i, wide));
        // A shell's in its agent's: over a city amber says only that one needs you.
        let hue = move |station| match station {
            Station::Shell => colour,
            station => Hsla::from(rgb(theme::station(station))),
        };
        let effect = match agent.station.filter(|_| !agent.needs) {
            Some(Station::Shell) => {
                let roof = light.as_ref().map(|(roof, _)| *roof).or(foot);
                let to = roof.or_else(|| to_window([mark.at[0], 0., mark.at[2]]));
                let ends = to.and_then(|to| Some((rim(shown, ICON / 2., to)?, to)));
                ends.is_some_and(|(from, to)| motion.beam(from, to, hue(Station::Shell))).then_some(Around::Beam)
            }
            Some(station @ (Station::Network | Station::Mcp)) => {
                motion.waves(point(shown.x, rect.top()), hue(station));
                Some(Around::Antenna)
            }
            _ => None,
        };
        if let Some((roof, pool)) = &light {
            let open = glided.open * if agent.rests { RESTS } else { 1. };
            // One that needs the person has its radar's ring.
            shine(window, shown, ICON / 2., (*roof, pool), lit, open, !page && !agent.needs);
            // Faint while a shell line's drop falls down it, under the window: the drop is what shows.
            let falls = effect == Some(Around::Beam) && !still;
            axis(window, shown, ICON / 2., *roof, lit.opacity(if falls { FALLS } else { 1. }), open);
            if !page {
                dots.push((ICON / 2., *roof, lit.opacity(open)));
            }
        }
        // Just answered: its building lit once, a ring widening off its roof.
        if let Some(t) = agent.glow
            && let Some((roof, pool)) = mark.over.and_then(|i| on_roof(i, POOL + t))
        {
            let mut path = PathBuilder::fill();
            path.add_polygon(&pool.iter().map(|p| roof + point(px(p[0]), px(p[1]))).collect::<Vec<_>>(), true);
            if let Ok(path) = path.build() {
                window.paint_path(path, colour.opacity(0.6 * (1. - t)));
            }
        }
        // One motion at a time. One that needs the person: its radar alone, flat on its roof (round its
        // icon at none).
        if agent.needs {
            let (at, ring) = mark.over.and_then(|i| on_roof(i, RING)).unwrap_or_else(|| (shown, motions::round(RING)));
            motion.radar(at, ring, lit);
        }
        // Else its call's, in its station's colour as on the dial; else what it does between calls; else
        // that it is busy.
        let ink = Hsla::from(rgb(theme::TEXT));
        let rows = mark.over.filter(|_| agent.work.is_some()).and_then(&rows_on);
        match (effect, agent.mood) {
            (Some(_), _) => {}
            _ if agent.needs => {}
            // Its file read, row by row; not over another's edit of it.
            _ if let (Some(Work::Read { now: true }), Some(([0, 0], faces))) = (agent.work, &rows) => {
                motion.reads("", faces, ink)
            }
            (_, Some(Mood::Thinking)) => motion.thinks(point(shown.x, rect.top() - px(6.)), ink),
            (_, Some(Mood::Talking)) => motion.talks(point(rect.right() + px(3.), rect.top() - px(2.)), ink),
            (_, Some(Mood::Sent)) => motion.sent(shown, ICON, colour, agent.sent_at.unwrap_or(0)),
            // Not on its way: played by the live layer, the ring would trail the disc.
            _ if agent.busy && glided.open >= 1. => motion.busy(shown, ICON, colour),
            _ => {}
        }
        // Its context used, as the dial says it: an arc round it from the top, faint until amber.
        if let Some((used, level)) = agent.context {
            let hue = match level {
                ottospace_core::activity::Level::Calm => Hsla::from(rgb(theme::BORDER_STRONG)).opacity(0.7),
                level => Hsla::from(rgb(theme::level(level))),
            };
            let arc = crate::dial::arc(2., shown, ICON / 2. + 4., 0., used.clamp(0., 1.) * std::f32::consts::TAU);
            // A warning is over the glow, its colour its own: worth a pass. A calm one is with the lights.
            match level {
                ottospace_core::activity::Level::Calm => crate::dial::stroke(window, arc, hue),
                _ => discs.push(Box::new(move |window, _| crate::dial::stroke(window, arc, hue))),
            }
        }
        // The task's letters on a disc ringed in its colour.
        let seen = if agent.over { OVER } else { 1. };
        // None through a faded disc: gpui's shadow is under the disc too.
        if !agent.over {
            glows.push((rect, lit));
        }
        discs.push(Box::new(move |window, cx| {
            glass(window, rect, lit, seen);
            let ink = ink_on_glass().opacity(seen);
            let mut mono = shape(&agent.mono, ink, beacon::LETTERS, window);
            // Wider than the disc (an emoji, a number), smaller: in its ring.
            let (wide, room) = (f32::from(mono.width), ICON - 8.);
            if wide > room {
                mono = shape(&agent.mono, ink, beacon::LETTERS * room / wide, window);
            }
            let _ = mono.paint(point(shown.x - mono.width / 2., shown.y - px(8.)), px(16.), window, cx);
        }));
        let (task, key, cone) = (agent.task, agent.key.clone(), foot.is_some() && !agent.rests);
        // Its sub-agents, each a small icon of its own tied to it by a line: over its file's
        // building (a small pool of its colour on it), else in a row under it; its call's icon
        // inside. One that moves glides as its agent does. Past `SUBS`, or unknown, `+n`.
        // Beside its building's beam end, past the icons fanned there and the sub-agents before
        // it, so none covers another. The row: those at no building, as many as its own width
        // holds when fanned beside others.
        let mut subs = Vec::new();
        let step = SUB_ICON + SUB_GAP;
        let width = if mark.fan.1 > 1 { ((ICON + FAN_GAP + SUB_GAP) / step) as usize } else { SUBS };
        let in_row = blocks.iter().filter(|b| b.is_none()).count().min(width.max(1));
        let mut k = 0;
        for (sub, block) in agent.subs.iter().zip(blocks).take(SUBS) {
            let (spot, to) = match block.and_then(|i| Some((i, to_window(sub_tip(&made.scene, i)?)?))) {
                Some((i, end)) => {
                    let fanned = marks.iter().filter(|m| m.over == Some(i)).count() as f32;
                    let j = beside.entry(i).or_default();
                    let dx = fanned * (ICON + FAN_GAP) / 2. - FAN_GAP / 2. + SUB_GAP + SUB_ICON / 2. + *j as f32 * step;
                    *j += 1;
                    (
                        Spot { of: sub.at.clone(), on: stands_on(i), place: (0, dx as i32, 0) },
                        end + point(px(dx), px(0.)),
                    )
                }
                None if k < in_row => {
                    k += 1;
                    let offset = (k as f32 - 1. - (in_row as f32 - 1.) / 2.) * step;
                    let to = point(shown.x + px(offset), rect.bottom() + px(4. + SUB_ICON / 2.));
                    (Spot { of: None, on: None, place: (0, offset as i32, in_row) }, to)
                }
                None => continue,
            };
            let size = gpui::size(px(SUB_ICON), px(SUB_ICON));
            let room = Bounds::centered_at(to, size);
            if !(bounds.contains(&room.origin) && bounds.contains(&room.bottom_right())) {
                continue;
            }
            let was = before.and_then(|icon| icon.subs.iter().find(|s| s.key == sub.key));
            let new = before.is_some_and(|icon| !icon.started.contains(&sub.key));
            let from = flies_from(was.map(|s| &s.glided), new.then_some(shown));
            let mut glided = glide(from.as_ref(), spot, to, now, calm);
            glided.shown = within(glided.shown, bounds, size);
            gliding |= glided.shown != to;
            let at = on_grid(glided.shown, window);
            let small = Bounds::centered_at(at, size);
            // From rim to rim.
            let way = at - shown;
            let far = way.magnitude() as f32;
            if far > (ICON + SUB_ICON) / 2. {
                let mut tie = PathBuilder::stroke(px(1.));
                tie.move_to(shown + way * (ICON / 2. / far));
                tie.line_to(at - way * (SUB_ICON / 2. / far));
                crate::dial::stroke(window, tie, colour.opacity(0.55));
            }
            let foot = block.and_then(|i| on_roof(i, SUB_POOL));
            if let Some((roof, pool)) = &foot {
                let page = paged(*block);
                shine(window, at, SUB_ICON / 2., (*roof, pool), colour, glided.open, !page);
                axis(window, at, SUB_ICON / 2., *roof, colour, glided.open);
                if !page {
                    dots.push((SUB_ICON / 2., *roof, colour.opacity(glided.open)));
                }
            }
            let tool = sub.station.and_then(|station| crate::dial::tool(station, sub.act));
            glows.push((small, colour));
            discs.push(Box::new(move |window, cx| {
                glass(window, small, colour, 1.);
                if let Some((station, tool)) = sub.station.zip(tool) {
                    paint_tool(window, cx, small.center(), SUB_ICON * 0.7, tool, hue(station));
                }
            }));
            let rows = block.filter(|_| sub.work.is_some()).and_then(&rows_on);
            if let (Some(Work::Read { now: true }), Some(([0, 0], faces))) = (sub.work, &rows) {
                motion.reads(&sub.key, faces, ink);
            }
            let (key, cone, rows) = (sub.key.clone(), foot.is_some(), rows.map(|(counts, _)| counts));
            subs.push(SubIcon { key, glided, rect: small, cone, station: sub.station, tool, rows });
        }
        let more = agent.subagents.max(agent.subs.len()).saturating_sub(subs.len());
        if more > 0 {
            let more = shape(&format!("+{more}"), Hsla::from(rgb(theme::TEXT)), theme::TEXT_XS, window);
            let at = point(
                shown.x + px(in_row as f32 * (SUB_ICON + SUB_GAP) / 2. + 3.),
                rect.bottom() + px(4. + SUB_ICON / 2. - 7.),
            );
            let _ = more.paint(at, px(14.), window, cx);
        }
        // The call it runs: its icon on the icon's corner, in its colour, as on the dial.
        let dot = Bounds::centered_at(rect.top_right() + point(px(-2.), px(2.)), gpui::size(px(STATION), px(STATION)));
        // Inside the picture, as the icon is: else not drawn.
        let room = bounds.contains(&dot.origin) && bounds.contains(&dot.bottom_right());
        let tool = agent.station.filter(|_| room).and_then(|station| crate::dial::tool(station, agent.act));
        if let Some((station, tool)) = agent.station.zip(tool) {
            let hue = hue(station);
            discs.push(Box::new(move |window, cx| {
                let disc = fill(dot, rgb(theme::SELECTED)).corner_radii(px(STATION / 2.));
                window.paint_quad(disc.border_widths(px(1.)).border_color(hue));
                paint_tool(window, cx, dot.center(), STATION * 0.72, tool, hue);
            }));
        }
        // Not on its way: it names where it comes to. Of those sharing a roof, only what one asks.
        let alone = mark.fan.1 == 1 || agent.needs;
        if let Some(line) = agent.line.as_deref().filter(|_| alone && glided.open > 0.5) {
            lines.push((icons.len(), agent, line, below));
        }
        let subagents = agent.subagents;
        icons.push(Icon {
            elsewhere: agent.tree.is_some(),
            task,
            key,
            glided,
            rect,
            cone,
            rests: agent.rests,
            fan: mark.fan,
            pulsing: agent.busy && !calm,
            subagents,
            station: agent.station,
            caption: None,
            followed: agent.followed,
            effect,
            context: agent.context,
            mood: agent.mood,
            subs,
            started: agent.subs.iter().map(|sub| sub.key.clone()).collect(),
            needs: agent.needs,
            rows: rows.map(|(counts, _)| counts),
            tool,
            over: agent.over,
            trail: ends.len(),
        });
    }
    dots.into_iter().for_each(|(r, roof, colour)| crate::dial::disc(window, roof, beacon::DOT * thin(r), colour));
    glows.into_iter().for_each(|(rect, colour)| glow(window, rect, colour));
    discs.into_iter().for_each(|paint| paint(window, cx));
    // Each call's line beside its disc (clear of its light), under it at no file: inside
    // the picture and clear of every disc and line, else not written.
    let mut taken: Vec<Bounds<Pixels>> =
        icons.iter().flat_map(|icon: &Icon| icon.subs.iter().map(|sub| sub.rect).chain([icon.rect])).collect();
    // What asks of the person first: no other line takes its room.
    lines.sort_by_key(|(n, ..)| !icons[*n].needs);
    for (n, agent, line, below) in lines {
        let (rect, cone) = (icons[n].rect, icons[n].cone);
        // What one asks of the person: on amber, cut to a glance.
        let asks = icons[n].needs;
        let ink = if asks { rgb(theme::BACKGROUND).into() } else { ink_on_glass().opacity(0.94) };
        // An edit's lines after it, as a diff counts them.
        let mut counts = Vec::new();
        for (sign, n, hue) in
            agent.edited.into_iter().flat_map(|(a, r)| [("+", a, theme::ADDED), ("−", r, theme::REMOVED)])
        {
            if n > 0 {
                counts.push(shape(&format!(" {sign}{n}"), rgb(hue).into(), theme::TEXT_ROW, window));
            }
        }
        let pad = px(7.);
        // A long one, a command, in fewer words where it has no room whole.
        let cuts = if asks { &[ASKS][..] } else { &[LINE, SHORT] };
        let fit = cuts.iter().find_map(|most| {
            let cut = ottospace_core::ax::truncate(line, *most);
            let text = shape(&cut, ink, theme::TEXT_ROW, window);
            let wide = counts.iter().fold(text.width, |wide, text| wide + text.width);
            let size = gpui::size(wide + pad * 2., px(CAPTION));
            let beside = rect.center().y - size.height / 2.;
            let right = point(rect.right() + px(STATION / 2. + 4.), beside);
            let left = point(rect.left() - px(6.) - size.width, beside);
            let under = point(rect.center().x - size.width / 2., rect.bottom() + below + px(4.));
            let places = if cone { [right, left, under] } else { [under, right, left] };
            let clear = |at: &Bounds<Pixels>| {
                let inside = bounds.contains(&at.origin) && bounds.contains(&at.bottom_right());
                inside && !taken.iter().any(|other| other.intersects(at))
            };
            Some((text, places.into_iter().map(|origin| Bounds { origin, size }).find(clear)?))
        });
        let Some((text, at)) = fit else { continue };
        let back = if asks { rgb(theme::task(Group::NeedsYou)).into() } else { glass_ground().opacity(0.94) };
        window.paint_quad(fill(at, back).corner_radii(px(4.)));
        let mut from = at.origin + point(pad, px(1.));
        for text in [&text].into_iter().chain(&counts) {
            let _ = text.paint(from, px(CAPTION - 2.), window, cx);
            from.x += text.width;
        }
        taken.push(at);
        icons[n].caption = Some(at);
    }
    match live {
        Some(view) => view.show(&moves, window.scale_factor().into()),
        None => motions::paint_still(&moves, bounds.origin, window),
    }
    (icons, gliding)
}

/// A ring on a roof (its middle and widest side), `wide` points in radius: a circle on its plane seen through the
/// camera, round its middle in the window, as wide on screen whatever the building's size. Over the
/// picture, not hidden by a building in front.
fn roof_ring(
    c: [f32; 3],
    side: f32,
    wide: f32,
    to_window: &dyn Fn([f32; 3]) -> Option<Point<Pixels>>,
) -> Option<Vec<[f32; 2]>> {
    let o = to_window(c)?;
    // Measured over its side, less where that reaches behind a near camera.
    let (side, x, z) = [side, side / 16., side / 256.]
        .into_iter()
        .find_map(|s| Some((s, to_window([c[0] + s, c[1], c[2]])?, to_window([c[0], c[1], c[2] + s])?)))?;
    let per_side = ((x - o).magnitude().max((z - o).magnitude()) as f32).max(1e-3);
    let r = side * wide / per_side;
    let at = |k: usize| {
        let a = k as f32 / RING_STEPS as f32 * std::f32::consts::TAU;
        let p = to_window([c[0] + r * a.cos(), c[1], c[2] + r * a.sin()])? - o;
        Some([p.x.into(), p.y.into()])
    };
    (0..RING_STEPS).map(at).collect()
}

/// A disc's cone of light: from `half` each side of its middle `from` to the sides of `pool`, the ring
/// it lights round `at` on a roof, whichever way that lies (a steep camera lays it on its side), and
/// the way it points, in degrees from up. None when the disc covers the ring's middle.
fn cone(from: Point<Pixels>, half: f32, at: Point<Pixels>, pool: &[[f32; 2]]) -> Option<(gpui::Path<Pixels>, f32)> {
    let far = (at - from).magnitude() as f32;
    if far <= half * 2. {
        return None;
    }
    let (dx, dy) = (f32::from(at.x - from.x) / far, f32::from(at.y - from.y) / far);
    let across = |p: &[f32; 2]| p[0] * -dy + p[1] * dx;
    let along = |p: &[f32; 2]| p[0] * dx + p[1] * dy;
    let place = |p: &[f32; 2]| at + point(px(p[0]), px(p[1]));
    let side = |p: f32| from + point(px(-dy * p), px(dx * p));
    // The ring's far half, from one side to the other.
    let mut rim: Vec<&[f32; 2]> = pool.iter().filter(|p| along(p) >= 0.).collect();
    rim.sort_by(|a, b| across(a).total_cmp(&across(b)));
    let mut path = PathBuilder::fill();
    path.move_to(side(-half));
    rim.into_iter().for_each(|p| path.line_to(place(p)));
    path.line_to(side(half));
    path.close();
    Some((path.build().ok()?, dx.atan2(-dy).to_degrees()))
}

/// Where a sub-agent's disc stands over box `i`: lower than an agent's.
fn sub_tip(scene: &Scene, i: usize) -> Option<[f32; 3]> {
    let (tip, roof) = (scene.agent_tip(i)?, scene.blocks[i].top());
    Some(std::array::from_fn(|k| roof[k] + (tip[k] - roof[k]) * SUB_RISES))
}

/// How much thinner a disc of radius `r` is drawn than an agent's.
fn thin(r: f32) -> f32 {
    (r / (ICON / 2.)).clamp(0.75, 1.)
}

/// The light a disc of radius `r` at `at` throws on a roof, as far as it is `open`, and the ring round where
/// it lands (`ringed`: none on a page of code, its edge is lit, nor where a radar rings it).
fn shine(
    window: &mut Window,
    at: Point<Pixels>,
    r: f32,
    (roof, pool): (Point<Pixels>, &[[f32; 2]]),
    colour: Hsla,
    open: f32,
    ringed: bool,
) {
    let bright = colour.opacity(open);
    if let Some((path, angle)) = cone(at, r * 0.35, roof, pool) {
        let stop = |alpha, at| gpui::linear_color_stop(bright.opacity(alpha), at);
        window.paint_path(path, gpui::linear_gradient(angle, stop(beacon::CONE_TOP, 0.), stop(beacon::CONE_FOOT, 1.)));
    }
    if ringed {
        let mut ring = PathBuilder::stroke(px(beacon::RING * thin(r)));
        for (n, p) in pool.iter().enumerate() {
            let to = roof + point(px(p[0]), px(p[1]));
            if n == 0 { ring.move_to(to) } else { ring.line_to(to) }
        }
        ring.close();
        crate::dial::stroke(window, ring, bright);
    }
}

/// The line down a light's middle, from its disc's rim: all there is of it while it flies.
fn axis(window: &mut Window, at: Point<Pixels>, r: f32, roof: Point<Pixels>, colour: Hsla, open: f32) {
    if let Some(from) = rim(at, r, roof) {
        let mut line = PathBuilder::stroke(px(beacon::LINE * thin(r)));
        line.move_to(from);
        line.line_to(roof);
        crate::dial::stroke(window, line, colour.opacity(open.max(0.56 * (1. - open))));
    }
}

/// Where the way from a disc's middle to `to` leaves its rim; none inside it.
fn rim(at: Point<Pixels>, r: f32, to: Point<Pixels>) -> Option<Point<Pixels>> {
    let way = to - at;
    let far = way.magnitude() as f32;
    (far > r).then(|| at + way * (r / far))
}

/// `tool`'s icon, `side` wide round `at`.
fn paint_tool(window: &mut Window, cx: &gpui::App, at: Point<Pixels>, side: f32, tool: &str, hue: Hsla) {
    let bounds = Bounds::centered_at(at, gpui::size(px(side), px(side)));
    let _ = window.paint_svg(bounds, crate::dial::tool_icon(tool), Default::default(), hue, cx);
}

/// `at` on the nearest device pixel.
fn on_grid(at: Point<Pixels>, window: &Window) -> Point<Pixels> {
    at.map(|p| crate::terminal::on_pixel(p, window.scale_factor()))
}

/// A disc's ground, and what is written on it; by day the theme's own.
fn glass_ground() -> Hsla {
    rgb(if crate::look::theme().is_light() { crate::look::hex(theme::BACKGROUND) } else { beacon::GROUND }).into()
}

fn ink_on_glass() -> Hsla {
    rgb(if crate::look::theme().is_light() { crate::look::hex(theme::TEXT) } else { beacon::INK }).into()
}

/// The glow round a disc, fading out: under every disc, so none tints another.
fn glow(window: &mut Window, rect: Bounds<Pixels>, colour: Hsla) {
    let r = f32::from(rect.size.width) / 2.;
    let part = r / (ICON / 2.);
    let shadow = gpui::BoxShadow {
        color: colour,
        offset: Point::default(),
        // CSS's blur is twice the deviation gpui takes.
        blur_radius: px(beacon::GLOW / 2. * part),
        spread_radius: px(-beacon::GLOW_IN * part),
    };
    window.paint_shadows(rect, px(r - beacon::GLOW_IN * part).into(), &[shadow]);
}

/// An agent's disc: dark glass ringed in `colour`; `seen` under 1, faded.
fn glass(window: &mut Window, rect: Bounds<Pixels>, colour: Hsla, seen: f32) {
    let r = f32::from(rect.size.width) / 2.;
    window.paint_quad(
        fill(rect, glass_ground().opacity(seen))
            .corner_radii(px(r))
            .border_widths(px(beacon::RING * thin(r)))
            .border_color(colour.opacity(seen)),
    );
}

/// Where a sub-agent's glide begins: where it was, else out of its agent (`agent`: where that is, for
/// one just started). Opening a city flies none out.
fn flies_from(was: Option<&Glided>, agent: Option<Point<Pixels>>) -> Option<Glided> {
    let out = |shown| Glided {
        spot: Spot { of: None, on: None, place: (usize::MAX, 0, 0) },
        off: point(px(0.), px(0.)),
        since: Instant::now(),
        over: Duration::ZERO,
        shown,
        far: true,
        open: 0.,
    };
    was.cloned().or_else(|| agent.map(out))
}

/// The points round an agent's ring on a roof, and its radius on screen, in points.
const RING_STEPS: usize = 48;
const RING: f32 = ICON * 0.9;
/// The least a roof's page of code is on screen, in points: past its light's pool.
const ROWS_ROOM: f32 = 38.;
/// How wide its light falls on a page of code; and a sub-agent's on any roof (an agent's: `RING`).
const POOL: f32 = ICON * 0.6;
const SUB_POOL: f32 = SUB_ICON * 0.5;

/// Where the end of a beam from `foot` to `end` is drawn (window points), and its label's box (`label`: its
/// size) beside the dot, right of it or else left: the beam lowered (to three quarters, a half, a
/// quarter) until none of it is over the hints or off the picture; none if it never fits.
fn fit_beam(
    foot: Point<Pixels>,
    end: Point<Pixels>,
    label: Option<gpui::Size<Pixels>>,
    bounds: Bounds<Pixels>,
    clear: Bounds<Pixels>,
) -> Option<(Point<Pixels>, Option<Bounds<Pixels>>)> {
    let clear_of = |b: &Bounds<Pixels>| !b.intersects(&clear);
    let inside = |b: &Bounds<Pixels>| bounds.contains(&b.origin) && bounds.contains(&b.bottom_right());
    [1., 0.75, 0.5, 0.25].into_iter().find_map(|t: f32| {
        let end = foot + (end - foot) * t;
        let line = Bounds::from_corners(
            point(foot.x.min(end.x) - px(4.), end.y - px(4.)),
            point(foot.x.max(end.x) + px(4.), foot.y),
        );
        if !(clear_of(&line) && inside(&line)) {
            return None;
        }
        let Some(size) = label else { return Some((end, None)) };
        let o = bounds.origin;
        let (dot, view) = ([end.x - o.x, end.y - o.y], [bounds.size.width, bounds.size.height]);
        let avoid = [[clear.origin.x - o.x, clear.origin.y - o.y, clear.size.width, clear.size.height].map(f32::from)];
        let size_of = [f32::from(size.width), f32::from(size.height)];
        let r = city_labels::beside(dot.map(f32::from), size_of, BESIDE, view.map(f32::from), &avoid)?;
        Some((end, Some(Bounds { origin: o + point(px(r[0]), px(r[1])), size })))
    })
}

/// A beam: a line from `foot` up to `end`, faint at the box and brightest at its dot (as light
/// falling from it), and the dot; with `glow`, a soft halo round both (the hovered one).
#[allow(clippy::too_many_arguments)]
fn paint_beam(
    window: &mut Window,
    foot: Point<Pixels>,
    end: Point<Pixels>,
    colour: Hsla,
    width: f32,
    dot: f32,
    glow: bool,
) {
    const STEPS: usize = 6;
    if glow {
        let mut halo = PathBuilder::stroke(px(width * 4.));
        halo.move_to(foot);
        halo.line_to(end);
        crate::dial::stroke(window, halo, colour.opacity(colour.a * 0.18));
        crate::dial::disc(window, end, dot * 2.6, colour.opacity(colour.a * 0.22));
    }
    for step in 0..STEPS {
        let (a, b) = (step as f32 / STEPS as f32, (step + 1) as f32 / STEPS as f32);
        let mut line = PathBuilder::stroke(px(width));
        line.move_to(foot + (end - foot) * a);
        line.line_to(foot + (end - foot) * b);
        crate::dial::stroke(window, line, colour.opacity(0.15 + 0.85 * b * b));
    }
    crate::dial::disc(window, end, dot, colour);
}

/// The hovered box's beacon, and beside it a label: the file's path in the checkout, or the
/// district's, cut in the middle if long. A file's is its beam (`beam`: foot to end, window
/// points) in the text's colour with the label by its dot, never over the hints (`fit_beam`); a
/// folder's is the outline of its top face, its label under its near edge or at the `pointer`
/// (`city_labels::callout`). `alpha`: how far it has faded in.
#[allow(clippy::too_many_arguments)]
fn beacon(
    made: &Made,
    i: usize,
    beam: Option<(Point<Pixels>, Point<Pixels>)>,
    pointer: Option<Point<Pixels>>,
    alpha: f32,
    bounds: Bounds<Pixels>,
    clear: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut gpui::App,
    shape: &dyn Fn(&str, Hsla, f32, &mut Window) -> gpui::ShapedLine,
) -> Option<Beacon> {
    let block = made.scene.blocks.get(i)?;
    let place = made.plan.places.get(block.place?)?;
    let colour = Hsla::from(rgb(theme::TEXT)).opacity(alpha);
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let to_window = |(x, y): (f32, f32)| bounds.origin + point(px(x * w), px(y * h));
    // A folder: its outline, none if the camera cuts its top face (then its label by the pointer).
    let folder = matches!(block.kind, Kind::Plate(_));
    let lit = matches!(block.kind, Kind::Lit(_));
    let outline = folder.then(|| made.scene.outline(i)).flatten().map(|o| o.map(to_window));
    let beam = if folder { None } else { Some(beam?) };
    // One line, as wide as the wider side of the dot allows (a folder's: two thirds of the city):
    // `src/…/views/list.rs`.
    let most = match beam {
        Some((foot, end)) => {
            (bounds.right() - foot.x.max(end.x)).max(foot.x.min(end.x) - bounds.left()) - px(BESIDE + 12.)
        }
        None => bounds.size.width * (2. / 3.),
    };
    // With `city_kinds`, a file's label leads with its kind's swatch and name: the caps' legend.
    let kind = made.key.kinds.then(|| city_kinds::kind(&place.id)).flatten().filter(|_| !place.group);
    let tag = kind.map(|k| shape(k.name(), Hsla::from(rgb(theme::MUTED)).opacity(alpha), theme::TEXT_XS, window));
    let lead = tag.as_ref().map_or(px(0.), |tag| px(SWATCH + 4. + 8.) + tag.width);
    let most = (most - lead).max(px(40.));
    let mut text: String = place.id.chars().map(|c| if c.is_control() { '?' } else { c }).collect();
    if !folder && let Some(file) = made.key.changes.file(&place.id) {
        if file.commits > 0 {
            text.push_str(&format!(" · {} commit{}", file.commits, if file.commits == 1 { "" } else { "s" }));
        }
        if !file.binary {
            text.push_str(&format!(" · +{} −{}", file.added, file.removed));
        }
    }
    // Its hottest, in its layer's words.
    if let Some(warm) = made.key.heat.as_ref().filter(|_| !folder).and_then(|heat| heat.0.of(&place.id)) {
        text.push_str(&format!(" · {}", warm.said));
    }
    let line = loop {
        let line = shape(&text, colour, theme::TEXT_XS, window);
        let count = text.chars().count();
        if line.width <= most || count <= 3 {
            break line;
        }
        let keep = ((count as f32 * f32::from(most) / f32::from(line.width)) as usize).clamp(2, count - 2);
        let (head, tail) = (keep / 2, keep - keep / 2);
        let chars: Vec<char> = text.chars().collect();
        text = chars[..head].iter().chain(['…'].iter()).chain(&chars[count - tail..]).collect();
    };
    let size = gpui::size(lead + line.width + px(12.), px(18.));
    let (label, beam, outline) = match beam {
        Some((foot, end)) => {
            let (end, label) = fit_beam(foot, end, Some(size), bounds, clear)?;
            paint_beam(window, foot, end, colour, 2., 3.5, true);
            (label?, Some([foot.x, foot.y, end.x, end.y].map(f32::from)), None)
        }
        None => {
            // Its outline in the accent colour, a soft halo under it.
            let cyan = Hsla::from(rgb(theme::PRIMARY)).opacity(alpha);
            for (width, colour) in [(5., cyan.opacity(0.2 * alpha)), (1.5, cyan)] {
                let Some(corners) = outline else { break };
                let mut path = PathBuilder::stroke(px(width));
                path.move_to(corners[3]);
                corners.iter().for_each(|c| path.line_to(*c));
                crate::dial::stroke(window, path, colour);
            }
            let local = |p: Point<Pixels>| [f32::from(p.x - bounds.origin.x), f32::from(p.y - bounds.origin.y)];
            let avoid = [
                local(clear.origin)[0],
                local(clear.origin)[1],
                f32::from(clear.size.width),
                f32::from(clear.size.height),
            ];
            let at = pointer.map_or_else(|| local(bounds.center()), local);
            let size_of = [f32::from(size.width), f32::from(size.height)];
            let r = city_labels::callout(outline.map(|o| o.map(local)), size_of, at, [w, h], &[avoid]);
            let label = Bounds { origin: bounds.origin + point(px(r[0]), px(r[1])), size };
            (label, None, outline.map(|o| o.map(|c| [f32::from(c.x), f32::from(c.y)])))
        }
    };
    let backing = Hsla::from(rgb(theme::BACKGROUND)).opacity(0.8 * alpha);
    window.paint_quad(fill(label, backing).corner_radii(px(theme::RADIUS_MD)));
    if let (Some(kind), Some(tag)) = (kind, &tag) {
        let swatch = Bounds {
            origin: label.origin + point(px(6.), px((18. - SWATCH) / 2.)),
            size: gpui::size(px(SWATCH), px(SWATCH)),
        };
        window.paint_quad(
            fill(swatch, Hsla::from(rgb(crate::look::by_day(kind.colour()))).opacity(alpha)).corner_radii(px(2.)),
        );
        let _ = tag.paint(label.origin + point(px(6. + SWATCH + 4.), px(2.)), px(14.), window, cx);
    }
    let _ = line.paint(label.origin + point(px(6.) + lead, px(2.)), px(14.), window, cx);
    Some(Beacon { file: !place.group, lit, beam, outline, label, kind })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_files_pin_says_read_and_its_comments() {
        assert_eq!(pin_text("a.rs", (false, 0)), "a.rs");
        assert_eq!(pin_text("a.rs", (true, 1)), "✓ a.rs  1 comment");
        assert_eq!(pin_text("a.rs", (false, 3)), "a.rs  3 comments");
    }

    /// A rise waits at its start for its first frame, plays once over `RISE`, and never again:
    /// not though its city has yet to show.
    #[test]
    fn a_rise_starts_at_its_first_frame_and_plays_once() {
        let (t, ms) = (Instant::now(), Duration::from_millis);
        let new = || Clock::new(Anim::CityRise, None, RISE);
        let next = |rise: &mut Clock, ready, at| rise_next(rise, ready, false, false, at);
        let mut rise = new();
        assert_eq!(next(&mut rise, false, t), 0);
        assert_eq!(next(&mut rise, false, t + RISE * 3), 0, "a slow layout uses up none of it");
        assert_eq!((next(&mut rise, true, t), rise.playing()), (0, true));
        assert_eq!(next(&mut rise, false, t + ms(200)), 500, "started, it waits for nothing");
        assert_eq!(rise_next(&mut rise, true, true, false, t + ms(200)), 500, "its own frames shown do not end it");
        assert_eq!((next(&mut rise, true, t + RISE), rise.done()), (1000, true));
        assert_eq!(next(&mut rise, true, t + RISE * 2), 1000);
        assert_eq!(next(&mut rise, false, t + RISE * 2), 1000);
        assert_eq!(rise_next(&mut new(), true, true, false, t), 1000, "a city standing never falls to rise");
        let mut rise = new();
        next(&mut rise, true, t);
        assert_eq!(rise_next(&mut rise, true, true, true, t + ms(200)), 1000, "Reduce Motion turned on");
    }

    /// A sub-agent just started flies out of its agent; one there when the city opens stands at its place.
    #[test]
    fn a_new_sub_agent_flies_out_of_its_agent() {
        let (agent, to) = (point(px(10.), px(10.)), point(px(90.), px(50.)));
        let spot = || Spot { of: None, on: Some("a.rs".into()), place: (0, 0, 0) };
        let now = Instant::now();
        let out = glide(flies_from(None, Some(agent)).as_ref(), spot(), to, now, false);
        assert_eq!(out.shown, agent);
        assert_eq!(glide(Some(&out), spot(), to, now + GLIDE, false).shown, to);
        assert_eq!(glide(flies_from(None, None).as_ref(), spot(), to, now, false).shown, to);
        assert_eq!(glide(flies_from(None, Some(agent)).as_ref(), spot(), to, now, true).shown, to, "Reduce Motion");
        // Where it was wins over its agent.
        assert_eq!(flies_from(Some(&out), Some(to)).unwrap().shown, agent);
    }

    /// On its way to another file its cone is shut, opening as it comes; moved aside at its own it stays open.
    /// A longer way takes longer.
    #[test]
    fn a_discs_cone_is_shut_while_it_flies() {
        let (now, at) = (Instant::now(), |x: f32| point(px(x), px(0.)));
        let spot = |on: &str, down: usize| Spot { of: Some(on.into()), on: Some(on.into()), place: (down, 0, 1) };
        let was = glide(None, spot("a.rs", 0), at(0.), now, false);
        assert_eq!(was.open, 1., "none to fly from");
        let start = glide(Some(&was), spot("b.rs", 0), at(100.), now, false);
        let open =
            |ms: u64| glide(Some(&start), spot("b.rs", 0), at(100.), now + Duration::from_millis(ms), false).open;
        assert_eq!((start.open, open(190), open(280)), (0., 0., 1.));
        assert!((0.1..0.9).contains(&open(240)), "{}", open(240));
        assert_eq!(glide(Some(&was), spot("b.rs", 0), at(100.), now, true).open, 1., "Reduce Motion");
        assert_eq!(glide(Some(&was), spot("a.rs", 1), at(9.), now, false).open, 1., "aside at its own");
        // The zoom closed its folder over it: the same file, no flight.
        let folder = Spot { on: Some("src".into()), ..spot("a.rs", 0) };
        assert_eq!(glide(Some(&was), folder, at(9.), now, false).open, 1., "its box changed by the zoom");
        // Another agent joins it there as it lands: its cone goes on opening.
        let later = now + start.over * 9 / 10;
        let landing = glide(Some(&start), spot("b.rs", 0), at(100.), later, false);
        let joined = glide(Some(&landing), spot("b.rs", 1), at(110.), later, false);
        assert!(landing.open > 0. && joined.open >= landing.open, "{} {}", landing.open, joined.open);
        let far = |x: f32| glide(Some(&was), spot("b.rs", 0), at(x), now, false).over;
        assert_eq!((far(20.), far(5_000.)), (GLIDE, GLIDE_MOST));
        assert!(GLIDE < far(400.) && far(400.) < GLIDE_MOST);
    }

    /// A cone points from its disc to its ring whichever way that lies: a steep camera lays it on its side.
    #[test]
    fn a_cone_points_at_its_ring() {
        let (pool, disc) = (motions::round(12.), point(px(50.), px(50.)));
        for (x, y, angle) in [(0., 80., 180.), (-56., 0., -90.), (0., -40., 0.), (40., 40., 135.)] {
            let (_, points) = cone(disc, 7., disc + point(px(x), px(y)), &pool).expect("room to fall");
            assert!((points - angle).abs() < 0.1, "{x}, {y}: {points}");
        }
        assert!(cone(disc, 7., disc + point(px(0.), px(4.)), &pool).is_none(), "under its disc");
    }

    /// A light's line, and the drop falling down it, start at the disc's rim; none to a place under the disc.
    #[test]
    fn a_lights_line_leaves_from_the_rim() {
        let at = point(px(50.), px(50.));
        assert_eq!(rim(at, 16., point(px(50.), px(90.))), Some(point(px(50.), px(66.))));
        assert_eq!(rim(at, 16., point(px(50.), px(60.))), None);
    }

    /// A roof near the camera, one side of it behind: its ring is still found.
    #[test]
    fn a_ring_is_measured_past_a_probe_behind_the_camera() {
        let near = |p: [f32; 3]| (p[0] < 1.).then(|| point(px(p[0] * 100.), px(p[2] * 100.)));
        let ring = roof_ring([0., 0., 0.], 2., 12., &near).expect("its ring");
        assert!(ring.iter().all(|[x, y]| (x.hypot(*y) - 12.).abs() < 0.1), "{ring:?}");
    }

    /// A long title never hides the worktree, nor a long branch the title.
    #[test]
    fn a_hover_always_names_the_worktree() {
        assert_eq!(in_tree("fix the login", "fix-login"), "fix the login · fix-login");
        let long = in_tree(&"t".repeat(200), "fix-login");
        assert!(long.ends_with(" · fix-login") && long.chars().count() <= NAMED, "{long}");
        let both = in_tree(&"t".repeat(200), &"b".repeat(200));
        assert!(both.starts_with("tttttttttt") && both.contains(" · bbbb") && both.chars().count() <= NAMED, "{both}");
    }

    /// A row of many agents closes up: none runs out of the picture.
    #[test]
    fn a_fan_of_many_fits_the_picture() {
        for (n, wide) in [(1, 300.), (2, 300.), (30, 900.), (30, 300.), (60, 1400.)] {
            let step = fan_step(n, wide);
            assert!(step <= ICON + FAN_GAP && (n - 1) as f32 * step + ICON < wide, "{n} in {wide}: {step}");
        }
        assert_eq!(fan_step(5, 900.), ICON + FAN_GAP);
    }

    /// A camera moved mid-glide takes the icon with it: the glide goes on and ends on time, also
    /// when the move changes the icon's place at its box. Another box starts one.
    #[test]
    fn a_moving_camera_never_starts_an_icons_glide_again() {
        let (now, at) = (Instant::now(), |x: f32| point(px(x), px(0.)));
        let spot = |on: &str, down: usize| Spot { of: Some(on.into()), on: Some(on.into()), place: (down, 0, 1) };
        let was = glide(None, spot("a.rs", 0), at(0.), now, false);
        assert_eq!(was.shown, at(0.), "where it is first drawn");
        let start = glide(Some(&was), spot("b.rs", 0), at(100.), now, false);
        assert_eq!(start.shown, at(0.));
        let mut last = start.clone();
        for n in 1..=10 {
            let to = at(100. + 10. * n as f32);
            last = glide(Some(&last), spot("b.rs", 0), to, now + GLIDE * n / 10, false);
            assert_eq!((last.shown == to, last.since), (n == 10, now), "{n}");
            if n == 5 {
                assert_eq!(last.shown, at(150. - 100. / 2.), "half way");
            }
        }
        // Its place down the beam changed by the camera, at 100 ms and again: it ends as it would have.
        let mut last = start;
        for (n, down) in [(3, 1), (6, 0), (9, 1)] {
            last = glide(Some(&last), spot("b.rs", down), at(100.), now + GLIDE * n / 10, false);
            assert_ne!(last.shown, at(100.), "{n}");
        }
        last = glide(Some(&last), spot("b.rs", 1), at(100.), now + GLIDE, false);
        assert_eq!(last.shown, at(100.));
        // At rest the camera takes it along; another box starts a glide, at once under Reduce Motion.
        let later = now + GLIDE * 2;
        last = glide(Some(&last), spot("b.rs", 1), at(5.), later, false);
        assert_eq!(last.shown, at(5.));
        assert_eq!(glide(Some(&last), spot("a.rs", 0), at(50.), later, false).shown, at(5.));
        assert_eq!(glide(Some(&last), spot("a.rs", 0), at(50.), later, true).shown, at(50.));
    }

    /// A failed GPU opens again 5 s after, then 10, 20.. to 5 min; at once after the displays
    /// change, the wait from 5 s again; never while none failed.
    #[test]
    fn a_failed_gpu_opens_again_after_a_doubling_wait_or_a_display_change() {
        let (mut b, t) = (Backoff::default(), Instant::now());
        let s = Duration::from_secs;
        assert!(!b.due(t), "none failed");
        assert_eq!(b.failed(t, b.displays), 1);
        assert!(!b.due(t + s(4)) && b.due(t + s(5)));
        assert_eq!(b.failed(t + s(5), b.displays), 2);
        assert!(!b.due(t + s(14)) && b.due(t + s(15)));
        let mut at = t + s(15);
        for _ in 0..10 {
            b.failed(at, b.displays);
            at += s(301);
        }
        assert_eq!(b.next, Some(at - s(301) + RETRY_MOST), "capped");
        b.displays_changed(at);
        assert!(b.due(at), "at once");
        b.failed(at, b.displays);
        assert!(!b.due(at + s(4)) && b.due(at + s(5)), "from 5 s again");
        assert_eq!(b.tries, 13, "tries go on across a display change");
        // The displays change while an open runs: its failure keeps the next at once.
        let since = b.displays;
        b.displays_changed(at + s(1));
        b.failed(at + s(2), since);
        assert!(b.due(at + s(2)), "a change during the open");
        b.opened();
        assert!(!b.due(at + s(600)));
        assert_eq!(b.opens, 1, "a failure cached before is stale");
    }

    /// A checkout's folders left out (built in, and the setting's) are not in its plan, nor
    /// counted: the plan is as if they were never there.
    #[test]
    fn folders_left_out_are_not_in_the_plan() {
        let scratch = crate::scratch::Scratch::dir(&format!("ottospace-city-exclude-{}", std::process::id()));
        let top = scratch.as_ref().join("repo");
        for (file, text) in [("src/a.rs", "x"), ("notes/archive/old.md", "y"), ("node_modules/m/i.js", "z")] {
            std::fs::create_dir_all(top.join(file).parent().unwrap()).unwrap();
            std::fs::write(top.join(file), text).unwrap();
        }
        // Tracked: a global ignore file of the user's leaves none out.
        for args in [&["init", "-q"][..], &["add", "-f", "."]] {
            let git = std::process::Command::new("git").arg("-C").arg(&top).args(args).status().unwrap();
            assert!(git.success());
        }
        let top = top.canonicalize().unwrap();
        let roots = [top.to_string_lossy().into_owned()];
        let ids = |exclude: &[&str]| {
            let exclude = Rules {
                exclude: vec![("*".into(), exclude.iter().map(|e| e.to_string()).collect())],
                ..Rules::default()
            };
            let read = read(&top, &roots, &exclude, &mut Kept::default(), &|| false);
            read.map(|atlas| atlas.places.into_iter().map(|p| p.id).collect::<Vec<_>>())
        };
        assert_eq!(ids(&["notes/archive"]), Some(vec!["src".into(), "src/a.rs".into()]));
        // A key that is this checkout's path: its own entries too.
        let own = Rules { exclude: vec![(top.to_string_lossy().into_owned(), vec!["src".into()])], ..Rules::default() };
        let left = read(&top, &roots, &own, &mut Kept::default(), &|| false);
        let left = left.map(|a| a.places.into_iter().map(|p| p.id).collect::<Vec<_>>());
        assert!(left.is_some_and(|ids| !ids.iter().any(|id| id.starts_with("src"))));
        // `city_draw`'s small folder stays, quiet; the others are not.
        let small = Rules { small: vec![("*".into(), vec!["notes".into()])], ..Rules::default() };
        let quiet = read(&top, &roots, &small, &mut Kept::default(), &|| false).expect("a plan");
        assert!(quiet.places.iter().all(|p| p.quiet == p.id.starts_with("notes")), "{quiet:?}");
        assert!(quiet.places.iter().any(|p| p.quiet));
        // Its place closed while it read: no plan.
        assert!(read(&top, &roots, &Rules::default(), &mut Kept::default(), &|| true).is_none());
        let all = ids(&["!node_modules"]).unwrap();
        assert!(
            all.contains(&"node_modules/m/i.js".to_string()) && all.contains(&"notes/archive/old.md".into()),
            "{all:?}"
        );
    }

    /// A made-up repository the same every run: `files` files in about `folders` folders up to
    /// `deepest` deep, most near the top; sizes most small, a few large. `scripts/shot`'s
    /// `made_up_repo` makes the same tree on disk.
    pub(crate) fn made_up_repo(files: usize, folders: usize, deepest: usize) -> Vec<(String, u64)> {
        let mut x: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = || {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (x >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut dirs: Vec<(String, usize)> = vec![(String::new(), 0)];
        for k in 1..folders {
            let parent = loop {
                let u = next();
                let p = (dirs.len() as f64 * u * u) as usize;
                if dirs[p].1 < deepest {
                    break p;
                }
            };
            let (path, depth) = dirs[parent].clone();
            dirs.push((format!("{path}d{k}/"), depth + 1));
        }
        (0..files)
            .map(|i| {
                let dir = &dirs[(dirs.len() as f64 * next().powf(1.5)) as usize].0;
                (format!("{dir}f{i}.rs"), 200 + (next().powf(3.) * 60_000.) as u64)
            })
            .collect()
    }

    /// A turn's picture made stays the place's newest once the camera moved on, so it is painted
    /// (a spin painted the picture before the turn instead: every frame "repeated"). A place
    /// asking for none shows none; one whose asked picture is on its way keeps the newest.
    #[test]
    fn a_made_picture_stays_newest_when_the_camera_moves_on() {
        let key = |yaw: u32| Key {
            theme: crate::look::id(),
            dir: "made-up".into(),
            plan: 0,
            lit: Vec::new(),
            size: (10, 10),
            glass: true,
            rest: Default::default(),
            synthwave: false,
            rise: 1000,
            view: [yaw, 0, 0, 0, 0, 0, 0],
            lower: 0,
            room: [0; 2],
            folders: Vec::new(),
            moving: false,
            detail_at: 0,
            calm: false,
            live: false,
            walls: false,
            scale: 100,
            close: false,
            kinds: false,
            dots: false,
            changes: Changes::default(),
            perched: Vec::new(),
            worked: Vec::new(),
            open: None,
            ranges: None,
            heat: None,
        };
        let mut place = Place { asked: Some(key(1)), newest: Some(key(0)), ..Place::default() };
        place.forget_older(|k| *k == key(1));
        assert!(place.newest == Some(key(1)));
        // The next step asks another, not made yet: the one made is still painted.
        place.asked = Some(key(2));
        place.forget_older(|k| *k == key(1));
        assert!(place.newest == Some(key(1)));
        place.asked = None;
        place.forget_older(|_| false);
        assert!(place.newest.is_none());
    }

    /// The pictures of a turn of the city, as the picture's thread makes them while the user's drag
    /// turns it, at a Retina tab's size: each stage's time per picture, as a distribution, and the
    /// one-off costs (plan, layout, boxes, first picture, names, hit test, memory). Sizes: the
    /// owner's repository's (9,500 files) and a config repository's (50,000), or `CITY_SIZES`
    /// (`files:folders:deepest`, `,` between). Needs a GPU; no window.
    /// `cargo test -p ottospace --release -- --ignored a_turn_is_timed --nocapture`.
    #[test]
    #[ignore = "needs a GPU; prints timings"]
    fn a_turn_is_timed() {
        let gpu = Gpu::new().expect("a GPU");
        gpu.warm();
        let sizes = std::env::var("CITY_SIZES").unwrap_or_else(|_| "9500:900:8,50000:6800:9".into());
        for size in sizes.split(',') {
            let n: Vec<usize> = size.split(':').map(|n| n.parse().expect("files:folders:deepest")).collect();
            let rss_before = rss_mb();
            let started = Instant::now();
            let files = made_up_repo(n[0], n[1], n[2]);
            let listed_ms = started.elapsed().as_secs_f64() * 1e3;
            let folders: HashSet<&str> = files.iter().filter_map(|(p, _)| p.rsplit_once('/').map(|(d, _)| d)).collect();
            let bytes: usize = files.iter().map(|(p, _)| p.len() + 1).sum();
            let started = Instant::now();
            let plan = Arc::new(atlas::atlas(&atlas::repo(&files)));
            let atlas_ms = started.elapsed().as_secs_f64() * 1e3;
            println!(
                "\n{} files, {} folders, {bytes} bytes of names; made up in {listed_ms:.0} ms; plan (atlas) {atlas_ms:.1} ms",
                files.len(),
                folders.len()
            );
            drop(files);
            // On the main thread: a lit file's lookup each frame, a read again compared with the
            // plan held, and the old plan let go.
            let t = Instant::now();
            let found = plan.labelled("d3/f12.rs", "made-up").count();
            let lookup_ms = t.elapsed().as_secs_f64() * 1e3;
            let again = Arc::new((*plan).clone());
            let t = Instant::now();
            let same = *again == *plan;
            let compare_ms = t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            drop(again);
            let drop_ms = t.elapsed().as_secs_f64() * 1e3;
            println!(
                "main thread (ms): a lit file's lookup {lookup_ms:.2} ({found} found), a read again compared {compare_ms:.1} ({same}), a plan let go {drop_ms:.1}"
            );
            turn(&gpu, &plan, rss_before);
        }
    }

    /// This process's resident size, in MB.
    fn rss_mb() -> f64 {
        let pid = std::process::id().to_string();
        let out = std::process::Command::new("/bin/ps").args(["-o", "rss=", "-p", &pid]).output();
        let out = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        out.parse::<f64>().unwrap_or(0.) / 1024.
    }

    fn print_stage(name: &str, v: &mut [f64]) {
        if v.is_empty() {
            return;
        }
        v.sort_by(f64::total_cmp);
        let p = |q: f64| v[((v.len() as f64 * q).ceil() as usize).clamp(1, v.len()) - 1];
        let over = |ms: f64| v.iter().filter(|t| **t > ms).count();
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        println!(
            "| {name} | {mean:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {} | {} |",
            p(0.5),
            p(0.95),
            p(0.99),
            v[v.len() - 1],
            over(16.7),
            over(33.)
        );
    }

    fn turn(gpu: &Gpu, plan: &Arc<Atlas>, rss_before: f64) {
        let (w, h) = (2560u32, 1500u32);
        let mut key = Key {
            theme: crate::look::id(),
            dir: "made-up".into(),
            plan: Arc::as_ptr(plan) as usize,
            lit: Vec::new(),
            size: (w, h),
            glass: true,
            rest: Default::default(),
            synthwave: false,
            rise: 1000,
            view: [0; 7],
            lower: space::LOWER.to_bits(),
            room: [0; 2],
            folders: Vec::new(),
            moving: false,
            detail_at: 0,
            calm: false,
            live: false,
            // As the app draws it: names in the picture, at 2×, and roof caps by kind of file.
            walls: true,
            scale: 200,
            close: false,
            kinds: true,
            dots: false,
            changes: Changes::default(),
            perched: Vec::new(),
            worked: Vec::new(),
            open: None,
            ranges: None,
            heat: None,
        };
        // The one-off stages apart: layout, folder colours, boxes (as `make` does them once).
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
        let t = Instant::now();
        let layout = scene::layout(plan, &[], w as f32 / h as f32, space::LOWER);
        let layout_ms = ms(t);
        let t = Instant::now();
        let tints = city_colours::tints(plan, &layout.blocks, &FolderColours::built_in());
        let tints_ms = ms(t);
        let mut fitted = layout.scene(&View::default());
        fitted.tints = tints;
        let t = Instant::now();
        if key.kinds {
            fitted.caps = city_kinds::caps(plan, &fitted.blocks);
        }
        let kinds_ms = ms(t);
        let t = Instant::now();
        drop(Boxes::new(&fitted, true));
        let boxes_ms = ms(t);
        drop(layout);
        let set = |key: &mut Key, v: View| key.view = bits(&v);
        let mut last = Layouts::new();
        let mut view = View::default();
        set(&mut key, view);
        let skip = crate::trace::jsonl().lines().count();
        let at_rest = Instant::now();
        // The labels picked at rest, moved through the turn (`city_wall_names`).
        let mut picks = Vec::new();
        let (first, mut detail) =
            make(gpu, &key, plan, &mut last, None, None, Instant::now(), None, &mut picks).unwrap();
        let rest_ms = ms(at_rest);
        let blocks = first.scene.blocks.len();
        let districts = first.scene.blocks.iter().filter(|b| matches!(b.kind, Kind::Plate(_))).count();
        // What a fitted picture shows: buildings under a pixel wide or deep on screen.
        let camera = first.scene.camera.unwrap();
        let px = |b: &scene::Block| camera.bounds(b).map(|r| (r[2] * w as f32, r[3] * h as f32));
        let buildings: Vec<(f32, f32)> =
            first.scene.blocks.iter().filter(|b| b.kind == Kind::Building).filter_map(px).collect();
        let under = |n: f32| buildings.iter().filter(|(bw, bh)| bw.min(*bh) < n).count();
        // Names at rest: the things that may be named, then placed (as `paint`, names ~6 px a letter).
        let t = Instant::now();
        let mut marks: Vec<(&Mark, [f32; 4])> = (first.marks.iter())
            .map(|m| {
                (m, [m.bounds[0] * w as f32, m.bounds[1] * h as f32, m.bounds[2] * w as f32, m.bounds[3] * h as f32])
            })
            .filter(|(_, b)| city_labels::sized(*b, [w as f32, h as f32]))
            .collect();
        marks.sort_by(|a, b| b.1[2].max(b.1[3]).total_cmp(&a.1[2].max(a.1[3])));
        marks.truncate(SHAPED);
        let at = |(x, y): (f32, f32)| [x * w as f32, y * h as f32];
        let candidates: Vec<Candidate> = (marks.iter())
            .map(|(m, b)| Candidate {
                key: m.place,
                tier: m.tier,
                bounds: *b,
                top: at(m.top),
                face: m.face.map(at),
                size: [6. * m.text.len() as f32, 14.],
            })
            .collect();
        let placed = city_labels::place(&candidates, [w as f32, h as f32], &[], &[]).len();
        let names_ms = ms(t);
        // Hover: the box under the pointer, at 200 points of the picture.
        let t = Instant::now();
        let hits = (0..200)
            .filter(|i| first.scene.hit((i % 20) as f32 / 20. + 0.02, (i / 20) as f32 / 10. + 0.05).is_some())
            .count();
        let hit_ms = ms(t) / 200.;
        let rss_city = rss_mb();
        // GPU bytes kept: instances, and the targets of the half-size picture (4× colour and depth,
        // resolve, read buffer).
        let (hw, hh) = (u64::from(w / 2), u64::from(h / 2));
        // Of the boxes drawn (`lod`), not all of them.
        let shown = first.scene.blocks.iter().enumerate().filter(|(i, _)| first.scene.is_shown(*i)).count();
        let gpu_mb = (shown as u64 * 64 + hw * hh * 4 * (4 + 4 + 1 + 1)) as f64 / 1048576.;
        let mut stages: HashMap<&str, Vec<f64>> = HashMap::new();
        let mut kept = Some(first);
        let (mut flips, mut drawn) = (0usize, Vec::new());
        key.moving = true;
        for _ in 0..240 {
            view = view.orbited(1.5, 0.);
            set(&mut key, view);
            let started = Instant::now();
            let (made, next) =
                make(gpu, &key, plan, &mut last, Some(detail), None, Instant::now(), None, &mut picks).unwrap();
            detail = next;
            let total = ms(started);
            // Boxes shown or hidden by a level of detail since the last picture: none in a turn.
            let was = kept.as_ref().map(|k| &k.scene.shown);
            flips += was.map_or(0, |was| was.iter().zip(&made.scene.shown).filter(|(a, b)| a != b).count());
            drawn.push(made.scene.shown.iter().filter(|s| **s).count());
            // The picture it replaces is let go, as `read_city` retires it.
            let dropped = Instant::now();
            drop(kept.replace(made));
            stages.entry("drop old").or_default().push(ms(dropped));
            stages.entry("picture total").or_default().push(total);
        }
        let trace = crate::trace::jsonl();
        let events = |skip: usize, w: u64| -> Vec<serde_json::Value> {
            (trace.lines().skip(skip))
                .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
                .filter(|e| e["ev"] == "city_picture" && e["w"] == w)
                .collect()
        };
        let pictures = events(skip, u64::from(w / 2));
        let marks_ms: f64 = (trace.lines().skip(skip))
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .find(|e| e["ev"] == "city_marks")
            .and_then(|e| e["us"].as_f64())
            .unwrap_or(0.)
            / 1e3;
        for field in ["scene_us", "boxes_us", "alloc_us", "gpu_us", "copy_us", "image_us"] {
            let v = pictures.iter().filter_map(|e| e[field].as_f64()).map(|us| us / 1e3).collect();
            stages.insert(field.trim_end_matches("_us"), v);
        }
        // The same turn with opaque buildings: the GPU's time without glass.
        key.glass = false;
        let skip = crate::trace::jsonl().lines().count();
        for _ in 0..60 {
            view = view.orbited(1.5, 0.);
            set(&mut key, view);
            detail =
                make(gpu, &key, plan, &mut last, Some(detail), None, Instant::now(), None, &mut Vec::new()).unwrap().1;
        }
        let trace = crate::trace::jsonl();
        let opaque: Vec<f64> = (trace.lines().skip(skip))
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|e| e["ev"] == "city_picture" && e["w"] == u64::from(w / 2) && e["rise"] == 1000)
            .skip(1)
            .filter_map(|e| e["gpu_us"].as_f64().map(|us| us / 1e3))
            .collect();
        stages.insert("gpu, no glass", opaque);
        println!("{blocks} boxes ({districts} districts, {} buildings)", buildings.len());
        println!(
            "once (ms): layout {layout_ms:.1}, folder colours {tints_ms:.1}, kinds {kinds_ms:.1}, boxes {boxes_ms:.1}; first picture at rest {rest_ms:.1} \
             (of it, what may be named {marks_ms:.1}); names placed {names_ms:.1} ({placed} of {} candidates)",
            candidates.len()
        );
        println!(
            "hover: {hit_ms:.2} ms a hit test ({hits} of 200 on a box); memory: RSS +{:.0} MB, GPU ~{gpu_mb:.0} MB",
            rss_city - rss_before
        );
        println!(
            "fitted picture {w}×{h}: buildings under 1 px {} ({:.0}%), under 2 px {}, under 4 px {}",
            under(1.),
            100. * under(1.) as f64 / buildings.len().max(1) as f64,
            under(2.),
            under(4.)
        );
        drawn.sort_unstable();
        println!(
            "turn: boxes drawn {} of {blocks} (median); boxes shown or hidden by a level change during it: {flips}",
            drawn.get(drawn.len() / 2).copied().unwrap_or(0)
        );
        println!("turn: 240 pictures at {}×{} (half size), ms", w / 2, h / 2);
        println!("| stage | mean | p50 | p95 | p99 | max | over 16.7 | over 33 |");
        println!("|---|---|---|---|---|---|---|---|");
        for name in ["scene", "boxes", "alloc", "gpu", "gpu, no glass", "copy", "image", "drop old", "picture total"] {
            if let Some(v) = stages.get_mut(name) {
                print_stage(name, v);
            }
        }
    }

    /// A folder not read yet draws its grid alone (`EMPTY`): a picture with no box, its lines on it.
    #[test]
    fn an_empty_plan_draws_the_grid_alone() {
        let Ok(gpu) = Gpu::new() else { return };
        let key = Key {
            theme: crate::look::id(),
            dir: "made-up".into(),
            plan: Arc::as_ptr(&EMPTY) as usize,
            lit: Vec::new(),
            size: (400, 250),
            glass: true,
            rest: Default::default(),
            synthwave: false,
            rise: 1000,
            view: {
                let v = View::default();
                bits(&v)
            },
            lower: space::LOWER.to_bits(),
            room: [0; 2],
            folders: Vec::new(),
            moving: false,
            detail_at: 0,
            calm: false,
            live: false,
            walls: true,
            scale: 200,
            close: false,
            kinds: true,
            dots: false,
            changes: Changes::default(),
            perched: Vec::new(),
            worked: Vec::new(),
            open: None,
            ranges: None,
            heat: None,
        };
        assert!(key.grid());
        let (made, _) =
            make(&gpu, &key, &EMPTY, &mut Layouts::new(), None, None, Instant::now(), None, &mut Vec::new())
                .expect("the grid's picture");
        assert_eq!(made.scene.blocks.len(), 1, "its ground alone");
        let picture = gpu.render(&made.scene, 400, 250, 1., true, &[]).expect("drawn");
        let bg = crate::boxes_gpu::rgb(crate::look::on_dark::hex(theme::BACKGROUND)).map(|c| (c * 255.).round() as i32);
        let lit = picture.bgra.chunks(4).filter(|p| (i32::from(p[1]) - bg[1]).abs() > 8).count();
        assert!(lit > 1000, "grid lines drawn: {lit} pixels");
    }

    /// A slow zoom from the whole city to a few files, a frame each 16 ms, as levels of detail
    /// open: how many boxes each frame shows or hides, and that no box moves or resizes on the
    /// plan (only heights change). `CITY_PICTURE`: a folder for four of its frames as BMPs.
    /// `cargo test -p ottospace --release -- --ignored a_zoom_opens_detail --nocapture`.
    #[test]
    #[ignore = "needs a GPU; prints counts"]
    fn a_zoom_opens_detail() {
        let gpu = Gpu::new().expect("a GPU");
        let plan = Arc::new(atlas::atlas(&atlas::repo(&made_up_repo(60_000, 8_160, 9))));
        let mut key = Key {
            theme: crate::look::id(),
            dir: "made-up".into(),
            plan: 1,
            lit: Vec::new(),
            size: (1600, 1000),
            glass: true,
            rest: Default::default(),
            synthwave: false,
            rise: 1000,
            view: [0; 7],
            lower: space::LOWER.to_bits(),
            room: [0; 2],
            folders: Vec::new(),
            moving: false,
            detail_at: 0,
            calm: false,
            live: false,
            walls: false,
            scale: 100,
            close: false,
            kinds: false,
            dots: false,
            changes: Changes::default(),
            perched: Vec::new(),
            worked: Vec::new(),
            open: None,
            ranges: None,
            heat: None,
        };
        let mut last = Layouts::new();
        let mut detail = None;
        let mut view = View::default();
        let (mut was, mut first): (Option<Vec<bool>>, Option<Vec<[f32; 4]>>) = (None, None);
        let (mut most, mut moved, mut drawn) = (0usize, 0f32, Vec::new());
        for frame in 0..200 {
            view.zoom = 0.985f32.powi(frame);
            key.view = bits(&view);
            let (made, next) =
                make(&gpu, &key, &plan, &mut last, detail.take(), None, Instant::now(), None, &mut Vec::new()).unwrap();
            detail = Some(next);
            let rects: Vec<[f32; 4]> =
                made.scene.blocks.iter().map(|b| [b.min[0], b.min[2], b.max[0], b.max[2]]).collect();
            let first = first.get_or_insert_with(|| rects.clone());
            moved = moved.max(
                rects
                    .iter()
                    .zip(first.iter())
                    .map(|(a, b)| (0..4).map(|k| (a[k] - b[k]).abs()).fold(0., f32::max))
                    .fold(0., f32::max),
            );
            if let Some(was) = &was {
                most = most.max(was.iter().zip(&made.scene.shown).filter(|(a, b)| a != b).count());
            }
            drawn.push(made.scene.shown.iter().filter(|s| **s).count());
            if let (true, Some(dir)) = ([0, 80, 140, 199].contains(&frame), std::env::var_os("CITY_PICTURE")) {
                let (w, h) = key.render_size();
                let bgra = made.image.as_bytes(0).unwrap().to_vec();
                let picture =
                    Picture { width: w, height: h, bgra, gpu_us: 0, copy_us: 0, prep_us: 0, boxes_us: 0, alloc_us: 0 };
                std::fs::write(
                    Path::new(&dir).join(format!("zoom-{frame:03}.bmp")),
                    crate::city_gpu::tests::bmp(&picture),
                )
                .unwrap();
            }
            was = Some(made.scene.shown.clone());
            std::thread::sleep(Duration::from_millis(16));
        }
        println!(
            "zoom 1 → {:.3}, 200 frames: boxes drawn {} → {} of {}; most boxes shown or hidden in one frame {most}; largest move of any box on the plan {moved}",
            view.zoom,
            drawn[0],
            drawn[199],
            first.map_or(0, |f| f.len())
        );
        assert_eq!(moved, 0.);
    }

    /// git counts a commit's lines, with each file's size there; a file git calls binary has none.
    #[test]
    fn git_counts_the_lines_it_tracks() {
        let scratch = crate::scratch::Scratch::dir(&format!("ottospace-city-git-lines-{}", std::process::id()));
        let top = scratch.as_ref().join("repo");
        std::fs::create_dir_all(top.join("src")).unwrap();
        std::fs::write(top.join("src/a.rs"), "1\n2\n3\n").unwrap();
        std::fs::write(top.join("b.bin"), b"\0\x01").unwrap();
        std::fs::write(top.join("c.js"), "x\n").unwrap();
        std::fs::write(top.join(".gitattributes"), "c.js -diff\n").unwrap();
        let git = |args: &[&str]| {
            let run = std::process::Command::new("git").arg("-C").arg(&top).args(args).status().unwrap();
            assert!(run.success());
        };
        git(&["init", "-q"]);
        git(&["add", "-f", "."]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "-c", "core.hooksPath=/dev/null", "commit", "-qm", "c"]);
        let (late, no) = (Instant::now() + TIMEOUT, &|| false);
        let committed = committed_lines(&top, &head(&top, late, no).unwrap(), late, no).unwrap();
        assert_eq!(committed.get("src/a.rs"), Some(&(6, 3)));
        assert_eq!((committed.get("b.bin"), committed.get("c.js")), (None, None), "binary to git: read");
    }

    /// Lines as the owner's city counts them; an empty, binary or missing file has none.
    #[test]
    fn a_files_lines_are_counted_as_the_owners_city_counts_them() {
        let scratch = crate::scratch::Scratch::dir(&format!("ottospace-city-lines-{}", std::process::id()));
        let at = |name: &str, bytes: &[u8]| {
            let path = scratch.as_ref().join(name);
            std::fs::write(&path, bytes).unwrap();
            lines(&path)
        };
        assert_eq!((at("a", b"a\nb\n"), at("b", b"a\nb"), at("c", b"a"), at("d", b"")), (3, 2, 1, 0));
        assert_eq!((at("e", b"a\0b\n"), lines(&scratch.as_ref().join("none"))), (0, 0));
        assert_eq!(at("f", &b"x\n".repeat(70_000)), MOST_LINES + 1);
    }

    /// How long a checkout's read takes, for the design note's costs. `CITY_BENCH`: folders,
    /// `:` between them. `cargo test -p ottospace --release -- --ignored a_read_is_timed --nocapture`.
    #[test]
    #[ignore = "prints timings of the folders CITY_BENCH names; run it by name, in release"]
    fn a_read_is_timed() {
        for dir in std::env::var("CITY_BENCH").unwrap_or_default().split(':').filter(|dir| !dir.is_empty()) {
            let top = Path::new(dir).canonicalize().unwrap();
            let roots = [top.to_string_lossy().into_owned()];
            let (started, mut kept) = (Instant::now(), Kept::default());
            let places = read(&top, &roots, &Rules::default(), &mut kept, &|| false).map(|atlas| atlas.places.len());
            let all = started.elapsed().as_secs_f64() * 1000.;
            // Its tab closed as it read: how long until the read lets go.
            let at = Instant::now();
            drop(read(&top, &roots, &Rules::default(), &mut Kept::default(), &|| true));
            println!("{dir}: a read whose place closed ends in {:.0} ms", at.elapsed().as_secs_f64() * 1e3);
            // Read again, nothing changed: what is kept is not read again.
            let started = Instant::now();
            read(&top, &roots, &Rules::default(), &mut kept, &|| false);
            let again = started.elapsed().as_secs_f64() * 1000.;
            // Its parts: the list (and a stat each), every file's lines, the log.
            let ms = |since: Instant| since.elapsed().as_secs_f64() * 1000.;
            let started = Instant::now();
            let (files, _) =
                checkout_files(&top, &roots, (MOST_FILES, MOST_BYTES, TIMEOUT), true, &[], &|_| true, &|| false)
                    .unwrap();
            let listed = ms(started);
            let started = Instant::now();
            let lines: u64 = files.iter().map(|(name, _)| lines(&top.join(name))).sum();
            let counted = ms(started);
            let started = Instant::now();
            let (late, no) = (Instant::now() + TIMEOUT, &|| false);
            let at = head(&top, late, no);
            let by_git = at.as_deref().and_then(|at| committed_lines(&top, at, late, no)).unwrap_or_default();
            let by_git = (by_git.values().map(|(_, lines)| lines).sum::<u64>(), ms(started));
            let started = Instant::now();
            let commits = history(&top, at.as_deref(), Instant::now() + TIMEOUT, no).0.files.len();
            let logged = ms(started);
            println!(
                "{} files, {places:?} places in {all:.1} ms (again {again:.1}): list {listed:.1}, {lines} lines \
                 {counted:.1} (git: {} in {:.1}), commits of {commits} files {logged:.1}",
                files.len(),
                by_git.0,
                by_git.1
            );
        }
    }
}
