//! The review list pane in the model (`Kind::Review { root }`): a checkout's
//! change from its base, in reading order (`crate::review`), its keys, clicks and files done. The
//! shell reads the change asked (`Model::changes_asked`) and opens each file's diff from the same base;
//! never a path in the state.

use super::city::At;
use super::{Effect, Kind, Mode, Model, PaneId};
use crate::changes::{Area, Done};
use crate::insets::Shown;
use crate::layout::Axis;
use crate::review::{BRIEF, Base, Entry, File, Listing, Page, Pick, Review, Seen};
use crate::viewer::Read;

/// Why a client's report of a change is refused: only the shell reads it.
pub(crate) const SHELLS_ALONE: &str = "only Taloplex reads a checkout's change";
/// The brief's piece of the progress bar is as wide as a change of this many lines.
const BRIEF_SIZE: u32 = 20;
/// Said when Review finds no checkout to show.
pub(crate) const NO_CHECKOUT: &str = "No checkout on show: open one from Repos or ⌘P, then Review";

impl Model {
    /// The review list of pane `pane`, if it is one.
    pub fn review(&self, pane: PaneId) -> Option<&Review> {
        self.reviews.get(&pane)
    }

    /// The focused review list, while ottospace has the keyboard: its keys move it.
    pub fn keyboard_review(&self) -> Option<PaneId> {
        let id = self.focused.filter(|_| self.mode() == Mode::Normal && !self.keys)?;
        matches!(self.pane(id)?.kind, Kind::Review { .. }).then_some(id)
    }

    /// Whether `key` is the focused review list's: else it is a shortcut's.
    pub fn review_takes(&self, key: &str) -> bool {
        let review = self.keyboard_review().and_then(|id| self.reviews.get(&id));
        review.is_some_and(|review| {
            matches!(key, "up" | "down" | "enter" | "space" | "j" | "k" | "]" | "[" | "g")
                || (matches!(key, "f" | "s") && review.bracket.is_some())
                || (key == "a" && review.after_g)
                || (key == "escape" && (review.after_g || review.tour.at.is_some()))
        }) || self.tour_listed(key).is_some()
    }

    /// The palette or a Repos row: the change of `root` (default: the checkout on show) in a
    /// list beside the focused pane, or in it if empty; the list of it on show, focused. Only a
    /// checkout the Repos section lists. Its change is read again: its branch may have moved
    /// since a city or a list read it.
    pub(crate) fn review_open(&mut self, root: Option<String>, effects: &mut Vec<Effect>) {
        let Some(root) = self.checkout_to_open(root, NO_CHECKOUT, effects) else { return };
        if let Some(change) = self.changes.get_mut(&root) {
            std::sync::Arc::make_mut(change).asked.clear();
        }
        let shown = self.layout.as_ref().map(|layout| layout.leaves()).unwrap_or_default();
        let open =
            shown.into_iter().find(|id| self.pane(*id).is_some_and(|p| p.kind == Kind::Review { root: root.clone() }));
        match open {
            Some(id) => self.focus(id, effects),
            None => {
                self.open(Kind::Review { root }, Axis::Right, None, effects);
            }
        }
    }

    /// The shell read the change of the checkout at `root` for `asked`: from `base` (none: no
    /// base git has), its files (none: git could not). An answer for other bases is stale.
    pub(super) fn review_listed(
        &mut self,
        root: String,
        asked: Vec<String>,
        base: Option<String>,
        files: Option<Vec<File>>,
        cut: bool,
        head: Option<String>,
        effects: &mut Vec<Effect>,
    ) {
        let base = base.filter(|base| asked.contains(base));
        let change = self.changes.get_mut(&root).filter(|change| change.asked == asked && change.head == head);
        let Some(change) = change else { return };
        let listing = match (base, files) {
            (None, _) => Listing::NoBase,
            (Some(_), None) => Listing::Unread,
            (Some(base), Some(files)) => {
                let plain = |path: &str| !path.is_empty() && path.split('/').all(crate::explorer::listable);
                let mut files: Vec<File> = files.into_iter().filter(|file| plain(&file.path)).collect();
                let cut = cut || files.len() > crate::review::MAX_FILES;
                files.truncate(crate::review::MAX_FILES);
                Listing::Read { files, base, cut }
            }
        };
        let change = std::sync::Arc::make_mut(change);
        (change.listing, change.listed_of, change.moved) = (listing, Some(change.asking), false);
        change.commits.take_if(|_| !matches!(change.listing, Listing::Read { .. }));
        change.relight();
        self.review_followed(&root, effects);
    }

    /// `head` is the commit `root`'s change is known at, or it has none held: nothing to say.
    pub fn review_head_known(&self, root: &str, head: &str) -> bool {
        self.changes.get(root).is_none_or(|change| change.local_head.as_deref() == Some(head))
    }

    /// The commit checked out at `root` now; `listed`: the one its change, taken next, was read at.
    pub(super) fn review_head(&mut self, root: &str, head: Option<String>, listed: bool) {
        let Some(change) = self.changes.get_mut(root).filter(|change| change.local_head != head) else { return };
        let change = std::sync::Arc::make_mut(change);
        match listed {
            true => change.local_head = head,
            false => change.checked_out(head),
        }
    }

    /// A key in the focused review list: ↑ ↓ (`k` `j`) move, ↵ opens the file's diff (or turns
    /// the generated files), Space marks it done or not, `]f` `[f` open the next or previous file's, `]s` `[s` the
    /// pull request over it in its stack or under it, `ga` the whole stack or one; `gt` asks for the tour or takes it, `]t` `[t` its stops, Esc ends it.
    pub(super) fn review_key(&mut self, key: &str, effects: &mut Vec<Effect>) {
        let Some(id) = self.keyboard_review() else { return };
        let tours = self.tour_listed(key).is_some();
        let Some(review) = self.reviews.get_mut(&id) else { return };
        review.touched = true;
        let after_g = std::mem::replace(&mut review.after_g, key == "g");
        match (review.bracket.take(), key) {
            (bracket, "t") if tours => self.tour_turn(id, bracket, effects),
            (_, "escape") if !after_g => self.tour_end(id),
            (None, "a") if after_g => {
                if let Some(Kind::Review { root }) = self.pane(id).map(|pane| pane.kind.clone()) {
                    self.turn_whole(&root, effects);
                }
            }
            (None, "]" | "[") => review.bracket = Some(key == "]"),
            (Some(forward), "f") => self.review_step(id, forward, effects),
            (Some(forward), "s") => {
                if let Some(Kind::Review { root }) = self.pane(id).map(|pane| pane.kind.clone()) {
                    self.stack_step(&root, forward, effects);
                }
            }
            (_, "down" | "j" | "up" | "k") => {
                if let Some(to) = review.step(matches!(key, "down" | "j"), false) {
                    review.selected = Some(to);
                }
            }
            (_, "enter") => {
                if let Some(pick) = review.selected.clone() {
                    self.review_choose(id, pick, effects);
                }
            }
            (_, "space") => {
                if let Some(pick) = review.selected.clone() {
                    self.review_turn_done(id, &pick);
                }
            }
            _ => {}
        }
    }

