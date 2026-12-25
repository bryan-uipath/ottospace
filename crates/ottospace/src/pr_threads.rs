//! The review threads and description of each pull request whose diff or review list is open, read with `gh api graphql` on a
//! thread of its own: a fixed query, its variables a listed pull request's. What they mean and
//! where they go is the core's (`pr_threads`, `model::pr_comments`). The user's reviews are posted
//! on the same thread (`review_post`), so no read is older than what was posted.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ottospace_core::model::Action;
use ottospace_core::model::pr_comments::Of;
use ottospace_core::model::pr_post::{Left, Outcome, Submission};
use ottospace_core::pr_threads::{self, MAX_THREADS, PAGES, Thread};
use ottospace_core::prs::MAX_BYTES;

/// How long gh may take for one page.
const TIMEOUT: Duration = Duration::from_secs(20);
/// How often an open diff's threads are read again.
const EVERY: Duration = Duration::from_secs(60);

enum Job {
    Read(Of),
    Post(Box<Submission>, Option<Left>),
    /// A thread resolved, or reopened.
    Resolve(Of, String, bool),
}

/// What a pull request's read gave: its threads, whether the user opened it, its description.
type Said = (Vec<Thread>, bool, String);

/// What a job came to: the threads read; none: that read failed, and what was drawn stays.
struct Done {
    ended: Option<Action>,
    of: Of,
    threads: Option<Said>,
}

pub struct Reader {
    jobs: Sender<Job>,
    reads: Receiver<Done>,
    /// Each pull request on show and when its last read ended; none: one is on its way.
    asked: Vec<(Of, Option<Instant>)>,
}

impl Reader {
    pub fn new() -> Self {
        let (jobs, inbox) = channel::<Job>();
        let (done, reads) = channel();
        std::thread::spawn(move || {
            let mut gh: Option<PathBuf> = None;
            for job in inbox {
                let found = gh.take().map_or_else(crate::prs::gh, Ok);
                let (mut ended, of) = match job {
                    Job::Read(of) => (None, of),
                    Job::Post(submission, left) => {
                        let outcome = match &found {
                            Ok(gh) => crate::review_post::post(gh, &submission, left.as_ref()),
                            Err(why) => Outcome::Failed { why: why.to_string(), left: left.map(|left| left.review) },
                        };
                        (Some(Action::ReviewPosted { outcome }), submission.of)
                    }
                    Job::Resolve(of, thread, resolved) => {
                        let turns = match &found {
                            Ok(gh) => crate::review_post::resolve(gh, &thread, resolved),
                            Err(why) => Err(why.to_string()),
                        };
                        (Some(Action::ThreadResolved { of: of.clone(), thread, resolved, turns }), of)
                    }
                };
                gh = found.ok();
                // Said at once: the read may be slow.
                if let Some(Action::ThreadResolved { turns: Ok(_), .. }) = &ended {
                    let _ = done.send(Done { ended: ended.take(), of: of.clone(), threads: None });
                    ottospace_mac::wake::post();
                }
                let threads = gh.as_ref().and_then(|gh| read(gh, &of));
                // Its answer lost, but done all the same.
                if let (Some(Action::ThreadResolved { thread, resolved, turns, .. }), Some((all, ..))) =
                    (&mut ended, &threads)
                    && let Some(now) = all.iter().find(|t| t.id == *thread && t.resolved == *resolved)
                {
                    *turns = Ok(now.turns);
                }
                if done.send(Done { ended, of, threads }).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        Self { jobs, reads, asked: Vec::new() }
    }

    /// What was posted and read since the last look.
    pub fn take(&mut self) -> Vec<Action> {
        let mut all = Vec::new();
        for Done { ended, of, threads } in self.reads.try_iter() {
            self.asked.iter_mut().filter(|(asked, _)| *asked == of).for_each(|(_, at)| *at = Some(Instant::now()));
            all.extend(ended);
            all.extend(threads.map(|(threads, mine, brief)| Action::SetPrThreads { of, threads, mine, brief }));
        }
        all
    }

    /// `Effect::ReviewPost`.
    pub fn post(&self, submission: Submission, left: Option<Left>) {
        let _ = self.jobs.send(Job::Post(Box::new(submission), left));
    }

    /// `Effect::ThreadResolve`.
    pub fn resolve(&self, of: Of, thread: String, resolved: bool) {
        let _ = self.jobs.send(Job::Resolve(of, thread, resolved));
    }

    /// Asks for each of `viewed` at once when new there, then `EVERY` after its last read.
    pub fn ask(&mut self, viewed: Vec<Of>) {
        self.asked.retain(|(of, _)| viewed.contains(of));
        for of in viewed {
            let had = self.asked.iter().position(|(asked, _)| *asked == of);
            if had.is_some_and(|at| self.asked[at].1.is_none_or(|read| read.elapsed() < EVERY)) {
                continue;
            }
            match had {
                Some(at) => self.asked[at].1 = None,
                None => self.asked.push((of.clone(), None)),
            }
            let _ = self.jobs.send(Job::Read(of));
        }
    }
}

/// Every page of `of`'s threads, and its description. None: gh failed, or the pull request is at another commit now.
fn read(gh: &std::path::Path, of: &Of) -> Option<Said> {
    let (owner, name) = of.slug.split_once('/')?;
    let (mut threads, mut after): (Vec<Thread>, Option<String>) = (Vec::new(), None);
    let mut sizes = PAGES.into_iter();
    let mut first = sizes.next()?;
    loop {
        let mut ask = crate::prs::command(gh);
        ask.args(["api", "graphql", "--hostname", "github.com", "-f"]).arg(format!("query={}", pr_threads::QUERY));
        ask.arg("-f").arg(format!("owner={owner}")).arg("-f").arg(format!("name={name}"));
        ask.arg("-F").arg(format!("number={}", of.number));
        ask.arg("-F").arg(format!("first={first}"));
        if let Some(after) = &after {
            ask.arg("-f").arg(format!("after={after}"));
        }
        let said = crate::child::run(ask, TIMEOUT, MAX_BYTES as u64 + 1).ok()?;
        // Too long: its threads fewer at a time.
        if said.out.len() > MAX_BYTES {
            first = sizes.next()?;
            continue;
        }
        let said = Some(said).filter(|said| said.ok)?;
        let page = pr_threads::parse(&said.out).ok().filter(|page| page.head == of.head)?;
        threads.extend(page.threads);
        // A page that starts where it did would never end.
        if page.next.is_none() || page.next == after || threads.len() >= MAX_THREADS {
            threads.truncate(MAX_THREADS);
            return Some((threads, page.mine, page.brief));
        }
        after = page.next;
    }
}
