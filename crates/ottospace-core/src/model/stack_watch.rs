//! Whether what is on show is GitHub's newest, found out by itself: the pull requests of each change on show are asked for
//! again and again (a small read), and their repository read anew when one moved. Design: `docs/ai/review/stacks.md`.

use super::stack_update::Own;
use super::{Effect, Model};
use crate::prs::{Heads, Pr};

/// How a repository's last small reads went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Watch {
    /// The last answer was what is known.
    same: bool,
    /// How many failed in a row, and why the last did.
    missed: u32,
    why: &'static str,
    /// What moved when the repository was last read for it, and how often it was.
    moved: Heads,
    tries: u32,
    /// Why the last of those reads failed.
    failed: Option<&'static str>,
}

/// One that fails may be a hiccup: said from this many.
const MISSED: u32 = 2;
/// How often the repository is read for one answer: GitHub's list may lag behind it.
const TRIES: u32 = 3;

/// What the strip says of GitHub while nothing newer is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fresh {
    Checking,
    /// GitHub answered; git is not done with the checkout.
    Comparing,
    Current,
    /// The checkout had GitHub's commit, and was rebased, amended or reset since.
    NothingNewer,
    Unread(&'static str),
}

/// The pull requests to ask GitHub for, of one repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watched {
    pub repo: String,
    /// `owner/name` on GitHub.
    pub slug: String,
    pub numbers: Vec<u32>,
}

/// Whether the list has each pull request where GitHub says it is.
fn same(open: &[Pr], heads: &Heads) -> bool {
    heads.iter().all(|(number, at)| {
        let known = open.iter().find(|pr| pr.number == *number);
        let known = known.map(|pr| (pr.head_ref_oid.as_deref(), pr.base_ref_name.as_deref()));
        known == at.as_ref().map(|(oid, base)| (Some(oid.as_str()), Some(base.as_str())))
    })
}

impl Model {
    /// The checkouts whose stack is on show: a review list's, the second display's, the Changes section's.
    fn stacks_shown(&self) -> Vec<&str> {
        let panes = self.shown_panes().into_iter().filter_map(|id| self.pane(id));
        let reviews = panes.filter_map(|pane| match &pane.kind {
            crate::Kind::Review { root } => Some(root.as_str()),
            _ => None,
        });
        let rail = self.rail_page().and_then(|_| self.empty_folder(super::city::At::Rail));
        let section = self.changes_root().filter(|_| self.sidebar() == Some(super::Section::Changes));
        reviews.chain(rail).chain(section).collect()
    }

    /// What to ask GitHub for: the pull requests of each stack on show.
    pub fn prs_watched(&self) -> Vec<Watched> {
        let mut all: Vec<Watched> = Vec::new();
        for root in self.stacks_shown() {
            let prs: Vec<_> = self.stack_prs(root).into_iter().chain(self.checkout_pr(root)).collect();
            let Some(slug) = prs.iter().find_map(|pr| pr.base_slug()) else { continue };
            let Some(repo) = self.pr_repo(root) else { continue };
            let numbers = prs.iter().map(|pr| pr.number);
            match all.iter_mut().find(|of| of.repo == repo) {
                Some(of) => of.numbers.extend(numbers),
                None => all.push(Watched { repo: repo.to_string(), slug, numbers: numbers.collect() }),
            }
        }
        for of in &mut all {
            of.numbers.sort_unstable();
            of.numbers.dedup();
        }
        all
    }

    /// GitHub's answer for `repo`, or why there is none. One that moved, was closed or has another base: all are read
    /// again.
    pub(super) fn prs_watch(&mut self, repo: String, came: Result<Heads, &'static str>, effects: &mut Vec<Effect>) {
        let watch = self.prs_watch.entry(repo.clone()).or_default();
        let heads = match came {
            Ok(heads) => heads,
            Err(why) => {
                (watch.same, watch.why) = (false, why);
                watch.missed = watch.missed.saturating_add(1);
                return;
            }
        };
        watch.missed = 0;
        let Some((_, open, _)) = self.prs.iter().find(|(of, ..)| *of == repo) else { return };
        watch.same = same(open, &heads);
        if watch.same {
            (watch.moved, watch.tries, watch.failed) = Default::default();
            return;
        }
        if self.prs_refreshing.contains_key(&repo) {
            return;
        }
        if watch.moved != heads {
            (watch.moved, watch.tries) = (heads, 0);
        }
        if watch.tries < TRIES {
            watch.tries += 1;
            watch.failed = None;
            self.prs_refreshing.insert(repo.clone(), false);
            effects.push(Effect::PrsRefresh { repo });
        }
    }

