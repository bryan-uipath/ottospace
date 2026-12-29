//! Comment anywhere: the user points at any window on screen, the block of its accessibility tree
//! under the pointer is outlined (`crate::block`), ↑/↓ size it, a click takes it into the new-task
//! box as a pill; a drag draws a box instead, where the tree has no good block. The shell finds the window under the pointer and reads its tree; what is picked
//! is decided here. See `docs/ai/comment-anywhere.md`. Who may send each action: `Model::refusal`.

use serde::{Deserialize, Serialize};

use std::collections::BTreeMap;

use super::web::Page;
use super::{Action, Effect, Kind, Model, PaneId};
use crate::applets::Spot;
use crate::ax::{Frame, Node};
use crate::ax_mode::Family;
use crate::block::Pick;
use crate::capture::{MAX_MATERIALS, Shape, Source};
use crate::talk::Subject;

/// Why the composer's 💬 starts nothing: its picture is the comment, and pictures are not kept.
pub const NO_PICTURES: &str = "Pictures are off (\"capture\": {\"keep_images\": false}): a comment needs one";

/// Why a take joins no task.
const FULL: &str = "The new task has all the captures it takes: send it, or take one out";
/// Why a client's comment action is refused: it would see or take what is on the user's screen.
pub const USERS_ALONE: &str = "only the user comments: starts, points, sizes, takes or ends one";
/// Why a client's tree is refused: only ottospace reads a window's tree.
pub const SHELLS_ALONE: &str = "only Taloplex reads the tree of the window under the pointer";

/// How far the pointer goes with the button down, across or down, before it draws a box: less is a click.
const DRAG_FROM: f64 = 6.;
/// The smallest side of a box drawn: a thinner one takes nothing.
const DRAWN_MIN: f64 = 8.;
/// The role of a box drawn, where a block's is its accessibility role.
const DRAWN: &str = "box drawn by the user";

/// The frontmost window under the pointer, as the shell found it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScreenWindow {
    /// Its `CGWindowID`.
    pub id: u32,
    pub pid: i32,
    /// Global points.
    pub frame: Frame,
    pub source: Source,
    /// The window rules say to leave it alone: never read or picked.
    pub ignored: bool,
    /// What its app is built with: an Electron or Chromium one shows its full tree only once asked
    /// (`crate::ax_mode`).
    #[serde(default)]
    pub family: Family,
    /// To be read again at this look, though the pointer is on it still: ottospace's own always (its
    /// tree changes as it is drawn), another's when the shell says it is due.
    #[serde(default)]
    pub live: bool,
    /// ottospace's own: its tree is what it drew, so what the tree calls a pane is one.
    #[serde(default)]
    pub own: bool,
}

/// The block outlined, for the state and the overlay: where and what, never its text.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Outline {
    pub window: u32,
    /// Global points.
    pub frame: Frame,
    pub role: String,
}

/// Comment mode, while it is on.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Comment {
    /// The block a click would take, or the box being drawn.
    pub outline: Option<Outline>,
    /// The window under the pointer has no tree yet: it is being read.
    pub reading: bool,
    /// The window under the pointer is of an app building its full accessibility tree, asked by
    /// ottospace (`crate::ax_mode`): it is read again once built.
    pub building: bool,
    /// Whether that app's tree is whole is not known yet (checked, or building): no block outlined, as
    /// its thin tree's would be wrong (Chrome's page is one empty group until it fills).
    pub refining: bool,
    /// The window under the pointer, and its tree once read (`truncated`: cut by the reader's limits).
    #[serde(skip)]
    pub(crate) under: Option<ScreenWindow>,
    #[serde(skip)]
    pub(crate) tree: Option<(Node, bool)>,
    #[serde(skip)]
    point: Option<[f64; 2]>,
    #[serde(skip)]
    pick: Option<Pick>,
    /// Where the pointer was when ↑ or ↓ sized the pick: kept there, whatever is read again.
    #[serde(skip)]
    sized: Option<[f64; 2]>,
    /// The box being drawn, by where the drag began: outlined in place of a block, cut to the window.
    #[serde(skip)]
    drawn: Option<([f64; 2], Frame)>,
    /// The read asked last: only its answer is taken (an older one may come after it).
    #[serde(skip)]
    pub(crate) read: u64,
    /// The draft's name and word, made by the shell, for a box that has no draft yet.
    #[serde(skip)]
    pub(crate) draft: String,
    #[serde(skip)]
    pub(crate) word: String,
    #[serde(skip)]
    pub(crate) images: bool,
    /// Started in the new-task box: the take is its pill, whatever it is of.
    #[serde(skip)]
    boxed: bool,
    /// Started by a conversation's 💬: the take joins its draft, not the new-task box.
    #[serde(skip)]
    chat: Option<Subject>,
    /// Started by Design's line (its id): the take is what its next comment is about.
    #[serde(skip)]
    pub design: Option<u64>,
    /// Each app whose window the pointer went over (not one the rules ignore), by process: its
    /// name, bundle and family. Each is a reason for its accessibility mode while the mode lasts.
    #[serde(skip)]
    pub(crate) apps: BTreeMap<i32, (String, Option<String>, Family)>,
}

