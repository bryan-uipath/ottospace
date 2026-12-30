//! A stack's commits: which are on this Mac (`Model::stack_asks`), and Fetch stack (`Effect::StackFetch`, the user's
//! press alone) through the user's `git`, a fixed argv, into refs of ours: never `origin/*`, which their
//! `git push --force-with-lease` trusts to be what they have seen. And Update (`Effect::StackUpdate`, the same), which
//! moves the checked-out branch forward, `origin`'s with it: the user then has those commits. Design: `docs/ai/review/stacks.md`.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::model::stack_fetch::{Stack, Why};
use ottospace_core::model::stack_update as own;
use ottospace_core::review::{OURS, ours_pr, ours_root};
use ottospace_core::{Action, Origin};

use crate::Workspace;

const READ_TIME: Duration = Duration::from_secs(10);
/// The longest a fetch may run before it is stopped as a failure.
const FETCH_TIME: Duration = Duration::from_secs(5 * 60);
/// And the user's files being written: LFS may fetch some.
const MOVE_TIME: Duration = Duration::from_secs(60 * 60);
const MOST: u64 = 1024 * 1024;
/// How often each stack on show is checked again: the user's own fetch may have come.
const EVERY: Duration = Duration::from_secs(15);

/// What a job found.
enum Came {
    /// Of the check of `round`; none: git could not say.
    Seen {
        round: u64,
        root: String,
        stack: Stack,
        seen: Option<Seen>,
    },
    Fetched {
        root: String,
        why: Option<Why>,
    },
    /// Of the checkout at `root` and its pull request's commit; none: git could not say.
    Own {
        round: u64,
        root: String,
        oid: String,
        how: Option<own::Own>,
    },
    Updated {
        root: String,
        came: Result<u32, Why>,
        /// What git said where it failed.
        words: String,
    },
}

/// The commits missing, the refs of ours here, and which of `Stack::on` lack the one they are on.
type Seen = (Vec<String>, Vec<String>, Vec<usize>);

/// A check asked, not to be asked again: under way, or `failed` till the next look at all.
struct Asked {
    root: String,
    stack: Stack,
    failed: bool,
}

pub struct Fetcher {
    done: Sender<Came>,
    came: Receiver<Came>,
    asked: Vec<Asked>,
    /// Checks of a checkout's own commit under way, or failed till the next look at all.
    owns: Vec<(String, String)>,
    all: Instant,
    /// Another once a fetch ends: a check begun before it saw what was here then.
    round: u64,
}

impl Fetcher {
    pub fn new() -> Self {
        let (done, came) = channel();
        Self { done, came, asked: Vec::new(), owns: Vec::new(), all: Instant::now(), round: 0 }
    }

    fn run(&self, job: impl FnOnce() -> Came + Send + 'static) {
        let done = self.done.clone();
        std::thread::spawn(move || {
            if done.send(job()).is_ok() {
                ottospace_mac::wake::post();
            }
        });
    }

    /// `Effect::StackFetch`.
    pub fn fetch(&self, root: String, stack: Stack, keep: Option<Vec<String>>, roots: Vec<String>) {
        self.run(move || {
            let top = crate::explorer_pane::listed_top(&root, &roots);
            let why = match top {
                Some(top) => fetch(&top, &stack, keep.as_deref()).err(),
                None => Some(Why::Unlisted),
            };
            Came::Fetched { root, why }
        })
    }

    /// `Effect::StackUpdate`.
    pub fn update(&self, root: String, branch: String, oid: String, head: String, roots: Vec<String>) {
        self.run(move || {
            let top = crate::explorer_pane::listed_top(&root, &roots);
            let mut words = String::new();
            let came = top.ok_or(Why::Unlisted).and_then(|top| forward(&top, &branch, &oid, &head, &mut words));
            Came::Updated { root, came, words }
        })
    }
}

/// A read of `top`: local objects only, a partial clone fetches nothing.
pub(crate) fn read(top: &Path) -> Command {
    let mut git = crate::child::git_read(top);
    git.env("GIT_NO_LAZY_FETCH", "1");
    git
}

