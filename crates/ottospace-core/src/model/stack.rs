//! What of a checkout's change shows: its own pull request, or another of its stack, from its own base or a
//! picked one. One pick a checkout, for every view of it: Changes, Review, the city, the second display.
//! Pure parts in `crate::changes`. Design: `docs/ai/review/stacks.md`.

use super::{Effect, Kind, Model, PaneId};
use crate::changes::{Chip, Choice, Pick, Place, pick_bases};
use crate::prs::Pr;
use crate::review::{Base, Change, File, Listing, bases, commit_id, ref_name};
use crate::viewer::Viewer;

impl Model {
    /// The open pull requests of the repository of the checkout at `root`.
    pub(super) fn checkout_open_prs(&self, root: &str) -> Option<&[Pr]> {
        let (_, open, _) = self.prs.iter().find(|(_, _, branches)| branches.iter().any(|b| b.path == root))?;
        Some(open.as_slice())
    }

    /// The branch checked out at `root` now, as Repos lists it.
    fn checkout_branch_name(&self, root: &str) -> Option<String> {
        self.repos.iter().flat_map(crate::model::Repo::checkouts).find(|c| c.path == root).map(|c| c.branch)
    }

    /// What the user picked to see of the checkout at `root`.
    pub fn change_pick(&self, root: &str) -> Option<&Pick> {
        self.picks.get(root)
    }

    /// The pull requests to pick from at `root`: the checkout's own stack in order (a stacked one's), then
    /// its tasks' others; none unless two or more.
    pub fn stack_prs(&self, root: &str) -> Vec<&Pr> {
        let Some(open) = self.checkout_open_prs(root) else { return Vec::new() };
        let stack = self.checkout_pr(root).map(|me| crate::changes::stack(open, me)).unwrap_or_default();
        let stacked = stack.iter().any(|c| matches!(c.place, Place::Parent | Place::Child));
        let numbers = stack.iter().filter(|_| stacked).filter_map(|chip| chip.number);
        let mut all: Vec<&Pr> = numbers.filter_map(|n| open.iter().find(|pr| pr.number == n)).collect();
        for pr in self.task_prs(root) {
            if !all.iter().any(|had| had.number == pr.number) {
                all.push(pr);
            }
        }
        if all.len() < 2 {
            all.clear();
        }
        all
    }

    /// The open pull requests of the tasks of the checkout at `root`: the checkout's own first, then
    /// each its tasks' briefs name in the same repository (`#985 · #991`).
    fn task_prs(&self, root: &str) -> Vec<&Pr> {
        let Some(open) = self.checkout_open_prs(root) else { return Vec::new() };
        let mut all: Vec<&Pr> = self.checkout_pr(root).into_iter().collect();
        let tasks = self.tasks.list.iter().filter(|t| !t.dismissed && self.task_checkout(t) == Some(root));
        let artifacts = tasks.filter_map(|t| self.brief(t.id)).flat_map(|brief| &brief.artifacts);
        for artifact in artifacts.filter(|a| a.kind == crate::summary::Kind::Pr) {
            let number = artifact.label.strip_prefix('#').and_then(|n| n.parse::<u32>().ok());
            // The repository's own: its number, and its link where both have one.
            let same = |pr: &&Pr| {
                Some(pr.number) == number && (artifact.url.is_none() || pr.url.is_none() || artifact.url == pr.url)
            };
            if let Some(pr) = open.iter().find(same).filter(|pr| !all.iter().any(|had| had.number == pr.number)) {
                all.push(pr);
            }
        }
        all
    }

    /// Whether pull request `number` is of the tasks of the checkout at `root`: others of its stack are
    /// drawn faded in the menu.
    pub fn pr_task(&self, root: &str, number: u32) -> bool {
        self.task_prs(root).iter().any(|pr| pr.number == number)
    }

    /// The pull request that shows at `root`: the one picked while it is there to pick, with a commit to
    /// read; else the checkout's own.
    pub fn shown_pr(&self, root: &str) -> Option<&Pr> {
        self.picked_pr(root).or_else(|| self.checkout_pr(root))
    }

    fn picked_pr(&self, root: &str) -> Option<&Pr> {
        let number = self.picks.get(root)?.pr?;
        let pr = self.stack_prs(root).into_iter().find(|pr| pr.number == number)?;
        pr.head_ref_oid.as_deref().is_some_and(commit_id).then_some(pr)
    }