impl Comment {
    /// Pick again at the last point in the tree held; the outline follows.
    pub(super) fn repick(&mut self) {
        let held = self.under.as_ref().zip(self.tree.as_ref()).filter(|(under, _)| !under.ignored && !self.refining);
        let pick = held.zip(self.point).and_then(|((_, (root, _)), point)| Pick::at(root, point));
        let sized = self.pick.take().filter(|_| self.sized == self.point);
        self.pick = pick.map(|pick| match sized {
            Some(sized) => pick.sized_as(&sized),
            None => pick,
        });
        self.outline_again();
    }

    /// A box is being drawn on a window found: the drag stays that window's, whatever comes over it.
    pub fn drawing(&self) -> bool {
        self.drawn.is_some() && self.under.is_some()
    }

    /// The window under the pointer, or a drag's.
    pub fn window(&self) -> Option<&ScreenWindow> {
        self.under.as_ref()
    }

    /// Whether its tree was read.
    pub fn has_tree(&self) -> bool {
        self.tree.is_some()
    }

    fn outline_again(&mut self) {
        let window = self.under.as_ref().map(|under| under.id);
        if let Some((_, drawn)) = self.drawn {
            let under = self.under.as_ref().filter(|under| !under.ignored);
            let cut = under.map(|w| Outline { window: w.id, frame: drawn.clip(&w.frame), role: DRAWN.into() });
            self.outline = cut.filter(|cut| cut.frame.w >= DRAWN_MIN && cut.frame.h >= DRAWN_MIN);
            return;
        }
        let block = self.pick.as_ref().map(Pick::block);
        self.outline = window.zip(block).map(|(window, b)| Outline { window, frame: b.frame, role: b.role.clone() });
    }
}

