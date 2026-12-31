//! The file viewer pane (`Kind::File`): which pane a file opens in, the view's line, keys with a
//! count, ⌃G's editor (drawn markdown's in its place). The shell reads and watches the file, draws it, and says what it
//! read (`ViewerRead`) and drew (`ViewerScrolled`); never its text. See `docs/ai/file-viewer.md`.

use super::{Effect, Kind, Mode, Model, PaneId};
use crate::insets::{Inset, Shown};
use crate::layout::Axis;
use crate::marks::MarkInput;
use crate::review::{ARMED, Base};
use crate::viewer::{self, Lines, Read, RoutineTab, RoutineTabs, Shows, Viewer};
use crate::vim::{self, Press};
use crate::wraps::Wrap;

/// Why a client's report of what was read or drawn of a file is refused.
pub(crate) const SHELLS_ALONE: &str = "only Taloplex says what it read and drew of a file";
/// Keys that scroll an editable viewer as they scroll a read-only one: ⌃ moves and pages.
fn scrolls(key: &str) -> bool {
    key.starts_with("ctrl-") || matches!(key, "pageup" | "pagedown")
}

/// Why an `open_file` does nothing.
pub(crate) const NOT_SOUND: &str = "open_file: the path must be absolute and one line";

impl Model {
    /// The view of file viewer `pane`, if it is one.
    pub fn viewer(&self, pane: PaneId) -> Option<&Viewer> {
        self.viewers.get(&pane)
    }

    /// True if viewer `pane`'s file opens in an editor: not a picture by its name, read or not.
    pub fn viewer_editable(&self, pane: PaneId) -> bool {
        // The rail's has no place in the layout to open one beside.
        pane != super::rail_review::RAIL
            && matches!(self.pane(pane).map(|p| &p.kind), Some(Kind::File { .. }))
            && self.viewer(pane).is_none_or(|view| view.shows != Shows::Image && !view.is_brief())
    }

    /// True if viewer `pane` draws its Edit. A file typed into in place (or being read to be) has
    /// none; drawn markdown turns to its source, a diff's after opens beside, to type into, and a
    /// file the viewer cannot take (too large, not text) opens in the user's editor.
    pub fn viewer_edit_shown(&self, pane: PaneId) -> bool {
        if self.factory_shown(pane).is_some() {
            return true;
        }
        // A routine's board: the file under it is not on show.
        self.viewer_editable(pane) && !self.viewer(pane).is_some_and(super::caret::typed_in_place) && !self.boards(pane)
    }

    /// True if viewer `pane` draws its Preview: a markdown file's source. None while a comment is typed
    /// there, or a program waits for the file.
    pub fn viewer_preview_shown(&self, pane: PaneId) -> bool {
        let markdown = |path: &str| {
            viewer::shows(path) == Shows::Markdown
                || self.factory_at(pane).is_some() && !self.viewer_unsaved(pane) && self.program_edit(pane).is_none()
        };
        self.viewer_editable(pane)
            && matches!(self.pane(pane).map(|p| &p.kind), Some(Kind::File { path }) if markdown(path))
            && self.viewer(pane).is_some_and(super::caret::typed_in_place)
            && self.typed_comment(pane).is_none()
            && self.program_edit(pane).is_none()
    }

    /// The factory whose file pane `pane` shows, as its city or its text. None: another file, or its change.
    pub fn factory_at(&self, pane: PaneId) -> Option<&crate::factories::Factory> {
        let Kind::File { path } = &self.pane(pane)?.kind else { return None };
        self.viewer(pane).filter(|view| !view.diff && view.base.is_none())?;
        self.factories.listed.iter().find(|factory| {
            factory.file == *path && (1..=crate::factories::MAX_STATIONS).contains(&factory.stations.len())
        })
    }

    /// How pane `pane` shows its factory's city, as the user left it: another file there starts anew.
    pub fn factory_canvas(&self, pane: PaneId) -> crate::factory_city::Canvas {
        let own = |canvas: &&crate::factory_city::Canvas| self.factory_at(pane).is_some_and(|f| f.file == canvas.file);
        self.factories.canvases.get(&pane).filter(own).cloned().unwrap_or_default()
    }

    fn factory_canvas_mut(&mut self, pane: PaneId) -> Option<&mut crate::factory_city::Canvas> {
        let file = self.factory_at(pane)?.file.clone();
        let canvas = crate::factory_city::Canvas { file, ..self.factory_canvas(pane) };
        self.factories.canvases.insert(pane, canvas);
        self.factories.canvases.get_mut(&pane)
    }

    /// The factories were read: a file the user reads at a line or types into stays its text. At the `first` read
    /// after a start, so does a second pane of a file in one tab: a station's text, kept as any file's pane is.
    pub(super) fn factories_read(&mut self, first: bool) {
        let beside = |id: PaneId| {
            let same = |before: &PaneId| {
                self.tab_of(*before) == self.tab_of(id)
                    && self.factory_at(*before).map(|f| &f.file) == self.factory_at(id).map(|f| &f.file)
            };
            first && self.viewers.keys().take_while(|before| **before != id).any(same)
        };
        let typed = |id: PaneId| self.viewer_buffer(id).is_some_and(|buffer| buffer.version() > 0);
        let at_text = |(id, view): (&PaneId, &Viewer)| {
            let new = self.factory_at(*id).is_some_and(|f| self.factory_canvas(*id).file != f.file);
            (new && (view.marked.is_some() || typed(*id) || beside(*id))).then_some(*id)
        };
        for id in self.viewers.iter().filter_map(at_text).collect::<Vec<_>>() {
            self.factory_text(id);
        }
    }

    fn factory_text(&mut self, pane: PaneId) {
        if let Some(canvas) = self.factory_canvas_mut(pane) {
            (canvas.text, canvas.demo) = (true, false);
        }
    }

    /// The work of `factory` as it is now: which of its routines run, and what waits in its queues.
    pub fn factory_work(&self, factory: &crate::factories::Factory) -> crate::factory_work::Work {
        // A repository's own routine is named under its path, e.g. `/code/app/ci`: a factory says `ci`.
        let repo =
            factory.repo.as_ref().map(|repo| std::path::Path::new(repo).components().collect::<std::path::PathBuf>());
        let runs = |name: &str| {
            let own = repo.as_ref().map(|repo| format!("{}/{name}", repo.display()));
            // As its row in Routines says it: not in review, asleep or put away.
            let running = |task: &crate::tasks::Task| {
                task.shown() == crate::tasks::State::Running && task.group() == Some(crate::tasks::Group::Running)
            };
            [Some(name.to_string()), own].iter().flatten().any(|name| self.routine_last(name).is_some_and(running))
        };
        let at_work = |packet| self.packet_at_work(factory, packet);
        crate::factory_work::Work::now(factory, self.factory_log(factory), runs, at_work)
    }

    /// The repositories of the factories whose cities are drawn: their own cities stand in them.
    pub fn factory_repos(&self) -> Vec<&str> {
        let shown = self.drawn_panes().into_iter().filter_map(|pane| self.factory_shown(pane)?.repo.as_deref());
        shown.collect()
    }

    /// Who a station's agent is: what runs it, its model (the station's own first), and what its file tells it.
    pub fn factory_agent(&self, agent: &crate::factories::Agent) -> (crate::agents::Agent, Option<&str>) {
        let name = agent.name.as_deref();
        let who = agent.model.clone().or_else(|| name.map(|name| self.agent(name))).unwrap_or_default();
        (who, name.and_then(|name| crate::agents::instructions(name, &self.models, &self.saved_agents)))
    }

    /// `factory_at`, while its city shows: not turned to its text, opened at a line of it, or typed into.
    pub fn factory_shown(&self, pane: PaneId) -> Option<&crate::factories::Factory> {
        let factory = self.factory_at(pane)?;
        let canvas = self.factory_canvas(pane);
        let text = canvas.text || canvas.file.is_empty() && self.viewer(pane).is_some_and(|view| view.marked.is_some());
        // A program waiting for its file edited (`$EDITOR`) has the text.
        let edited = self.viewer_unsaved(pane) || self.program_edit(pane).is_some();
        (!text && !edited).then_some(factory)
    }

    pub(super) fn factory_step(&mut self, pane: PaneId, step: crate::factory_city::Step, effects: &mut Vec<Effect>) {
        if self.factory_shown(pane).is_none() {
            return;
        }
        if self.factory_packet(pane, &step, effects) {
            return;
        }
        use crate::factory_city::Step;
        let (picks, opens, agent) = (matches!(step, Step::Pick(Some(_))), step == Step::Text, step == Step::Agent);
        if let Some(canvas) = self.factory_canvas_mut(pane) {
            canvas.step(step);
        }
        if !self.by_user {
            return;
        }
        // In zen a pick is its card alone; an arrow leaves it.
        let text = if opens || picks && self.zen.is_none() { self.station_text(pane, effects) } else { None };
        // The user's press there gives it the keyboard, on a name or a button too; one that opens the text, the text.
        self.focus(text.filter(|_| opens).unwrap_or(pane), effects);
        if let Some(name) = self.station_agent(pane).filter(|_| agent) {
            self.agent_open(&format!("@{name}"), false, effects);
        }
    }

    /// The viewer whose keys move it: the focused one, while ottospace has the keyboard.
    pub fn keyboard_viewer(&self) -> Option<PaneId> {
        // The rail's diff has a window of its own, whatever is open in ottospace's.
        if self.rail_keys() && !self.rail_writing() {
            return Some(super::rail_review::RAIL);
        }
        // The editor on a message is one, of no pane.
        if self.editor_keys() {
            return Some(super::editor::DRAFT);
        }
        let id = self.focused.filter(|_| self.mode() == Mode::Normal && !self.keys)?;
        // A factory's city takes no typing: its text is not on show.
        (matches!(self.pane(id)?.kind, Kind::File { .. }) && self.factory_shown(id).is_none()).then_some(id)
    }

    /// Whether the focused factory's city takes `key`.
    pub fn city_takes(&self, key: &str) -> bool {
        self.keyboard_city(key).is_some()
    }

    /// The focused factory's city, while ottospace has the keyboard: ⌃G is its text, Esc closes its card.
    fn keyboard_city(&self, key: &str) -> Option<PaneId> {
        let id =
            self.focused.filter(|_| self.mode() == Mode::Normal && !self.keys && self.keyboard_viewer().is_none())?;
        self.factory_shown(id)?;
        let card = self.factory_canvas(id).picked.is_some();
        (key == "ctrl-g" || key == "escape" && card).then_some(id)
    }

    /// True if `key` is the focused viewer's: a count, a move, or ⌃G. Else it is a shortcut's.
    pub fn viewer_takes(&self, key: &str) -> bool {
        if let Some(view) = self.keyboard_viewer().filter(|id| self.boards(*id)).and_then(|id| self.viewer(id)) {
            return key == "tab" || view.pending.takes(key);
        }
        if self.keyboard_city(key).is_some() {
            return true;
        }
        let view = self.keyboard_viewer().and_then(|id| self.viewer(id));
        if self.keyboard_viewer().is_some_and(|id| self.thread_takes(id, key) || self.wrap_turns(id, key))
            || self.language_key(key).is_some()
        {
            return true;
        }
        // Editable: letters are typed (`ViewerInput`); its keys, ⌃ moves, pages and ⌃G are its.
        if let Some(view) = view.filter(|view| view.types()) {
            return key == "ctrl-g"
                || self.keyboard_viewer().is_some_and(|id| self.next_takes(id, key))
                || Self::vim_takes(view, key)
                || crate::caret::edit_key(key).is_some()
                || Self::caret_takes(view, key)
                || (scrolls(key) && view.pending.takes(key))
                || (key == "escape" && (view.marked.is_some() || view.select.is_some()));
        }
        if self.viewer_reads(key) || self.tour_keyed(key).is_some() || self.tour_left(key).is_some() {
            return true;
        }
        view.is_some_and(|view| {
            key == "ctrl-g"
                // What was typed, unsaved under its Preview.
                || (key == "cmd-s" && view.drawn() && view.dirty)
                || (key == "tab" && view.routine.is_some())
                || view.pending.takes(key)
                || Self::caret_takes(view, key)
                || (view.caret.is_some() && Self::vim_takes(view, key))
                || (key == "escape" && view.marked.is_some())
                // A diff's hunk steps: `]c`, `[c`; a review's file steps, `]f`, `[f`; its stack's, `]s`, `[s`.
                // On the rail, its commit steps, `]k`, `[k`.
                // `gw`: its changes of white space; `gb`: its other side; `ga`: the whole stack, or one; `gs`: its breadcrumbs; `go`:
                // where its moved code came from, or went.
                || (view.diff && matches!(key, "w" | "b" | "s" | "o") && view.pending.after_g())
                || (view.is_page() && key == "a" && view.pending.after_g())
                || (view.is_page() && (matches!(key, "]" | "[") || (matches!(key, "f" | "s" | "k") && view.bracket.is_some())))
                || (view.diff && matches!(key, "c" | "n" | "d") && view.bracket.is_some())
                // Comments': `V`, a selection's keys, `]n`, `[n`.
                || Self::viewer_comment_takes(view, key)
                || (view.selectable() && (key == "z" || (view.fold && matches!(key, "a" | "M" | "R"))))
                || (view.selectable() && (matches!(key, "]" | "[") || (key == "n" && view.bracket.is_some())))
        })
    }

    /// Whether `key` in the focused viewer says its file is read: Space, in a diff a
    /// review list opened, or the code view's.
    pub fn viewer_reads(&self, key: &str) -> bool {
        // Not a search's or `f`'s own space.
        let waits = |id| self.viewer(id).is_some_and(Viewer::vim_waits);
        matches!(key, "space" | " ")
            && self
                .keyboard_viewer()
                .is_some_and(|id| (id == super::rail_review::RAIL || self.review_page(id).is_some()) && !waits(id))
    }

    /// What is typed of a move in the focused viewer (`10`, `g`), for the status bar.
    pub fn viewer_pending(&self) -> Option<String> {
        let view = self.viewer(self.keyboard_viewer()?)?;
        match view.bracket {
            Some(forward) => Some(if forward { "]" } else { "[" }.into()),
            None if view.delete => Some("d".into()),
            None if view.fold => Some("z".into()),
            None => view.vim.as_ref().and_then(crate::vim_edit::Vim::pending).or_else(|| view.pending.pending()),
        }
    }

    /// The viewer that `from` opened to be reused, in `from`'s tab.
    pub(super) fn reusable(&self, from: PaneId) -> Option<PaneId> {
        let tab = self.tab_of(from)?;
        // Never one with unsaved text: showing another file would lose it. Nor one a program waits for.
        let mine = |(id, view): (&PaneId, &Viewer)| {
            (view.opener == Some(from) && self.tab_of(*id) == Some(tab) && self.retakes(*id)).then_some(*id)
        };
        self.viewers.iter().find_map(mine)
    }

    /// Viewer `id` may show another file.
    fn retakes(&self, id: PaneId) -> bool {
        !self.viewer_unsaved(id) && self.program_edit(id).is_none()
    }

    /// A viewer of `path` in `from`'s tab: `from` itself first. Never a diff view: its rows are
    /// no file's lines.
    pub(super) fn viewer_of(&self, path: &str, from: PaneId) -> Option<PaneId> {
        let tab = self.tab_of(from)?;
        let shows = |id: &PaneId| {
            self.pane(*id).is_some_and(|pane| matches!(&pane.kind, Kind::File { path: p } if p == path))
                && self.tab_of(*id) == Some(tab)
                && self.asker_reaches(*id)
                && !self.viewers.get(id).is_some_and(|view| view.is_page())
        };
        Some(from).filter(shows).or_else(|| self.viewers.keys().copied().find(shows))
    }

    /// The picked station's saved agent.
    fn station_agent(&self, pane: PaneId) -> Option<String> {
        let picked = self.factory_canvas(pane).picked?;
        let station = self.factory_at(pane)?.stations.iter().find(|station| station.id == picked)?;
        match &station.kind {
            crate::factories::Kind::Agent(agent) => agent.name.clone(),
            _ => None,
        }
    }

    /// The picked station's lines in the file's text at the city's right: a pane of its tab that has the text
    /// already, brought forward, else a new one. The city keeps the keyboard (`factory_step`).
    fn station_text(&mut self, pane: PaneId, effects: &mut Vec<Effect>) -> Option<PaneId> {
        let picked = self.factory_canvas(pane).picked;
        let found = self.factory_at(pane).and_then(|factory| {
            let station = factory.stations.iter().find(|station| Some(&station.id) == picked.as_ref())?;
            let at = station.lines.and_then(|[first, last]| Lines::new(first, last));
            Some((factory.file.clone(), at))
        });
        let (path, at) = found?;
        // Not another city of the file, nor a tab behind this one: it would cover the city.
        let shows = |id: &PaneId| {
            *id != pane
                && self.tab_of(*id) == self.tab_of(pane)
                && !self.stack_of(pane).is_some_and(|stack| stack.tabs.contains(id))
                && self.pane(*id).is_some_and(|pane| pane.kind == Kind::File { path: path.clone() })
                && self.viewers.get(id).is_some_and(|view| !view.is_page())
                && self.factory_shown(*id).is_none()
        };
        match self.viewers.keys().copied().find(shows) {
            Some(text) => {
                self.reveal(text, effects);
                // Unsaved text has moved from the lines read on disk: none marked, rather than another station's.
                let moved = self.doc(text).is_some_and(|doc| doc.unsaved());
                match at.filter(|_| !moved) {
                    Some(at) => self.mark_lines(text, at, effects),
                    None => self.viewers.get_mut(&text).into_iter().for_each(|view| view.marked = None),
                }
                Some(text)
            }
            None => {
                let text = self.open(Kind::File { path: path.clone() }, Axis::Right, Some(pane), effects);
                self.viewers.insert(text, Viewer::at(&path, at, None));
                self.factory_text(text);
                effects.push(Effect::ViewFile { pane: text });
                Some(text)
            }
        }
    }

    /// Viewer `id` of `path` marks `at` and goes to it. Drawn markdown shows its source instead,
    /// read again.
    fn mark_lines(&mut self, id: PaneId, at: Lines, effects: &mut Vec<Effect>) {
        let drawn = self.viewers.get(&id).is_some_and(Viewer::drawn);
        if drawn {
            self.viewer_turn(id, Shows::Code, effects);
        }
        let Some(view) = self.viewers.get_mut(&id) else { return };
        if drawn {
            view.turned = None;
        }
        view.mark(Some(at));
        if !drawn {
            effects.push(Effect::ViewerScroll { pane: id, top: view.top });
        }
        self.factory_text(id);
    }

