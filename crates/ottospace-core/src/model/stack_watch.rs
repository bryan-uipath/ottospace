//! Whether what is on show is GitHub's newest, found out by itself: the pull requests of each change on show are asked for
//! again and again (a small read), and their repository read anew when one moved. Design: `docs/ai/review/stacks.md`.

use super::stack_update::Own;
use super::{Effect, Model};
use crate::prs::Heads;

/// How a repository's last small reads went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Watch {
    /// How many failed in a row.
    missed: u32,
    /// What moved when the repository was last read for it: an answer that does not change that is not read for again.
    moved: Heads,
}

/// One that fails may be a hiccup: said from this many.
const MISSED: u32 = 2;

/// What the strip says of GitHub while nothing newer is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fresh {
    Checking,
    Current,
    Unread(&'static str),
}

impl Model {
    /// The pull requests to ask GitHub for, by repository: those of each change on show, and of its stack.
    pub fn prs_watched(&self) -> Vec<(String, Vec<u32>)> {
        let mut all: std::collections::BTreeMap<String, Vec<u32>> = Default::default();
        for root in self.changes.keys() {
            let Some(repo) = self.pr_repo(root) else { continue };
            let numbers = self.stack_prs(root).into_iter().chain(self.checkout_pr(root)).map(|pr| pr.number);
            all.entry(repo.to_string()).or_default().extend(numbers);
        }
        for numbers in all.values_mut() {
            numbers.sort_unstable();
            numbers.dedup();
            numbers.truncate(crate::prs::MOST_WATCHED);
        }
        all.into_iter().filter(|(_, numbers)| !numbers.is_empty()).collect()
    }

    /// GitHub's answer for `repo`; none: it did not. One that moved, was closed or has another base: all are read again.
    pub(super) fn prs_watch(&mut self, repo: String, heads: Option<Heads>, effects: &mut Vec<Effect>) {
        let watch = self.prs_watch.entry(repo.clone()).or_default();
        let Some(heads) = heads else {
            watch.missed = watch.missed.saturating_add(1);
            return;
        };
        watch.missed = 0;
        let Some((_, open, _)) = self.prs.iter().find(|(of, ..)| *of == repo) else { return };
        let same = heads.iter().all(|(number, at)| {
            let known = open.iter().find(|pr| pr.number == *number);
            let known = known.map(|pr| (pr.head_ref_oid.as_deref(), pr.base_ref_name.as_deref()));
            known == at.as_ref().map(|(oid, base)| (Some(oid.as_str()), Some(base.as_str())))
        });
        if same {
            self.prs_unread.remove(&repo);
        } else if watch.moved != heads && !self.prs_refreshing.contains_key(&repo) {
            watch.moved = heads;
            self.prs_refreshing.insert(repo.clone(), false);
            effects.push(Effect::PrsRefresh { repo });
        }
    }

    /// What to say at `root`; none: no pull request, a fork's (not compared), or a line of its own says what is newer.
    pub fn stack_fresh(&self, root: &str) -> Option<Fresh> {
        let (repo, own) = (self.pr_repo(root)?, self.own_head(root)?);
        if self.prs_refreshing.contains_key(repo) {
            return Some(Fresh::Checking);
        }
        if let Some(why) = self.prs_unread.get(repo) {
            return Some(Fresh::Unread(why));
        }
        if self.prs_watch.get(repo).is_some_and(|watch| watch.missed >= MISSED) {
            return Some(Fresh::Unread("GitHub did not answer"));
        }
        let own = self.owns.get(root).filter(|(oid, _)| *oid == own.oid).map(|(_, how)| *how);
        match (own, self.stack_missing(root)) {
            (Some(Own::Has), Some(0)) => Some(Fresh::Current),
            (None, _) | (Some(Own::Has), None) => Some(Fresh::Checking),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::changes::tests::{ROOT, stacked};
    use crate::model::{Action, Origin};

    fn answer(m: &mut Model, heads: Option<Heads>) -> Vec<Effect> {
        let repo = m.pr_repo(ROOT).expect("its repository").to_string();
        m.update(Action::PrsWatched { repo, heads }.sent_by(Origin::System))
    }

    /// GitHub as the model has it.
    fn heads(m: &Model) -> Heads {
        let (_, open, _) = &m.prs[0];
        let (_, numbers) = m.prs_watched().pop().expect("pull requests on show");
        let at = |n| open.iter().find(|pr| pr.number == n);
        let at = |n| at(n).and_then(|pr| pr.head_ref_oid.clone().zip(pr.base_ref_name.clone()));
        numbers.into_iter().map(|n| (n, at(n))).collect()
    }

    fn checked(m: &mut Model, how: Own, missing: Vec<String>) {
        let (root, stack) = m.stack_asks(true).pop().unwrap();
        m.update(Action::StackSeen { root, stack, missing, refs: vec![], behind: vec![] }.sent_by(Origin::System));
        let (root, oid) = m.own_asks(true).pop().unwrap();
        m.update(Action::OwnSeen { root, oid, how }.sent_by(Origin::System));
    }

    /// Up to date once all of it is known to be here; behind, its own line says so instead.
    #[test]
    fn it_is_up_to_date_only_once_everything_is_known() {
        let mut m = stacked();
        assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Checking));
        checked(&mut m, Own::Has, vec![]);
        assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Current));
        checked(&mut m, Own::Newer, vec![]);
        assert_eq!(m.stack_fresh(ROOT), None);
        let one = m.stack_asks(true)[0].1.prs[0].0.clone();
        checked(&mut m, Own::Has, vec![one]);
        assert_eq!(m.stack_fresh(ROOT), None);
    }

    /// A push is read by itself, once, and quietly; the same answer again is not.
    #[test]
    fn a_push_is_noticed_and_read_once() {
        let mut m = stacked();
        checked(&mut m, Own::Has, vec![]);
        let same = heads(&m);
        assert!(same.len() > 1 && answer(&mut m, Some(same.clone())).is_empty());
        let mut moved = same.clone();
        moved[0].1 = Some(("7".repeat(40), "main".into()));
        assert!(matches!(&answer(&mut m, Some(moved.clone()))[..], [Effect::PrsRefresh { .. }]));
        assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Checking));
        let repo = m.pr_repo(ROOT).unwrap().to_string();
        let why = Some("gh did not answer");
        let ended = m.update(Action::PrsRefreshed { repo, why }.sent_by(Origin::System));
        assert_eq!(ended, [], "nobody asked: no toast");
        assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Unread("gh did not answer")));
        assert_eq!(answer(&mut m, Some(moved)), [], "not read for again");
        assert_eq!(answer(&mut m, Some(same.clone())), []);
        assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Current));
        let mut closed = same;
        closed[0].1 = None;
        assert!(matches!(&answer(&mut m, Some(closed))[..], [Effect::PrsRefresh { .. }]));
    }

    #[test]
    fn one_missed_answer_is_not_said() {
        let mut m = stacked();
        checked(&mut m, Own::Has, vec![]);
        answer(&mut m, None);
        assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Current));
        answer(&mut m, None);
        assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Unread("GitHub did not answer")));
        let same = heads(&m);
        answer(&mut m, Some(same));
        assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Current));
    }
}
