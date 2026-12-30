//! A small read, again and again, of the pull requests on show (`Model::prs_watched`): where GitHub has each, through the
//! user's `gh`, one request of a repository. What moved is read in full (`prs`), as the core says.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::prs::{self, Heads};
use ottospace_core::{Action, Origin};

use crate::Workspace;

/// GitHub allows 5000 points an hour; one read is 1.
const EVERY: Duration = Duration::from_secs(20);
const TIMEOUT: Duration = Duration::from_secs(10);
/// How long a missing or logged-out gh is believed.
const RECHECK: Duration = Duration::from_secs(5 * 60);

type Job = (String, Vec<u32>);

pub struct Watcher {
    /// None in a test run that did not ask for it.
    jobs: Option<Sender<Job>>,
    came: Receiver<(String, Option<Heads>)>,
    /// What each repository was last asked, when, and whether it answered.
    asked: HashMap<String, (Vec<u32>, Instant, bool)>,
    every: Duration,
}

impl Watcher {
    pub fn new() -> Self {
        let (jobs, inbox) = channel::<Job>();
        let (done, came) = channel();
        let test = std::env::var_os("OTTOSPACE_E2E").is_some();
        let on = !test || std::env::var_os("OTTOSPACE_PRS_WATCH").is_some();
        if on {
            std::thread::spawn(move || {
                let mut ready: Option<(Result<PathBuf, &'static str>, Instant)> = None;
                for (repo, numbers) in inbox {
                    if ready.as_ref().is_none_or(|(gh, at)| gh.is_err() && at.elapsed() >= RECHECK) {
                        ready = Some((crate::prs::gh(), Instant::now()));
                    }
                    let gh = ready.as_ref().and_then(|(gh, _)| gh.as_ref().ok());
                    let heads = gh.and_then(|gh| read(gh, &repo, &numbers));
                    if done.send((repo, heads)).is_err() {
                        return;
                    }
                    ottospace_mac::wake::post();
                }
            });
        }
        let every = if test { Duration::from_secs(1) } else { EVERY };
        Self { jobs: on.then_some(jobs), came, asked: HashMap::new(), every }
    }
}

fn read(gh: &std::path::Path, repo: &str, numbers: &[u32]) -> Option<Heads> {
    let mut ask = crate::prs::command(gh);
    // gh fills `{owner}` and `{repo}` in, as its `pr list` picks the repository.
    ask.current_dir(repo).args(["api", "graphql", "-F", "owner={owner}", "-F", "name={repo}", "-f"]);
    ask.arg(format!("query={}", prs::heads_query(numbers)));
    let said = crate::child::run(ask, TIMEOUT, 256 * 1024).ok().filter(|said| said.ok)?;
    prs::heads(&said.out, numbers)
}

impl Workspace {
    /// Whether failed reads of `repo` are told of by its small ones: what was known stays on show.
    pub(crate) fn prs_watching(&self, repo: &str) -> bool {
        self.prs_watcher.jobs.is_some() && self.model.prs_watched().iter().any(|(of, _)| of == repo)
    }

    /// Asks for each repository on show that is due, and takes what came.
    pub(crate) fn tick_prs_watch(&mut self, window: &Window, cx: &mut Context<Self>) {
        let watcher = &mut self.prs_watcher;
        let Some(jobs) = &watcher.jobs else { return };
        if crate::config::live().repos_prs.unwrap_or_default() == prs::Setting::Off {
            return;
        }
        for (repo, numbers) in self.model.prs_watched() {
            let last = watcher.asked.get(&repo);
            // One at a time; others on show: at once.
            let due = last.is_none_or(|(of, at, came)| *came && (*of != numbers || at.elapsed() >= watcher.every));
            if due && jobs.send((repo.clone(), numbers.clone())).is_ok() {
                watcher.asked.insert(repo, (numbers, Instant::now(), false));
            }
        }
        for (repo, heads) in watcher.came.try_iter().collect::<Vec<_>>() {
            if let Some((_, _, came)) = self.prs_watcher.asked.get_mut(&repo) {
                *came = true;
            }
            if heads.is_some() {
                self.prs.checked(&repo, crate::now_ms());
            }
            self.dispatch(Action::PrsWatched { repo, heads }, Origin::System, window, cx);
            cx.notify();
        }
    }
}
