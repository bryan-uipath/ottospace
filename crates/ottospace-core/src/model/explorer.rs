//! The file explorer pane in the model (`crate::explorer`): which checkout it opens on, its keys
//! (vim's, arrows, ↵, `/` to a name), clicks, and what a row's menu does. The shell lists a
//! folder when asked (`Effect::ListDir`) and says git's marks; never a name in the state.

use super::{Action, Effect, Kind, Mode, Model, PaneId};
use crate::edit::{Edit, Field};
use crate::explorer::{
    Change, Entry, Explorer, Listing, MAX_ENTRIES, Mark, Naming, Row, listable, named, split, within,
};
use crate::inline_input::InlineInput;
use crate::layout::Axis;
use crate::vim::{self, Press};

/// Why a client's listing or marks are refused: only the shell reads the folders.
pub(crate) const SHELLS_ALONE: &str = "only Taloplex lists an explorer's folders";
/// Why a client's change of a file is refused.
pub(crate) const USERS_ALONE: &str = "only the user changes files in an explorer";
/// Said when a row names another folder.
pub(crate) const NOT_YOURS: &str = "An explorer opens a checkout Repos lists, or a folder of your notes";
/// Said when ⌘O finds no checkout to show.
pub(crate) const NO_CHECKOUT: &str = "No checkout on show: open one from Repos or ⌘P, then the explorer";

impl Model {
    /// The explorer of pane `pane`, if it is one.
    pub fn explorer(&self, pane: PaneId) -> Option<&Explorer> {
        self.explorers.get(&pane)
    }

    /// The focused explorer, while ottospace has the keyboard: its keys move it.
    pub fn keyboard_explorer(&self) -> Option<PaneId> {
        let id = self.focused.filter(|_| self.mode() == Mode::Normal && !self.keys)?;
        matches!(self.pane(id)?.kind, Kind::Explorer { .. }).then_some(id)
    }

    /// The row selected in explorer `pane`: its full path, and whether it is a folder. The pane's
    /// fact for what may follow it (the code city of the folder selected).
    pub fn explorer_selection(&self, pane: PaneId) -> Option<(String, bool)> {
        let Kind::Explorer { root } = &self.pane(pane)?.kind else { return None };
        let explorer = self.explorers.get(&pane)?;
        let rows = explorer.rows();
        let row = rows.get(explorer.selected_at(&rows)?)?;
        Some((format!("{}/{}", root.trim_end_matches('/'), row.path), row.dir))
    }

    /// ⌘O, the palette or a Repos row: an explorer of `root` (default: the checkout on show),
    /// beside the focused pane, or in it if it is empty. Only a checkout the Repos section lists.
    pub(crate) fn explorer_open(&mut self, root: Option<String>, axis: Axis, effects: &mut Vec<Effect>) {
        if let Some(root) = self.checkout_to_open(root, NO_CHECKOUT, effects) {
            self.open(Kind::Explorer { root }, axis, None, effects);
        }
    }

    /// A row's `explorer.open`: an explorer of `root`, a listed checkout or a folder of the notes, in a workspace
    /// called `workspace`, or the one it is open in already; with none, `axis` of the focused pane. As it opens, `file`
    /// shows beside it, as if chosen there. Only the user's.
    pub(super) fn explorer_of(
        &mut self,
        root: &str,
        workspace: Option<String>,
        file: Option<String>,
        axis: Axis,
        effects: &mut Vec<Effect>,
    ) {
        let root = root.trim_end_matches('/').to_string();
        if !self.explorable(&root) {
            return effects.push(Effect::Notice { text: NOT_YOURS.into() });
        }
        // The list gives way to what it opened.
        self.close_overlay_sidebar();
        if let Some(name) = workspace {
            let open = |pane: &&super::Pane| matches!(&pane.kind, Kind::Explorer { root: at } if *at == root);
            let open = self.panes.iter().filter(open).map(|pane| pane.id).find(|id| !self.in_closing(*id));
            if let Some(id) = open {
                return self.focus(id, effects);
            }
            self.named_workspace(name, None, effects);
        }
        let pane = self.open(Kind::Explorer { root }, axis, None, effects);
        if let Some(path) = file {
            let beside = Some(pane);
            let open =
                Action::OpenFile { path, axis: Axis::Right, beside, reuse: true, at: None, owner: None, tab: false };
            self.act(open, effects);
        }
    }

    /// An explorer may read `root`: a checkout Repos lists, or a folder of the notes.
    pub fn explorable(&self, root: &str) -> bool {
        crate::viewer::sound(root) && (self.repo_listed(root) || self.projects.holds(root))
    }

    /// `root`, else the checkout on show, if Repos lists it; else none, and the user is told `why`.
    pub(super) fn checkout_to_open(
        &self,
        root: Option<String>,
        why: &str,
        effects: &mut Vec<Effect>,
    ) -> Option<String> {
        // The tab on show.
        let tab = self.tabs[self.active].id;
        let root = root.or_else(|| self.empty_folder(super::city::At::Tab(tab)).map(String::from));
        let root = root.filter(|root| crate::viewer::sound(root) && self.repo_listed(root));
        if root.is_none() && self.by_user {
            effects.push(Effect::Notice { text: why.into() });
        }
        root
    }

    /// The shell listed folder `dir` of explorer `pane` (`None`: it could not). Only names that
    /// are one plain path part are kept, at most `MAX_ENTRIES`.
    pub(super) fn explorer_listed(&mut self, pane: PaneId, dir: String, entries: Option<Vec<Entry>>, cut: bool) {
        let Some(explorer) = self.explorers.get_mut(&pane) else { return };
        let again = explorer.again.get(&dir).copied();
        match again {
            Some(more @ 2..) => drop(explorer.again.insert(dir.clone(), more - 1)),
            _ => drop(explorer.again.remove(&dir)),
        }
        let again = again.is_some();
        if !again && !matches!(explorer.listings.get(&dir), Some(Listing::Reading)) {
            return;
        }
        // Gone since: its row goes with its own folder's.
        if again && entries.is_none() && !dir.is_empty() {
            explorer.forget(&dir);
            return;
        }
        let listing = match entries {
            Some(mut entries) => {
                entries.retain(|entry| listable(&entry.name));
                let cut = cut || entries.len() > MAX_ENTRIES;
                entries.truncate(MAX_ENTRIES);
                Listing::Read { entries, cut }
            }
            None => Listing::Unread,
        };
        explorer.listings.insert(dir, listing);
        let rows = explorer.rows();
        if let Some(made) = explorer.wanted.take_if(|made| rows.iter().any(|row| row.path == *made)) {
            explorer.selected = Some(made);
        }
        // One that went: the row that took its place is not known, so the first.
        if explorer.selected_at(&rows).is_none() {
            explorer.selected = rows.first().map(|row| row.path.clone());
        }
    }

