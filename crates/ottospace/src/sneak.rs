//! Sneak mode in the shell: where ottospace's own controls were drawn, the label pills over them,
//! and what a typed label does. Labels, keys and leaving are the core's (`ottospace_core::sneak`).
//!
//! The focused app pane's elements get labels too, in the app's own tint (`sneak_apps`): the user's
//! letter presses one there, and sets no value. See `docs/ai/sneak-apps.md`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::Duration;

use gpui::{
    AnyElement, Bounds, BoxShadow, Context, Div, FontWeight, Hsla, IntoElement, KeyDownEvent, Keystroke, Pixels,
    Window, canvas, div, point, prelude::*, px,
};
use ottospace_core::ax::{Frame, Labelled, Shortcut, Source, Target};
use ottospace_core::hosts::{Ask, VarsDo};
use ottospace_core::list::{ListGroup, ListRow};
use ottospace_core::model::city::At;
use ottospace_core::model::city_card::CardStep;
use ottospace_core::projects::Add;
use ottospace_core::sneak::{Sneak, SneakKey, sneak_key};
use ottospace_core::sneak_place;
use ottospace_core::tasks::Caller;
use ottospace_core::viewer::RoutineTab;
use ottospace_core::{Action, Axis, Origin, PaneId, Section, theme};

use crate::look::rgb;
use crate::{SECTIONS, SPLITS, Workspace, control};

/// The mode's own shortcuts: ⌘; on the home row, and ⌘⌃G. Not ⌃G alone: that is BEL in a
/// terminal (readline and fzf abort, vim's file info).
pub const KEYS: [&str; 2] = ["cmd-;", "cmd-ctrl-g"];

/// What a socket client is told when its request would get in the way of the user's labels.
pub const ON: &str = "sneak mode is on";

pub(crate) fn is_own(key: &Keystroke) -> bool {
    KEYS.iter().any(|own| Keystroke::parse(own).is_ok_and(|own| own.modifiers == key.modifiers && own.key == key.key))
}

/// Whether sneak mode itself takes the key: a letter, ⌫, Esc, or its own shortcut. The only keys a
/// socket client may send while the labels are up.
pub fn takes(key: &Keystroke) -> bool {
    let plain = !key.modifiers.platform && !key.modifiers.control && !key.modifiers.alt;
    is_own(key) || (plain && sneak_key(&key.key).is_some())
}

/// Bounds in window points as the core's plain rect.
pub fn frame(bounds: Bounds<Pixels>) -> Frame {
    Frame {
        x: f32::from(bounds.origin.x).into(),
        y: f32::from(bounds.origin.y).into(),
        w: f32::from(bounds.size.width).into(),
        h: f32::from(bounds.size.height).into(),
    }
}

/// A label chip: sneak mode's pills, and the accessibility overlay's.
pub fn chip() -> Div {
    div()
        .flex_none()
        .px_1()
        .rounded_sm()
        .whitespace_nowrap()
        .bg(rgb(theme::SNEAK))
        .text_color(rgb(theme::ON_ACCENT))
        .text_xs()
        // The raised-panel shadow, scaled down for a chip.
        .shadow(vec![BoxShadow {
            color: crate::look::veil().opacity(0.7),
            offset: point(px(0.), px(2.)),
            blur_radius: px(6.),
            spread_radius: px(0.),
        }])
}

#[derive(Default)]
struct Painted {
    /// Counts frames, so a caller can wait for the next one.
    frame: u64,
    /// The window drawn: a control in another (a panel's) is none of its, but may be in `beside`.
    window: Option<gpui::WindowId>,
    /// Each control's id, the part of it that shows, what its scroll area shows (window points),
    /// and its key if it has one (`mark_key`).
    controls: Drawn,
    /// Those of the side rail's windows, each by its window.
    beside: BTreeMap<gpui::WindowId, Drawn>,
}

impl Painted {
    /// Of a window drawn here, or one of the side rail's: a control in another is no one's.
    fn note(&mut self, of: gpui::WindowId, id: String, at: (Bounds<Pixels>, Bounds<Pixels>, Option<Shortcut>)) {
        let here = if self.window == Some(of) { Some(&mut self.controls) } else { self.beside.get_mut(&of) };
        here.map(|controls| controls.insert(id, at));
    }
}

type Drawn = BTreeMap<String, (Bounds<Pixels>, Bounds<Pixels>, Option<Shortcut>)>;

/// ottospace's own controls as the last frame drew them: what sneak mode puts labels on.
#[derive(Clone, Default)]
pub struct Controls(Rc<RefCell<Painted>>);

impl Controls {
    /// A new frame: a control that is not drawn again is gone.
    pub fn begin(&self, window: &Window) {
        let mut painted = self.0.borrow_mut();
        painted.window = Some(window.window_handle().window_id());
        painted.frame += 1;
        painted.controls.clear();
    }

    /// A new frame of one of the side rail's windows, of those open.
    pub fn begin_beside(&self, window: &Window, open: &[gpui::WindowId]) {
        let mut painted = self.0.borrow_mut();
        painted.beside.retain(|of, _| open.contains(of));
        painted.beside.insert(window.window_handle().window_id(), Drawn::new());
    }

    /// An invisible layer over its parent that notes where the parent is. Goes beside a control's
    /// click handler; `Workspace::activate` must know the id. e.g. `rail:apps`, `tab:2`, `pane:1`.
    pub fn mark(&self, id: impl Into<String>) -> AnyElement {
        self.mark_key(id, None)
    }

    /// As `mark`, for a control whose click a key does too: sneak mode shows `key`, not letters.
    /// e.g. `top:bug` with `⌘⌃B`. `None`: no key, as `mark`.
    pub fn mark_key(&self, id: impl Into<String>, key: Option<Shortcut>) -> AnyElement {
        let (painted, id) = (self.0.clone(), id.into());
        let note = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut gpui::App| {
            // Only the part that shows: a row scrolled out of its list gets no label.
            let clip = window.content_mask().bounds;
            let shown = bounds.intersect(&clip);
            let mut painted = painted.borrow_mut();
            if shown.size.width > px(1.) && shown.size.height > px(1.) {
                painted.note(window.window_handle().window_id(), id, (shown, clip, key.clone()));
            }
        };
        canvas(note, |_, _, _, _| {}).absolute().top_0().left_0().size_full().into_any_element()
    }