    /// `OpenFile`: the file in the viewer `from` opened before (`reuse`), else in a new one beside
    /// `from` (an empty `from` shows it). A reused viewer, or one opened to be, leaves the
    /// keyboard where it was: the next file `from` names goes there too. At lines (`at`), a
    /// viewer of the file in `from`'s tab moves to them and marks them, focused unless `reuse`.
    /// `tab`: a new viewer is a pane tab where `tab_target` says, if anywhere.
    #[allow(clippy::too_many_arguments)] // `OpenFile`'s fields, as given.
    pub(crate) fn open_file(
        &mut self,
        path: String,
        axis: Axis,
        beside: Option<PaneId>,
        reuse: bool,
        at: Option<Lines>,
        tab: bool,
        effects: &mut Vec<Effect>,
    ) {
        // The user's is said on the bar; a client's request is answered by the shell (`control`).
        if !viewer::sound(&path) {
            if self.by_user {
                effects.push(Effect::Notice { text: NOT_SOUND.into() });
            }
            return;
        }
        if beside.is_some_and(|id| self.pane(id).is_none()) {
            return;
        }
        // Go to ranks it first next time.
        self.recent_files.retain(|seen| *seen != path);
        self.recent_files.insert(0, path.clone());
        self.recent_files.truncate(crate::goto::MOST_RECENT);
        let from = beside.or(self.focused);
        // The drawer's keyboard before a change of tab takes it (`reuse` gives it back).
        let keys = self.talk.as_ref().is_some_and(|talk| talk.keys);
        // A split goes into the tab of the pane it is beside.
        if let Some(from) = from {
            self.show_tab_of(from, effects);
        }
        // Line 0 is none; a range written backwards, the same lines.
        let at = at.and_then(|at| Lines::new(at.first, at.last));
        // At lines, a viewer of the file first: the opener's viewer is not made a second one.
        if let Some((id, at)) = at.and_then(|at| Some((self.viewer_of(&path, from?)?, at))) {
            self.mark_lines(id, at, effects);
            if !reuse {
                self.focus(id, effects);
            }
            return;
        }
        // With `reuse`, a viewer named `beside` takes the file itself: e.g. a proof viewer that
        // filled an empty tab, so has no opener to be found by. Never one with unsaved text.
        let named =
            beside.filter(|id| reuse && self.viewers.get(id).is_some_and(|view| !view.diff) && self.retakes(*id));
        if let Some(id) = named.or_else(|| from.filter(|_| reuse).and_then(|from| self.reusable(from))) {
            // A diff of the file is not the file: it shows the file instead.
            let diff = self.viewers.get(&id).is_some_and(|view| view.diff);
            let same = !diff && self.pane(id).is_some_and(|pane| pane.kind == Kind::File { path: path.clone() });
            if !same {
                if let Some(pane) = self.panes.iter_mut().find(|pane| pane.id == id) {
                    pane.kind = Kind::File { path: path.clone() };
                }
                // A mark of the file it showed stands for it no more.
                self.marks.forget_pane(id);
                self.settings_pane = self.settings_pane.filter(|settings| *settings != id);
                let opener = if named == Some(id) { self.viewers.get(&id).and_then(|view| view.opener) } else { from };
                self.viewers.insert(id, Viewer::at(&path, at, opener));
                effects.push(Effect::ViewFile { pane: id });
            }
            return;
        }
        if let Some(to) = tab.then(|| self.tab_target(self.active, beside)).flatten() {
            let id = self.open_tab(to, Kind::File { path: path.clone() }, effects);
            self.viewers.insert(id, Viewer::at(&path, at, None));
            effects.push(Effect::ViewFile { pane: id });
            return self.focus(id, effects);
        }
        let id = self.open(Kind::File { path: path.clone() }, axis, from, effects);
        let opener = from.filter(|from| reuse && *from != id);
        self.viewers.insert(id, Viewer::at(&path, at, opener));
        effects.push(Effect::ViewFile { pane: id });
        // The keyboard back where it was, without focusing again: the drawer keeps its conversation and
        // keyboard (Esc still answers its card), even when the opener is another conversation's pane.
        if let Some(from) = opener {
            self.focused = Some(from);
        }
        if let Some(talk) = self.talk.as_mut().filter(|_| reuse) {
            talk.keys = keys;
        }
    }

    /// `OpenFile` of task `owner`'s agent: in its workspace (`owner_place`). Off screen, in its tab
    /// behind: the tab on show and the keyboard stay. `tab`: as `open_file`'s, in that workspace.
    #[allow(clippy::too_many_arguments)] // `OpenFile`'s fields, as given.
    pub(super) fn open_file_owned(
        &mut self,
        path: String,
        axis: Axis,
        beside: Option<PaneId>,
        at: Option<Lines>,
        owner: crate::tasks::TaskId,
        tab: bool,
        effects: &mut Vec<Effect>,
    ) {
        if !viewer::sound(&path) {
            return;
        }
        let (place, from) = match self.owner_place(owner, beside) {
            None => return,
            // Its place's pane is its conversation unless named: a tab joins a named pane or a file's.
            Some(super::spaces::Place::Shown(from)) => {
                let (focused, keys) = (self.focused, self.talk.as_ref().is_some_and(|talk| talk.keys));
                match tab.then(|| self.tab_target(self.active, beside.and(from))).flatten() {
                    Some(to) => self.open_file(path, axis, Some(to), false, at, true, effects),
                    None => self.open_file(path, axis, from, false, at, false, effects),
                }
                // The keyboard stays, while its pane is in view: what the user types never lands in the file.
                if let Some(was) = focused.filter(|was| self.shown_panes().contains(was)) {
                    self.focused = Some(was);
                    if let Some(talk) = self.talk.as_mut() {
                        talk.keys = keys;
                    }
                }
                return;
            }
            Some(super::spaces::Place::Behind(place, from)) => (place, from),
        };
        self.recent_files.retain(|seen| *seen != path);
        self.recent_files.insert(0, path.clone());
        self.recent_files.truncate(crate::goto::MOST_RECENT);
        let at = at.and_then(|at| Lines::new(at.first, at.last));
        // A viewer of the file in that tab moves to the lines: found from its focused pane if none is named.
        let anchor = from.or(self.tabs[place].focused);
        if let Some((id, at)) = at.and_then(|at| Some((self.viewer_of(&path, anchor?)?, at))) {
            return self.mark_lines(id, at, effects);
        }
        let kind = Kind::File { path: path.clone() };
        let id = match tab.then(|| self.tab_target(place, beside.and(from))).flatten() {
            Some(to) => self.open_tab(to, kind, effects),
            None => self.open_in_background(place, kind, axis, from, true, effects),
        };
        self.viewers.insert(id, Viewer::at(&path, at, None));
        effects.push(Effect::ViewFile { pane: id });
    }

    /// A file clicked in Projects: its viewer in the tab on show, gone to; else a tab in the focused pane if
    /// that shows a file, or in the first that does (`tab_target`); else a split. In an empty focused pane, it
    /// fills it. Below (⇧) is always a split.
    pub(crate) fn open_listed(&mut self, path: String, axis: Axis, effects: &mut Vec<Effect>) {
        // The file takes the keyboard, also one focused already.
        self.close_overlay_sidebar();
        let empty = self.focused.and_then(|id| self.pane(id)).is_some_and(|pane| pane.kind == Kind::Empty);
        let tab = axis == Axis::Right && !empty;
        if let Some(id) = self.focused.filter(|_| tab).and_then(|from| self.viewer_of(&path, from)) {
            return self.focus(id, effects);
        }
        let beside = self.focused.filter(|id| self.is_file_pane(*id));
        self.open_file(path, axis, beside, false, None, tab, effects);
    }

    /// `RoutineView`: the routine `name`'s viewer in the focused pane's tab, on the tab asked; else
    /// one opened beside, as a file's. A routine not listed, or a path not sound: nothing.
    pub(super) fn routine_view(&mut self, name: &str, notes: String, tab: RoutineTab, effects: &mut Vec<Effect>) {
        let Some(file) = self.routines.listed.iter().find(|r| r.name == name).map(|r| r.file.clone()) else { return };
        if !(viewer::sound(&file) && viewer::sound(&notes)) {
            return;
        }
        let tabs = RoutineTabs { name: name.to_string(), file, notes, tab };
        let memory = tab == RoutineTab::Memory;
        let tab = self.focused.and_then(|id| self.tab_of(id));
        let mine = |id: &PaneId| {
            self.tab_of(*id) == tab && self.viewers[id].routine.as_ref().is_some_and(|tabs| tabs.name == name)
        };
        if let Some(id) = self.viewers.keys().copied().find(mine) {
            self.routine_show(id, tabs, effects);
            return self.focus(id, effects);
        }
        let path = tabs.path().to_string();
        // Drawn: Memory is read only, and Tab goes round the three.
        let shows = viewer::shows(&path);
        self.open_file(path.clone(), Axis::Right, None, false, None, false, effects);
        let opened = self.focused.filter(|id| self.pane(*id).is_some_and(|pane| pane.kind == Kind::File { path }));
        if let Some(view) = opened.and_then(|id| self.viewers.get_mut(&id)) {
            view.routine = Some(tabs);
            view.shows = shows;
            if memory {
                self.notes_seen(&[name.to_string()], effects);
            }
        }
    }

    /// `ViewerTab`: a routine's viewer `pane` (default: the focused one) on `tab`; `None`, the next.
    pub(super) fn viewer_tab(&mut self, pane: Option<PaneId>, tab: Option<RoutineTab>, effects: &mut Vec<Effect>) {
        let Some(id) = pane.or(self.focused) else { return };
        let Some(mut tabs) = self.viewers.get(&id).and_then(|view| view.routine.clone()) else { return };
        tabs.tab = tab.unwrap_or(tabs.tab.next());
        self.routine_show(id, tabs, effects);
    }

    /// Routine viewer `id` shows `tabs`: read anew when its path changed, never over unsaved text. Its
    /// notes shown are seen.
    fn routine_show(&mut self, id: PaneId, tabs: RoutineTabs, effects: &mut Vec<Effect>) {
        let path = tabs.path().to_string();
        let (name, memory) = (tabs.name.clone(), tabs.tab == RoutineTab::Memory);
        // To or from the board is anew though the path is one: nothing typed or marked goes on under it.
        let turns = self.boards(id) != (tabs.tab == RoutineTab::Board);
        let same = !turns && self.pane(id).is_some_and(|pane| pane.kind == Kind::File { path: path.clone() });
        if !same && self.viewer_unsaved(id) {
            return effects.push(Effect::Notice { text: super::editing::KEEP_FIRST.into() });
        }
        let Some(view) = self.viewers.get_mut(&id) else { return };
        if same {
            view.routine = Some(tabs);
        } else {
            // Drawn, as `routine_view` opens it.
            *view = Viewer { shows: viewer::shows(&path), routine: Some(tabs), ..Viewer::new(&path, 0, view.opener) };
            if let Some(pane) = self.panes.iter_mut().find(|pane| pane.id == id) {
                pane.kind = Kind::File { path };
            }
            self.marks.forget_pane(id);
            effects.push(Effect::ViewFile { pane: id });
        }
        if memory {
            self.notes_seen(&[name], effects);
        }
    }

    /// Viewer `id` shows a routine's board: the file under it takes no key.
    fn boards(&self, id: PaneId) -> bool {
        self.board_in(id).is_some()
    }

    /// The routine whose board viewer `id` shows.
    pub(crate) fn board_in(&self, id: PaneId) -> Option<&str> {
        let tabs = self.viewers.get(&id)?.routine.as_ref()?;
        (tabs.tab == RoutineTab::Board).then_some(&tabs.name)
    }

    /// The routine `name`'s board is on show, in the tab on show.
    pub(crate) fn routine_board_on_show(&self, name: &str) -> bool {
        let shown = self.tabs.get(self.active).map(|tab| tab.id);
        let mine = |id: &PaneId| self.viewers[id].routine.as_ref().is_some_and(|tabs| tabs.name == name);
        self.viewers.keys().any(|id| self.tab_of(*id) == shown && self.boards(*id) && mine(id))
    }

    /// The routines `names`' notes as last read are seen, kept in `routines.json` (one write), with
    /// those of routines no longer listed dropped.
    pub(super) fn notes_seen(&mut self, names: &[String], effects: &mut Vec<Effect>) {
        let mut changed = false;
        for name in names {
            if let Some(modified) = self.routine_notes(name).map(|notes| notes.modified) {
                changed |= self.routines.seen.insert(name.clone(), modified) != Some(modified);
            }
        }
        if changed {
            let listed: Vec<String> = self.routines.listed.iter().map(|r| r.name.clone()).collect();
            self.routines.seen.retain(|name, _| listed.contains(name));
            effects.push(self.save_routines());
        }
    }

    /// `OpenDiff`: `path`'s change since the last commit (or from a review's `base`) in the viewer
    /// `beside` opened before, else in a new one beside it, which takes the keyboard (its `]c` reads on).
    pub(super) fn open_diff(
        &mut self,
        path: String,
        beside: Option<PaneId>,
        base: Option<crate::review::Base>,
        effects: &mut Vec<Effect>,
    ) {
        if !viewer::sound(&path) {
            if self.by_user {
                effects.push(Effect::Notice { text: NOT_SOUND.into() });
            }
            return;
        }
        if beside.is_some_and(|id| self.pane(id).is_none()) {
            return;
        }
        let from = beside.or(self.focused);
        let id = self.viewer_beside(&path, from, effects);
        // Its opener's next file comes here too.
        self.viewers.insert(id, Viewer::diff(&path, from.filter(|from| *from != id), base));
        effects.push(Effect::ViewFile { pane: id });
        self.focus(id, effects);
    }

    /// The brief of review list `list`'s pull request, where its files' diffs open. Its path is no
    /// file's: its name, for the header.
    pub(super) fn open_brief(&mut self, list: PaneId, base: Base, effects: &mut Vec<Effect>) {
        let path = format!("{}/{}", base.root.trim_end_matches('/'), crate::review::BRIEF_NAME);
        let id = self.viewer_beside(&path, Some(list), effects);
        self.viewers.insert(id, Viewer::brief(Some(list), base));
        effects.push(Effect::ViewFile { pane: id });
        self.focus(id, effects);
    }

    /// The pane `path` is to show in, its kind set: the viewer `from` opened before, else a new one beside it.
    fn viewer_beside(&mut self, path: &str, from: Option<PaneId>, effects: &mut Vec<Effect>) -> PaneId {
        if let Some(from) = from {
            self.show_tab_of(from, effects);
        }
        let kind = Kind::File { path: path.to_string() };
        match from.and_then(|from| self.reusable(from)) {
            Some(id) => {
                if self.pane(id).is_some_and(|pane| pane.kind != kind) {
                    self.marks.forget_pane(id);
                }
                if let Some(pane) = self.panes.iter_mut().find(|pane| pane.id == id) {
                    pane.kind = kind;
                }
                id
            }
            None => self.open(kind, Axis::Right, from, effects),
        }
    }

    /// `RoutineDiff`: what changed in the routine `name`'s file since the user armed it. One diff of
    /// a routine a tab: the next shows in its pane. Not listed, or not changed: nothing.
    pub(crate) fn routine_diff(&mut self, name: &str, effects: &mut Vec<Effect>) {
        let Some((path, hash)) = self.routines.changed(name) else { return };
        if !viewer::sound(&path) {
            return;
        }
        // No root: a comment on it names the file by its whole path.
        let base = Base { root: String::new(), base: ARMED.into(), from: Some(hash), ..Default::default() };
        let tab = self.focused.and_then(|id| self.tab_of(id));
        let armed = |id: &PaneId| {
            let of = self.viewers[id].base.as_ref();
            of.is_some_and(|base| base.base == ARMED) && self.tab_of(*id) == tab
        };
        let Some(id) = self.viewers.keys().copied().find(armed) else {
            return self.open_diff(path, None, Some(base), effects);
        };
        let kind = Kind::File { path: path.clone() };
        let view = &self.viewers[&id];
        let (same, opener) = (view.base.as_ref() == Some(&base), view.opener);
        if let Some(pane) = self.panes.iter_mut().find(|pane| pane.id == id)
            && (pane.kind != kind || !same)
        {
            pane.kind = kind;
            self.marks.forget_pane(id);
            self.viewers.insert(id, Viewer::diff(&path, opener, Some(base)));
            effects.push(Effect::ViewFile { pane: id });
        }
        self.focus(id, effects);
    }

    /// The routines read again (each armed text kept by then): an open diff of one is from its text
    /// as armed now, not as armed when it opened; one with no copy looks for it again.
    pub(super) fn armed_diffs(&mut self, effects: &mut Vec<Effect>) {
        for pane in &self.panes {
            let Kind::File { path } = &pane.kind else { continue };
            let Some(view) = self.viewers.get_mut(&pane.id) else { continue };
            let Some(base) = view.base.as_mut().filter(|base| base.base == ARMED) else { continue };
            let Some(hash) = self.routines.armed_as(path) else { continue };
            if base.from.as_deref() != Some(hash) {
                (base.from, view.read) = (Some(hash.to_string()), Read::Reading);
            } else if view.read != Read::Missing {
                continue;
            }
            effects.push(Effect::ViewFile { pane: pane.id });
        }
    }