    /// Git's marks and changed lines for explorer `pane`'s files, as the shell read them.
    pub(super) fn explorer_marks(&mut self, pane: PaneId, marks: Vec<(String, Mark)>, lines: Vec<(String, u32, u32)>) {
        if let Some(explorer) = self.explorers.get_mut(&pane) {
            explorer.marks = marks.into_iter().filter(|(path, _)| path.split('/').all(listable)).collect();
            let lines = lines.into_iter().filter(|(path, ..)| path.split('/').all(listable));
            explorer.lines = lines.map(|(path, added, removed)| (path, (added, removed))).collect();
        }
    }

    /// A key in the focused explorer, vim's: `j` `k` ↑ ↓ move (a count repeats, `gg` `G` the
    /// ends or the row counted), `l` → opens a folder (or goes into it), `h` ← closes it (or goes
    /// to its parent), `o` ↵ opens the file or turns the folder, `/` finds a name (`n` `N` again).
    pub(super) fn explorer_key(&mut self, key: &str, effects: &mut Vec<Effect>) {
        let Some(id) = self.keyboard_explorer() else { return };
        let Some(explorer) = self.explorers.get_mut(&id) else { return };
        let rows = explorer.rows();
        let at = explorer.selected_at(&rows);
        let row = at.and_then(|at| rows.get(at)).cloned();
        let go = |to: usize| rows.get(to).map(|row| row.path.clone());
        // After `/`: each letter goes to the next name holding what is typed; ↵ keeps it, Esc goes back.
        if let Some((typed, from)) = explorer.find.as_mut() {
            if key == "backspace" || printable(key) {
                if key == "backspace" {
                    typed.pop();
                } else {
                    typed.push_str(key);
                }
                // From where the find began; nothing found (or nothing typed): back there.
                let start = from.as_deref().and_then(|from| rows.iter().position(|row| row.path == from));
                let found = next(&rows, start, &typed.to_lowercase(), true).filter(|_| !typed.is_empty());
                if let Some(to) = found.and_then(go).or_else(|| start.and(from.clone())) {
                    explorer.selected = Some(to);
                }
                return;
            }
            match key {
                // `/` ↵ with nothing typed keeps the last find for `n`.
                "enter" if !typed.is_empty() => explorer.found = typed.to_lowercase(),
                // Back, unless that row is hidden since.
                "escape" if from.as_ref().is_some_and(|from| rows.iter().any(|row| &row.path == from)) => {
                    explorer.selected = from.take()
                }
                // Any other key ends the find and is taken as itself.
                _ => {}
            }
            explorer.find = None;
            if matches!(key, "enter" | "escape") {
                return;
            }
        }
        let to = match explorer.keys.press(key) {
            Press::Pending | Press::Cleared => return,
            Press::Move { motion, count } => {
                use vim::Motion::{Bottom, Down, Top, Up};
                // Pages need the rows on show: not the explorer's.
                if !matches!(motion, Down | Up | Top | Bottom) {
                    return;
                }
                let most = rows.len().saturating_sub(1) as u32;
                go(vim::moved(motion, count, at.unwrap_or(0) as u32, most, 0) as usize)
            }
            Press::Unbound => match key {
                "l" | "right" => match &row {
                    Some(row) if row.dir && !row.open => return self.explorer_turn(id, &row.path, effects),
                    Some(row) if row.dir => {
                        go(at.map_or(0, |at| at + 1)).filter(|next| next.starts_with(&format!("{}/", row.path)))
                    }
                    _ => None,
                },
                "h" | "left" => match &row {
                    Some(row) if row.dir && row.open => return self.explorer_turn(id, &row.path, effects),
                    Some(row) => row.path.rsplit_once('/').map(|(parent, _)| parent.to_string()),
                    None => None,
                },
                "o" | "enter" => {
                    if let Some(row) = row {
                        self.explorer_choose(id, &row, Axis::Right, effects);
                    }
                    return;
                }
                "/" => return explorer.find = Some((String::new(), explorer.selected.clone())),
                "n" | "N" if !explorer.found.is_empty() => next(&rows, at, &explorer.found, key == "n").and_then(go),
                // A new file or folder where the selected row is, or another name for it.
                "a" | "A" => {
                    let dir = row.map_or(String::new(), |row| match row.dir {
                        true => row.path,
                        false => split(&row.path).0.to_string(),
                    });
                    return self.explorer_name(id, Naming { dir, was: None, folder: key == "A" }, effects);
                }
                "r" => {
                    return row.into_iter().for_each(|row| self.explorer_rename(id, &row, effects));
                }
                // D on a changed file: its diff beside (`review`).
                "D" if row.as_ref().is_some_and(crate::explorer::diffable) => {
                    let (Some(row), Some(Kind::Explorer { root })) = (row, self.pane(id).map(|p| p.kind.clone()))
                    else {
                        return;
                    };
                    let path = format!("{}/{}", root.trim_end_matches('/'), row.path);
                    return self.act(Action::OpenDiff { path, beside: Some(id) }, effects);
                }
                _ => None,
            },
        };
        if let Some(to) = to
            && let Some(explorer) = self.explorers.get_mut(&id)
        {
            explorer.selected = Some(to);
        }
    }

    /// Whether `key` is the focused explorer's: else it is a shortcut's. Every letter is (one
    /// unbound does nothing); Esc only while a count or a find waits.
    pub fn explorer_takes(&self, key: &str) -> bool {
        let Some(explorer) = self.keyboard_explorer().and_then(|id| self.explorers.get(&id)) else { return false };
        let waits = explorer.find.is_some() || explorer.keys.pending().is_some();
        matches!(key, "up" | "down" | "left" | "right" | "enter" | "home" | "end")
            || (printable(key) && (key != " " || explorer.find.is_some()))
            || (waits && key == "escape")
            || (explorer.find.is_some() && key == "backspace")
    }

    /// What waits in the focused explorer, for the status bar: a count (`10`, `g`) or a find (`/src`).
    pub fn explorer_pending(&self) -> Option<String> {
        let explorer = self.explorers.get(&self.keyboard_explorer()?)?;
        match &explorer.find {
            Some((typed, _)) => Some(format!("/{typed}")),
            None => explorer.keys.pending(),
        }
    }

