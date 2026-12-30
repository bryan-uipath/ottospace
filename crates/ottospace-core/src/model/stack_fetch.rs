//! Fetch stack: a stack's commits that are not on this Mac, brought by the user's press alone, into refs of ours
//! (`review::OURS`), never `origin/*`. The shell checks which are here and runs git. Design:
//! `docs/ai/review/stacks.md`.

use super::{Effect, Model};
use crate::changes::Pick;
use crate::review::{Change, Listing, commit_id, ours_branch, ours_pr, ref_name};

pub const USERS_ALONE: &str = "only the user fetches a stack";
pub const REFRESH_USERS: &str = "only the user reads pull requests again";
pub const SHELLS_ALONE: &str = "only Taloplex says what of a stack is here";

/// What a stack is made of: each open pull request's commit and branch, and the branch under them all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stack {
    pub prs: Vec<(String, String)>,
    pub root: String,
    /// While the whole stack shows: each one's commit and the one it is on, to see that it has it.
    pub on: Vec<(String, String)>,
}

/// What of a checkout's stack this Mac has, as last checked.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Held {
    stack: Stack,
    /// The commits of it that are not here.
    missing: Vec<String>,
    /// The refs of ours that are here (`ours_pr`: `Stack`'s, and the root's while it is not behind `origin`'s).
    refs: Vec<String>,
    /// Those of `Stack::on`, by place, that lack the commit they are on.
    behind: Vec<usize>,
    /// Fetched since: checked again, and the change read again.
    again: bool,
}

/// Why a fetch failed, in words of ours: git's may hold a path or a branch's name, and what is said is in the state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    SignIn,
    Unreachable,
    Moved,
    Slow,
    Unlisted,
    Git,
    /// Update alone: each has commits the other lacks, files not committed, another branch, a program
    /// of the config's, or git left it, whole or half way.
    Parted,
    Uncommitted,
    Away,
    Programs,
    Merge,
    Half,
}

impl Why {
    pub(super) fn said(self) -> &'static str {
        match self {
            Why::SignIn => "git could not sign in",
            Why::Unreachable => "origin did not answer",
            Why::Moved => "origin no longer has one of its commits or branches. Try again in a minute",
            Why::Slow => "it took too long",
            Why::Unlisted => "its checkout is not in Repos",
            Why::Git => "git refused. A git fetch in a terminal there says why",
            Why::Parted => "GitHub's branch and yours have parted",
            Why::Uncommitted => "commit or stash your changes first",
            Why::Away => "another branch is checked out there now",
            Why::Programs => "this repository's git config runs a program of its own. Use git pull in a terminal there",
            Why::Merge => "git left your branch where it was. A git pull in a terminal there says why",
            Why::Half => "git stopped with some files written",
        }
    }

    /// The same on one line, where git's own words open under it.
    pub(super) fn brief(self) -> &'static str {
        match self {
            Why::Moved => "origin no longer has that commit. Try again soon",
            Why::Git => "git refused",
            Why::Merge => "git left your branch where it was",
            _ => self.said(),
        }
    }
}

/// The strip's button and its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fetch {
    Missing(usize),
    Fetching,
}

impl Model {
    /// The stack of the checkout at `root`, as git is asked of it; none unless stacked.
    fn pr_stack(&self, root: &str) -> Option<Stack> {
        let (chips, open) = (self.stack_strip(root), self.checkout_open_prs(root)?);
        let base = chips.iter().find(|chip| chip.number.is_none()).filter(|chip| ref_name(&chip.name))?;
        let commit = |n: u32| {
            let pr = open.iter().find(|pr| pr.number == n)?;
            let (oid, branch) = (pr.head_ref_oid.clone()?, pr.head_ref_name.clone()?);
            (commit_id(&oid) && ref_name(&branch)).then_some((oid, branch))
        };
        let prs = chips.iter().filter_map(|chip| chip.number).filter_map(commit).collect();
        let line = self.whole_at(root).unwrap_or_default();
        let on = line.windows(2).map(|two| (two[1].1.clone(), two[0].1.clone())).collect();
        Some(Stack { prs, root: base.name.clone(), on })
    }