impl Model {
    pub(super) fn comment_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        // The tree is the shell's news, never the user's hand; the rest is the user's alone.
        if matches!(action, Action::CommentTree { .. } | Action::CommentPictured { .. }) == self.by_user {
            return;
        }
        match action {
            // Under the Curtain nothing on screen is shown or picked.
            Action::CommentStart { .. } if self.curtain.is_some() => {}
            Action::CommentStart { chat: true, .. } if self.comment.is_some() => {}
            // Its picture is the comment: none while pictures are not kept (`capture.keep_images`).
            Action::CommentStart { images: false, chat: true, .. } => {
                effects.push(Effect::Notice { text: NO_PICTURES.into() })
            }
            // The shown conversation's 💬: only a draft that takes one more image.
            Action::CommentStart { draft, word, images, chat: true } => {
                let Some(subject) = self.shown_draft_chat().map(|chat| chat.subject.clone()) else { return };
                if let Err(why) = self.chat_room(&subject) {
                    return effects.push(Effect::Notice { text: why.into() });
                }
                self.comment = Some(Comment { draft, word, images, chat: Some(subject), ..Comment::default() });
                effects.push(Effect::CommentOverlay { on: true });
            }
            Action::CommentPictured { chat, image } => self.comment_pictured(&chat, image, effects),
            Action::CommentStart { draft, word, images, chat: false } => {
                // A ✎ round marks the box's draft.
                if self.comment.is_some() || self.pen_marking() {
                    return;
                }
                self.comment =
                    Some(Comment { draft, word, images, boxed: self.compose.is_some(), ..Comment::default() });
                effects.push(Effect::CommentOverlay { on: true });
            }
            Action::CommentPoint { at, window } => {
                let Some(comment) = &mut self.comment else { return };
                // A drag stays its window's. That window's title may be new; ignored now, the drag is over.
                if comment.drawing() {
                    let Some(under) = &mut comment.under else { return };
                    match &window {
                        Some(w) if w.id == under.id && w.ignored => comment.drawn = None,
                        Some(w) if w.id == under.id => return under.source = w.source.clone(),
                        _ => return,
                    }
                }
                comment.point = Some(at);
                // Design's is of ottospace's own window: no other is read, whatever `capture.ax` says.
                let window = window.filter(|w| w.own || comment.design.is_none());
                // A window moved, or no longer ignored, is read again: its tree's frames are of where it was.
                let key = |w: &ScreenWindow| (w.id, w.frame, w.ignored);
                if comment.under.as_ref().map(key) != window.as_ref().map(key) {
                    comment.tree = None;
                    comment.reading = window.as_ref().is_some_and(|w| !w.ignored);
                    if let Some(w) = window.as_ref().filter(|w| !w.ignored) {
                        comment.read += 1;
                        effects.push(Effect::CommentRead { window: w.id, pid: w.pid, read: comment.read });
                        if let Source::App { name, bundle, .. } = &w.source {
                            comment.apps.insert(w.pid, (name.clone(), bundle.clone(), w.family));
                        }
                    }
                }
                // A live window, still under: read again, its last tree held meanwhile.
                else if let Some(w) = window.as_ref().filter(|w| w.live && !w.ignored) {
                    comment.read += 1;
                    effects.push(Effect::CommentRead { window: w.id, pid: w.pid, read: comment.read });
                }
                comment.under = window;
                comment.repick();
            }
            Action::CommentTree { window, read, root, truncated } => {
                let Some(comment) = &mut self.comment else { return };
                if comment.read == read
                    && comment.under.as_ref().is_some_and(|under| under.id == window && !under.ignored)
                {
                    (comment.tree, comment.reading) = (Some((root, truncated)), false);
                    comment.repick();
                }
            }
            Action::CommentWiden | Action::CommentNarrow => {
                let Some(comment) = &mut self.comment else { return };
                comment.sized = comment.point;
                if let Some(pick) = &mut comment.pick {
                    let _ = if action == Action::CommentWiden { pick.widen() } else { pick.narrow() };
                }
                comment.outline_again();
            }
            Action::CommentDraw { from, to } => {
                let Some(comment) = &mut self.comment else { return };
                let (w, h) = ((to[0] - from[0]).abs(), (to[1] - from[1]).abs());
                // One whose end was never heard is over.
                comment.drawn.take_if(|(began, _)| *began != from);
                // Once drawing, back near the start is a thin box, not a click.
                if comment.drawn.is_some() || w.max(h) >= DRAG_FROM {
                    comment.drawn = Some((from, Frame::new(from[0].min(to[0]), from[1].min(to[1]), w, h)));
                }
                comment.outline_again();
            }
            Action::CommentTake => self.comment_take(effects),
            Action::CommentEnd => {
                let Some(comment) = self.comment.take() else { return };
                effects.push(Effect::CommentOverlay { on: false });
                if let Some(id) = comment.design {
                    self.design_pointed(id, None, effects);
                }
            }
            _ => {}
        }
    }

    /// The 💬 of Design `id`'s line: the mode, its take for that line.
    pub(super) fn comment_design(&mut self, id: u64, effects: &mut Vec<Effect>) {
        if self.comment.is_none() && self.curtain.is_none() {
            self.comment = Some(Comment { design: Some(id), ..Comment::default() });
            effects.push(Effect::CommentOverlay { on: true });
        }
    }

    /// The click, or a drag's end: the block or box outlined goes into the new-task box as a pill, or a conversation's
    /// draft as a picture with its note, or is what Design's next comment is about (on an app, it opens in Design), and the
    /// mode ends.
    fn comment_take(&mut self, effects: &mut Vec<Effect>) {
        let Some(comment) = self.comment.take_if(|c| c.outline.is_some()) else {
            // A box too thin, or on no window: the drag is over, the mode goes on.
            if let Some(comment) = &mut self.comment {
                comment.drawn = None;
                comment.outline_again();
            }
            return;
        };
        effects.push(Effect::CommentOverlay { on: false });
        if let Some(id) = comment.design {
            let pane = self.design.as_ref().map(|design| design.pane);
            let point = comment.point.filter(|_| comment.drawn.is_none());
            let own = comment.under.as_ref().is_some_and(|under| under.own);
            let spot = pane.zip(comment.outline).zip(comment.tree).filter(|_| own);
            let spot = spot.and_then(|((pane, block), (root, _))| Spot::of(&root, pane, &block, point));
            return self.design_pointed(id, Some(spot), effects);
        }
        // On an app of the user's: a change to it, said in its own pane. From a box or a conversation: theirs.
        if comment.chat.is_none()
            && !comment.boxed
            && let Some((pane, spot)) = self.app_pointed(&comment)
        {
            return self.design_from(pane, spot, effects);
        }
        // A conversation's: only while its draft still takes one more image (it may have gone or filled).
        if let Some(why) = comment.chat.as_ref().and_then(|chat| self.chat_room(chat).err()) {
            return effects.push(Effect::Notice { text: why.into() });
        }
        // A full draft takes no more; an app's comment, above, is none of its.
        let full = self.capture.as_ref().is_some_and(|bar| bar.materials.len() >= MAX_MATERIALS);
        if comment.chat.is_none() && full {
            return effects.push(Effect::Notice { text: FULL.into() });
        }
        // The box comes forward: what lies over the workspace gives way, as for the capture key.
        if comment.chat.is_none() {
            self.clear_overlays();
        }
        let (Some(under), Some(outline)) = (comment.under, comment.outline) else { return };
        // A box can be drawn before the tree is read or whole: its text is then said to be cut.
        let (root, truncated) = comment.tree.unwrap_or((Node::default(), true));
        let truncated = truncated || comment.refining;
        let (window, size) = (under.id, [under.frame.w, under.frame.h]);
        let guess = match &under.source {
            Source::App { title, .. } if !under.own => self.repo_in_title(title),
            _ => None,
        };
        let taken = crate::capture_model::BlockTaken { under, root, truncated, block: outline.frame };
        let Some(chat) = comment.chat else {
            self.capture_block(taken, (comment.draft, comment.word), comment.images, effects);
            // The window's title names a listed repository (a GitHub tab's `UiPath/app`): the box's
            // repository, unless one is chosen already.
            let chosen = self.compose_draft().is_none_or(|draft| draft.repo.is_some()) || self.compose_picked.no_repo;
            // Only a box that shows its repository: a new agent's has none, a new app's says where it is written.
            let shows = self.compose_agent.is_none() && self.compose_applet.is_none();
            if !chosen && shows && guess.is_some() && self.compose_picked.repo != guess {
                // Paths read for the line were of the old place: read again there, as a pick does.
                self.compose_picked.repo = guess;
                (self.known.paths, self.known_line) = (Vec::new(), None);
            }
            return;
        };
        let Some(material) = taken.material(1, self.now) else { return };
        let Some(&Shape::Box { rect }) = material.marks.shapes.first() else { return };
        let note = crate::capture::comment_note(&material, &outline.role, &comment.word);
        // Its draft waits for the picture: ↵ meanwhile would send the message without it.
        if let Some(chat) = self.chat_mut(&chat) {
            chat.commenting += 1;
        }
        effects.push(Effect::CommentPicture { chat, window, size, rect, note });
    }

    /// The app's pane `comment` takes, and the part of its page: none where the page named none (not loaded).
    fn app_pointed(&self, comment: &Comment) -> Option<(PaneId, Option<Spot>)> {
        // What lies over the workspace is what was pointed at, not the app under it.
        let over = self.keys || self.picker.is_some() || self.palette.is_some() || self.quick_look.is_some();
        comment.under.as_ref().filter(|under| under.own && self.applets.on && !over)?;
        let (block, (root, _)) = (comment.outline.as_ref()?, comment.tree.as_ref()?);
        // A box drawn is where its drag began.
        let at = comment.point?;
        let chain = crate::block::nodes(root, &crate::block::chain_at(root, at)?)?;
        // A page's own parts have an identifier, and its words: they name no pane and no control.
        let mut said = chain.iter().filter(|node| node.identifier.is_none());
        let of = |node: &Node| node.description.as_ref()?.strip_prefix("pane ")?.parse::<PaneId>().ok();
        let (pane, shown) = said.find_map(|node| Some((of(node)?, node.frame?)))?;
        // A control over it is ottospace's; the pane's own is it. A box over its edge is of more than the app.
        let own = format!("control pane:{pane}");
        let control = said.filter_map(|node| node.description.as_ref()).any(|d| d.starts_with("control ") && *d != own);
        if control || !shown.holds(&block.frame) {
            return None;
        }
        let app = matches!(self.pane(pane)?.kind, Kind::Page { page: Page::App { .. } });
        let point = comment.point.filter(|_| comment.drawn.is_none());
        app.then(|| (pane, Spot::of(root, pane, block, point)))
    }

    /// A comment's picture, kept by the shell: it joins `chat`'s draft if that still takes it; else
    /// its file goes (the shell's news: no notice; the draft filled since the click).
    fn comment_pictured(&mut self, chat: &Subject, image: Option<crate::tasks::Pasted>, effects: &mut Vec<Effect>) {
        if let Some(chat) = self.chat_mut(chat) {
            chat.commenting = chat.commenting.saturating_sub(1);
        }
        let Some(image) = image.filter(|image| image.is_comment() && !self.holds_image(image)) else { return };
        match self.chat_room(chat) {
            Ok(()) => drop(self.chat_mut(chat).map(|chat| chat.images.push(image))),
            Err(_) => effects.push(Effect::ImagesDrop { images: vec![image] }),
        }
    }

    /// The listed repository `title` names as a whole word, the longest name of those it names:
    /// `flow-workbench` in `Fix … · UiPath/flow-workbench`, never in `flow-workbench-2`.
    fn repo_in_title(&self, title: &str) -> Option<String> {
        // Each word as written (`.github`) and without a sentence's last dot (`app.`).
        let words: Vec<&str> = title
            .split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .flat_map(|word| [word, word.trim_end_matches('.')])
            .collect();
        let named = self.repos.iter().filter(|repo| words.iter().any(|word| word.eq_ignore_ascii_case(&repo.name)));
        named.rev().max_by_key(|repo| repo.name.len()).map(|repo| repo.name.clone())
    }

    /// `pid`'s accessibility mode filled its tree: the window under the pointer, if its, is read
    /// again (Slack's conversation, where before the write was one web area).
    pub(super) fn comment_filled(&mut self, pid: i32, effects: &mut Vec<Effect>) {
        let Some(comment) = &mut self.comment else { return };
        let Some(under) = comment.under.as_ref().filter(|under| under.pid == pid && !under.ignored) else { return };
        let window = under.id;
        comment.read += 1;
        (comment.tree, comment.reading) = (None, true);
        comment.repick();
        effects.push(Effect::CommentRead { window, pid, read: comment.read });
    }

    /// Under the Curtain (whose covers may go below the mode's overlay while macOS asks) there is
    /// no comment mode.
    pub(super) fn settle_comment(&mut self, effects: &mut Vec<Effect>) {
        if self.curtain.is_some() && self.comment.take().is_some() {
            effects.push(Effect::CommentOverlay { on: false });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Origin;

    fn node(role: &str, f: [f64; 4], children: Vec<Node>) -> Node {
        let frame = Some(Frame::new(f[0], f[1], f[2], f[3]));
        Node { role: role.into(), title: Some("secret words".into()), frame, children, ..Node::default() }
    }

    /// A chat window at (100, 100): a list of two messages.
    fn tree() -> Node {
        let message =
            |y: f64| node("AXGroup", [110., y, 400., 40.], vec![node("AXStaticText", [110., y, 200., 14.], vec![])]);
        let list = node("AXList", [100., 100., 600., 200.], vec![message(110.), message(150.)]);
        node("AXWindow", [100., 100., 800., 600.], vec![list])
    }

    fn window(id: u32, ignored: bool) -> ScreenWindow {
        let source = Source::App { name: "Chat".into(), bundle: None, title: "#general".into() };
        ScreenWindow {
            id,
            pid: 501,
            frame: Frame::new(100., 100., 800., 600.),
            source,
            ignored,
            family: Family::AppKit,
            live: false,
            own: false,
        }
    }

    fn start() -> Model {
        let mut m = Model::default();
        let effects = m.update(Action::CommentStart {
            draft: "d1".into(),
            word: "k3f9a2c41b7d".into(),
            images: true,
            chat: false,
        });
        assert_eq!(effects, [Effect::CommentOverlay { on: true }]);
        m
    }

    fn point(m: &mut Model, at: [f64; 2], window: Option<ScreenWindow>) -> Vec<Effect> {
        m.update(Action::CommentPoint { at, window })
    }

    /// The answer to the read asked last.
    fn tree_of(m: &mut Model, window: u32) {
        let read = m.comment.as_ref().map_or(0, |c| c.read);
        m.update(Action::CommentTree { window, read, root: tree(), truncated: false }.sent_by(Origin::System));
    }

    fn outlined(m: &Model) -> Option<(u32, String, Frame)> {
        let outline = m.comment.as_ref()?.outline.as_ref()?;
        Some((outline.window, outline.role.clone(), outline.frame))
    }

    #[test]
    fn the_curtain_ends_the_mode_and_none_starts_under_it() {
        let start = |chat| Action::CommentStart { draft: "d".into(), word: "w".into(), images: true, chat };
        let mut m = Model::default();
        m.update(start(false).sent_by(Origin::User));
        assert!(m.comment.is_some());
        let drawn = m.update(Action::CurtainDraw { now: 1_000, seed: 7 }.sent_by(Origin::User));
        assert!(m.curtain.is_some() && m.comment.is_none(), "ended");
        assert!(drawn.contains(&Effect::CommentOverlay { on: false }), "{drawn:?}");
        for chat in [false, true] {
            let under = m.update(start(chat).sent_by(Origin::User));
            assert!(m.comment.is_none() && !under.contains(&Effect::CommentOverlay { on: true }), "{under:?}");
        }
    }

    #[test]
    fn a_point_reads_the_window_once_and_outlines_the_message_under_it() {
        let mut m = start();
        assert_eq!(
            point(&mut m, [150., 120.], Some(window(7, false))),
            [Effect::CommentRead { window: 7, pid: 501, read: 1 }]
        );
        assert!(m.comment.as_ref().is_some_and(|c| c.reading && c.outline.is_none()));
        tree_of(&mut m, 7);
        assert_eq!(outlined(&m), Some((7, "AXGroup".into(), Frame::new(110., 110., 400., 40.))));
        // Over the same window: no read again; the outline follows the pointer.
        assert!(point(&mut m, [150., 160.], Some(window(7, false))).is_empty());
        assert_eq!(outlined(&m).map(|o| o.2.y), Some(150.));
        m.update(Action::CommentWiden);
        assert_eq!(outlined(&m).map(|o| o.1), Some("AXList".into()));
        m.update(Action::CommentNarrow);
        assert_eq!(outlined(&m).map(|o| o.1), Some("AXGroup".into()));
    }

    #[test]
    fn a_live_window_is_read_again_at_each_look_its_last_tree_held_meanwhile() {
        let mut m = start();
        let live = ScreenWindow { live: true, ..window(7, false) };
        point(&mut m, [150., 120.], Some(live.clone()));
        tree_of(&mut m, 7);
        assert_eq!(outlined(&m).map(|o| o.2.y), Some(110.));
        // Still under: asked again, the outline kept until the answer.
        assert_eq!(point(&mut m, [150., 160.], Some(live)), [Effect::CommentRead { window: 7, pid: 501, read: 2 }]);
        assert_eq!(outlined(&m).map(|o| o.2.y), Some(150.));
        let stale = Action::CommentTree { window: 7, read: 1, root: Node::default(), truncated: false };
        m.update(stale.sent_by(Origin::System));
        assert_eq!(outlined(&m).map(|o| o.2.y), Some(150.), "an older answer is dropped");
        let fresh = Action::CommentTree { window: 7, read: 2, root: Node::default(), truncated: false };
        m.update(fresh.sent_by(Origin::System));
        assert_eq!(outlined(&m), None, "the new tree, empty, picked");
    }

    #[test]
    fn a_block_sized_stays_so_when_its_window_is_read_again() {
        let mut m = start();
        point(&mut m, [150., 160.], Some(window(7, false)));
        tree_of(&mut m, 7);
        m.update(Action::CommentWiden);
        let again = ScreenWindow { live: true, ..window(7, false) };
        point(&mut m, [150., 160.], Some(again));
        // The next look comes before the answer: it is still taken.
        point(&mut m, [150., 160.], Some(window(7, false)));
        assert_eq!(outlined(&m).map(|o| o.1), Some("AXList".into()));
        let tree = Action::CommentTree { window: 7, read: 2, root: Node::default(), truncated: false };
        m.update(tree.sent_by(Origin::System));
        assert_eq!(outlined(&m), None, "its new tree");
        // A node put in before it: the list is another path's, and still the one outlined.
        let mut m = start();
        point(&mut m, [150., 160.], Some(window(7, false)));
        tree_of(&mut m, 7);
        m.update(Action::CommentWiden);
        let mut root = m.comment.as_ref().and_then(|c| c.tree.clone()).unwrap().0;
        root.children.insert(0, node("AXImage", [100., 100., 5., 5.], vec![]));
        let again = ScreenWindow { live: true, ..window(7, false) };
        point(&mut m, [150., 160.], Some(again));
        let tree = Action::CommentTree { window: 7, read: 2, root, truncated: false };
        m.update(tree.sent_by(Origin::System));
        assert_eq!(outlined(&m).map(|o| o.1), Some("AXList".into()));
        // Moved, it is the block there again.
        let mut m = start();
        point(&mut m, [150., 160.], Some(window(7, false)));
        tree_of(&mut m, 7);
        m.update(Action::CommentWiden);
        point(&mut m, [150., 161.], Some(window(7, false)));
        assert_eq!(outlined(&m).map(|o| o.1), Some("AXGroup".into()));
    }

    #[test]
    fn a_window_ignored_since_leaves_nothing_to_take_not_even_a_drag_on_it() {
        for drag in [false, true] {
            let mut m = start();
            point(&mut m, [150., 120.], Some(window(7, false)));
            tree_of(&mut m, 7);
            if drag {
                assert!(draw(&mut m, [150., 120.], [400., 300.]).is_some());
            }
            point(&mut m, [150., 120.], Some(window(7, true)));
            assert_eq!(outlined(&m), None, "drag: {drag}");
            assert!(m.comment.as_ref().is_some_and(|c| c.tree.is_none() && c.drawn.is_none()));
            m.update(Action::CommentTake);
            assert!(m.comment.is_some() && m.capture.is_none(), "nothing taken");
        }
    }

    #[test]
    fn a_click_puts_the_block_in_the_box_as_a_pill_and_ends_the_mode() {
        let mut m = start();
        point(&mut m, [150., 120.], Some(window(7, false)));
        tree_of(&mut m, 7);
        let effects = m.update(Action::CommentTake);
        assert!(effects.contains(&Effect::CommentOverlay { on: false }));
        let shot = Effect::CommentShot { draft: "d1".into(), material: 1, window: 7, size: [800., 600.] };
        assert!(effects.contains(&shot), "{effects:?}");
        assert!(m.comment.is_none() && m.compose_modal() && m.compose_keys());
        let bar = m.capture.as_ref().unwrap();
        assert!(bar.typing && bar.annotating.is_none());
        let material = &bar.materials[0];
        assert_eq!(material.pane, None);
        // The message's box in 0..1 of the window's picture.
        let [Shape::Box { rect }] = material.marks.shapes.as_slice() else { panic!("{:?}", material.marks.shapes) };
        let want = [10. / 800., 10. / 600., 0.5, 40. / 600.];
        assert!(rect.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9), "{rect:?}");
    }

    fn draw(m: &mut Model, from: [f64; 2], to: [f64; 2]) -> Option<(u32, String, Frame)> {
        m.update(Action::CommentDraw { from, to });
        outlined(m)
    }

    #[test]
    fn a_drag_takes_the_box_drawn_cut_to_its_window_with_the_text_under_it() {
        let mut m = start();
        point(&mut m, [150., 120.], Some(window(7, false)));
        tree_of(&mut m, 7);
        // A hand's shake is still a click on the block.
        assert_eq!(draw(&mut m, [150., 120.], [153., 122.]).map(|o| o.1), Some("AXGroup".into()));
        // Up and left past the window's corner: over both messages.
        let cut = Frame::new(100., 100., 400., 100.);
        assert_eq!(draw(&mut m, [500., 200.], [20., 30.]), Some((7, DRAWN.into(), cut)));
        // Sized, or a dialog comes over where it began: still the box, on its window.
        point(&mut m, [150., 120.], Some(window(8, false)));
        m.update(Action::CommentWiden);
        assert_eq!(outlined(&m).map(|o| (o.0, o.2)), Some((7, cut)));
        m.update(Action::CommentTake);
        let material = &m.capture.as_ref().unwrap().materials[0];
        let [Shape::Box { rect }] = material.marks.shapes.as_slice() else { panic!("{:?}", material.marks.shapes) };
        assert!(rect.iter().zip([0., 0., 0.5, 1. / 6.]).all(|(a, b)| (a - b).abs() < 1e-9), "{rect:?}");
        assert!(matches!(material.content, Some(crate::capture::Content::App { .. })), "{:?}", material.content);
    }

    #[test]
    fn a_new_drag_is_on_its_own_window_after_one_whose_end_was_not_heard() {
        let mut m = start();
        point(&mut m, [150., 120.], Some(window(7, false)));
        assert_eq!(draw(&mut m, [150., 120.], [400., 300.]).map(|o| o.0), Some(7));
        assert_eq!(draw(&mut m, [200., 200.], [200., 200.]), None, "pressed again");
        point(&mut m, [200., 200.], Some(window(8, false)));
        assert_eq!(draw(&mut m, [200., 200.], [400., 300.]).map(|o| o.0), Some(8));
    }

    #[test]
    fn a_box_is_taken_where_the_tree_has_nothing_or_is_not_read_yet() {
        for read in [true, false] {
            let mut m = start();
            point(&mut m, [150., 120.], Some(window(7, false)));
            if read {
                let empty = Action::CommentTree { window: 7, read: 1, root: Node::default(), truncated: false };
                m.update(empty.sent_by(Origin::System));
            }
            assert_eq!(outlined(&m), None);
            assert!(draw(&mut m, [150., 120.], [400., 300.]).is_some());
            let effects = m.update(Action::CommentTake);
            assert!(effects.iter().any(|e| matches!(e, Effect::CommentShot { window: 7, .. })), "{effects:?}");
            assert_eq!(m.capture.as_ref().unwrap().materials.len(), 1);
        }
    }

    #[test]
    fn a_box_too_thin_or_on_an_ignored_window_takes_nothing_and_the_mode_goes_on() {
        let mut m = start();
        point(&mut m, [150., 120.], Some(window(7, false)));
        tree_of(&mut m, 7);
        assert_eq!(draw(&mut m, [150., 120.], [400., 121.]), None, "not the block either");
        assert!(m.update(Action::CommentTake).is_empty());
        assert_eq!(outlined(&m).map(|o| o.1), Some("AXGroup".into()), "the block again");
        point(&mut m, [150., 120.], Some(window(8, true)));
        assert_eq!(draw(&mut m, [150., 120.], [400., 300.]), None);
        assert!(m.update(Action::CommentTake).is_empty() && m.comment.is_some());
    }

    #[test]
    fn a_click_with_nothing_outlined_takes_nothing_and_stays() {
        let mut m = start();
        point(&mut m, [150., 120.], Some(window(7, false)));
        assert!(m.update(Action::CommentTake).is_empty());
        assert!(m.comment.is_some() && m.capture.is_none());
        assert_eq!(m.update(Action::CommentEnd), [Effect::CommentOverlay { on: false }]);
        assert!(m.comment.is_none() && m.compose.is_none());
    }

    #[test]
    fn an_ignored_window_is_never_read_or_outlined() {
        let mut m = start();
        assert!(point(&mut m, [150., 120.], Some(window(7, true))).is_empty());
        tree_of(&mut m, 7);
        assert_eq!(outlined(&m), None);
    }

    #[test]
    fn a_tree_of_a_window_no_longer_under_the_pointer_is_dropped() {
        let mut m = start();
        point(&mut m, [150., 120.], Some(window(7, false)));
        point(&mut m, [150., 120.], Some(window(8, false)));
        tree_of(&mut m, 7);
        assert_eq!(outlined(&m), None);
        assert!(m.comment.as_ref().is_some_and(|c| c.reading));
    }

    #[test]
    fn only_the_user_comments_and_only_ottospace_reads_the_tree() {
        let mut m = Model::default();
        let start = Action::CommentStart { draft: "d1".into(), word: "k3f9a2c41b7d".into(), images: true, chat: false };
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(m.refusal(&start, origin), Some(USERS_ALONE));
            assert!(m.update(start.clone().sent_by(origin)).is_empty());
            assert!(m.comment.is_none());
        }
        let mut m = self::start();
        point(&mut m, [150., 120.], Some(window(7, false)));
        let tree = Action::CommentTree { window: 7, read: 1, root: tree(), truncated: false };
        assert_eq!(m.refusal(&tree, Origin::Socket), Some(SHELLS_ALONE));
        m.update(tree.clone().sent_by(Origin::Socket));
        // Nor the user's hand: a tree is the shell's news.
        m.update(tree);
        assert_eq!(outlined(&m), None);
        tree_of(&mut m, 7);
        for action in [Action::CommentTake, Action::CommentEnd, Action::CommentWiden] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(USERS_ALONE));
            m.update(action.sent_by(Origin::Socket));
        }
        assert_eq!(outlined(&m).map(|o| o.1), Some("AXGroup".into()));
    }

    #[test]
    fn the_state_has_where_and_what_never_the_words_or_title() {
        let mut m = start();
        point(&mut m, [150., 120.], Some(window(7, false)));
        tree_of(&mut m, 7);
        let state = serde_json::to_string(&m).unwrap();
        assert!(state.contains("AXGroup"), "{state}");
        assert!(!state.contains("secret") && !state.contains("general"));
        // Taken: the pill's source names the app, not its window.
        m.update(Action::CommentTake);
        let state = serde_json::to_string(&m).unwrap();
        assert!(state.contains("Chat"));
        assert!(!state.contains("secret") && !state.contains("general"));
    }

    #[test]
    fn a_moved_window_is_read_again_and_a_late_read_is_dropped() {
        let mut m = start();
        point(&mut m, [150., 120.], Some(window(7, false)));
        let mut moved = window(7, false);
        moved.frame.x += 500.;
        assert_eq!(point(&mut m, [650., 120.], Some(moved)), [Effect::CommentRead { window: 7, pid: 501, read: 2 }]);
        // The first read's answer comes last: not taken.
        m.update(Action::CommentTree { window: 7, read: 1, root: tree(), truncated: false }.sent_by(Origin::System));
        assert!(m.comment.as_ref().is_some_and(|c| c.reading && c.tree.is_none()));
    }

    #[test]
    fn a_take_over_a_clients_line_starts_the_box_empty_and_closes_the_picker() {
        for picker in [false, true] {
            let mut m = Model::default();
            m.update(Action::OpenCompose { text: "review payroll".into() }.sent_by(Origin::Socket));
            m.update(Action::CommentStart {
                draft: "d1".into(),
                word: "k3f9a2c41b7d".into(),
                images: true,
                chat: false,
            });
            point(&mut m, [150., 120.], Some(window(7, false)));
            tree_of(&mut m, 7);
            if picker {
                m.update(Action::OpenPicker { axis: crate::layout::Axis::Right, new_tab: false, items: Vec::new() });
            }
            m.update(Action::CommentTake);
            assert_eq!(m.compose.as_ref().map(|line| line.text()), Some(""));
            assert!(m.picker.is_none() && m.compose_keys(), "picker: {picker}");
            assert_eq!(m.capture.as_ref().map(|bar| bar.materials.len()), Some(1));
        }
    }

    #[test]
    fn a_take_picks_the_repository_its_window_title_names() {
        let repo = |name: &str| crate::repos::Repo {
            name: name.into(),
            path: format!("/code/{name}"),
            branch: None,
            worktrees: vec![],
        };
        let all = ["app", "app-2", "flow-workbench", "github", ".github"];
        for (title, listed, want) in [
            ("Fix setup · Pull Request #7440 · UiPath/flow-workbench", &all[..], Some("flow-workbench")),
            ("app-2 — README.md", &all[..], Some("app-2")),
            ("#general", &all[..], None),
            ("UiPath/.github · Settings", &all[..], Some(".github")),
            ("UiPath/.github · Settings", &["github"][..], None),
            ("see app.", &all[..], Some("app")),
        ] {
            let mut m = start();
            m.update(
                Action::SetRepos { repos: listed.iter().map(|name| repo(name)).collect() }.sent_by(Origin::System),
            );
            let mut w = window(7, false);
            w.source = Source::App { name: "Chrome".into(), bundle: None, title: title.into() };
            point(&mut m, [150., 120.], Some(w));
            tree_of(&mut m, 7);
            m.update(Action::CommentTake);
            assert_eq!(m.compose_draft().and_then(|draft| draft.repo).as_deref(), want, "{title} {listed:?}");
        }
    }

    #[test]
    fn a_second_take_is_no_answer_to_discard() {
        let mut m = start();
        point(&mut m, [150., 120.], Some(window(7, false)));
        tree_of(&mut m, 7);
        m.update(Action::CommentTake);
        m.update(Action::ComposeEscape);
        assert!(m.capture.as_ref().is_some_and(|bar| bar.asked));
        m.update(Action::CommentStart { draft: "d2".into(), word: "k3f9a2c41b7d".into(), images: true, chat: false });
        point(&mut m, [150., 160.], Some(window(7, false)));
        tree_of(&mut m, 7);
        m.update(Action::CommentTake);
        let bar = m.capture.as_ref().expect("the draft");
        assert_eq!((bar.materials.len(), bar.asked), (2, false));
    }
}
