//! A stack's commits: which are on this Mac (`Model::stack_asks`), and Fetch stack (`Effect::StackFetch`, the user's
//! press alone) through the user's `git`, a fixed argv, into refs of ours: never `origin/*`, which their
//! `git push --force-with-lease` trusts to be what they have seen. Design: `docs/ai/review/stacks.md`.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::model::stack_fetch::{Stack, Why};
use ottospace_core::review::{OURS, ours_pr, ours_root};
use ottospace_core::{Action, Origin};

use crate::Workspace;

const READ_TIME: Duration = Duration::from_secs(10);
/// The longest a fetch may run before it is stopped as a failure.
const FETCH_TIME: Duration = Duration::from_secs(5 * 60);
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
    all: Instant,
    /// Another once a fetch ends: a check begun before it saw what was here then.
    round: u64,
}

impl Fetcher {
    pub fn new() -> Self {
        let (done, came) = channel();
        Self { done, came, asked: Vec::new(), all: Instant::now(), round: 0 }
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

/// Each pull request's commit and the branch under them, into refs of ours; then ours of no commit in `keep` go.
fn fetch(top: &Path, stack: &Stack, keep: Option<&[String]>) -> Result<(), Why> {
    let hooks = crate::child::config_hooks(top, READ_TIME).map_err(|_| Why::Git)?;
    let root = ours_root(&stack.root);
    let prs: Vec<(&String, String)> = stack.prs.iter().map(|(oid, branch)| (oid, ours_pr(oid, branch))).collect();
    // Git would write through one that stands for another ref, there or not (`for-each-ref` does not list those).
    let symbolic = |name: &&str| {
        let mut ask = read(top);
        ask.args(["symbolic-ref", "--quiet", name]);
        crate::child::run(ask, READ_TIME, MOST).map_or(true, |said| said.ok)
    };
    let names = prs.iter().map(|(_, name)| name.as_str()).chain([root.as_str()]);
    let symbolic: String = names.filter(symbolic).map(|name| format!("delete {name}\n")).collect();
    if !symbolic.is_empty() {
        update(top, &hooks, symbolic)?;
    }
    let mut git = writer(top, &hooks);
    git.args(["fetch", "--quiet", "--no-tags", "--no-prune", "--no-write-fetch-head"]);
    // `--refmap=`: git would else move `origin/*` too, by the remote's own refspec.
    // `--upload-pack`: not a program the config names (`remote.origin.uploadpack`).
    git.args(["--no-recurse-submodules", "--no-auto-maintenance", "--upload-pack=git-upload-pack", "--refmap="]);
    git.arg("origin");
    git.args(prs.iter().map(|(oid, name)| format!("+{oid}:{name}")));
    git.arg(format!("+refs/heads/{}:{root}", stack.root));
    let said = crate::child::run(git, FETCH_TIME, MOST).map_err(|_| Why::Slow)?;
    if !said.ok {
        return Err(why(&said.err));
    }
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
        for came in fetcher.came.try_iter().collect::<Vec<_>>() {
            let fetcher = &mut self.stack_fetcher;
            let action = match came {
                Came::Seen { round, .. } if round != fetcher.round => continue,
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
                    Action::StackFetched { root, why }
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