    /// A click on row `row` of review `pane`: selected, and opened as ↵ would.
    pub(super) fn review_click(&mut self, pane: PaneId, row: usize, effects: &mut Vec<Effect>) {
        if !self.shown_panes().contains(&pane) {
            return;
        }
        let Some(review) = self.reviews.get_mut(&pane) else { return };
        let Some(pick) = review.rows().get(row).and_then(|row| review.pick(row)) else { return };
        review.selected = Some(pick.clone());
        self.focus(pane, effects);
        self.review_choose(pane, pick, effects);
    }

    /// A click on the box of row `row` of review `pane`: its file done, or not; nothing opens.
    pub(super) fn review_done(&mut self, pane: PaneId, row: usize) {
        // The list's own box, or the one in the header of a diff it opened.
        let shown = self.shown_panes();
        if !shown.contains(&pane) && !shown.iter().any(|id| self.review_shown(*id).is_some_and(|(of, _)| of == pane)) {
            return;
        }
        let Some(review) = self.reviews.get_mut(&pane) else { return };
        review.touched = true;
        if let Some(pick) = review.rows().get(row).and_then(|row| review.pick(row)) {
            self.review_turn_done(pane, &pick);
        }
    }

    /// The brief of the checkout at `root` as a done change is kept: by its words. None: not read yet.
    pub(super) fn brief_tick(&self, root: &str) -> Option<Done> {
        Some((root.into(), Area::Branch, BRIEF.into(), self.review_brief(root)?.record.clone()))
    }

    /// Whether the user read the brief of review `pane`, its words the same since.
    pub fn review_brief_done(&self, pane: PaneId) -> bool {
        let Some(Kind::Review { root }) = self.pane(pane).map(|p| &p.kind) else { return false };
        self.brief_done(root)
    }

    pub(super) fn brief_done(&self, root: &str) -> bool {
        self.brief_tick(root).is_some_and(|tick| self.done.contains(&tick))
    }

    fn review_turn_done(&mut self, pane: PaneId, pick: &Pick) {
        let Some(Kind::Review { root }) = self.pane(pane).map(|p| &p.kind) else { return };
        let path = match pick {
            Pick::Brief => return self.brief_tick(root).into_iter().for_each(|tick| self.turn_done(tick)),
            Pick::File(path) => path,
            Pick::Generated => return,
        };
        let file = self.reviews.get(&pane).and_then(|review| review.files().iter().find(|file| file.path == *path));
        if let Some(file) = file {
            self.turn_done((root.clone(), Area::Branch, path.clone(), file.seen.clone()));
        }
    }

    /// The files of review `pane` the user marked done, each the same since: the Changes section's too.
    pub fn review_files_done(&self, pane: PaneId) -> std::collections::BTreeSet<String> {
        let (Some(review), Some(Kind::Review { root })) = (self.reviews.get(&pane), self.pane(pane).map(|p| &p.kind))
        else {
            return Default::default();
        };
        let tick = |file: &&File| (root.clone(), Area::Branch, file.path.clone(), file.seen.clone());
        let files = review.files().iter().filter(|_| !self.done.is_empty());
        files.filter(|file| self.done.contains(&tick(file))).map(|file| file.path.clone()).collect()
    }

    /// The files of review `pane` in reading order, each as a page to read: the generated ones only
    /// while they show.
    pub fn review_pages(&self, pane: PaneId) -> Vec<Page> {
        let Some(review) = self.reviews.get(&pane) else { return Vec::new() };
        let (files, done) = (review.files(), self.review_files_done(pane));
        let page = |(row, entry)| {
            let at = match entry {
                Entry::Brief => {
                    let done = self.review_brief_done(pane);
                    return Some(Page { row, pick: Pick::Brief, size: BRIEF_SIZE, done, seen: Vec::new() });
                }
                Entry::File { at, .. } => at,
                _ => return None,
            };
            let file = files.get(at)?;
            let seen = review.seen.get(&file.path).filter(|seen| seen.of == file.seen);
            Some(Page {
                row,
                pick: Pick::File(file.path.clone()),
                size: file.added.saturating_add(file.removed).max(1),
                done: done.contains(&file.path),
                seen: seen.map(Seen::whole).unwrap_or_default(),
            })
        };
        review.rows().into_iter().enumerate().filter_map(page).collect()
    }

    /// The review list that opened diff `id`, and its page there: not another diff of that file, beside
    /// the list too (a staged change's).
    pub(super) fn review_diff(&self, id: PaneId) -> Option<(PaneId, Pick)> {
        let view = self.viewers.get(&id)?;
        match self.review_shown(id)? {
            (list, Some(Pick::Brief)) => Some((list, Pick::Brief)),
            (list, Some(Pick::File(path))) if view.record.is_some() => Some((list, Pick::File(path))),
            _ => None,
        }
    }

    /// Diff `id` was read: what was seen of its file goes if its changes are others now.
    pub(super) fn review_reseen(&mut self, id: PaneId) {
        let Some((list, Pick::File(path))) = self.review_diff(id) else { return };
        let changes = self.viewers.get(&id).map(crate::viewer::Viewer::changes);
        if let Some(review) = self.reviews.get_mut(&list) {
            review.seen.retain(|of, seen| *of != path || Some(&seen.changes) == changes.as_ref());
        }
    }

    /// After every step: each open brief shows its pull request's words as they are now; its
    /// checkout has none open: it says so.
    pub(super) fn settle_briefs(&mut self) {
        let brief = |(id, view): (&PaneId, &crate::viewer::Viewer)| {
            let base = view.base.as_ref().filter(|base| base.is_brief())?;
            let record = self.review_brief(&base.root).map(|read| read.record.clone());
            Some((*id, record, self.review_pr(&base.root).is_some()))
        };
        for (id, record, open) in self.viewers.iter().filter_map(brief).collect::<Vec<_>>() {
            let Some(view) = self.viewers.get_mut(&id) else { continue };
            let Some(base) = view.base.as_mut() else { continue };
            if base.from != record || open == (view.read == Read::Missing) {
                base.from = record;
                view.read = if open { Read::Reading } else { Read::Missing };
            }
        }
    }

    /// The change of `root` was read again: each diff its lists opened whose file's record or base is
    /// another's now is read again too.
    fn review_followed(&mut self, root: &str, effects: &mut Vec<Effect>) {
        let Some(change) = self.changes.get(root) else { return };
        let Listing::Read { files, base, .. } = &change.listing else { return };
        let listed =
            |id: PaneId| matches!(self.pane(id).map(|pane| &pane.kind), Some(Kind::Review { root: of }) if of == root);
        let diffs = self.viewers.keys().filter_map(|id| {
            let (_, Pick::File(path)) = self.review_diff(*id).filter(|(list, _)| listed(*list))? else { return None };
            let file = files.iter().find(|file| file.path == path)?;
            Some((*id, file.seen.clone(), change.base_of(root, base, file)))
        });
        for (id, record, base) in diffs.collect::<Vec<_>>() {
            // Another pull request's, a comment being typed there: `settle_picked` turns it after.
            let picked = self.change_pick(root).is_some_and(|pick| pick.fresh);
            if picked && self.typed_comment(id).is_some() {
                continue;
            }
            let Some(view) = self.viewers.get_mut(&id) else { continue };
            if view.record.as_ref() == Some(&record) && view.base.as_ref() == Some(&base) {
                continue;
            }
            (view.record, view.base, view.again) = (Some(record), Some(base), true);
            effects.push(Effect::DiffAgain { pane: id });
        }
    }

