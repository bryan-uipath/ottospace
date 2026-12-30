//! Update: a checkout behind its own pull request moves forward to it, by the user's press alone, and only where nothing
//! of theirs could be lost: no uncommitted change, no commit GitHub lacks, no agent at work there. The shell runs git.
//! Design: `docs/ai/review/stacks.md`.

use super::repo_dots::Activity;
use super::stack_fetch::Why;
use super::{Effect, Model};
use crate::review::{commit_id, ref_name};

pub const USERS_ALONE: &str = "only the user updates their branch";

/// How a checkout stands to its pull request's commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Own {
    /// It has it, or had it (rebased since): GitHub has nothing new.
    Has,
    /// It is not on this Mac, or the checkout is under it.
    Newer,
    /// How many commits only the checkout has, and only the pull request.
    Parted { here: u32, there: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub how: Own,
    /// Tracked files have uncommitted changes.
    pub dirty: bool,
}

/// What the line over the files says; only `Offered` and `Failed` have a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Update {
    Offered,
    /// The last press moved nothing, `said` why: here, as a toast is on the main window.
    Failed(&'static str),
    Updating,
    Uncommitted,
    Working,
    Parted {
        here: u32,
        there: u32,
    },
}

/// A checkout's own pull request, as GitHub has it.
pub(super) struct OwnHead {
    number: u32,
    pub(super) oid: String,
    head: String,
}

impl Model {
    pub(super) fn own_head(&self, root: &str) -> Option<OwnHead> {
        // A fork's branch is not `origin`'s, whatever its name.
        let pr = self.checkout_pr(root).filter(|pr| !pr.is_cross_repository)?;
        let (oid, head) = (pr.head_ref_oid.clone()?, pr.head_ref_name.clone()?);
        (commit_id(&oid) && ref_name(&head)).then_some(OwnHead { number: pr.number, oid, head })
    }

    /// The checkouts to compare with their pull request's commit: each whose change is read, new or pushed to since the
    /// last look; `all`: each, as it may have moved.
    pub fn own_asks(&self, all: bool) -> Vec<(String, String)> {
        let ask = |root: &String| {
            let oid = self.own_head(root)?.oid;
            let known = self.owns.get(root).is_some_and(|(of, _)| *of == oid);
            (all || !known).then(|| (root.clone(), oid))
        };
        self.changes.keys().filter_map(ask).collect()
    }

    pub(super) fn own_seen(&mut self, root: String, oid: String, seen: Seen) {
        if self.own_head(&root).is_some_and(|own| own.oid == oid) {
            self.owns.insert(root, (oid, seen));
        }
    }

    /// The checkout at `root` is behind its own pull request: its number, and what can be done.
    pub fn own_update(&self, root: &str) -> Option<(u32, Update)> {
        if let Some(number) = self.owns_updating.get(root) {
            return Some((*number, Update::Updating));
        }
        let own = self.own_head(root)?;
        let (_, seen) = self.owns.get(root).filter(|(oid, _)| *oid == own.oid)?;
        let works = || self.activity(&[root], &self.placed()).0 == Activity::Working;
        let update = match seen.how {
            Own::Has => return None,
            Own::Parted { here, there } => Update::Parted { here, there },
            Own::Newer if seen.dirty => Update::Uncommitted,
            Own::Newer if works() => Update::Working,
            Own::Newer => match self.owns_failed.get(root) {
                Some((oid, why)) if *oid == own.oid => Update::Failed(why.said()),
                _ => Update::Offered,
            },
        };
        Some((own.number, update))
    }

    /// The user pressed Update at `root`.
    pub(super) fn stack_update(&mut self, root: String, effects: &mut Vec<Effect>) {
        let Some((number, Update::Offered | Update::Failed(_))) = self.own_update(&root) else { return };
        let (Some(own), Some(branch)) = (self.own_head(&root), self.checkout_branch_name(&root)) else { return };
        self.owns_failed.remove(&root);
        self.owns_updating.insert(root.clone(), number);
        effects.push(Effect::StackUpdate { root, branch, oid: own.oid, head: own.head });
    }