    /// A key in the focused viewer: a count, a move (`10j`, `3G`), a diff's `]c` or `[c`, or ⌃G.
    pub(super) fn viewer_key(&mut self, key: &str, effects: &mut Vec<Effect>) {
        if let Some(id) = self.keyboard_city(key) {
            return match key {
                "escape" => self.factory_step(id, crate::factory_city::Step::Pick(None), effects),
                _ => self.viewer_edit(Some(id), effects),
            };
        }
        let Some(id) = self.keyboard_viewer() else { return };
        if self.boards(id) {
            if key == "tab" {
                return self.viewer_tab(Some(id), None, effects);
            }
            // Its cards scroll by the same keys as a file.
            let Some(view) = self.viewers.get_mut(&id) else { return };
            if let Press::Move { motion, count } = view.pending.press(key) {
                let top = vim::moved(motion, count, view.top, view.most.unwrap_or(0), view.page);
                if top != view.top {
                    view.top = top;
                    effects.push(Effect::ViewerScroll { pane: id, top });
                }
            }
            return;
        }
        // A message's: ⌃G and ⌘S put it back, whatever vim waits for.
        if id == super::editor::DRAFT && matches!(key, "ctrl-g" | "cmd-s") {
            return self.editor_open(effects);
        }
        if self.wrap_turns(id, key) {
            return self.wrap_turn(id);
        }
        if key == "cmd-s" && self.by_user && self.viewers.get(&id).is_some_and(|view| view.drawn() && view.dirty) {
            return self.save(id, false, effects);
        }
        if let Some(step) = self.language_key(key) {
            return self.language_step(step, effects);
        }
        let Some(view) = self.viewers.get_mut(&id) else { return };
        // Only `]c` again goes past the last change.
        if !matches!(key, "]" | "[" | "c") {
            view.past = None;
        }
        // A routine's viewer: Tab, its other tab, where it types nothing (after `f`, the character it goes to).
        let waits = view.vim.as_ref().is_some_and(|vim| vim.pending().is_some());
        if key == "tab" && view.routine.is_some() && !view.types() && !waits {
            return self.viewer_tab(Some(id), None, effects);
        }
        if self.thread_key(id, key, effects) {
            return;
        }
        if self.tour_keyed(key).is_some() {
            return self.tour_key(id, effects);
        }
        if let Some(list) = self.tour_left(key) {
            return self.tour_end(list);
        }
        if self.viewer_reads(key) {
            self.viewers.entry(id).and_modify(Viewer::drop_typed);
            return match id {
                super::rail_review::RAIL => self.rail_reads_on(),
                _ => self.review_read(id, effects),
            };
        }
        let Some(view) = self.viewers.get_mut(&id) else { return };
        // `d` waits for `c` alone: any other key drops it.
        view.delete &= key == "c";
        // Editable: its editing keys and the caret's; of the rest only ⌃ moves, pages and Esc.
        if view.types() {
            if self.cursor_next(id, key, effects)
                || self.vim_key(id, key, effects)
                || self.viewers.get(&id).is_some_and(|v| Self::vim_blocks(v, key))
            {
                return;
            }
            if let Some(edit) = crate::caret::edit_key(key) {
                return self.viewer_edit_key(id, edit, effects);
            }
            // A move of the arrows, or a page: the block's corner.
            if (scrolls(key) || crate::caret::key_move(key).is_some())
                && super::cursors::adds(key).is_none()
                && let Some(was) = self.block_alone(id)
            {
                self.viewer_key(key, effects);
                return self.block_spread(id, Some(was), false, effects);
            }
            if self.caret_key(id, key, effects) || !(scrolls(key) || key == "escape" || key == "ctrl-g") {
                return;
            }
            if key == "escape" && self.viewers.get(&id).is_some_and(|view| view.select.is_some()) {
                if let Some(view) = self.viewers.get_mut(&id) {
                    view.select = None;
                }
                return;
            }
        }
        let Some(view) = self.viewers.get_mut(&id) else { return };
        // The rest of a command of vim's (`f`, `/`, `y`) is no key of the diff's.
        if view.vim_waits() && self.diff_vim_key(id, key, effects) {
            return;
        }
        let Some(view) = self.viewers.get_mut(&id) else { return };
        if view.selectable() && !view.types() {
            match (std::mem::take(&mut view.fold), key) {
                // `zz`, `zt`, `zb`: vim's.
                (true, "z" | "t" | "b") if let Some(vim) = view.vim.as_mut() => {
                    vim.press("z");
                    self.diff_vim_key(id, key, effects);
                    return;
                }
                (false, "z") => {
                    view.drop_typed();
                    view.fold = true;
                    return;
                }
                (true, "a" | "M" | "R") => return self.threads_fold(id, (key != "a").then_some(key == "M")),
                _ => {}
            }
        }
        if view.is_page() || view.selectable() {
            match (view.bracket.take(), key) {
                (None, "]" | "[") => {
                    (view.bracket, view.pending) = (Some(key == "]"), vim::Keys::default());
                    return;
                }
                // The next or previous comment, selected.
                (Some(forward), "n") if !view.is_brief() => {
                    effects.extend(self.comment_step(id, forward, 1));
                    return;
                }
                (Some(forward), "c") if view.diff => return self.change_step(id, forward, effects),
                (Some(_), "d") if view.diff && self.by_user && self.features.on(crate::features::Feature::Language) => {
                    return self.problem_go(1, effects);
                }
                // The next or previous file of the review list that opened it, or of the rail's, from the one on show.
                (Some(forward), "f") if view.is_page() => {
                    if id == super::rail_review::RAIL {
                        self.rail_file_step(forward);
                    } else if let Some(list) = self.review_of(id) {
                        self.review_step(list, forward, effects);
                    }
                    return;
                }
                (Some(forward), "k") if id == super::rail_review::RAIL => {
                    return self.rail_commit_step(forward, effects);
                }
                (Some(forward), "s") if view.is_page() => {
                    if let Some(root) = view.base.as_ref().map(|base| base.root.clone()) {
                        self.stack_step(&root, forward, effects);
                    }
                    return;
                }
                // Any other key after `]`: dropped with it, and taken as itself.
                _ => {}
            }
        }
        // Before a selection's keys: its rows are other lines after.
        if key == "w" && self.viewers.get(&id).is_some_and(|view| view.diff && view.pending.after_g()) {
            return self.whitespace_turn(effects);
        }
        // The whole stack as one change, or one pull request again.
        if key == "a"
            && let Some(view) = self.viewers.get_mut(&id).filter(|view| view.is_page() && view.pending.after_g())
        {
            view.drop_typed();
            if let Some(root) = view.base.as_ref().map(|base| base.root.clone()) {
                self.turn_whole(&root, effects);
            }
            return;
        }
        if self.crumbs_keyed(key) {
            self.viewers.entry(id).and_modify(Viewer::drop_typed);
            return self.crumbs_ask(id, effects);
        }
        if key == "b"
            && let Some(view) = self.viewers.get_mut(&id).filter(|view| view.diff && view.pending.after_g())
        {
            view.drop_typed();
            let before = !view.before;
            return self.diff_side(id, before);
        }
        if key == "o"
            && let Some(view) = self.viewers.get_mut(&id).filter(|view| view.diff && view.pending.after_g())
        {
            view.drop_typed();
            let at = view.selected().map_or(view.here(), |[first, _]| first);
            return self.moved_go(id, at, effects);
        }
        if let Some(more) = self.viewer_comment_key(id, key) {
            effects.extend(more);
            return;
        }
        if self.diff_vim_key(id, key, effects) || self.caret_key(id, key, effects) {
            return;
        }
        // With a caret, the view's top stays on a line: the spare rows under the last never fill it.
        let last = self.view_doc(id).filter(|(view, _)| view.caret.is_some()).map(|(_, doc)| doc.buffer.lines() - 1);
        let Some(view) = self.viewers.get_mut(&id) else { return };
        match view.pending.press(key) {
            Press::Move { motion, count } => {
                view.change = None;
                let lines = view.rows().saturating_sub(1);
                let (was, page) = (view.top, view.page);
                let most = view.most.unwrap_or(lines);
                let top = match (motion, count) {
                    // `50G`: the file's line, wherever it shows.
                    (vim::Motion::Top | vim::Motion::Bottom, Some(n)) => {
                        view.insets.shown(n.saturating_sub(1)).min(most)
                    }
                    _ => vim::moved(motion, count, view.top, most, view.page),
                };
                // The last row the text and its insets take.
                let end = |last: usize| (last as u32).saturating_add(view.insets.rows());
                let top = last.map_or(top, |last| top.min(end(last).max(view.top)));
                if top != view.top {
                    view.top = top;
                    effects.push(Effect::ViewerScroll { pane: id, top });
                }
                // The editor's caret goes as far as the view, and stays on show; vim's all of a page's
                // rows, though the view had fewer left to go.
                let (vim, far) = (view.vim.is_some(), 1 << 30);
                let by = match vim {
                    true => vim::moved(motion, count, far, u32::MAX, page) as i64 - far as i64,
                    false => top as i64 - was as i64,
                };
                if let Some((view, doc)) = self.view_doc(id)
                    && let Some(caret) = &view.caret
                {
                    // In vim not to the empty line after a final break, unless on it.
                    let on = doc.buffer.line_of(caret.head);
                    let lowest =
                        if vim { crate::vim_edit::last_line(&doc.buffer).max(on) } else { doc.buffer.lines() - 1 };
                    // Wrapped, by its lines' rows.
                    if !view.wraps.is_empty() {
                        let buffer = &doc.buffer;
                        let at = view.caret_row(buffer, caret.head) as i64;
                        let row = view.wraps.row(on, caret.head - buffer.line_start(on));
                        let end = view.caret_row(buffer, crate::vim_op::line_end(buffer, lowest));
                        let last = top.saturating_add(page.max(1) - 1).min(end).max(top);
                        let to = (at + by).clamp(top as i64, last as i64) as u32;
                        let mut follows = true;
                        let to = match view.insets.at(to) {
                            Shown::Line(line) | Shown::Fold { first: line, .. } => (line, 0),
                            Shown::Wrap { line, slice } => (line, slice + 1),
                            // In an inset, the nearest line on show the way it goes: over it, that one's last row.
                            Shown::Inset { .. } => {
                                let over = view.insets.row(to);
                                let foot = (over, view.wraps.more(over as usize));
                                let near = view.insets.line_near(to, [top, last], lowest as u32, by >= 0);
                                let on_show = view.insets.shown(over).saturating_add(foot.1) >= top;
                                match near.filter(|line| *line != over && (by >= 0 || !on_show)) {
                                    Some(line) => (line, 0),
                                    // Only an inset's words show: the caret waits over them.
                                    None => {
                                        follows = on_show;
                                        foot
                                    }
                                }
                            }
                        };
                        if (to.0 as usize, to.1) != (on, row) {
                            let goal = view.wraps.column(buffer, caret.head, caret.goal);
                            let head = view.wraps.at_column(buffer, to.0 as usize, to.1, goal);
                            let visual = view.vim.as_ref().is_some_and(|vim| vim.mode.visual());
                            let anchor = if visual { caret.anchor } else { head };
                            view.caret = Some(crate::caret::Caret::span(anchor, head, Some(goal)));
                        }
                        let to = follows.then(|| view.follow_caret(buffer, [0, 0])).flatten();
                        effects.extend(to.map(|top| Effect::ViewerScroll { pane: id, top }));
                        return self.cursors_paged(id, on);
                    }
                    // By rows on show; in an inset, the nearest line on show the way it goes.
                    let end = lowest as u32;
                    let rows = [top, (top + page.max(1) - 1).min(end.saturating_add(view.insets.rows()).max(top))];
                    let was_at = view.insets.shown(doc.buffer.line_of(caret.head) as u32);
                    let at = was_at as i64 + by;
                    let at = at.clamp(rows[0] as i64, rows[1] as i64) as u32;
                    let near = view.insets.line_near(at, rows, end, by >= 0);
                    // Only an inset's words show: the caret waits at the line over them.
                    let line = near.unwrap_or(view.insets.row(at)) as usize;
                    if line != doc.buffer.line_of(caret.head) {
                        let paged = caret.paged(&doc.buffer, line);
                        // Visual keeps its anchor: a page grows the selection.
                        view.caret = Some(match view.vim.as_ref().is_some_and(|vim| vim.mode.visual()) {
                            true => crate::caret::Caret::span(caret.anchor, paged.head, paged.goal),
                            false => paged,
                        });
                    }
                    // Paged onto the last line: the room under it on show too.
                    if near.is_some()
                        && let Some(top) = view.follow_to_end(line as u32, end, [0, 0])
                    {
                        effects.push(Effect::ViewerScroll { pane: id, top });
                    }
                    self.cursors_paged(id, on);
                }
            }
            Press::Unbound if key == "ctrl-g" => self.viewer_edit(Some(id), effects),
            // Esc with nothing typed: the marked lines are marked no more.
            Press::Unbound if key == "escape" => view.marked = None,
            Press::Pending | Press::Cleared | Press::Unbound => {}
        }
    }

    /// `]c` or `[c` in diff `id`: the next or previous change, `CONTEXT` rows below the top. At the last
    /// that way, the next file is named (`viewer_past`); again, its first change (`[c`: its last).
    fn change_step(&mut self, id: PaneId, forward: bool, effects: &mut Vec<Effect>) {
        let Some(view) = self.viewers.get_mut(&id) else { return };
        // No line changed (a rename, a picture): on to the next file.
        let hunks: &[u32] = match &view.read {
            Read::Reading => return,
            Read::Diff { hunks, .. } => hunks,
            _ => &[],
        };
        // From the change it is at, else its caret on show, else from the top.
        let at = match view.change_shown().or(view.caret_shown()) {
            Some(at) => crate::review::step(hunks, at, forward),
            None if forward => hunks.iter().copied().find(|at| *at >= view.insets.row(view.top)),
            None => crate::review::step(hunks, view.insets.row(view.top), false),
        };
        if let Some(at) = at {
            effects.extend(view.change_at(at).map(|top| Effect::ViewerScroll { pane: id, top }));
            return;
        }
        let again = view.past == Some(forward);
        view.past = None;
        if self.review_next(id, forward).is_none() {
            return;
        }
        if !again {
            if let Some(view) = self.viewers.get_mut(&id) {
                view.past = Some(forward);
            }
            return;
        }
        let Some(list) = self.review_of(id) else { return };
        self.review_step(list, forward, effects);
        if let Some(view) = self.focused.and_then(|id| self.viewers.get_mut(&id)).filter(|view| view.diff) {
            view.start_last = !forward;
        }
    }

    /// Diff `id` at its change `n`, from 0: a click on its mark.
    pub(super) fn diff_change(&mut self, id: PaneId, n: usize, effects: &mut Vec<Effect>) {
        let Some(view) = self.viewers.get_mut(&id) else { return };
        let Read::Diff { hunks, .. } = &view.read else { return };
        let Some(at) = hunks.get(n).copied() else { return };
        effects.extend(view.change_at(at).map(|top| Effect::ViewerScroll { pane: id, top }));
    }

    /// The review list that opened diff `id`, its cursor on the file shown.
    fn review_of(&mut self, id: PaneId) -> Option<PaneId> {
        let (list, shown) = self.review_shown(id)?;
        let review = self.reviews.get_mut(&list)?;
        if shown.is_some() {
            review.selected = shown;
        }
        Some(list)
    }

    /// The file after the one diff `id` shows in its review list, or before it, wherever the list's cursor is.
    fn review_next(&self, id: PaneId, forward: bool) -> Option<crate::review::Pick> {
        let (list, shown) = self.review_shown(id)?;
        let review = self.reviews.get(&list)?;
        review.step_from(shown.as_ref().or(review.selected.as_ref()), forward, true)
    }

    /// The review list that opened diff `id`, and the file of it shown, if it is one.
    pub(super) fn review_shown(&self, id: PaneId) -> Option<(PaneId, Option<crate::review::Pick>)> {
        let view = self.viewers.get(&id)?;
        let list = view.opener.filter(|opener| self.reviews.contains_key(opener))?;
        if view.is_brief() {
            return Some((list, Some(crate::review::Pick::Brief)));
        }
        let rel = match (&self.pane(id)?.kind, &view.base) {
            (Kind::File { path }, Some(base)) => path.strip_prefix(base.root.trim_end_matches('/')),
            _ => None,
        };
        let rel = rel.map(|rel| rel.trim_start_matches('/').to_string());
        let files = self.reviews.get(&list)?.files();
        let shown = rel.filter(|rel| files.iter().any(|file| file.path == *rel));
        Some((list, shown.map(crate::review::Pick::File)))
    }

    /// Past its last change the focused diff goes on to this file, by `]c` (`true`) or `[c` again.
    pub fn viewer_past(&self) -> Option<(bool, String)> {
        let id = self.keyboard_viewer()?;
        let forward = self.viewer(id)?.past?;
        match self.review_next(id, forward)? {
            crate::review::Pick::File(path) => Some((forward, path)),
            crate::review::Pick::Brief => Some((forward, crate::review::BRIEF_NAME.into())),
            crate::review::Pick::Generated => None,
        }
    }

    /// Diffs leave out changes of white space only (`editor.ignore_whitespace`, `gw`).
    pub fn whitespace_ignored(&self) -> bool {
        self.whitespace_turned.unwrap_or(self.ignore_whitespace)
    }

    /// `gw`: every diff with changes of white space only, or without, until turned again.
    fn whitespace_turn(&mut self, effects: &mut Vec<Effect>) {
        self.whitespace_turned = Some(!self.whitespace_ignored());
        self.diffs_again(effects);
    }

    /// The setting as read: changed, it is what every diff does now.
    pub(super) fn whitespace_set(&mut self, ignored: bool, effects: &mut Vec<Effect>) {
        if self.ignore_whitespace == ignored {
            return;
        }
        let was = self.whitespace_ignored();
        (self.ignore_whitespace, self.whitespace_turned) = (ignored, None);
        if was != ignored {
            self.diffs_again(effects);
        }
    }

    /// Every diff read again, its selection ended; one with a comment being typed stays as it is.
    fn diffs_again(&mut self, effects: &mut Vec<Effect>) {
        let typed = |pane| self.typed_comment(pane).is_some();
        let panes: Vec<PaneId> =
            self.viewers.iter().filter(|(pane, view)| view.diff && !typed(**pane)).map(|(pane, _)| *pane).collect();
        for pane in panes {
            if let Some(view) = self.viewers.get_mut(&pane) {
                (view.select, view.delete, view.pending) = (None, false, vim::Keys::default());
            }
            // The rail reads its own again: what it is to read says how.
            if pane != super::rail_review::RAIL {
                effects.push(Effect::DiffAgain { pane });
            }
        }
    }

    /// The shell drew viewer `pane`: where it is, and how far it goes.
    pub(super) fn viewer_scrolled(&mut self, pane: PaneId, top: u32, most: u32, page: u32, effects: &mut Vec<Effect>) {
        let (typed, on) = (self.typed_comment(pane).map(|typed| typed.id), self.viewer_on(pane));
        let [lead, _] = self.viewer_clear(pane);
        let Some(view) = self.viewers.get_mut(&pane) else { return };
        if view.top != top.min(most) {
            view.past = None;
        }
        (view.top, view.most, view.page) = (top.min(most), Some(most), page);
        // Turned by Edit or Preview: as far down as it was, the caret on the first line on show.
        if let Some((part, put)) = view.turned.take()
            && view.caret.as_ref().is_none_or(|caret| caret.head == put && caret.anchor == put)
        {
            view.top = ((part * most as f32).round() as u32).min(most);
            let line = view.insets.row(view.top) as usize;
            let doc = view.file.as_ref().and_then(|file| self.buffers.get(file));
            if let (Some(caret), Some(doc)) = (view.caret.as_mut(), doc) {
                *caret = crate::caret::Caret::at(doc.buffer.line_start(line.min(doc.buffer.lines() - 1)));
            }
            effects.push(Effect::ViewerScroll { pane, top: view.top });
        }
        // A comment just kept, its inset laid out: its words on show, the view moving as little as
        // it can; one taller than the view, from its line, the caret on show; typed in, its field.
        let reveal = view.reveal;
        let Some([first, last]) = reveal.and_then(|id| view.insets.span(id)) else { return };
        if last >= most.saturating_add(page) {
            return;
        }
        view.reveal = None;
        let caret = on.filter(|_| view.caret.is_some()).map(|row| view.insets.shown(row).saturating_sub(lead));
        let from = if typed == reveal { u32::MAX } else { caret.map_or(first - 1, |row| row.min(first - 1)) };
        let to = (last + 1).saturating_sub(view.clear()).min(from).min(most);
        if to > view.top {
            view.top = to;
            effects.push(Effect::ViewerScroll { pane, top: to });
        }
    }