    /// Whether pull request `number` can be shown at `root`: the checkout's own, or one with a commit to read.
    pub fn pr_readable(&self, root: &str, number: Option<u32>) -> bool {
        let pr = self.stack_prs(root).into_iter().find(|pr| Some(pr.number) == number);
        number == self.checkout_pr(root).map(|pr| pr.number)
            || pr.is_some_and(|pr| pr.head_ref_oid.as_deref().is_some_and(commit_id))
    }

    /// The stack of the pull request that shows at `root` (`changes::stack`); none without one.
    pub fn stack_at(&self, root: &str) -> Vec<Chip> {
        let Some(me) = self.shown_pr(root) else { return Vec::new() };
        crate::changes::stack(self.checkout_open_prs(root).unwrap_or_default(), me)
    }

    /// The checkout's own stack, root first, the one that shows as `Me`: one order, whichever shows.
    /// Empty unless stacked.
    pub fn stack_strip(&self, root: &str) -> Vec<Chip> {
        let Some((own, open)) = self.checkout_pr(root).zip(self.checkout_open_prs(root)) else { return Vec::new() };
        let shown = self.shown_pr(root).map(|pr| pr.number);
        let mut chips = crate::changes::stack(open, own);
        if !chips.iter().any(|chip| matches!(chip.place, Place::Parent | Place::Child)) {
            return Vec::new();
        }
        let at = chips.iter().position(|chip| chip.number.is_some() && chip.number == shown);
        for (n, chip) in chips.iter_mut().enumerate().filter(|(_, chip)| chip.number.is_some()) {
            chip.place = match at {
                Some(at) if n == at => Place::Me,
                Some(at) if n > at => Place::Child,
                _ => Place::Parent,
            };
        }
        chips
    }

    /// Where the pull request that shows stands in its stack, and of how many: `(2, 4)`. None unless stacked.
    pub fn stack_place(&self, root: &str) -> Option<(usize, usize)> {
        let strip = self.stack_strip(root);
        let mut numbered = strip.iter().filter(|chip| chip.number.is_some());
        let of = numbered.clone().count();
        numbered.position(|chip| chip.place == Place::Me).map(|at| (at + 1, of))
    }

    /// The bases the change at `root` may be read from, the default first (`changes::choices`).
    pub fn base_choices(&self, root: &str) -> Vec<Choice> {
        crate::changes::choices(&self.stack_at(root))
    }

    /// The base the change at `root` is read from, by its ref: the one picked, else its pull request's,
    /// unless the read fell back past it (none: the default branch).
    pub fn base_ref(&self, root: &str) -> Option<String> {
        if let Some(base) = self.picks.get(root).and_then(|pick| pick.base.clone()) {
            return Some(base);
        }
        let pr = self.shown_pr(root)?.base_ref_name.clone()?;
        let fell = match self.changes.get(root).map(|c| &c.listing) {
            Some(Listing::Read { base, .. }) => !pick_bases(&pr).contains(base),
            _ => false,
        };
        (!fell).then_some(pr)
    }

    /// The base's words on its button: a parent's number (`vs #683`), `vs last commit`, else the
    /// branch (`vs main`).
    pub fn base_label(&self, root: &str) -> String {
        let (stack, base) = (self.stack_at(root), self.base_ref(root));
        let chip = stack.iter().find(|chip| chip.place != Place::Me && Some(&chip.name) == base.as_ref());
        match (base.as_deref(), chip) {
            (Some(crate::review::LAST_COMMIT), _) => "vs last commit".into(),
            (_, Some(Chip { number: Some(n), .. })) => format!("vs #{n}"),
            (_, Some(root)) => format!("vs {}", root.name),
            _ => match self.changes.get(root).map(|c| &c.listing) {
                Some(Listing::Read { base, .. }) => format!("vs {base}"),
                _ => base.map_or("vs the default branch".into(), |base| format!("vs {base}")),
            },
        }
    }

    /// Why the change at `root` has no files: git failed, or the pull request picked is not on this Mac.
    pub fn unread_why(&self, root: &str) -> String {
        match self.picked_pr(root) {
            Some(pr) => format!(
                "#{} could not be read: its commits may not be on this Mac. Fetch them, then pick it again",
                pr.number
            ),
            None => "git could not read the change".into(),
        }
    }

