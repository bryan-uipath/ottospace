//! Each listed GitHub repository's open pull requests, read with `gh pr list` on a thread of its
//! own while the Repos section is open (or the open chat's repository's): read-only, with a fixed argv, and nothing gh says is
//! ever an argument or a path. What they mean, and when they are read, is the core's (`prs`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ottospace_core::prs::{self, Branch, Pr};

/// How long gh and git may take for one repository.
const TIMEOUT: Duration = Duration::from_secs(20);
/// And to list every open pull request: a page of 100 at a time, up to 4 s each in a busy repository.
const LIST_TIMEOUT: Duration = Duration::from_secs(90);
/// Why there is no gh to run: none found, or (a test run) no `OTTOSPACE_GH`.
pub const NO_GH: &str = "gh is not installed";
/// How long a missing or logged-out gh is believed before it is looked for again.
pub const RECHECK: Duration = Duration::from_secs(5 * 60);

/// One repository to read: its path, and each checkout's folder and branch.
struct Job {
    repo: String,
    checkouts: Vec<(String, String)>,
    /// Each pull request's files and who opened it too (its city shows them).
    files: bool,
    /// Asked for now: the user's ↻, or one on show moved (`Effect::PrsRefresh`).
    pressed: bool,
}

/// What a read came to.
pub struct Read {
    pub repo: String,
    pub result: Result<(Vec<Pr>, Vec<Branch>), &'static str>,
    /// Their files came too.
    filed: bool,
    /// The answer to `Reader::refresh`.
    pub pressed: bool,
    /// The checks of a checkout's own pull request did not come: those shown are from before.
    pub unchecked: bool,
}

/// The reader thread, and when each repository was last asked for.
pub struct Reader {
    jobs: Sender<Job>,
    reads: Receiver<Read>,
    last: HashMap<String, u64>,
    /// Each repository's checkouts at its last read: a change reads it again at once.
    seen: HashMap<String, Vec<(String, String)>>,
    /// The Repos section was open at the last look: its opening reads again.
    open: bool,
    /// The open chat's repository at the last look: a chat newly on one reads it as an opening.
    chat: Option<String>,
    /// The repositories with a review list on show at the last look: as `chat`.
    reviewed: Vec<String>,
    /// When each one's files were last asked for, and whether they came; none since a read without.
    filed: HashMap<String, (u64, bool)>,
    /// When each one's last good answer came.
    came: HashMap<String, u64>,
}