/// How `stack` is in `top`; none: git could not say.
fn check(top: &Path, stack: &Stack) -> Option<Seen> {
    let mut ask = read(top);
    ask.args(["cat-file", "--batch-check"]);
    let input: String = stack.prs.iter().map(|(oid, _)| format!("{oid}\n")).collect();
    let said = crate::child::run_with(ask, input, READ_TIME, MOST).ok().filter(|said| said.ok)?;
    let missing = said.out.lines().filter_map(|line| line.strip_suffix(" missing")).map(str::to_string).collect();
    let mut wanted: Vec<String> = stack.prs.iter().map(|(oid, branch)| ours_pr(oid, branch)).collect();
    let mut refs = refs_in(top, OURS)?;
    let root = ours_root(&stack.root);
    if let Some(at) = refs.iter().find(|r| r.name == root)
        && !behind(top, at, &stack.root)?
    {
        wanted.push(ours_pr(&at.oid, &stack.root));
    }
    refs.retain(|r| !r.symbolic && wanted.contains(&r.name));
    // One not here is not told (git fails): Fetch stack is offered.
    let lacks = |(at, (over, under)): (usize, &(String, String))| (!holds(top, under, over)?).then_some(at);
    let behind = stack.on.iter().enumerate().filter_map(lacks).collect();
    Some((missing, refs.into_iter().map(|r| r.name).collect(), behind))
}

/// A ref, and when its commit was made.
struct Ref {
    name: String,
    oid: String,
    made: u64,
    /// It stands for another ref: never one we made, and git would write or delete that one through it.
    symbolic: bool,
}

/// The refs in `top` that are `under`, or under it; none: git could not say.
fn refs_in(top: &Path, under: &str) -> Option<Vec<Ref>> {
    let mut list = read(top);
    list.args(["for-each-ref", "--format=%(objectname) %(refname) %(committerdate:unix) %(symref)", under]);
    let said = crate::child::run(list, READ_TIME, MOST).ok().filter(|said| said.ok)?;
    let one = |line: &str| {
        let mut words = line.split(' ');
        let (oid, name) = (words.next()?.to_string(), words.next()?.to_string());
        let made = words.next()?.parse().unwrap_or(0);
        Some(Ref { name, oid, made, symbolic: words.next().is_some_and(|of| !of.is_empty()) })
    };
    Some(said.out.lines().filter_map(one).collect())
}

/// Changes refs of ours, each a line of `update-ref --stdin`; never what one stands for.
fn update(top: &Path, hooks: &[String], lines: String) -> Result<(), Why> {
    let mut git = writer(top, hooks);
    git.args(["update-ref", "--no-deref", "--stdin"]);
    let said = crate::child::run_with(git, lines, READ_TIME, MOST).map_err(|_| Why::Git)?;
    if said.ok { Ok(()) } else { Err(Why::Git) }
}

/// Why git failed, by what it said.
fn why(said: &str) -> Why {
    let has = |words: &[&str]| words.iter().any(|w| said.contains(w));
    if has(&["Permission denied", "Authentication failed", "could not read Username", "could not read Password"]) {
        Why::SignIn
    } else if has(&["couldn't find remote ref", "not our ref"]) {
        Why::Moved
    } else if has(&["Could not resolve host", "Couldn't connect", "Connection refused", "timed out", "unreachable"]) {
        Why::Unreachable
    } else {
        Why::Git
    }
}

/// Whether commit `new` has `old` under it. None: git could not say (it fails too, but says why).
fn holds(top: &Path, old: &str, new: &str) -> Option<bool> {
    let mut git = read(top);
    git.args(["merge-base", "--is-ancestor", old, new]);
    let said = crate::child::run(git, READ_TIME, 256).ok()?;
    (said.ok || said.err.is_empty()).then_some(said.ok)
}

/// Whether `ours` of the branch is behind `origin`'s: the user fetched since. Parted (one of them is from before a
/// force push): the older commit is. None: git could not say.
fn behind(top: &Path, ours: &Ref, branch: &str) -> Option<bool> {
    let theirs = format!("refs/remotes/origin/{branch}");
    let Some(theirs) = refs_in(top, &theirs)?.into_iter().find(|r| r.name == theirs) else { return Some(false) };
    if holds(top, &theirs.oid, &ours.oid)? {
        return Some(false);
    }
    Some(holds(top, &ours.oid, &theirs.oid)? || theirs.made > ours.made)
}