    /// As `mark`, for controls a page drew inside its parent (`chat_page`): each id and its rect
    /// in points from the parent's top-left, as the page reported them.
    pub fn marks(&self, rects: Vec<(String, [f32; 4])>) -> AnyElement {
        let painted = self.0.clone();
        let note = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut gpui::App| {
            let clip = window.content_mask().bounds.intersect(&bounds);
            for (id, [x, y, w, h]) in rects {
                let at = Bounds::new(bounds.origin + point(px(x), px(y)), gpui::size(px(w), px(h)));
                let shown = at.intersect(&clip);
                if shown.size.width > px(1.) && shown.size.height > px(1.) {
                    painted.borrow_mut().note(window.window_handle().window_id(), id, (shown, clip, None));
                }
            }
        };
        canvas(note, |_, _, _, _| {}).absolute().top_0().left_0().size_full().into_any_element()
    }

    /// Where the control `id` was last drawn, if it was.
    pub fn bounds(&self, id: &str) -> Option<Bounds<Pixels>> {
        let painted = self.0.borrow();
        let here = painted.controls.get(id).map(|(shown, ..)| *shown);
        // A moved pane's, in the side rail's window: its menu opens there.
        here.or_else(|| painted.beside.values().find_map(|drawn| drawn.get(id)).map(|(shown, ..)| *shown))
    }

    /// Each button that gives or refuses a permission drawn, and where (`sneak::permission`).
    pub fn permissions(&self) -> BTreeMap<String, serde_json::Value> {
        self.drawn_with("")
            .into_iter()
            .filter(|(id, _)| ottospace_core::sneak::permission(id))
            .map(|(id, at)| (id, crate::rect(at).into()))
            .collect()
    }

    /// Each control drawn whose id starts with `prefix`, and where.
    pub fn drawn_with(&self, prefix: &str) -> BTreeMap<String, Bounds<Pixels>> {
        let painted = self.0.borrow();
        painted
            .controls
            .iter()
            .filter(|(id, _)| id.starts_with(prefix))
            .map(|(id, (shown, ..))| (id.clone(), *shown))
            .collect()
    }

    /// Each control drawn in the side rail's window `of`, and where in it.
    pub fn drawn_beside(&self, of: gpui::WindowId) -> BTreeMap<String, Bounds<Pixels>> {
        let painted = self.0.borrow();
        let drawn = painted.beside.get(&of).into_iter().flatten();
        drawn.map(|(id, (shown, ..))| (id.clone(), *shown)).collect()
    }

    /// Some of `id` was on screen in the last frame, in any of our windows: none of a button that its narrow pane cuts
    /// off.
    pub fn shows(&self, id: &str) -> bool {
        let painted = self.0.borrow();
        painted.controls.contains_key(id) || painted.beside.values().any(|drawn| drawn.contains_key(id))
    }

    fn frame(&self) -> u64 {
        self.0.borrow().frame
    }

    fn drew(&self, id: &str) -> bool {
        self.0.borrow().controls.contains_key(id)
    }

    /// Whether `id` is a control of the side rail's windows `beside`, not of the main one's.
    fn beside(&self, id: &str, beside: &[Beside]) -> bool {
        let painted = self.0.borrow();
        let there = |(of, _): &Beside| painted.beside.get(of).is_some_and(|drawn| drawn.contains_key(id));
        !painted.controls.contains_key(id) && beside.iter().any(there)
    }

    /// `beside`: the side rail's windows on show, each with where it is on its display.
    fn targets(&self, beside: &[Beside]) -> Vec<Target> {
        let painted = self.0.borrow();
        let own = painted.controls.iter().map(|drawn| target(drawn, None));
        let there = beside.iter().filter_map(|(window, at)| Some((painted.beside.get(window)?, *at)));
        own.chain(there.flat_map(|(drawn, at)| drawn.iter().map(move |drawn| target(drawn, Some(at))))).collect()
    }
}

/// A window of the side rail's, and its top left on its display.
type Beside = (gpui::WindowId, [f64; 2]);

fn target(
    (id, (shown, clip, key)): (&String, &(Bounds<Pixels>, Bounds<Pixels>, Option<Shortcut>)),
    beside: Option<[f64; 2]>,
) -> Target {
    let [x, y] = beside.unwrap_or_default();
    let at = |bounds: Bounds<Pixels>| {
        let f = frame(bounds);
        Frame { x: f.x + x, y: f.y + y, ..f }
    };
    Target {
        frame: at(*shown),
        source: Source::Own { id: id.clone() },
        clip: Some(at(*clip)),
        key: key.clone(),
        beside: beside.is_some(),
    }
}

/// The label pills where the core placed them (`sneak_place`): typed letters dimmed, labels the
/// letters rule out not drawn. A pill beside its control, not on it, outlines the control.
/// `beside`: those of the side rail's display, in its window there; else the main window's.
pub fn labels(sneak: &Sneak, beside: Option<[f64; 2]>) -> impl IntoElement + use<> {
    let [x, y] = beside.unwrap_or_default();
    let visible = || sneak.visible().filter(move |t| t.target.beside == beside.is_some());
    let dim = Hsla::from(rgb(theme::BACKGROUND)).opacity(0.35);
    let rect = |f: Frame| {
        div().absolute().left(px((f.x - x) as f32)).top(px((f.y - y) as f32)).w(px(f.w as f32)).h(px(f.h as f32))
    };
    // A label in another app is tinted as APP mode is: the press goes to that app.
    let tint =
        |t: &Labelled| rgb(if matches!(t.target.source, Source::App { .. }) { theme::APP } else { theme::SNEAK });
    let outlines = visible()
        .filter(|t| t.pill.is_some_and(|p| !p.intersects(&t.target.frame)))
        .map(|t| rect(t.target.frame).rounded_sm().border_1().border_color(Hsla::from(tint(t)).opacity(0.6)));
    let pills = visible().filter_map(|t| {
        let (typed, rest) = t.text().split_at(sneak.typed.len().min(t.label.len()));
        let chip = chip()
            .bg(tint(t))
            .size_full()
            // Less padding than the overlay's chip: the core's width holds the letters.
            .px(px(2.))
            .flex()
            .justify_center()
            .line_height(px(sneak_place::PILL_H as f32))
            .font_weight(FontWeight::BOLD)
            .child(div().text_color(dim).child(typed.to_uppercase()))
            .child(rest.to_uppercase());
        // A key, not letters: outlined, as a key cap, so it does not read as a label to type.
        let chip = match t.target.key.is_some() {
            true => chip
                .bg(rgb(theme::BACKGROUND))
                .text_color(tint(t))
                .border_1()
                .border_color(tint(t))
                .px(px(1.))
                .text_size(px(10.)),
            false => chip,
        };
        // At the core's rect and size, so what the state says is what shows.
        Some(rect(t.pill?).child(chip))
    });
    div().absolute().top_0().left_0().size_full().children(outlines).children(pills)
}

