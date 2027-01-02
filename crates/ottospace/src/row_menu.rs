//! A row's menu in the shell: the … on a row, and the short list it opens under it (a Repos row
//! has none: a right click opens its menu at the pointer). What it offers, what a key does and
//! when it closes are the core's (`ottospace_core::row_menu`).

use gpui::{AnyElement, Context, MouseButton, MouseDownEvent, Window, div, prelude::*, px, rems, svg};
use ottospace_core::agent_mode::{ACT_APP, Level};
use ottospace_core::city_layers::{Pick, REST, Rest};
use ottospace_core::features::Feature;
use ottospace_core::layout::Rect;
use ottospace_core::list::ListRow;
use ottospace_core::model::city::At;
use ottospace_core::row_menu::{Item, MenuOf, crumb_key, menu_key};
use ottospace_core::{Action, Origin, theme};

use crate::look::rgb;
use crate::{Workspace, dialog, rect, status_bar};

thread_local! {
    /// The open menu's keyed item last scrolled into view.
    static SELECTED: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// The menu's width, and an item's height, in points.
const WIDTH: f32 = 150.;
const ITEM: f32 = 31.;
/// What a line under an item's label adds to it.
const SAYS: f32 = 14.;
/// An item's room beside its label: its padding and the list's, both sides, and its border.
const PAD: f32 = 28.;
/// The status bar's height: the menu stays above it.
const FOOT: f32 = 28.;

/// The control id of an item of the open menu: `row-menu:1`.
fn item_control(index: usize) -> String {
    format!("row-menu:{index}")
}

/// One the side rail's code view draws, in its own window.
pub(crate) fn on_rail(row: &MenuOf) -> bool {
    matches!(
        row,
        MenuOf::CityLayers(At::Rail)
            | MenuOf::CityPins { at: At::Rail, .. }
            | MenuOf::ReviewBase(At::Rail)
            | MenuOf::ReviewStack(At::Rail, ..)
            | MenuOf::ReviewOthers(At::Rail)
    )
}

/// The control that opens a menu: its ….
fn dots_control(row: &MenuOf) -> Option<String> {
    match row {
        MenuOf::Space(id) => Some(format!("space-menu:{id}")),
        MenuOf::ReposAdd | MenuOf::ProjectsAdd | MenuOf::Own { key: None, .. } => Some("bar:add".into()),
        MenuOf::RailTools => Some("rail:more".into()),
        MenuOf::Model(_) => Some("talk:talk-model".into()),
        MenuOf::Effort(_) => Some("talk:talk-effort".into()),
        MenuOf::Start(_, pick) => Some(format!("talk:{}", pick.control())),
        MenuOf::Permission(_) => Some("talk:talk-mode".into()),
        MenuOf::Snooze(_) => Some("talk:talk-snooze".into()),
        MenuOf::HeadPriority(_) => Some("talk:talk-priority".into()),
        MenuOf::Task(_) | MenuOf::HeadProject(_) | MenuOf::HeadRepo(_) => Some("talk:talk-more".into()),
        MenuOf::RowSnooze(id) => Some(format!("task-snooze:{id}")),
        MenuOf::ChangesBase => Some("changes:base".into()),
        MenuOf::ReviewBase(at) => Some(crate::stack_strip::control(*at, "base")),
        MenuOf::ReviewStack(at, from, to) => Some(crate::stack_strip::control(*at, &format!("fold:{from}:{to}"))),
        MenuOf::ReviewOthers(at) => Some(crate::stack_strip::control(*at, "others")),
        MenuOf::ChangesPr => Some("changes:pr".into()),
        MenuOf::Awake => Some("status:awake".into()),
        MenuOf::CallMode => Some("status:call".into()),
        MenuOf::Limits | MenuOf::RepoLimits(_) => Some("status:agents".into()),
        MenuOf::CityLayers(at) => Some(format!("city:layers:{}", crate::city::place_id(*at))),
        MenuOf::Notices => Some("status:notices".into()),
        MenuOf::DesktopApps | MenuOf::DesktopApp(_) => Some("status:apps".into()),
        MenuOf::SpaceTasks(_) => Some("space-tasks".into()),
        MenuOf::Back => Some("top:back".into()),
        // A right click's: the row itself.
        MenuOf::Row(ListRow::Repo(path)) => Some(format!("repo:{path}")),
        MenuOf::Row(ListRow::RepoHead(path)) => Some(format!("repo-menu:{path}")),
        MenuOf::Row(ListRow::Task(id)) | MenuOf::TaskProject(id) | MenuOf::TaskRepo(id) => Some(format!("task:{id}")),
        MenuOf::Row(ListRow::Agent(key)) => Some(format!("agent-menu:{key}")),
        MenuOf::Row(ListRow::RoutineRun(id)) => Some(format!("routine-runmenu:{id}")),
        MenuOf::Pane(id) => Some(format!("slot-dots:{id}")),
        MenuOf::Tab(id) => Some(format!("tab:{id}")),
        MenuOf::Explorer(pane, path) if path.is_empty() => Some(format!("explorer-add:{pane}")),
        // A right click's: its pane (rows scroll; the pointer says where).
        MenuOf::Explorer(pane, _) => Some(format!("pane:{pane}")),
        MenuOf::Title(pane) => Some(format!("title:{pane}")),
        MenuOf::Crumb(pane, at) => Some(format!("crumb:{pane}:{at}")),
        MenuOf::Front(pane, field) => Some(format!("agent-front:{pane}:{}", field.key())),
        _ => None,
    }
}

impl Workspace {
    /// The control that opens `row`'s menu: a routine's ⋯ by its row's place (`routines.drawn`), no name in an id.
    fn menu_control(&self, row: &MenuOf) -> Option<String> {
        // A machine's likewise by its place: its name is the user's data.
        match row {
            // Folded, its button is not drawn: the heading.
            MenuOf::ChangesBase
                if self
                    .model
                    .is_folded(&ottospace_core::list::ListGroup::Changes(ottospace_core::changes::Area::Branch)) =>
            {
                return Some("change-group:branch".into());
            }
            MenuOf::Machine(id) => {
                let at = self.model.workers.iter().position(|w| w.id == *id)?;
                return Some(format!("machine-more:{at}"));
            }
            MenuOf::Host(id) => {
                let at = self.model.host_rows().iter().position(|h| h == id)?;
                return Some(format!("host-more:{at}"));
            }
            MenuOf::Access(id, runner) => {
                let at = self.model.workers.iter().position(|w| w.host.as_ref() == Some(id))?;
                return Some(format!("host-access:{}", crate::machines::agent_nth(at, *runner)));
            }
            MenuOf::Row(ListRow::Applet(id)) => {
                let at = self.model.applets.listed.iter().position(|app| app.id == *id)?;
                return Some(format!("applet-menu:{at}"));
            }
            MenuOf::Row(row @ (ListRow::ProjectEntry(_) | ListRow::ProjectFile(_))) => {
                let listed = self.model.list_rows().iter().position(|r| r == row)?;
                return Some(format!("projects-menu:{listed}"));
            }
            MenuOf::Own { id, key: Some(key), .. } => {
                return Some(format!("own-menu:{}", self.own_at(*id, key)?));
            }
            MenuOf::ProjectPriority(path) => {
                return self.menu_control(&MenuOf::Row(ListRow::ProjectEntry(path.clone())));
            }
            _ => {}
        }
        let MenuOf::Row(ListRow::Routine(name)) = row else { return dots_control(row) };
        let at = self.routines.drawn.borrow().iter().position(|drawn| drawn.as_deref() == Some(name.as_str()))?;
        Some(format!("routine-menu:{at}"))
    }

    /// The colour of the agent at `at` of a conversation's model menu.
    fn persona_colour(&self, row: &MenuOf, at: u8) -> Option<u8> {
        let MenuOf::Model(subject) = row else { return None };
        self.model.talk_agents(subject).get(usize::from(at)).and_then(|to| to.colour)
    }

    /// Where a right click opened `row`'s menu, when its … is not drawn: the item itself.
    fn clicked_control(&self, row: &MenuOf) -> Option<String> {
        if let MenuOf::Row(ListRow::RepoHead(path)) = row {
            return Some(format!("repo-fold:{path}"));
        }
        if let MenuOf::Own { id, key: Some(key), .. } = row {
            let at = self.own_at(*id, key)?;
            let lines = self.model.own_lines(*id);
            return Some(format!("{}:{at}", if lines[at].count.is_some() { "own-group" } else { "own" }));
        }
        if let MenuOf::Row(ListRow::Agent(key)) = row {
            return Some(format!("agent-fold:{key}"));
        }
        if let MenuOf::Row(ListRow::RoutineRun(id)) = row {
            return Some(format!("routine-runrow:{id}"));
        }
        // `routine-menu:2` is on `routine-row:2`; scrolled almost away, the row shows and its ⋯ does not.
        if let MenuOf::Row(ListRow::Routine(_) | ListRow::Applet(_)) = row {
            return self.menu_control(row).map(|dots| dots.replace("-menu:", "-row:"));
        }
        if let MenuOf::Row(row) = row {
            return self.note_control(row);
        }
        if let MenuOf::ProjectPriority(path) = row {
            return self.note_control(&ListRow::ProjectEntry(path.clone()));
        }
        let MenuOf::Space(id) = row else { return None };
        let of = ottospace_core::model::Owner::Workbook { id: *id };
        let place = self.model.shown_spaces().iter().position(|space| space.of == of)?;
        Some(format!("space:{place}"))
    }

    /// A foot chip's menu whose conversation's page draws it.
    fn page_draws_menu(&self, row: &MenuOf) -> bool {
        match row {
            MenuOf::Model(subject) | MenuOf::Effort(subject) | MenuOf::Permission(subject) => {
                self.chat_page_footed(subject)
            }
            MenuOf::Start(id, _) => self.chat_page_footed(&ottospace_core::talk::Subject::Task(*id)),
            _ => on_rail(row),
        }
    }

    /// Where a row's … was last painted.
    pub(super) fn dots_at(&self, row: &MenuOf) -> Option<Rect> {
        // A link's: where it was right-clicked; it has no control of its own.
        if let (MenuOf::Link(..) | MenuOf::CityPins { .. }, Some(at)) = (row, self.row_menu_at) {
            return Some(Rect { x: f32::from(at.x), y: f32::from(at.y), w: 0., h: 0. });
        }
        // In a window of its own, whose controls the main one's frame clears: its page places the menu.
        if on_rail(row) {
            return Some(Rect { x: 0., y: 0., w: 0., h: 0. });
        }
        let control = |name: Option<String>| self.controls.bounds(&name?);
        let at = control(self.menu_control(row));
        let at = if self.row_menu_at.is_some() { control(self.clicked_control(row)).or(at) } else { at };
        let [x, y, w, h] = rect(at?);
        Some(Rect { x, y, w, h })
    }

    /// Opens a row's menu (on the row whose menu is open: closes it). `keys`: by a key or a
    /// label, so the keys are on its first item.
    pub(crate) fn open_row_menu(&mut self, row: MenuOf, keys: bool, window: &Window, cx: &mut Context<Self>) {
        self.open_menu_in(row, None, keys, window, cx);
    }

    /// A right click's menu: at the pointer, on the row or item it opened on.
    pub(crate) fn open_row_menu_at(
        &mut self,
        row: MenuOf,
        at: gpui::Point<gpui::Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu_in(row, Some(at), false, window, cx);
    }

    /// A right click on a list's row: the menu its ⋯ opens, at the pointer.
    pub(crate) fn right_click_menu(
        row: ListRow,
        cx: &Context<Self>,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
            cx.stop_propagation();
            this.open_row_menu_at(MenuOf::Row(row.clone()), e.position, window, cx);
        })
    }

    /// Opens `row`'s menu at the pointer `at` (a right click's). Refused, the open menu keeps its
    /// place.
    fn open_menu_in(
        &mut self,
        row: MenuOf,
        at: Option<gpui::Point<gpui::Pixels>>,
        keys: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let was = std::mem::replace(&mut self.row_menu_at, at);
        let dots = self.dots_at(&row);
        let action = Action::RowMenu { row, dots, keys };
        if self.model.refusal(&action, self.input).or(self.model.waits(&action)).is_some() {
            self.row_menu_at = was;
        }
        self.row_menu_act(action, window, cx);
    }

    /// Sends a menu action as whoever is acting; refused, the status bar says why.
    pub(crate) fn row_menu_act(&mut self, action: Action, window: &Window, cx: &mut Context<Self>) {
        if let Some(why) = self.model.refusal(&action, self.input).or(self.model.waits(&action)) {
            self.error = Some(why.into());
            return cx.notify();
        }
        self.dispatch(action, self.input, window, cx);
    }

    /// Tells the core where the open menu's … is painted now: moved or gone, the menu closes
    /// rather than hang under another row. Every tick, and before a key or a press is the menu's.
    pub(crate) fn sync_row_menu(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some((menu, _)) = self.model.row_menu() else { return };
        let dots = self.dots_at(&menu.row);
        if dots != menu.dots {
            self.dispatch(Action::RowMenuDrawn { dots }, Origin::System, window, cx);
        }
    }

    /// Takes an item (default: the one the keys are on). What it stands for may have to wait
    /// (a name cannot be typed in visual mode): the menu closes and the status bar says why.
    pub(crate) fn row_menu_choose(&mut self, index: Option<usize>, window: &Window, cx: &mut Context<Self>) {
        let stood = self.model.row_menu_action(index);
        let why = stood
            .as_ref()
            .and_then(|stood| self.model.refusal(stood, self.input).or(self.model.waits_for(stood, self.input)));
        match why.filter(|_| self.input == Origin::User) {
            Some(why) => {
                self.dispatch(Action::RowMenuClose, self.input, window, cx);
                self.error = Some(why.into());
                cx.notify();
            }
            // Written to the settings, as the list's other changes are: from the file as it is now.
            None if self.input == Origin::User && matches!(stood, Some(Action::RepoLimit { .. })) => {
                self.dispatch(Action::RowMenuClose, self.input, window, cx);
                if let Some(limit) = stood {
                    self.change_repos(limit, self.input, window, cx);
                }
            }
            None => {
                // An undo it offers counts its seconds from now.
                self.tick_now();
                // A routine's Open file: its viewer, as its ≡ opened it (the shell knows the notes' path).
                // A run's or an app's Discuss: its task (the shell knows the reports' and notes' paths).
                let routine = self.model.row_menu().and_then(|(menu, items)| {
                    match (&menu.row, items.get(index.or(menu.selected)?)) {
                        (MenuOf::Row(ListRow::Routine(name)), Some(Item::RoutineFile)) => {
                            crate::routines::view(name, ottospace_core::viewer::RoutineTab::File)
                        }
                        (MenuOf::Row(ListRow::RoutineRun(task)), Some(Item::Discuss)) => {
                            crate::routines::discuss(&self.model, *task)
                        }
                        (MenuOf::Row(ListRow::Applet(id)), Some(Item::Discuss)) => self.applet_discuss(id),
                        // The user's alone: it is the app's words.
                        (of, Some(Item::AppletErrors)) if self.input == Origin::User => {
                            let pane = if let MenuOf::Pane(pane) = of { Some(*pane) } else { None };
                            self.model.menu_applet(of).and_then(|id| self.applet_errors(id, pane))
                        }
                        _ => None,
                    }
                });
                // A machine's New task…, as its button.
                if self.input == Origin::User && matches!(stood, Some(Action::MachineNewTask { .. })) {
                    self.read_for_box(cx);
                }
                // New worktree…: its folder as the settings say now.
                if matches!(stood, Some(Action::WorktreeEdit { .. })) {
                    let dirs = crate::config::repo_dirs();
                    self.model.update(Action::SetRepoDirs { dirs }.sent_by(Origin::System));
                }
                if matches!(stood, Some(Action::ReviewOpen { .. })) {
                    self.review_opens(window, cx);
                }
                let settings = (self.model.row_menu()).is_some_and(|(menu, items)| {
                    index.or(menu.selected).and_then(|at| items.get(at)) == Some(&Item::LimitSettings)
                });
                self.row_menu_act(Action::RowMenuChoose { index }, window, cx);
                if settings && self.input == Origin::User {
                    self.run_command(ottospace_core::commands::Command::EditSettings, window, cx);
                }
                if let Some(act) = routine {
                    self.dispatch(act, self.input, window, cx);
                }
                // A pane's Create or Edit: the dialog, with a look at the app's windows now (the user's alone).
                match stood.filter(|_| self.input == Origin::User) {
                    Some(Action::SlotDialogOpen { pane, .. }) => self.slot_dialog_open(pane, window, cx),
                    // A tab's Close: as its ×, asking first while a program runs there.
                    Some(Action::CloseTab { index }) => self.ask_close_tab(index, window, cx),
                    _ => {}
                }
            }
        }
    }

    /// A key of the user's while a menu is open: it is the menu's, and no other's. `false`: no
    /// menu is open, or the key is a client's, which goes where it went before.
    pub(crate) fn row_menu_key(&mut self, key: &str, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.input != Origin::User || self.model.row_menu().is_none() {
            return false;
        }
        self.sync_row_menu(window, cx);
        let act = self.model.row_menu().map(|(menu, _)| match menu.row {
            MenuOf::Crumb(pane, at) => crumb_key(pane, at, key),
            _ => menu_key(key),
        });
        match act {
            // Along the breadcrumbs: only to one drawn, with a list.
            Some(Action::RowMenu { row, .. }) => {
                if self.dots_at(&row).is_some() && !self.model.menu_items(&row).is_empty() {
                    self.open_row_menu(row, true, window, cx);
                }
            }
            Some(Action::RowMenuChoose { index }) => self.row_menu_choose(index, window, cx),
            Some(action) => self.row_menu_act(action, window, cx),
            // Its … had moved: the key that found it so does nothing.
            None => {}
        }
        // Held past the menu's end, the key is not for what was under it.
        self.row_menu_spent = self.model.row_menu().is_none();
        // From a moved pane's window the choice is still to be carried out.
        if self.stage_window(window) {
            let ws = cx.entity();
            cx.defer(move |cx| ws.update(cx, |ws, _| ws.row_menu_spent = ws.model.row_menu().is_none()));
        }
        true
    }

    /// A press of the user's while a menu is open: on an item or the menu's own …, theirs; anywhere
    /// else it closes the menu and is no press on what is under it (`true`). A client's is not
    /// the menu's: it goes where it went before.
    pub(crate) fn row_menu_press(&mut self, event: &MouseDownEvent, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.input != Origin::User || self.model.row_menu().is_none() {
            return false;
        }
        self.sync_row_menu(window, cx);
        let Some((menu, items)) = self.model.row_menu() else { return true };
        // A left press on the row a right click opened the menu of is not the menu's: it closes it.
        let row = match self.row_menu_at {
            Some(_) => self.clicked_control(&menu.row).or(self.menu_control(&menu.row)),
            None => self.menu_control(&menu.row),
        };
        let row = row.filter(|_| self.row_menu_at.is_none() || event.button == MouseButton::Right);
        let own = (0..items.len()).map(item_control).chain(row);
        let inside = |control: String| self.controls.bounds(&control).is_some_and(|b| b.contains(&event.position));
        // The page's model menu: its rows are where the page drew them, the drawer's body their origin.
        let paged = |control: String| {
            let at = self.drawer.body.get().origin;
            let [x, y, w, h] = self.drawer.page.borrow().rect(&control)?;
            let (px, py) =
                (f32::from(event.position.x) - f32::from(at.x), f32::from(event.position.y) - f32::from(at.y));
            Some(px >= x && px < x + w && py >= y && py < y + h)
        };
        // A left press on a row the page drew: picked here, as the native row's click, before anything
        // under it (the drawer taking the keyboard) closes the menu. Only while the page draws this menu.
        let drawn = self.page_draws_menu(&menu.row);
        if drawn
            && event.button == MouseButton::Left
            && let Some(index) = (0..items.len()).find(|index| paged(item_control(*index)) == Some(true))
        {
            self.row_menu_choose(Some(index), window, cx);
            return true;
        }
        if own.into_iter().any(inside) {
            return false;
        }
        self.row_menu_act(Action::RowMenuClose, window, cx);
        true
    }

    /// The open menu: its items under the … that opened it, or over it where there is no room
    /// under.
    pub(crate) fn render_row_menu(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (menu, items) = self.model.row_menu()?;
        // A foot chip's menu, of a conversation whose page holds its composer: the page draws it.
        if self.page_draws_menu(&menu.row) {
            return None;
        }
        let dots = menu.dots?;
        // A right click's: at the pointer, on the row it opened on.
        let dots = match self.row_menu_at {
            Some(at) => Rect { x: f32::from(at.x), y: f32::from(at.y), w: 0., h: 0. },
            None => dots,
        };
        let view = window.viewport_size();
        // Each label on one line (a window's title may hold a line break): a wrapped one reads as
        // two items. The menu as wide as the longest (`Swap with “Meeting chat”`), cut only where
        // the window is narrower.
        let labels: Vec<String> =
            items.iter().map(|item| self.model.menu_label(*item).replace(char::is_control, " ")).collect();
        let longest = labels.iter().map(|text| status_bar::width_at(window, text, rems(0.875))).fold(0., f32::max);
        // An agent's levels: what each means, under it. An app's: what See and act lets a task do there.
        let acts = self.model.features.on(Feature::DesktopAct);
        let says = |item: Item| match (&menu.row, item) {
            (MenuOf::DesktopApp(_), Item::Grant(Level::Act)) if acts => Some(ACT_APP),
            (MenuOf::Access(_, runner), Item::Level(to)) => Some(to.says(*runner)),
            _ => None,
        };
        let under = items.iter().filter_map(|item| says(*item));
        let longest = under.map(|text| status_bar::width_at(window, text, rems(0.75))).fold(longest, f32::max);
        let tall = |item: Item| if says(item).is_some() { ITEM + SAYS } else { ITEM };
        // ‹'s list: a dot and its gap before each name.
        let longest = longest + if menu.row == MenuOf::Back { 16. } else { 0. };
        let room = f32::from(view.width) - 8.;
        // An icon or a task's badge beside the label: its 18 points and the gap.
        let icons = items.iter().any(|item| {
            matches!(
                item,
                Item::Tool(_)
                    | Item::TranscriptShow
                    | Item::Task(_)
                    | Item::AgentColour(_)
                    | Item::Persona(_)
                    | Item::Notice(_)
            )
        });
        let longest = longest + if icons { 26. } else { 0. };
        let (width, cut) = (WIDTH.max(longest + PAD).min(room), longest + PAD > room);
        let left = dots.x.min(f32::from(view.width) - width - 4.).max(4.);
        // Taller than the window: as tall as it, its items scrolling (a long list of agents).
        let full = items.iter().map(|item| tall(*item)).sum::<f32>() + 10.;
        let height = full.min(f32::from(view.height) - 8.);
        let under = dots.y + dots.h + 2.;
        let top = if under + height > f32::from(view.height) - FOOT { (dots.y - height - 2.).max(4.) } else { under };
        // The left rail's …: beside it, its foot on the …'s, over the panes rather than the rail.
        let (left, top) = match menu.row {
            MenuOf::RailTools => (dots.x + dots.w + 4., (dots.y + dots.h - height).max(4.)),
            _ => (left, top),
        };
        let rows = labels.into_iter().enumerate().map(|(index, label)| {
            // A rail tool's icon beside its name, as its cell draws it.
            let icon = match items[index] {
                Item::Tool(section) => Some(self.section_icon(section)),
                Item::TranscriptShow => Some("icons/waveform.svg"),
                _ => None,
            };
            let icon = icon.map(|icon| {
                svg().path(icon).flex_none().size(px(16.)).text_color(rgb(theme::MUTED)).into_any_element()
            });
            // A task's: its badge, as on the top row.
            let idle = ottospace_core::model::repo_dots::Activity::Idle;
            let icon = icon.or_else(|| match items[index] {
                // An agent's colour: its swatch.
                Item::AgentColour(colour) => {
                    Some(crate::home::dot(theme::identity(Some(colour))).size(px(10.)).into_any_element())
                }
                // A past notice: its level's glyph.
                Item::Notice(n) => self.model.notice_log.get(n).map(|past| {
                    let level = past.notice.level();
                    let mark = crate::ui::notice_mark(level, past.notice.glyph());
                    div().flex_none().w(px(16.)).flex().justify_center().child(mark).into_any_element()
                }),
                // An agent to go on with: its own colour.
                Item::Persona(at) => self
                    .persona_colour(&menu.row, at)
                    .map(|colour| crate::home::dot(theme::identity(Some(colour))).size(px(10.)).into_any_element()),
                Item::Task(id) => self
                    .activity_badge(id, 18., idle, None, &std::cell::Cell::new(false))
                    .map(IntoElement::into_any_element),
                _ => None,
            });
            // A space back: its dot, as the top row draws it (working, needs you).
            let icon = icon.or_else(|| match items[index] {
                Item::Back(at) => self.model.history_back().nth(usize::from(at)).map(|of| {
                    let activity = self.model.space_activity(of);
                    self.activity_dot(ottospace_core::model::repo_dots::Dot { activity, task: None, pulse: None })
                        .into_any_element()
                }),
                _ => None,
            });
            // An item that does nothing now is dimmed, why in its tooltip.
            let why = self.model.row_menu_why(index);
            div()
                .id(("row-menu", index))
                .relative()
                .min_h(px(tall(items[index])))
                .px_2()
                .flex()
                .flex_col()
                .justify_center()
                .rounded_sm()
                .cursor_pointer()
                .when(menu.selected == Some(index), |d| d.bg(rgb(theme::SELECTED)))
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .when(why.is_some(), |d| d.text_color(rgb(theme::MUTED)))
                .when(self.model.menu_faded(items[index]), |d| d.opacity(0.45))
                .when(icon.is_some(), |d| d.flex_row().items_center().justify_start().gap_2())
                .children(icon)
                .child(div().whitespace_nowrap().when(cut, |d| d.overflow_hidden().text_ellipsis()).child(label))
                .children(
                    says(items[index])
                        .map(|text| div().whitespace_nowrap().text_xs().text_color(rgb(theme::MUTED)).child(text)),
                )
                .when_some(why.map(gpui::SharedString::from), |d, why| {
                    d.tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(why.clone()))))
                })
                .child(self.controls.mark(item_control(index)))
                .on_click(cx.listener(move |this, _, window, cx| this.row_menu_choose(Some(index), window, cx)))
        });
        if full > height {
            self.menu_follow("row-menu", menu.selected);
        }
        let list =
            div().id("row-menu-rows").flex().flex_col().max_h(px(height - 10.)).overflow_y_scroll().children(rows);
        let fade = crate::scrollbar::Fade {
            radius: (dialog::RADIUS - 1., dialog::RADIUS - 1.),
            ..crate::scrollbar::Fade::to(theme::RAISED)
        };
        // What is under the list gets no hover and no click through it.
        let panel = dialog::floating(width).absolute().left(px(left)).top(px(top)).p_1().text_sm().occlude();
        Some(panel.child(self.bars.rounded("row-menu", list, fade)))
    }

    /// The keys' item of the open menu in view in its list `area`, as it changes; a wheel's scroll stays meanwhile.
    pub(crate) fn menu_follow(&self, area: &str, selected: Option<usize>) {
        if SELECTED.replace(selected) != selected {
            self.bars.scroll_to_item(area, selected.unwrap_or_default());
        }
    }

    /// The side rail's city's layers, over its own page above their button, `off` from its right; a press
    /// beside them closes them. Or a dot's pins, where it was clicked. `tall`: the page's height.
    pub(crate) fn rail_layers_view(&self, off: f32, tall: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (menu, items) = self.model.row_menu()?;
        let pins = matches!(menu.row, MenuOf::CityPins { at: At::Rail, .. });
        if !pins && menu.row != MenuOf::CityLayers(At::Rail) {
            return None;
        }
        let dir = self.model.empty_folder(At::Rail).unwrap_or_default();
        let on = self.model.city_layers_on(dir);
        let own = self.model.own_layers_at(dir);
        let repo = self.model.layers_repo(dir).map_or("", |repo| &repo.name);
        let mut under = None;
        // Its heading, where the row before is under another.
        let mut headed = |head: &str| (under.as_deref() != Some(head)).then(|| under.insert(head.to_string()).clone());
        let row = |item: &Item| match item {
            // How the rest looks: its four under one heading.
            Item::CityLayer(pick) => {
                let head = (*pick == Pick::Rest(Rest::Solid)).then(|| REST.to_string());
                // Checked as the menu has it: no ground is while a layer's heat is on.
                let has = self.model.menu_label(*item).starts_with('✓');
                (head, Some(has), pick.name().to_string())
            }
            Item::OwnLayer(id) => {
                let own = own.iter().find(|own| own.id == *id);
                let head = headed(own.and_then(|own| own.repo).map_or("config.ts", |_| repo));
                let title = own.map(|own| own.layer.title.clone()).unwrap_or_default();
                (head, Some(on.iter().any(|(of, _)| of.id == *id)), title)
            }
            // Under its repository's name: why comes first, as the menu is narrow.
            Item::RepoConfig => {
                let why = self.model.repo_layers_failed(dir).map(|(_, why)| why).unwrap_or_default();
                (headed(repo), Some(false), format!("Failed: {why}"))
            }
            _ => (None, None, self.model.menu_label(*item)),
        };
        let all: Vec<_> = items.iter().map(row).collect();
        let rows = all.into_iter().enumerate().map(|(index, (head, has, name))| {
            let heading = head.map(|head| {
                let line = div().mt_1().pt_1().border_t_1().border_color(rgb(theme::BORDER));
                line.px_2().text_xs().text_color(rgb(theme::MUTED)).child(head)
            });
            // A check's room on every row: the names line up.
            let check = has.map(|has| div().flex_none().w(px(18.)).children(has.then_some("✓")));
            let row = div().id(("rail-layer", index)).relative().h(px(ITEM)).px_2().flex().items_center().rounded_sm();
            let row = row
                .cursor_pointer()
                .when(menu.selected == Some(index), |d| d.bg(rgb(theme::SELECTED)))
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .children(check)
                .child(crate::cut_text(name))
                .child(self.controls.mark(item_control(index)))
                .on_click(cx.listener(move |this, _, window, cx| this.row_menu_choose(Some(index), window, cx)));
            div().children(heading).child(row)
        });
        self.menu_follow("rail-layers", menu.selected);
        let most = px((tall - if pins { 18. } else { 60. }).max(ITEM));
        let rows = div().id("rail-layer-rows").flex().flex_col().max_h(most).overflow_y_scroll().children(rows);
        let rows = self.bars.rounded("rail-layers", rows, crate::scrollbar::Fade::to(theme::RAISED));
        let list = dialog::floating(if pins { 260. } else { WIDTH }).p_1().text_sm().occlude().child(rows);
        let list = match self.row_menu_at.filter(|_| pins) {
            // Deferred: not cut at the page's edge.
            Some(at) => {
                let list = gpui::anchored().position(at).snap_to_window_with_margin(px(4.)).child(list);
                gpui::deferred(list).with_priority(1).into_any_element()
            }
            None => list.absolute().right(px(off)).bottom(px(42.)).into_any_element(),
        };
        let close = cx.listener(|this: &mut Self, _: &MouseDownEvent, window, cx| {
            this.row_menu_act(Action::RowMenuClose, window, cx);
        });
        let around = div().id("rail-layers").absolute().inset_0().occlude().on_any_mouse_down(close);
        Some(around.child(list).into_any_element())
    }

    /// The open menu as the state shows it: its row, the item the keys are on (null: none), and
    /// each item with where it was drawn.
    pub(crate) fn row_menu_json(&self) -> serde_json::Value {
        let Some((menu, items)) = self.model.row_menu() else { return serde_json::Value::Null };
        // The past notices are the user's: no client is told of them.
        if menu.row == MenuOf::Notices && std::env::var_os("OTTOSPACE_E2E").is_none() {
            return serde_json::Value::Null;
        }
        let workbook = match menu.row {
            MenuOf::Space(id) => Some(id),
            _ => None,
        };
        let space = matches!(menu.row, MenuOf::Space(_));
        let rail_tools = menu.row == MenuOf::RailTools;
        let space_tasks = matches!(menu.row, MenuOf::SpaceTasks(_));
        let back = menu.row == MenuOf::Back;
        let notices = menu.row == MenuOf::Notices;
        let apps = matches!(menu.row, MenuOf::DesktopApps | MenuOf::DesktopApp(_));
        let open_tab = match menu.row {
            MenuOf::Tab(id) => Some(id),
            _ => None,
        };
        // An explorer's row: its pane, never the row's name.
        let explorer = match &menu.row {
            MenuOf::Explorer(pane, _) => Some(*pane),
            _ => None,
        };
        let worktree = match &menu.row {
            MenuOf::Row(ListRow::Repo(path)) => Some(path),
            _ => None,
        };
        let pane = match menu.row {
            MenuOf::Pane(id) => Some(id),
            _ => None,
        };
        let crumb = match menu.row {
            MenuOf::Crumb(id, at) => Some((id, at)),
            _ => None,
        };
        let title = match menu.row {
            MenuOf::Title(id) => Some(id),
            _ => None,
        };
        let item = |(index, item): (usize, &ottospace_core::row_menu::Item)| {
            let drawn = self.controls.bounds(&item_control(index)).map(rect);
            let why = self.model.row_menu_why(index);
            // A model's: its short name (a label, `haiku-5.5`), its check too; an effort's level; a ☕ row's, an agent file bar's, as drawn.
            let label = match item {
                ottospace_core::row_menu::Item::Model(_)
                | ottospace_core::row_menu::Item::Effort(_)
                | ottospace_core::row_menu::Item::Permission(_)
                | ottospace_core::row_menu::Item::Snooze(_)
                | ottospace_core::row_menu::Item::Awake(_)
                | ottospace_core::row_menu::Item::CityLayer(_)
                | ottospace_core::row_menu::Item::AgentColour(_)
                | ottospace_core::row_menu::Item::Priority(_)
                | ottospace_core::row_menu::Item::RunSlower
                | ottospace_core::row_menu::Item::RepoLimit(_)
                | ottospace_core::row_menu::Item::HereLimit(_)
                | ottospace_core::row_menu::Item::LimitsOf(_)
                | ottospace_core::row_menu::Item::LimitSettings
                | ottospace_core::row_menu::Item::Start(..)
                | ottospace_core::row_menu::Item::Persona(_)
                | ottospace_core::row_menu::Item::MoveTo(_)
                | ottospace_core::row_menu::Item::StartOn(_)
                | ottospace_core::row_menu::Item::DesktopApp(_)
                | ottospace_core::row_menu::Item::Grant(_)
                | ottospace_core::row_menu::Item::Level(_)
                | ottospace_core::row_menu::Item::Front(_) => self.model.menu_label(*item),
                item => item.label().into(),
            };
            serde_json::json!({"item": item, "label": label, "why": why, "rect": drawn})
        };
        let items: Vec<serde_json::Value> = items.iter().enumerate().map(item).collect();
        serde_json::json!({
            "workbook": workbook, "space": space, "worktree": worktree, "pane": pane,
            "open_tab": open_tab, "explorer": explorer, "title": title, "crumb": crumb, "rail_tools": rail_tools,
            "space_tasks": space_tasks, "back": back, "apps": apps, "notices": notices,
            "selected": menu.selected, "items": items
        })
    }

    /// A sneak label on an item of the menu: `row-menu:1`.
    pub(crate) fn click_row_menu(&mut self, name: &str, window: &Window, cx: &mut Context<Self>) {
        if let Ok(index) = name.parse() {
            self.row_menu_choose(Some(index), window, cx);
        }
    }
}