    /// The page diff `id` shows of the review list that opened it, that list, and the next page not
    /// read yet, round from the end to the start.
    pub fn review_page(&self, id: PaneId) -> Option<(PaneId, Page, Option<Page>)> {
        let (list, pick) = self.review_diff(id)?;
        let pages = self.review_pages(list);
        let at = pages.iter().position(|page| page.pick == pick)?;
        let next = pages[at + 1..].iter().chain(&pages[..at]).find(|page| !page.done).cloned();
        Some((list, pages[at].clone(), next))
    }

    /// Space in a diff a review list opened: its file read, and on to the next not read yet. It
    /// never clears one: its box does.
    pub(super) fn review_read(&mut self, id: PaneId, effects: &mut Vec<Effect>) {
        let Some((list, page, next)) = self.review_page(id) else { return };
        // Another change of it is on its way, or the brief's words are not drawn: not read yet.
        let undrawn = |view: &crate::viewer::Viewer| {
            let brief = view.base.as_ref().is_some_and(|base| base.is_brief() && base.from.is_some());
            view.again || (brief && view.read == Read::Reading)
        };
        if self.viewers.get(&id).is_some_and(undrawn) {
            return;
        }
        if !page.done {
            self.review_turn_done(list, &page.pick);
        }
        if let (Some(next), Some(review)) = (next, self.reviews.get_mut(&list)) {
            review.selected = Some(next.pick.clone());
            self.review_choose(list, next.pick, effects);
        }
    }

    /// Diff `id`'s view was still for a moment: the changed rows on show in it were seen.
    pub(super) fn viewer_rested(&mut self, id: PaneId) {
        let Some((list, Pick::File(path))) = self.review_diff(id) else { return };
        let Some(view) = self.viewers.get(&id).filter(|view| !view.again) else { return };
        let changes = view.changes();
        let on = (view.top..view.top.saturating_add(view.page)).flat_map(|at| match view.insets.at(at) {
            Shown::Line(row) => row..row + 1,
            // Moved code folded: its one row says all of it.
            Shown::Fold { first, last } => first..last + 1,
            Shown::Wrap { .. } | Shown::Inset { .. } => 0..0,
        });
        let on: Vec<u32> = on.collect();
        let Some(review) = self.reviews.get_mut(&list) else { return };
        let Some(of) = review.files().iter().find(|file| file.path == path).map(|file| file.seen.clone()) else {
            return;
        };
        let seen = review.seen.entry(path).or_default();
        // Other changes (white space hidden, a commit since): from none seen.
        if seen.of != of || seen.changes != changes {
            *seen = Seen { of, changes, rows: Default::default() };
        }
        seen.rows.extend(on);
    }

    /// File `path` of review `pane`'s change, picked from elsewhere (its building in the city):
    /// selected and opened as ↵ would.
    pub(super) fn review_pick(&mut self, pane: PaneId, path: &str, effects: &mut Vec<Effect>) {
        let Some(review) = self.reviews.get_mut(&pane) else { return };
        let pick = Pick::File(path.to_string());
        // A generated file folded away: its rows shown, so the cursor is on one.
        if !review.rows().iter().any(|row| review.pick(row).as_ref() == Some(&pick)) {
            review.open = true;
        }
        review.selected = Some(pick.clone());
        self.review_choose(pane, pick, effects);
    }

    /// `]f` or `[f`, in the list or in the diff view it opened: the next or previous file's diff.
    pub(super) fn review_step(&mut self, pane: PaneId, forward: bool, effects: &mut Vec<Effect>) {
        let Some(review) = self.reviews.get_mut(&pane) else { return };
        let Some(pick) = review.step(forward, true) else { return };
        review.selected = Some(pick.clone());
        self.review_choose(pane, pick, effects);
    }

    /// A file: its diff from the list's base in the viewer beside (the same one for the
    /// next file), which takes the keyboard. The generated files' row: they show, or fold.
    fn review_choose(&mut self, pane: PaneId, pick: Pick, effects: &mut Vec<Effect>) {
        let Some(Kind::Review { root }) = self.pane(pane).map(|p| p.kind.clone()) else { return };
        let Some(review) = self.reviews.get_mut(&pane) else { return };
        review.touched = true;
        let path = match pick {
            Pick::Generated => {
                review.open = !review.open;
                return;
            }
            Pick::Brief => {
                let base = Base {
                    root: root.clone(),
                    base: BRIEF.into(),
                    from: self.review_brief(&root).map(|read| read.record.clone()),

                    ..Default::default()
                };
                return self.open_brief(pane, base, effects);
            }
            Pick::File(path) => path,
        };
        let Listing::Read { base, files, .. } = &review.change.listing else { return };
        let file = files.iter().find(|file| file.path == path);
        let (from, record) = (file.and_then(|file| file.from.clone()), file.map(|file| file.seen.clone()));
        let base = Base {
            root: root.clone(),
            base: base.clone(),
            from,
            head: review.change.head.clone(),
            layers: review.change.layers.clone(),
        };
        let full = format!("{}/{path}", root.trim_end_matches('/'));
        self.open_diff(full, Some(pane), Some(base), effects);
        if let Some(view) =
            self.focused.and_then(|id| self.viewers.get_mut(&id)).filter(|view| view.opener == Some(pane))
        {
            view.record = record;
        }
    }

    /// Each change asked, by its checkout, with its bases and its ask's number: the shell reads one
    /// again when the number moves.
    pub fn changes_asked(&self) -> Vec<(&str, &[String], u64)> {
        self.changes_asks().into_iter().map(|(root, change)| (root, change.asked.as_slice(), change.asking)).collect()
    }

    /// Each change asked, by its checkout: `changes_asked` with the commit each ends at.
    pub fn changes_asks(&self) -> Vec<(&str, &crate::review::Change)> {
        self.changes.iter().map(|(root, change)| (root.as_str(), &**change)).collect()
    }

    /// The checkouts whose change is wanted: each review list's, with the code city each city's on
    /// show (its changes layer), and the Changes section's. Only while Repos lists it.
    fn changes_wanted(&self) -> Vec<String> {
        let lists = self.panes.iter().filter_map(|pane| match &pane.kind {
            Kind::Review { root } => Some(root.clone()),
            _ => None,
        });
        // The Curtain's city shows no change.
        let places = self.empty_places().into_iter().filter(|at| *at != At::Curtain);
        let places = places.chain(self.behind_tab().map(At::Tab));
        let mut cities = places.filter_map(|at| self.empty_folder(at).map(String::from)).collect::<Vec<_>>();
        // And each a device follows the city of (`remote_city`).
        cities.extend(self.remote_city_dirs().into_iter().map(String::from));
        // The Changes section's checkout: its branch group and the rail's count.
        let section = self.changes_root();
        let mut wanted: Vec<String> = lists
            .chain(cities)
            .chain(section.map(String::from))
            // A pick in a diff whose list is closed: its change, for the diff to follow.
            .chain(self.picks.keys().filter(|root| self.change_diffed(root)).cloned())
            .filter(|root| crate::viewer::sound(root) && self.repo_listed(root))
            .collect();
        wanted.sort();
        wanted.dedup();
        wanted
    }