    /// What opens between viewer `pane`'s lines now, as the shell measured it: what is at the
    /// top stays there.
    pub(super) fn viewer_insets(&mut self, pane: PaneId, insets: Vec<Inset>) {
        let typed = self.typed_comment(pane).map(|typed| typed.id);
        let Some(view) = self.viewers.get_mut(&pane) else { return };
        let was = view.insets.rows();
        view.reopen(view.opened(insets));
        // Typed in, its field grew: still on show.
        if view.insets.rows() > was && typed.is_some_and(|id| view.insets.span(id).is_some()) {
            view.reveal = typed;
        }
    }

    /// The lines too long for viewer `pane`, as the shell broke them; `size`: the editor on a message's
    /// `most` and `page` with them. The caret stays on show where it was, or comes there: its text was
    /// edited, or a message just opened.
    pub(super) fn viewer_wraps(
        &mut self,
        pane: PaneId,
        wraps: Vec<Wrap>,
        size: Option<[u32; 2]>,
        edited: bool,
        effects: &mut Vec<Effect>,
    ) {
        let clear = self.viewer_clear(pane);
        // An edit is where the keys are: another view on the file stays where it is.
        let typed = self.keyboard_viewer() == Some(pane);
        if self.viewer(pane).is_some_and(|view| view.diff) {
            return self.diff_wraps(pane, wraps, effects);
        }
        let Some((view, doc)) = self.view_doc(pane) else { return };
        let (was, shown) = (view.top, view.top..view.top.saturating_add(view.page));
        let on = view.caret.as_ref().is_some_and(|caret| shown.contains(&view.caret_row(&doc.buffer, caret.head)));
        let follows = if edited { typed } else { on } || (view.page == 0 && size.is_some());
        view.rewrap(wraps);
        if let Some([most, page]) = size {
            (view.most, view.page, view.top) = (Some(most), page, view.top.min(most));
        }
        if follows {
            view.follow_caret(&doc.buffer, clear);
        }
        if view.top != was {
            effects.push(Effect::ViewerScroll { pane, top: view.top });
            self.hover_follows(pane);
        }
    }

    /// As `viewer_wraps`, of a diff: the change gone to stays where it shows, else what is at the top.
    fn diff_wraps(&mut self, pane: PaneId, wraps: Vec<Wrap>, effects: &mut Vec<Effect>) {
        let diff = |view: &&mut Viewer| matches!(view.read, Read::Diff { .. });
        let Some(view) = self.viewers.get_mut(&pane).filter(diff) else { return };
        let (was, before, page) = (view.top, view.insets.clone(), view.page.max(viewer::CONTEXT));
        // Just opened, its page is not known: it is led by the lines above it.
        let on_show = |top: u32, row: u32| (top..=top.saturating_add(page)).contains(&row);
        let change = view.change.filter(|at| on_show(was, before.shown(*at)));
        view.rewrap(wraps);
        // The file's first line stays at the top while the change is still on show.
        if let Some(at) = change.filter(|at| was > 0 || !on_show(0, view.insets.shown(*at))) {
            let top = before.holding(&view.insets, at, was);
            view.top = view.most.map_or(top, |most| top.min(most));
        }
        if view.top != was {
            effects.push(Effect::ViewerScroll { pane, top: view.top });
        }
    }

    /// ⌥Z: every file and diff with its long lines wrapped, or not, until turned again.
    fn wrap_turn(&mut self, pane: PaneId) {
        self.wrap_turned = Some(self.viewer_columns(pane).is_none());
    }

    /// The setting as read: changed, it is what every view does now.
    pub(super) fn wrap_set(&mut self, wrap: crate::settings::SoftWrap) {
        if self.wrap != wrap {
            (self.wrap, self.wrap_turned) = (wrap, None);
        }
    }

    /// ⌥Z is viewer `pane`'s: its lines are drawn as rows, not a message's (those always wrap).
    fn wrap_turns(&self, pane: PaneId, key: &str) -> bool {
        let own = pane == super::editor::DRAFT || pane == super::rail_review::RAIL;
        key == "alt-z" && !own && self.viewer(pane).is_some_and(Viewer::selectable)
    }

    /// A comment's field was typed in: on show again, had the view been scrolled off it.
    pub(super) fn comment_typed(&mut self, effects: &mut Vec<Effect>) {
        let Some(MarkInput::Comment { pane, .. }) = self.mark_input else { return };
        let Some(typed) = self.typed_comment(pane) else { return };
        let Some(view) = self.viewers.get_mut(&pane) else { return };
        let Some([first, last]) = view.insets.span(typed.id) else { return };
        let low = (last + 1).saturating_sub(view.clear());
        // The field and who sees it are its last rows.
        let to = if view.top < low {
            low
        } else if last < view.top + 2 {
            low.max(first - 1)
        } else {
            return;
        };
        let to = view.most.map_or(to, |most| to.min(most));
        if to != view.top {
            view.top = to;
            effects.push(Effect::ViewerScroll { pane, top: to });
        }
    }

    /// What the shell read of `path`, if viewer `pane` still shows it.
    pub(super) fn viewer_read(&mut self, pane: PaneId, path: &str, read: Read) {
        let shows = self.pane(pane).is_some_and(|open| open.kind == Kind::File { path: path.to_string() });
        // A diff view takes a diff's reads, a file's view a file's; either, why there is none.
        let fits = |view: &&mut Viewer| match read {
            Read::Diff { .. } | Read::NoChange => view.diff,
            Read::Shown { .. } | Read::Picture { .. } | Read::TooManyPixels { .. } | Read::Broken => !view.diff,
            _ => true,
        };
        // Unsaved text over a file now gone or not text: kept, and asked.
        if shows && self.viewer_lost(pane, &read) {
            return;
        }
        if let Some(view) = self.viewers.get_mut(&pane).filter(|view| shows && fits(view)) {
            if let Read::Shown { lines } = read {
                view.marked = view.marked.and_then(|at| at.within(lines));
            }
            // Read again as anything else (another size, no picture): fitted again.
            if view.read != read {
                (view.zoom, view.pan) = (None, [0., 0.]);
            }
            // Read again, the user may have scrolled on.
            view.landing.take_if(|landing| landing.at.is_some());
            // A diff's rows become the file's lines (no line changed now), or back: from the top.
            let (was, fresh) = view.take_read(read);
            // Of a diff read again they stay until the shell breaks its rows anew, in this update: what is at
            // the top is found by them.
            if view.diff && (fresh || !matches!(view.read, Read::Diff { .. })) {
                view.rewrap(Vec::new());
            }
            if fresh {
                view.top = 0;
            }
            // Just opened, it folds at once: nothing moves.
            if fresh {
                view.insets = view.insets.clone().folding(view.folds_asked());
            }
            // A diff opens at the change asked for, or the half of a move; else its first change.
            let last = std::mem::take(&mut view.start_last).then_some(u32::MAX);
            let start = view.start_hunk.take().or(last);
            let half = view.start_move.take();
            if let Read::Diff { hunks, moved, .. } = &view.read {
                // Read again, the change gone to is by its place among as many; else none.
                let was = match &was {
                    Read::Diff { hunks: was, .. } if was.len() == hunks.len() => was.as_slice(),
                    _ => &[],
                };
                let place = view.change.and_then(|at| was.iter().position(|was| *was == at));
                view.change = place.map(|n| hunks[n]);
                let half = half.and_then(|of| moved.iter().find(|half| (half.line, half.away) == of));
                let start = start.or(fresh.then_some(0)).map(|n| (n as usize).min(hunks.len().saturating_sub(1)));
                let start = half.map(|half| half.rows[0]).or_else(|| hunks.get(start?).copied());
                if let Some(at) = start {
                    view.change = Some(at);
                    // How far the rows before went says nothing of these: the next draw does.
                    view.most = None;
                    view.lead(at);
                }
            } else {
                view.change = None;
            }
            view.before = matches!(view.read, Read::Diff { gone, .. } if view.side.unwrap_or(gone));
            view.again = false;
            self.review_reseen(pane);
        }
    }

    /// Diff `pane`'s page: the file as it was (`before`), or as it is.
    pub(super) fn diff_side(&mut self, pane: PaneId, before: bool) {
        self.hover_leaves(pane);
        if let Some(view) = self.viewers.get_mut(&pane).filter(|view| matches!(view.read, Read::Diff { .. })) {
            (view.side, view.before) = (Some(before), before);
        }
    }

    /// To the other half of diff `pane`'s moved block at row `at` (or the next one there): in this
    /// file, or in its own diff, from the same base, in this pane.
    pub(super) fn moved_go(&mut self, pane: PaneId, at: u32, effects: &mut Vec<Effect>) {
        let Some(view) = self.viewers.get(&pane) else { return };
        let Some(half) = view.moved_near(at).map(|n| view.moved()[n].clone()) else { return };
        let to = (half.to, !half.away);
        let Some(path) = half.file.clone() else {
            let other = view.moved().iter().find(|other| (other.line, other.away) == to);
            if let Some(row) = other.map(|other| other.rows[0]) {
                self.row_go(pane, row, effects);
            }
            return;
        };
        if !viewer::sound(&path) {
            return;
        }
        if pane == super::rail_review::RAIL {
            return self.rail_moved(&path, half.from, to);
        }
        let id = self.diff_turn(pane, path, half.from, effects);
        if let Some(view) = id.and_then(|id| self.viewers.get_mut(&id)).filter(|view| view.diff) {
            view.start_move = Some(to);
        }
    }

    /// The diff of file `path` (`from`: its own rename's old path) from the same base as diff `pane`'s, in its place.
    pub(super) fn diff_turn(
        &mut self,
        pane: PaneId,
        path: String,
        from: Option<String>,
        effects: &mut Vec<Effect>,
    ) -> Option<PaneId> {
        // Of a review's list: as picked there, its cursor on the file.
        let list = self.review_shown(pane).map(|(list, _)| list);
        let listed = list.and_then(|list| {
            let from = self.viewers.get(&pane)?.base.as_ref()?;
            let rel = path.strip_prefix(from.root.trim_end_matches('/'))?.strip_prefix('/')?;
            let review = self.reviews.get(&list)?;
            // A diff of another change (a staged one) is not one of the list's.
            let crate::review::Listing::Read { base, .. } = &review.change.listing else { return None };
            if *base != from.base {
                return None;
            }
            review.files().iter().any(|file| file.path == rel).then(|| (list, rel.to_string()))
        });
        match listed {
            Some((list, rel)) => {
                self.review_pick(list, &rel, effects);
                self.focused
            }
            None => {
                let view = self.viewers.get_mut(&pane)?;
                // The other file's own rename, never this one's.
                let base = view.base.clone().map(|base| crate::review::Base { from, ..base });
                *view = Viewer::diff(&path, view.opener, base);
                self.marks.forget_pane(pane);
                if let Some(open) = self.panes.iter_mut().find(|open| open.id == pane) {
                    open.kind = Kind::File { path };
                }
                effects.push(Effect::ViewFile { pane });
                Some(pane)
            }
        }
    }

    /// The other half `go` goes to from the focused diff's moved block: its file, or its line here.
    pub fn viewer_moved(&self) -> Option<(Option<&str>, u32)> {
        let view = self.viewer(self.keyboard_viewer()?)?;
        let half = &view.moved()[view.moved_at(view.change_shown()?)?];
        Some((half.file.as_deref(), half.to))
    }

    /// Diff `pane`'s unchanged stretch or moved block at row `at`, folded or open again; `None`: every
    /// stretch.
    pub(super) fn diff_fold(&mut self, pane: PaneId, at: Option<u32>) {
        let Some(view) = self.viewers.get_mut(&pane) else { return };
        let Some(at) = at else {
            let all = !view.only_changes();
            return self.diff_folds(pane, all);
        };
        if view.fold_at(at) {
            view.hold = Some(at);
        }
    }

    /// `za` with no thread there: the moved block at `at`, else the unchanged stretch there or the next.
    pub(super) fn diff_fold_near(&mut self, pane: PaneId, at: u32) {
        let Some(view) = self.viewers.get_mut(&pane) else { return };
        if let Some(n) = view.moved_at(at) {
            viewer::turn(&mut view.moved_folded, n);
            view.hold = Some(view.moved()[n].rows[0]);
            return;
        }
        let Some(n) = view.stretches().iter().position(|[_, last]| at <= *last) else { return };
        viewer::turn(&mut view.folded, n);
        // Maybe off show: what is on show stays instead.
        view.hold = None;
    }

    /// Every unchanged stretch of diff `pane` folded, and its moved blocks as at first; or all open.
    pub(super) fn diff_folds(&mut self, pane: PaneId, fold: bool) {
        if let Some(view) = self.viewers.get_mut(&pane) {
            view.folded = (0..view.stretches().len()).filter(|_| fold).collect();
            view.moved_folded = if fold { view.moved_at_first() } else { Default::default() };
        }
    }

    /// After every step: each diff's folds as its rows show them, all but a comment's rows, what is
    /// held staying where it is.
    pub(super) fn settle_folds(&mut self, effects: &mut Vec<Effect>) {
        let folds = |view: &Viewer| view.folds_any() || !view.insets.folds().is_empty();
        let panes: Vec<PaneId> = self.viewers.iter().filter(|(_, view)| folds(view)).map(|(id, _)| *id).collect();
        for pane in panes {
            let mut shows: Vec<[u32; 2]> = self.drawn_comments(pane).iter().map(|c| c.rows).collect();
            shows.extend(self.typed_comment(pane).map(|typed| typed.rows));
            let Some(view) = self.viewers.get_mut(&pane) else { continue };
            // An inset not yet gone keeps its row, or the lines around it would open until it is.
            shows.extend((0..).map_while(|n| view.insets.get(n)).map(|inset| [inset.after; 2]));
            shows.sort_unstable();
            let mut pieces = Vec::new();
            for &[mut first, last] in &view.folds_asked() {
                for [from, to] in shows.iter().filter(|[from, _]| *from <= last) {
                    pieces.extend(from.checked_sub(1).filter(|end| *end > first).map(|end| [first, end]));
                    first = first.max(to + 1);
                }
                pieces.extend((first < last).then_some([first, last]));
            }
            let (held, next) = (view.hold.take().unwrap_or(view.here()), view.insets.clone().folding(pieces));
            if next == view.insets {
                continue;
            }
            let less = view.insets.less();
            view.most = view.most.map(|most| most.saturating_add(less).saturating_sub(next.less()));
            view.top = view.insets.holding(&next, held, view.top);
            view.top = view.most.map_or(view.top, |most| view.top.min(most));
            let was = std::mem::replace(&mut view.insets, next);
            effects.push(Effect::DiffFolded { pane, was, held });
        }
    }

    /// The picture in viewer `pane` (default: the focused pane) zoomed by `step` from its fit;
    /// fitted again, it is centred.
    pub(super) fn viewer_zoom(&mut self, pane: Option<PaneId>, step: viewer::ZoomStep, fit: f32) {
        let Some(view) = pane.or(self.focused).and_then(|id| self.viewers.get_mut(&id)) else { return };
        if !matches!(view.read, Read::Picture { .. }) {
            return;
        }
        let (was, zoom) = (view.zoom.unwrap_or(fit), viewer::zoomed(view.zoom, fit, step));
        // About the pane's centre: the point there stays there.
        let by = zoom.map_or(0., |zoom| zoom / was);
        let by = if by.is_finite() { by } else { 0. };
        view.pan = view.pan.map(|at| (at * by).clamp(-viewer::MAX_PAN, viewer::MAX_PAN));
        view.zoom = zoom;
    }

    /// A zoomed picture moved by `by` points. Fitted, it stays centred; never further than
    /// `viewer::MAX_PAN` either way (the shell keeps it on screen as it draws).
    pub(super) fn viewer_pan(&mut self, pane: PaneId, by: [f32; 2]) {
        let Some(view) = self.viewers.get_mut(&pane).filter(|view| view.zoom.is_some()) else { return };
        if by.iter().all(|d| d.is_finite()) {
            let moved = |at: f32, d: f32| (at + d).clamp(-viewer::MAX_PAN, viewer::MAX_PAN);
            view.pan = [moved(view.pan[0], by[0]), moved(view.pan[1], by[1])];
        }
    }

    /// An animation's play or pause (default: the focused pane's).
    pub(super) fn viewer_play(&mut self, pane: Option<PaneId>, play: bool) {
        let Some(view) = pane.or(self.focused).and_then(|id| self.viewers.get_mut(&id)) else { return };
        if matches!(view.read, Read::Picture { frames, .. } if frames > 1) {
            view.playing = Some(play);
        }
    }