    /// The user picked pull request `number` at `root` (`stack_prs`; none or the checkout's own: back to
    /// it). A base picked goes with the one it was of.
    pub(crate) fn pick_pr(&mut self, root: &str, number: Option<u32>) {
        let own = self.checkout_pr(root).map(|pr| pr.number);
        let number = number.filter(|n| Some(*n) != own);
        if number.is_some_and(|n| !self.stack_prs(root).iter().any(|pr| pr.number == n)) {
            return;
        }
        let was = self.picks.get(root).and_then(|pick| pick.pr);
        // Again: its commit may have come since.
        if number == was && number.is_some() && self.changes.get(root).is_some_and(|c| c.listing == Listing::Unread) {
            return self.change_again(root);
        }
        if number != was {
            self.pick(root, number, None);
        }
    }

    /// The user picked a base at `root`: one of the choices; the default (none, or the pull request's own).
    pub(crate) fn pick_base(&mut self, root: &str, base: Option<String>) {
        let own = self.shown_pr(root).and_then(|pr| pr.base_ref_name.clone());
        let base = base.filter(|base| Some(base) != own.as_ref());
        let was = self.picks.get(root).cloned().unwrap_or_default();
        if (base != was.base || was.gone) && self.base_choices(root).iter().any(|choice| choice.base == base) {
            self.pick(root, was.pr, base);
        }
    }

    fn pick(&mut self, root: &str, pr: Option<u32>, base: Option<String>) {
        if !self.repo_listed(root) {
            return;
        }
        let had = self.picks.remove(root).unwrap_or_default();
        let now = self.changes.get(root).and_then(|change| match &change.listing {
            Listing::Read { base, .. } => Some((base.clone(), change.head.clone())),
            _ => None,
        });
        // Picked again before the last one was read: the diffs are still from the one before.
        let was = if had.fresh { had.was } else { now };
        let branch = self.checkout_branch_name(root);
        self.picks.insert(root.to_string(), Pick { branch, pr, base, gone: false, fresh: true, was });
    }

    /// The change at `root` is read again.
    fn change_again(&mut self, root: &str) {
        if let Some(change) = self.changes.get_mut(root) {
            let change = std::sync::Arc::make_mut(change);
            change.asked.clear();
            change.listing = Listing::Reading;
        }
    }

    /// `]s` (`up`) or `[s`: the pull request over the one that shows at `root`, or the one it is based on.
    pub(super) fn stack_step(&mut self, root: &str, up: bool, effects: &mut Vec<Effect>) {
        let (Some(me), Some(open)) = (self.shown_pr(root), self.checkout_open_prs(root)) else {
            return effects.push(Effect::Notice { text: "No open pull request here".into() });
        };
        let next = match up {
            true => crate::changes::children(open, me),
            false => open
                .iter()
                .filter(|pr| crate::changes::children(open, pr).iter().any(|c| c.number == me.number))
                .collect(),
        };
        let text = match next[..] {
            [pr] if self.pr_readable(root, Some(pr.number)) => {
                let number = pr.number;
                return self.pick_pr(root, Some(number));
            }
            [pr] => format!("#{} cannot be shown: its commit is not known yet", pr.number),
            [] => format!("#{} is the {} of its stack", me.number, if up { "top" } else { "bottom" }),
            _ => format!("{} pull requests are on #{}: pick one", next.len(), me.number),
        };
        effects.push(Effect::Notice { text });
    }

    /// After every step, before the changes are asked: a pick lasts while its branch is checked out and it
    /// is still there to pick (a parent merged: the default, said on that branch). No pull requests read (gh
    /// failed, or off) never takes a pick: it waits for a read.
    pub(super) fn settle_picks(&mut self) {
        let mut picks = std::mem::take(&mut self.picks);
        picks.retain(|root, pick| self.repo_listed(root) && self.checkout_branch_name(root) == pick.branch);
        self.picks = picks;
        for root in self.picks.keys().cloned().collect::<Vec<_>>() {
            let read = self.checkout_open_prs(&root).is_some_and(|open| !open.is_empty());
            let Some(pick) = self.picks.get(&root).filter(|_| read).cloned() else { continue };
            // Another pull request no longer there (merged, or off its task's brief): the checkout's own.
            if pick.pr.is_some() && self.picked_pr(&root).is_none() {
                self.pick(&root, None, None);
            } else if pick.base.is_some() && !self.base_choices(&root).iter().any(|c| c.base == pick.base) {
                self.pick(&root, pick.pr, None);
                self.picks.entry(root).and_modify(|pick| pick.gone = true);
            }
        }
        self.picks.retain(|_, pick| pick.pr.is_some() || pick.base.is_some() || pick.gone || pick.fresh);
    }