    /// After every step: each wanted checkout's change, asked when it is new and again when the
    /// bases to read it from change (its pull request read since): the shell reads what is asked
    /// (`Model::changes_asked`); one review for each review
    /// pane, holding its checkout's change, its cursor on a file of it.
    pub(super) fn settle_reviews(&mut self, effects: &mut Vec<Effect>) {
        self.settle_picks();
        let wanted = self.changes_wanted();
        self.changes.retain(|root, _| wanted.contains(root));
        for root in wanted {
            if self.pick_waits(&root) {
                continue;
            }
            let (asked, from_pr, head, layers) = self.change_from(&root);
            // Pushed to since: its diffs follow, as a pick's.
            if self.changes.get(&root).is_some_and(|change| change.head != head || change.layers != layers) {
                self.pick_fresh(&root);
            }
            let fresh = self.change_pick(&root).is_some_and(|pick| pick.fresh);
            // Changed only when asked again: a list holding it shares it, uncopied, meanwhile.
            let same = |change: &std::sync::Arc<crate::review::Change>| {
                (&change.asked, &change.head, &change.layers) == (&asked, &head, &layers)
            };
            if self.changes.get(&root).is_some_and(same) {
                continue;
            }
            // Numbered across checkouts: one dropped and wanted again is never taken as read.
            self.change_asks += 1;
            let change = std::sync::Arc::make_mut(self.changes.entry(root).or_default());
            // Another commit's files are not this one's.
            if change.listing == Listing::Unlisted || change.head != head || fresh {
                change.listing = Listing::Reading;
            }
            // Pushed to, its commits stay until they are read again; another's go.
            if change.head.is_some() != head.is_some() {
                change.commits = None;
            }
            (change.asked, change.pr, change.head, change.asking) = (asked, from_pr, head, self.change_asks);
            change.layers = layers;
            change.relight();
        }
        let panes: Vec<(PaneId, String)> = (self.panes.iter())
            .filter_map(|pane| match &pane.kind {
                Kind::Review { root } => Some((pane.id, root.clone())),
                _ => None,
            })
            .collect();
        self.reviews.retain(|id, _| panes.iter().any(|(pane, _)| pane == id));
        for (id, root) in panes {
            let (focused, brief) = (self.focused == Some(id), self.review_pr(&root).is_some());
            let review = self.reviews.entry(id).or_default();
            // None read (its checkout off Repos): one unlisted, kept as it is.
            let change = match self.changes.get(&root) {
                Some(change) => change.clone(),
                None if review.change.listing == Listing::Unlisted => review.change.clone(),
                None => Default::default(),
            };
            if !std::sync::Arc::ptr_eq(&review.change, &change) || review.brief != brief {
                // The brief came later: a list not touched yet starts at it.
                let starts = brief && !review.brief && !review.touched;
                (review.change, review.brief) = (change, brief);
                // The cursor stays on its file, else the first; it waits for another pull request's files.
                let waits = review.change.listing == Listing::Reading && review.selected.is_some();
                if starts || (!waits && review.selected_at(&review.rows()).is_none()) {
                    review.selected = None;
                    review.selected = review.step(true, false);
                }
            }
            if !focused {
                review.bracket = None;
            }
        }
        self.settle_picked(effects);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin, Repo};
    use crate::review::{Entry, Status, bases};
    use crate::viewer::Read;

    const ROOT: &str = "/code/app";

    fn file(path: &str, status: Status, added: u32) -> File {
        File {
            path: path.into(),
            from: None,
            status,
            added,
            removed: 1,
            commits: 0,
            seen: String::new(),
            binary: false,
        }
    }