    /// A click on row `at` of explorer `pane`: selected; a folder turns, a file opens in the
    /// viewer beside (the same one for the next file).
    pub(super) fn explorer_click(&mut self, pane: PaneId, at: usize, effects: &mut Vec<Effect>) {
        // A click lands only on a drawn pane (any window's): one on a hidden tab would bring it up.
        if !self.shown_panes().contains(&pane) {
            return;
        }
        let Some(explorer) = self.explorers.get_mut(&pane) else { return };
        let Some(row) = explorer.rows().get(at).cloned() else { return };
        explorer.selected = Some(row.path.clone());
        (explorer.find, explorer.keys) = (None, vim::Keys::default());
        self.focus(pane, effects);
        self.explorer_choose(pane, &row, Axis::Right, effects);
    }

    /// Ignored files shown, or not.
    pub(super) fn explorer_ignored(&mut self, pane: PaneId) {
        if let Some(explorer) = self.explorers.get_mut(&pane) {
            explorer.show_ignored = !explorer.show_ignored;
            let rows = explorer.rows();
            if explorer.selected_at(&rows).is_none() {
                explorer.selected = rows.first().map(|row| row.path.clone());
            }
        }
    }

    /// A folder opened (listed when it is first) or closed.
    fn explorer_turn(&mut self, pane: PaneId, path: &str, effects: &mut Vec<Effect>) {
        let Some(Kind::Explorer { root }) = self.pane(pane).map(|p| p.kind.clone()) else { return };
        // Read only while Repos lists it (a restored one may name a checkout since taken off), or the notes hold it.
        if !self.explorable(&root) {
            return;
        }
        let Some(explorer) = self.explorers.get_mut(&pane) else { return };
        if !explorer.open.remove(path) {
            explorer.open.insert(path.to_string());
            if !explorer.listings.contains_key(path) {
                explorer.listings.insert(path.to_string(), Listing::Reading);
                effects.push(Effect::ListDir { pane, root, dir: path.to_string() });
            }
        }
    }

    /// ↵ or a click on a row: a folder turns; a file opens in a viewer `axis` of the explorer,
    /// the one it opened before reused. A link is never read through.
    fn explorer_choose(&mut self, pane: PaneId, row: &Row, axis: Axis, effects: &mut Vec<Effect>) {
        let Some(Kind::Explorer { root }) = self.pane(pane).map(|p| p.kind.clone()) else { return };
        if row.link {
            return;
        }
        if row.dir {
            return self.explorer_turn(pane, &row.path, effects);
        }
        let path = format!("{}/{}", root.trim_end_matches('/'), row.path);
        let reuse = axis == Axis::Right;
        self.act(
            Action::OpenFile { path, axis, beside: Some(pane), reuse, at: None, owner: None, tab: false },
            effects,
        );
    }

    /// An item of a row's menu (`row_menu`): open, open below, reveal in Finder, copy its path,
    /// or a terminal in a folder.
    pub(crate) fn explorer_act(
        &mut self,
        pane: PaneId,
        path: &str,
        item: crate::row_menu::Item,
        effects: &mut Vec<Effect>,
    ) {
        use crate::row_menu::Item;
        let Some(Kind::Explorer { root }) = self.pane(pane).map(|p| p.kind.clone()) else { return };
        let here = Row { path: String::new(), dir: true, ..Row::default() };
        let row = match path.is_empty() {
            true => Some(here),
            false => self.explorers.get(&pane).and_then(|e| e.rows().into_iter().find(|row| row.path == path)),
        };
        let Some(row) = row else { return };
        let full = within(root.trim_end_matches('/'), &row.path).trim_end_matches('/').to_string();
        match item {
            Item::Open => self.explorer_choose(pane, &row, Axis::Right, effects),
            Item::OpenDiff if crate::explorer::diffable(&row) => {
                self.act(Action::OpenDiff { path: full, beside: Some(pane) }, effects)
            }
            Item::OpenBelow => self.explorer_choose(pane, &row, Axis::Down, effects),
            Item::Reveal if !row.link => effects.push(Effect::Reveal { path: full }),
            Item::CopyPath => effects.push(Effect::CopyText { text: full }),
            Item::NewFile | Item::NewFolder if row.dir => {
                let naming = Naming { dir: row.path, was: None, folder: item == Item::NewFolder };
                self.explorer_name(pane, naming, effects)
            }
            Item::Rename => self.explorer_rename(pane, &row, effects),
            Item::Trash => self.explorer_change(pane, Change::Trash { path: row.path }, effects),
            Item::TerminalHere if row.dir => {
                self.show_tab_of(pane, effects);
                self.open_terminal_at(Axis::Right, Some(full), effects);
            }
            _ => {}
        }
    }

    /// A name is typed in explorer `pane` for `of`: in its row, or in one of its own at the top of its folder, which opens.
    fn explorer_name(&mut self, pane: PaneId, of: Naming, effects: &mut Vec<Effect>) {
        if !self.by_user {
            return;
        }
        // A new task's line goes aside and a conversation gives the keyboard up, as for a row's name (`row_menu_choose`).
        if self.beside_box(&Action::Focus { pane }) == Some(true) {
            self.put_compose_aside();
        }
        self.name_over_talk(effects);
        if !self.inline_may_start() {
            return;
        }
        let closed = |explorer: &Explorer| !of.dir.is_empty() && !explorer.open.contains(&of.dir);
        if of.was.is_none() && self.explorers.get(&pane).is_some_and(closed) {
            self.explorer_turn(pane, &of.dir, effects);
        }
        let mut text = Field::new(of.was.as_deref().unwrap_or_default(), 255);
        text.apply(Edit::SelectAll);
        self.inline_input = Some(InlineInput::File { pane, of, text });
    }

    fn explorer_rename(&mut self, pane: PaneId, row: &Row, effects: &mut Vec<Effect>) {
        // A link's name leads elsewhere: Finder's to change.
        if !row.link && !row.path.is_empty() {
            let (dir, name) = split(&row.path);
            let naming = Naming { dir: dir.into(), was: Some(name.into()), folder: row.dir };
            self.explorer_name(pane, naming, effects);
        }
    }