    /// It ended: what came is read, or why nothing moved.
    pub(super) fn stack_updated(&mut self, root: &str, came: Result<u32, Why>, effects: &mut Vec<Effect>) {
        let Some(number) = self.owns_updating.remove(root) else { return };
        // Fetched, it may be here though the branch did not move.
        self.stacks_again(root);
        let new = match came {
            Err(why) => {
                let oid = self.own_head(root).map(|own| own.oid).unwrap_or_default();
                self.owns_failed.insert(root.to_string(), (oid, why));
                return;
            }
            Ok(0) => "it was up to date".to_string(),
            Ok(1) => "1 new commit".into(),
            Ok(n) => format!("{n} new commits"),
        };
        if let Some((_, seen)) = self.owns.get_mut(root) {
            seen.how = Own::Has;
        }
        self.change_again(root);
        effects.push(Effect::Told { text: format!("Updated #{number}: {new}") });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::changes::tests::{ROOT, stacked};
    use crate::model::stack_fetch::Fetch;
    use crate::model::{Action, Origin};

    fn seen(m: &mut Model, how: Own, dirty: bool) {
        let (root, oid) = m.own_asks(true).pop().expect("a checkout to check");
        m.update(Action::OwnSeen { root, oid, seen: Seen { how, dirty } }.sent_by(Origin::System));
    }

    fn press(m: &mut Model, origin: Origin) -> Vec<Effect> {
        m.update(Action::StackUpdate { root: ROOT.into() }.sent_by(origin))
    }

    fn moves(effects: &[Effect]) -> bool {
        effects.iter().any(|e| matches!(e, Effect::StackUpdate { .. }))
    }

    /// Behind: a button, the user's alone, once at a time; then what came is said and read.
    #[test]
    fn a_checkout_behind_its_pull_request_is_updated_by_the_users_press() {
        let mut m = stacked();
        assert_eq!(m.own_update(ROOT), None, "not checked yet");
        seen(&mut m, Own::Newer, false);
        assert_eq!((m.own_update(ROOT), m.own_asks(false)), (Some((685, Update::Offered)), vec![]));
        for origin in [Origin::Socket, Origin::System] {
            assert!(!moves(&press(&mut m, origin)), "{origin:?}");
        }
        let effects = press(&mut m, Origin::User);
        let [Effect::StackUpdate { branch, oid, head, .. }] = &effects[..] else { panic!("{effects:?}") };
        assert_eq!((branch.as_str(), Some(oid)), ("feature", m.own_head(ROOT).map(|own| own.oid).as_ref()));
        assert_eq!(Some(head), m.checkout_pr(ROOT).and_then(|pr| pr.head_ref_name.as_ref()));
        assert_eq!(m.own_update(ROOT), Some((685, Update::Updating)));
        assert_eq!(press(&mut m, Origin::User), [], "one at a time");
        let ended = |came| Action::StackUpdated { root: ROOT.into(), came }.sent_by(Origin::System);
        assert_eq!(m.update(ended(Err(Why::Unreachable))), []);
        assert_eq!(m.own_update(ROOT), Some((685, Update::Failed("origin did not answer"))), "said there, and again");
        press(&mut m, Origin::User);
        assert!(m.update(ended(Ok(2))).contains(&Effect::Told { text: "Updated #685: 2 new commits".into() }));
        assert_eq!(m.own_update(ROOT), None);
        assert!(m.changes[ROOT].listing == crate::review::Listing::Reading, "its change is read again");
    }

    /// Something of the user's in the way: a line, never a button.
    #[test]
    fn what_could_lose_work_is_never_updated() {
        for (how, dirty, says) in [
            (Own::Newer, true, Some(Update::Uncommitted)),
            (Own::Parted { here: 1, there: 3 }, false, Some(Update::Parted { here: 1, there: 3 })),
            (Own::Has, true, None),
        ] {
            let mut m = stacked();
            seen(&mut m, how, dirty);
            assert_eq!(m.own_update(ROOT).map(|(_, update)| update), says);
            assert_eq!(press(&mut m, Origin::User), [], "{how:?}");
        }
        let mut m = stacked();
        seen(&mut m, Own::Newer, false);
        m.at_work = vec![crate::model::tests::session("claude", "s", ROOT, true, 2)];
        assert_eq!(m.own_update(ROOT), Some((685, Update::Working)));
        assert_eq!(press(&mut m, Origin::User), []);
    }

    /// Its own commit, not on this Mac, is Update's: Fetch stack counts the others.
    #[test]
    fn fetch_stack_does_not_count_the_checkouts_own() {
        let mut m = stacked();
        let (root, stack) = m.stack_asks(true).pop().unwrap();
        let own = m.own_head(ROOT).unwrap().oid;
        let other = stack.prs.iter().map(|(oid, _)| oid.clone()).find(|oid| *oid != own).unwrap();
        for (missing, says) in [(vec![own.clone()], None), (vec![own, other], Some(Fetch::Missing(1)))] {
            let (root, stack) = (root.clone(), stack.clone());
            m.update(Action::StackSeen { root, stack, missing, refs: vec![], behind: vec![] }.sent_by(Origin::System));
            assert_eq!(m.stack_fetch(ROOT), says);
        }
    }
}