    /// ⌃G or Edit: drawn markdown turns to its source, in its place, and back (Preview; the user's
    /// alone). A diff's after opens beside it, to type into. A file no viewer takes: the user's editor
    /// on it, in a terminal beside. Another typed into in place: nothing.
    /// Open to type into already in its tab, or unsaved anywhere: that viewer has the keyboard.
    pub(super) fn viewer_edit(&mut self, pane: Option<PaneId>, effects: &mut Vec<Effect>) {
        let Some(id) = pane.or(self.focused) else { return };
        if self.by_user && self.factory_at(id).is_some() {
            // Text not saved stays on show: the city is of the file.
            if self.factory_shown(id).is_some() {
                self.factory_text(id);
            } else if self.viewer_preview_shown(id)
                && let Some(canvas) = self.factory_canvas_mut(id)
            {
                canvas.text = false;
            }
            return self.focus(id, effects);
        }
        if self.by_user && self.viewer_preview_shown(id) {
            self.viewer_turn(id, Shows::Markdown, effects);
            return self.focus(id, effects);
        }
        if !self.viewer_edit_shown(id) {
            return;
        }
        let text = |view: &Viewer| matches!(view.read, Read::Reading | Read::Shown { .. });
        if self.viewers.get(&id).is_some_and(|view| view.drawn() && text(view)) {
            self.viewer_turn(id, Shows::Code, effects);
            return self.focus(id, effects);
        }
        let Some(Kind::File { path }) = self.pane(id).map(|pane| pane.kind.clone()) else { return };
        let beside = self.viewers.get(&id).is_some_and(|view| view.diff);
        let tab = self.tab_of(id);
        let there = self.viewers.iter().filter(|(on, view)| **on != id && super::caret::typed_in_place(view));
        let there = there.map(|(on, _)| *on).filter(|&on| {
            let of_it = self.pane(on).is_some_and(|pane| pane.kind == Kind::File { path: path.clone() });
            of_it && (self.viewer_unsaved(on) || (beside && self.tab_of(on) == tab))
        });
        if let Some(on) = there.min_by_key(|&on| self.tab_of(on) != tab) {
            return self.focus(on, effects);
        }
        if beside {
            self.show_tab_of(id, effects);
            let after = self.open(Kind::File { path: path.clone() }, Axis::Right, Some(id), effects);
            self.viewers.insert(after, Viewer::at(&path, None, None));
            return effects.push(Effect::ViewFile { pane: after });
        }
        self.show_tab_of(id, effects);
        let terminal = self.open(Kind::Terminal, Axis::Right, Some(id), effects);
        effects.push(Effect::EditFile { pane: terminal, path });
    }

    /// Viewer `id` of a markdown file shows it as `shows`, read again as far down as it was. The
    /// text typed and its undo stay.
    pub(super) fn viewer_turn(&mut self, id: PaneId, shows: Shows, effects: &mut Vec<Effect>) {
        let Some(Kind::File { path }) = self.pane(id).map(|pane| pane.kind.clone()) else { return };
        let Some(view) = self.viewers.get_mut(&id) else { return };
        let down = view.most.filter(|most| *most > 0).map(|most| view.top as f32 / most as f32);
        let page = view.page as usize;
        let mut next = Viewer { shows, ..Viewer::new(&path, 0, view.opener) };
        (next.routine, next.file) = (view.routine.take(), view.file.take());
        // Its text is here: typed in at once.
        if let Some(doc) = next.file.as_ref().and_then(|file| self.buffers.get(file)) {
            next.read = Read::Shown { lines: super::editing::counted(&doc.buffer) };
            // About where it will be laid out: a key before then types there.
            let line = down.unwrap_or(0.) * doc.buffer.lines().saturating_sub(page) as f32;
            let at = doc.buffer.line_start((line as usize).min(doc.buffer.lines() - 1));
            next.caret = (shows == Shows::Code).then(|| crate::caret::Caret::at(at));
        }
        next.turned = down.map(|down| (down, next.caret.as_ref().map_or(0, |caret| caret.head)));
        *view = next;
        effects.push(Effect::ViewFile { pane: id });
    }

    /// After every step: one view for each viewer pane, read when it is new (a restored or
    /// split one); none for another pane. An opener that closed opens none; a count typed in a
    /// viewer that lost the keyboard is dropped.
    pub(super) fn settle_viewers(&mut self, effects: &mut Vec<Effect>) {
        let files: Vec<(PaneId, String)> = self
            .panes
            .iter()
            .filter_map(|pane| match &pane.kind {
                Kind::File { path } => Some((pane.id, path.clone())),
                _ => None,
            })
            .collect();
        let editing = self.editing.is_some();
        let rail = self.side_rail.reading.pane.is_some();
        let own = |id| editing && id == super::editor::DRAFT || rail && id == super::rail_review::RAIL;
        let kept = |id: PaneId| own(id) || files.iter().any(|(file, _)| *file == id);
        self.viewers.retain(|id, _| kept(*id));
        self.factories.canvases.retain(|id, _| kept(*id));
        for (id, path) in &files {
            if !self.viewers.contains_key(id) {
                self.viewers.insert(*id, Viewer::new(path, 0, None));
                effects.push(Effect::ViewFile { pane: *id });
            }
        }
        let (keyboard, panes) = (self.keyboard_viewer(), self.panes.iter().map(|pane| pane.id).collect::<Vec<_>>());
        for (id, view) in &mut self.viewers {
            view.opener = view.opener.filter(|opener| panes.contains(opener));
            if keyboard != Some(*id) {
                view.drop_typed();
            }
        }
        self.settle_ideas(effects);
        self.settle_carets();
        self.settle_diff_carets();
        self.settle_vim();
        self.settle_cursors();
    }