    /// ↵ on a typed name: the file is made or renamed. An empty one, or the same, ends the typing; one that cannot be stays.
    pub(crate) fn explorer_named(&mut self, effects: &mut Vec<Effect>) {
        let Some(InlineInput::File { pane, of, text }) = &self.inline_input else { return };
        let (pane, of, typed) = (*pane, of.clone(), text.text().trim().to_string());
        if typed.is_empty() || of.was.as_ref() == Some(&typed) {
            self.inline_input = None;
            return;
        }
        let mut name = match named(&typed) {
            Ok(name) => name,
            Err(why) => return effects.push(Effect::Notice { text: why.into() }),
        };
        // In the notes, a name alone is a note's.
        let root = self.pane(pane).and_then(|pane| match &pane.kind {
            Kind::Explorer { root } => Some(root.clone()),
            _ => None,
        });
        if of.was.is_none() && !of.folder && !name.contains('.') && root.is_some_and(|root| self.projects.holds(&root))
        {
            name.push_str(".md");
        }
        // Taken: the name stays, to change. The shell looks again as it makes it.
        let taken = self.explorers.get(&pane).and_then(|explorer| explorer.listings.get(&of.dir));
        if matches!(taken, Some(Listing::Read { entries, .. }) if entries.iter().any(|entry| entry.name == name)) {
            return effects.push(Effect::Notice { text: crate::explorer::TAKEN.into() });
        }
        self.inline_input = None;
        let change = match &of.was {
            Some(was) => Change::Rename { path: within(&of.dir, was), name },
            None => Change::Make { dir: of.dir, name, folder: of.folder },
        };
        self.explorer_change(pane, change, effects);
    }

    /// What is dropped from Finder on the folder `dir`.
    pub(super) fn explorer_drop(&mut self, pane: PaneId, dir: String, from: Vec<String>, effects: &mut Vec<Effect>) {
        let from: Vec<String> = from.into_iter().filter(|path| crate::viewer::sound(path)).collect();
        // As a click: only on a drawn pane.
        if !from.is_empty() && self.shown_panes().contains(&pane) {
            self.focus(pane, effects);
            self.explorer_change(pane, Change::Bring { dir, from }, effects);
        }
    }

    /// Asks the shell for `change`, the user's: not of a file whose text is not saved.
    fn explorer_change(&mut self, pane: PaneId, change: Change, effects: &mut Vec<Effect>) {
        let Some(Kind::Explorer { root }) = self.pane(pane).map(|p| p.kind.clone()) else { return };
        let (Change::Make { dir: at, .. }
        | Change::Bring { dir: at, .. }
        | Change::Rename { path: at, .. }
        | Change::Trash { path: at }) = &change;
        if !self.by_user || !self.explorable(&root) || !(at.is_empty() || at.split('/').all(listable)) {
            return;
        }
        if matches!(change, Change::Rename { .. } | Change::Trash { .. })
            && let Some(why) = self.note_unsaved(&within(root.trim_end_matches('/'), at))
        {
            return effects.push(Effect::Notice { text: why.into() });
        }
        effects.push(Effect::ExplorerChange { pane, root, change });
    }

    /// What came of a change: said if it failed, its folder read again, what was made selected, what went closed.
    pub(super) fn explorer_changed(
        &mut self,
        pane: PaneId,
        dir: &str,
        (made, gone): (Option<String>, Option<String>),
        open: bool,
        why: Option<String>,
        effects: &mut Vec<Effect>,
    ) {
        if let Some(text) = why.filter(|why| !why.is_empty()) {
            effects.push(Effect::Notice { text });
        }
        let Some(Kind::Explorer { root }) = self.pane(pane).map(|p| p.kind.clone()) else { return };
        if let Some(explorer) = self.explorers.get_mut(&pane) {
            explorer.wanted = made.clone();
        }
        // Not if its tab was left meanwhile: a file brings its tab to the front.
        if let Some(path) = made.filter(|_| open && self.shown_panes().contains(&pane)) {
            let path = within(root.trim_end_matches('/'), &path);
            let beside = Some(pane);
            let open =
                Action::OpenFile { path, axis: Axis::Right, beside, reuse: true, at: None, owner: None, tab: false };
            self.act(open, effects);
        }
        // Another explorer may show the folder too.
        let full = |path: &str| within(root.trim_end_matches('/'), path).trim_end_matches('/').to_string();
        let (dir, gone) = (full(dir), gone.map(|gone| full(&gone)));
        let all: Vec<PaneId> = self.explorers.keys().copied().collect();
        for id in all {
            let top = self.pane(id).and_then(|pane| match &pane.kind {
                Kind::Explorer { root } => Some(format!("{}/", root.trim_end_matches('/'))),
                _ => None,
            });
            // One of its name made later does not open with what this one held.
            let went = gone.as_deref().zip(top.as_deref()).and_then(|(gone, top)| gone.strip_prefix(top));
            if let (Some(went), Some(explorer)) = (went, self.explorers.get_mut(&id)) {
                explorer.forget(went);
            }
            self.explorer_again(id, true, |at| at == dir, effects);
        }
    }

    /// The explorers on show, read again.
    pub(super) fn explorers_look(&mut self, effects: &mut Vec<Effect>) {
        for pane in self.shown_panes() {
            self.explorer_again(pane, false, |_| true, effects);
        }
    }

    /// Reads explorer `pane`'s folders again, those `of` names by their full path; what they hold stays up meanwhile.
    fn explorer_again(&mut self, pane: PaneId, changed: bool, of: impl Fn(&str) -> bool, effects: &mut Vec<Effect>) {
        let Some(Kind::Explorer { root }) = self.pane(pane).map(|p| p.kind.clone()) else { return };
        let (may, git) = (self.explorable(&root), self.repo_listed(&root));
        let Some(explorer) = self.explorers.get_mut(&pane).filter(|_| may) else { return };
        // One closed is read as it opens.
        let closed: Vec<String> =
            explorer.listings.keys().filter(|dir| !dir.is_empty() && !explorer.open.contains(*dir)).cloned().collect();
        closed.iter().for_each(|dir| drop(explorer.listings.remove(dir)));
        let read = |listing: &Listing| matches!(listing, Listing::Read { .. } | Listing::Unread);
        let top = root.trim_end_matches('/');
        let dirs = explorer
            .listings
            .iter()
            .filter(|(dir, listing)| read(listing) && of(within(top, dir).trim_end_matches('/')));
        let dirs: Vec<String> = dirs.map(|(dir, _)| dir.clone()).collect();
        let marks = Effect::ExplorerMarks { pane, root: root.clone() };
        // Ignored files hidden: what git ignores now is read first, or a new one would show.
        let first = git && !explorer.show_ignored && !dirs.is_empty();
        effects.extend(first.then(|| marks.clone()));
        let mut any = false;
        for dir in dirs {
            let asked = explorer.again.entry(dir.clone()).or_default();
            // One on its way may be from before a change: one more, which is after it.
            if changed || *asked < 2 {
                *asked += 1;
                any = true;
                effects.push(Effect::ListDir { pane, root: root.clone(), dir });
            }
        }
        effects.extend((any && git && !first).then_some(marks));
    }

