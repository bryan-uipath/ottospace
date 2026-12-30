//! What of a checkout's change shows: its own pull request, or another of its stack, from its own base or a
//! picked one. One pick a checkout, for every view of it: Changes, Review, the city, the second display.
//! Pure parts in `crate::changes`. Design: `docs/ai/review/stacks.md`.

use super::{Effect, Kind, Model, PaneId};
use crate::changes::{Chip, Choice, Pick, Place, pick_bases, stacked};
use crate::features::Feature;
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
    pub(super) fn checkout_branch_name(&self, root: &str) -> Option<String> {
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
        let stacked = stacked(&stack);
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

    /// Those of `stack_prs` the strip does not show: its tasks' others, or with no strip all of them.
    /// None without the code view: the Changes section lists them.
    pub fn strip_others(&self, root: &str) -> Vec<&Pr> {
        if !self.features.on(Feature::SideRail) {
            return Vec::new();
        }
        let strip = self.stack_strip(root);
        let shown = |pr: &&Pr| strip.iter().any(|chip| chip.number == Some(pr.number));
        self.stack_prs(root).into_iter().filter(|pr| !shown(pr)).collect()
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
    pub(crate) fn pr_readable(&self, root: &str, number: Option<u32>) -> bool {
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
        if !stacked(&chips) {
            return Vec::new();
        }
        let whole = self.whole_at(root);
        let at = chips.iter().position(|chip| chip.number.is_some() && chip.number == shown);
        for (n, chip) in chips.iter_mut().enumerate().filter(|(_, chip)| chip.number.is_some()) {
            chip.place = match at {
                // The whole stack: each of it shows.
                _ if let Some(line) = &whole => match line.iter().any(|(number, _)| chip.number == Some(*number)) {
                    true => Place::Me,
                    false => Place::Child,
                },
                Some(at) if n == at => Place::Me,
                Some(at) if n > at => Place::Child,
                _ => Place::Parent,
            };
        }
        chips
    }

    /// Where the pull request that shows stands in its stack, and of how many: `(2, 4)`. None unless stacked.
    pub fn stack_place(&self, root: &str) -> Option<(usize, usize)> {
        if self.whole_at(root).is_some() {
            return None;
        }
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
    pub(super) fn base_ref(&self, root: &str) -> Option<String> {
        if self.whole_at(root).is_some() {
            return self.stack_root(root);
        }
        if let Some(base) = self.picks.get(root).and_then(|pick| pick.base.clone()) {
            return Some(base);
        }
        let pr = self.shown_pr(root)?.base_ref_name.clone()?;
        let fell = match self.changes.get(root).map(|c| &c.listing) {
            Some(Listing::Read { base, .. }) => !crate::changes::reads_from(base, &pr),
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
                Some(Listing::Read { base, .. }) => format!("vs {}", crate::review::base_name(base)),
                _ => base.map_or("vs the default branch".into(), |base| format!("vs {base}")),
            },
        }
    }

    /// Why the change at `root` has no files: git failed, or the pull request picked is not on this Mac.
    pub fn unread_why(&self, root: &str) -> String {
        let missing = matches!(self.stack_fetch(root), Some(super::stack_fetch::Fetch::Missing(_)));
        let then = if missing { "Fetch stack gets them" } else { "Fetch them, then pick it again" };
        match self.picked_pr(root) {
            _ if self.whole_at(root).is_some() => {
                format!("The whole stack could not be read: its commits may not be on this Mac. {then}")
            }
            Some(pr) => {
                format!("#{} could not be read: its commits may not be on this Mac. {then}", pr.number)
            }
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
        let pick = self.picks.get(root);
        let (was, whole) = (pick.and_then(|pick| pick.pr), pick.is_some_and(|pick| pick.whole));
        // Again: its commit, or its base, may have come since.
        let failed = |c: &std::sync::Arc<Change>| matches!(c.listing, Listing::Unread | Listing::NoBase);
        if number == was && !whole && number.is_some() && self.changes.get(root).is_some_and(failed) {
            return self.change_again(root);
        }
        if number != was || whole {
            self.pick(root, number, None, false);
        }
    }

    /// The user picked a base at `root`: one of the choices; the default (none, or the pull request's own).
    pub(crate) fn pick_base(&mut self, root: &str, base: Option<String>) {
        let own = self.shown_pr(root).and_then(|pr| pr.base_ref_name.clone());
        let base = base.filter(|base| Some(base) != own.as_ref());
        let was = self.picks.get(root).cloned().unwrap_or_default();
        if (base != was.base || was.gone || was.whole)
            && self.base_choices(root).iter().any(|choice| choice.base == base)
        {
            self.pick(root, was.pr, base, false);
        }
    }

    /// The whole stack as one change at `root`, or back to the pull request it came from.
    pub(crate) fn pick_whole(&mut self, root: &str, whole: bool, effects: &mut Vec<Effect>) {
        let was = self.picks.get(root).cloned().unwrap_or_default();
        if whole == was.whole {
            return;
        }
        match self.stack_line(root) {
            Err(text) if whole => effects.push(Effect::Notice { text }),
            _ => self.pick(root, was.pr, None, whole),
        }
    }

    /// `ga`: the whole stack, or one pull request again.
    pub(super) fn turn_whole(&mut self, root: &str, effects: &mut Vec<Effect>) {
        let whole = self.picks.get(root).is_some_and(|pick| pick.whole);
        self.pick_whole(root, !whole, effects);
    }

    /// The pull requests from the bottom of the stack up to its top, through the one that shows :
    /// each one's number and commit. Else why there is no one line, no number in it: a notice is in the state.
    pub(crate) fn stack_line(&self, root: &str) -> Result<Vec<(u32, String)>, String> {
        let shown = self.shown_pr(root).zip(self.checkout_open_prs(root));
        let Some((me, open)) = shown else { return Err("No open pull request here".into()) };
        let chips = self.stack_at(root);
        // The checkout's own stack's: another's has no strip to go back by.
        let own = self.checkout_pr(root).map(|own| crate::changes::stack(open, own)).unwrap_or_default();
        if !stacked(&chips) || !own.iter().any(|chip| chip.number == Some(me.number)) {
            return Err("This pull request is not in this checkout's stack".into());
        }
        let under = chips.iter().filter(|chip| chip.place == Place::Parent).filter_map(|chip| chip.number);
        let mut line: Vec<&Pr> = under.filter_map(|n| open.iter().find(|pr| pr.number == n)).collect();
        let mut at = me;
        loop {
            line.push(at);
            match self.stack_over(root, open, at)[..] {
                [over] if !line.iter().any(|pr| pr.number == over.number) => at = over,
                [] | [_] => break,
                _ => return Err("The stack forks: pick a pull request of one side".into()),
            }
        }
        let commit = |pr: &&Pr| match pr.head_ref_oid.clone().filter(|oid| commit_id(oid)) {
            Some(oid) => Ok((pr.number, oid)),
            None => Err("The whole stack cannot be shown: a commit of it is not known yet".into()),
        };
        line.iter().map(commit).collect()
    }

    /// The pull requests on `me`; at a fork under the checkout's own, the one its branch goes by.
    fn stack_over<'a>(&self, root: &str, open: &'a [Pr], me: &Pr) -> Vec<&'a Pr> {
        let over = crate::changes::children(open, me);
        let own = self.checkout_pr(root).map(|own| crate::changes::stack(open, own)).unwrap_or_default();
        let under = |n: u32| own.iter().any(|chip| chip.number == Some(n) && chip.place != Place::Child);
        match over.iter().find(|pr| under(pr.number)) {
            Some(pr) => vec![*pr],
            None => over,
        }
    }

    /// The whole stack, while it is what shows at `root` (`stack_line`).
    pub fn whole_at(&self, root: &str) -> Option<Vec<(u32, String)>> {
        self.picks.get(root).filter(|pick| pick.whole)?;
        self.stack_line(root).ok()
    }

    /// The branch under the stack that shows at `root`.
    fn stack_root(&self, root: &str) -> Option<String> {
        self.stack_at(root).into_iter().find(|chip| chip.place == Place::Root).map(|chip| chip.name)
    }

    fn pick(&mut self, root: &str, pr: Option<u32>, base: Option<String>, whole: bool) {
        if !self.repo_listed(root) {
            return;
        }
        let branch = self.checkout_branch_name(root);
        self.picks.insert(root.to_string(), Pick { branch, pr, base, whole, gone: false, fresh: true });
        // Its commits are others: none picked, until they are read.
        if let Some(change) = self.changes.get_mut(root) {
            let change = std::sync::Arc::make_mut(change);
            (change.commits, change.commits_of) = (None, None);
        }
    }

    /// The change at `root` is read again.
    pub(super) fn change_again(&mut self, root: &str) {
        if let Some(change) = self.changes.get_mut(root) {
            let change = std::sync::Arc::make_mut(change);
            change.asked.clear();
            change.listing = Listing::Reading;
            change.relight();
        }
        self.pick_fresh(root);
    }

    /// The change picked at `root` is another now (read again, or pushed to): its open diffs follow it too.
    pub(super) fn pick_fresh(&mut self, root: &str) {
        self.picks.entry(root.to_string()).and_modify(|pick| pick.fresh = true);
    }

    /// `]s` (`up`) or `[s`: the pull request over the one that shows at `root`, or the one it is based on.
    pub(super) fn stack_step(&mut self, root: &str, up: bool, effects: &mut Vec<Effect>) {
        let (Some(me), Some(open)) = (self.shown_pr(root), self.checkout_open_prs(root)) else {
            return effects.push(Effect::Notice { text: "No open pull request here".into() });
        };
        if self.whole_at(root).is_some() {
            return effects.push(Effect::Notice { text: "The whole stack shows: ga goes back to one".into() });
        }
        let next: Vec<&Pr> = if up {
            self.stack_over(root, open, me)
        } else {
            // As the strip draws it: the chip before this one's.
            let chips = self.stack_at(root);
            let parent = chips.iter().rfind(|chip| chip.place == Place::Parent).and_then(|chip| chip.number);
            open.iter().filter(|pr| Some(pr.number) == parent).collect()
        };
        let text = match next[..] {
            [pr] if self.pr_readable(root, Some(pr.number)) => {
                let number = pr.number;
                return self.pick_pr(root, Some(number));
            }
            [pr] if !self.stack_prs(root).iter().any(|had| had.number == pr.number) => {
                format!("#{} is not in this checkout's stack", pr.number)
            }
            [pr] => format!("#{} cannot be shown: its commit is not known yet", pr.number),
            [] => format!("#{} is the {} of its stack", me.number, if up { "top" } else { "bottom" }),
            _ => format!("{} pull requests are on #{}: pick one", next.len(), me.number),
        };
        effects.push(Effect::Notice { text });
    }

    /// After every step, before the changes are asked: a pick lasts while its branch is checked out and it
    /// is still there to pick (merged: the default, said on that branch). A failed read of the pull requests
    /// never takes a pick: it waits for the next.
    pub(super) fn settle_picks(&mut self) {
        let mut picks = std::mem::take(&mut self.picks);
        picks.retain(|root, pick| self.repo_listed(root) && self.checkout_branch_name(root) == pick.branch);
        self.picks = picks;
        for root in self.picks.keys().cloned().collect::<Vec<_>>() {
            let read = self.checkout_open_prs(&root).is_some();
            let Some(pick) = self.picks.get(&root).filter(|_| read).cloned() else { continue };
            // Another pull request no longer there (merged, or off its task's brief): the checkout's own.
            if pick.pr.is_some() && self.picked_pr(&root).is_none() {
                self.pick(&root, None, None, pick.whole);
                // The whole stack is still there to show, without it.
                let whole = self.whole_at(&root).is_some();
                self.picks.entry(root).and_modify(|pick| (pick.whole, pick.gone) = (whole, !whole));
            } else if (pick.whole && self.whole_at(&root).is_none())
                || (pick.base.is_some() && !self.base_choices(&root).iter().any(|c| c.base == pick.base))
            {
                self.pick(&root, pick.pr, None, false);
                self.picks.entry(root).and_modify(|pick| pick.gone = true);
            }
        }
        self.picks.retain(|_, pick| pick.pr.is_some() || pick.base.is_some() || pick.whole || pick.gone || pick.fresh);
    }

    /// The pull request picked at `root` is not known now (gh failed): its change stays as read.
    pub(super) fn pick_waits(&self, root: &str) -> bool {
        let Some(pick) = self.picks.get(root) else { return false };
        (pick.pr.is_some() && self.picked_pr(root).is_none()) || (pick.whole && self.whole_at(root).is_none())
    }

    /// The checkouts another pull request, or the whole stack, is picked at.
    pub fn picked_roots(&self) -> Vec<String> {
        self.picks.iter().filter(|(_, pick)| pick.pr.is_some() || pick.whole).map(|(root, _)| root.clone()).collect()
    }

    /// The open diffs of the change of the checkout at `root`, the second display's too.
    fn change_diffs<'a>(&'a self, root: &'a str) -> impl Iterator<Item = (PaneId, &'a Viewer, &'a Base)> {
        self.viewers.iter().filter_map(move |(id, view)| {
            let from = view.base.as_ref().filter(|from| view.diff && from.root == root && from.is_change())?;
            Some((*id, view, from))
        })
    }

    /// Whether a diff of the change at `root` is open: a pick there is read for it, its list closed.
    pub(super) fn change_diffed(&self, root: &str) -> bool {
        self.change_diffs(root).next().is_some()
    }

    /// What the change at `root` is read from: the bases to try, whether they are its pull request's, and
    /// the commit it ends at (none: `HEAD`); the whole stack's pull requests (`Base::layers`).
    pub(super) fn change_from(&self, root: &str) -> (Vec<String>, bool, Option<String>, Vec<(u32, String)>) {
        if let Some((line, under)) = self.whole_at(root).zip(self.stack_root(root)) {
            // The checkout's own at the top: with its commits not pushed, as alone.
            let own = self.checkout_pr(root).map(|pr| pr.number);
            let head = line.last().filter(|(number, _)| Some(*number) != own).map(|(_, oid)| oid.clone());
            let bases = if ref_name(&under) { pick_bases(&under) } else { Vec::new() };
            return (self.with_ours(root, &under, bases), false, head, self.layers_here(root, line));
        }
        let head = self.picked_pr(root).and_then(|pr| pr.head_ref_oid.clone());
        let own = self.shown_pr(root).and_then(|pr| pr.base_ref_name.as_deref());
        let picked = self.picks.get(root).and_then(|pick| pick.base.as_deref());
        let (bases, pr, head) = match picked {
            Some(base) => (pick_bases(base), false, head),
            // Another pull request's from its own base alone.
            None if head.is_some() => (own.filter(|b| ref_name(b)).map(pick_bases).unwrap_or_default(), true, head),
            None => (bases(own), own.is_some_and(ref_name), None),
        };
        (self.with_ours(root, picked.or(own).unwrap_or_default(), bases), pr, head, Vec::new())
    }

    /// The changes just picked that are read: each open diff of the checkout's change is of the new one, the
    /// same file while it is in it, else the first not done. One with a comment being typed holds them all
    /// till it is kept or left: its words are on its lines.
    pub(super) fn settle_picked(&mut self, effects: &mut Vec<Effect>) {
        let landed = |(root, pick): (&String, &Pick)| {
            let change = self.changes.get(root).filter(|_| pick.fresh)?;
            (!matches!(change.listing, Listing::Reading | Listing::Unlisted)).then(|| (root.clone(), change.clone()))
        };
        for (root, change) in self.picks.iter().filter_map(landed).collect::<Vec<_>>() {
            // The code view's may be of what is not committed.
            let rail = self.rail_open().filter(|open| open.root == root).map(|_| super::rail_review::RAIL);
            let typed = |id| self.typed_comment(id).is_some();
            if self.change_diffs(&root).any(|(id, ..)| typed(id)) || rail.is_some_and(typed) {
                continue;
            }
            if let Some(pick) = self.picks.get_mut(&root) {
                pick.fresh = false;
            }
            if matches!(change.listing, Listing::Read { .. }) {
                // A tour is of the change it was asked for.
                for (id, review) in &mut self.reviews {
                    let of = self.panes.iter().find(|pane| pane.id == *id).map(|pane| &pane.kind);
                    if matches!(of, Some(Kind::Review { root: of }) if *of == root) {
                        review.tour = Default::default();
                    }
                }
                self.side_rail.reading.tours.retain(|(_, of), _| *of != root);
                self.diffs_follow(&root, &change, effects);
                self.rail_follow(&root);
            }
        }
    }

    fn diffs_follow(&mut self, root: &str, change: &Change, effects: &mut Vec<Effect>) {
        let Listing::Read { files, base, .. } = &change.listing else { return };
        let of = |file: &File| change.base_of(root, base, file);
        let top = root.trim_end_matches('/');
        let shows = |(id, view, from): (PaneId, &Viewer, &Base)| {
            if id == super::rail_review::RAIL
                || (&from.base, &from.head, &from.layers) == (base, &change.head, &change.layers)
            {
                return None;
            }
            let Kind::File { path } = &self.pane(id)?.kind else { return None };
            Some((id, view.opener, path.strip_prefix(top)?.strip_prefix('/')?.to_string()))
        };
        for (id, opener, path) in self.change_diffs(root).filter_map(shows).collect::<Vec<_>>() {
            let list = opener.filter(|list| self.reviews.contains_key(list));
            let was = self.viewers.get(&id).and_then(|view| view.base.as_ref()?.from.clone());
            if let Some(file) = files.iter().find(|file| file.path == path) {
                let Some(view) = self.viewers.get_mut(&id) else { continue };
                (view.base, view.again) = (Some(of(file)), true);
                view.record = view.record.take().map(|_| file.seen.clone());
                effects.push(Effect::DiffAgain { pane: id });
                continue;
            }
            // The same file by another name: renamed in the one, not yet or no more in the other.
            let renamed = |file: &&File| file.from.as_ref() == Some(&path) || was.as_ref() == Some(&file.path);
            let renamed = files.iter().find(renamed).map(|file| file.path.clone());
            // Not in this one: the first file not done, in its list's order.
            let pages = list.map(|list| self.review_pages(list)).unwrap_or_default();
            let mut pages = pages.iter().filter(|page| matches!(page.pick, crate::review::Pick::File(_)));
            let first = pages.clone().find(|page| !page.done).or(pages.next()).map(|page| page.name().to_string());
            let next = renamed.or(first);
            let Some(file) = next.map_or(files.first(), |next| files.iter().find(|file| file.path == next)) else {
                continue;
            };
            let full = format!("{top}/{}", file.path);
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