/// `git` that writes refs of ours: no hook, in a file or named by the config (`hooks`), no prompt, no remote helper
/// but ssh and https. Its sign-in is the user's as they set it here (`core.sshCommand`, `credential.helper`).
fn writer(top: &Path, hooks: &[String]) -> Command {
    let mut git = crate::child::git(top);
    git.args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", "-c", "core.alternateRefsCommand=true"]);
    // No bundle first, the config's or the server's: git keeps its refs in `refs/bundles`.
    git.args(["-c", "fetch.bundleURI=", "-c", "transfer.bundleURI=false"]);
    // Over the config's `protocol.<name>.allow`. A test run fetches from a folder alone, never over the network with
    // the user's sign-in.
    let test = std::env::var_os("OTTOSPACE_E2E").is_some() || cfg!(test);
    git.env("GIT_ALLOW_PROTOCOL", if test { "file" } else { "file:ssh:https" });
    // Git 2.48 and 2.49 set `origin/HEAD` at any fetch.
    git.args(["-c", "remote.origin.followRemoteHEAD=never"]);
    crate::child::hooks_off(&mut git, hooks);
    git.env("SSH_ASKPASS_REQUIRE", "never").env("GIT_ASKPASS", "/usr/bin/false");
    // SAFETY: `setsid` is async-signal-safe and touches no memory of ours. A session of its own has no terminal: ssh
    // asks for a passphrase or about a host on `/dev/tty` else.
    unsafe {
        git.pre_exec(|| if libc::setsid() == -1 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
    }
    git
}

/// Fetches each of `specs` (what of origin's, the ref of ours it goes into), and writes nothing else. `words`: what git
/// said where it failed.
fn bring(top: &Path, hooks: &[String], specs: &[(String, &str)], words: &mut String) -> Result<(), Why> {
    // Git would write through one that stands for another ref, there or not (`for-each-ref` does not list those).
    let symbolic = |name: &&str| {
        let mut ask = read(top);
        ask.args(["symbolic-ref", "--quiet", name]);
        crate::child::run(ask, READ_TIME, MOST).map_or(true, |said| said.ok)
    };
    let names = specs.iter().map(|(_, name)| *name).filter(symbolic);
    let symbolic: String = names.map(|name| format!("delete {name}\n")).collect();
    if !symbolic.is_empty() {
        update(top, hooks, symbolic)?;
    }
    let mut git = writer(top, hooks);
    git.args(["fetch", "--quiet", "--no-tags", "--no-prune", "--no-write-fetch-head"]);
    // `--refmap=`: git would else move `origin/*` too, by the remote's own refspec.
    // `--upload-pack`: not a program the config names (`remote.origin.uploadpack`).
    git.args(["--no-recurse-submodules", "--no-auto-maintenance", "--upload-pack=git-upload-pack", "--refmap="]);
    git.arg("origin").args(specs.iter().map(|(from, name)| format!("{from}:{name}")));
    let said = crate::child::run(git, FETCH_TIME, MOST).map_err(|_| Why::Slow)?;
    if said.ok {
        return Ok(());
    }
    let why = why(&said.err);
    *words = said.err;
    Err(why)
}

/// Whether commit `oid` is in `top`; none: git could not say.
fn here(top: &Path, oid: &str) -> Option<bool> {
    let mut ask = read(top);
    ask.args(["cat-file", "--batch-check"]);
    let said = crate::child::run_with(ask, format!("{oid}\n"), READ_TIME, MOST).ok().filter(|said| said.ok)?;
    Some(!said.out.trim_end().ends_with(" missing"))
}

/// How the checkout at `top` stands to `oid`, its pull request's commit, and how many commits it is behind (0: not
/// known, or not); none: git could not say.
fn own(top: &Path, oid: &str) -> Option<(own::Own, u32)> {
    if crate::child::git_head(top)? == oid {
        return Some((own::Own::Has, 0));
    }
    let mut behind = 0;
    if here(top, oid)? {
        let mut count = read(top);
        count.args(["rev-list", "--left-right", "--count", &format!("HEAD...{oid}"), "--"]);
        let said = crate::child::run(count, READ_TIME, MOST).ok().filter(|said| said.ok)?;
        let (mine, theirs) = said.out.trim().split_once('\t')?;
        let (mine, theirs): (u32, u32) = (mine.parse().ok()?, theirs.parse().ok()?);
        // Rebased, amended or dropped here since it was pushed: the branch was at it once, and GitHub has nothing new.
        // The branch's own log: `HEAD`'s has every commit only looked at.
        let was = || {
            let mut log = read(top);
            log.args(["rev-list", "--walk-reflogs", "--max-count=1000", &checked_out(top)?, "--"]);
            let said = crate::child::run(log, READ_TIME, MOST).ok()?;
            Some(said.out.lines().any(|at| at == oid))
        };
        if theirs == 0 {
            return Some((own::Own::Has, 0));
        }
        if was() == Some(true) {
            return Some((own::Own::Had, 0));
        }
        if mine > 0 {
            return Some((own::Own::Parted { here: mine, there: theirs }, 0));
        }
        behind = theirs;
    }
    if own_programs(top)? {
        return Some((own::Own::Programs, behind));
    }
    Some((if dirty(top)? { own::Own::Uncommitted } else { own::Own::Newer }, behind))
}

/// The branch checked out at `top`, in full; none: none is, or git could not say.
fn checked_out(top: &Path) -> Option<String> {
    let mut at = read(top);
    at.args(["symbolic-ref", "--quiet", "HEAD"]);
    let said = crate::child::run(at, READ_TIME, MOST).ok().filter(|said| said.ok)?;
    Some(said.out.trim().to_string())
}

/// Tracked files have changes not committed. Submodules not counted: Update leaves them, and their config names
/// programs too.
fn dirty(top: &Path) -> Option<bool> {
    let mut status = crate::child::git_unfiltered(top)?;
    status.env("GIT_NO_LAZY_FETCH", "1");
    status.args(["status", "--porcelain", "--untracked-files=no", "--ignore-submodules=all"]);
    let said = crate::child::run(status, READ_TIME, MOST).ok().filter(|said| said.ok)?;
    Some(!said.out.trim().is_empty())
}

/// The repository's own config names a program a checkout or a merge would run: a filter, LFS's own, what verifies a
/// signature, or what a partial clone's fetch runs.
/// The user's own (LFS, say) are not it. None: git could not say.
fn own_programs(top: &Path) -> Option<bool> {
    let mut config = crate::child::git(top);
    config.args(["config", "--show-scope", "--name-only", "-z", "--list"]);
    let said = crate::child::run(config, READ_TIME, MOST).ok().filter(|said| said.ok)?;
    let names: Vec<&str> = said.out.split('\0').collect();
    let runs = |key: &str| {
        let last = key.rsplit('.').next().unwrap_or_default();
        match key.split('.').next().unwrap_or_default() {
            "filter" => matches!(last, "clean" | "smudge" | "process"),
            "lfs" => matches!(last, "clean" | "smudge" | "path" | "standalonetransferagent"),
            "gpg" => matches!(last, "program" | "defaultkeycommand"),
            "remote" => matches!(last, "uploadpack" | "vcs"),
            _ => false,
        }
    };
    // A scope that is not the user's or the system's: the repository's, a worktree's, or one not known.
    let own = |pair: &[&str]| !matches!(pair[0], "global" | "system") && runs(pair[1]);
    (said.out.len() < MOST as usize).then(|| names.chunks_exact(2).any(own))
}

/// Moves `branch`, checked out at `top`, forward to `oid`, the commit of origin's `head`: how many commits came. Never
/// a merge, never over a change or a file of the user's: git moves it all, or nothing.
fn forward(top: &Path, branch: &str, oid: &str, head: &str, words: &mut String) -> Result<u32, Why> {
    if own_programs(top).ok_or(Why::Git)? {
        return Err(Why::Programs);
    }
    let hooks = crate::child::config_hooks(top, READ_TIME).map_err(|_| Why::Git)?;
    if !here(top, oid).ok_or(Why::Git)? {
        bring(top, &hooks, &[(format!("+{oid}"), &ours_pr(oid, head))], words)?;
    }
    let on = format!("refs/heads/{branch}");
    let away = || checked_out(top).as_ref() != Some(&on);
    if away() {
        return Err(Why::Away);
    }
    let came = match own(top, oid).ok_or(Why::Git)? {
        (own::Own::Has | own::Own::Had, _) => return Ok(0),
        (own::Own::Parted { .. }, _) => return Err(Why::Parted),
        (own::Own::Uncommitted, _) => return Err(Why::Uncommitted),
        (own::Own::Programs, _) => return Err(Why::Programs),
        (own::Own::Newer, came) => came,
    };
    // Again, last: the checks took a while, and git moves whatever branch is checked out.
    if away() {
        return Err(Why::Away);
    }
    let mut git = writer(top, &hooks);
    // An ignored file in the way is the user's too: git writes over those else.
    // Nor does it clean up after itself: that has hooks of its own.
    git.args(["-c", "maintenance.auto=false", "-c", "gc.auto=0"]);
    git.args(["-c", "submodule.recurse=false", "merge", "--ff-only", "--no-autostash", "--no-overwrite-ignore"]);
    // `branch.<name>.mergeOptions` may say `--squash`: the files move then, not the branch.
    git.args(["--no-squash", "--quiet", oid]);
    // Its files are the user's: stopped half way, some would be written and the index locked.
    let said = crate::child::run(git, MOVE_TIME, MOST);
    let moved = refs_in(top, &on).is_some_and(|refs| refs.iter().any(|r| r.name == on && r.oid == oid));
    if !(moved && said.as_ref().is_ok_and(|said| said.ok)) {
        // LFS that could not download, a ref locked: git writes files before it moves the branch. They were clean, so
        // what is changed now is its.
        if let Ok(said) = &said {
            words.clone_from(&said.err);
        }
        return Err(match said {
            _ if dirty(top) != Some(false) => Why::Half,
            Ok(_) => Why::Merge,
            Err(_) => Why::Slow,
        });
    }
    // The branch has what was pushed, so `origin`'s may say it: git would else call it ahead. Forward only.
    let theirs = format!("refs/remotes/origin/{head}");
    let was = refs_in(top, &theirs).and_then(|refs| refs.into_iter().find(|r| r.name == theirs && !r.symbolic));
    if let Some(was) = was.filter(|was| holds(top, &was.oid, oid) == Some(true)) {
        let _ = update(top, &hooks, format!("update {theirs} {oid} {}\n", was.oid));
    }
    Ok(came)
}

/// Each pull request's commit and the branch under them, into refs of ours; then ours of no commit in `keep` go.
fn fetch(top: &Path, stack: &Stack, keep: Option<&[String]>) -> Result<(), Why> {
    let hooks = crate::child::config_hooks(top, READ_TIME).map_err(|_| Why::Git)?;
    let root = ours_root(&stack.root);
    let prs: Vec<(&String, String)> = stack.prs.iter().map(|(oid, branch)| (oid, ours_pr(oid, branch))).collect();
    let mut specs: Vec<(String, &str)> = prs.iter().map(|(oid, name)| (format!("+{oid}"), name.as_str())).collect();
    specs.push((format!("+refs/heads/{}", stack.root), &root));
    bring(top, &hooks, &specs, &mut String::new())?;
    let refs = refs_in(top, OURS).ok_or(Why::Git)?;
    let is_root = |name: &str| name.strip_prefix(OURS).is_some_and(|name| name.starts_with("root/"));
    let roots: Vec<&Ref> = refs.iter().filter(|r| is_root(&r.name)).collect();
    let at = roots.iter().find(|r| r.name == root).ok_or(Why::Git)?;
    update(top, &hooks, format!("update {} {}\n", ours_pr(&at.oid, &stack.root), at.oid))?;
    let Some(keep) = keep else { return Ok(()) };
    let kept = |name: &str| {
        let mut oids = keep.iter().chain(roots.iter().map(|r| &r.oid));
        is_root(name) || oids.any(|oid| name.starts_with(&format!("{OURS}{oid}/")))
    };
    let gone: String = refs.iter().filter(|r| !kept(&r.name)).map(|r| format!("delete {}\n", r.name)).collect();
    if !gone.is_empty() {
        // Left behind, they only hold their objects till the next fetch.
        let _ = update(top, &hooks, gone);
    }
    Ok(())
}

impl Workspace {
    /// The stacks to check, each on a thread; what checks and fetches said.
    pub(crate) fn take_stacks(&mut self, window: &Window, cx: &mut Context<Self>) {
        let all = self.stack_fetcher.all.elapsed() >= EVERY;
        if all {
            self.stack_fetcher.all = Instant::now();
        }
        let fetcher = &mut self.stack_fetcher;
        fetcher.asked.retain(|asked| !(all && asked.failed));
        for (root, stack) in self.model.stack_asks(all) {
            if fetcher.asked.iter().any(|asked| (&asked.root, &asked.stack) == (&root, &stack)) {
                continue;
            }
            fetcher.asked.push(Asked { root: root.clone(), stack: stack.clone(), failed: false });
            let (roots, round) = (self.model.checkout_roots(), fetcher.round);
            fetcher.run(move || {
                let top = crate::explorer_pane::listed_top(&root, &roots);
                let seen = top.and_then(|top| check(&top, &stack));
                Came::Seen { round, root, stack, seen }
            });
        }
        if all {
            fetcher.owns.clear();
        }
        for (root, oid) in self.model.own_asks(all) {
            if fetcher.owns.iter().any(|asked| (&asked.0, &asked.1) == (&root, &oid)) {
                continue;
            }
            fetcher.owns.push((root.clone(), oid.clone()));
            let (roots, round) = (self.model.checkout_roots(), fetcher.round);
            fetcher.run(move || {
                let top = crate::explorer_pane::listed_top(&root, &roots);
                let how = top.and_then(|top| own(&top, &oid)).map(|(how, _)| how);
                Came::Own { round, root, oid, how }
            });
        }
        for came in fetcher.came.try_iter().collect::<Vec<_>>() {
            let fetcher = &mut self.stack_fetcher;
            let action = match came {
                Came::Seen { round, .. } | Came::Own { round, .. } if round != fetcher.round => continue,
                Came::Seen { root, stack, seen, .. } => {
                    let Some(at) = fetcher.asked.iter().position(|a| (&a.root, &a.stack) == (&root, &stack)) else {
                        continue;
                    };
                    // What was known stays; asked again at the next look at all.
                    let Some((missing, refs, behind)) = seen else {
                        fetcher.asked[at].failed = true;
                        continue;
                    };
                    fetcher.asked.remove(at);
                    Action::StackSeen { root, stack, missing, refs, behind }
                }
                Came::Fetched { root, why } => {
                    fetcher.round += 1;
                    fetcher.asked.clear();
                    fetcher.owns.clear();
                    Action::StackFetched { root, why }
                }
                // Not said: what was known stays, and it is asked again at the next look at all.
                Came::Own { how: None, .. } => continue,
                Came::Own { root, oid, how: Some(how), .. } => {
                    fetcher.owns.retain(|asked| (&asked.0, &asked.1) != (&root, &oid));
                    Action::OwnSeen { root, oid, how }
                }
                Came::Updated { root, came, words } => {
                    fetcher.round += 1;
                    fetcher.asked.clear();
                    fetcher.owns.clear();
                    // Looked at again at once: parted, say, now that it is here.
                    fetcher.all = Instant::now().checked_sub(EVERY).unwrap_or(fetcher.all);
                    Action::StackUpdated { root, came, words }
                }
            };
            self.dispatch(action, Origin::System, window, cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let mut git = crate::child::git(dir);
        git.args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args);
        let said = crate::child::run(git, READ_TIME, MOST).unwrap();
        assert!(said.ok, "git {args:?}: {}", said.err);
        said.out.trim().to_string()
    }

    /// Behind, the branch and its files move, `origin`'s with it; anything of the user's in the way, nothing does.
    #[test]
    fn an_update_moves_the_branch_forward_or_not_at_all() {
        use own::Own;
        let dir = crate::scratch::Scratch::dir(&format!("ottospace-stack-update-{}", std::process::id()));
        let (far, near) = (dir.join("far"), dir.join("near"));
        std::fs::create_dir_all(&far).unwrap();
        let commit = |at: &Path, file: &str, text: &str| {
            std::fs::write(at.join(file), text).unwrap();
            git(at, &["add", "-Af"]);
            git(at, &["commit", "-q", "-m", file]);
            git(at, &["rev-parse", "HEAD"])
        };
        git(&far, &["init", "-q", "-b", "main"]);
        commit(&far, "a", "1");
        git(&far, &["checkout", "-q", "-b", "a/b"]);
        let old = commit(&far, "b", "1");
        git(&dir, &["clone", "-q", "-b", "a/b", far.to_str().unwrap(), near.to_str().unwrap()]);
        commit(&far, "b", "2");
        let new = commit(&far, "c", "1");
        let how = |oid: &str| own(&near, oid).map(|(how, _)| how);
        assert_eq!((how(&old), how(&new)), (Some(Own::Has), Some(Own::Newer)));

        // A hook of the repository's never runs.
        let (ran, hook) = (dir.join("ran"), near.join(".git/hooks/post-merge"));
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        std::fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", ran.display())).unwrap();
        std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();

        // In the way: a change not committed, another branch, a file git does not track, or one it ignores.
        let stays = |why| {
            let mut words = String::new();
            assert_eq!(forward(&near, "a/b", &new, "a/b", &mut words), Err(why));
            assert_eq!(words.is_empty(), !matches!(why, Why::Merge | Why::Half), "{why:?}: git's own words");
            assert_eq!(git(&near, &["rev-parse", "a/b"]), old);
        };
        std::fs::write(near.join("a"), "mine").unwrap();
        stays(Why::Uncommitted);
        assert_eq!(how(&new), Some(Own::Uncommitted));
        assert_eq!(std::fs::read_to_string(near.join("a")).unwrap(), "mine");
        git(&near, &["checkout", "-q", "a"]);
        git(&near, &["checkout", "-q", "-b", "else"]);
        stays(Why::Away);
        git(&near, &["checkout", "-q", "a/b"]);
        std::fs::write(near.join("c"), "mine").unwrap();
        stays(Why::Merge);
        std::fs::write(near.join(".git/info/exclude"), "c\n").unwrap();
        stays(Why::Merge);
        assert_eq!(std::fs::read_to_string(near.join("c")).unwrap(), "mine");
        std::fs::remove_file(near.join("c")).unwrap();
        assert_eq!(git(&near, &["rev-parse", "origin/a/b"]), old, "nor does origin's");
        // A program the repository's own config names: a filter, or a signature's verifier.
        for key in [
            "filter.made.smudge",
            "gpg.program",
            "gpg.ssh.defaultKeyCommand",
            "lfs.customtransfer.made.path",
            "lfs.standaloneTransferAgent",
            "lfs.extension.made.smudge",
            "remote.origin.uploadpack",
        ] {
            git(&near, &["config", key, &format!("touch '{}'", ran.display())]);
            stays(Why::Programs);
            assert_eq!(how(&new), Some(Own::Programs));
            git(&near, &["config", "--unset", key]);
        }

        // Git writes the files, then cannot move the branch: said as it is, and nothing is called updated.
        let lock = near.join(".git/refs/heads/a/b.lock");
        std::fs::write(&lock, "").unwrap();
        stays(Why::Half);
        std::fs::remove_file(&lock).unwrap();
        git(&near, &["reset", "-q", "--hard"]);

        git(&near, &["config", "branch.a/b.mergeOptions", "--squash"]);
        assert_eq!(forward(&near, "a/b", &new, "a/b", &mut String::new()), Ok(2));
        assert_eq!(std::fs::read_to_string(near.join("b")).unwrap(), "2");
        assert_eq!(
            [git(&near, &["rev-parse", "a/b"]), git(&near, &["rev-parse", "origin/a/b"])],
            [new.clone(), new.clone()]
        );
        assert!(git(&near, &["status", "--porcelain"]).is_empty() && !ran.exists());
        assert_eq!(forward(&near, "a/b", &old, "a/b", &mut String::new()), Ok(0), "not back");

        // Dropped or amended here since it was pushed: nothing new there. Pushed to there as well: parted.
        git(&near, &["reset", "-q", "--hard", "HEAD~1"]);
        assert_eq!(how(&new), Some(Own::Had));
        git(&near, &["reset", "-q", "--hard", &new]);
        git(&near, &["commit", "-q", "--amend", "-m", "mine"]);
        assert_eq!(how(&new), Some(Own::Had));
        let more = commit(&far, "d", "1");
        assert_eq!(how(&more), Some(Own::Newer), "not here: not known yet");
        let mine = git(&near, &["rev-parse", "HEAD"]);
        assert_eq!(forward(&near, "a/b", &more, "a/b", &mut String::new()), Err(Why::Parted));
        let parted = Some(Own::Parted { here: 1, there: 2 });
        assert_eq!(how(&more), parted);
        // Only looked at, on no branch: still parted.
        git(&near, &["checkout", "-q", "--detach", &more]);
        git(&near, &["checkout", "-q", "a/b"]);
        assert_eq!(how(&more), parted);
        assert_eq!(git(&near, &["rev-parse", "HEAD"]), mine);
        assert_eq!(own(&dir.join("none"), &new), None);
    }

    /// Only refs of ours are written: `origin/*`, tags and `FETCH_HEAD` stay, and ours of a closed one goes.
    #[test]
    fn a_fetch_writes_refs_of_ours_alone() {
        let dir = crate::scratch::Scratch::dir(&format!("ottospace-stack-fetch-{}", std::process::id()));
        let (far, near) = (dir.join("far"), dir.join("near"));
        std::fs::create_dir_all(&far).unwrap();
        git(&far, &["init", "-q", "-b", "main"]);
        git(&far, &["commit", "-q", "--allow-empty", "-m", "one"]);
        git(&dir, &["clone", "-q", far.to_str().unwrap(), near.to_str().unwrap()]);
        git(&far, &["commit", "-q", "--allow-empty", "-m", "two"]);
        git(&far, &["tag", "v1"]);
        git(&far, &["checkout", "-q", "-b", "a/b"]);
        git(&far, &["commit", "-q", "--allow-empty", "-m", "three"]);
        let oid = git(&far, &["rev-parse", "HEAD"]);
        let stack = Stack { prs: vec![(oid.clone(), "a/b".into())], root: "main".into(), on: Vec::new() };
        assert_eq!(check(&near, &stack), Some((vec![oid.clone()], vec![], vec![])));
        let old = ours_pr(&git(&near, &["rev-parse", "HEAD"]), "closed");
        git(&near, &["update-ref", &old, "HEAD"]);

        // Nor does a program the repository names run: a hook in a file or the config, or an upload-pack.
        let (ran, hook) = (dir.join("ran"), near.join(".git/hooks/reference-transaction"));
        let touch = format!("touch '{}'", ran.display());
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        std::fs::write(&hook, format!("#!/bin/sh\n{touch}\n")).unwrap();
        std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        git(&near, &["config", "hook.made=up.event", "reference-transaction"]);
        git(&near, &["config", "hook.made=up.command", &touch]);
        git(&near, &["config", "remote.origin.uploadpack", &format!("{touch}; git-upload-pack")]);
        git(&near, &["config", "core.alternateRefsCommand", &format!("{touch}; true")]);
        std::fs::write(near.join(".git/objects/info/alternates"), format!("{}\n", far.join(".git/objects").display()))
            .unwrap();
        let _ = std::fs::remove_file(&ran);

        // Nor is a branch of the user's reached through a ref of ours that stands for it, nor a bundle's kept.
        git(&near, &["branch", "topic"]);
        for name in [ours_pr(&oid, "a/b"), format!("{OURS}{}/x", "2".repeat(40))] {
            git(&near, &["symbolic-ref", &name, "refs/heads/topic"]);
        }
        // One to a branch that is not there: git would make it.
        git(&near, &["symbolic-ref", &ours_root("main"), "refs/heads/made"]);
        git(&near, &["symbolic-ref", "--delete", "refs/remotes/origin/HEAD"]);
        let bundle = dir.join("bundle");
        git(&far, &["bundle", "create", "-q", bundle.to_str().unwrap(), "main"]);
        git(&near, &["config", "fetch.bundleURI", bundle.to_str().unwrap()]);
        let was = git(&near, &["for-each-ref", "refs/heads", "refs/remotes", "refs/tags"]);
        let _ = std::fs::remove_file(&ran);

        fetch(&near, &stack, Some(std::slice::from_ref(&oid))).unwrap();
        assert!(!ran.exists(), "a program of the repository's ran");
        git(&near, &["config", "--remove-section", "hook.made=up"]);
        let main = git(&far, &["rev-parse", "main"]);
        let mut refs = vec![ours_pr(&oid, "a/b"), ours_pr(&main, "main")];
        refs.sort();
        assert_eq!(check(&near, &stack), Some((vec![], refs.clone(), vec![])));
        let mut names: Vec<String> = refs_in(&near, OURS).unwrap().into_iter().map(|r| r.name).collect();
        names.retain(|name| *name != ours_root("main"));
        assert_eq!(names, refs, "the closed one's is gone");
        let theirs = git(&near, &["for-each-ref"]);
        let theirs: Vec<&str> = theirs.lines().filter(|line| !line.contains(OURS)).collect();
        assert_eq!(theirs.join("\n"), was, "nothing of the user's moved");
        assert!(!near.join(".git/FETCH_HEAD").exists());

        // The user fetched a newer main since: theirs is read, not ours.
        git(&far, &["checkout", "-q", "main"]);
        git(&far, &["commit", "-q", "--allow-empty", "-m", "four"]);
        git(&near, &["fetch", "-q"]);
        assert_eq!(check(&near, &stack).unwrap().1, [ours_pr(&oid, "a/b")]);

        // Main rewritten there, and fetched by us alone: ours is read, not origin's from before.
        git(&far, &["checkout", "-q", "--orphan", "new"]);
        let later = ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "five"];
        let mut commit = crate::child::git(&far);
        commit.args(later).env("GIT_COMMITTER_DATE", "@4000000000 +0000");
        assert!(crate::child::run(commit, READ_TIME, MOST).unwrap().ok);
        git(&far, &["branch", "-qf", "main", "new"]);
        fetch(&near, &stack, None).unwrap();
        let new = ours_pr(&git(&far, &["rev-parse", "new"]), "main");
        assert!(check(&near, &stack).unwrap().1.contains(&new));

        // A root under the name of one that was: both kept.
        // The tag is on the commit under it; `near`'s own is not under a commit of no history.
        let on =
            vec![(oid.clone(), git(&near, &["rev-parse", "HEAD"])), (git(&near, &["rev-parse", "HEAD"]), oid.clone())];
        assert_eq!(check(&near, &Stack { on, ..stack.clone() }).unwrap().2, [1], "the lower one lacks the upper");
        let under = Stack { root: "main/1".into(), ..stack.clone() };
        git(&far, &["checkout", "-q", "new"]);
        git(&far, &["branch", "-qD", "main"]);
        git(&far, &["branch", "-q", "main/1"]);
        fetch(&near, &under, None).unwrap();

        // No git there: not known, never "all here".
        assert_eq!(check(&dir.join("none"), &stack), None);

        // Nor a remote helper, whatever the config allows.
        let url = git(&near, &["config", "remote.origin.url"]);
        let _ = std::fs::remove_file(&ran);
        git(&near, &["config", "protocol.ext.allow", "always"]);
        git(&near, &["config", "remote.origin.url", &format!("ext::sh -c touch% {}", ran.display())]);
        assert!(fetch(&near, &stack, None).is_err());
        assert!(!ran.exists(), "a remote helper ran");
        git(&near, &["config", "remote.origin.url", &url]);

        // Nothing there: why.
        let gone = Stack { prs: vec![("1".repeat(40), "x".into())], root: "main".into(), on: Vec::new() };
        assert_eq!(fetch(&near, &gone, None), Err(Why::Moved));
    }
}