    /// The stacks to check, by checkout: those whose change is read, new or pushed to since the last check; `all`:
    /// each, as the user's own fetch may have come since.
    pub fn stack_asks(&self, all: bool) -> Vec<(String, Stack)> {
        let ask = |root: &String| {
            let stack = self.pr_stack(root)?;
            let known = self.stacks_held.get(root).is_some_and(|held| held.stack == stack && !held.again);
            (all || !known).then(|| (root.clone(), stack))
        };
        self.changes.keys().filter_map(ask).collect()
    }

    /// The shell checked `stack` at `root`: which of its commits are not here, the refs of ours that are, and which lack the one they are on.
    pub(super) fn stack_seen(
        &mut self,
        root: String,
        stack: Stack,
        missing: Vec<String>,
        refs: Vec<String>,
        behind: Vec<usize>,
        effects: &mut Vec<Effect>,
    ) {
        if self.pr_stack(&root).as_ref() != Some(&stack) {
            return;
        }
        // Fetched by us, or by the user meanwhile: read again only if it is from another commit, or can be read now.
        let came = self.stacks_held.get(&root).is_some_and(|was| was.again || was.missing.len() > missing.len());
        let failed = |c: &std::sync::Arc<Change>| matches!(c.listing, Listing::Unread | Listing::NoBase);
        let failed = self.changes.get(&root).is_some_and(failed);
        let was = self.change_from(&root);
        self.stacks_held.insert(root.clone(), Held { stack, missing, refs, behind, again: false });
        if (came && failed) || self.change_from(&root) != was {
            // Its open diffs follow, though nothing is picked.
            let branch = self.checkout_branch_name(&root);
            self.picks.entry(root.clone()).or_insert_with(|| Pick { branch, ..Default::default() });
            self.change_again(&root);
        }
        // Its comments may be a pull request's now.
        let whole =
            |view: &crate::viewer::Viewer| view.base.as_ref().is_some_and(|b| b.root == root && !b.layers.is_empty());
        let on: Vec<_> = self.viewers.iter().filter(|(_, view)| whole(view)).map(|(pane, _)| *pane).collect();
        on.into_iter().for_each(|pane| self.comments_find(pane, effects));
    }

    /// The whole stack's pull requests that lack their parent's last commit, each with it: `#1712 is behind #1711`.
    pub fn prs_behind(&self, root: &str) -> Vec<(u32, u32)> {
        self.behind(root).unwrap_or_default()
    }

    /// The same; none: the stack as it is now is not checked yet.
    pub(super) fn behind(&self, root: &str) -> Option<Vec<(u32, u32)>> {
        let (held, line) = (self.stacks_held.get(root)?, self.whole_at(root)?);
        let now = self.pr_stack(root).as_ref() == Some(&held.stack);
        now.then(|| held.behind.iter().filter_map(|at| Some((line.get(at + 1)?.0, line.get(*at)?.0))).collect())
    }

    /// The whole stack's `line` as its diffs hold it: a commit not here is empty, so they are read again once it is.
    pub(super) fn layers_here(&self, root: &str, line: Vec<(u32, String)>) -> Vec<(u32, String)> {
        let missing = self.stacks_held.get(root).map(|held| held.missing.as_slice()).unwrap_or_default();
        let here = |(number, oid): (u32, String)| (number, if missing.contains(&oid) { String::new() } else { oid });
        line.into_iter().map(here).collect()
    }

    /// How many of the stack's commits at `root` are not here; none: not checked as it is now. Not stacked: 0.
    pub(super) fn stack_missing(&self, root: &str) -> Option<usize> {
        let Some(stack) = self.pr_stack(root) else { return Some(0) };
        self.stacks_held.get(root).filter(|held| held.stack == stack).map(|held| held.missing.len())
    }

    /// What the strip at `root` offers.
    pub fn stack_fetch(&self, root: &str) -> Option<Fetch> {
        let held = self.stacks_held.get(root).filter(|held| self.pr_stack(root).as_ref() == Some(&held.stack))?;
        // The checkout's own is Update's, where there is one.
        let own = self.own_head(root).filter(|_| self.own_brings(root)).map(|own| own.oid);
        match held.missing.iter().filter(|oid| Some(*oid) != own.as_ref()).count() {
            _ if self.stacks_fetching.contains(root) => Some(Fetch::Fetching),
            0 => None,
            n => Some(Fetch::Missing(n)),
        }
    }

