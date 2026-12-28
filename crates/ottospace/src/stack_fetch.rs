//! A stack's commits: which are on this Mac (`Model::stack_asks`), and Fetch stack (`Effect::StackFetch`, the user's
//! press alone) through the user's `git`, a fixed argv, into refs of ours: never `origin/*`, which their
//! `git push --force-with-lease` trusts to be what they have seen. Design: `docs/ai/review/stacks.md`.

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

pub struct Fetcher {
    done: Sender<Action>,
    came: Receiver<Action>,
    /// The checks under way.
    asked: Vec<(String, Stack)>,
    all: Instant,
}

impl Fetcher {
    pub fn new() -> Self {
        let (done, came) = channel();
        Self { done, came, asked: Vec::new(), all: Instant::now() }
    }

    fn run(&self, job: impl FnOnce() -> Action + Send + 'static) {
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
            Action::StackFetched { root, why }
        })
    }
}

/// A read of `top`: local objects only, a partial clone fetches nothing.
fn read(top: &Path) -> Command {
    let mut git = crate::child::git_read(top);
    git.env("GIT_NO_LAZY_FETCH", "1");
    git
}

/// How many of `stack`'s commits `top` lacks, and the refs of ours it has of it.
fn check(top: &Path, stack: &Stack) -> (usize, Vec<String>) {
    let mut ask = read(top);
    ask.args(["cat-file", "--batch-check"]);
    let input: String = stack.prs.iter().map(|(oid, _)| format!("{oid}\n")).collect();
    let said = crate::child::run_with(ask, input, READ_TIME, MOST);
    let missing = said.map_or(0, |said| said.out.lines().filter(|line| said.ok && line.ends_with(" missing")).count());
    let mut wanted: Vec<String> = stack.prs.iter().map(|(oid, branch)| ours_pr(oid, branch)).collect();
    let mut refs = ours(top);
    let root = ours_root(&stack.root);
    let at = refs.iter().find(|r| r.name == root).map(|r| ours_pr(&r.oid, &stack.root));
    wanted.extend(at.filter(|name| !behind(top, name, &stack.root)));
    refs.retain(|r| !r.symbolic && wanted.contains(&r.name));
    (missing, refs.into_iter().map(|r| r.name).collect())
}

/// A ref of ours, as `top` has it.
struct Ours {
    name: String,
    oid: String,
    /// It stands for another ref: never one we made, and git would write or delete that one through it.
    symbolic: bool,
}