    /// What the change at `root` is read from: the bases to try, whether they are its pull request's, and
    /// the commit it ends at (none: `HEAD`).
    pub(super) fn change_from(&self, root: &str) -> (Vec<String>, bool, Option<String>) {
        let head = self.picked_pr(root).and_then(|pr| pr.head_ref_oid.clone());
        let own = self.shown_pr(root).and_then(|pr| pr.base_ref_name.as_deref());
        match self.picks.get(root).and_then(|pick| pick.base.as_deref()) {
            Some(base) => (pick_bases(base), false, head),
            // Another pull request's from its own base alone.
            None if head.is_some() => (own.filter(|b| ref_name(b)).map(pick_bases).unwrap_or_default(), true, head),
            None => (bases(own), own.is_some_and(ref_name), None),
        }
    }

    /// The changes just picked that are read: each open diff of the one before is of the new one, the same
    /// file while it is in it, else the first not done.
    pub(super) fn settle_picked(&mut self, effects: &mut Vec<Effect>) {
        let landed = |(root, pick): (&String, &Pick)| {
            let change = self.changes.get(root).filter(|_| pick.fresh)?;
            (!matches!(change.listing, Listing::Reading | Listing::Unlisted))
                .then(|| (root.clone(), pick.was.clone(), change.clone()))
        };
        for (root, was, change) in self.picks.iter().filter_map(landed).collect::<Vec<_>>() {
            if let Some(pick) = self.picks.get_mut(&root) {
                (pick.fresh, pick.was) = (false, None);
            }
            if let (Some(was), Listing::Read { .. }) = (was, &change.listing) {
                self.diffs_follow(&root, &was, &change, effects);
                self.rail_follow(&root);
            }
        }
    }

    fn diffs_follow(&mut self, root: &str, was: &(String, Option<String>), change: &Change, effects: &mut Vec<Effect>) {
        let Listing::Read { files, base, .. } = &change.listing else { return };
        let of = |file: &File| Base {
            root: root.into(),
            base: base.clone(),
            from: file.from.clone(),
            head: change.head.clone(),
        };
        let top = root.trim_end_matches('/');
        let shows = |(id, view): (&PaneId, &Viewer)| {
            let from = view.base.as_ref().filter(|from| view.diff && from.root == root)?;
            if *id == super::rail_review::RAIL || (&from.base, &from.head) != (&was.0, &was.1) {
                return None;
            }
            let Kind::File { path } = &self.pane(*id)?.kind else { return None };
            Some((*id, path.strip_prefix(top)?.strip_prefix('/')?.to_string()))
        };
        for (id, path) in self.viewers.iter().filter_map(shows).collect::<Vec<_>>() {
            let list =
                self.viewers.get(&id).and_then(|view| view.opener).filter(|list| self.reviews.contains_key(list));
            if let Some(file) = files.iter().find(|file| file.path == path) {
                let Some(view) = self.viewers.get_mut(&id) else { continue };
                (view.base, view.again) = (Some(of(file)), true);
                view.record = view.record.take().map(|_| file.seen.clone());
                effects.push(Effect::DiffAgain { pane: id });
                continue;
            }
            // Not in this one: the first file not done, in its list's order.
            let pages = list.map(|list| self.review_pages(list)).unwrap_or_default();
            let mut pages = pages.iter().filter(|page| matches!(page.pick, crate::review::Pick::File(_)));
            let next = pages.clone().find(|page| !page.done).or(pages.next()).map(|page| page.name().to_string());
            let Some(file) = next.map_or(files.first(), |next| files.iter().find(|file| file.path == next)) else {
                continue;
            };
            let full = format!("{top}/{}", file.path);
            let opener = self.viewers.get(&id).and_then(|view| view.opener);
            let mut view = Viewer::diff(&full, opener, Some(of(file)));
            view.record = list.map(|_| file.seen.clone());
            self.viewers.insert(id, view);
            self.marks.forget_pane(id);
            if let Some(pane) = self.panes.iter_mut().find(|pane| pane.id == id) {
                pane.kind = Kind::File { path: full };
            }
            if let Some(review) = list.and_then(|list| self.reviews.get_mut(&list)) {
                review.selected = Some(crate::review::Pick::File(file.path.clone()));
            }
            effects.push(Effect::ViewFile { pane: id });
        }
    }
}