    /// A restored viewer: its file, at its line, read again; `source`: markdown's, not drawn.
    pub(crate) fn restore_viewer(
        &mut self,
        pane: PaneId,
        path: &str,
        top: u32,
        source: bool,
        effects: &mut Vec<Effect>,
    ) {
        if let Some(open) = self.panes.iter_mut().find(|open| open.id == pane) {
            open.kind = Kind::File { path: path.to_string() };
            let mut view = Viewer::new(path, top, None);
            if !source {
                view.shows = viewer::shows(path);
            }
            self.viewers.insert(pane, view);
            effects.push(Effect::Opened(pane));
            effects.push(Effect::ViewFile { pane });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::insets::Insets;
    use crate::model::{Action, Origin};
    use crate::viewer::Shows;
    use crate::viewer::ZoomStep;

    const DOC: &str = "/w/app/README.md";

    fn open(m: &mut Model, path: &str, beside: Option<PaneId>, reuse: bool) -> Vec<Effect> {
        m.update(Action::OpenFile {
            path: path.into(),
            axis: Axis::Right,
            beside,
            reuse,
            at: None,
            owner: None,
            tab: false,
        })
    }

    fn file(m: &Model, pane: PaneId) -> Option<String> {
        match &m.pane(pane)?.kind {
            Kind::File { path } => Some(path.clone()),
            _ => None,
        }
    }

    fn read(m: &mut Model, pane: PaneId, path: &str, lines: u32) {
        m.update(Action::ViewerRead { pane, path: path.into(), read: Read::Shown { lines } }.sent_by(Origin::System));
    }

    fn keys(m: &mut Model, keys: &[&str]) -> Vec<Effect> {
        keys.iter().flat_map(|key| m.update(Action::ViewerKey { key: key.to_string() })).collect()
    }

    #[test]
    fn a_file_opens_in_a_viewer_as_its_name_says() {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let effects = open(&mut m, DOC, None, false);
        let id = m.focused.unwrap_or_default();
        assert_eq!((file(&m, id).as_deref(), m.panes.len()), (Some(DOC), 2));
        assert!(effects.contains(&Effect::Opened(id)) && effects.contains(&Effect::ViewFile { pane: id }));
        assert_eq!(m.viewer(id).map(|v| (v.shows, v.top, v.read.clone())), Some((Shows::Code, 0, Read::Reading)));
        open(&mut m, "/w/app/shot.png", None, false);
        assert_eq!(m.focused.and_then(|id| m.viewer(id)).map(|v| v.shows), Some(Shows::Image));
        // Only an absolute path, and only beside a pane that is there.
        let refused = open(&mut m, "README.md", None, false);
        assert_eq!((refused, m.panes.len()), (vec![Effect::Notice { text: NOT_SOUND.into() }], 3));
        assert_eq!((open(&mut m, DOC, Some(99), false), m.panes.len()), (vec![], 3));
    }

    /// The explorer's rule: a pane's next file goes to the viewer it opened, in its tab, and the
    /// keyboard stays on it. Another pane's viewer, or one moved to another tab, is not reused.
    #[test]
    fn the_viewer_beside_is_reused_by_the_pane_that_opened_it() {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let opener = m.focused.unwrap_or_default();
        open(&mut m, DOC, Some(opener), true);
        let viewer = m.panes.last().map(|pane| pane.id).unwrap_or_default();
        assert_eq!(
            (m.focused, m.panes.len(), m.viewer(viewer).and_then(|v| v.opener)),
            (Some(opener), 2, Some(opener))
        );
        m.update(Action::ViewerScrolled { pane: viewer, top: 30, most: 90, page: 20 }.sent_by(Origin::System));
        let effects = open(&mut m, "/w/app/src/main.rs", Some(opener), true);
        assert_eq!((m.panes.len(), file(&m, viewer).as_deref()), (2, Some("/w/app/src/main.rs")));
        assert_eq!(
            (effects, m.viewer(viewer).map(|v| (v.top, v.shows))),
            (vec![Effect::ViewFile { pane: viewer }], Some((0, Shows::Code)))
        );
        // The same file again changes nothing.
        assert_eq!(open(&mut m, "/w/app/src/main.rs", Some(opener), true), vec![]);
        // Without `reuse`, or from another pane: a viewer of its own.
        open(&mut m, DOC, Some(opener), false);
        assert_eq!(m.panes.len(), 3);
        m.update(Action::MovePane { pane: Some(viewer), tab: 9 });
        m.update(Action::NewTab);
        m.update(Action::MovePane { pane: Some(viewer), tab: 1 });
        open(&mut m, DOC, Some(opener), true);
        assert_eq!(m.panes.len(), 4, "the viewer it opened is in another tab now");
        // Its opener closed: the viewer is no one's to reuse.
        m.update(Action::Close { pane: Some(opener) });
        assert!(m.viewers.values().all(|v| v.opener.is_none()));
    }

    /// A viewer opened to be reused leaves the drawer its conversation and keyboard, also when its
    /// opener is another conversation's pane (Esc still answers the card it shows).
    #[test]
    fn a_viewer_opened_to_be_reused_leaves_the_drawer_its_keyboard() {
        use crate::talk::{Subject, Talk};
        let mut m = Model::default();
        let (task, other) = (Subject::Task(1), Subject::Task(2));
        for opener in [Kind::Terminal, Kind::Conversation { subject: other.clone() }] {
            m.update(Action::Open { kind: opener, axis: Axis::Right, beside: None });
            let from = m.focused.unwrap_or_default();
            m.talk = Some(Talk { task: task.clone(), open: true, keys: true });
            // The open alone: the drawer's own settling (its space, its agent) is not this rule's.
            m.open_file(format!("/w/app/{from}.png"), Axis::Right, None, true, None, false, &mut Vec::new());
            let talk = m.talk.as_ref().map(|t| (t.task.clone(), t.keys));
            assert_eq!((m.focused, talk), (Some(from), Some((task.clone(), true))));
            assert_eq!(m.viewers.values().filter(|v| v.opener == Some(from)).count(), 1);
        }
        // The keyboard in the drawer with no pane focused: the new viewer is focused, the drawer keeps it.
        m.focused = None;
        m.talk = Some(Talk { task: task.clone(), open: true, keys: true });
        m.open_file("/w/app/lone.png".into(), Axis::Right, None, true, None, false, &mut Vec::new());
        assert_eq!(m.talk.as_ref().map(|t| (t.task.clone(), t.keys)), Some((task, true)));
    }

    #[test]
    fn keys_move_the_view_by_a_count_and_the_status_bar_shows_it_typed() {
        let mut m = Model::default();
        open(&mut m, "/w/app/src/main.rs", None, false);
        let id = m.focused.unwrap_or_default();
        read(&mut m, id, "/w/app/src/main.rs", 200);
        assert_eq!(keys(&mut m, &["1", "0"]), vec![]);
        assert_eq!(m.viewer_pending().as_deref(), Some("10"));
        assert_eq!(keys(&mut m, &["j"]), vec![Effect::ViewerScroll { pane: id, top: 10 }]);
        assert_eq!(m.viewer_pending(), None);
        // Until the shell has laid it out, the last line is as far as it goes.
        keys(&mut m, &["G"]);
        assert_eq!(m.viewer(id).map(|v| v.top), Some(199));
        m.update(Action::ViewerScrolled { pane: id, top: 199, most: 160, page: 40 }.sent_by(Origin::System));
        assert_eq!(m.viewer(id).map(|v| v.top), Some(160), "laid out, it is no further than it goes");
        assert_eq!(keys(&mut m, &["3", "G"]), vec![Effect::ViewerScroll { pane: id, top: 2 }]);
        assert_eq!(keys(&mut m, &["ctrl-d"]), vec![Effect::ViewerScroll { pane: id, top: 22 }]);
        assert_eq!(keys(&mut m, &["g", "g"]), vec![Effect::ViewerScroll { pane: id, top: 0 }]);
        // Esc takes a count back; a count left typed goes when the viewer loses the keyboard.
        keys(&mut m, &["5", "escape", "j"]);
        assert_eq!(m.viewer(id).map(|v| v.top), Some(1));
        keys(&mut m, &["4"]);
        m.update(Action::Split { axis: Axis::Down, kind: Kind::Terminal });
        assert_eq!(m.viewer(id).and_then(|v| v.pending.pending()), None);
    }

    fn open_at(m: &mut Model, path: &str, beside: Option<PaneId>, reuse: bool, at: (u32, u32)) -> Vec<Effect> {
        let at = Some(Lines { first: at.0, last: at.1 });
        m.update(Action::OpenFile { path: path.into(), axis: Axis::Right, beside, reuse, at, owner: None, tab: false })
    }

    fn marked(m: &Model, pane: PaneId) -> Option<(u32, u32)> {
        m.viewer(pane)?.marked.map(|at| (at.first, at.last))
    }

    /// Evidence's rule: a file opened at lines shows them marked, a few lines below the top. Asked
    /// again, the viewer of the file moves and marks the new ones; past the end, the last line.
    #[test]
    fn a_file_opened_at_lines_marks_them_until_asked_for_others_or_esc() {
        const CODE: &str = "/w/app/src/main.rs";
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let terminal = m.focused.unwrap_or_default();
        open_at(&mut m, CODE, None, false, (40, 42));
        let id = m.focused.unwrap_or_default();
        assert_eq!((marked(&m, id), m.viewer(id).map(|v| v.top)), (Some((40, 42)), Some(36)));
        read(&mut m, id, CODE, 100);
        m.update(Action::ViewerScrolled { pane: id, top: 36, most: 60, page: 40 }.sent_by(Origin::System));
        // From the terminal again: the same viewer, no new pane, focused.
        m.update(Action::Focus { pane: terminal });
        let effects = open_at(&mut m, CODE, Some(terminal), false, (90, 80));
        assert_eq!((m.panes.len(), m.focused, marked(&m, id)), (2, Some(id), Some((80, 90))));
        assert!(effects.contains(&Effect::ViewerScroll { pane: id, top: 60 }), "no further than it goes: {effects:?}");
        // Past the end: the last line. Line 0 is none: a new viewer, as with no lines.
        open_at(&mut m, CODE, Some(id), false, (500, 600));
        assert_eq!(marked(&m, id), Some((100, 100)));
        assert_eq!(
            open_at(&mut m, CODE, Some(id), false, (0, 0)),
            vec![Effect::Opened(3), Effect::ViewFile { pane: 3 }]
        );
        assert_eq!(marked(&m, 3), None);
        m.update(Action::Close { pane: Some(3) });
        // The file shorter now: the mark is cut to it.
        read(&mut m, id, CODE, 50);
        assert_eq!(marked(&m, id), Some((50, 50)));
        // Esc with nothing typed takes the mark off, and is the viewer's only while there is one.
        m.update(Action::Focus { pane: id });
        assert!(m.viewer_takes("escape"));
        keys(&mut m, &["escape"]);
        assert_eq!((marked(&m, id), m.viewer_takes("escape")), (None, false));
        // Drawn markdown at a line: its source, read again.
        open(&mut m, DOC, Some(terminal), true);
        let doc = m.panes.last().map(|pane| pane.id).unwrap_or_default();
        m.update(Action::ViewerEdit { pane: Some(doc) });
        m.update(Action::Focus { pane: terminal });
        read(&mut m, doc, DOC, 30);
        let effects = open_at(&mut m, DOC, Some(terminal), true, (12, 12));
        assert_eq!(effects, vec![Effect::ViewFile { pane: doc }]);
        let view = m.viewer(doc).map(|v| (v.shows, v.read.clone(), v.marked, v.opener));
        assert_eq!(view, Some((Shows::Code, Read::Reading, Lines::new(12, 12), Some(terminal))));
        assert_eq!(m.focused, Some(terminal), "a reused viewer leaves the keyboard where it was");
        // Another file in the reused viewer: no mark of the last one.
        open(&mut m, CODE, Some(terminal), true);
        assert_eq!(marked(&m, doc), None);
        // At lines of a file another viewer shows: that one, not the terminal's own made a second.
        let panes = m.panes.len();
        open_at(&mut m, CODE, Some(terminal), true, (5, 5));
        assert_eq!((m.panes.len(), file(&m, doc).as_deref(), marked(&m, id)), (panes, Some(CODE), Some((5, 5))));
    }

    #[test]
    fn ctrl_g_opens_the_users_editor_only_on_a_file_no_viewer_takes() {
        const BIG: &str = "/w/app/big.rs";
        let mut m = Model::default();
        open(&mut m, BIG, None, false);
        let id = m.focused.unwrap_or_default();
        // Typed into in place, being read or read: nothing.
        assert_eq!(keys(&mut m, &["ctrl-g"]), vec![]);
        read(&mut m, id, BIG, 3);
        assert_eq!((keys(&mut m, &["ctrl-g"]), m.focused), (vec![], Some(id)));
        let large = Read::TooLarge { bytes: 9 << 20 };
        m.update(Action::ViewerRead { pane: id, path: BIG.into(), read: large }.sent_by(Origin::System));
        let effects = keys(&mut m, &["ctrl-g"]);
        let terminal = m.focused.unwrap_or_default();
        assert_ne!(terminal, id);
        assert_eq!(m.pane(terminal).map(|p| p.kind.clone()), Some(Kind::Terminal));
        assert!(effects.contains(&Effect::EditFile { pane: terminal, path: BIG.into() }), "{effects:?}");
        assert_eq!(m.tab_of(terminal), m.tab_of(id));
        // On a pane that is no viewer: nothing.
        assert_eq!(m.update(Action::ViewerEdit { pane: Some(terminal) }), vec![]);
    }

    #[test]
    fn a_cards_arrows_open_beside_the_city_in_zen_too() {
        use crate::factories::{Agent, Factory, Kind as Of, Station, Worktree};
        use crate::factory_city::Step;
        const FILE: &str = "/w/factories/app.yml";
        for (zen, step, opened) in [
            (false, Step::Agent, "/w/agents/fixer.md"),
            (true, Step::Agent, "/w/agents/fixer.md"),
            (true, Step::Text, FILE),
        ] {
            let mut m = Model::default();
            open(&mut m, FILE, None, false);
            let city = m.focused.unwrap_or_default();
            read(&mut m, city, FILE, 9);
            let saved = vec![crate::agents::Saved::new("fixer".into(), Some("claude"), None, "Fix it.")];
            m.update(Action::SetSavedAgents { saved, dir: Some("/w/agents".into()) }.sent_by(Origin::System));
            let agent = Agent {
                name: Some("Fixer".into()),
                model: None,
                read: false,
                worktree: Worktree::New,
                machine: None,
                unasked: false,
                timeout_ms: None,
                attempts: None,
                rounds: None,
            };
            let (kind, to, output) = (Of::Agent(agent), Vec::new(), Vec::new());
            let fix = Station { id: "fix".into(), kind, to, prompt: None, output, lines: Some([5, 6]) };
            let listed = vec![Factory { file: FILE.into(), stations: vec![fix], ..Factory::default() }];
            m.update(Action::SetFactories { on: true, listed }.sent_by(Origin::System));
            if zen {
                m.update(Action::Zen);
            }
            m.update(Action::FactoryStep { pane: city, step: Step::Pick(Some("fix".into())) });
            assert_eq!(m.zen.is_some(), zen, "a pick stays in zen");
            if !zen {
                // The keyboard is elsewhere: it opens by the city still.
                m.update(Action::Split { axis: Axis::Down, kind: Kind::Terminal });
                assert_ne!(m.focused, Some(city));
            }
            let step = |origin| Action::FactoryStep { pane: city, step: step.clone() }.sent_by(origin);
            let panes = m.panes.len();
            m.update(step(Origin::System));
            assert_eq!(m.panes.len(), panes, "the user's alone");
            m.update(step(Origin::User));
            let kind = m.focused.and_then(|id| m.pane(id)).map(|pane| pane.kind.clone());
            assert_eq!(kind, Some(Kind::File { path: opened.into() }), "{zen}");
            assert!(m.zen.is_none() && m.factory_shown(city).is_some());
        }
    }

    #[test]
    fn a_factorys_file_is_its_city_until_turned_to_its_text() {
        use crate::factories::{Factory, Kind as Of, Station};
        use crate::factory_city::Step;
        const FILE: &str = "/w/factories/app.yml";
        let mut m = Model::default();
        open(&mut m, FILE, None, false);
        let id = m.focused.unwrap_or_default();
        read(&mut m, id, FILE, 9);
        assert!(m.factory_shown(id).is_none() && !m.viewer_edit_shown(id), "not listed: a file as any");
        let todo = Station {
            id: "todo".into(),
            kind: Of::Queue { auto: false },
            to: Vec::new(),
            prompt: None,
            output: Vec::new(),
            lines: Some([5, 6]),
        };
        let listed = vec![Factory { file: FILE.into(), stations: vec![todo], ..Factory::default() }];
        m.update(Action::SetFactories { on: true, listed }.sent_by(Origin::System));
        assert!(m.factory_shown(id).is_some() && m.viewer_edit_shown(id));
        // Nothing is typed into text not on show.
        assert_eq!(m.keyboard_viewer(), None);
        m.update(Action::FactoryStep { pane: id, step: Step::Pick(Some("todo".into())) });
        assert_eq!(m.factory_canvas(id).picked.as_deref(), Some("todo"));
        // Its lines beside the city, which keeps the keyboard; the next pick moves that text.
        let text = m.panes.iter().map(|pane| pane.id).find(|other| *other != id && m.viewer(*other).is_some());
        let text = text.expect("the file's text opened");
        assert_eq!((m.focused, m.factory_shown(text)), (Some(id), None));
        assert_eq!(m.viewer(text).and_then(|view| view.marked), Lines::new(5, 6));
        let panes = m.panes.len();
        for step in [Step::Pick(None), Step::Pick(Some("todo".into()))] {
            m.update(Action::FactoryStep { pane: id, step });
        }
        assert_eq!((m.panes.len(), m.focused), (panes, Some(id)), "one text");
        // The card's arrow gives that text the keyboard; what is unfolded folds again with the next card.
        m.update(Action::FactoryStep { pane: id, step: Step::Told(true) });
        assert!(m.factory_canvas(id).told);
        m.update(Action::FactoryStep { pane: id, step: Step::Text });
        assert_eq!((m.panes.len(), m.focused), (panes, Some(text)));
        m.update(Action::FactoryStep { pane: id, step: Step::Pick(Some("todo".into())) });
        assert_eq!((m.panes.len(), m.factory_canvas(id).picked), (panes, None), "picked again: put down");
        assert!(!m.factory_canvas(id).told);
        m.update(Action::FactoryStep { pane: id, step: Step::Pick(Some("todo".into())) });
        keys(&mut m, &["escape"]);
        assert_eq!(m.factory_canvas(id).picked, None);
        m.update(Action::FactoryStep { pane: id, step: Step::Demo(true) });
        assert!(m.factory_canvas(id).demo);
        keys(&mut m, &["ctrl-g"]);
        assert!(m.factory_shown(id).is_none() && m.viewer_preview_shown(id));
        assert!(!m.factory_canvas(id).demo, "over: it does not play again by itself");
        assert_eq!(m.keyboard_viewer(), Some(id));
        keys(&mut m, &["ctrl-g"]);
        assert!(m.factory_shown(id).is_some(), "and back");
        // At a line of it: its text, after Esc too; and another file in its pane starts as its city.
        let at = |path: &str, at| Action::OpenFile {
            path: path.into(),
            axis: Axis::Right,
            beside: Some(id),
            reuse: false,
            at,
            owner: None,
            tab: false,
        };
        m.update(Action::FactoryStep { pane: id, step: Step::Flat(true) });
        m.update(at(FILE, Some(Lines { first: 5, last: 6 })));
        assert!(m.factory_shown(id).is_none());
        keys(&mut m, &["escape"]);
        assert!(m.factory_shown(id).is_none(), "not turned under the reader");
        let mut other = m.factories.listed.clone();
        other[0].file = "/w/factories/b.yml".into();
        let listed = m.factories.listed.clone();
        m.panes.iter_mut().filter(|p| p.id == id).for_each(|p| p.kind = Kind::File { path: other[0].file.clone() });
        m.update(Action::SetFactories { on: true, listed: other }.sent_by(Origin::System));
        assert!(m.factory_shown(id).is_some() && !m.factory_canvas(id).flat);
        m.panes.iter_mut().filter(|p| p.id == id).for_each(|p| p.kind = Kind::File { path: FILE.into() });
        m.update(Action::SetFactories { on: true, listed }.sent_by(Origin::System));
        let mut many = m.factories.listed.clone();
        many[0].stations = vec![many[0].stations[0].clone(); crate::factories::MAX_STATIONS + 1];
        m.update(Action::SetFactories { on: true, listed: many }.sent_by(Origin::System));
        assert!(m.factory_shown(id).is_none(), "more than are drawn: its text");
        m.update(Action::Close { pane: Some(id) });
        assert!(!m.factories.canvases.contains_key(&id));
    }

    #[test]
    fn a_repositorys_routine_lights_its_station_while_its_run_does() {
        use crate::factories::{Factory, Kind as Of, Station};
        let mut m = Model::default();
        let web = "/code/web";
        let repo = crate::repos::Repo { name: "web".into(), path: web.into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
        let ci = crate::routines::Routine { repo: Some(web.into()), ..crate::routines::tests::cron("ci", None) };
        let set = Action::SetRoutines { dir: Some("/r".into()), listed: vec![ci], broken: Vec::new() };
        m.update(set.sent_by(Origin::System));
        let kind = Of::Routine { name: "CI".into(), external: false };
        let station = Station { id: "ci".into(), kind, to: Vec::new(), prompt: None, output: Vec::new(), lines: None };
        let factory =
            |repo: &str| Factory { repo: Some(repo.into()), stations: vec![station.clone()], ..Factory::default() };
        let lit = |m: &Model, repo| m.factory_work(&factory(repo)).held(0).running.is_some();
        assert!(!lit(&m, web));
        m.update(Action::RoutineRun { name: "/code/web/ci".into() });
        let task = m.routine_last("/code/web/ci").map(|task| task.id).unwrap();
        m.tasks.list.iter_mut().filter(|t| t.id == task).for_each(|t| t.state = crate::tasks::State::Running);
        assert_eq!(["/code/web", "/code//web/", "/code/app"].map(|repo| lit(&m, repo)), [true, true, false]);
        m.tasks.list.iter_mut().filter(|t| t.id == task).for_each(|t| t.dismissed = true);
        assert!(!lit(&m, web), "put away, as its row says");
    }

    #[test]
    fn a_stations_lines_are_never_shown_out_of_sight_nor_over_a_city() {
        use crate::factories::{Factory, Kind as Of, Station};
        use crate::factory_city::Step;
        const FILE: &str = "/w/factories/app.yml";
        let mut m = Model::default();
        open(&mut m, FILE, None, false);
        let city = m.focused.unwrap_or_default();
        read(&mut m, city, FILE, 9);
        let station = |id: &str, lines| Station {
            id: id.into(),
            kind: Of::Queue { auto: false },
            to: Vec::new(),
            prompt: None,
            output: Vec::new(),
            lines: Some(lines),
        };
        let stations = vec![station("todo", [5, 6]), station("next", [7, 8])];
        let listed = vec![Factory { file: FILE.into(), stations, ..Factory::default() }];
        let set = |m: &mut Model, listed: &[Factory]| {
            m.update(Action::SetFactories { on: true, listed: listed.to_vec() }.sent_by(Origin::System));
        };
        set(&mut m, &listed);
        // The file as a city twice: a click in one leaves the other.
        let again = Action::OpenFile {
            path: FILE.into(),
            axis: Axis::Right,
            beside: Some(city),
            reuse: false,
            at: None,
            owner: None,
            tab: false,
        };
        m.update(again);
        let other = m.focused.unwrap_or_default();
        assert!(other != city && m.factory_shown(other).is_some());
        let pick =
            |m: &mut Model, id: &str| m.update(Action::FactoryStep { pane: city, step: Step::Pick(Some(id.into())) });
        pick(&mut m, "todo");
        assert!(m.factory_shown(city).is_some() && m.factory_shown(other).is_some());
        let text = *m.viewers.keys().find(|id| ![city, other].contains(id)).expect("its text");
        // Behind an empty tab: brought forward.
        m.update(Action::Focus { pane: text });
        m.update(Action::PaneTabNew);
        assert!(!m.shown_panes().contains(&text));
        pick(&mut m, "next");
        assert!(m.shown_panes().contains(&text) && m.focused == Some(city));
        assert_eq!(m.viewer(text).and_then(|view| view.marked), Lines::new(7, 8));
        // After a start nothing is marked: the city's text is its text still, not a second city.
        m.update(Action::Close { pane: Some(other) });
        m.factories = crate::factories::Factories::default();
        m.viewers.get_mut(&text).unwrap().marked = None;
        set(&mut m, &listed);
        assert!(m.factory_shown(city).is_some() && m.factory_shown(text).is_none());
    }

    #[test]
    fn only_the_shell_says_what_it_read_and_drew_and_only_of_the_file_shown() {
        let mut m = Model::default();
        open(&mut m, DOC, None, false);
        let id = m.focused.unwrap_or_default();
        let shown = Read::Shown { lines: 9 };
        for action in [
            Action::ViewerRead { pane: id, path: DOC.into(), read: shown.clone() },
            Action::ViewerScrolled { pane: id, top: 3, most: 3, page: 3 },
        ] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(SHELLS_ALONE));
        }
        m.update(
            Action::ViewerRead { pane: id, path: "/w/app/old.md".into(), read: shown.clone() }.sent_by(Origin::System),
        );
        assert_eq!(m.viewer(id).map(|v| v.read.clone()), Some(Read::Reading), "a read of the file it showed before");
        read(&mut m, id, DOC, 9);
        assert_eq!(m.viewer(id).map(|v| v.read.clone()), Some(shown));
    }

    #[test]
    fn a_viewer_is_kept_with_its_line_and_comes_back_reading_its_file() {
        let mut m = Model::default();
        open(&mut m, DOC, None, false);
        let id = m.focused.unwrap_or_default();
        // Its Preview: back as that.
        m.update(Action::ViewerEdit { pane: Some(id) });
        m.update(Action::ViewerScrolled { pane: id, top: 42, most: 100, page: 20 }.sent_by(Origin::System));
        let layout = m.layout_file(&[], &[], 0);
        let kept = &layout.tabs[0].tab.panes[0].kind;
        assert_eq!(kept, &crate::marks::RecordKind::File { path: DOC.into(), top: 42, source: false });
        let text = crate::layout_file::write(&layout);
        let mut r = Model::default();
        let parsed = crate::layout_file::parse(&text).expect("it reads back");
        let effects = r.update(
            Action::RestoreLayout { layout: Box::new(parsed), gone: vec![], home: None, launch: false }
                .sent_by(Origin::System),
        );
        let pane = r.panes.first().map(|pane| pane.id).unwrap_or_default();
        let shown = r.viewer(pane).map(|v| (v.shows, v.top));
        assert_eq!((file(&r, pane).as_deref(), shown), (Some(DOC), Some((Shows::Markdown, 42))));
        assert!(effects.contains(&Effect::ViewFile { pane }), "{effects:?}");
        // Turned to its source, to type into: back as its source.
        m.update(Action::ViewerEdit { pane: Some(id) });
        let text = crate::layout_file::write(&m.layout_file(&[], &[], 0));
        let mut r = Model::default();
        let layout = Box::new(crate::layout_file::parse(&text).expect("it reads back"));
        r.update(Action::RestoreLayout { layout, gone: vec![], home: None, launch: false }.sent_by(Origin::System));
        let shows: Vec<_> = r.panes.iter().filter_map(|pane| Some(r.viewer(pane.id)?.shows)).collect();
        assert_eq!(shows, [Shows::Code]);
        // A diff of one: back as its file's source, no Preview asked for.
        let mut m = Model::default();
        m.update(Action::OpenDiff { path: DOC.into(), beside: None });
        let kept = m.layout_file(&[], &[], 0).tabs[0].tab.panes[0].kind.clone();
        assert_eq!(kept, crate::marks::RecordKind::File { path: DOC.into(), top: 0, source: true });
    }

    #[test]
    fn a_picture_zooms_pans_and_plays_and_text_does_none_of_it() {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        open(&mut m, "/w/app/spin.gif", None, false);
        let id = m.focused.unwrap_or_default();
        let zoom = |m: &mut Model, step| m.update(Action::ViewerZoom { pane: None, step, fit: 0.5 });
        // A picture opens in no editor, read yet or not: no Edit, ⌃G does nothing.
        assert!(!m.viewer_editable(id));
        // Not read yet: nothing.
        zoom(&mut m, ZoomStep::In);
        assert_eq!(m.viewer(id).map(|v| v.zoom), Some(None));
        let picture = Read::Picture { width: 800, height: 600, frames: 12, bytes: 40_000 };
        m.update(
            Action::ViewerRead { pane: id, path: "/w/app/spin.gif".into(), read: picture }.sent_by(Origin::System),
        );
        assert_eq!(m.update(Action::ViewerEdit { pane: Some(id) }), vec![]);
        // Fitted: a pan does nothing. Nearer: it moves. Fitted again: centred.
        m.update(Action::ViewerPan { pane: id, by: [10., 0.] });
        assert_eq!(m.viewer(id).map(|v| v.pan), Some([0., 0.]));
        zoom(&mut m, ZoomStep::In);
        m.update(Action::ViewerPan { pane: id, by: [10., -4.] });
        assert_eq!(m.viewer(id).map(|v| (v.zoom, v.pan)), Some((Some(0.625), [10., -4.])));
        // Farther: the pan comes in with it, about the centre.
        zoom(&mut m, ZoomStep::Out);
        assert_eq!(m.viewer(id).map(|v| (v.zoom, v.pan)), Some((Some(0.5), [8., -3.2])));
        zoom(&mut m, ZoomStep::Fit);
        assert_eq!(m.viewer(id).map(|v| (v.zoom, v.pan)), Some((None, [0., 0.])));
        // Read again at another size: fitted again.
        zoom(&mut m, ZoomStep::In);
        let other = Read::Picture { width: 80, height: 60, frames: 12, bytes: 900 };
        m.update(Action::ViewerRead { pane: id, path: "/w/app/spin.gif".into(), read: other }.sent_by(Origin::System));
        assert_eq!(m.viewer(id).map(|v| v.zoom), Some(None));
        // Its frames: paused, played.
        m.update(Action::ViewerPlay { pane: None, play: false });
        assert_eq!(m.viewer(id).and_then(|v| v.playing), Some(false));
        // A text file: none of it.
        open(&mut m, DOC, None, false);
        let doc = m.focused.unwrap_or_default();
        read(&mut m, doc, DOC, 10);
        zoom(&mut m, ZoomStep::In);
        m.update(Action::ViewerPlay { pane: None, play: true });
        assert_eq!(m.viewer(doc).map(|v| (v.zoom, v.playing)), Some((None, None)));
    }

    #[test]
    fn edit_shows_only_where_typing_cannot_and_a_diff_edits_its_after() {
        const SRC: &str = "/w/app/src/main.rs";
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let from = m.focused.unwrap_or_default();
        open(&mut m, SRC, Some(from), false);
        let code = m.focused.unwrap_or_default();
        open(&mut m, DOC, Some(from), false);
        let doc = m.focused.unwrap_or_default();
        m.update(Action::ViewerEdit { pane: Some(doc) });
        m.update(Action::OpenDiff { path: SRC.into(), beside: Some(from) });
        let diff = m.focused.unwrap_or_default();
        // Code being read or read is typed into in place, no Edit; drawn markdown and a diff
        // keep it, and so does code too large to type into.
        assert_eq!([code, doc, diff].map(|id| m.viewer_edit_shown(id)), [false, true, true]);
        read(&mut m, code, SRC, 3);
        assert!(!m.viewer_edit_shown(code));
        m.update(
            Action::ViewerRead { pane: code, path: SRC.into(), read: Read::TooLarge { bytes: 9 << 20 } }
                .sent_by(Origin::System),
        );
        assert!(m.viewer_edit_shown(code));
        // A diff's Edit: its after beside it, the file not the diff, focused.
        let effects = m.update(Action::ViewerEdit { pane: Some(diff) });
        let after = m.focused.unwrap_or_default();
        assert!(![code, doc, diff].contains(&after) && effects.contains(&Effect::ViewFile { pane: after }));
        assert_eq!(file(&m, after).as_deref(), Some(SRC));
        assert_eq!(m.viewer(after).map(|v| v.diff), Some(false));
        assert!(!effects.iter().any(|e| matches!(e, Effect::EditFile { .. })), "{effects:?}");
        // A markdown diff's after: its source, to type into.
        m.update(Action::OpenDiff { path: DOC.into(), beside: Some(from) });
        let md = m.focused.unwrap_or_default();
        m.update(Action::ViewerEdit { pane: Some(md) });
        let source = m.focused.unwrap_or_default();
        assert_eq!(m.viewer(source).map(|v| (v.diff, v.shows)), Some((false, Shows::Code)));
        // Drawn markdown no viewer takes: the user's editor.
        m.update(Action::Close { pane: Some(source) });
        let gone = Action::ViewerRead { pane: doc, path: DOC.into(), read: Read::TooLarge { bytes: 9 << 20 } };
        m.update(gone.sent_by(Origin::System));
        let effects = m.update(Action::ViewerEdit { pane: Some(doc) });
        assert!(effects.iter().any(|e| matches!(e, Effect::EditFile { path, .. } if path == DOC)), "{effects:?}");
    }

    /// Drawn markdown's Edit turns it to its source in its own pane, Preview back: as far down as it
    /// was, the text typed and its undo kept, and asked about before its pane closes.
    #[test]
    fn edit_turns_drawn_markdown_to_its_source_in_its_pane_and_preview_back() {
        let mut m = Model::default();
        open(&mut m, DOC, None, false);
        let id = m.focused.unwrap_or_default();
        // It opens to type into, its Preview offered: the user's alone.
        assert_eq!([m.viewer_edit_shown(id), m.viewer_preview_shown(id)], [false, true]);
        m.update(Action::ViewerEdit { pane: Some(id) }.sent_by(Origin::Socket));
        assert_eq!(m.viewer(id).map(|v| v.shows), Some(Shows::Code));
        m.update(Action::ViewerEdit { pane: Some(id) });
        let shell = |m: &mut Model, action: Action| m.update(action.sent_by(Origin::System));
        let disk = |m: &mut Model| {
            read(m, id, DOC, 40);
            let text = "line\n".repeat(40).into();
            shell(m, Action::ViewerText { pane: id, path: DOC.into(), file: DOC.into(), text, stamp: None });
        };
        let laid = |m: &mut Model, top, most| {
            shell(m, Action::ViewerScrolled { pane: id, top, most, page: 10 });
            m.viewer(id).map(|v| v.top)
        };
        let text = |m: &Model| m.viewer_buffer(id).map(|b| b.text().to_string()).unwrap_or_default();
        let line = |m: &Model| Some(m.viewer_buffer(id)?.line_of(m.viewer(id)?.caret.as_ref()?.head));
        read(&mut m, id, DOC, 40);
        laid(&mut m, 30, 60);
        let panes = m.panes.len();
        assert_eq!([m.viewer_edit_shown(id), m.viewer_preview_shown(id)], [true, false]);
        assert_eq!(m.update(Action::ViewerEdit { pane: Some(id) }), vec![Effect::ViewFile { pane: id }]);
        assert_eq!((m.viewer(id).map(|v| v.shows), m.focused, m.panes.len()), (Some(Shows::Code), Some(id), panes));
        assert_eq!([m.viewer_edit_shown(id), m.viewer_preview_shown(id)], [false, true]);
        disk(&mut m);
        assert_eq!((laid(&mut m, 0, 30), line(&m)), (Some(15), Some(15)), "half way down still");
        m.update(Action::ViewerInput { input: crate::caret::Input::Paste { text: "typed ".into() }, at: 0 });
        assert!(text(&m).contains("typed line"));
        // A client's ⌃G does not take the text from under the user's hands.
        m.update(Action::ViewerEdit { pane: Some(id) }.sent_by(Origin::Socket));
        assert_eq!(m.viewer(id).map(|v| v.shows), Some(Shows::Code));
        // Preview: the same pane, its unsaved text kept, never a caret; closing it loses text.
        assert_eq!(keys(&mut m, &["ctrl-g"]), vec![Effect::ViewFile { pane: id }]);
        let view = m.viewer(id).unwrap();
        assert_eq!((view.shows, view.dirty, view.caret.is_none()), (Shows::Markdown, true, true));
        assert!(text(&m).contains("typed line") && m.viewer_unsaved(id));
        // Typing at the top line had moved the view a line up, to 14 of 30.
        assert_eq!(laid(&mut m, 0, 60), Some(28));
        // ⌘S saves it from there.
        assert!(m.viewer_takes("cmd-s"));
        assert!(matches!(keys(&mut m, &["cmd-s"])[..], [Effect::SaveFile { .. }]));
        // Changed on disk under it: theirs is there to take, no caret made.
        shell(
            &mut m,
            Action::ViewerText { pane: id, path: DOC.into(), file: DOC.into(), text: "x\n".into(), stamp: None },
        );
        assert!(m.viewer_theirs(id) && m.viewer(id).is_some_and(|v| v.caret.is_none() && v.dirty));
        // A crash now: it comes back as its source, which takes its unsaved text back.
        let kept = m.layout_file(&[], &[], 0).tabs[0].tab.panes[0].kind.clone();
        assert!(matches!(kept, crate::marks::RecordKind::File { source: true, .. }), "{kept:?}");
        // The file gone under it: still kept, and asked about.
        shell(&mut m, Action::ViewerRead { pane: id, path: DOC.into(), read: Read::Missing });
        assert!(m.viewer(id).is_some_and(|v| v.conflict.is_some()) && m.viewer_unsaved(id));
        // Edit again: typed in at once, and undo is still there.
        keys(&mut m, &["ctrl-g"]);
        assert!(m.viewer(id).is_some_and(|v| v.types()) && text(&m).contains("typed line"));
        keys(&mut m, &["cmd-z"]);
        assert!(!text(&m).contains("typed"));
        // Another markdown file opened at a line in a Preview's pane keeps the typed text too.
        keys(&mut m, &["cmd-shift-z", "ctrl-g"]);
        open_at(&mut m, DOC, Some(id), false, (3, 3));
        assert_eq!((marked(&m, id), m.viewer(id).map(|v| v.shows)), (Some((3, 3)), Some(Shows::Code)));
        assert!(text(&m).contains("typed line"));
        // Code has no Preview.
        open(&mut m, "/w/app/src/main.rs", None, false);
        assert!(!m.viewer_preview_shown(m.focused.unwrap_or_default()));
    }

    /// A routine's file turned to its source: Tab types there, and its other tab waits for unsaved text.
    #[test]
    fn a_routines_source_takes_tab_and_its_notes_never_replace_unsaved_text() {
        let mut m = Model::default();
        open(&mut m, DOC, None, false);
        let id = m.focused.unwrap_or_default();
        let tabs = |tab| RoutineTabs { name: "r".into(), file: DOC.into(), notes: "/n/r.md".into(), tab };
        m.viewers.get_mut(&id).unwrap().routine = Some(tabs(RoutineTab::File));
        read(&mut m, id, DOC, 1);
        let text = Action::ViewerText { pane: id, path: DOC.into(), file: DOC.into(), text: "a\n".into(), stamp: None };
        m.update(text.sent_by(Origin::System));
        keys(&mut m, &["tab"]);
        assert!(m.viewer_dirty(id) && file(&m, id).as_deref() == Some(DOC));
        // By its tab, or by notes on its row.
        for preview in [false, true] {
            if preview {
                keys(&mut m, &["ctrl-g"]);
            }
            let mut effects = Vec::new();
            m.routine_show(id, tabs(RoutineTab::Memory), &mut effects);
            assert_eq!(effects, [Effect::Notice { text: crate::model::editing::KEEP_FIRST.into() }]);
            assert!(m.viewer_dirty(id) && file(&m, id).as_deref() == Some(DOC));
        }
    }

    /// `gb` turns a diff's page over, nothing moving; a removed file opens on what it was.
    #[test]
    fn gb_turns_a_diffs_page_over_and_a_removed_file_opens_on_what_it_was() {
        let (mut m, id) = folding();
        let side = |m: &Model| m.viewer(id).map(|v| (v.before, v.top));
        keys(&mut m, &["g"]);
        assert!(m.viewer_takes("b"));
        assert_eq!((keys(&mut m, &["b"]), side(&m)), (vec![], Some((true, 10))));
        refold(&mut m, id, vec![]);
        assert_eq!(side(&m), Some((true, 10)), "read again, the same page");
        keys(&mut m, &["g", "b"]);
        assert_eq!((side(&m), m.viewer_pending()), (Some((false, 10)), None));
        m.update(Action::DiffSide { pane: id, before: true }.sent_by(Origin::User));
        assert_eq!(side(&m), Some((true, 10)));
        m.update(Action::OpenDiff { path: "/r/gone.rs".into(), beside: None });
        let gone = m.focused.unwrap_or_default();
        let mut read = |read: Read| {
            m.update(Action::ViewerRead { pane: gone, path: "/r/gone.rs".into(), read }.sent_by(Origin::System));
            m.viewer(gone).map(|v| v.before)
        };
        // Cut, so a hunk's start is a row of it too.
        let diff = |gone| Read::Diff {
            rows: 9,
            hunks: vec![1],
            ends: vec![],
            added: 0,
            removed: 8,
            cut: true,
            gone,
            folds: vec![],
            moved: vec![],
        };
        assert_eq!(read(diff(true)), Some(true));
        assert_eq!(read(diff(false)), Some(false), "there again: as it is");
    }

    /// The page turned to is kept over a read with no change to show, which has no page.
    #[test]
    fn a_diffs_page_is_kept_while_it_has_no_change() {
        let (mut m, id) = folding();
        let before = |m: &Model| m.viewer(id).map(|v| v.before);
        keys(&mut m, &["g", "b"]);
        let path = file(&m, id).unwrap_or_default();
        m.update(Action::ViewerRead { pane: id, path, read: Read::NoChange }.sent_by(Origin::System));
        assert_eq!(before(&m), Some(false));
        m.update(Action::DiffSide { pane: id, before: false }.sent_by(Origin::User));
        refold(&mut m, id, vec![]);
        assert_eq!(before(&m), Some(true));
    }

    /// `gw` in a diff reads every diff again, without its changes of white space or with; so does the
    /// setting when it changes, which then has the say. `w` alone, or in a file, does neither.
    #[test]
    fn gw_turns_white_space_in_every_diff() {
        const SRC: &str = "/w/app/src/main.rs";
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        m.update(Action::OpenDiff { path: SRC.into(), beside: m.focused });
        let pane = m.focused.unwrap_or_default();
        let again = |effects: &[Effect]| effects.contains(&Effect::DiffAgain { pane });
        assert!(!again(&keys(&mut m, &["w"])) && !m.whitespace_ignored());
        keys(&mut m, &["g"]);
        assert!(m.viewer_takes("w"));
        assert!(again(&keys(&mut m, &["w"])) && m.whitespace_ignored() && m.viewer_pending().is_none());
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
        m.update(Action::ViewerRead { pane, path: SRC.into(), read }.sent_by(Origin::System));
        keys(&mut m, &["V", "j"]);
        assert!(again(&keys(&mut m, &["g", "w"])) && !m.whitespace_ignored());
        assert_eq!(m.viewer(pane).and_then(|v| v.select), None, "its rows are other lines now");
        let set = |m: &mut Model, text: &str| {
            m.update(Action::SettingsRead { text: text.into(), written: false }.sent_by(Origin::System))
        };
        assert!(again(&set(&mut m, r#"{"editor": {"ignore_whitespace": true}}"#)) && m.whitespace_ignored());
        keys(&mut m, &["g", "w"]);
        // Another setting read: what was turned stays.
        assert!(!again(&set(&mut m, r#"{"editor": {"ignore_whitespace": true, "vim": true}}"#)));
        assert!(!m.whitespace_ignored());
        assert!(!again(&set(&mut m, "{}")) && !m.whitespace_ignored(), "shown already");
    }

    /// Two changes on show at once are still a step each; a move leaves them: the next is from the
    /// top. A diff opens at its first change, a few lines over it.
    #[test]
    fn each_change_is_a_step_though_the_view_stays() {
        const SRC: &str = "/w/app/src/main.rs";
        let mut m = Model::default();
        m.update(Action::OpenDiff { path: SRC.into(), beside: None });
        let id = m.focused.unwrap_or_default();
        let diff = Read::Diff {
            rows: 90,
            hunks: vec![40, 44, 88],
            ends: vec![],
            added: 9,
            removed: 4,
            cut: false,
            gone: false,
            folds: vec![],
            moved: vec![],
        };
        m.update(Action::ViewerRead { pane: id, path: SRC.into(), read: diff }.sent_by(Origin::System));
        assert_eq!(m.viewer(id).map(|v| (v.top, v.change)), Some((37, Some(40))));
        m.update(Action::ViewerScrolled { pane: id, top: 37, most: 70, page: 20 }.sent_by(Origin::System));
        let at = |m: &Model| m.viewer(id).map(|v| (v.change, v.top)).unwrap_or_default();
        let step = |m: &mut Model, typed: [&str; 2]| {
            keys(m, &typed);
            at(m)
        };
        assert_eq!(step(&mut m, ["]", "c"]), (Some(44), 41));
        assert_eq!(step(&mut m, ["]", "c"]), (Some(88), 70), "as far as the view goes");
        assert_eq!(step(&mut m, ["]", "c"]), (Some(88), 70), "none past it, and no list to go on in");
        assert_eq!(step(&mut m, ["[", "c"]), (Some(44), 41));
        assert_eq!(step(&mut m, ["g", "g"]), (None, 0));
        assert_eq!(step(&mut m, ["]", "c"]), (Some(40), 37));
        // Read again with 4 lines more above: the same change. One change fewer: none.
        let again = |hunks: &[u32]| {
            let read = Read::Diff {
                rows: 94,
                hunks: hunks.to_vec(),
                ends: vec![],
                added: 9,
                removed: 4,
                cut: false,
                gone: false,
                folds: vec![],
                moved: vec![],
            };
            Action::ViewerRead { pane: id, path: SRC.into(), read }.sent_by(Origin::System)
        };
        m.update(again(&[44, 48, 92]));
        assert_eq!(m.viewer(id).and_then(|v| v.change), Some(44));
        m.update(again(&[48, 92]));
        assert_eq!(m.viewer(id).and_then(|v| v.change), None);
        // A selection's move leaves it too: the next V is from the top.
        assert_eq!(step(&mut m, ["]", "c"]).0, Some(48));
        keys(&mut m, &["V", "j"]);
        assert_eq!(at(&m).0, None);
    }

    /// A diff of 60 rows, changed at 13 and 45, 20 on show from 10.
    fn folding() -> (Model, PaneId) {
        let mut m = Model::default();
        m.update(Action::OpenDiff { path: "/r/a.rs".into(), beside: None });
        let id = m.focused.unwrap_or_default();
        refold(&mut m, id, vec![[0, 9], [17, 41], [49, 59]]);
        m.update(Action::ViewerScrolled { pane: id, top: 10, most: 40, page: 20 }.sent_by(Origin::System));
        (m, id)
    }

    fn refold(m: &mut Model, pane: PaneId, folds: Vec<[u32; 2]>) {
        let read = Read::Diff {
            rows: 60,
            hunks: vec![13, 45],
            ends: vec![],
            added: 2,
            removed: 0,
            cut: false,
            gone: false,
            folds,
            moved: vec![],
        };
        m.update(Action::ViewerRead { pane, path: "/r/a.rs".into(), read }.sent_by(Origin::System));
    }

    /// Lines `lines` of `id` over `more` rows past their first each, as the shell says it.
    fn wrap(m: &mut Model, id: PaneId, lines: &[u32], more: u32) -> Vec<Effect> {
        let wrap = |line: &u32| Wrap { line: *line, starts: (1..=more).map(|n| n * 10).collect(), indent: 0 };
        let wraps = lines.iter().map(wrap).collect();
        m.update(Action::ViewerWraps { pane: id, wraps, size: None, edited: false }.sent_by(Origin::System))
    }

    /// A diff's long lines wrap: the change gone to stays where it shows, folded or not; read again, they
    /// are broken again, what is at the top staying.
    #[test]
    fn a_diffs_long_lines_wrap_and_what_is_held_stays() {
        let (mut m, id) = folding();
        let at = |m: &Model| m.viewer(id).map(|view| (view.top, view.insets.shown(13) - view.top, view.most));
        assert_eq!(at(&m), Some((10, 3, Some(40))));
        // Three above the view, one on it before the change, one under it.
        assert_eq!(wrap(&mut m, id, &[2, 11, 20], 2), [Effect::ViewerScroll { pane: id, top: 14 }]);
        assert_eq!(at(&m), Some((14, 3, Some(46))));
        // Lines 17 to 41 as one row: the rows line 20 takes go with them.
        keys(&mut m, &["z", "a"]);
        assert_eq!(at(&m), Some((14, 3, Some(20))));
        keys(&mut m, &["z", "a"]);
        assert_eq!(at(&m), Some((14, 3, Some(46))));
        // Within a long line, no change on show: its same text stays at the top.
        m.update(Action::ViewerScrolled { pane: id, top: 26, most: 46, page: 20 }.sent_by(Origin::System));
        assert_eq!(m.viewer(id).map(|view| view.insets.at(26)), Some(Shown::Wrap { line: 20, slice: 1 }));
        wrap(&mut m, id, &[20], 3);
        assert_eq!(m.viewer(id).map(|view| view.insets.at(view.top)), Some(Shown::Wrap { line: 20, slice: 1 }));
        // Read again, broken alike: nothing moves; with fewer rows above, the view goes with its text.
        refold(&mut m, id, vec![]);
        assert_eq!(wrap(&mut m, id, &[20], 3), []);
        assert_eq!(m.viewer(id).map(|view| view.insets.at(view.top)), Some(Shown::Wrap { line: 20, slice: 1 }));
        wrap(&mut m, id, &[2], 4);
        m.update(Action::ViewerScrolled { pane: id, top: 34, most: 44, page: 10 }.sent_by(Origin::System));
        refold(&mut m, id, vec![]);
        assert_eq!(wrap(&mut m, id, &[], 0), [Effect::ViewerScroll { pane: id, top: 30 }]);
    }

    /// Many lines folded, few wrapped: the view's end moves by those, so the change near it stays.
    #[test]
    fn a_wrap_in_a_folded_diff_moves_its_end() {
        let (mut m, id) = folding();
        keys(&mut m, &["z", "M"]);
        m.update(Action::ViewerScrolled { pane: id, top: 6, most: 9, page: 10 }.sent_by(Origin::System));
        wrap(&mut m, id, &[12], 5);
        assert_eq!(m.viewer(id).map(|view| (view.top, view.most)), Some((11, Some(14))));
        // And lines a fold hides, not at all.
        wrap(&mut m, id, &[20], 5);
        assert_eq!(m.viewer(id).map(|view| (view.top, view.most)), Some((6, Some(9))));
    }

    /// Folded from within a long line's rows: the row it folds into is at the top.
    #[test]
    fn a_long_line_at_the_top_folds_to_its_fold() {
        let (mut m, id) = folding();
        wrap(&mut m, id, &[20], 9);
        m.update(Action::ViewerScrolled { pane: id, top: 28, most: 59, page: 10 }.sent_by(Origin::System));
        keys(&mut m, &["z", "a"]);
        assert_eq!(m.viewer(id).map(|view| view.insets.at(view.top)), Some(Shown::Fold { first: 17, last: 41 }));
    }

    /// At the file's first line, it stays there unless the change would leave the page.
    #[test]
    fn a_change_near_the_first_line_stays_on_show() {
        let (mut m, id) = folding();
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 40, page: 20 }.sent_by(Origin::System));
        wrap(&mut m, id, &[1], 5);
        assert_eq!(m.viewer(id).map(|view| view.top), Some(0));
        wrap(&mut m, id, &[1], 0);
        wrap(&mut m, id, &[1], 12);
        assert_eq!(m.viewer(id).map(|view| (view.top, view.insets.shown(13))), Some((12, 25)));
    }

    /// A diff just opened, not laid out yet: its first change is as far down as its lines' first rows put it.
    #[test]
    fn a_diff_opens_at_its_change_with_long_lines_above_it() {
        let mut m = Model::default();
        m.update(Action::OpenDiff { path: "/r/a.rs".into(), beside: None });
        let id = m.focused.unwrap_or_default();
        refold(&mut m, id, vec![]);
        // Its rows' text come: with a caret too.
        let (path, text): (String, String) = ("/r/a.rs".into(), vec!["x"; 60].join("\n"));
        let text = Action::ViewerText { pane: id, path: path.clone(), file: path, text: text.into(), stamp: None };
        m.update(text.sent_by(Origin::System));
        assert!(m.viewer(id).is_some_and(|view| view.caret.is_some()));
        wrap(&mut m, id, &[5, 11, 12], 4);
        assert_eq!(m.viewer(id).map(|view| view.insets.shown(13) - view.top), Some(3));
    }

    /// ⌥Z turns wrapping in every file and diff, over the setting until it changes; a message's lines always
    /// wrap, and a picture or drawn markdown has none.
    #[test]
    fn alt_z_turns_wrapping_everywhere() {
        let (mut m, id) = folding();
        let set = |m: &mut Model, text: &str| {
            m.update(Action::SettingsRead { text: text.into(), written: false }.sent_by(Origin::System))
        };
        let edge = Some(u32::MAX);
        assert_eq!(m.viewer_columns(id), edge);
        assert!(m.viewer_takes("alt-z"));
        keys(&mut m, &["alt-z"]);
        let other = id + 100;
        assert_eq!([id, other, super::super::editor::DRAFT].map(|id| m.viewer_columns(id)), [None, None, edge]);
        keys(&mut m, &["alt-z"]);
        assert_eq!(m.viewer_columns(id), edge);
        set(&mut m, r#"{"editor": {"wrap": 40}}"#);
        assert_eq!(m.viewer_columns(id), Some(40), "the setting has the say again");
        keys(&mut m, &["alt-z", "alt-z"]);
        assert_eq!(m.viewer_columns(id), Some(40));
        set(&mut m, r#"{"editor": {"wrap": false}}"#);
        assert_eq!(m.viewer_columns(id), None);
        keys(&mut m, &["alt-z"]);
        assert_eq!(m.viewer_columns(id), edge, "off in the settings, on at the edge");
        m.update(Action::ViewerRead { pane: id, path: "/r/a.rs".into(), read: Read::NoChange }.sent_by(Origin::System));
        assert!(!m.viewer_takes("alt-z"), "no lines");
    }

    /// `za` folds the unchanged lines there, else the next ones; `zM`, `zR` and the header's button all. The
    /// change gone to stays where it was on show.
    #[test]
    fn a_diffs_unchanged_lines_fold_and_what_is_held_stays() {
        let (mut m, id) = folding();
        let at = |m: &Model| {
            let view = m.viewer(id).unwrap();
            (view.top, view.insets.folds().to_vec(), view.most)
        };
        assert_eq!(at(&m), (10, vec![], Some(40)), "all open at first");
        // At the change on row 13: the stretch after it, under it.
        let folded = |was: &[[u32; 2]]| {
            vec![Effect::DiffFolded { pane: id, was: Insets::default().folding(was.to_vec()), held: 13 }]
        };
        assert_eq!(keys(&mut m, &["z", "a"]), folded(&[]));
        assert_eq!(at(&m), (10, vec![[17, 41]], Some(16)));
        assert_eq!(keys(&mut m, &["z", "a"]), folded(&[[17, 41]]));
        // All: the first stretch, above, goes too, and the view with it.
        assert_eq!(keys(&mut m, &["z", "M"]), folded(&[]));
        assert_eq!(at(&m), (0, vec![[0, 9], [17, 41], [49, 59]], Some(0)), "19 rows, all on show");
    }

    #[test]
    fn a_click_folds_and_the_button_folds_all_or_none() {
        let (mut m, id) = folding();
        let folds = |m: &Model| m.viewer(id).map(|v| (v.insets.folds().len(), v.only_changes()));
        let fold = |m: &mut Model, at| drop(m.update(Action::DiffFold { pane: id, at }.sent_by(Origin::User)));
        fold(&mut m, Some(17));
        assert_eq!(folds(&m), Some((1, false)));
        fold(&mut m, None);
        assert_eq!(folds(&m), Some((3, true)));
        // Read again with other stretches: all folded still; one of them opened, then others: none.
        refold(&mut m, id, vec![[0, 9], [17, 41]]);
        assert_eq!(folds(&m), Some((2, true)));
        fold(&mut m, Some(20));
        fold(&mut m, Some(13));
        assert_eq!(folds(&m), Some((1, false)), "a changed row folds nothing");
        refold(&mut m, id, vec![[0, 9]]);
        assert_eq!(folds(&m), Some((0, false)));
    }

    /// A comment's lines show within folded ones; a selection steps over what is hidden.
    #[test]
    fn a_comment_shows_among_folded_lines_and_a_selection_steps_over_them() {
        let (mut m, id) = folding();
        keys(&mut m, &["z", "M"]);
        let picked = |m: &Model| m.viewer(id).and_then(|v| v.select);
        m.viewers.get_mut(&id).map(|v| v.select = Some([16, 16]));
        keys(&mut m, &["j"]);
        assert_eq!(picked(&m), Some([16, 17]));
        keys(&mut m, &["j"]);
        assert_eq!(picked(&m), Some([16, 42]));
        keys(&mut m, &["k"]);
        assert_eq!(picked(&m), Some([16, 17]));
        keys(&mut m, &["k", "2", "j"]);
        assert_eq!(picked(&m), Some([16, 42]), "a count steps as as many keys");
        keys(&mut m, &["G"]);
        assert_eq!(picked(&m), Some([16, 59]), "folded lines that end the file are all taken");
        keys(&mut m, &["k"]);
        assert_eq!(picked(&m), Some([16, 48]));
        m.viewers.get_mut(&id).map(|v| v.select = Some([25, 26]));
        keys(&mut m, &["c"]);
        assert_eq!(m.viewer(id).map(|v| v.insets.folds().to_vec()), Some(vec![[0, 9], [17, 24], [27, 41], [49, 59]]));
        // Given up: its opening still laid out, the lines around it stay folded; gone, they are one again.
        let inset = |after| Action::ViewerInsets { pane: id, insets: vec![Inset { id: 1, after, rows: 3 }] };
        m.update(inset(26).sent_by(Origin::System));
        keys(&mut m, &["escape"]);
        let folds = |m: &Model| m.viewer(id).map(|v| v.insets.folds().to_vec());
        assert_eq!(folds(&m), Some(vec![[0, 9], [17, 25], [27, 41], [49, 59]]));
        m.update(Action::ViewerInsets { pane: id, insets: vec![] }.sent_by(Origin::System));
        assert_eq!(folds(&m), Some(vec![[0, 9], [17, 41], [49, 59]]));
    }

    /// A diff view (`review`) takes a diff's reads only, steps between hunks with `]c` and `[c`
    /// (near the top; none past the ends; a key between drops the `]`), and the same viewer shows
    /// the file again for an `OpenFile` of it.
    #[test]
    fn a_diff_view_steps_between_hunks_and_gives_way_to_the_file() {
        const SRC: &str = "/w/app/src/main.rs";
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let from = m.focused.unwrap_or_default();
        let effects = m.update(Action::OpenDiff { path: SRC.into(), beside: Some(from) });
        let id = m.focused.unwrap_or_default();
        assert!(id != from && effects.contains(&Effect::ViewFile { pane: id }));
        assert_eq!(m.viewer(id).map(|v| (v.diff, v.shows, v.opener)), Some((true, Shows::Code, Some(from))));
        // A file's read is not a diff's: refused.
        read(&mut m, id, SRC, 40);
        assert_eq!(m.viewer(id).map(|v| v.read.clone()), Some(Read::Reading));
        let diff = Read::Diff {
            rows: 60,
            hunks: vec![0, 20, 45],
            ends: vec![],
            added: 9,
            removed: 4,
            cut: false,
            gone: false,
            folds: vec![],
            moved: vec![],
        };
        m.update(Action::ViewerRead { pane: id, path: SRC.into(), read: diff }.sent_by(Origin::System));
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 40, page: 20 }.sent_by(Origin::System));
        let top = |m: &Model| m.viewer(id).map(|v| v.top);
        assert!(m.viewer_takes("]") && !m.viewer_takes("c"));
        assert_eq!(keys(&mut m, &["]"]), vec![]);
        assert_eq!((m.viewer_pending().as_deref(), m.viewer_takes("c")), (Some("]"), true));
        assert_eq!(m.viewer(id).and_then(|v| v.change), Some(0), "opened at its first");
        assert_eq!(keys(&mut m, &["c"]), vec![Effect::ViewerScroll { pane: id, top: 17 }]);
        // The last hunk is past where the view can go: at its end, and no further.
        keys(&mut m, &["]", "c"]);
        assert_eq!(top(&m), Some(40));
        assert_eq!(keys(&mut m, &["]", "c"]), vec![]);
        keys(&mut m, &["[", "c"]);
        assert_eq!(top(&m), Some(17));
        // `]` then another key: the `]` is dropped, the key moves as itself.
        keys(&mut m, &["]", "j"]);
        assert_eq!((top(&m), m.viewer_pending()), (Some(18), None));
        // Staged meanwhile: no line changed, its file from the top; changed again, its diff from the top.
        let read_as = |m: &mut Model, read: Read| {
            m.update(Action::ViewerRead { pane: id, path: SRC.into(), read }.sent_by(Origin::System))
        };
        read_as(&mut m, Read::NoChange);
        assert_eq!(top(&m), Some(0));
        m.update(Action::ViewerScrolled { pane: id, top: 5, most: 40, page: 20 }.sent_by(Origin::System));
        read_as(
            &mut m,
            Read::Diff {
                rows: 60,
                hunks: vec![0, 20, 45],
                ends: vec![],
                added: 9,
                removed: 4,
                cut: false,
                gone: false,
                folds: vec![],
                moved: vec![],
            },
        );
        assert_eq!(top(&m), Some(0));
        // A file's own view of it, from the same opener: the file, not the diff.
        let effects = open(&mut m, SRC, Some(from), true);
        assert_eq!((effects, m.viewer(id).map(|v| v.diff)), (vec![Effect::ViewFile { pane: id }], Some(false)));
        m.update(Action::Focus { pane: id });
        assert!(m.keyboard_viewer() == Some(id) && !m.viewer_takes("]"), "a file's view has no hunks");
        // At lines, a diff view is not the file's view: one of its own opens for them.
        m.update(Action::OpenDiff { path: SRC.into(), beside: Some(from) });
        let panes = m.panes.len();
        m.update(Action::OpenFile {
            path: SRC.into(),
            axis: Axis::Right,
            beside: Some(from),
            reuse: false,
            at: Lines::new(40, 40),
            owner: None,
            tab: false,
        });
        assert_eq!((m.panes.len(), m.viewer(id).map(|v| (v.diff, v.marked))), (panes + 1, Some((true, None))));
        // A diff view is kept as its file at the top.
        m.update(Action::ViewerScrolled { pane: id, top: 30, most: 40, page: 20 }.sent_by(Origin::System));
        let kept = m.layout_file(&[], &[], 0);
        assert!(
            format!("{kept:?}").contains(&format!("File {{ path: \"{SRC}\", top: 0, source: false }}")),
            "{kept:?}"
        );
    }

    fn moved_half(rows: [u32; 2], away: bool, [line, to]: [u32; 2], file: Option<&str>) -> crate::moves::Moved {
        let file = file.map(str::to_string);
        crate::moves::Moved { rows, away, at: rows[0], lines: 5, edited: 0, line, to, file, from: None, name: None }
    }

    /// `path`'s diff read: 60 rows, changed at 10 and 40, with `moved`.
    fn moved_read(m: &mut Model, pane: PaneId, path: &str, moved: Vec<crate::moves::Moved>) {
        let hunks = vec![10, 40];
        let read = Read::Diff {
            rows: 60,
            hunks,
            ends: vec![],
            added: 5,
            removed: 5,
            cut: false,
            gone: false,
            folds: vec![],
            moved,
        };
        m.update(Action::ViewerRead { pane, path: path.into(), read }.sent_by(Origin::System));
        m.update(Action::ViewerScrolled { pane, top: 7, most: 45, page: 15 }.sent_by(Origin::System));
    }

    /// Moved code is one row where it left, open where it came to; `za` turns it, `zR` opens all; `go`
    /// goes to its other half, and again comes back.
    #[test]
    fn moved_code_folds_where_it_left_and_go_goes_between_its_halves() {
        let mut m = Model::default();
        m.update(Action::OpenDiff { path: "/w/a.rs".into(), beside: None });
        let id = m.focused.unwrap_or_default();
        let halves = vec![moved_half([10, 14], true, [11, 36], None), moved_half([40, 44], false, [36, 11], None)];
        moved_read(&mut m, id, "/w/a.rs", halves.clone());
        let at = |m: &Model| (m.viewer(id).unwrap().change, m.viewer(id).unwrap().insets.folds().to_vec());
        assert_eq!(at(&m), (Some(10), vec![[10, 14]]));
        assert_eq!(m.viewer_moved(), Some((None, 36)));
        keys(&mut m, &["g", "o"]);
        assert_eq!((at(&m), m.viewer_moved()), ((Some(40), vec![[10, 14]]), Some((None, 11))));
        assert_eq!(m.viewer(id).map(|v| v.insets.row(v.top)), Some(37), "its context over it");
        keys(&mut m, &["z", "a"]);
        assert_eq!(at(&m).1, [[10, 14], [40, 44]]);
        keys(&mut m, &["z", "R"]);
        assert_eq!(at(&m).1, Vec::<[u32; 2]>::new());
        keys(&mut m, &["z", "M"]);
        assert_eq!(at(&m).1, [[10, 14]]);
        keys(&mut m, &["g", "o"]);
        assert_eq!(at(&m).0, Some(10));
        // A click on its row opens it; read again, it is open still.
        m.update(Action::DiffFold { pane: id, at: Some(10) }.sent_by(Origin::User));
        moved_read(&mut m, id, "/w/a.rs", halves);
        assert_eq!(at(&m), (Some(10), vec![]));
        // `za` elsewhere is not its.
        moved_read(&mut m, id, "/w/a.rs", vec![moved_half([40, 44], true, [36, 90], None)]);
        keys(&mut m, &["z", "a"]);
        assert_eq!(at(&m).1, [[40, 44]]);
    }

    /// In another file: that file's diff here, from the same base, at the other half; and back.
    #[test]
    fn go_goes_to_the_other_half_in_another_files_diff() {
        let mut m = Model::default();
        m.update(Action::OpenDiff { path: "/w/a.rs".into(), beside: None });
        let id = m.focused.unwrap_or_default();
        moved_read(&mut m, id, "/w/a.rs", vec![moved_half([40, 44], true, [30, 12], Some("/w/b.rs"))]);
        // Not at that change yet: nothing on show moved.
        assert_eq!(keys(&mut m, &["g", "o"]), vec![]);
        keys(&mut m, &["]", "c"]);
        let effects = m.update(Action::DiffMoved { pane: id, at: 42 }.sent_by(Origin::User));
        assert!(effects.contains(&Effect::ViewFile { pane: id }));
        assert_eq!((file(&m, id).as_deref(), m.panes.len()), (Some("/w/b.rs"), 1));
        let there = vec![
            moved_half([10, 14], false, [12, 30], Some("/w/a.rs")),
            moved_half([40, 44], false, [50, 90], Some("/w/c.rs")),
        ];
        moved_read(&mut m, id, "/w/b.rs", there);
        assert_eq!(m.viewer(id).and_then(|v| v.change), Some(10));
        assert_eq!(m.viewer_moved(), Some((Some("/w/a.rs"), 30)));
        keys(&mut m, &["g", "o"]);
        moved_read(&mut m, id, "/w/a.rs", vec![moved_half([40, 44], true, [30, 12], Some("/w/b.rs"))]);
        assert_eq!(m.viewer(id).map(|v| (v.change, v.diff)), Some((Some(40), true)));
        // Its file and its name are never in the state.
        assert!(!serde_json::to_string(m.viewer(id).unwrap()).unwrap().contains("/w/b.rs"));
        // Of a renamed file, from a base: the other file's diff is by its own old path.
        let base =
            |from: &str| crate::review::Base { root: "/w".into(), from: Some(from.into()), ..Default::default() };
        m.viewers.get_mut(&id).unwrap().base = Some(base("was_a.rs"));
        let half = moved_half([40, 44], true, [30, 12], Some("/w/b.rs"));
        moved_read(&mut m, id, "/w/a.rs", vec![crate::moves::Moved { from: Some("was_b.rs".into()), ..half }]);
        m.update(Action::DiffMoved { pane: id, at: 42 }.sent_by(Origin::User));
        assert_eq!(m.viewer(id).and_then(|v| v.base.clone()), Some(base("was_b.rs")));
    }
}