    /// The list came: what moved may be in it now, told at once and not at the next small read.
    pub(super) fn prs_watch_known(&mut self, repo: &str) {
        let Some((_, open, _)) = self.prs.iter().find(|(of, ..)| of == repo) else { return };
        let Some(watch) = self.prs_watch.get_mut(repo) else { return };
        if watch.missed == 0 && !watch.moved.is_empty() && same(open, &watch.moved) {
            watch.same = true;
            (watch.moved, watch.tries, watch.failed) = Default::default();
        }
    }

    /// The read for what moved ended.
    pub(super) fn prs_watch_read(&mut self, repo: &str, why: Option<&'static str>) {
        if let Some(watch) = self.prs_watch.get_mut(repo) {
            watch.failed = why;
        }
    }

    /// What to say at `root`; none: no pull request, a fork's (not compared), or a line of its own says what is newer.
    pub fn stack_fresh(&self, root: &str) -> Option<Fresh> {
        self.checkout_pr(root)?;
        let repo = self.pr_repo(root)?;
        let watch = self.prs_watch.get(repo).cloned().unwrap_or_default();
        if watch.missed >= MISSED {
            return Some(Fresh::Unread(watch.why));
        }
        let own = self.own_head(root)?;
        if self.prs_refreshing.contains_key(repo) {
            return Some(Fresh::Checking);
        }
        if !watch.same {
            let behind = (watch.tries >= TRIES).then_some("its list of pull requests is behind");
            return Some(watch.failed.or(behind).map_or(Fresh::Checking, Fresh::Unread));
        }
        let own = self.owns.get(root).filter(|(oid, _)| *oid == own.oid).map(|(_, how)| *how);
        match (own, self.stack_missing(root)) {
            (Some(Own::Has), Some(0)) => Some(Fresh::Current),
            (Some(Own::Had), Some(0)) => Some(Fresh::NothingNewer),
            (None, _) | (Some(Own::Has | Own::Had), None) => Some(Fresh::Comparing),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::changes::tests::{ROOT, stacked};
    use crate::model::{Action, Origin};

    const NO: Result<Heads, &str> = Err("gh did not answer");

    fn repo(m: &Model) -> String {
        m.pr_repo(ROOT).expect("its repository").to_string()
    }

    fn answer(m: &mut Model, came: Result<Heads, &'static str>) -> Vec<Effect> {
        m.update(Action::PrsWatched { repo: repo(m), came }.sent_by(Origin::System))
    }

    fn reads(effects: &[Effect]) -> bool {
        effects.iter().any(|e| matches!(e, Effect::PrsRefresh { .. }))
    }

    fn ended(m: &mut Model, why: Option<&'static str>) -> Vec<Effect> {
        m.update(Action::PrsRefreshed { repo: repo(m), why }.sent_by(Origin::System))
    }

    /// GitHub as the model has it.
    fn heads(m: &Model) -> Heads {
        let at = |pr: &crate::prs::Pr| pr.head_ref_oid.clone().zip(pr.base_ref_name.clone());
        m.stack_prs(ROOT).into_iter().map(|pr| (pr.number, at(pr))).collect()
    }

    fn checked(m: &mut Model, how: Own, missing: Vec<String>) {
        let (root, stack) = m.stack_asks(true).pop().unwrap();
        m.update(Action::StackSeen { root, stack, missing, refs: vec![], behind: vec![] }.sent_by(Origin::System));
        let (root, oid) = m.own_asks(true).pop().unwrap();
        m.update(Action::OwnSeen { root, oid, how }.sent_by(Origin::System));
    }

    /// Up to date once GitHub said so and all of it is here; behind, its own line says so instead.
    #[test]
    fn it_is_up_to_date_only_once_everything_is_known() {
        let mut m = stacked();
        checked(&mut m, Own::Has, vec![]);
        assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Checking), "GitHub was not asked");
        let mut m = stacked();
        let same = heads(&m);
        assert!(same.len() > 1 && answer(&mut m, Ok(same)).is_empty());
        assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Comparing));
        let one = m.stack_asks(true)[0].1.prs[0].0.clone();
        for (how, missing, says) in [
            (Own::Has, vec![], Some(Fresh::Current)),
            (Own::Had, vec![], Some(Fresh::NothingNewer)),
            (Own::Newer, vec![], None),
            (Own::Has, vec![one], None),
        ] {
            checked(&mut m, how, missing);
            assert_eq!(m.stack_fresh(ROOT), says, "{how:?}");
        }
    }

    /// A push is read by itself, quietly, and not for ever; never called up to date till the list has it.
    #[test]
    fn a_push_is_noticed_and_read() {
        let mut m = stacked();
        checked(&mut m, Own::Has, vec![]);
        let same = heads(&m);
        let mut moved = same.clone();
        moved[0].1 = Some(("7".repeat(40), "main".into()));
        for _ in 0..TRIES {
            assert!(reads(&answer(&mut m, Ok(moved.clone()))));
            assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Checking));
            assert!(!reads(&answer(&mut m, Ok(moved.clone()))), "one at a time");
            assert_eq!(ended(&mut m, Some("gh did not answer")), [], "nobody asked: no toast");
            assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Unread("gh did not answer")));
        }
        assert!(!reads(&answer(&mut m, Ok(moved.clone()))));
        answer(&mut m, Ok(same.clone()));
        assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Current));
        assert!(reads(&answer(&mut m, Ok(moved))), "back, then pushed again");
        ended(&mut m, None);
        assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Checking), "the list still lacks it");
        let mut closed = same;
        closed[0].1 = None;
        assert!(reads(&answer(&mut m, Ok(closed))));
    }

    /// The list has what moved: no longer being checked, before GitHub is asked again.
    #[test]
    fn a_list_with_what_moved_ends_the_check() {
        let mut m = stacked();
        checked(&mut m, Own::Has, vec![]);
        let mut moved = heads(&m);
        let last = moved.len() - 1;
        moved[last].1.as_mut().unwrap().0 = "7".repeat(40);
        assert!(reads(&answer(&mut m, Ok(moved.clone()))));
        let (of, mut prs, branches) = m.prs[0].clone();
        prs.iter_mut().find(|pr| pr.number == moved[last].0).unwrap().head_ref_oid = Some("7".repeat(40));
        m.update(Action::SetPrs { repo: of, prs, branches }.sent_by(Origin::System));
        ended(&mut m, None);
        assert_ne!(m.stack_fresh(ROOT), Some(Fresh::Checking));
        let same = heads(&m);
        assert_eq!(same, moved);
        assert!(answer(&mut m, Ok(same)).is_empty());
    }

    /// One miss is no longer called up to date, two are said; the user's own failed ↻ is not taken back by a good one.
    #[test]
    fn missed_answers_are_said() {
        let mut m = stacked();
        checked(&mut m, Own::Has, vec![]);
        let same = heads(&m);
        answer(&mut m, Ok(same.clone()));
        answer(&mut m, NO);
        assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Checking));
        answer(&mut m, NO);
        assert_eq!(m.stack_fresh(ROOT), Some(Fresh::Unread("gh did not answer")));
        m.update(Action::PrsRefresh { root: ROOT.into() });
        assert_eq!(ended(&mut m, Some("gh did not answer")).len(), 1, "told");
        answer(&mut m, Ok(same));
        assert_eq!((m.stack_fresh(ROOT), m.prs_unread(ROOT)), (Some(Fresh::Current), Some("gh did not answer")));
    }
}