    /// The user pressed Fetch stack at `root`.
    pub(super) fn fetch_stack(&mut self, root: String, effects: &mut Vec<Effect>) {
        let missing = matches!(self.stack_fetch(&root), Some(Fetch::Missing(_)));
        let Some(stack) = self.pr_stack(&root).filter(|_| missing) else { return };
        // Refs of ours for any other commit go: merged, closed or pushed over. Not when the list may be cut short.
        let open = self.checkout_open_prs(&root).unwrap_or_default();
        let whole = open.len() < crate::prs::MOST_OPEN;
        let keep = whole.then(|| open.iter().filter_map(|pr| pr.head_ref_oid.clone()).collect());
        self.stacks_fetching.insert(root.clone());
        effects.push(Effect::StackFetch { root, stack, keep });
    }

    /// The fetch for `root` ended, `why` it failed. Its repository's other checkouts have the commits too.
    pub(super) fn stack_fetched(&mut self, root: &str, why: Option<Why>, effects: &mut Vec<Effect>) {
        if !self.stacks_fetching.remove(root) {
            return;
        }
        if let Some(why) = why {
            return effects.push(Effect::Failed { text: format!("The stack was not fetched: {}", why.said()) });
        }
        self.stacks_again(root);
    }

    /// Commits came to the repository of `root`: each checkout's stack is checked again.
    pub(super) fn stacks_again(&mut self, root: &str) {
        // This one always: its pull requests may be unread just now.
        let of = self.prs.iter().find(|(_, _, branches)| branches.iter().any(|b| b.path == root));
        let others = of.map(|(_, _, branches)| branches.as_slice()).unwrap_or_default().iter().map(|b| b.path.as_str());
        for path in others.chain([root]) {
            self.stacks_held.entry(path.to_string()).and_modify(|held| held.again = true);
        }
    }

    /// The user's ↻ at `root` is not answered yet.
    pub fn prs_refreshing(&self, root: &str) -> bool {
        self.pr_repo(root).is_some_and(|repo| self.repo_refreshing(repo))
    }

    /// The same, by the repository.
    pub fn repo_refreshing(&self, repo: &str) -> bool {
        self.prs_refreshing.contains_key(repo)
    }