    /// The name typed in explorer `pane` still has its place there: its row, or its folder, open.
    pub(crate) fn naming_stands(&self, pane: PaneId, of: &Naming) -> bool {
        let Some(explorer) = self.explorers.get(&pane).filter(|_| self.shown_panes().contains(&pane)) else {
            return false;
        };
        match &of.was {
            Some(was) => explorer.rows().iter().any(|row| row.path == within(&of.dir, was)),
            None => of.dir.is_empty() || explorer.open.contains(&of.dir),
        }
    }

    /// What a name is typed for in explorer `pane`.
    pub fn explorer_naming(&self, pane: PaneId) -> Option<&Naming> {
        match &self.inline_input {
            Some(InlineInput::File { pane: at, of, .. }) if *at == pane => Some(of),
            _ => None,
        }
    }

    /// After every step: one explorer for each explorer pane, its root listed when it is new.
    pub(super) fn settle_explorers(&mut self, effects: &mut Vec<Effect>) {
        let panes: Vec<(PaneId, String)> = self
            .panes
            .iter()
            .filter_map(|pane| match &pane.kind {
                Kind::Explorer { root } => Some((pane.id, root.clone())),
                _ => None,
            })
            .collect();
        self.explorers.retain(|id, _| panes.iter().any(|(pane, _)| pane == id));
        // A count or find waits only while its explorer has the keyboard: else the next key there would go on with it.
        let keyboard = self.keyboard_explorer();
        for (_, explorer) in self.explorers.iter_mut().filter(|(id, _)| Some(**id) != keyboard) {
            (explorer.find, explorer.keys) = (None, vim::Keys::default());
        }
        for (id, _) in &panes {
            let looks = self.focused == Some(*id);
            let looked = std::mem::replace(
                &mut self
                    .explorers
                    .entry(*id)
                    .or_insert_with(|| Explorer { looked: looks, ..Explorer::default() })
                    .looked,
                looks,
            );
            if looks && !looked {
                self.explorer_again(*id, false, |_| true, effects);
            }
        }
        for (id, root) in panes {
            // Listed only while Repos lists its checkout: restored before Repos is read, or of one
            // taken off since, it waits, and is read once Repos lists it (again).
            let listed = self.explorable(&root);
            let explorer = self.explorers.entry(id).or_default();
            let waits = explorer.listings.get("").is_none_or(|l| *l == Listing::Unlisted);
            match (waits, listed) {
                (true, true) => {
                    explorer.listings.insert(String::new(), Listing::Reading);
                    effects.push(Effect::ListDir { pane: id, root: root.clone(), dir: String::new() });
                    // Git is run in a listed checkout alone.
                    if self.repo_listed(&root) {
                        effects.push(Effect::ExplorerMarks { pane: id, root });
                    }
                }
                (true, false) => drop(explorer.listings.insert(String::new(), Listing::Unlisted)),
                (false, _) => {}
            }
        }
        if let Some(InlineInput::File { pane, of, .. }) = &self.inline_input
            && !self.naming_stands(*pane, of)
        {
            self.inline_input = None;
        }
    }
}

/// One character typed, not a control.
fn printable(key: &str) -> bool {
    key.chars().count() == 1 && !key.chars().any(char::is_control)
}

