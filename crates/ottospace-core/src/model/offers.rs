//! A new window of a hosted app never splits a pane by itself (`rules::place`): it floats, and its
//! app's pane offers it (`Zoom opened “Chat” · ◫ ⊟ ×`: split right, split down, dismiss). Several
//! group in one chip (`Zoom opened 3 windows ▾`), whose list holds each. Only the user takes one.
//! Its title is drawn in the chip, never in the state while offered; once the user puts it in a
//! pane it is an app pane, whose title the state carries as every app pane's.
//! An app pane whose window closes while a window of its app is offered there stays, empty, and
//! offers it (`Zoom replaced its window · Bring it here ↵ ×`): the app remade its window.

use serde::Serialize;

use super::{Action, Effect, Kind, Model, PaneId};
use crate::layout::Axis;

/// Only the user puts a window an app opened by itself into a pane, or waves the offer away.
pub const USERS_ALONE: &str = "an offered window is the user's: only they put it in a pane or dismiss the offer";
/// Only ottospace says a window opened or closed.
pub const SHELLS_ALONE: &str = "only Taloplex reports a new window";

/// A window offered by its app's pane. In the state: the pane and the window id, never its title.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Offer {
    pub pane: PaneId,
    pub window: u32,
    #[serde(skip)]
    pub pid: i32,
    /// Drawn in the chip, never sent on the socket.
    #[serde(skip)]
    pub title: String,
    /// Why it is in no pane, in plain words: `no slot for this window`.
    #[serde(skip)]
    pub why: String,
    /// Its app, as the pane that first offered it names it: the offer moves to another of its panes.
    #[serde(skip)]
    pub app: (Option<String>, String),
    /// The way the user chose to split it in, once they took it: kept until it is in a pane.
    #[serde(skip)]
    pub split: Option<Axis>,
    /// Where it is and its kind: what tells it from a window of the same title (`same_title`).
    #[serde(skip)]
    pub frame: crate::ax::Frame,
    #[serde(skip)]
    pub subrole: String,
}

/// Where a window that would be offered went: the log's line says so (`Effect::Placed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placed {
    /// Its app's pane offers it: no slot selects it.
    Offer,
    /// Slot `slot` offers it (Manual), or takes it at its next look (Automatic).
    SlotOffer { slot: PaneId },
    /// Slot `slot`, Away, takes its window back.
    SlotReturn { slot: PaneId },
}

impl Placed {
    /// For the log: `offer`, `slot_offer`, `slot_return`.
    pub fn name(self) -> &'static str {
        match self {
            Placed::Offer => "offer",
            Placed::SlotOffer { .. } => "slot_offer",
            Placed::SlotReturn { .. } => "slot_return",
        }
    }

    pub fn slot(self) -> Option<PaneId> {
        match self {
            Placed::Offer => None,
            Placed::SlotOffer { slot } | Placed::SlotReturn { slot } => Some(slot),
        }
    }
}

impl Model {
    /// The newest offer of app pane `pane`, the one its header shows.
    pub fn offer_of(&self, pane: PaneId) -> Option<&Offer> {
        self.offers.iter().rev().find(|offer| offer.pane == pane)
    }

    /// Every offer of app pane `pane`, newest first: more than one, its chip groups them.
    pub fn offers_at(&self, pane: PaneId) -> Vec<&Offer> {
        self.offers.iter().rev().filter(|offer| offer.pane == pane).collect()
    }

    /// What tells each of `offers_at(pane)` from another of its title, in that order: drawn, never
    /// in the state.
    pub fn offer_details(&self, pane: PaneId) -> Vec<Option<String>> {
        let offers: Vec<_> = (self.offers_at(pane).into_iter())
            .map(|o| crate::same_title::Listed {
                window: o.window,
                title: &o.title,
                frame: o.frame,
                subrole: &o.subrole,
            })
            .collect();
        let displays: Vec<_> = self.displays.iter().map(|d| d.frame).collect();
        crate::same_title::details(&offers, &displays)
    }

    /// True if `pane`'s chip groups offers: several, and not a pane that waits (it has no chip).
    pub fn offer_groups(&self, pane: PaneId) -> bool {
        self.offers.iter().filter(|offer| offer.pane == pane).nth(1).is_some() && !self.offer_panes.contains(&pane)
    }

