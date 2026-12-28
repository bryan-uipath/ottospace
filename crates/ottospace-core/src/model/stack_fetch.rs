//! Fetch stack: a stack's commits that are not on this Mac, brought by the user's press alone, into refs of ours
//! (`review::OURS`), never `origin/*`. The shell checks which are here and runs git. Design:
//! `docs/ai/review/stacks.md`.

use super::{Effect, Model};
use crate::changes::Pick;
use crate::review::{commit_id, ours_pr, ours_root, ref_name};

pub const USERS_ALONE: &str = "only the user fetches a stack";
pub const SHELLS_ALONE: &str = "only ottospace says what of a stack is here";

/// What a stack is made of: each open pull request's commit and branch, and the branch under them all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stack {
    pub prs: Vec<(String, String)>,
    pub root: String,
}

/// What of a checkout's stack this Mac has, as last checked.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Held {
    stack: Stack,
    missing: usize,
    /// The refs of ours that are here (`Stack`'s; the root's only while it is not behind `origin`'s).
    refs: Vec<String>,
    /// Fetched since: checked again, and the change read again.
    again: bool,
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
        Some(Stack { prs, root: base.name.clone() })
    }

    /// The stacks to check, by checkout: those whose change is read, new or pushed to since the last check.
    pub fn stack_asks(&self) -> Vec<(String, Stack)> {
        let ask = |root: &String| {
            let stack = self.pr_stack(root)?;
            let known = self.stacks_held.get(root).is_some_and(|held| held.stack == stack && !held.again);
            (!known).then(|| (root.clone(), stack))
        };
        self.changes.keys().filter_map(ask).collect()
    }

    /// The shell checked `stack` at `root`: how many of its commits are not here, and the refs of ours that are.
    pub(super) fn stack_seen(&mut self, root: String, stack: Stack, missing: usize, refs: Vec<String>) {
        if self.pr_stack(&root).as_ref() != Some(&stack) {
            return;
        }
        let was =
            self.stacks_held.insert(root.clone(), Held { stack, missing, refs, again: false }).unwrap_or_default();
        let now = &self.stacks_held[&root];
        if was.again || was.refs != now.refs {
            // Its open diffs follow, though nothing is picked.
            let branch = self.checkout_branch_name(&root);
            self.picks.entry(root.clone()).or_insert_with(|| Pick { branch, ..Default::default() });
            self.change_again(&root);
        }
    }

    /// What the strip at `root` offers.
    pub fn stack_fetch(&self, root: &str) -> Option<Fetch> {
        let held = self.stacks_held.get(root).filter(|held| self.pr_stack(root).as_ref() == Some(&held.stack))?;
        match held.missing {
            _ if self.stacks_fetching.contains(root) => Some(Fetch::Fetching),
            0 => None,
            n => Some(Fetch::Missing(n)),
        }
    }

    /// The user pressed Fetch stack at `root`.
    pub(super) fn fetch_stack(&mut self, root: String, effects: &mut Vec<Effect>) {
        let missing = matches!(self.stack_fetch(&root), Some(Fetch::Missing(_)));
        let Some(stack) = self.pr_stack(&root).filter(|_| missing) else { return };
        // Refs of ours for any other commit go: merged, closed or pushed over.
        let open = self.checkout_open_prs(&root).unwrap_or_default();
        let keep = open.iter().filter_map(|pr| pr.head_ref_oid.clone()).collect();
        self.stacks_fetching.insert(root.clone());
        effects.push(Effect::StackFetch { root, stack, keep });
    }

    /// The fetch for `root` ended, `why` it failed. Its repository's other checkouts have the commits too.
    pub(super) fn stack_fetched(&mut self, root: &str, why: Option<String>, effects: &mut Vec<Effect>) {
        if !self.stacks_fetching.remove(root) {
            return;
        }
        if let Some(why) = why {
            return effects.push(Effect::Notice { text: format!("The stack was not fetched: {why}") });
        }
        let of = self.prs.iter().find(|(_, _, branches)| branches.iter().any(|b| b.path == root));
        for branch in of.map(|(_, _, branches)| branches.as_slice()).unwrap_or_default() {
            self.stacks_held.entry(branch.path.clone()).and_modify(|held| held.again = true);
        }
    }

    /// `bases` to read the change at `root` from, `base` its own: before `origin`'s, ours of it while it is here.
    pub(super) fn with_ours(&self, root: &str, base: &str, bases: Vec<String>) -> Vec<String> {
        let Some(held) = self.stacks_held.get(root) else { return bases };
        let Some(stack) = self.pr_stack(root) else { return bases };
        let ours = match stack.prs.iter().find(|(_, branch)| branch == base) {
            Some((oid, branch)) => ours_pr(oid, branch),
            None => ours_root(base),
        };
        held.refs.iter().filter(|held| **held == ours).cloned().chain(bases).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::changes::tests::{HEADS, ROOT, stacked};
    use crate::model::{Action, Origin};

    fn seen(m: &mut Model, missing: usize, ours: bool) {
        let (root, stack) = m.stack_asks().pop().expect("a stack to check");
        let refs = stack.prs.iter().map(|(oid, branch)| ours_pr(oid, branch)).chain([ours_root(&stack.root)]);
        let refs = if ours { refs.collect() } else { Vec::new() };
        m.update(Action::StackSeen { root, stack, missing, refs }.sent_by(Origin::System));
    }

    fn fetch(m: &mut Model, origin: Origin) -> Vec<Effect> {
        m.update(Action::StackFetch { root: ROOT.into() }.sent_by(origin))
    }

    /// Two commits not here: a button, the user's alone; one fetch at a time; then each base is ours.
    #[test]
    fn a_stack_not_here_is_fetched_by_the_users_press_and_read_from_our_refs() {
        let mut m = stacked();
        assert_eq!(m.stack_fetch(ROOT), None, "not checked yet");
        seen(&mut m, 2, false);
        assert_eq!((m.stack_fetch(ROOT), m.stack_asks()), (Some(Fetch::Missing(2)), vec![]));
        assert_eq!(m.changes[ROOT].asked[0], "origin/store-new");
        for origin in [Origin::Socket, Origin::System] {
            assert!(!fetch(&mut m, origin).iter().any(|e| matches!(e, Effect::StackFetch { .. })), "{origin:?}");
        }
        let effects = fetch(&mut m, Origin::User);
        let [Effect::StackFetch { stack, keep, .. }] = &effects[..] else { panic!("{effects:?}") };
        assert_eq!((stack.root.as_str(), stack.prs.len(), keep.len()), ("main", 4, 4));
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
        // The bottom one's: the root's.
        m.update(Action::ChangesPr { root: ROOT.into(), number: Some(683) });
        assert_eq!(m.changes[ROOT].asked, [ours_root("main"), "origin/main".into(), "main".into()]);
    }

    /// A failure says why, and the button is there again.
    #[test]
    fn a_failed_stack_fetch_says_why_and_can_be_tried_again() {
        let mut m = stacked();
        seen(&mut m, 1, false);
        fetch(&mut m, Origin::User);
        let failed = Action::StackFetched { root: ROOT.into(), why: Some("no route".into()) };
        let effects = m.update(failed.sent_by(Origin::System));
        assert_eq!(effects, [Effect::Notice { text: "The stack was not fetched: no route".into() }]);
        assert_eq!(m.stack_fetch(ROOT), Some(Fetch::Missing(1)));
    }
}
