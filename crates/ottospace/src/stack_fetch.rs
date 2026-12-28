//! A stack's commits: which are on this Mac (`Model::stack_asks`), and Fetch stack (`Effect::StackFetch`, the user's
//! press alone) through the user's `git`, a fixed argv, into refs of ours: never `origin/*`, which their
//! `git push --force-with-lease` trusts to be what they have seen. Design: `docs/ai/review/stacks.md`.

use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use gpui::{Context, Window};
use ottospace_core::model::stack_fetch::Stack;
use ottospace_core::review::{OURS, ours_pr, ours_root};
use ottospace_core::{Action, Origin};

use crate::Workspace;

const READ_TIME: Duration = Duration::from_secs(10);
/// The longest a fetch may run before it is stopped as a failure.
const FETCH_TIME: Duration = Duration::from_secs(5 * 60);
const MOST: u64 = 1024 * 1024;

pub struct Fetcher {
    done: Sender<Action>,
    came: Receiver<Action>,
    /// The checks under way.
    asked: Vec<(String, Stack)>,
}

impl Fetcher {
    pub fn new() -> Self {
        let (done, came) = channel();
        Self { done, came, asked: Vec::new() }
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
    pub fn fetch(&self, root: String, stack: Stack, keep: Vec<String>, roots: Vec<String>) {
        self.run(move || {
            let top = crate::explorer_pane::listed_top(&root, &roots);
            let why = match top {
                Some(top) => fetch(&top, &stack, &keep).err(),
                None => Some("its checkout is not in Repos".into()),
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
    let root = ours_root(&stack.root);
    let wanted: Vec<String> = stack.prs.iter().map(|(oid, branch)| ours_pr(oid, branch)).collect();
    let mut refs = ours(top);
    refs.retain(|name| wanted.contains(name) || (*name == root && !behind(top, name, &stack.root)));
    (missing, refs)
}

/// The refs of ours in `top`.
fn ours(top: &Path) -> Vec<String> {
    let mut list = read(top);
    list.args(["for-each-ref", "--format=%(refname)", OURS]);
    let said = crate::child::run(list, READ_TIME, MOST).ok().filter(|said| said.ok);
    said.map(|said| said.out.lines().map(String::from).collect()).unwrap_or_default()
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
fn fetch(top: &Path, stack: &Stack, keep: &[String]) -> Result<(), String> {
    let mut hooks = ottospace_moves::git::programs(top, READ_TIME)?;
    hooks.retain(|name| name.starts_with("hook."));
    let mut git = writer(top, &hooks);
    git.args(["fetch", "--quiet", "--no-tags", "--no-prune", "--no-write-fetch-head"]);
    // `--refmap=`: git would else move `origin/*` too, by the remote's own refspec.
    // `--upload-pack`: not a program the config names (`remote.origin.uploadpack`).
    git.args(["--no-recurse-submodules", "--no-auto-maintenance", "--upload-pack=git-upload-pack", "--refmap="]);
    git.arg("origin");
    git.args(stack.prs.iter().map(|(oid, branch)| format!("+{oid}:{}", ours_pr(oid, branch))));
    git.arg(format!("+refs/heads/{}:{}", stack.root, ours_root(&stack.root)));
    let said = crate::child::run(git, FETCH_TIME, MOST)?;
    if !said.ok {
        let mut lines = said.err.lines().filter(|line| !line.trim().is_empty());
        let fatal = lines.clone().find(|line| line.starts_with("fatal:")).or(lines.next_back());
        return Err(fatal.unwrap_or("git failed").chars().take(200).collect());
    }
    let old = ours(top).into_iter().filter(|name| {
        let of = name.strip_prefix(OURS).and_then(|rest| rest.split_once('/')).map(|(of, _)| of);
        of.is_some_and(|of| of != "root" && !keep.iter().any(|oid| oid == of))
    });
    let gone: String = old.map(|name| format!("delete {name}\n")).collect();
    if !gone.is_empty() {
        let mut git = writer(top, &hooks);
        git.args(["update-ref", "--stdin"]);
        // Left behind, they only hold their objects till the next fetch.
        let _ = crate::child::run_with(git, gone, READ_TIME, MOST);
    }
    Ok(())
}

impl Workspace {
    /// The stacks to check, each on a thread; what checks and fetches said.
    pub(crate) fn take_stacks(&mut self, window: &Window, cx: &mut Context<Self>) {
        for (root, stack) in self.model.stack_asks() {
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
        let was = git(&near, &["for-each-ref"]);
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
        // The objects are the far side's now: a commit neither has yet, so that it is asked for.
        let _ = std::fs::remove_file(&ran);

        fetch(&near, &stack, std::slice::from_ref(&oid)).unwrap();
        assert!(!ran.exists(), "a program of the repository's ran");
        git(&near, &["config", "--remove-section", "hook.made=up"]);
        let refs = vec![ours_pr(&oid, "a/b"), ours_root("main")];
        assert_eq!(check(&near, &stack), (0, refs.clone()));
        assert_eq!(ours(&near), refs, "the closed one's is gone");
        let theirs = git(&near, &["for-each-ref", "refs/heads", "refs/remotes", "refs/tags"]);
        assert_eq!(theirs, was, "nothing of the user's moved");
        assert!(!near.join(".git/FETCH_HEAD").exists());

        // The user fetched a newer main since: theirs is read, not ours.
        git(&far, &["checkout", "-q", "main"]);
        git(&far, &["commit", "-q", "--allow-empty", "-m", "four"]);
        git(&near, &["fetch", "-q"]);
        assert_eq!(check(&near, &stack).1, refs[..1]);

        // Nor a remote helper, whatever the config allows.
        let url = git(&near, &["config", "remote.origin.url"]);
        let _ = std::fs::remove_file(&ran);
        git(&near, &["config", "protocol.ext.allow", "always"]);
        git(&near, &["config", "remote.origin.url", &format!("ext::sh -c touch% {}", ran.display())]);
        assert!(fetch(&near, &stack, &[]).is_err());
        assert!(!ran.exists(), "a remote helper ran");
        git(&near, &["config", "remote.origin.url", &url]);

        // Nothing there: why, in git's words.
        let gone = Stack { prs: vec![("1".repeat(40), "x".into())], root: "main".into() };
        assert!(fetch(&near, &gone, &[]).unwrap_err().len() > 5);
    }
}