impl Reader {
    pub fn new() -> Self {
        let (jobs, inbox) = channel::<Job>();
        let (done, reads) = channel();
        std::thread::spawn(move || {
            let mut ready: Option<(Result<PathBuf, &'static str>, Instant)> = None;
            // Each one's files as last read: one failed read never takes them away.
            let mut known: HashMap<String, Vec<Pr>> = HashMap::new();
            // And their checks.
            let mut checked: HashMap<String, Vec<Pr>> = HashMap::new();
            for job in inbox {
                if ready.as_ref().is_none_or(|(gh, at)| gh.is_err() && at.elapsed() >= RECHECK) {
                    ready = Some((gh(), Instant::now()));
                }
                let result = match ready.as_ref().map(|(gh, _)| gh.clone()) {
                    Some(Ok(gh)) => read(&gh, &job, checked.entry(job.repo.clone()).or_default()),
                    Some(Err(why)) => Err(why),
                    None => Err(NO_GH),
                };
                let unchecked = matches!(result, Ok((.., true)));
                let mut result = result.map(|(open, branches, _)| (open, branches));
                let mut filed = false;
                if let (Ok((open, _)), Some((Ok(gh), _))) = (&mut result, &ready)
                    && job.files
                {
                    let came = listed(gh, &job.repo, &["--state", "open", "--limit", "100"], "number,files,author");
                    filed = came.is_some();
                    known.extend(came.map(|files| (job.repo.clone(), files)));
                    prs::with_files(open, known.get(&job.repo).map_or(&[], Vec::as_slice));
                }
                if done.send(Read { repo: job.repo, result, filed, pressed: job.pressed, unchecked }).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        let (last, seen, filed, came) = Default::default();
        Self { jobs, reads, last, seen, open: false, chat: None, reviewed: Vec::new(), filed, came }
    }

    /// What was read since the last look.
    pub fn take(&mut self, now: u64) -> Vec<Read> {
        let reads: Vec<Read> = self.reads.try_iter().collect();
        self.came.extend(reads.iter().filter(|read| read.result.is_ok()).map(|read| (read.repo.clone(), now)));
        for read in reads.iter().filter(|read| read.filed) {
            self.filed.entry(read.repo.clone()).and_modify(|(_, came)| *came = true);
        }
        reads
    }

    /// Asks for each repository of `repos` (path, checkouts) that is due (`prs::due`) and on github.com.
    /// `listed`: the Repos section is open; `chat`: the open chat's repository; `reviewed`: those with
    /// a review list on show; `cities`: those whose own city is, wanting the files: read at once if last read without.
    pub fn ask(
        &mut self,
        listed: bool,
        chat: Option<&str>,
        reviewed: Vec<String>,
        cities: &[String],
        repos: Vec<(String, Vec<(String, String)>)>,
        now: u64,
    ) {
        let (was_listed, was_chat) = (self.open, self.chat.take());
        let was_reviewed = std::mem::replace(&mut self.reviewed, reviewed);
        (self.open, self.chat) = (listed, chat.map(String::from));
        for (repo, checkouts) in repos {
            let opened = (listed && !was_listed)
                || (chat == Some(repo.as_str()) && was_chat.as_deref() != chat)
                || (self.reviewed.contains(&repo) && !was_reviewed.contains(&repo));
            let files = cities.contains(&repo);
            let changed = self.seen.get(&repo).is_some_and(|seen| *seen != checkouts)
                || (files && prs::files_due(self.filed.get(&repo).copied(), now));
            if !prs::due(true, opened, changed, self.last.get(&repo).copied(), now) {
                continue;
            }
            self.send(Job { repo, checkouts, files, pressed: false }, now);
        }
    }

    /// Reads `repo` now, however lately it was (the user's ↻, or one on show moved); `files`: its own city is on show. False: it cannot be,
    /// and no answer comes.
    pub fn refresh(&mut self, repo: String, checkouts: Vec<(String, String)>, files: bool, now: u64) -> bool {
        self.send(Job { repo, checkouts, files, pressed: true }, now)
    }

    /// GitHub said at `now` that what is known of `repo` is all there is, or that more is to be read.
    pub fn checked(&mut self, repo: &str, now: u64) {
        self.came.insert(repo.to_string(), now);
    }

    /// When `repo`'s last good answer came.
    pub fn came(&self, repo: &str) -> Option<u64> {
        self.came.get(repo).copied()
    }

    /// Hands `job` to the reader, if it is on github.com.
    fn send(&mut self, job: Job, now: u64) -> bool {
        self.last.insert(job.repo.clone(), now);
        self.seen.insert(job.repo.clone(), job.checkouts.clone());
        match job.files {
            // Those that came still count: failed, this one is not asked for again in a minute.
            true if job.pressed && self.filed.get(&job.repo).is_some_and(|(_, came)| *came) => {}
            true => drop(self.filed.insert(job.repo.clone(), (now, false))),
            false => drop(self.filed.remove(&job.repo)),
        }
        crate::repos::small_text(&Path::new(&job.repo).join(".git/config"), 64 * 1024)
            .is_some_and(|config| prs::on_github(&config))
            && self.jobs.send(job).is_ok()
    }
}

/// gh, if it is there and logged in to github.com. A test run uses only `OTTOSPACE_GH`, a
/// stand-in: never the user's gh.
pub fn gh() -> Result<PathBuf, &'static str> {
    let gh = found().ok_or(NO_GH)?;
    let mut status = command(&gh);
    status.args(["auth", "status", "--hostname", "github.com"]);
    let said = crate::child::run(status, TIMEOUT, 64 * 1024).map_err(|_| "gh did not answer")?;
    if said.ok { Ok(gh) } else { Err("gh is not logged in (gh auth login)") }
}

/// gh, logged in or not.
pub(crate) fn found() -> Option<PathBuf> {
    match std::env::var_os("OTTOSPACE_E2E") {
        // Absolute: a bare name would be looked up in `PATH`, and could be the user's gh.
        Some(_) => std::env::var_os("OTTOSPACE_GH").map(PathBuf::from).filter(|p| p.is_absolute() && p.is_file()),
        None => crate::child::installed("gh", &[]),
    }
}

/// gh with no prompt, no colour, no update check.
pub fn command(gh: &Path) -> Command {
    let mut command = Command::new(gh);
    for (name, value) in
        [("GH_PROMPT_DISABLED", "1"), ("GH_NO_UPDATE_NOTIFIER", "1"), ("NO_COLOR", "1"), ("GH_SPINNER_DISABLED", "1")]
    {
        command.env(name, value);
    }
    command
}

/// The pull requests of branch `name` in `state` (`all`: open, merged or closed), by gh in the repository's
/// folder. None if gh did not answer, or its answer does not read.
fn branch_prs(gh: &Path, repo: &str, name: &str, state: &str) -> Option<Vec<Pr>> {
    let fields =
        "number,state,headRefName,headRefOid,headRepository,headRepositoryOwner,isCrossRepository,url,title,mergedAt";
    listed(gh, repo, &["--head", name, "--state", state, "--limit", "30"], fields)
}

/// `gh pr list` of `args` in the repository's folder, these `fields` of each.
fn listed(gh: &Path, repo: &str, args: &[&str], fields: &str) -> Option<Vec<Pr>> {
    let mut list = command(gh);
    list.current_dir(repo).args(["pr", "list"]).args(args).args(["--json", fields]);
    let said = crate::child::run(list, TIMEOUT, prs::MAX_BYTES as u64 + 1).ok().filter(|said| said.ok)?;
    prs::parse(&said.out).ok()
}

/// What a pull request's row and hover say of it, slow to read.
const CHECKS: &str = "number,headRefName,headRefOid,mergeable,mergeStateStatus,reviewDecision,statusCheckRollup";

/// One repository: where each checkout's branch pushes and its commit (git), then the open pull
/// requests (gh, in the repository's folder), with the checks of the newest and of the checkouts' own.
/// `checked`: those as last read; one failed read never takes them away.
fn read(gh: &Path, job: &Job, checked: &mut Vec<Pr>) -> Result<(Vec<Pr>, Vec<Branch>, bool), &'static str> {
    let git = |dir: &str, args: &[&str]| {
        let mut command = crate::child::git_read(Path::new(dir));
        command.args(args);
        crate::child::run(command, TIMEOUT, 1024 * 1024).ok().filter(|said| said.ok).map(|said| said.out)
    };
    let config = git(&job.repo, &["config", "--get-regexp", r"^(branch\..*\.(remote|merge)|remote\..*\.url)$"])
        .unwrap_or_default();
    // Most worktrees are made from the default branch: a pull request of it is none of theirs.
    let default = git(&job.repo, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]).unwrap_or_default();
    let default = default.trim().strip_prefix("origin/");
    let mut branches: Vec<Branch> = job
        .checkouts
        .iter()
        .map(|(path, name)| {
            let (slug, tracked) = prs::push_slug(name, &config);
            let oid = git(path, &["rev-parse", "HEAD"]).map(|out| out.trim().to_string());
            let upstream = prs::upstream(name, &config).filter(|to| Some(to.as_str()) != default);
            Branch { path: path.clone(), name: name.clone(), slug, tracked, upstream, oid, prs: None }
        })
        .collect();
    let mut list = command(gh);
    list.current_dir(&job.repo).args([
        "pr",
        "list",
        "--state",
        "open",
        "--limit",
        &prs::MOST_OPEN.to_string(),
        "--json",
        "number,title,isDraft,headRefName,headRefOid,headRepository,headRepositoryOwner,isCrossRepository,\
         baseRefName,url",
    ]);
    let said = crate::child::run(list, LIST_TIMEOUT, prs::MAX_BYTES as u64 + 1).map_err(|_| "gh did not answer")?;
    if !said.ok {
        return Err("gh could not list pull requests");
    }
    let mut open = prs::parse(&said.out).map_err(|_| "gh's answer does not read")?;
    let newest = ["--state", "open", "--limit", &prs::MOST_CHECKED.to_string()];
    let newest = listed(gh, &job.repo, &newest, CHECKS);
    let unanswered = newest.is_none();
    let mut now = newest.unwrap_or_default();
    // One not answered ends it: the list is not held up by each of the rest.
    let mut failed = prs::unchecked(&open, &branches, &now);
    while let Some(name) = failed.last() {
        let args = ["--head", name, "--state", "open", "--limit", "30"];
        let Some(own) = listed(gh, &job.repo, &args, CHECKS) else { break };
        now.extend(own);
        failed.pop();
    }
    let lost = |pr: &Pr| unanswered || pr.head_ref_name.as_ref().is_some_and(|name| failed.contains(name));
    *checked = prs::checks_kept(checked, now, &open, lost);
    prs::with_checks(&mut open, checked);
    // Each linked worktree's branch, all its pull requests (`prs::nothing_to_merge`): a failed
    // read is none, unknown, never "no pull request".
    for branch in branches.iter_mut().filter(|branch| branch.path != job.repo) {
        branch.prs = branch_prs(gh, &job.repo, &branch.name, "all");
        if let Some(upstream) = &branch.upstream {
            let more = branch_prs(gh, &job.repo, upstream, "open");
            branch.prs = branch.prs.take().zip(more).map(|(own, more)| [own, more].concat());
        }
    }
    Ok((open, branches, !failed.is_empty()))
}
