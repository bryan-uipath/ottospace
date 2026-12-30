//! A small read, again and again, of the pull requests on show (`Model::prs_watched`): where GitHub has each, through the
//! user's `gh`, one request of a repository. What moved is read in full (`prs`), as the core says.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::model::stack_watch::{Fresh, Watched};
use ottospace_core::prs::{self, Heads};
use ottospace_core::{Action, Origin};

use crate::Workspace;

/// GitHub allows 5000 points an hour; one read is 1.
const EVERY: Duration = Duration::from_secs(20);
const TIMEOUT: Duration = Duration::from_secs(10);
/// The most asked for in one request.
const MOST: usize = 50;

pub struct Watcher {
    /// None in a test run that did not ask for it.
    jobs: Option<Sender<Watched>>,
    came: Receiver<(String, Result<Heads, &'static str>)>,
    /// What each repository was last asked, when, and whether it answered.
    asked: HashMap<String, (Vec<u32>, Instant, bool)>,
    every: Duration,
}

impl Watcher {
    pub fn new() -> Self {
        let (jobs, inbox) = channel::<Watched>();
        let (done, came) = channel();
        let test = std::env::var_os("OTTOSPACE_E2E").is_some();
        let on = !test || std::env::var_os("OTTOSPACE_PRS_WATCH").is_some();
        if on {
            std::thread::spawn(move || {
                let mut ready: Option<(Result<PathBuf, &'static str>, Instant)> = None;
                for of in inbox {
                    if ready.as_ref().is_none_or(|(gh, at)| gh.is_err() && at.elapsed() >= crate::prs::RECHECK) {
                        ready = Some((crate::prs::gh(), Instant::now()));
                    }
                    let heads = match ready.as_ref().map(|(gh, _)| gh) {
                        Some(Ok(gh)) => read(gh, &of).ok_or("GitHub did not answer"),
                        Some(Err(why)) => Err(*why),
                        None => Err(crate::prs::NO_GH),
                    };
                    if done.send((of.repo, heads)).is_err() {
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

fn read(gh: &std::path::Path, of: &Watched) -> Option<Heads> {
    let (owner, name) = of.slug.split_once('/')?;
    let some = |numbers: &[u32]| {
        let mut ask = crate::prs::command(gh);
        ask.args(["api", "graphql", "--hostname", "github.com", "-f"]).arg(format!("query={}", prs::heads_query(numbers)));
        ask.arg("-f").arg(format!("owner={owner}")).arg("-f").arg(format!("name={name}"));
        let said = crate::child::run(ask, TIMEOUT, 256 * 1024).ok().filter(|said| said.ok)?;
        prs::heads(&said.out, numbers)
    };
    let all: Option<Vec<Heads>> = of.numbers.chunks(MOST).map(some).collect();
    Some(all?.concat())
}

impl Workspace {
    /// What the line under the strip at `root` says; none where nothing is asked by itself.
    pub(crate) fn stack_fresh(&self, root: &str) -> Option<Fresh> {
        self.prs_watcher.jobs.as_ref().and_then(|_| self.model.stack_fresh(root))
    }

    /// Whether failed reads of `repo` are told of by its small ones: what was known stays on show.
    pub(crate) fn prs_watching(&self, repo: &str) -> bool {
        self.prs_watcher.jobs.is_some() && self.model.prs_watched().iter().any(|of| of.repo == repo)
    }

    /// Asks for each repository on show that is due, and takes what came.
    pub(crate) fn tick_prs_watch(&mut self, window: &Window, cx: &mut Context<Self>) {
        let watcher = &mut self.prs_watcher;
        let Some(jobs) = &watcher.jobs else { return };
        if crate::config::live().repos_prs.unwrap_or_default() == prs::Setting::Off {
            return;
        }
        let watched = self.model.prs_watched();
        // One newly on show is asked for at once. One at a time.
        watcher.asked.retain(|repo, (.., came)| !*came || watched.iter().any(|of| of.repo == *repo));
        for of in watched {
            let last = watcher.asked.get(&of.repo);
            let due =
                last.is_none_or(|(had, at, came)| *came && (*had != of.numbers || at.elapsed() >= watcher.every));
            if due && jobs.send(of.clone()).is_ok() {
                watcher.asked.insert(of.repo, (of.numbers, Instant::now(), false));
            }
        }
        for (repo, answer) in watcher.came.try_iter().collect::<Vec<_>>() {
            if let Some((_, _, came)) = self.prs_watcher.asked.get_mut(&repo) {
                *came = true;
            }
            if answer.is_ok() {
                self.prs.checked(&repo, crate::now_ms());
            }
            self.dispatch(Action::PrsWatched { repo, came: answer }, Origin::System, window, cx);
            cx.notify();
        }
    }
}