/// The refs of ours in `top`.
fn ours(top: &Path) -> Vec<Ours> {
    let mut list = read(top);
    list.args(["for-each-ref", "--format=%(objectname) %(refname) %(symref)", OURS]);
    let said = crate::child::run(list, READ_TIME, MOST).ok().filter(|said| said.ok);
    let one = |line: &str| {
        let mut words = line.split(' ');
        let (oid, name) = (words.next()?.to_string(), words.next()?.to_string());
        Some(Ours { name, oid, symbolic: words.next().is_some_and(|of| !of.is_empty()) })
    };
    said.map(|said| said.out.lines().filter_map(one).collect()).unwrap_or_default()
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

/// Whether ours of `branch` is behind `origin`'s: the user fetched since.
fn behind(top: &Path, ours: &str, branch: &str) -> bool {
    let theirs = format!("refs/remotes/origin/{branch}");
    let ok = |args: &[&str]| {
        let mut git = read(top);
        git.args(args);
        crate::child::run(git, READ_TIME, 256).is_ok_and(|said| said.ok)
    };
    ok(&["rev-parse", "--verify", "--quiet", "--end-of-options", &theirs])
        && !ok(&["merge-base", "--is-ancestor", &theirs, ours])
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
    // By the environment: a hook's name may hold a `=`.
    git.env("GIT_CONFIG_COUNT", hooks.len().to_string());
    for (n, hook) in hooks.iter().enumerate() {
        git.env(format!("GIT_CONFIG_KEY_{n}"), format!("{hook}.enabled"));
        git.env(format!("GIT_CONFIG_VALUE_{n}"), "false");
    }
    git.env("SSH_ASKPASS_REQUIRE", "never").env("GIT_ASKPASS", "/usr/bin/false");
    git
}

/// Each pull request's commit and the branch under them, into refs of ours; then ours of no commit in `keep` go.
fn fetch(top: &Path, stack: &Stack, keep: Option<&[String]>) -> Result<(), Why> {
    let mut hooks = ottospace_moves::git::programs(top, READ_TIME).map_err(|_| Why::Git)?;
    hooks.retain(|name| name.starts_with("hook."));
    let symbolic: String = ours(top).iter().filter(|r| r.symbolic).map(|r| format!("delete {}\n", r.name)).collect();
    if !symbolic.is_empty() {
        update(top, &hooks, symbolic)?;
    }
    let mut git = writer(top, &hooks);
    git.args(["fetch", "--quiet", "--no-tags", "--no-prune", "--no-write-fetch-head"]);
    // `--refmap=`: git would else move `origin/*` too, by the remote's own refspec.
    // `--upload-pack`: not a program the config names (`remote.origin.uploadpack`).
    git.args(["--no-recurse-submodules", "--no-auto-maintenance", "--upload-pack=git-upload-pack", "--refmap="]);
    git.arg("origin");
    git.args(stack.prs.iter().map(|(oid, branch)| format!("+{oid}:{}", ours_pr(oid, branch))));
    git.arg(format!("+refs/heads/{}:{}", stack.root, ours_root(&stack.root)));
    let said = crate::child::run(git, FETCH_TIME, MOST).map_err(|_| Why::Slow)?;
    if !said.ok {
        return Err(why(&said.err));
    }
    let refs = ours(top);
    let roots: Vec<&Ours> = refs.iter().filter(|r| r.name.starts_with(&ours_root(""))).collect();
    let at = roots.iter().find(|r| r.name == ours_root(&stack.root)).ok_or(Why::Git)?;
    update(top, &hooks, format!("update {} {}\n", ours_pr(&at.oid, &stack.root), at.oid))?;
    let Some(keep) = keep else { return Ok(()) };
    let kept = |name: &str| {
        let mut oids = keep.iter().chain(roots.iter().map(|r| &r.oid));
        name.starts_with(&ours_root("")) || oids.any(|oid| name.starts_with(&ours_pr(oid, "")))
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
        for (root, stack) in self.model.stack_asks(all) {
            if self.stack_fetcher.asked.contains(&(root.clone(), stack.clone())) {
                continue;
            }
            self.stack_fetcher.asked.push((root.clone(), stack.clone()));
            let roots = self.model.checkout_roots();
            self.stack_fetcher.run(move || {
                let top = crate::explorer_pane::listed_top(&root, &roots);
                let (missing, refs) = top.map(|top| check(&top, &stack)).unwrap_or_default();
                Action::StackSeen { root, stack, missing, refs }
            });
        }
        for action in self.stack_fetcher.came.try_iter().collect::<Vec<_>>() {
            if let Action::StackSeen { root, stack, .. } = &action {
                self.stack_fetcher.asked.retain(|(of, had)| (of, had) != (root, stack));
            }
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
        let stack = Stack { prs: vec![(oid.clone(), "a/b".into())], root: "main".into() };
        assert_eq!(check(&near, &stack), (1, vec![]));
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
        assert_eq!(check(&near, &stack), (0, refs.clone()));
        let mut names: Vec<String> = ours(&near).into_iter().map(|r| r.name).collect();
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
        assert_eq!(check(&near, &stack).1, [ours_pr(&oid, "a/b")]);

        // Nor a remote helper, whatever the config allows.
        let url = git(&near, &["config", "remote.origin.url"]);
        let _ = std::fs::remove_file(&ran);
        git(&near, &["config", "protocol.ext.allow", "always"]);
        git(&near, &["config", "remote.origin.url", &format!("ext::sh -c touch% {}", ran.display())]);
        assert!(fetch(&near, &stack, None).is_err());
        assert!(!ran.exists(), "a remote helper ran");
        git(&near, &["config", "remote.origin.url", &url]);

        // Nothing there: why.
        let gone = Stack { prs: vec![("1".repeat(40), "x".into())], root: "main".into() };
        assert_eq!(fetch(&near, &gone, None), Err(Why::Moved));
    }
}