    /// A review list of a listed checkout, its change read from `main`.
    fn opened() -> (Model, PaneId) {
        let mut m = Model::default();
        let repo = Repo { name: "app".into(), path: ROOT.into(), branch: Some("feature".into()), worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] });
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        m.update(Action::ReviewOpen { root: Some(ROOT.into()) });
        let id = m.focused.unwrap_or_default();
        let asked = bases(None);
        assert_eq!(m.changes_asked(), [(ROOT, asked.as_slice(), 1)]);
        let files = vec![
            file("src/store.rs", Status::Modified, 40),
            file("src/store_test.rs", Status::Added, 5),
            file("Cargo.lock", Status::Modified, 300),
            file("README.md", Status::Modified, 2),
        ];
        let read = Action::ReviewListed {
            root: ROOT.into(),
            asked,
            base: Some("main".into()),
            files: Some(files),
            cut: false,
            head: None,
        };
        m.update(read.sent_by(Origin::System));
        (m, id)
    }

    fn selected(m: &Model, id: PaneId) -> Option<Pick> {
        m.review(id).and_then(|review| review.selected.clone())
    }

    #[test]
    fn a_review_opens_on_a_listed_checkout_only_and_selects_its_first_file() {
        let (m, id) = opened();
        let review = m.review(id).cloned().unwrap_or_default();
        assert_eq!(review.rows().len(), 5, "README, src heading, store, its test, the folded lock");
        assert_eq!(selected(&m, id), Some(Pick::File("README.md".into())));
        let mut home = Model::default();
        let said = home.update(Action::ReviewOpen { root: None });
        assert_eq!((said, home.panes.len()), (vec![Effect::Notice { text: NO_CHECKOUT.into() }], 0));
    }

    /// ↓ skips the heading, ↵ opens the file's diff from the list's base beside,
    /// which takes the keyboard; `]f` there opens the next file's in the same viewer.
    #[test]
    fn enter_opens_a_files_diff_from_the_base_and_f_steps_files() {
        let (mut m, id) = opened();
        m.update(Action::ReviewKey { key: "down".into() });
        assert_eq!(selected(&m, id), Some(Pick::File("src/store.rs".into())));
        let effects = m.update(Action::ReviewKey { key: "enter".into() });
        let viewer = m.focused.unwrap_or_default();
        assert!(effects.contains(&Effect::ViewFile { pane: viewer }) && viewer != id, "{effects:?}");
        let view = m.viewer(viewer).cloned().unwrap_or_default();
        assert_eq!((view.diff, view.opener), (true, Some(id)));
        assert_eq!(view.base, Some(Base { root: ROOT.into(), base: "main".into(), from: None, ..Default::default() }));
        // `]f` in the diff view: the test beside its code, in the same viewer.
        m.update(Action::ViewerKey { key: "]".into() });
        m.update(Action::ViewerKey { key: "f".into() });
        assert_eq!(selected(&m, id), Some(Pick::File("src/store_test.rs".into())));
        assert_eq!(
            m.pane(viewer).map(|p| p.kind.clone()),
            Some(Kind::File { path: "/code/app/src/store_test.rs".into() })
        );
        // The last file: `]f` goes nowhere (the lock is folded); `[f` back.
        m.update(Action::ViewerKey { key: "]".into() });
        m.update(Action::ViewerKey { key: "f".into() });
        assert_eq!(selected(&m, id), Some(Pick::File("src/store_test.rs".into())));
        m.update(Action::ViewerKey { key: "[".into() });
        m.update(Action::ViewerKey { key: "f".into() });
        assert_eq!(selected(&m, id), Some(Pick::File("src/store.rs".into())));
        assert_eq!(m.review_files_done(id).len(), 0, "opened is not done");
        // The list's cursor moved off the file on show: `]f` in the viewer goes on from the file shown.
        m.update(Action::Focus { pane: id });
        m.update(Action::ReviewKey { key: "up".into() });
        m.update(Action::Focus { pane: viewer });
        m.update(Action::ViewerKey { key: "]".into() });
        m.update(Action::ViewerKey { key: "f".into() });
        assert_eq!(selected(&m, id), Some(Pick::File("src/store_test.rs".into())));
    }

    /// `]c` past a diff's last change names the list's next file, and again opens it at its first;
    /// `[c` the one before at its last. Another key between forgets it.
    #[test]
    fn past_the_last_change_the_same_keys_go_on_to_the_next_file() {
        let (mut m, id) = opened();
        for key in ["down", "enter"] {
            m.update(Action::ReviewKey { key: key.into() });
        }
        let viewer = m.focused.unwrap_or_default();
        let read = |m: &mut Model, name: &str| {
            let read = crate::viewer::Read::Diff {
                rows: 50,
                hunks: vec![5, 30],
                ends: vec![],
                added: 2,
                removed: 1,
                cut: false,
                gone: false,
                folds: vec![],
                moved: vec![],
            };
            let path = format!("{ROOT}/src/{name}");
            m.update(Action::ViewerRead { pane: viewer, path, read }.sent_by(Origin::System));
            m.update(Action::ViewerScrolled { pane: viewer, top: 0, most: 40, page: 10 }.sent_by(Origin::System));
        };
        let keys = |m: &mut Model, typed: &[&str]| {
            for key in typed {
                m.update(Action::ViewerKey { key: (*key).into() });
            }
        };
        let change = |m: &Model| m.viewer(viewer).and_then(|v| v.change);
        read(&mut m, "store.rs");
        keys(&mut m, &["]", "c", "]", "c"]);
        assert_eq!(m.viewer_past(), Some((true, "src/store_test.rs".into())));
        keys(&mut m, &["j", "]", "c"]);
        assert_eq!((m.viewer_past(), selected(&m, id)), (None, Some(Pick::File("src/store.rs".into()))));
        keys(&mut m, &["]", "c", "]", "c"]);
        assert_eq!(selected(&m, id), Some(Pick::File("src/store_test.rs".into())));
        read(&mut m, "store_test.rs");
        assert_eq!(change(&m), Some(5));
        keys(&mut m, &["[", "c", "[", "c"]);
        assert_eq!(selected(&m, id), Some(Pick::File("src/store.rs".into())));
        read(&mut m, "store.rs");
        assert_eq!(change(&m), Some(30), "its last");
        assert_eq!(m.viewer(viewer).and_then(|v| v.start_hunk), None, "not the city's pick: white space stays hidden");
        m.update(Action::ViewerScrolled { pane: viewer, top: 27, most: 40, page: 10 }.sent_by(Origin::System));
        // The list's cursor moved meanwhile: still the file after the one shown.
        keys(&mut m, &["]", "c"]);
        m.reviews.get_mut(&id).unwrap().selected = Some(Pick::File("README.md".into()));
        assert_eq!(m.viewer_past(), Some((true, "src/store_test.rs".into())));
        // Scrolled by hand: `]c` is armed no more.
        m.update(Action::ViewerScrolled { pane: viewer, top: 20, most: 40, page: 10 }.sent_by(Origin::System));
        assert_eq!(m.viewer_past(), None);
        // A file with no line changed is passed as one at its last change.
        let read = Action::ViewerRead {
            pane: viewer,
            path: format!("{ROOT}/src/store.rs"),
            read: crate::viewer::Read::NoChange,
        };
        m.update(read.sent_by(Origin::System));
        keys(&mut m, &["]", "c", "]", "c"]);
        assert_eq!(selected(&m, id), Some(Pick::File("src/store_test.rs".into())));
    }

    /// The generated files' row turns them, by ↵ or a click.
    #[test]
    fn the_generated_files_fold_and_open() {
        let (mut m, id) = opened();
        let rows = m.review(id).map(Review::rows).unwrap_or_default();
        let fold = rows.iter().position(|row| matches!(row, Entry::Generated { .. })).unwrap_or_default();
        m.update(Action::ReviewClick { pane: id, row: fold });
        assert_eq!(m.review(id).map(|r| (r.open, r.rows().len())), Some((true, 6)));
        assert_eq!(m.focused, Some(id), "the fold opens no viewer");
    }

    /// The checkout's branch has a pull request onto develop.
    fn with_pr(m: &mut Model) {
        let branch = crate::prs::Branch {
            path: ROOT.into(),
            name: "feature".into(),
            slug: Some("o/app".into()),
            tracked: false,
            upstream: None,
            oid: None,
            prs: None,
        };
        let pr = crate::prs::Pr {
            number: 7,
            head_ref_name: Some("feature".into()),
            head_ref_oid: Some("a".repeat(40)),
            url: Some("https://github.com/o/app/pull/7".into()),
            base_ref_name: Some("develop".into()),
            head_repository_owner: Some(crate::prs::Login { login: "o".into() }),
            head_repository: Some(crate::prs::Named { name: "app".into() }),
            ..Default::default()
        };
        m.update(Action::SetPrs { repo: ROOT.into(), branches: vec![branch], prs: vec![pr] }.sent_by(Origin::System));
    }

    /// An answer for other bases is dropped; the pull request read since asks again from its base,
    /// keeping the rows meanwhile; no base, or a git that failed, says so.
    #[test]
    fn a_stale_answer_is_dropped_and_a_pull_requests_base_reads_again() {
        let (mut m, id) = opened();
        let stale = Action::ReviewListed {
            root: ROOT.into(),
            asked: bases(Some("develop")),
            base: Some("develop".into()),
            files: Some(vec![]),
            cut: false,
            head: None,
        };
        m.update(stale.sent_by(Origin::System));
        assert_eq!(m.review(id).map(|r| r.files().len()), Some(4));
        with_pr(&mut m);
        let asked = bases(Some("develop"));
        assert_eq!(m.changes_asked(), [(ROOT, asked.as_slice(), 2)], "asked again from the pull request's base");
        assert_eq!(m.review(id).map(|r| r.files().len()), Some(4), "the rows stay while it reads");
        let none = Action::ReviewListed { root: ROOT.into(), asked, base: None, files: None, cut: false, head: None };
        m.update(none.sent_by(Origin::System));
        assert_eq!(m.review(id).map(|r| r.change.listing.clone()), Some(Listing::NoBase));
    }

    fn shown(m: &mut Model, viewer: PaneId, [top, page]: [u32; 2]) {
        m.update(Action::ViewerScrolled { pane: viewer, top, most: 90, page }.sent_by(Origin::System));
        m.update(Action::ViewerRested { pane: viewer }.sent_by(Origin::System));
    }

    /// Space in a diff the list opened: its file done and the next one not done opened, round from
    /// the end; on a file done it only goes on. The user's alone; its box clears it.
    #[test]
    fn space_in_a_diff_reads_its_file_and_turns_to_the_next_not_read() {
        let (mut m, id) = opened();
        let done = |m: &Model| m.review_files_done(id).into_iter().collect::<Vec<_>>();
        for key in ["down", "enter"] {
            m.update(Action::ReviewKey { key: key.into() });
        }
        let viewer = m.focused.unwrap_or_default();
        let at = |m: &Model| {
            m.review_page(viewer)
                .map(|(_, page, next)| (page.name().to_string(), next.map(|next| next.name().to_string())))
        };
        let (readme, store, test) = ("README.md", "src/store.rs", "src/store_test.rs");
        let to = |path: &str, next: Option<&str>| Some((path.to_string(), next.map(String::from)));
        let space = Action::ViewerKey { key: "space".into() };
        assert_eq!(at(&m), to(store, Some(test)));
        m.update(space.clone().sent_by(Origin::Socket));
        assert!(done(&m).is_empty(), "a client's");
        m.update(space.clone());
        assert_eq!((done(&m), at(&m), m.focused), (vec![store.into()], to(test, Some(readme)), Some(viewer)));
        // Back on the file done: on to the next, still done.
        for key in ["[", "f"] {
            m.update(Action::ViewerKey { key: key.into() });
        }
        m.update(space.clone());
        assert_eq!((done(&m), at(&m)), (vec![store.into()], to(test, Some(readme))));
        m.update(Action::ViewerKey { key: " ".into() });
        assert_eq!(at(&m), to(readme, None), "round to the first, the last not read; the lock is folded");
        m.update(space.clone());
        m.update(space);
        assert_eq!((done(&m), at(&m)), (vec![readme.into(), store.into(), test.into()], to(readme, None)));
        let row = m.review_page(viewer).map_or(9, |(_, page, _)| page.row);
        m.update(Action::ReviewDone { pane: id, row });
        assert_eq!(done(&m), [store, test], "its box clears it");
    }

    /// A change is seen once every row of it was on show in a view at rest, over several if it is
    /// longer than one; kept when another file is opened, gone when the file's changes are others.
    #[test]
    fn the_changes_on_show_at_rest_are_seen() {
        let (mut m, id) = opened();
        m.update(Action::ReviewKey { key: "enter".into() });
        let viewer = m.focused.unwrap_or_default();
        let read = |m: &mut Model, hunks: Vec<u32>, ends: Vec<u32>| {
            let folds = vec![[10, 27]];
            let read = Read::Diff {
                rows: 100,
                hunks,
                ends,
                added: 2,
                removed: 1,
                cut: false,
                gone: false,
                folds,
                moved: vec![],
            };
            let path = format!("{ROOT}/README.md");
            m.update(Action::ViewerRead { pane: viewer, path, read }.sent_by(Origin::System));
        };
        let seen = |m: &Model| m.review_page(viewer).map(|(_, page, _)| page.seen).unwrap_or_default();
        read(&mut m, vec![5, 30], vec![7, 45]);
        m.update(Action::ViewerScrolled { pane: viewer, top: 0, most: 90, page: 10 }.sent_by(Origin::System));
        assert!(seen(&m).is_empty(), "passed, not at rest");
        shown(&mut m, viewer, [0, 7]);
        assert_eq!(seen(&m), [false, false], "its last row is under the view");
        shown(&mut m, viewer, [0, 10]);
        assert_eq!(seen(&m), [true, false]);
        shown(&mut m, viewer, [29, 10]);
        shown(&mut m, viewer, [39, 10]);
        assert_eq!(seen(&m), [true, true], "longer than the view");
        // Another file and back: as they were.
        for key in ["]", "f", "[", "f"] {
            m.update(Action::ViewerKey { key: key.into() });
        }
        assert_eq!(seen(&m), [true, true]);
        // Its changes are others now; with its unchanged lines folded, what the view shows counts.
        read(&mut m, vec![5, 30], vec![7, 31]);
        m.update(Action::DiffFold { pane: viewer, at: None });
        shown(&mut m, viewer, [0, 16]);
        assert_eq!(seen(&m), [true, true]);
        // A click on a change's mark goes to it.
        m.update(Action::DiffChange { pane: viewer, n: 1 });
        assert_eq!(m.viewer(viewer).and_then(|view| view.change), Some(30));
        assert_eq!(m.review_pages(id).iter().filter(|page| !page.seen.is_empty()).count(), 1);
    }

    /// Moved code folds into one row: that row on show, all of it was seen.
    #[test]
    fn a_moved_block_is_seen_by_the_row_it_folds_into() {
        let (mut m, _) = opened();
        m.update(Action::ReviewKey { key: "enter".into() });
        let viewer = m.focused.unwrap_or_default();
        let half = crate::moves::Moved {
            rows: [20, 59],
            away: true,
            at: 20,
            lines: 40,
            edited: 0,
            line: 20,
            to: 5,
            file: Some(format!("{ROOT}/src/store.rs")),
            from: None,
            name: None,
        };
        let read = Read::Diff {
            rows: 100,
            hunks: vec![20],
            ends: vec![59],
            added: 0,
            removed: 40,
            cut: false,
            gone: false,
            folds: vec![],
            moved: vec![half],
        };
        let path = format!("{ROOT}/README.md");
        m.update(Action::ViewerRead { pane: viewer, path, read }.sent_by(Origin::System));
        let seen = |m: &Model| m.review_page(viewer).map(|(_, page, _)| page.seen).unwrap_or_default();
        shown(&mut m, viewer, [0, 10]);
        assert_eq!(seen(&m), [false]);
        shown(&mut m, viewer, [15, 10]);
        assert_eq!(seen(&m), [true]);
    }

    /// The list read again with another record of the file, or from another base: its diff is read
    /// again, and Space reads nothing till it is. The same file's other diff beside the list is not its page.
    #[test]
    fn a_diff_follows_its_list_and_space_reads_only_what_it_shows() {
        let (mut m, id) = opened();
        m.update(Action::ReviewKey { key: "enter".into() });
        let viewer = m.focused.unwrap_or_default();
        let read = |m: &mut Model, hunks: Vec<u32>| {
            let ends = hunks.clone();
            let read = Read::Diff {
                rows: 100,
                hunks,
                ends,
                added: 2,
                removed: 1,
                cut: false,
                gone: false,
                folds: vec![],
                moved: vec![],
            };
            let path = format!("{ROOT}/README.md");
            m.update(Action::ViewerRead { pane: viewer, path, read }.sent_by(Origin::System));
        };
        let seen = |m: &Model| m.review_page(viewer).map(|(_, page, _)| page.seen);
        read(&mut m, vec![5, 9]);
        shown(&mut m, viewer, [0, 10]);
        assert_eq!(seen(&m), Some(vec![true, true]));
        read(&mut m, vec![5]);
        assert_eq!(seen(&m), Some(vec![]), "white space hidden: none of the new ones seen yet");
        let listed = |m: &mut Model, base: &str, seen: &str| {
            let files = vec![File { seen: seen.into(), ..file("README.md", Status::Modified, 2) }];
            let asked = m.changes_asked()[0].1.to_vec();
            let (base, files) = (Some(base.to_string()), Some(files));
            m.update(
                Action::ReviewListed { root: ROOT.into(), asked, base, files, cut: false, head: None }
                    .sent_by(Origin::System),
            )
        };
        let again = Effect::DiffAgain { pane: viewer };
        assert!(!listed(&mut m, "main", "").contains(&again), "as it was");
        for (base, record) in [("main", "b"), ("master", "b")] {
            assert!(listed(&mut m, base, record).contains(&again), "{base} {record}");
            shown(&mut m, viewer, [0, 10]);
            m.update(Action::ViewerKey { key: "space".into() });
            assert_eq!((m.review_files_done(id).len(), seen(&m)), (0, Some(vec![])), "what it was, still drawn");
            read(&mut m, vec![5]);
            assert_eq!(m.viewer(viewer).and_then(|v| v.base.clone()).map(|b| b.base), Some(base.into()));
        }
        // Its unstaged change, opened beside the list: no page of it, and Space is a page down.
        let base = Base { root: ROOT.into(), base: crate::review::UNSTAGED.into(), from: None, ..Default::default() };
        m.open_diff(format!("{ROOT}/README.md"), Some(id), Some(base), &mut vec![]);
        assert!(m.focused == Some(viewer) && m.review_page(viewer).is_none() && !m.viewer_reads("space"));
        m.update(Action::ViewerKey { key: "space".into() });
        assert_eq!(m.review_files_done(id).len(), 0);
    }

    /// Space marks the file under the cursor done and clears it, a click on a box its row's: no
    /// diff opens. A heading and the folded files' row have none.
    #[test]
    fn space_or_a_box_marks_a_file_done_and_clears_it() {
        let (mut m, id) = opened();
        let done = |m: &Model| m.review_files_done(id).into_iter().collect::<Vec<_>>();
        let space = Action::ReviewKey { key: "space".into() };
        m.update(space.clone().sent_by(Origin::Socket));
        m.update(Action::ReviewDone { pane: id, row: 0 }.sent_by(Origin::Socket));
        assert!(done(&m).is_empty(), "a client's");
        assert_eq!((m.update(space.clone()), done(&m)), (vec![], vec!["README.md".to_string()]));
        m.update(space);
        assert!(done(&m).is_empty());
        for row in 0..5 {
            m.update(Action::ReviewDone { pane: id, row });
        }
        assert_eq!(done(&m), ["README.md", "src/store.rs", "src/store_test.rs"]);
        assert_eq!((selected(&m, id), m.focused), (Some(Pick::File("README.md".into())), Some(id)));
        m.update(Action::ReviewDone { pane: id, row: 2 });
        assert_eq!(done(&m), ["README.md", "src/store_test.rs"]);
    }

    /// Done outlives the checkout's change going a while (off Repos and back): read again, the files
    /// as they were marked are.
    #[test]
    fn done_outlives_a_read_again_and_follows_its_answer() {
        let (mut m, id) = opened();
        m.update(Action::ReviewKey { key: "space".into() });
        m.update(Action::ReviewKey { key: "down".into() });
        m.update(Action::ReviewKey { key: "space".into() });
        let ticks = |m: &Model| m.review_files_done(id).len();
        assert_eq!(ticks(&m), 2);
        let repo = Repo { name: "app".into(), path: ROOT.into(), branch: Some("feature".into()), worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![] });
        m.update(Action::SetRepos { repos: vec![repo] });
        let (asked, at) = m.changes_asked().first().map(|(_, b, n)| (b.to_vec(), *n)).unwrap_or_default();
        assert!(at > 1, "asked under a new number");
        let files = vec![file("README.md", Status::Modified, 2)];
        let read = Action::ReviewListed {
            root: ROOT.into(),
            asked,
            base: Some("main".into()),
            files: Some(files),
            cut: false,
            head: None,
        };
        m.update(read.sent_by(Origin::System));
        assert_eq!(ticks(&m), 1, "README's alone");
    }

    #[test]
    fn only_the_shell_reads_a_change_and_the_state_has_no_path() {
        let (mut m, id) = opened();
        let evil = Action::ReviewListed {
            root: ROOT.into(),
            asked: bases(None),
            base: Some("main".into()),
            files: Some(vec![]),
            cut: false,
            head: None,
        };
        m.update(evil.sent_by(Origin::Socket));
        assert_eq!(m.review(id).map(|r| r.files().len()), Some(4));
        let state = serde_json::to_string(&m).unwrap_or_default();
        assert!(!state.contains("store") && !state.contains("Cargo.lock"), "{state}");
    }

    /// The pull request of `opened`'s checkout, its description read as `brief`.
    fn briefed(m: &mut Model, brief: &str) {
        let of = m.review_pr(ROOT).unwrap();
        let read = Action::SetPrThreads { of, threads: Vec::new(), mine: false, brief: brief.into() };
        m.update(read.sent_by(Origin::System));
    }

    /// What the city says of a changed file: ticked while its change is the same, and its open comments, the
    /// pull request's not resolved and the user's own not sent.
    #[test]
    fn a_citys_changed_files_say_read_and_how_many_comments() {
        use super::super::pr_comments::tests::thread;
        let (mut m, id) = opened();
        with_pr(&mut m);
        let marks = |m: &Model| -> Vec<(String, (bool, usize))> {
            let mut all: Vec<_> = m.city_reviewed(ROOT, m.review(id).unwrap().files()).into_iter().collect();
            all.sort();
            all
        };
        assert_eq!(marks(&m), []);
        let row = |m: &Model, path: &str| m.review_pages(id).iter().find(|p| p.name() == path).unwrap().row;
        m.update(Action::ReviewDone { pane: id, row: row(&m, "README.md") });
        let of = m.review_pr(ROOT).unwrap();
        let on =
            |id, resolved| crate::pr_threads::Thread { path: "src/store.rs".into(), ..thread(id, resolved, &["?"]) };
        let threads = vec![on("A", false), on("B", true), thread("C", false, &["elsewhere"])];
        m.update(Action::SetPrThreads { of, threads, mine: true, brief: "# t".into() }.sent_by(Origin::System));
        let said = |read, comments| [("README.md".to_string(), (read, 0)), ("src/store.rs".into(), (false, comments))];
        assert_eq!(marks(&m), said(true, 1), "one resolved, one on a file not in the change");
        m.update(Action::ReviewClick { pane: id, row: row(&m, "src/store.rs") });
        let page = m.focused.unwrap();
        let path = m.file_path(page).unwrap();
        let read = Read::Diff {
            rows: 9,
            hunks: vec![0],
            ends: vec![],
            added: 3,
            removed: 1,
            cut: false,
            gone: false,
            folds: vec![],
            moved: vec![],
        };
        m.update(Action::ViewerRead { pane: page, path, read }.sent_by(Origin::System));
        m.update(Action::ViewerScrolled { pane: page, top: 0, most: 0, page: 9 }.sent_by(Origin::System));
        for key in ["V", "c"] {
            m.update(Action::ViewerKey { key: key.into() });
        }
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("why".into()) });
        m.update(Action::MarkSubmit);
        assert_eq!(marks(&m), said(true, 2), "the user's own too");
        assert!(m.city_reviewed("/other", m.review(id).unwrap().files()).is_empty());
        let own = m.diff_comments.iter_mut().find(|c| c.github.is_none()).unwrap();
        own.to = super::super::threads::Audience::Me;
        assert_eq!(marks(&m), said(true, 2), "one kept to themselves");
        let own = m.diff_comments.iter_mut().find(|c| c.github.is_none()).unwrap();
        own.base = Some("main at 0123456, not checked out".into());
        assert_eq!(marks(&m), said(true, 1), "on another pull request's diff of that file");
    }

    /// The first page is the pull request's description: opened, read, and unread again once its words change.
    #[test]
    fn a_reviews_first_page_is_its_pull_requests_brief() {
        let (mut m, id) = opened();
        assert!(m.prs_viewed().is_empty() && !m.review(id).unwrap().brief, "no pull request, no brief");
        assert!(m.reviews_repo(&m.repos[0]), "its pull requests are read with the list alone open");
        with_pr(&mut m);
        assert_eq!(m.prs_viewed().iter().map(|of| of.number).collect::<Vec<_>>(), [7], "read with the list alone open");
        assert_eq!(m.review(id).unwrap().rows()[0], Entry::Brief);
        assert_eq!(selected(&m, id), Some(Pick::Brief), "nothing opened: it starts there");
        for (keys, to) in [(&["down"][..], "src/store.rs"), (&["enter"], "README.md"), (&["down", "up"], "README.md")] {
            let (mut touched, list) = opened();
            for key in keys {
                touched.update(Action::ReviewKey { key: (*key).into() });
            }
            if let Some(pane) = touched.focused.filter(|pane| *pane != list) {
                touched.update(Action::Close { pane: Some(pane) });
            }
            with_pr(&mut touched);
            assert_eq!(selected(&touched, list), Some(Pick::File(to.into())), "the user's: {keys:?}");
        }
        m.update(Action::ReviewClick { pane: id, row: 0 });
        let page = m.focused.unwrap();
        let read = |m: &Model| m.review_page(page).map(|(_, page, next)| (page.pick, page.done, next.map(|n| n.pick)));
        assert_eq!(read(&m), Some((Pick::Brief, false, Some(Pick::File("README.md".into())))));
        assert!(!m.viewer_edit_shown(page) && m.viewer(page).unwrap().base.as_ref().unwrap().from.is_none());
        briefed(&mut m, "# Waits have a ceiling");
        assert!(m.viewer(page).unwrap().base.as_ref().unwrap().from.is_some(), "its pane is to draw it");
        m.update(Action::ViewerKey { key: " ".into() });
        assert!(m.focused == Some(page) && selected(&m, id) == Some(Pick::Brief), "not drawn yet: nothing is read");
        drawn(&mut m, page);
        m.update(Action::ViewerKey { key: " ".into() });
        assert_eq!((selected(&m, id), m.focused), (Some(Pick::File("README.md".into())), Some(page)));
        assert!(m.review_pages(id)[0].done && !m.review_pages(id)[1].done);
        m.update(Action::ViewerKey { key: "]".into() });
        m.update(Action::ReviewClick { pane: id, row: 0 });
        m.update(Action::ReviewDone { pane: id, row: 0 });
        assert!(!m.review_pages(id)[0].done, "its box clears it");
        m.update(Action::ReviewDone { pane: id, row: 0 });
        briefed(&mut m, "# Waits have a ceiling, now of 5 s");
        assert!(!m.review_pages(id)[0].done, "other words: to be read again");
    }

    /// The shell drew the brief in viewer `page`.
    fn drawn(m: &mut Model, page: PaneId) {
        let path = m.file_path(page).unwrap_or_default();
        m.update(Action::ViewerRead { pane: page, path, read: Read::Shown { lines: 3 } }.sent_by(Origin::System));
    }

    /// From the brief `]f` goes to the first file, `[f` back.
    #[test]
    fn file_steps_leave_the_brief_and_come_back() {
        let (mut m, id) = opened();
        with_pr(&mut m);
        briefed(&mut m, "# t");
        m.update(Action::ReviewClick { pane: id, row: 0 });
        let page = m.focused.unwrap();
        drawn(&mut m, page);
        for (keys, to) in [(["]", "f"], Pick::File("README.md".into())), (["[", "f"], Pick::Brief)] {
            for key in keys {
                assert!(m.viewer_takes(key), "{key}");
                m.update(Action::ViewerKey { key: key.into() });
            }
            assert_eq!(selected(&m, id), Some(to));
        }
    }

    /// A push reads the pull request again: until then its brief, and that it was read, stay. The
    /// pull request closed: its words go.
    #[test]
    fn a_brief_outlives_a_push_and_goes_with_its_pull_request() {
        let (mut m, id) = opened();
        with_pr(&mut m);
        briefed(&mut m, "# t");
        m.update(Action::ReviewClick { pane: id, row: 0 });
        let page = m.focused.unwrap();
        drawn(&mut m, page);
        m.update(Action::ReviewDone { pane: id, row: 0 });
        let shows = |m: &Model| m.viewer(page).map(|view| view.read.clone());
        let of = m.review_pr(ROOT);
        for pr in m.prs.iter_mut().flat_map(|(_, prs, _)| prs) {
            pr.head_ref_oid = Some("f".repeat(40));
        }
        m.update(Action::ReviewKey { key: "z".into() });
        assert!(m.review_pr(ROOT) != of && m.review_brief_done(id));
        assert_eq!(shows(&m), Some(Read::Shown { lines: 3 }));
        m.prs.clear();
        m.update(Action::ReviewKey { key: "z".into() });
        assert!(shows(&m) == Some(Read::Missing) && !m.review(id).unwrap().brief);
        assert!(m.pr_threads.is_empty(), "its words are kept no more");
    }

    /// A file at the top named as the brief is: a page of its own.
    #[test]
    fn a_file_named_as_the_brief_is_not_it() {
        let (mut m, id) = opened();
        with_pr(&mut m);
        briefed(&mut m, "# t");
        let asked = m.changes_asked()[0].1.to_vec();
        let files = Some(vec![file(crate::review::BRIEF_NAME, Status::Modified, 2)]);
        let base = asked.first().cloned();
        let read = Action::ReviewListed { root: ROOT.into(), asked, base, files, cut: false, head: None };
        m.update(read.sent_by(Origin::System));
        m.update(Action::ReviewClick { pane: id, row: 1 });
        m.update(Action::ViewerKey { key: " ".into() });
        let done: Vec<bool> = m.review_pages(id).iter().map(|page| page.done).collect();
        assert_eq!((done, selected(&m, id)), (vec![false, true], Some(Pick::Brief)));
    }

    /// Not read (gh failed): Space goes on, and it is not said read.
    #[test]
    fn space_goes_past_a_brief_that_was_not_read() {
        let (mut m, id) = opened();
        with_pr(&mut m);
        m.update(Action::ReviewClick { pane: id, row: 0 });
        m.update(Action::ViewerKey { key: " ".into() });
        assert_eq!(selected(&m, id), Some(Pick::File("README.md".into())));
        assert!(!m.review_pages(id)[0].done);
    }
}