    /// True if `pane` is an empty pane that waits for a window its app remade: it offers it.
    pub fn offer_waits(&self, pane: PaneId) -> bool {
        self.offer_panes.contains(&pane) && self.offer_of(pane).is_some()
    }

    /// The window ↵ brings in: the one the focused waiting pane offers, while ottospace has the
    /// keyboard in normal mode.
    pub fn offer_enter(&self) -> Option<u32> {
        let id = self.focused.filter(|_| self.mode() == super::Mode::Normal && !self.keys)?;
        self.offer_of(id).filter(|_| self.offer_waits(id)).map(|offer| offer.window)
    }

    /// App pane `pane`'s window is gone while a window of its app is offered there: the pane stays,
    /// empty, and offers it. False: no offer there, and the pane closes as before.
    pub(super) fn offer_keeps(&mut self, pane: PaneId, effects: &mut Vec<Effect>) -> bool {
        if self.offer_of(pane).is_none() {
            return false;
        }
        if self.live == Some(pane) {
            self.leave(effects);
        }
        if self.listen.pane() == Some(pane) {
            self.listen_end(None, None, effects);
        }
        if let Some(p) = self.panes.iter_mut().find(|p| p.id == pane) {
            (p.kind, p.fit) = (Kind::Empty, None);
        }
        self.offer_panes.insert(pane);
        true
    }