impl Workspace {
    /// ⌘; or ⌘⌃G: labels on the controls of the last painted frame, or out of the mode if it is on.
    pub(crate) fn toggle_sneak(&mut self, window: &Window, cx: &mut Context<Self>) {
        // From the second display, over an app live in a pane: it is parked first, or its window hides the labels.
        if self.model.live.is_some() && window.window_handle() != self.main_window {
            return self.next_in_main(cx, |ws, window, cx| {
                ws.dispatch(Action::Leave, Origin::User, window, cx);
                ws.toggle_sneak(window, cx);
            });
        }
        self.side_rail_label_rows();
        // A client's labels the window alone, as its `sneak`.
        let user = self.input == Origin::User;
        let targets = if user { self.sneak_targets() } else { self.controls.targets(&[]) };
        self.drawer.labelled = self.drawn_card();
        // The rail's windows are drawn again at a tick.
        ottospace_mac::wake::post();
        self.dispatch(Action::Sneak { targets }, self.input, window, cx);
    }

    /// The controls to label: the main window's, and for the user the side rail's on its display.
    fn sneak_targets(&self) -> Vec<Target> {
        self.side_rail_unmoved(self.controls.targets(&self.side_rail_labelled()))
    }

    /// Tells the core what the last painted frame drew, if a labelled control moved or went:
    /// its label follows it or goes with it. Every tick, and before a key is read as a label.
    pub(crate) fn sync_sneak(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.model.sneak.is_none() {
            return;
        }
        let targets = self.sneak_targets();
        if self.model.sneak.as_ref().is_some_and(|sneak| sneak.is_stale(&targets)) {
            self.dispatch(Action::SneakDrawn { targets }, Origin::System, window, cx);
        }
    }

