//! The review threads of each pull request whose diff is open, read with `gh api graphql` on a
//! thread of its own: read-only, a fixed query, its variables a listed pull request's. What they
//! mean and where they go is the core's (`pr_threads`, `model::pr_comments`).

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ottospace_core::model::pr_comments::Of;
use ottospace_core::pr_threads::{self, MAX_THREADS, Thread};
use ottospace_core::prs::MAX_BYTES;

/// How long gh may take for one page.
const TIMEOUT: Duration = Duration::from_secs(20);
/// How often an open diff's threads are read again.
const EVERY: Duration = Duration::from_secs(60);

pub struct Reader {
    jobs: Sender<Of>,
    /// What was read; none: that read failed, and what was drawn stays.
    pub reads: Receiver<(Of, Option<Vec<Thread>>)>,
    /// Each pull request on show and when it was last asked for.
    asked: Vec<(Of, Instant)>,
}

impl Reader {
    pub fn new() -> Self {
        let (jobs, inbox) = channel::<Of>();
        let (done, reads) = channel();
        std::thread::spawn(move || {
            let mut gh: Option<PathBuf> = None;
            for of in inbox {
                gh = gh.or_else(|| crate::prs::gh().ok());
                let threads = gh.as_ref().and_then(|gh| read(gh, &of));
                if done.send((of, threads)).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        Self { jobs, reads, asked: Vec::new() }
    }

    /// Asks for each of `viewed` at once when new there, then every `EVERY`.
    pub fn ask(&mut self, viewed: Vec<Of>) {
        self.asked.retain(|(of, _)| viewed.contains(of));
        for of in viewed {
            let had = self.asked.iter().position(|(asked, _)| *asked == of);
            if had.is_some_and(|at| self.asked[at].1.elapsed() < EVERY) {
                continue;
            }
            match had {
                Some(at) => self.asked[at].1 = Instant::now(),
                None => self.asked.push((of.clone(), Instant::now())),
            }
            let _ = self.jobs.send(of);
        }
    }
}

/// Every page of `of`'s threads. None: gh failed, or the pull request is at another commit now.
fn read(gh: &std::path::Path, of: &Of) -> Option<Vec<Thread>> {
    let (owner, name) = of.slug.split_once('/')?;
    let (mut threads, mut after): (Vec<Thread>, Option<String>) = (Vec::new(), None);
    loop {
        let mut ask = crate::prs::command(gh);
        ask.args(["api", "graphql", "--hostname", "github.com", "-f"]).arg(format!("query={}", pr_threads::QUERY));
        ask.arg("-f").arg(format!("owner={owner}")).arg("-f").arg(format!("name={name}"));
        ask.arg("-F").arg(format!("number={}", of.number));
        if let Some(after) = &after {
            ask.arg("-f").arg(format!("after={after}"));
        }
        let said = crate::child::run(ask, TIMEOUT, MAX_BYTES as u64 + 1).ok().filter(|said| said.ok)?;
        let page = pr_threads::parse(&said.out).ok().filter(|page| page.head == of.head)?;
        threads.extend(page.threads);
        // A page that starts where it did would never end.
        if page.next.is_none() || page.next == after || threads.len() >= MAX_THREADS {
            threads.truncate(MAX_THREADS);
            return Some(threads);
        }
        after = page.next;
    }
}