/// The next row after `at` (`forward`, else before it) whose name holds `typed`, wrapping.
fn next(rows: &[Row], at: Option<usize>, typed: &str, forward: bool) -> Option<usize> {
    let len = rows.len();
    let at = at.unwrap_or(if forward { len.saturating_sub(1) } else { 0 });
    (1..=len)
        .map(|n| if forward { (at + n) % len } else { (at + len * 2 - n) % len })
        .find(|i| rows.get(*i).is_some_and(|row| row.name().to_lowercase().contains(typed)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Origin, Repo};
    use crate::row_menu::Item;

    const ROOT: &str = "/code/app";

    fn entry(name: &str, dir: bool) -> Entry {
        Entry { name: name.into(), dir, link: false, ignored: false }
    }

    /// An explorer of a listed checkout, its root listed: `src/` and two files.
    fn opened() -> (Model, PaneId) {
        let mut m = Model::default();
        let repo = Repo { name: "app".into(), path: ROOT.into(), branch: Some("main".into()), worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] });
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let effects = m.update(Action::ExplorerOpen { root: Some(ROOT.into()), axis: Axis::Right });
        let id = m.focused.unwrap_or_default();
        assert!(effects.contains(&Effect::ListDir { pane: id, root: ROOT.into(), dir: String::new() }));
        let entries = vec![entry("src", true), entry("README.md", false), entry("build.rs", false), entry("..", true)];
        let listed = Action::ExplorerListed { pane: id, dir: String::new(), entries: Some(entries), cut: false };
        m.update(listed.sent_by(Origin::System));
        (m, id)
    }

    fn names(m: &Model, id: PaneId) -> Vec<String> {
        m.explorer(id).map(|e| e.rows().into_iter().map(|row| row.path).collect()).unwrap_or_default()
    }

    fn key(m: &mut Model, key: &str) -> Vec<Effect> {
        m.update(Action::ExplorerKey { key: key.into() })
    }

    #[test]
    fn an_explorer_opens_on_a_listed_checkout_only_and_lists_its_root() {
        let (m, id) = opened();
        assert_eq!(names(&m, id), ["src", "build.rs", "README.md"], "`..` is never listed");
        assert_eq!(m.explorer_selection(id), Some(("/code/app/src".into(), true)));
        // Elsewhere: a notice, no pane.
        let mut home = Model::default();
        let said = home.update(Action::ExplorerOpen { root: None, axis: Axis::Right });
        assert_eq!((said, home.panes.len()), (vec![Effect::Notice { text: NO_CHECKOUT.into() }], 0));
        let mut other = Model::default();
        other.update(Action::ExplorerOpen { root: Some("/etc".into()), axis: Axis::Right });
        assert!(other.panes.is_empty(), "a folder Repos does not list");
    }
    /// D on a changed file: its diff in the viewer beside, which takes the keyboard;
    /// on an unchanged one it does nothing. The row's menu offers it.
    #[test]
    fn d_on_a_changed_file_opens_its_diff_and_elsewhere_does_nothing() {
        let (mut m, id) = opened();
        let marks = vec![("build.rs".to_string(), Mark::Modified)];
        m.update(Action::ExplorerMarks { pane: id, marks, lines: vec![] }.sent_by(Origin::System));
        key(&mut m, "down");
        assert_eq!(m.explorer_selection(id), Some(("/code/app/build.rs".into(), false)));
        let effects = key(&mut m, "D");
        let viewer = m.focused.unwrap_or_default();
        assert!(effects.contains(&Effect::ViewFile { pane: viewer }) && viewer != id, "{effects:?}");
        let view = m.viewer(viewer).cloned().unwrap_or_default();
        assert_eq!((view.diff, view.opener), (true, Some(id)));
        // Unchanged: D does nothing, and no viewer opens.
        m.update(Action::Focus { pane: id });
        key(&mut m, "down");
        let panes = m.panes.len();
        key(&mut m, "D");
        assert_eq!((m.panes.len(), m.focused), (panes, Some(id)));
    }

    #[test]
    fn a_row_opens_a_folder_of_the_notes_in_a_workspace_of_its_own_once() {
        let mut m = Model::default();
        let notes = |dir: Option<&str>| {
            let dir = dir.map(String::from);
            Action::SetNotesFiles { dir, resources: vec![], files: Default::default() }.sent_by(Origin::System)
        };
        m.update(notes(Some("/n")));
        let open = |m: &mut Model, folder: &str, workspace: Option<&str>| {
            let mut effects = Vec::new();
            let file = workspace.map(|_| format!("{folder}README.md"));
            m.explorer_of(folder, workspace.map(String::from), file, Axis::Right, &mut effects);
            m.settle_explorers(&mut effects);
            effects
        };
        let asked = open(&mut m, "/n/projects/atlas/", Some("Atlas"));
        let id = m.focused.unwrap();
        let root = "/n/projects/atlas".to_string();
        assert!(asked.contains(&Effect::ListDir { pane: id, root, dir: String::new() }), "{asked:?}");
        assert!(!asked.iter().any(|e| matches!(e, Effect::ExplorerMarks { .. })), "no git there");
        let names = |m: &Model| m.workbooks.list.iter().map(|book| book.name.clone()).collect::<Vec<_>>();
        assert_eq!((names(&m), m.panes.len()), (vec!["Atlas".to_string()], 2));
        assert!(m.explorer(id).is_some(), "the keyboard is in the files, the note beside them");
        // A folder in it beside; then the workspace's again: gone to, not made twice.
        open(&mut m, "/n/projects/atlas/mocks", None);
        assert_eq!((names(&m).len(), m.panes.len()), (1, 3));
        open(&mut m, "/n/projects/atlas", Some("Atlas"));
        assert_eq!((names(&m).len(), m.panes.len(), m.focused), (1, 3, Some(id)));
        // In an empty pane, which it fills: its file beside it too.
        m.named_workspace("Empty".into(), None, &mut Vec::new());
        m.open(Kind::Empty, Axis::Right, None, &mut Vec::new());
        let mut effects = Vec::new();
        m.explorer_of("/n/areas", None, Some("/n/areas/ci.md".into()), Axis::Down, &mut effects);
        m.settle_explorers(&mut effects);
        assert!(m.panes.iter().any(|pane| pane.kind == Kind::File { path: "/n/areas/ci.md".into() }));
        // Nowhere else, and not once the notes are another folder's.
        for other in ["/n2/x", "/n/../etc", "/etc", ""] {
            assert!(matches!(&open(&mut m, other, Some("No"))[..], [Effect::Notice { .. }]), "{other}");
        }
        m.update(notes(None));
        open(&mut m, "/n/projects/atlas", Some("Atlas"));
        assert_eq!((names(&m).len(), m.panes.len()), (2, 5));
    }

    fn typed(m: &mut Model, text: &str) -> Vec<Effect> {
        m.update(Action::FieldEdit { edit: Edit::SelectAll });
        m.update(Action::FieldEdit { edit: Edit::Insert(text.into()) });
        m.update(Action::InlineSubmit)
    }

    fn changes(effects: &[Effect]) -> Vec<Change> {
        let change = |effect: &Effect| match effect {
            Effect::ExplorerChange { change, .. } => Some(change.clone()),
            _ => None,
        };
        effects.iter().filter_map(change).collect()
    }

    #[test]
    fn a_file_is_made_renamed_and_trashed_where_the_row_is() {
        let (mut m, id) = opened();
        // `a` on `src`: in it, which opens; the name is never in the state.
        assert!(key(&mut m, "a").contains(&Effect::ListDir { pane: id, root: ROOT.into(), dir: "src".into() }));
        assert_eq!(m.explorer_naming(id).map(|of| of.dir.clone()).as_deref(), Some("src"));
        assert!(m.field_hidden() && !serde_json::to_string(&m.inline_input).unwrap().contains("src"));
        assert!(m.refusal(&Action::InlineSubmit, Origin::Socket).is_some(), "the user's alone");
        assert!(changes(&typed(&mut m, "a/b")).is_empty() && m.explorer_naming(id).is_some(), "it stays, to fix");
        let made = typed(&mut m, " lib.rs ");
        assert_eq!(changes(&made), [Change::Make { dir: "src".into(), name: "lib.rs".into(), folder: false }]);
        assert!(m.inline_input.is_none());
        // `r` on a file: its name, all selected; the same again is none.
        m.update(Action::ExplorerClick { pane: id, row: 1 });
        m.update(Action::Focus { pane: id });
        key(&mut m, "r");
        assert!(changes(&m.update(Action::InlineSubmit)).is_empty() && m.inline_input.is_none());
        key(&mut m, "r");
        assert!(changes(&typed(&mut m, "README.md")).is_empty() && m.explorer_naming(id).is_some(), "taken");
        let renamed = typed(&mut m, "make.rs");
        assert_eq!(changes(&renamed), [Change::Rename { path: "build.rs".into(), name: "make.rs".into() }]);
        let mut effects = Vec::new();
        m.by_user = true;
        m.explorer_act(id, "build.rs", Item::Trash, &mut effects);
        assert_eq!(changes(&effects), [Change::Trash { path: "build.rs".into() }]);
        m.by_user = false;
        effects.clear();
        m.explorer_act(id, "build.rs", Item::Trash, &mut effects);
        assert!(effects.is_empty(), "no client's");
    }

    #[test]
    fn a_drop_copies_into_its_folder_and_the_folders_changed_are_read_again() {
        let (mut m, id) = opened();
        let drop = Action::ExplorerDrop { pane: id, dir: "src".into(), from: vec!["/d/a.png".into(), "x".into()] };
        assert!(m.refusal(&drop, Origin::Socket).is_some());
        let asked = m.update(drop);
        assert_eq!(changes(&asked), [Change::Bring { dir: "src".into(), from: vec!["/d/a.png".into()] }]);
        // `src` is closed: what was made there shows once it opens. The root is read again, its rows up meanwhile.
        let done = |made: Option<&str>, gone: Option<&str>, open| {
            let (made, gone) = (made.map(String::from), gone.map(String::from));
            Action::ExplorerChanged { pane: id, dir: String::new(), made, gone, open, why: None }
                .sent_by(Origin::System)
        };
        let asked = m.update(done(Some("z.md"), None, false));
        assert!(asked.contains(&Effect::ListDir { pane: id, root: ROOT.into(), dir: String::new() }), "{asked:?}");
        assert_eq!(names(&m, id).len(), 3);
        let entries = Some(vec![entry("src", true), entry("z.md", false)]);
        let listed = Action::ExplorerListed { pane: id, dir: String::new(), entries, cut: false };
        m.update(listed.clone().sent_by(Origin::System));
        assert_eq!(names(&m, id), ["src", "z.md"]);
        assert_eq!(m.explorer_selection(id), Some(("/code/app/z.md".into(), false)), "the new one");
        // A listing nobody asked for is none.
        let stray = Action::ExplorerListed { pane: id, dir: String::new(), entries: None, cut: false };
        m.update(stray.sent_by(Origin::System));
        assert_eq!(names(&m, id).len(), 2);
        // Its pane gets the keyboard, or the window comes forward: read again.
        let again = Effect::ListDir { pane: id, root: ROOT.into(), dir: String::new() };
        m.update(Action::ExplorersLook.sent_by(Origin::System));
        m.update(Action::ExplorersLook.sent_by(Origin::System));
        assert!(m.update(Action::ExplorersLook.sent_by(Origin::System)).is_empty(), "one on its way, one after it");
        m.update(listed.clone().sent_by(Origin::System));
        m.update(listed.sent_by(Origin::System));
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Empty });
        assert!(m.update(Action::Focus { pane: id }).contains(&again));
        // `src` open, then renamed: one of its name made later is closed.
        m.update(Action::ExplorerClick { pane: id, row: 0 });
        assert!(m.explorer(id).is_some_and(|e| e.open.contains("src")));
        m.update(done(Some("lib"), Some("src"), false));
        assert!(m.explorer(id).is_some_and(|e| !e.open.contains("src") && !e.listings.contains_key("src")));
        // A file made while another workspace came on show opens nothing.
        m.update(Action::WorkbookNew { uid: "00000000000000a1".into() });
        m.update(done(Some("late.md"), None, true));
        assert!(m.viewers.is_empty());
    }

    #[test]
    fn keys_move_open_folders_and_open_files_in_one_viewer() {
        let (mut m, id) = opened();
        // → opens `src`, listed once.
        let asked = key(&mut m, "right");
        assert_eq!(asked, [Effect::ListDir { pane: id, root: ROOT.into(), dir: "src".into() }]);
        let listed = Action::ExplorerListed {
            pane: id,
            dir: "src".into(),
            entries: Some(vec![entry("main.rs", false)]),
            cut: false,
        };
        m.update(listed.sent_by(Origin::System));
        assert_eq!(names(&m, id), ["src", "src/main.rs", "build.rs", "README.md"]);
        key(&mut m, "right");
        assert_eq!(m.explorer_selection(id), Some(("/code/app/src/main.rs".into(), false)));
        // ← goes to its folder, ← again closes it, and it is not read again.
        key(&mut m, "left");
        key(&mut m, "left");
        assert_eq!(names(&m, id).len(), 3);
        assert!(key(&mut m, "right").is_empty());
        // `/` finds a name; ↵ opens it beside, the same viewer for the next file.
        for k in ["/", "r", "e", "enter"] {
            key(&mut m, k);
        }
        assert_eq!(m.explorer_selection(id), Some(("/code/app/README.md".into(), false)));
        key(&mut m, "enter");
        let viewers: Vec<PaneId> = m.viewers.keys().copied().collect();
        assert_eq!(viewers.len(), 1);
        assert_eq!(m.focused, Some(id), "the keyboard stays in the explorer");
        key(&mut m, "up");
        key(&mut m, "enter");
        assert_eq!(m.viewers.keys().copied().collect::<Vec<_>>(), viewers);
    }

    /// Vim's keys: `j` `k` with a count, `gg` `G` (a count names the row), `l` `h` open and close,
    /// `o` opens a file; a count waits in the status bar and Esc takes it back.
    #[test]
    fn vim_keys_move_open_and_close() {
        let (mut m, id) = opened();
        let at = |m: &Model| m.explorer_selection(id).map(|(path, _)| path);
        key(&mut m, "j");
        assert_eq!(at(&m).as_deref(), Some("/code/app/build.rs"));
        key(&mut m, "G");
        assert_eq!(at(&m).as_deref(), Some("/code/app/README.md"));
        key(&mut m, "k");
        key(&mut m, "g");
        assert_eq!(m.explorer_pending().as_deref(), Some("g"));
        key(&mut m, "g");
        assert_eq!(at(&m).as_deref(), Some("/code/app/src"));
        for k in ["2", "j"] {
            key(&mut m, k);
        }
        assert_eq!(at(&m).as_deref(), Some("/code/app/README.md"));
        for k in ["2", "G"] {
            key(&mut m, k);
        }
        assert_eq!(at(&m).as_deref(), Some("/code/app/build.rs"), "2G: the second row");
        key(&mut m, "9");
        assert!(m.explorer_takes("escape"));
        key(&mut m, "escape");
        assert_eq!((m.explorer_pending(), m.explorer_takes("escape")), (None, false));
        // `l` opens `src`, `h` closes it; `o` opens a file beside.
        for k in ["g", "g"] {
            key(&mut m, k);
        }
        assert_eq!(key(&mut m, "l"), [Effect::ListDir { pane: id, root: ROOT.into(), dir: "src".into() }]);
        key(&mut m, "h");
        assert_eq!(names(&m, id).len(), 3);
        key(&mut m, "j");
        key(&mut m, "o");
        assert_eq!((m.viewers.len(), m.focused), (1, Some(id)));
    }

    /// `/` then letters: the next name holding them, the status bar showing `/…`; ↵ keeps it and
    /// `n` `N` find it again; Esc goes back to where it began.
    #[test]
    fn slash_finds_a_name_and_n_finds_it_again() {
        let (mut m, id) = opened();
        let at = |m: &Model| m.explorer_selection(id).map(|(path, _)| path);
        for k in ["/", "R", "s"] {
            key(&mut m, k);
        }
        assert_eq!((m.explorer_pending().as_deref(), at(&m).as_deref()), (Some("/Rs"), Some("/code/app/build.rs")));
        assert!(m.explorer_takes(" ") && m.explorer_takes("backspace"), "a find takes a space too");
        key(&mut m, "enter");
        assert_eq!(m.explorer_pending(), None);
        key(&mut m, "n");
        assert_eq!(at(&m).as_deref(), Some("/code/app/build.rs"), "the only one: it wraps to itself");
        // A find that holds two: `n` forward, `N` back.
        for k in ["/", "r", "enter"] {
            key(&mut m, k);
        }
        assert_eq!(at(&m).as_deref(), Some("/code/app/README.md"));
        key(&mut m, "n");
        assert_eq!(at(&m).as_deref(), Some("/code/app/src"));
        key(&mut m, "N");
        assert_eq!(at(&m).as_deref(), Some("/code/app/README.md"));
        // Esc: back where it began; backspace to nothing: back too.
        for k in ["/", "b", "escape"] {
            key(&mut m, k);
        }
        assert_eq!((at(&m).as_deref(), m.explorer_pending()), (Some("/code/app/README.md"), None));
        for k in ["/", "b", "backspace"] {
            key(&mut m, k);
        }
        assert_eq!(at(&m).as_deref(), Some("/code/app/README.md"));
        // Another key ends the find and is taken as itself.
        key(&mut m, "up");
        assert_eq!((at(&m).as_deref(), m.explorer_pending()), (Some("/code/app/build.rs"), None));
        // Found nothing: back where it began. `/` ↵ alone keeps the last find for `n`.
        for k in ["/", "s", "z"] {
            key(&mut m, k);
        }
        assert_eq!(at(&m).as_deref(), Some("/code/app/build.rs"), "`s` found src, `sz` nothing");
        for k in ["escape", "/", "enter", "n"] {
            key(&mut m, k);
        }
        assert_eq!(at(&m).as_deref(), Some("/code/app/README.md"), "`n` still finds `r`");
        // A click, or the keyboard elsewhere, ends a find: the next key there is a move.
        for k in ["/", "b"] {
            key(&mut m, k);
        }
        m.update(Action::ExplorerClick { pane: id, row: 0 }.sent_by(Origin::User));
        assert_eq!(m.explorer(id).map(|e| e.find.is_some()), Some(false));
        m.update(Action::Focus { pane: id });
        for k in ["/", "b"] {
            key(&mut m, k);
        }
        let other = m.panes.iter().map(|p| p.id).find(|p| *p != id && m.viewers.get(p).is_none()).unwrap_or_default();
        m.update(Action::Focus { pane: other });
        m.update(Action::Focus { pane: id });
        assert_eq!(m.explorer_pending(), None);
    }
    #[test]
    fn a_rows_menu_reveals_copies_or_opens_a_terminal_and_a_link_is_never_followed() {
        let (mut m, id) = opened();
        let mut effects = Vec::new();
        m.explorer_act(id, "build.rs", Item::CopyPath, &mut effects);
        m.explorer_act(id, "build.rs", Item::Reveal, &mut effects);
        assert_eq!(
            effects,
            [
                Effect::CopyText { text: "/code/app/build.rs".into() },
                Effect::Reveal { path: "/code/app/build.rs".into() }
            ]
        );
        let panes = m.panes.len();
        m.explorer_act(id, "src", Item::TerminalHere, &mut Vec::new());
        assert_eq!(m.panes.len(), panes + 1);
        // A link: no read through it, nor a reveal.
        let mut link = entry("out", true);
        link.link = true;
        let (mut m, id) = opened();
        let listed = Action::ExplorerListed { pane: id, dir: String::new(), entries: Some(vec![link]), cut: false };
        // Listed once only: a second answer for the root changes nothing.
        m.update(listed.sent_by(Origin::System));
        assert_eq!(names(&m, id).len(), 3);
    }

    /// Review: a restored explorer of a checkout Repos does not list waits, and is read once listed.
    #[test]
    fn an_explorer_of_an_unlisted_checkout_waits_until_repos_lists_it() {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Explorer { root: ROOT.into() }, axis: Axis::Right, beside: None });
        let id = m.focused.unwrap_or_default();
        assert_eq!(m.explorer(id).and_then(|e| e.listings.get("")), Some(&Listing::Unlisted));
        let repo = Repo { name: "app".into(), path: ROOT.into(), branch: Some("main".into()), worktrees: vec![] };
        let asked = m.update(Action::SetRepos { repos: vec![repo] });
        assert!(asked.contains(&Effect::ListDir { pane: id, root: ROOT.into(), dir: String::new() }));
    }

    #[test]
    fn only_the_shell_lists_and_the_state_has_no_name() {
        let (mut m, id) = opened();
        key(&mut m, "right");
        let evil =
            Action::ExplorerListed { pane: id, dir: "src".into(), entries: Some(vec![entry("x", false)]), cut: false };
        m.update(evil.sent_by(Origin::Socket));
        assert_eq!(names(&m, id).len(), 3);
        let state = serde_json::to_string(&m).unwrap_or_default();
        assert!(!state.contains("README") && !state.contains("build.rs"), "{state}");
    }

    /// A click on an explorer on show lands; one on a hidden tab does nothing (seed 2900).
    #[test]
    fn a_click_lands_on_an_explorer_on_show_not_on_a_hidden_tab() {
        let (mut m, id) = opened();
        let tab = m.tabs[m.active].id;
        let src = Effect::ListDir { pane: id, root: ROOT.into(), dir: "src".into() };
        assert!(m.update(Action::ExplorerClick { pane: id, row: 0 }.sent_by(Origin::Socket)).contains(&src));
        // Its workspace hidden: nothing.
        m.update(Action::WorkbookNew { uid: "00000000000000a1".into() });
        let effects = m.update(Action::ExplorerClick { pane: id, row: 1 }.sent_by(Origin::Socket));
        assert!(effects.is_empty() && m.tabs[m.active].id != tab, "{effects:?}");
    }
}