    /// Why the last ↻ at `root` failed: said where it was pressed, as the toast is on the main window.
    pub fn prs_unread(&self, root: &str) -> Option<&'static str> {
        self.prs_unread.get(self.pr_repo(root)?).copied()
    }

    /// The user pressed ↻ at `root`: one read of a repository at a time.
    pub(super) fn prs_refresh(&mut self, root: &str, effects: &mut Vec<Effect>) {
        let Some(repo) = self.pr_repo(root).map(String::from) else { return };
        // One already on its way is theirs now: what it comes to is told.
        if self.prs_refreshing.insert(repo.clone(), true).is_none() {
            self.prs_unread.remove(&repo);
            effects.push(Effect::PrsRefresh { repo });
        }
    }

    /// It ended. Failed, what was known stays on show.
    pub(super) fn prs_refreshed(&mut self, repo: &str, why: Option<&'static str>, effects: &mut Vec<Effect>) {
        match (self.prs_refreshing.remove(repo), why) {
            (Some(true), Some(why)) => {
                self.prs_unread.insert(repo.to_string(), why);
                effects.push(Effect::Failed { text: format!("Checking GitHub failed: {why}") });
            }
            (Some(false), why) => self.prs_watch_read(repo, why),
            _ => {}
        }
    }

    /// `bases` to read the change at `root` from, `base` its own: before `origin`'s, ours of it while it is here.
    pub(super) fn with_ours(&self, root: &str, base: &str, bases: Vec<String>) -> Vec<String> {
        let Some(held) = self.stacks_held.get(root) else { return bases };
        let Some(stack) = self.pr_stack(root) else { return bases };
        let pr = stack.prs.iter().find(|(_, branch)| branch == base).map(|(oid, branch)| ours_pr(oid, branch));
        let ours = |held: &&String| pr.as_ref().map_or(ours_branch(held) == Some(base), |pr| pr == *held);
        held.refs.iter().filter(ours).cloned().chain(bases).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::changes::tests::{HEADS, ROOT, stacked};
    use crate::model::{Action, Origin};

    /// The root's commit, once fetched.
    const MAIN: &str = "9999999999999999999999999999999999999999";

    fn seen(m: &mut Model, missing: usize, ours: bool) {
        let (root, stack) = m.stack_asks(true).pop().expect("a stack to check");
        let refs = stack.prs.iter().map(|(oid, branch)| ours_pr(oid, branch)).chain([ours_pr(MAIN, &stack.root)]);
        let missing = HEADS.iter().take(missing).map(|oid| oid.to_string()).collect();
        let refs = if ours { refs.collect() } else { Vec::new() };
        m.update(Action::StackSeen { root, stack, missing, refs, behind: Vec::new() }.sent_by(Origin::System));
    }

    fn fetch(m: &mut Model, origin: Origin) -> Vec<Effect> {
        m.update(Action::StackFetch { root: ROOT.into() }.sent_by(origin))
    }

    /// ↻ is the user's alone, one at a time; failed, it says why and the strip stays.
    #[test]
    fn a_refresh_reads_its_repository_again_once_at_a_time() {
        let mut m = stacked();
        let press = |m: &mut Model, origin| m.update(Action::PrsRefresh { root: ROOT.into() }.sent_by(origin));
        let reads = |effects: &[Effect]| effects.iter().filter(|e| matches!(e, Effect::PrsRefresh { .. })).count();
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(reads(&press(&mut m, origin)), 0, "{origin:?}");
        }
        let repo = m.pr_repo(ROOT).expect("its repository").to_string();
        assert_eq!(press(&mut m, Origin::User), [Effect::PrsRefresh { repo: repo.clone() }]);
        assert!(m.prs_refreshing(ROOT));
        assert_eq!(press(&mut m, Origin::User), [], "one at a time");
        let strip = m.stack_strip(ROOT);
        let ended = |why| Action::PrsRefreshed { repo: repo.clone(), why }.sent_by(Origin::System);
        let failed = m.update(ended(Some("gh did not answer")));
        assert_eq!(failed, [Effect::Failed { text: "Checking GitHub failed: gh did not answer".into() }]);
        assert_eq!((m.prs_refreshing(ROOT), m.stack_strip(ROOT)), (false, strip));
        assert_eq!(m.prs_unread(ROOT), Some("gh did not answer"));
        assert_eq!(m.update(ended(Some("gh did not answer"))), [], "none was asked for");
        assert_eq!((reads(&press(&mut m, Origin::User)), m.prs_unread(ROOT)), (1, None), "again");
        assert_eq!(m.update(ended(None)), []);
    }

    /// Two commits not here: a button, the user's alone; one fetch at a time; then each base is ours.
    #[test]
    fn a_stack_not_here_is_fetched_by_the_users_press_and_read_from_our_refs() {
        let mut m = stacked();
        assert_eq!(m.stack_fetch(ROOT), None, "not checked yet");
        seen(&mut m, 2, false);
        assert_eq!((m.stack_fetch(ROOT), m.stack_asks(false)), (Some(Fetch::Missing(2)), vec![]));
        assert_eq!(m.changes[ROOT].asked[0], "origin/store-new");
        for origin in [Origin::Socket, Origin::System] {
            assert!(!fetch(&mut m, origin).iter().any(|e| matches!(e, Effect::StackFetch { .. })), "{origin:?}");
        }
        let effects = fetch(&mut m, Origin::User);
        let [Effect::StackFetch { stack, keep, .. }] = &effects[..] else { panic!("{effects:?}") };
        assert_eq!((stack.root.as_str(), stack.prs.len(), keep.as_ref().map(Vec::len)), ("main", 4, Some(4)));
        assert_eq!(stack.prs[0], (HEADS[0].to_string(), "store".to_string()));
        assert_eq!(m.stack_fetch(ROOT), Some(Fetch::Fetching));
        assert_eq!(fetch(&mut m, Origin::User), [], "one at a time");
        m.update(Action::StackFetched { root: ROOT.into(), why: None }.sent_by(Origin::System));
        seen(&mut m, 0, true);
        assert_eq!(m.stack_fetch(ROOT), None);
        let ours = ours_pr(HEADS[1], "store-new");
        assert_eq!(m.changes[ROOT].asked[..2], [ours.clone(), "origin/store-new".into()]);
        // Shown as its branch, and still its pull request's own base.
        assert_eq!(crate::review::base_name(&ours), "store-new");
        assert_eq!(m.base_label(ROOT), "vs #684");
        // One over it pushed to: this one's change is as it was, and is not read again.
        let asked = m.changes[ROOT].asking;
        let (root, stack) = m.stack_asks(true).pop().unwrap();
        let refs = vec![ours.clone(), ours_pr(MAIN, "main")];
        m.update(
            Action::StackSeen { root, stack, missing: vec![HEADS[3].into()], refs, behind: Vec::new() }
                .sent_by(Origin::System),
        );
        assert_eq!(m.changes[ROOT].asking, asked);
        // The bottom one's: the root's.
        m.update(Action::ChangesPr { root: ROOT.into(), number: Some(683) });
        assert_eq!(m.changes[ROOT].asked, [ours_pr(MAIN, "main"), "origin/main".into(), "main".into()]);
    }

    /// A failure says why, and the button is there again.
    #[test]
    fn a_failed_stack_fetch_says_why_and_can_be_tried_again() {
        let mut m = stacked();
        seen(&mut m, 1, false);
        fetch(&mut m, Origin::User);
        let failed = Action::StackFetched { root: ROOT.into(), why: Some(Why::Unreachable) };
        let effects = m.update(failed.sent_by(Origin::System));
        assert_eq!(effects, [Effect::Failed { text: "The stack was not fetched: origin did not answer".into() }]);
        assert_eq!(m.stack_fetch(ROOT), Some(Fetch::Missing(1)));
        // The user fetched it themselves: no button, and the change that could not be read is read again.
        let change = m.changes[ROOT].clone();
        let (asked, base) = (change.asked.clone(), change.asked.first().cloned());
        let unread =
            Action::ReviewListed { root: ROOT.into(), asked, base, files: None, cut: false, head: change.head.clone() };
        m.update(unread.sent_by(Origin::System));
        let asked = m.changes[ROOT].asking;
        seen(&mut m, 0, false);
        assert_eq!(m.stack_fetch(ROOT), None);
        assert!(m.changes[ROOT].asking > asked);
        // Nothing new at the next look: nothing read.
        let asked = m.changes[ROOT].asking;
        seen(&mut m, 0, false);
        assert_eq!(m.changes[ROOT].asking, asked);
    }

    /// The whole stack's: who lacks the last commit of the one it is on, by number; one pull request alone says none.
    #[test]
    fn a_whole_stack_out_of_step_says_who_is_behind() {
        let mut m = stacked();
        m.update(Action::ChangesWhole { root: ROOT.into(), whole: true });
        let (root, stack) = m.stack_asks(false).pop().expect("checked again");
        assert_eq!((stack.on.len(), &stack.on[0]), (3, &(HEADS[1].to_string(), HEADS[0].to_string())));
        let seen = Action::StackSeen { root, stack, missing: Vec::new(), refs: Vec::new(), behind: vec![1] };
        m.update(seen.sent_by(Origin::System));
        assert_eq!(m.prs_behind(ROOT), [(685, 684)]);
        m.update(Action::ChangesWhole { root: ROOT.into(), whole: false });
        assert_eq!(m.prs_behind(ROOT), []);
    }

    /// A commit in the middle comes: the whole stack's diffs are read again, now with every number.
    #[test]
    fn a_whole_stacks_diffs_are_read_again_once_a_commit_of_it_comes() {
        let mut m = stacked();
        m.update(Action::ChangesWhole { root: ROOT.into(), whole: true });
        seen(&mut m, 1, false);
        let change = m.changes[ROOT].clone();
        assert_eq!((change.layers[0].1.as_str(), change.layers[1].1.as_str()), ("", HEADS[1]));
        seen(&mut m, 0, false);
        assert_eq!(m.changes[ROOT].layers[0].1, HEADS[0]);
        assert!(m.changes[ROOT].asking > change.asking);
    }

    /// A branch as long as one may be: its ref of ours is longer, and still a base.
    #[test]
    fn a_ref_of_ours_is_a_base_however_long_its_branch() {
        use crate::review::base_ref;
        let long = "b".repeat(255);
        assert!(base_ref(&ours_pr(MAIN, &long)) && !base_ref(&ours_pr(MAIN, "a b")) && !base_ref(&"b".repeat(256)));
        assert!(!base_ref("refs/ottospace/stack/--exec/x y"));
    }
}