    /// The `sneak` request: the mode is on when it replies, with the labels of a frame painted
    /// after the request came. It never replies with the controls of an earlier frame.
    pub(crate) fn serve_sneak(
        &mut self,
        reply: Sender<String>,
        caller: Caller,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // The request before this one (a split, a section) may not be painted yet: draw.
        let seen = self.controls.frame();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            // Two seconds at most: a window nobody can see is not painted.
            let mut drawn = false;
            for _ in 0..250 {
                drawn = this.update(cx, |this, _| this.controls.frame()).is_ok_and(|frame| frame != seen);
                if drawn {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(8)).await;
            }
            // Gone: the reply is dropped with the closure, and the client is told the app is closing.
            let _ = this.update_in(cx, |this, window, cx| {
                if !drawn {
                    let why = "the window has not been drawn: sneak mode labels what is on screen";
                    return drop(reply.send(control::error(why)));
                }
                // Enter only: if ⌘; / ⌘⌃G or another caller got here first, the mode stays on.
                let enter = Action::SneakEnter { targets: this.controls.targets(&[]) };
                let refused = this.model.refusal(&enter, Origin::Socket);
                if this.model.sneak.is_none() {
                    this.drawer.labelled = this.drawn_card();
                    this.side_rail_label_rows();
                }
                this.dispatch(enter, Origin::Socket, window, cx);
                this.sync_sneak(window, cx);
                match this.model.sneak {
                    // In a test run, once the labels are drawn too.
                    Some(_) => this.answer(reply, caller, window, cx),
                    None => {
                        let why = refused.unwrap_or(
                            "sneak mode starts from normal, list or talk mode: leave the app or close the box",
                        );
                        drop(reply.send(control::error(why)))
                    }
                }
            });
        })
        .detach();
    }

    /// Before a key's shortcut runs: any ⌘ shortcut but the mode's own leaves sneak mode first.
    /// `false`, always: the key goes on to its binding.
    pub(crate) fn shortcut_leaves_sneak(&mut self, key: &Keystroke, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.model.sneak.is_some() && key.modifiers.platform && !is_own(key) {
            self.dispatch(Action::LeaveSneak, self.input, window, cx);
        }
        false
    }

    /// Sneak mode takes every key: a letter types a label or, if no label goes on with it,
    /// leaves; ⌫ takes one back; Esc leaves. Other keys do nothing. (⌘ shortcuts left already.)
    pub(crate) fn sneak_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        // Nothing reaches the terminal under the labels.
        cx.stop_propagation();
        // ⌃A is not `a`. A held key types once.
        let plain = !key.modifiers.control && !key.modifiers.alt && !event.is_held;
        let action = match sneak_key(&key.key).filter(|_| plain) {
            Some(SneakKey::Type(letter)) => Action::SneakType { text: letter.to_string() },
            Some(SneakKey::Back) => Action::SneakBackspace,
            Some(SneakKey::Leave) => Action::LeaveSneak,
            None => return,
        };
        // The letter is read against the frame on screen now.
        self.sync_sneak(window, cx);
        self.dispatch(action, self.input, window, cx);
        // If that ended the mode, the key is still down: its repeats are not for the terminal.
        self.sneak_spent = self.model.sneak.is_none();
    }

    /// Selects a tab by its id: its place on the bar, and its label.
    pub(crate) fn select_tab(&mut self, tab: u32, window: &Window, cx: &mut Context<Self>) {
        if let Some(index) = self.model.tabs.iter().position(|t| t.id == tab) {
            self.dispatch(Action::SelectTab { index }, self.input, window, cx);
        }
    }

    /// Closes a tab by its id: its × on the bar, and the ×'s label.
    pub(crate) fn close_tab(&mut self, tab: u32, window: &Window, cx: &mut Context<Self>) {
        if let Some(index) = self.model.tabs.iter().position(|t| t.id == tab) {
            self.ask_close_tab(Some(index), window, cx);
        }
    }

    /// Closes a pane: its ×, and the ×'s label.
    pub(crate) fn close_pane(&mut self, pane: PaneId, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::Close { pane: Some(pane) }, self.input, window, cx);
    }

    /// Fits a pane to its app's window: the word `fit` in its header, and the word's label.
    pub(crate) fn fit_pane(&mut self, pane: PaneId, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::Fit { pane: Some(pane) }, self.input, window, cx);
    }

    /// What choosing a pane's body does, by a click or by its label: focus, or for an app pane
    /// the keyboard, which raises its window. `true`: an app pane went live just now.
    pub(crate) fn choose_pane(&mut self, pane: PaneId, window: &Window, cx: &mut Context<Self>) -> bool {
        if !self.hosted.contains_key(&pane) {
            self.dispatch(Action::Focus { pane }, self.input, window, cx);
            return false;
        }
        // Already live: the real window is over the pane and takes its own input.
        if self.model.live == Some(pane) {
            return false;
        }
        self.dispatch(Action::Enter { pane }, self.input, window, cx);
        true
    }

    /// Does what a click on the control `id` does: the same `Action` or method its click handler
    /// runs. No mouse event is made, and no control inside another app is pressed. Only a control
    /// the last frame drew: an id that is not on screen does nothing.
    pub(crate) fn activate(&mut self, id: &str, window: &Window, cx: &mut Context<Self>) {
        let beside = self.controls.beside(id, &self.side_rail_labelled());
        // The side rail's are the user's alone, as its clicks.
        if !(self.controls.drew(id) || beside && self.input == Origin::User) {
            return;
        }
        // Typed in the code view: ottospace comes forward first, so an app pane's app then ends in front, and
        // what it does is measured in its own window.
        if !beside && window.window_handle() != self.main_window {
            return self.side_rail_activate(id.to_string(), cx);
        }
        let (kind, name) = id.split_once(':').unwrap_or((id, ""));
        let number = name.parse::<u32>().ok();
        if self.activate_drawer(kind, name, window, cx)
            || self.click_listen(kind, name, window, cx)
            || self.click_agent(kind, name, window, cx)
            || self.click_ax_mode(kind, name, window, cx)
            || self.click_offer(kind, name, window, cx)
            || self.click_slot(kind, name, window, cx)
            || self.click_drawer_rail(kind, name, window, cx)
            || self.click_dictate(kind, window, cx)
        {
            return;
        }
        let action = match (kind, name) {
            ("rail", "transcript") => return self.rail_transcript(window, cx),
            ("rail", "more") => {
                return self.open_row_menu(ottospace_core::row_menu::MenuOf::RailTools, true, window, cx);
            }
            ("rail", _) => {
                let own = name.strip_prefix("own-").and_then(|id| id.parse().ok()).map(Section::Own);
                let section = SECTIONS.iter().find(|(_, _, label)| crate::rail_id(label) == format!("rail:{name}"));
                own.or(section.map(|(section, ..)| *section)).map(|section| Action::ToggleSection { section })
            }
            ("language", "not") => Some(Action::Language(ottospace_core::model::language::Step::Close)),
            ("city-card", "open") => return self.city_card_talk(window, cx),
            ("city-card", "close") => Some(Action::CityCard { step: CardStep::Close }),
            ("done-undo", _) => number.map(|pane| Action::DoneBack { pane }),
            ("changes", "fetch") => self.model.changes_root().map(|root| Action::StackFetch { root: root.to_string() }),
            ("changes", "update") => {
                self.model.changes_root().map(|root| Action::StackUpdate { root: root.to_string() })
            }
            ("changes", "update:why") => {
                self.model.changes_root().map(|root| Action::StackUpdateWhy { root: root.to_string() })
            }
            ("changes", "base") => {
                return self.open_row_menu(ottospace_core::row_menu::MenuOf::ChangesBase, true, window, cx);
            }
            ("changes", "pr") => {
                return self.open_row_menu(ottospace_core::row_menu::MenuOf::ChangesPr, true, window, cx);
            }
            // A review list's stack: `stack:3:pr:2` (by place), `stack:3:fold:1:5`, `stack:3:base`.
            ("stack", part) => {
                let Some((id, part)) = part.split_once(':').and_then(|(id, part)| Some((id.parse().ok()?, part)))
                else {
                    return;
                };
                let Some(ottospace_core::Kind::Review { root }) = self.model.pane(id).map(|pane| pane.kind.clone())
                else {
                    return;
                };
                return self.stack_click(root, At::Pane(id), part, window, cx);
            }
            ("bar", "pin") => Some(Action::SidebarPin),
            // The comments' tray under diff `3`: `tray:send:3`, `tray:submit:3`.
            ("tray", part) => {
                let action = match part.split_once(':') {
                    Some(("send", _)) => Action::DiffCommentsSend,
                    Some(("submit", _)) => Action::ReviewSubmit,
                    _ => return,
                };
                return self.tray_go(action, self.input, window, cx);
            }
            ("city", "read:rail") => return self.read_roof(crate::home::Floor::Rail, window, cx),
            ("city", "read:tab") => return self.read_roof(crate::home::Floor::Main, window, cx),
            ("city", read) if read.starts_with("read:") => {
                let pane = read.trim_start_matches("read:").parse().ok();
                return pane.into_iter().for_each(|pane| self.read_roof(crate::home::Floor::Pane(pane), window, cx));
            }
            // A city's own buttons: `city:layers:3`, `city:reset:rail`, `city:tour:tab`.
            ("city", part) => {
                let Some((button, place)) = part.split_once(':') else { return };
                let at = match place {
                    "rail" => Some(At::Rail),
                    "tab" => Some(self.at_of(crate::home::Floor::Main)),
                    pane => pane.parse().ok().map(At::Pane),
                };
                return at.into_iter().for_each(|at| self.city_button(at, button, window, cx));
            }
            // Machines' buttons and a worker's row (`machine:0`) and its Remove: as their clicks.
            ("machines", "add" | "again") => Some(Action::MachinesPair),
            ("machines", "cancel" | "reject" | "close" | "dismiss") => Some(Action::MachinesPairCancel),
            ("machines", "continue") => {
                self.pair_code_enter(window, cx);
                return;
            }
            ("machines", "allows") => {
                self.workers.details = !self.workers.details;
                return cx.notify();
            }
            ("machines", "copy" | "copy-pair") => {
                if let Some(addr) = self.workers.reach(&self.model.workers_reach).first() {
                    self.copy_text(addr.to_string(), None, ottospace_core::clip::Verb::Copied, cx);
                }
                return;
            }
            ("machines", net) if net.starts_with("net:") => {
                let interface = net.trim_start_matches("net:").to_string();
                let on = !self.model.workers_reach.interfaces.contains(&interface);
                Some(Action::MachinesReach { interface, on })
            }
            // ⋯ as its click: its menu, the keys on its first item.
            ("machine-more", _) => {
                let worker = number.and_then(|at| self.model.workers.get(at as usize)).map(|w| w.id);
                if let Some(id) = worker {
                    self.open_row_menu(ottospace_core::row_menu::MenuOf::Machine(id), true, window, cx);
                }
                None
            }
            ("host-more", _) => {
                let host = number.and_then(|at| self.model.host_rows().into_iter().nth(at as usize));
                if let Some(id) = host {
                    self.open_row_menu(ottospace_core::row_menu::MenuOf::Host(id), true, window, cx);
                }
                None
            }
            ("machine" | "machine-remove", _) => {
                let worker = number.and_then(|at| self.model.workers.get(at as usize)).map(|w| w.id);
                worker.map(|worker| match kind {
                    "machine" => Action::MachineOpen { worker },
                    _ => Action::HostDo { ask: Ask::Remove(worker) },
                })
            }
            ("machine-repo", _) => number.and_then(|nth| self.repo_fold(nth as usize)),
            ("host-list" | "host-new" | "host-create", _) => {
                let provider = number.and_then(|at| self.model.workers_reach.providers.keys().nth(at as usize));
                provider.cloned().map(|provider| match kind {
                    "host-list" => Action::HostsRead { provider },
                    "host-new" => Action::HostAsk { ask: Some(Ask::Create(provider)) },
                    _ => Action::HostDo { ask: Ask::Create(provider) },
                })
            }
            ("host-var-done", _) => Some(Action::HostVarsClose),
            ("host-var-paste" | "host-var-import" | "host-var-remove", _) => {
                self.model.hosts.vars.as_ref().and_then(|v| {
                    let does = match kind {
                        "host-var-paste" => VarsDo::Paste,
                        "host-var-import" => VarsDo::Import,
                        _ => VarsDo::Remove(v.names.as_ref()?.get(number? as usize)?.clone()),
                    };
                    Some(Action::HostVars { host: v.host.clone(), does })
                })
            }
            ("host-code" | "host-page", _) => Some(Action::HostSignHelp { copy: kind == "host-code" }),
            ("tree-ask" | "tree-remove", _) => {
                let ask = number.and_then(|at| self.tree_ask(at as usize));
                ask.map(|ask| match kind {
                    "tree-ask" => Action::HostAsk { ask: Some(ask) },
                    _ => Action::HostDo { ask },
                })
            }
            ("host-cancel" | "host-keep" | "machine-keep" | "tree-keep", _) => Some(Action::HostAsk { ask: None }),
            ("host-ask" | "host-connect" | "host-delete" | "host-sign-in" | "host-sign-in-too" | "host-clone", _) => {
                let host = number.and_then(|at| self.model.host_rows().into_iter().nth(at as usize));
                host.and_then(|host| {
                    Some(match kind {
                        "host-ask" => Action::HostAsk { ask: Some(Ask::Connect(host)) },
                        "host-sign-in" | "host-sign-in-too" => {
                            let nth = usize::from(kind == "host-sign-in-too");
                            Action::HostSignIn { login: *self.model.host_logins(&host).get(nth)?, host }
                        }
                        "host-clone" => Action::HostClone { host },
                        "host-delete" => Action::HostDo { ask: Ask::Delete(host) },
                        _ => Action::HostDo { ask: Ask::Connect(host) },
                    })
                })
            }
            // An agent's level, as its click: its menu. Its number: `agent_nth`.
            ("host-access", _) => {
                if let Some(menu) = number.and_then(|nth| self.access_menu(nth as usize)) {
                    self.open_row_menu(menu, true, window, cx);
                }
                None
            }
            ("host-access-yes", _) => match self.model.hosts.asked.clone() {
                Some(ask @ Ask::Access(..)) => Some(Action::HostDo { ask }),
                _ => None,
            },
            ("host-unclone", _) => {
                let hosts = &self.model.hosts;
                let remote = number.and_then(|key| hosts.clones.iter().find(|r| r.key() == key));
                hosts.cloning.clone().zip(remote.cloned()).map(|(host, remote)| Action::HostUnclone { host, remote })
            }
            // A tile of the overview (`zoom_out`): into its tab, as its click.
            ("zoom-tile", _) => number.map(|tab| Action::ZoomEnter { tab: Some(tab) }),
            ("zoom-tidy", _) => Some(Action::ZoomTidy),
            // A waiting card's line under a task, `<task>:<line>`: as its click.
            ("task-pending", _) => {
                let place =
                    name.split_once(':').and_then(|(id, at)| Some((id.parse().ok()?, at.parse::<usize>().ok()?)));
                place.map(|(id, at)| {
                    let subject = ottospace_core::talk::Subject::Task(id);
                    let cards = self.model.chat(&subject).map(|chat| &chat.transcript.cards);
                    let ticket = cards.and_then(|cards| cards.get(at)).map(|card| card.ticket);
                    Action::TaskCard { id, ticket: ticket.filter(|_| at < ottospace_core::tasks::PENDING_LINES) }
                })
            }
            // A toast card's ×, its offer, a settings problem's Dispatch and Done's New task here, `<n>:close`: the core takes each from the user alone.
            ("toast", _) => {
                let (at, what) = name.split_once(':').unwrap_or((name, ""));
                let card = at.parse::<usize>().ok().and_then(|at| self.notice_stack().0.into_iter().nth(at));
                match (card, what) {
                    (Some(card), "close") => self.dismiss_card(&card, window, cx),
                    (Some(card), "new-task") if self.offers_new_task(&card) => self.new_task_here(window, cx),
                    (Some(card), "dispatch") => self.dispatch_settings(&card, window, cx),
                    (Some(card), "offer") => {
                        if let Some((offer, _)) = self.notice_offer(&card) {
                            self.take_notice_offer(&card, offer, window, cx);
                        }
                    }
                    _ if name == "more" => self.show_notices(false, window, cx),
                    _ => {}
                }
                None
            }
            ("bar", "pause") => {
                self.routines_pause(window, cx);
                None
            }
            ("bar" | "routines-empty" | "applets-empty", "add") => {
                if let Some(section) = self.model.sidebar() {
                    self.bar_add(section, window, cx);
                }
                None
            }
            ("projects-empty", what) => {
                let add = match what {
                    "project" => Add::Project,
                    "idea" => Add::Idea,
                    "todo" => Add::Todo,
                    _ => Add::Folder,
                };
                self.row_menu_act(Action::ProjectAdd { add }, window, cx);
                None
            }
            ("repos-empty", "add") => {
                self.row_menu_act(Action::RepoPickFolder, window, cx);
                None
            }
            ("repos-empty", "clone") => {
                self.row_menu_act(Action::CloneOpen, window, cx);
                None
            }
            ("repo-remove", _) => {
                self.remove_repo(name, window, cx);
                None
            }
            ("repo", _) => Some(Action::RepoClick { path: name.into(), axis: Axis::Right }),
            // As its click: the repository's workspace, the new-task box open there.
            ("repo-go", _) => {
                self.repo_new_task(name.into(), Some(Axis::Right), window, cx);
                None
            }
            ("repo-fold", _) => Some(Action::RepoFold { path: name.into(), fold: None }),
            // A repository's ⋯: a new worktree, its limit.
            ("repo-menu", _) => {
                self.open_row_menu(ListRow::RepoHead(name.into()).into(), true, window, cx);
                None
            }
            ("agent-fold", _) => Some(Action::AgentFold { name: name.into(), fold: None }),
            // An agent's ⋯, by its row's key: its colours.
            ("agent-menu", _) => {
                let row = ottospace_core::row_menu::MenuOf::Row(ListRow::Agent(name.into()));
                self.open_row_menu(row, true, window, cx);
                None
            }
            // A chip of the bar over an agent's file, `<pane>:<field>`: its picker.
            ("agent-front", _) => {
                use ottospace_core::front::Field;
                let (pane, key) = name.split_once(':').unwrap_or_default();
                let field = [Field::Runner, Field::Model, Field::Effort].into_iter().find(|f| f.key() == key);
                if let (Ok(pane), Some(field)) = (pane.parse(), field) {
                    self.open_row_menu(ottospace_core::row_menu::MenuOf::Front(pane, field), true, window, cx);
                }
                None
            }
            ("repo-add", _) => {
                self.repo_new_task(name.into(), None, window, cx);
                None
            }
            ("repo-terminal", _) => Some(Action::OpenRepo { path: name.into(), axis: Axis::Right }),
            // The one verb, as a click: the user's starts the conversation, a client's shows the tabs.
            ("task" | "home-row" | "home-node" | "project-task", _) if self.input == ottospace_core::Origin::User => {
                number.map(|id| Action::TaskTalk { id })
            }
            ("task" | "home-row" | "home-node" | "project-task", _) => number.map(|id| Action::TaskGo { id: Some(id) }),
            ("space", _) => name.parse().ok().map(|index| Action::SpaceClick { index }),
            ("agent-chip", _) => self.model.agent_chip().map(|chip| chip.click()),
            ("space-hide", _) => {
                if let Ok(index) = name.parse() {
                    self.hide_space(Some(index), window, cx);
                }
                None
            }
            ("space-menu", _) => {
                if let Some(id) = number {
                    self.open_row_menu(ottospace_core::row_menu::MenuOf::Space(id), true, window, cx);
                }
                None
            }
            ("top", "new_workspace") => {
                self.new_workspace(window, cx);
                None
            }
            ("tasks-view", _) => {
                if let Ok(view) = serde_json::from_value(serde_json::json!(name)) {
                    self.click_tasks_view(view, window, cx);
                }
                None
            }
            // An agent's ✎, by its row's key (`worker`, `@bob`): its file in a viewer, the user's own act.
            ("agent-edit", _) => {
                self.agent_draft(Action::AgentOpen { name: name.to_string(), memory: false }, window, cx);
                None
            }
            // Its Memory: its memory's file in a viewer.
            ("agent-memory", _) => {
                self.agent_draft(Action::AgentOpen { name: name.to_string(), memory: true }, window, cx);
                None
            }
            // A routine's ▶, by its row's place: Run now, the user's own act.
            ("routine-run", _) => {
                let drawn = name.parse::<usize>().ok().and_then(|at| self.routines.drawn.borrow().get(at).cloned());
                drawn.flatten().map(|name| Action::RoutineRun { name })
            }
            // Its ■, by its row's place: Stop, the user's own act.
            ("routine-stop", _) => {
                let drawn = name.parse::<usize>().ok().and_then(|at| self.routines.drawn.borrow().get(at).cloned());
                drawn.flatten().map(|name| Action::RoutineStop { name })
            }
            // Its ▤, by its row's place: its last report opens, the user's own act.
            ("routine-report", _) => {
                let drawn = name.parse::<usize>().ok().and_then(|at| self.routines.drawn.borrow().get(at).cloned());
                drawn.flatten().map(|name| Action::RoutineReport { name })
            }
            // Its ⋯, by its row's place: its menu, the keys on Open file.
            ("routine-menu", _) => {
                let drawn = name.parse::<usize>().ok().and_then(|at| self.routines.drawn.borrow().get(at).cloned());
                if let Some(name) = drawn.flatten() {
                    let row = ottospace_core::row_menu::MenuOf::Row(ListRow::Routine(name));
                    self.open_row_menu(row, true, window, cx);
                }
                None
            }
            // Its `diff`, by its row's place: what changed since armed.
            ("routine-diff", _) => {
                let drawn = name.parse::<usize>().ok().and_then(|at| self.routines.drawn.borrow().get(at).cloned());
                drawn.flatten().map(|name| Action::RoutineDiff { name })
            }
            // Its `notes` or `board`, by its row's place: its memory opens, or the notes left for its next run.
            ("routine-notes" | "routine-board", _) => {
                let tab = if kind == "routine-board" { RoutineTab::Board } else { RoutineTab::Memory };
                let drawn = name.parse::<usize>().ok().and_then(|at| self.routines.drawn.borrow().get(at).cloned());
                drawn.flatten().and_then(|name| crate::routines::view(&name, tab))
            }
            // A note's button on its routine's board, by its number: `routine-note:3:leave`, `:drop`.
            ("routine-note", _) => name.split_once(':').and_then(|(note, act)| {
                Some(Action::RoutineNoteAnswer { note: note.parse().ok()?, keep: act == "leave" })
            }),
            // The field at the top of a routine's board, and what clears it: `board-clear:4:all`, `:handled`.
            ("board-write", _) => number.map(|pane| Action::RoutineNoteWrite { pane }),
            ("board-clear", _) => name.split_once(':').and_then(|(pane, what)| {
                Some(Action::RoutineNotesClear { pane: pane.parse().ok()?, all: what == "all" })
            }),
            // A routine's run's row, by its task: it opens.
            ("routine-runrow", _) => number.map(|id| Action::RoutineRunOpen { task: id }),
            // Its ⋯, by its task: its menu, the keys on Discuss.
            ("routine-runmenu", _) => {
                if let Some(id) = number {
                    let row = ListRow::RoutineRun(id);
                    self.open_row_menu(ottospace_core::row_menu::MenuOf::Row(row), true, window, cx);
                }
                None
            }
            // The run that last wrote a routine's notes, over its Memory tab, or handled one on its Board: it opens.
            ("notes-writer" | "note-run", _) => number.map(|id| Action::RoutineRunOpen { task: id }),
            // A routine viewer's tab.
            ("viewer-tab", _) => name.split_once(':').and_then(|(pane, tab)| {
                Some(Action::ViewerTab { pane: Some(pane.parse().ok()?), tab: Some(RoutineTab::named(tab)?) })
            }),
            // A machine's + New task, by its place.
            ("machine-task" | "machine-new", _) => {
                if let Some(w) = number.and_then(|at| self.model.workers.get(at as usize)).map(|w| w.id) {
                    self.machine_new_task(w, window, cx);
                }
                None
            }
            // A Projects row, by its place: it unfolds, or opens; its + is the new-task box.
            ("projects-row" | "project-new", _) => {
                let path = name.parse().ok().and_then(|at| self.project_at(at)).map(|project| project.path.clone());
                match (kind, path) {
                    ("projects-row", Some(path)) => Some(self.model.project_act(path, Axis::Right)),
                    (_, Some(path)) => {
                        self.project_new_task(path, window, cx);
                        None
                    }
                    _ => None,
                }
            }
            // A file, folder or link under one, or a heading of the to-dos, by its row in the list.
            ("project-file" | "project-link" | "todo-head", _) => {
                let row = name.parse().ok().and_then(|at: usize| self.model.list_rows().into_iter().nth(at));
                match row {
                    Some(ListRow::ProjectEntry(path)) => Some(Action::ProjectUnfold { path }),
                    Some(ListRow::ProjectFile(path)) => Some(Action::ProjectOpen { path, axis: Axis::Right }),
                    Some(ListRow::ProjectLink(path, at)) => Some(Action::ProjectLink { path, at, axis: Axis::Right }),
                    Some(ListRow::TodoHead(head)) => Some(Action::TodoFold { head }),
                    _ => None,
                }
            }
            // A to-do by its line.
            ("todo", _) => name.parse().ok().map(|line| Action::TodoTick { line }),
            // The to-do heading's words: its note, and a new item.
            ("todo-note", _) => {
                let path = self.model.projects.todos.note.clone();
                path.map(|path| Action::ProjectOpen { path, axis: Axis::Right })
            }
            ("todo-new", _) => {
                self.row_menu_act(Action::ProjectAdd { add: ottospace_core::projects::Add::Todo }, window, cx);
                None
            }
            // Its ⋯, by the same: its menu, the keys on Archive.
            ("projects-menu" | "applet-menu", _) => {
                let at = name.parse().ok();
                // An app's is its place among the apps, as drawn: headings are rows of the list too.
                let app = |at: usize| Some(ListRow::Applet(self.model.applets.listed.get(at)?.id.clone()));
                let row = match kind {
                    "applet-menu" => at.and_then(app),
                    _ => at.and_then(|at| self.model.list_rows().into_iter().nth(at)),
                };
                if let Some(row) = row {
                    self.open_row_menu(ottospace_core::row_menu::MenuOf::Row(row), true, window, cx);
                }
                None
            }
            // `project:` with no name is the group of no project.
            ("project" | "project-done", _) => {
                let project = Some(name.to_string()).filter(|name| !name.is_empty());
                Some(Action::ToggleProject { project, done: kind == "project-done" })
            }
            // With no name: this Mac.
            ("task-machine" | "task-machine-done", _) => {
                let machine = Some(name.to_string()).filter(|name| !name.is_empty());
                Some(Action::ToggleMachine { machine, done: kind == "task-machine-done" })
            }
            // The + on a group's name, of the view on show.
            ("group-new", _) => {
                let group = Some(name.to_string()).filter(|name| !name.is_empty());
                self.group_new_task(group, window, cx);
                None
            }
            ("run-fold", _) => Some(Action::RoutineFold { name: name.into() }),
            // A Routines group's heading, by its repository (none: global).
            ("routine-group", _) => {
                Some(Action::RoutineGroupFold { repo: Some(name.to_string()).filter(|n| !n.is_empty()) })
            }
            // A Skills scope's heading: `workspace` or `global`.
            ("project-group", _) => {
                let group = ottospace_core::projects::Group::ALL.into_iter().find(|group| group.name() == name);
                group.map(|group| Action::ProjectGroupFold { group })
            }
            ("own-group", _) => match self.model.sidebar() {
                Some(Section::Own(id)) => number.and_then(|at| {
                    let key = self.model.own_lines(id).get(at as usize)?.key.clone();
                    Some(Action::GroupFold { group: ListGroup::Own(id, key) })
                }),
                _ => None,
            },
            // What one offers: `own-act:3:0`, by its row and its place; its ⋯; an empty section's.
            ("own-act", _) => match self.model.sidebar() {
                Some(Section::Own(id)) => name.split_once(':').and_then(|(row, nth)| {
                    let key = self.model.own_lines(id).get(row.parse::<usize>().ok()?)?.key.clone();
                    let act = ottospace_core::model::config_ts::Step::RowAct {
                        key: Some(key),
                        at: nth.parse().ok()?,
                        axis: Axis::Right,
                    };
                    Some(Action::ConfigTs(act))
                }),
                _ => None,
            },
            ("explorer-add", _) => {
                if let Some(pane) = name.parse().ok() {
                    self.open_row_menu(
                        ottospace_core::row_menu::MenuOf::Explorer(pane, String::new()),
                        true,
                        window,
                        cx,
                    );
                }
                None
            }
            ("own-menu", _) => {
                if let Some(Section::Own(id)) = self.model.sidebar()
                    && let Some(key) =
                        number.and_then(|at| Some(self.model.own_lines(id).get(at as usize)?.key.clone()))
                    && let Some(menu) = self.model.own_menu(Some(key))
                {
                    self.open_row_menu(menu, true, window, cx);
                }
                None
            }
            ("own-empty", _) => number.and_then(|at| u8::try_from(at).ok()).map(crate::own_sections::act_of_section),
            // A row of `config.ts`'s, as its click.
            ("own", _) => match self.model.sidebar() {
                Some(Section::Own(id)) => number
                    .and_then(|at| self.model.own_open(&self.model.own_lines(id).get(at as usize)?.key, Axis::Right)),
                _ => None,
            },
            ("agent-group", "built-in") => Some(Action::GroupFold { group: ListGroup::BuiltIn }),
            ("agent-group", "latest") => Some(Action::GroupFold { group: ListGroup::Latest }),
            ("agent-group", _) => Some(Action::GroupFold { group: ListGroup::Saved }),
            ("change-group", _) => {
                let area = serde_json::from_value(serde_json::json!(name)).ok();
                area.map(|area| Action::GroupFold { group: ListGroup::Changes(area) })
            }
            // By its repository (none: global).
            ("applet-group" | "factory-group", _) => {
                let repo = Some(name.to_string()).filter(|name| !name.is_empty());
                let of = if kind == "applet-group" { ListGroup::Apps } else { ListGroup::Factories };
                Some(Action::GroupFold { group: of(repo) })
            }
            ("task-heading", _) => {
                let heading = serde_json::from_value(serde_json::json!(name)).ok();
                heading.map(|heading| Action::ToggleGroup { heading })
            }
            ("task-snooze" | "task-hold" | "task-dismiss" | "task-clear", _) => {
                if let Some(id) = number {
                    self.click_row_button(kind, id, window, cx);
                }
                None
            }
            ("session" | "session-adopt" | "session-hide", _) => {
                if let Some((runner, id)) = name.split_once(':') {
                    self.click_session_control(kind, runner.into(), id.into(), window, cx);
                }
                None
            }
            ("sessions-hidden", _) => {
                self.click_hidden_line(window, cx);
                None
            }
            ("session-unhide", _) => {
                if let Some((runner, id)) = name.split_once(':') {
                    self.click_session_control(kind, runner.into(), id.into(), window, cx);
                }
                None
            }
            ("task-undo", _) => {
                self.click_undo(window, cx);
                None
            }
            ("task-new", _) => {
                self.new_task(window, cx);
                None
            }
            ("home", "new_task") | ("place-box", _) => {
                self.new_task(window, cx);
                None
            }
            // The tool strip and the way back: `draft:undo`, `draft:back`.
            ("draft", _) => {
                self.click_capture(name, window, cx);
                None
            }
            ("inspector" | "inspector-row" | "inspector-fold", _) => {
                self.click_inspector(kind, name, window, cx);
                None
            }
            // A factory's row, by its place: its file, as its click.
            ("factory", _) => number.and_then(|at| self.factory_open(at as usize)),
            ("row-menu", _) => {
                self.click_row_menu(name, window, cx);
                None
            }
            ("top", "fill") => Some(Action::FillDisplay),
            ("zen", _) => Some(Action::ZenLeave),
            // The bug button's label: a report starts as by its click (the core refuses one not the user's).
            ("top", "bug") => {
                self.error = self.bug_start(self.input, window, cx).err();
                None
            }
            ("top", "code") => {
                self.code_press(window, cx);
                None
            }
            ("side-rail", _) => {
                self.code_click(name, window, cx);
                None
            }
            ("top", _) => {
                if let Some((.., axis)) = SPLITS.iter().find(|(top, ..)| *top == name) {
                    self.top_button(*axis, window, cx);
                }
                None
            }
            ("header", _) => number.map(|pane| Action::Focus { pane }),
            ("unfilled-open", _) => number.map(|pane| Action::UnfilledOpen { pane }),
            ("calendar-day", _) => {
                let step = match name {
                    "back" => ottospace_core::calendar::DayStep::Back,
                    "forward" => ottospace_core::calendar::DayStep::Forward,
                    _ => ottospace_core::calendar::DayStep::Today,
                };
                Some(Action::CalendarDay { step })
            }
            // The core takes a Retry from the user alone.
            ("calendar-retry" | "calendar-band-retry", _) => Some(Action::CalendarRetry),
            ("status", _) => {
                self.click_status(name, window, cx);
                None
            }
            ("meeting-row-join", _) => name.parse().ok().map(|id| Action::CalendarJoin { id }),
            // An explorer's row (`explorer-row:3:2`) and its Hide ignored.
            ("explorer-row", _) => name.split_once(':').and_then(|(pane, row)| {
                Some(Action::ExplorerClick { pane: pane.parse().ok()?, row: row.parse().ok()? })
            }),
            ("explorer-ignored", _) => name.parse().ok().map(|pane| Action::ExplorerIgnored { pane }),
            // A stopped page's Reload (`page-reload:talk`, `page-reload:3`).
            ("page-reload", _) => {
                if name == "box" {
                    self.box_page_reload(cx);
                }
                let pane = if name == "talk" { Some(None) } else { name.parse().ok().map(Some) };
                if let Some(pane) = pane {
                    self.page_reload_press(pane, window, cx);
                }
                None
            }
            ("chromium-relaunch", _) => {
                self.relaunch(window, cx);
                None
            }
            ("viewer-browser", _) => number.map(|pane| Action::WebPopOut { pane }),
            // A breadcrumb's list (`crumb:3:1`), the keys in it.
            ("crumb", _) => {
                if let Some((pane, at)) =
                    name.split_once(':').and_then(|(p, at)| Some((p.parse().ok()?, at.parse().ok()?)))
                {
                    self.open_row_menu(ottospace_core::row_menu::MenuOf::Crumb(pane, at), true, window, cx);
                }
                None
            }
            // A moved block's label in a diff (`diff-moved:3:12`).
            ("diff-moved", _) => name
                .split_once(':')
                .and_then(|(pane, at)| Some(Action::DiffMoved { pane: pane.parse().ok()?, at: at.parse().ok()? })),
            // A steps page's, by its pane (`steps:3:next`).
            ("steps", _) => {
                if let Some((pane, id)) = name.split_once(':').and_then(|(pane, id)| Some((pane.parse().ok()?, id))) {
                    self.steps_press(pane, id, window, cx);
                }
                None
            }
            // A review list's row (`review-row:3:2`).
            ("review-row", _) => name
                .split_once(':')
                .and_then(|(pane, row)| Some(Action::ReviewClick { pane: pane.parse().ok()?, row: row.parse().ok()? })),
            _ => {
                match (kind, number) {
                    ("tab", Some(tab)) => self.select_tab(tab, window, cx),
                    ("tab-close", Some(tab)) => self.close_tab(tab, window, cx),
                    ("close", Some(pane)) => self.close_pane(pane, window, cx),
                    // A pane's tab: shown, or closed.
                    ("pane-tab", Some(pane)) => drop(self.dispatch(Action::Focus { pane }, self.input, window, cx)),
                    ("pane-tab-close", Some(pane)) => self.close_pane(pane, window, cx),
                    ("fit", Some(pane)) => self.fit_pane(pane, window, cx),
                    // A file pane's title: its menu, the keys on its first item.
                    ("title", Some(pane)) => {
                        self.open_row_menu(ottospace_core::row_menu::MenuOf::Title(pane), true, window, cx)
                    }
                    // The click a mouse also replays into the app has no place here.
                    ("pane", Some(pane)) => drop(self.choose_pane(pane, window, cx)),
                    _ => {}
                }
                None
            }
        };
        if let Some(action) = action {
            self.dispatch(action, self.input, window, cx);
        }
    }
}