    pub(super) fn offer_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            // The offer stays until its window is in a pane (`settle_offers`): a host that failed
            // (a busy app) can be tried again.
            Action::OfferAccept { window, axis } => {
                if let Some(offer) = self.offers.iter_mut().find(|offer| offer.window == window) {
                    offer.split = Some(axis);
                    effects.push(Effect::HostOffer { pane: offer.pane, pid: offer.pid, window });
                }
            }
            Action::OfferDismiss { window } => self.offers.retain(|offer| offer.window != window),
            // Only a chip that groups offers has a list; ▾ again closes it. The pane's live
            // window would cover it: it leaves live mode.
            Action::OfferList { pane } => {
                self.offer_list = Some(pane).filter(|id| self.offer_list != Some(*id) && self.offer_groups(*id));
                if self.offer_list.is_some() && self.live == Some(pane) {
                    self.leave(effects);
                }
            }
            // The shell's alone from here: a key or click of the user's reports no window.
            _ if self.by_user => {}
            Action::WindowOffered { pane, seen, why } => {
                let Some(Kind::App { bundle, name, .. }) = self.pane(pane).map(|p| p.kind.clone()) else { return };
                // A slot comes first: its own window back, or one it offers (`docs/ai/slots.md`).
                let window = seen.window;
                let placed = match self.slot_new_window((bundle.as_deref(), &name), &seen, effects) {
                    Some((slot, true)) => Placed::SlotReturn { slot },
                    Some((slot, false)) => Placed::SlotOffer { slot },
                    None => {
                        self.offers.retain(|offer| offer.window != window);
                        let crate::slot::Seen { pid, title, frame, subrole, .. } = seen;
                        let app = (bundle.clone(), name.clone());
                        self.offers.push(Offer { pane, window, pid, title, why, app, split: None, frame, subrole });
                        Placed::Offer
                    }
                };
                effects.push(Effect::Placed { window, placed });
            }
            Action::OfferGone { window } => self.offers.retain(|offer| offer.window != window),
            _ => {}
        }
    }

    /// After every step: an offer lasts while its window is in no pane. One whose pane closed, or
    /// holds another app now, moves to another pane of its app; with none left, it goes (the
    /// window floats on). A waiting pane is one while it is empty and offers something.
    pub(super) fn settle_offers(&mut self) {
        let waited = self.offer_panes.clone();
        let panes = &self.panes;
        self.offer_panes.retain(|id| panes.iter().any(|p| p.id == *id && p.kind == Kind::Empty));
        let held = |w: u32| panes.iter().any(|p| matches!(p.kind, Kind::App { window, .. } if window == w));
        let of_app = |id: PaneId, app: &(Option<String>, String)| {
            panes.iter().any(|p| {
                p.id == id
                    && matches!(&p.kind, Kind::App { bundle, name, .. }
                        if crate::marks::same_app((bundle.as_deref(), name), (app.0.as_deref(), &app.1)))
            })
        };
        let waiting = &self.offer_panes;
        let mut offers = std::mem::take(&mut self.offers);
        offers.retain_mut(|offer| {
            if held(offer.window) {
                return false;
            }
            if of_app(offer.pane, &offer.app) || waiting.contains(&offer.pane) {
                return true;
            }
            // Its pane went: the newest other pane of its app offers it.
            let other = panes.iter().rev().find(|p| of_app(p.id, &offer.app)).map(|p| p.id);
            other.map(|id| offer.pane = id).is_some()
        });
        self.offers = offers;
        let offers = &self.offers;
        self.offer_panes.retain(|id| offers.iter().any(|offer| offer.pane == *id));
        // A mark kept its place while the pane waited: it follows its app's window back in, and
        // stands for none if the wait ended any other way (dismissed, or filled with something else).
        for id in waited.difference(&self.offer_panes) {
            if let Some(pane) = self.panes.iter().find(|p| p.id == *id) {
                self.marks.forget_unlike(pane);
            }
        }
        // A list lasts while its chip groups offers, and its pane's window is not over it.
        self.offer_list = self.offer_list.filter(|id| self.offer_groups(*id) && self.live != Some(*id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Axis::{Down, Right};
    use crate::layout::Node;
    use crate::model::Origin;

    fn app(window: u32) -> Kind {
        Kind::App { window, title: "Main".into(), bundle: Some("us.zoom.xos".into()), name: "zoom.us".into() }
    }

    /// Window `window` of process 7, a standard one titled `title`, opened beside pane `pane`.
    fn new_window(pane: PaneId, window: u32, title: &str) -> Action {
        sized_window(pane, window, title, 800., 600.)
    }

    /// As `new_window`, `w`×`h` points.
    fn sized_window(pane: PaneId, window: u32, title: &str, w: f64, h: f64) -> Action {
        let (subrole, frame) = ("AXStandardWindow".into(), crate::ax::Frame::new(0., 0., w, h));
        let seen = crate::slot::Seen { pid: 7, window, title: title.into(), subrole, frame, ..Default::default() };
        Action::WindowOffered { pane, seen, why: "no slot".into() }
    }

    /// Zoom's pane 1, and window 9 it opened by itself, offered.
    fn offered() -> Model {
        offered_by(Origin::User)
    }

    /// As `offered`, its pane opened by `origin`: a client's is no place of the user's, so with
    /// its window gone it waits empty, offering, where the user's would wait as a slot.
    fn offered_by(origin: Origin) -> Model {
        let mut m = Model::default();
        m.update(Action::Open { kind: app(1), axis: Right, beside: None }.sent_by(origin));
        let offer = new_window(1, 9, "Zoom SECRET Meeting");
        m.update(offer.sent_by(Origin::System));
        m
    }

    #[test]
    fn a_new_window_is_offered_and_split_in_only_by_the_users_accept() {
        let mut m = offered();
        assert_eq!(m.offer_of(1).map(|offer| offer.window), Some(9));
        assert_eq!(m.panes.len(), 1, "no split by itself");
        // A client's accept or dismiss is refused, with a reason, and does nothing.
        for action in [Action::OfferAccept { window: 9, axis: Right }, Action::OfferDismiss { window: 9 }] {
            for origin in [Origin::Socket, Origin::System] {
                assert_eq!(m.refusal(&action, origin), Some(USERS_ALONE));
                assert!(m.update(action.clone().sent_by(origin)).is_empty());
            }
        }
        assert_eq!(m.offers.len(), 1);
        // The user's asks the shell to host it beside its app's pane; the offer goes.
        let effects = m.update(Action::OfferAccept { window: 9, axis: Right });
        assert!(effects.contains(&Effect::HostOffer { pane: 1, pid: 7, window: 9 }), "{effects:?}");
        // Kept until the window is in a pane: a failed host can be tried again.
        assert_eq!(m.offers.len(), 1);
        m.update(Action::Adopt { kind: app(9), beside: Some(1), seen: None }.sent_by(Origin::System));
        assert!(m.offers.is_empty());
    }

    #[test]
    fn an_offer_goes_when_dismissed_closed_hosted_or_its_pane_closes() {
        let mut m = offered();
        m.update(Action::OfferDismiss { window: 9 });
        assert!(m.offers.is_empty(), "dismissed: it stays floating");
        let mut m = offered();
        m.update(Action::OfferGone { window: 9 }.sent_by(Origin::System));
        assert!(m.offers.is_empty(), "its window closed");
        // Put in a pane some other way: in a pane, it is offered no more.
        let mut m = offered();
        m.update(Action::Open { kind: app(9), axis: Right, beside: None });
        assert!(m.offers.is_empty());
        let mut m = offered();
        m.update(Action::Close { pane: Some(1) });
        assert!(m.offers.is_empty());
    }

    #[test]
    fn only_the_shell_offers_and_the_state_never_holds_the_title() {
        let mut m = Model::default();
        m.update(Action::Open { kind: app(1), axis: Right, beside: None });
        let offer = new_window(1, 9, "x");
        assert_eq!(m.refusal(&offer, Origin::Socket), Some(SHELLS_ALONE));
        assert_eq!(m.refusal(&Action::OfferGone { window: 9 }, Origin::Socket), Some(SHELLS_ALONE));
        m.update(offer.clone());
        assert!(m.offers.is_empty(), "the user's key reports no window");
        // Of a pane that is no app pane: none.
        m.update(new_window(5, 9, "x").sent_by(Origin::System));
        assert!(m.offers.is_empty());
        let m = offered();
        let state = serde_json::to_string(&m).unwrap_or_default();
        assert!(state.contains(r#""offers":[{"pane":1,"window":9}]"#), "{state}");
        assert!(!state.contains("SECRET"), "{state}");
    }

    /// Zoom's meeting opens two windows of one title: the list tells them apart by size, newest
    /// first as listed; a unique title gets nothing. Neither title nor detail is in the state.
    #[test]
    fn offers_of_one_title_are_told_apart_and_the_state_holds_neither() {
        let mut m = Model::default();
        m.update(Action::Open { kind: app(1), axis: Right, beside: None });
        m.update(sized_window(1, 9, "Zoom SECRET Meeting", 1280., 800.).sent_by(Origin::System));
        m.update(sized_window(1, 10, "Zoom SECRET Meeting", 320., 240.).sent_by(Origin::System));
        m.update(sized_window(1, 11, "Chat", 320., 240.).sent_by(Origin::System));
        let said = m.offer_details(1);
        assert_eq!(said, [None, Some("small · 320×240".into()), Some("large · 1280×800".into())]);
        let state = serde_json::to_string(&m).unwrap_or_default();
        assert!(!state.contains("SECRET") && !state.contains("320") && !state.contains("AXStandard"), "{state}");
    }

    /// A mark of a pane whose window went while it offers another: it keeps the place while the
    /// pane waits, follows the offered window in, and stands for none once the wait ends without it.
    #[test]
    fn a_mark_waits_with_its_pane_and_follows_the_window_brought_in() {
        let marked = || {
            let mut m = offered_by(Origin::Socket);
            m.update(Action::MarkToggle { of: crate::marks::MarkOf::Pane(None), uid: "u1".into(), cwds: vec![] });
            m.update(Action::WindowGone { pane: 1, app_running: true, at: 0, was: None }.sent_by(Origin::System));
            assert!(m.offer_waits(1));
            m
        };
        let open = |m: &Model| m.marks.list.first().and_then(|mark| m.mark_pane(mark));
        let mut m = marked();
        assert_eq!(open(&m), None, "an empty pane shows no app");
        let Kind::App { bundle, name, .. } = app(9) else { unreachable!() };
        let meeting = Kind::App { window: 9, title: "Meeting".into(), bundle, name };
        m.update(Action::Fill { pane: 1, kind: meeting }.sent_by(Origin::System));
        assert_eq!(open(&m), Some(1), "its app's window, though of another title");
        let live = |m: &Model| m.marks.list.first().and_then(|mark| mark.live);
        let mut m = marked();
        assert_eq!(live(&m), Some(1));
        m.update(Action::OfferDismiss { window: 9 });
        assert_eq!(live(&m), None, "dismissed: the place is no longer kept");
        let mut m = marked();
        m.update(Action::Fill { pane: 1, kind: Kind::Terminal }.sent_by(Origin::System));
        assert_eq!(live(&m), None, "filled with something else");
    }

    #[test]
    fn a_window_offered_again_is_offered_once() {
        let mut m = offered();
        m.update(new_window(1, 9, "b").sent_by(Origin::System));
        m.update(new_window(1, 10, "c").sent_by(Origin::System));
        assert_eq!(m.offers.iter().map(|o| o.window).collect::<Vec<_>>(), [9, 10]);
        assert_eq!(m.offer_of(1).map(|o| o.title.as_str()), Some("c"), "the newest shows");
    }

    /// The app remade its window (closed it, opened another): the pane stays, empty, and offers
    /// the new one. Only the user's Bring it here (↵) fills it; × closes the pane.
    #[test]
    fn a_pane_whose_window_the_app_remade_waits_empty_and_offers_the_new_one() {
        let mut m = offered_by(Origin::Socket);
        m.update(Action::WindowGone { pane: 1, app_running: true, at: 0, was: None }.sent_by(Origin::System));
        assert_eq!(m.pane(1).map(|p| p.kind.clone()), Some(Kind::Empty), "kept, empty");
        assert!(m.offer_waits(1) && m.offer_of(1).is_some_and(|o| o.window == 9));
        m.update(Action::Focus { pane: 1 });
        assert_eq!(m.offer_enter(), Some(9));
        // Its ↵ stays its own under Ask's answer.
        m.update(Action::AskBarSubmit { text: "what is next?".into() }.sent_by(Origin::User));
        let answer = Ok(r#"{"do":"none","why":"unsure"}"#.into());
        m.update(Action::AskBarRouted { id: 1, answer, given: Default::default() }.sent_by(Origin::System));
        assert!(m.ask_bar().is_some_and(|bar| bar.said.is_some()) && !m.ask_enter_makes());
        // Bring it here asks the shell to host it in that pane.
        let effects = m.update(Action::OfferAccept { window: 9, axis: Right });
        assert!(effects.contains(&Effect::HostOffer { pane: 1, pid: 7, window: 9 }), "{effects:?}");
        m.update(Action::Fill { pane: 1, kind: app(9) }.sent_by(Origin::System));
        assert!(m.offers.is_empty() && !m.offer_waits(1));
        // ×: the pane closes, the window floats on.
        let mut m = offered_by(Origin::Socket);
        m.update(Action::WindowGone { pane: 1, app_running: true, at: 0, was: None }.sent_by(Origin::System));
        m.update(Action::Close { pane: Some(1) });
        assert!(m.pane(1).is_none() && m.offers.is_empty());
        // With no offer, a pane a client put the window in closes as before (the user's waits as a slot).
        let mut m = Model::default();
        m.update(Action::Open { kind: app(1), axis: Right, beside: None }.sent_by(Origin::Socket));
        m.update(Action::WindowGone { pane: 1, app_running: true, at: 0, was: None }.sent_by(Origin::System));
        assert!(m.pane(1).is_none());
    }

    /// A pane that waits with an offer, alone in its tab, is no lone empty pane: ⌘D splits beside
    /// it and a Repos row's terminal goes to a tab of its own; the offer stays.
    #[test]
    fn a_waiting_panes_offer_is_kept_by_cmd_d_and_a_repos_click() {
        // A client's pane: the user's would wait as a slot, not empty.
        let mut m = offered_by(Origin::Socket);
        m.update(Action::WindowGone { pane: 1, app_running: true, at: 0, was: None }.sent_by(Origin::System));
        m.update(Action::Focus { pane: 1 });
        assert!(!m.lone_empty(1));
        m.update(Action::Split { axis: Right, kind: Kind::Terminal });
        assert_eq!(m.layout.as_ref().map(Node::leaves), Some(vec![1, 2]));
        m.update(Action::Focus { pane: 1 });
        let path = "/code/app".to_string();
        let repo = crate::repos::Repo { name: "app".into(), path: path.clone(), branch: None, worktrees: Vec::new() };
        m.update(Action::SetRepos { repos: vec![repo] });
        let tabs = m.tabs.len();
        m.update(Action::OpenRepo { path, axis: Right });
        assert_eq!((m.tabs.len(), m.pane(1).map(|p| p.kind.clone())), (tabs + 1, Some(Kind::Empty)));
        assert!(m.offer_waits(1));
    }

    /// No offer vanishes while its app has a pane: one whose pane closes moves to another of its app.
    #[test]
    fn an_offer_whose_pane_closes_moves_to_another_pane_of_its_app() {
        let mut m = offered();
        m.update(Action::Open { kind: app(2), axis: Right, beside: None });
        m.update(Action::Close { pane: Some(1) });
        assert_eq!(m.offers.iter().map(|o| (o.pane, o.window)).collect::<Vec<_>>(), [(2, 9)]);
        // Another app in its place takes no offer: it moves on, or goes.
        let mut m = offered();
        let other = Kind::App { window: 3, title: "x".into(), bundle: None, name: "Slack".into() };
        m.update(Action::Close { pane: Some(1) });
        m.update(Action::Open { kind: other, axis: Right, beside: None });
        assert!(m.offers.is_empty());
    }

    /// The owner's call: each offer splits right or down, as the user picks; a client's pick is refused.
    #[test]
    fn an_offer_splits_the_way_the_user_picks() {
        let mut m = offered();
        let down = Action::OfferAccept { window: 9, axis: Down };
        assert_eq!(m.refusal(&down, Origin::Socket), Some(USERS_ALONE));
        assert!(m.update(down.clone()).contains(&Effect::HostOffer { pane: 1, pid: 7, window: 9 }));
        m.update(Action::Adopt { kind: app(9), beside: Some(1), seen: None }.sent_by(Origin::System));
        let below = Node::Split { axis: Down, ratio: 0.5, a: Box::new(Node::Leaf(1)), b: Box::new(Node::Leaf(2)) };
        assert_eq!(m.layout, Some(below), "split down, as picked");
        assert_eq!(m.focused, Some(1), "the focus stays where it was");
        // Untaken, a window the app opened splits right, as before (a `split` rule's).
        let mut m = offered();
        m.update(Action::Adopt { kind: app(10), beside: Some(1), seen: None }.sent_by(Origin::System));
        assert!(matches!(m.layout, Some(Node::Split { axis: Right, .. })), "{:?}", m.layout);
    }

    /// Several offers of one pane group in its chip; ▾ (the user's) opens their list, which lasts
    /// while more than one is left.
    #[test]
    fn several_offers_group_and_their_list_opens_only_for_the_user() {
        let mut m = offered_by(Origin::Socket);
        m.update(Action::OfferList { pane: 1 });
        assert_eq!(m.offer_list, None, "one offer: no list");
        m.update(new_window(1, 10, "b").sent_by(Origin::System));
        m.update(new_window(1, 11, "c").sent_by(Origin::System));
        assert_eq!(m.offers_at(1).iter().map(|o| o.window).collect::<Vec<_>>(), [11, 10, 9], "newest first");
        let list = Action::OfferList { pane: 1 };
        assert_eq!(m.refusal(&list, Origin::Socket), Some(USERS_ALONE));
        m.update(list.clone().sent_by(Origin::Socket));
        assert_eq!(m.offer_list, None);
        m.update(list.clone());
        assert_eq!(m.offer_list, Some(1));
        let state = serde_json::to_string(&m).unwrap_or_default();
        assert!(state.contains(r#""offer_list":1"#) && !state.contains("SECRET"), "{state}");
        // One dismissed: two left, still open. Another: one left, it closes.
        m.update(Action::OfferDismiss { window: 10 });
        assert_eq!(m.offer_list, Some(1));
        m.update(Action::OfferGone { window: 11 }.sent_by(Origin::System));
        assert_eq!(m.offer_list, None);
        // ▾ again closes it.
        m.update(new_window(1, 12, "d").sent_by(Origin::System));
        m.update(list.clone());
        m.update(list.clone());
        assert_eq!(m.offer_list, None);
        // The pane's live window would cover the list: opening it leaves live mode, entering closes it.
        m.update(Action::Enter { pane: 1 });
        assert!(m.update(list.clone()).contains(&Effect::Parked(1)));
        assert_eq!((m.offer_list, m.live), (Some(1), None));
        m.update(Action::Enter { pane: 1 });
        assert_eq!((m.offer_list, m.live), (None, Some(1)));
        m.update(Action::Leave);
        // Its pane's window went: the pane waits, with no chip, so no list.
        m.update(list.clone());
        m.update(Action::WindowGone { pane: 1, app_running: true, at: 0, was: None }.sent_by(Origin::System));
        assert!(m.offer_waits(1));
        assert_eq!(m.offer_list, None);
        m.update(list);
        assert_eq!(m.offer_list, None, "a waiting pane has no list");
    }
}
