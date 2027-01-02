//! Shell half of the file viewer (`ottospace_core::viewer`, `model::viewer`): reads the file a
//! viewer pane names on a thread of its own (a regular file only, at most `MAX_BYTES`), looks for
//! changes twice a second and reads it again once a change has settled, draws it (markdown by
//! the conversation's renderer, lines with their numbers, or a picture), and tells the core what
//! it read and where the view is. Never its text: the state has the path, kind, line and count.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime};

use gpui::{
    AnyElement, Bounds, Context, ElementId, HighlightStyle, ImageSource, KeyDownEvent, Pixels, Point, ScrollHandle,
    SharedString, StyledText, UniformListScrollHandle, Window, canvas, div, img, point, prelude::*, px, uniform_list,
};
use ottospace_core::buffer::Buffer;
use ottospace_core::caret::{Caret, Pointer};
use ottospace_core::diff::Sign;
use ottospace_core::glide::{self, Glide, Ride};
use ottospace_core::insets::{Inset, Insets, Shown};
use ottospace_core::layers::{Layer, Off};
use ottospace_core::model::diff_comments::DiffComment;
use ottospace_core::model::editor::DRAFT;
use ottospace_core::model::pr_comments::{Of, Placed};
use ottospace_core::model::pr_post::On;
use ottospace_core::model::pr_post::counted;
use ottospace_core::model::problems::Level;
use ottospace_core::model::rail_review::{RAIL, Reads};
use ottospace_core::model::threads::{Audience, ThreadAct, Typed};
use ottospace_core::moves;
use ottospace_core::pr_threads::{Side, Thread};
use ottospace_core::review;
use ottospace_core::terminal::CellPoint;
use ottospace_core::viewer::{self, MAX_BYTES, MAX_IMAGE_BYTES, Read, Shows, Viewer};
use ottospace_core::vim_edit::Mode;
use ottospace_core::wraps::{Wrap, Wraps};
use ottospace_core::{Action, Axis, Effect, Origin, PaneId, theme};

use crate::Workspace;
use crate::conversation::Links;
use crate::highlight::{self, Mark};
use crate::look::rgb;
use crate::markdown::{self, Block};
use crate::recolour::{Base, Live};
use crate::syntax::{self, Colours};
use crate::ui;
use crate::viewer_picture::{self, Picture};
use ottospace_core::outline::Outline;

/// One line of code or text, and one step of a markdown view (`Viewer::top`), in points.
pub const LINE: f32 = 18.;
/// The caret bar's width, in points; a block's past a line's end (a space of the code font).
const CARET_W: f32 = 2.;
const BLOCK_W: f32 = 7.;
/// How tall the caret is as a line under its character: an operator waits.
const UNDER_H: f32 = 3.;
/// How wide the glow is that says which way a caret scrolled out of sight is.
const GLOW_W: f32 = 36.;
/// How far a comment's or a conflict's foot reaches up from the view's bottom edge.
const FOOT_TOP: f32 = 38.;
/// The most characters of a line drawn; the file keeps the rest.
pub const MAX_DRAWN: usize = 2000;
/// How often a viewer's file is looked at, and how long a change must hold before it is read.
const LOOK: Duration = Duration::from_millis(500);
const SETTLE: Duration = Duration::from_millis(200);
/// How long a view is still before what it shows was seen (`ViewerRested`).
const REST: Duration = Duration::from_millis(450);
/// A read shows nothing this long, then its spinner fades in over `SPIN_FADE`.
const SPIN_DELAY: Duration = Duration::from_millis(300);
const SPIN_FADE: Duration = Duration::from_millis(200);

/// What a file was when it was read: a change to any of these reads it again.
pub(crate) type Stamp = Option<(SystemTime, u64, u64)>;

pub(crate) fn source_line(line: String, runs: Vec<Mark>) -> StyledText {
    let styles: Vec<_> = runs
        .into_iter()
        .map(|(range, token)| {
            let colour = rgb(highlight::colour(token)).into();
            (range, HighlightStyle { color: Some(colour), ..Default::default() })
        })
        .collect();
    StyledText::new(SharedString::from(line)).with_highlights(styles)
}

/// What was read, ready to draw.
enum Body {
    None,
    Markdown(Rc<Vec<Block>>),
    /// Each line, and its coloured runs (`highlight`), by byte within it; or by its grammar.
    Lines(Rc<Vec<String>>, Rc<Vec<Vec<Mark>>>, Option<Rc<Colours>>),
    Picture(Rc<Picture>),
    /// A diff's rows (`review`), and each row's coloured runs by the lexer.
    Diff(Rc<review::Patch>, Rc<Vec<Vec<Mark>>>),
}

/// A diff being read again (`diff_again`), as it was.
pub(crate) struct HeldDiff {
    path: String,
    /// Its top line and what that said (`top_text`).
    line: Option<(u32, String)>,
    /// None: no line was changed, the file itself was drawn.
    diff: Option<(Rc<review::Patch>, Rc<Vec<Vec<Mark>>>)>,
}

/// What a read thread hands back: the outcome, and the bytes a picture is drawn from or the text.
enum Loaded {
    Text(String),
    /// Markdown parsed, or text split into lines, off the main thread: a large file does not
    /// stall the window. With `Lines`' last part, for a Preview that keeps typed text.
    Markdown(Vec<Block>, Option<(Arc<str>, String)>),
    /// And the text whole and the file's real path, for the editor's caret.
    Lines(Vec<String>, Vec<Vec<Mark>>, Option<Colours>, Option<(Arc<str>, String)>),
    Picture(Picture),
    Diff(review::Patch, Vec<Vec<Mark>>),
    /// A diff without its changes of white space (its file, where they are all there is), and whole.
    Spaceless(Option<Box<Loaded>>, Box<(Read, review::Patch, Vec<Vec<Mark>>)>),
    /// A diff whose white space could not be told apart: whole.
    Spaced(review::Patch, Vec<Vec<Mark>>),
}

/// A diff's changes of white space only, while they are to be hidden (`Model::whitespace_ignored`).
enum Space {
    Hidden(Hidden),
    /// Shown all the same: what its title says.
    Shown(&'static str),
}

/// A diff's lines left out for white space alone.
struct Hidden {
    /// How many; `None`: the whole diff was cut, so not known.
    lines: Option<u32>,
    /// The diff with them, shown when a comment is on one.
    read: Read,
    whole: Rc<review::Patch>,
    marks: Rc<Vec<Vec<Mark>>>,
    /// A thread came on one while lines were selected: shown once they are not.
    owed: bool,
}

/// A viewer pane's file as the shell holds it.
pub struct FileView {
    path: String,
    /// Shows the file's change since the last commit (`Viewer::diff`), read from git.
    diff: bool,
    /// Or from a review list's base (`Viewer::base`).
    base: Option<review::Base>,
    /// The words of a review's brief, once read: it is no file.
    brief: Option<Arc<str>>,
    /// The checkouts git may be asked about (`status_bar::reads_changes`).
    roots: Vec<String>,
    /// Read without its changes of white space (`Model::whitespace_ignored`).
    spaceless: bool,
    body: Body,
    space: Option<Space>,
    reading: Option<Receiver<(Read, Option<Loaded>, Stamp)>>,
    /// What the file was when last read; a change seen since, and when it was first seen.
    stamp: Stamp,
    seen: Option<(Stamp, Instant)>,
    looked: Instant,
    /// A look in progress, off the main thread: a stat on a share that stopped answering waits.
    looking: Option<Receiver<Stamp>>,
    /// The outline the core was last told.
    outlined: Arc<[Outline; 2]>,
    scroll: ScrollHandle,
    lines: UniformListScrollHandle,
    /// The view goes to the core's line once the read is laid out (a restore, a reload).
    place: bool,
    /// What was last told the core: `[top, most, page]`.
    told: Option<[u32; 3]>,
    /// When that was, until the view has been still for `REST` since: then the core is told that too.
    still: Option<Instant>,
    /// A picture: where it was last laid out, when its frames began to play, the frame on show,
    /// and where a drag that pans it was last.
    area: Rc<Cell<Bounds<Pixels>>>,
    began: Instant,
    frame: Cell<usize>,
    dragged: Cell<Option<Point<Pixels>>>,
    /// When its last read began: its spinner fades in after `SPIN_DELAY`.
    asked: Instant,
    /// Its text goes to the core for the editor's caret.
    keep: bool,
    /// The pointer was pressed on its lines and not yet let go: its moves drag the selection.
    pressed: bool,
    /// Pressed with ⌥: its moves make a column.
    column: bool,
    /// Its text as read, and its colours once edited.
    text: Option<Arc<str>>,
    /// The unsaved text drawn as markdown, and its version; `None`: the file's.
    unsaved: Option<(u64, Arc<str>)>,
    live: Option<Live>,
    /// A test run's: the runs on show, by byte, never their text (`viewers[n].styled`).
    styled: RefCell<Vec<serde_json::Value>>,
    /// A test run's: each line on show, from 0, and the number drawn beside it (`viewers[n].numbers`).
    numbers: RefCell<Vec<[usize; 2]>>,
    /// Where its caret lands, as last painted: the input method's candidate window goes under it.
    pub(crate) caret_at: Rc<Cell<Option<Bounds<Pixels>>>>,
    motion: Rc<Motion>,
    /// What its insets said when last measured: one that closes is drawn from it. `None`: never
    /// measured, so those a file opens with are there at once.
    said: Option<Vec<Said>>,
    /// What its lines were last broken for.
    wrapped: Option<Wrapped>,
    /// Each line then broken, by what it says: only those edited since are measured again.
    breaks: Breaks,
    /// They were since it was last drawn: how far it scrolls is not laid out yet.
    unlaid: Cell<bool>,
    /// Its next scroll is at once: it was wrapped again.
    snaps: bool,
}

/// Where a line breaks and how far its next rows are drawn in, by its text.
type Breaks = HashMap<String, (Vec<u32>, u32)>;

/// What a view's long lines are broken for: the room of a row, the height, the text's version and the most
/// columns (`editor.wrap`).
#[derive(Clone, Copy, PartialEq)]
struct Wrapped {
    width: f32,
    height: f32,
    version: u64,
    columns: Option<u32>,
}

/// The window's text system, font and size its rows were last shaped with: the caret's line shaped
/// as they are (tabs, fallback glyphs) before layout.
type Shaper = (Arc<gpui::WindowTextSystem>, gpui::Font, Pixels);

/// A viewer's motion: its view's top and left edge eased to where the model put them
/// (`glide`), and its caret riding over the view from where it showed to where it lands, a trail
/// behind it; at once under Reduce Motion. Shared with what paints its rows.
#[derive(Default)]
struct Motion {
    /// The list's offset, in points; `set`, what the glide last set it to while it drives it:
    /// another offset is the wheel's, and the glide gives way.
    top: Cell<Glide>,
    set: Cell<Option<f32>>,
    /// How far its text is scrolled sideways, in points.
    left: Cell<Glide>,
    /// The caret over the view, from its text area's top-left corner (`glide::Ride`); where it
    /// lands in the text: its row's top, its x from the text's start.
    ride: Cell<Ride>,
    row: Cell<f32>,
    line: Cell<u32>,
    x: Cell<f32>,
    /// The caret's byte and the text's version it was aimed at.
    aimed: Cell<Option<(usize, u64)>>,
    /// A key moved it or the view: the next frame follows the caret, gliding.
    keyed: Cell<bool>,
    /// The pointer drags the caret: it follows at once.
    dragging: Cell<bool>,
    /// This frame's clock, and no motion (Reduce Motion).
    now: Cell<u64>,
    still: Cell<bool>,
    /// As its rows were last painted: the text area's top-left at no scroll, its size (width, the
    /// list's height), the caret's row painted, the widest text (the wheel's reach sideways), the
    /// text's size; the caret's x there differs from `x` (measured anew next frame).
    origin: Cell<Option<Point<Pixels>>>,
    /// How far the text starts from its list's left edge.
    gutter: Cell<f32>,
    area: Cell<[f32; 2]>,
    head: Cell<bool>,
    widest: Cell<f32>,
    shaper: RefCell<Option<Shaper>>,
    remeasure: Cell<bool>,
    /// The scroll the rows were laid out with this frame, down and sideways.
    shown_top: Cell<f32>,
    shown_left: Cell<f32>,
    /// The text area's width the caret was last followed in (another: followed again).
    wide: Cell<f32>,
    /// Insets opening, by id: how much of each is still covered, in points. Its rows are laid out
    /// at once; what is under it is drawn that much higher.
    opening: RefCell<Vec<(u32, Glide)>>,
    /// Insets closing, no longer laid out: how tall each still is.
    closing: RefCell<Vec<(Said, Glide)>>,
    /// A diff's unchanged lines folding or opening, in order.
    folding: RefCell<Vec<Folding>>,
    /// The list's offset as they began.
    folding_at: Cell<f32>,
    /// The caret's shape on a spring, 0 a bar (typing) to 1 a block (vim's Normal and Visual), 2 a
    /// line under its character (an operator waits), and
    /// the block's width: the character under it, as its row was laid out.
    shape: Cell<Glide>,
    block: Cell<f32>,
}

/// Unchanged lines on their way: laid out at once as they end, eased by drawing. How tall what shows
/// of those after row `from`, to `last`, still is.
#[derive(Clone, Copy, Debug)]
struct Folding<T = Glide> {
    from: u32,
    last: u32,
    /// On their way into one row, else out of it.
    folds: bool,
    tall: T,
}

/// A thread's inset as measured: drawn so, its words wrap to its rows.
#[derive(Clone, Debug, Default)]
struct Said {
    inset: Inset,
    /// Its words' left and width.
    at: [f32; 2],
    /// Its lines' numbers.
    lines: SharedString,
    colour: theme::Token,
    label: Label,
    parts: Vec<Part>,
    foot: Option<Foot>,
    /// Over its first line, and under its last.
    pad: f32,
}

/// Some words of a thread: from its inset's top, `who` wrote them said before them, if any.
#[derive(Clone, Debug)]
struct Part {
    y: f32,
    who: Option<SharedString>,
    words: SharedString,
    title: bool,
}

/// The box to answer the thread in focus, or the field of the comment `typed` and who will see it.
#[derive(Clone, Copy, Debug)]
struct Foot {
    y: f32,
    typed: Option<Typed>,
}

impl Motion {
    /// The list's offset the model is told: where an eased scroll ends.
    fn top_to(&self, handle: &ScrollHandle) -> f32 {
        match self.set.get() {
            Some(_) => self.top.get().to(),
            None => -f32::from(handle.offset().y),
        }
    }

    /// The row at the top of the view, or where it eases to.
    fn top_row(&self, handle: &ScrollHandle) -> u32 {
        (self.top_to(handle) / LINE).round().max(0.) as u32
    }

    /// The list at `to` at once.
    fn jump(&self, handle: &ScrollHandle, to: f32) {
        handle.set_offset(point(px(0.), -px(to)));
        self.top.set(snapped(to));
        self.set.set(None);
    }

    fn moving(&self, now: u64) -> bool {
        let top = self.set.get().is_some() && self.top.get().moving(now);
        let opens = self.opening.borrow().iter().any(|(_, glide)| glide.moving(now))
            || self.closing.borrow().iter().any(|(_, glide)| glide.moving(now))
            || self.folding.borrow().iter().any(|fold| fold.tall.moving(now));
        top || opens || self.left.get().moving(now) || self.ride.get().moving(now) || self.shape.get().moving(now)
    }

    /// The caret drawn this frame, from the text area's top-left corner.
    fn head(&self) -> [f32; 2] {
        self.ride.get().head(self.now.get(), self.area.get(), [CARET_W, LINE])
    }
}

impl FileView {
    /// Its insets go from `was` to `now`, `height` points of the view on show: one new opens and one
    /// gone closes on a spring where it shows, turning mid-way from where it is; the others at once.
    fn ease_insets(&mut self, was: &[Said], before: &Insets, now: &Insets, height: f32) {
        let (m, at, top) = (&self.motion, crate::loop_ms(), self.motion.top_to(&self.handle()));
        let shows = |insets: &Insets, after: u32| {
            let y = (insets.shown(after) + 1) as f32 * LINE - top;
            (0. ..=height).contains(&y)
        };
        let glide = |from: f32| {
            let mut glide = Glide::default();
            glide.snap(from);
            glide.aim(0., at, glide::OPENING, glide::OPENING_ZETA);
            glide
        };
        m.folding.borrow_mut().clear();
        let (mut opening, mut closing) = (m.opening.borrow_mut(), m.closing.borrow_mut());
        for said in self.said.iter().flatten().filter(|said| !was.iter().any(|old| old.inset.id == said.inset.id)) {
            // Brought back while it closed (Undo): from as tall as it was.
            let half = closing.iter().position(|(gone, _)| gone.inset.id == said.inset.id).map(|n| closing.remove(n));
            let shown = half.map_or(0., |(_, glide)| glide.at(at));
            if shows(now, said.inset.after) {
                opening.push((said.inset.id, glide(said.inset.rows as f32 * LINE - shown)));
            }
        }
        // One taller or shorter now (an answer, its box): from as tall as it was drawn.
        for said in self.said.iter().flatten() {
            let old = was.iter().find(|old| old.inset.id == said.inset.id && old.inset.rows != said.inset.rows);
            if let Some(old) = old.filter(|_| shows(now, said.inset.after)) {
                let half = opening.iter().position(|(id, _)| *id == said.inset.id).map(|n| opening.remove(n));
                let shown = old.inset.rows as f32 * LINE - half.map_or(0., |(_, glide)| glide.at(at));
                opening.push((said.inset.id, glide(said.inset.rows as f32 * LINE - shown)));
            }
        }
        let kept = |id: u32| self.said.iter().flatten().any(|said| said.inset.id == id);
        for said in was.iter().filter(|said| !kept(said.inset.id)) {
            let half = opening.iter().position(|(id, _)| *id == said.inset.id).map(|n| opening.remove(n));
            let covered = half.map_or(0., |(_, glide)| glide.at(at));
            // From as much of it as the view shows, wherever it starts.
            let Some([first, last]) = before.span(said.inset.id) else { continue };
            let (from, to) = (first as f32 * LINE - top, (last + 1) as f32 * LINE - top - covered);
            let tall = to.min(height) - from.max(0.);
            if tall > 0. {
                closing.push((said.clone(), glide(tall)));
            }
        }
    }

    /// Its folds go from `was`'s to `now`'s, row `held` staying where it is: each at it or under it,
    /// where it shows, on a spring, turning mid-way from where it is; the others at once.
    fn ease_folds(&mut self, was: &Insets, now: &Insets, held: u32) {
        let (handle, m, at) = (self.handle(), &self.motion, crate::loop_ms());
        let row = m.top_row(&handle);
        let by = was.holding(now, held, row) as f32 - row as f32;
        let (top, height) = ((m.top_to(&handle) + by * LINE).max(0.), f32::from(handle.bounds().size.height));
        m.jump(&handle, top);
        self.told = None;
        let before = m.folding.replace(Vec::new());
        // Its file only now read, or no motion: at once.
        if self.place || crate::dial::calm() {
            return;
        }
        let apart = |[first, last]: [u32; 2], of: &Insets| of.folds().iter().all(|[a, b]| *b < first || last < *a);
        let changed = |of: &Insets, other: &Insets, folds: bool| -> Vec<([u32; 2], bool)> {
            of.folds().iter().filter(|fold| apart(**fold, other)).map(|fold| (*fold, folds)).collect()
        };
        let mut all = changed(now, was, true);
        all.extend(changed(was, now, false));
        all.sort_unstable();
        let eased = all.into_iter().filter(|([_, last], _)| held <= *last).filter_map(|([first, last], folds)| {
            let half = before.iter().find(|half| half.last == last);
            let from = half.map_or(if folds { first.max(held) } else { first }, |half| half.from);
            let y = now.shown(first) as f32 * LINE - top;
            let full = (now.within([from, last]) as f32 * LINE).min(height);
            let shown = half.map_or(if folds { full } else { 0. }, |half| half.tall.at(at));
            let mut tall = Glide::default();
            tall.snap(shown);
            tall.aim(if folds { 0. } else { full }, at, glide::OPENING, glide::OPENING_ZETA);
            (-LINE..=height).contains(&y).then_some(Folding { from, last, folds, tall })
        });
        m.folding.replace(eased.collect());
        m.folding_at.set(top);
        if !m.folding.borrow().is_empty() {
            (*m.opening.borrow_mut(), *m.closing.borrow_mut()) = (Vec::new(), Vec::new());
        }
    }

    fn new(
        path: String,
        shows: Shows,
        diff: bool,
        base: Option<review::Base>,
        roots: Vec<String>,
        keep: bool,
        spaceless: bool,
        brief: Option<Arc<str>>,
        unsaved: Option<(u64, Arc<str>)>,
    ) -> Self {
        let mut view = FileView { brief, unsaved, diff, base, roots, spaceless, keep, ..FileView::empty(path) };
        view.read(shows);
        view
    }

    /// The diff on show, `held` back in place while the next is read. False: none.
    fn old_diff(&mut self, held: Option<&HeldDiff>) -> bool {
        let held = held.filter(|held| held.path == self.path).and_then(|held| held.diff.clone());
        if let (Body::None, Some((patch, marks))) = (&self.body, held) {
            self.body = Body::Diff(patch, marks);
        }
        matches!(self.body, Body::Diff(..))
    }

    /// A view with nothing read yet.
    fn empty(path: String) -> Self {
        FileView {
            path,
            brief: None,
            diff: false,
            base: None,
            roots: Vec::new(),
            spaceless: false,
            body: Body::None,
            space: None,
            reading: None,
            stamp: None,
            seen: None,
            looked: Instant::now(),
            looking: None,
            outlined: Arc::default(),
            scroll: ScrollHandle::new(),
            lines: UniformListScrollHandle::new(),
            place: true,
            told: None,
            still: None,
            area: Rc::default(),
            began: Instant::now(),
            frame: Cell::new(0),
            dragged: Cell::new(None),
            asked: Instant::now(),
            keep: false,
            pressed: false,
            column: false,
            text: None,
            unsaved: None,
            live: None,
            styled: RefCell::default(),
            numbers: RefCell::default(),
            said: None,
            wrapped: None,
            breaks: Breaks::default(),
            unlaid: Cell::new(false),
            snaps: false,
            caret_at: Rc::default(),
            motion: Rc::default(),
        }
    }

    /// The editor's on a message (`model::editor::DRAFT`), of no file: `text` as it was given, coloured
    /// as markdown is.
    fn draft(text: &str) -> Self {
        let mut view = FileView { text: Some(text.into()), ..FileView::empty("message.md".into()) };
        if let Loaded::Lines(lines, marks, ..) = lines_of("message.md", Shows::Text, text.to_string(), false) {
            view.body = Body::Lines(Rc::new(lines), Rc::new(marks), None);
        }
        view
    }

    fn read(&mut self, shows: Shows) {
        self.asked = Instant::now();
        let (send, read) = channel();
        let path = self.path.clone();
        // A review's brief: its words, as gh gave them; none yet: it reads on.
        if self.base.as_ref().is_some_and(review::Base::is_brief) {
            let Some(brief) = self.brief.clone() else { return };
            let _ = send.send((
                Read::Shown { lines: line_count(&brief) },
                Some(Loaded::Markdown(markdown::parse_with(&brief, None, markdown::BRIEF), None)),
                None,
            ));
            self.reading = Some(read);
            return;
        }
        if self.diff {
            let (roots, base, spaceless) = (self.roots.clone(), self.base.clone(), self.spaceless);
            std::thread::spawn(move || {
                let at = diff_stamp(&path);
                let read = |space| match &base {
                    Some(base) if base.base == review::ARMED => {
                        read_armed_diff(&path, base, crate::config::armed_dir(), space)
                    }
                    Some(base) => read_base_diff(&path, base, &roots, space),
                    None => read_diff(&path, &roots, space),
                };
                let (read, loaded) = match read(true) {
                    (all, Some(Loaded::Diff(patch, marks))) if spaceless => {
                        without_space(read(false), all, patch, marks)
                    }
                    whole => whole,
                };
                let _ = send.send((read, loaded, at));
                ottospace_mac::wake::post();
            });
            self.reading = Some(read);
            return;
        }
        let (keep, unsaved) = (self.keep, self.unsaved.clone());
        std::thread::spawn(move || {
            // Before the read: a write during it changes the stamp, and the next look reads again.
            let at = stamp(&path);
            let (read, loaded) = match read_file(Path::new(&path), shows) {
                // A Preview draws what was typed, also over a file now gone.
                (read, loaded) if shows == Shows::Markdown && (unsaved.is_some() || loaded.is_some()) => {
                    let dir = name_and_dir(&path).1;
                    let text = match loaded {
                        Some(Loaded::Text(text)) => Some(text),
                        _ => None,
                    };
                    let drawn = unsaved.as_ref().map(|(_, typed)| &**typed).or(text.as_deref()).unwrap_or_default();
                    let blocks = markdown::parse_with(drawn, Some(&dir), markdown::FILE);
                    let kept = text.filter(|_| keep).map(|text| (Arc::from(text), real_path(&path)));
                    (read, Some(Loaded::Markdown(blocks, kept)))
                }
                (read, Some(Loaded::Text(text))) => (read, Some(lines_of(&path, shows, text, keep))),
                read => read,
            };
            let _ = send.send((read, loaded, at));
            ottospace_mac::wake::post();
        });
        self.reading = Some(read);
    }

    /// What its title says of white space hidden, or shown though it is to be hidden.
    pub(crate) fn space_said(&self) -> Option<String> {
        let Some(space) = &self.space else {
            // Hidden, were there any.
            let none = self.spaceless && matches!(self.body, Body::Diff(..));
            return none.then(|| "white space ignored".into());
        };
        Some(match space {
            Space::Hidden(Hidden { lines: Some(1), .. }) => "1 white space change hidden".into(),
            Space::Hidden(Hidden { lines: Some(lines), .. }) => format!("{lines} white space changes hidden"),
            Space::Hidden(_) => "white space changes hidden".into(),
            Space::Shown(why) => (*why).into(),
        })
    }

    /// A picture's frames, to leave GPUI's atlas when it goes.
    fn frames(&self) -> Vec<Arc<gpui::RenderImage>> {
        match &self.body {
            Body::Picture(picture) => match &picture.stream {
                Some(stream) => vec![stream.borrow().frame().1],
                None => picture.frames.iter().map(|(frame, _)| frame.clone()).collect(),
            },
            _ => Vec::new(),
        }
    }

    /// Its file's parts, as last read or coloured.
    fn outline(&self) -> Arc<[Outline; 2]> {
        let live = self.live.as_ref().and_then(Live::outline);
        match &self.body {
            Body::Diff(patch, _) => patch.outline.clone(),
            Body::Lines(_, _, colours) => live.or(colours.as_ref().map(|c| c.outline.clone())).unwrap_or_default(),
            _ => Arc::default(),
        }
    }

    /// The scroll handle of what is drawn: a list keeps its offset in a plain one, shared.
    pub(crate) fn handle(&self) -> ScrollHandle {
        match self.body {
            Body::Lines(..) | Body::Diff(..) => self.lines.0.borrow().base_handle.clone(),
            _ => self.scroll.clone(),
        }
    }
}

/// Its real path, links followed: panes on one file share its text. Gone: its own.
pub(crate) fn real_path(path: &str) -> String {
    fs::canonicalize(path).map_or_else(|_| path.to_string(), |p| p.to_string_lossy().into())
}

/// A code file coloured by its grammar (`rs`, `Makefile`), else as a fence of its extension would
/// be (`jsonl`): the lexer, also for a parse too large or slow. `keep`: the text too, whole.
fn lines_of(path: &str, shows: Shows, text: String, keep: bool) -> Loaded {
    let lines = text.lines().map(str::to_string).collect();
    let kept = keep.then(|| (Arc::from(text.as_str()), real_path(path)));
    let lang = ottospace_core::viewer::lang_of(path).filter(|_| shows == Shows::Code);
    let tree = lang.and_then(|lang| Some((lang, syntax::parse(lang, &text, syntax::deadline(syntax::BUDGET))?)));
    match tree {
        Some((lang, tree)) => Loaded::Lines(lines, Vec::new(), Some(Colours::new(lang, tree, text).outlined()), kept),
        None => {
            let marks = highlight::by_line(&text, &highlight::marks(extension(path), &text));
            Loaded::Lines(lines, marks, None, kept)
        }
    }
}

/// The text of the file at `path`, as a viewer would read it.
pub(crate) fn text_of(path: &str) -> Option<String> {
    match read_file(Path::new(path), Shows::Code) {
        (_, Some(Loaded::Text(text))) => Some(text),
        _ => None,
    }
}

/// The file at `path`: opened without waiting (a pipe would), then judged by what was opened, so
/// a link swapped meanwhile is judged as what it now is. Only a regular file of at most
/// `MAX_BYTES` is read.
fn read_file(path: &Path, shows: Shows) -> (Read, Option<Loaded>) {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY).open(path);
    let file = match file {
        Ok(file) => file,
        Err(err) if matches!(err.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {
            return (Read::Missing, None);
        }
        Err(_) => return (Read::Unreadable, None),
    };
    let Ok(meta) = file.metadata() else { return (Read::Unreadable, None) };
    if !meta.is_file() {
        return (Read::NotFile, None);
    }
    let most = if shows == Shows::Image { MAX_IMAGE_BYTES } else { MAX_BYTES };
    if meta.len() > most {
        return (Read::TooLarge { bytes: meta.len() }, None);
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    if (&file as &File).take(most + 1).read_to_end(&mut bytes).is_err() {
        return (Read::Unreadable, None);
    }
    if bytes.len() as u64 > most {
        return (Read::TooLarge { bytes: bytes.len() as u64 }, None);
    }
    // Decoded here, on the read's thread, under the viewer's caps.
    if shows == Shows::Image {
        let read = bytes.len() as u64;
        return match viewer_picture::decode(&bytes) {
            Ok(picture) => {
                let (width, height, frames) = (picture.width, picture.height, picture.count().0);
                (Read::Picture { width, height, frames, bytes: read }, Some(Loaded::Picture(picture)))
            }
            Err(said) => (said, None),
        };
    }
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return (Read::Binary, None);
    }
    match String::from_utf8(bytes) {
        Ok(text) => (Read::Shown { lines: line_count(&text) }, Some(Loaded::Text(text))),
        Err(_) => (Read::Binary, None),
    }
}

/// How long git may take over one file's diff, and the most it may write.
const DIFF_TIME: Duration = Duration::from_secs(5);
const DIFF_BYTES: u64 = MAX_BYTES;

/// A diff read without its changes of white space, where it had any; else as it is.
fn without_space(
    less: (Read, Option<Loaded>),
    all: Read,
    patch: review::Patch,
    marks: Vec<Vec<Mark>>,
) -> (Read, Option<Loaded>) {
    let fewer = match &less {
        (Read::NoChange, _) => true,
        // Cut, both may count as many lines, but not the same.
        (_, Some(Loaded::Diff(few, _))) if patch.cut => few.rows != patch.rows,
        (_, Some(Loaded::Diff(few, _))) => few.added + few.removed < patch.added + patch.removed,
        _ => return (all, Some(Loaded::Spaced(patch, marks))),
    };
    if !fewer {
        return (all, Some(Loaded::Diff(patch, marks)));
    }
    (less.0, Some(Loaded::Spaceless(less.1.map(Box::new), Box::new((all, patch, marks)))))
}

/// The change to the file at `path` since the last commit (`git diff HEAD`, hardened by
/// `child::git_read`), parsed, its lines coloured by the lexer: only in a checkout Repos lists.
fn read_diff(path: &str, roots: &[String], space: bool) -> (Read, Option<Loaded>) {
    // A removed file's by its nearest folder still there.
    let gone = !Path::new(path).exists();
    if gone && Path::new(path).components().any(|part| part == std::path::Component::ParentDir) {
        return (Read::Missing, None);
    }
    let real = crate::config::resolved(Path::new(path));
    // Its checkout from git's own files, resolved, checked before any git runs.
    let top = real.parent().and_then(crate::repos::checkout_of).and_then(|(top, _)| top.canonicalize().ok());
    let top = top.and_then(|top| top.to_str().map(str::to_string));
    let Some(top) = top.filter(|top| ottospace_core::status_bar::reads_changes(top, roots)) else {
        return (Read::Unreadable, None);
    };
    let Some(rel) = real.strip_prefix(&top).ok().map(|rel| rel.to_string_lossy().into_owned()) else {
        return (Read::Unreadable, None);
    };
    match git_diff(&top, &["HEAD"], &[&rel], path, Show { space, whole: true, filters: true }, &Whole::default()) {
        (Read::NoChange, None) if gone => (Read::Missing, None),
        (Read::NoChange, None) => (Read::NoChange, worktree_lines(path)),
        read => read,
    }
}

/// No line changed: the file as it is in the working tree, as code. None: gone, empty or not text.
fn worktree_lines(path: &str) -> Option<Loaded> {
    match read_file(Path::new(path), Shows::Code) {
        (_, Some(Loaded::Text(text))) if !text.is_empty() => Some(lines_of(path, Shows::Code, text, false)),
        _ => None,
    }
}

/// No line changed: the file on the diff's right side (the working tree, the index, the reviewed
/// commit), as code. None: no file there, empty or not text.
fn right_side(top: &str, base: &review::Base, rel: &str, path: &str) -> Option<Loaded> {
    if matches!(base.base.as_str(), review::UNSTAGED | review::CONFLICTED | review::UNCOMMITTED) {
        return worktree_lines(path);
    }
    Some(lines_of(path, Shows::Code, revision_text(top, base, rel)?, false))
}

pub(super) fn revision_text(top: &str, base: &review::Base, rel: &str) -> Option<String> {
    let rev = match base.base.as_str() {
        review::UNSTAGED | review::CONFLICTED | review::UNCOMMITTED => return None,
        review::STAGED => String::new(),
        _ => base.head.clone().unwrap_or_else(|| "HEAD".into()),
    };
    // A fixed argv: `<rev>:<rel>` (`:<rel>` the index), local objects only.
    let mut show = crate::child::git_read(Path::new(top));
    show.env("GIT_NO_LAZY_FETCH", "1").args(["show", "--no-color", "--no-textconv", &format!("{rev}:{rel}")]);
    let said = crate::child::run(show, DIFF_TIME, MAX_BYTES).ok()?;
    let text = Some(said.out).filter(|text| said.ok && (text.len() as u64) < MAX_BYTES);
    let text = text.filter(|text| !text.is_empty() && !text.contains(['\0', char::REPLACEMENT_CHARACTER]))?;
    Some(text)
}

/// The change to the file at `path` from the merge base of a review list's base to `HEAD` (`git
/// diff --merge-base`): by its path in the list's checkout, so a removed file has one too.
fn read_base_diff(path: &str, base: &review::Base, roots: &[String], space: bool) -> (Read, Option<Loaded>) {
    read_base(path, base, roots, Show { space, whole: true, filters: true }, &Whole::default())
}

/// A diff's rows, and each one's coloured runs.
pub(crate) type Drawn = (Rc<review::Patch>, Rc<Vec<Vec<Mark>>>);

/// The side rail's diff: read off the main thread. `whole`: the change's, shared by its files.
pub(crate) fn read_rail(of: &Reads, roots: &[String], whole: &Whole) -> (Read, Option<RailRead>) {
    let (read, loaded) =
        read_base(&of.path, &of.base, roots, Show { space: !of.spaceless, whole: true, filters: true }, whole);
    let read_as = |loaded| if let Loaded::Diff(patch, marks) = loaded { Some((patch, marks)) } else { None };
    (read, loaded.and_then(read_as))
}
pub(crate) type RailRead = (review::Patch, Vec<Vec<Mark>>);

/// Whole changes and the code that moved in each, kept for every file of them: read by the first, the others
/// wait for that one read, never for another change's.
#[derive(Clone, Default)]
pub(crate) struct Whole(Arc<std::sync::Mutex<HashMap<WholeOf, Kept>>>);
/// The checkout, the revisions, its white space shown.
type WholeOf = (String, Vec<String>, bool);
type Kept = Arc<std::sync::Mutex<Option<Moves>>>;
/// None: too large.
type Moves = Option<Arc<(Vec<(String, review::Patch)>, Vec<moves::Move>)>>;

impl Whole {
    fn moves(&self, top: &str, revs: &[&str], space: bool) -> Moves {
        let of = (top.to_string(), revs.iter().map(|rev| rev.to_string()).collect(), space);
        let kept = self.0.lock().unwrap_or_else(|held| held.into_inner()).entry(of).or_default().clone();
        let mut kept = kept.lock().unwrap_or_else(|held| held.into_inner());
        if kept.is_none() {
            // git failed, or took too long: the next file asks again.
            *kept = moves_of(top, revs, space);
        }
        kept.clone().flatten()
    }
}

fn read_base(path: &str, base: &review::Base, roots: &[String], show: Show, whole: &Whole) -> (Read, Option<Loaded>) {
    let top = crate::explorer_pane::listed_top(&base.root, roots).and_then(|top| top.to_str().map(str::to_string));
    let Some(top) = top else { return (Read::Unreadable, None) };
    let rel = path.strip_prefix(base.root.trim_end_matches('/')).and_then(|rel| rel.strip_prefix('/'));
    let plain = |rel: &&str| rel.split('/').all(ottospace_core::explorer::listable);
    // A rename across both its paths, as a rename (`-M`); its old path plain too.
    let from = base.from.as_deref().filter(plain);
    // A conflict's from `HEAD`: from the index it is a combined diff (`@@@`), no rows.
    let revs: Option<&[&str]> = match base.base.as_str() {
        review::STAGED => Some(&["-M", "--cached", "HEAD"]),
        review::UNSTAGED => Some(&["-M"]),
        // Nothing committed yet: from nothing.
        review::UNCOMMITTED if head_commit(&top).is_none() => Some(&["-M", review::EMPTY_TREE]),
        review::CONFLICTED | review::UNCOMMITTED => Some(&["-M", "HEAD"]),
        name if review::base_ref(name) || name == review::LAST_COMMIT => Some(&["-M", "--merge-base", name, "HEAD"]),
        _ => None,
    };
    // `HEAD` as the commit it is now: what the rows are of (`Patch::head`), whatever is committed meanwhile.
    let here = matches!(revs, Some([_, "--merge-base", ..])).then(|| head_commit(&top)).flatten();
    let head = base.head.clone().or(here);
    // Another pull request's commit in place of `HEAD`, its last commit's parent in place of `HEAD~1`.
    let moved: Option<Vec<String>> = match (&head, revs) {
        (None, _) => None,
        // A first commit: no merge base with nothing.
        (Some(head), Some(_)) if base.base == review::EMPTY_TREE && review::commit_id(head) => {
            Some(["-M", review::EMPTY_TREE, head].map(String::from).to_vec())
        }
        (Some(head), Some([_, "--merge-base", name, _])) if review::commit_id(head) => Some(
            ["-M", "--merge-base"]
                .map(String::from)
                .into_iter()
                .chain([review::moved_base(name, head), head.clone()])
                .collect(),
        ),
        (Some(_), _) => return (Read::Unreadable, None),
    };
    let moved: Option<Vec<&str>> = moved.as_ref().map(|revs| revs.iter().map(String::as_str).collect());
    match (rel.filter(plain), moved.as_deref().or(revs)) {
        (Some(rel), Some(revs)) => {
            let rels: Vec<&str> = from.into_iter().chain([rel]).collect();
            // Read ahead of any click: by no filter the repository names.
            let local = base.base == review::UNCOMMITTED;
            let show = Show { filters: !local, ..show };
            let mut found = git_diff(&top, revs, &rels, path, show, whole);
            // A new file: all of it.
            if local && matches!(found, (Read::NoChange, None)) && untracked(Path::new(&top), rel) {
                found = git_diff(&top, &[NO_INDEX], &["/dev/null", rel], path, show, &Whole::default());
            }
            match found {
                (Read::NoChange, None) => (Read::NoChange, right_side(&top, base, rel, path)),
                (read, Some(Loaded::Diff(patch, marks))) => {
                    let (owners, layers) = head
                        .as_deref()
                        .filter(|_| !base.layers.is_empty())
                        .map(|head| {
                            // Git could not say: a step of no one's, so no line is taken for a pull request's.
                            let of = crate::stack_owners::of(&top, base, head, rel, &patch);
                            of.unwrap_or_else(|| (Vec::new(), vec![Layer::default()]))
                        })
                        .unwrap_or_default();
                    (read, Some(Loaded::Diff(review::Patch { head, owners, layers, ..patch }, marks)))
                }
                read => read,
            }
        }
        _ => (Read::Unreadable, None),
    }
}

/// Whether git does not track `rel` in the checkout at `top`.
pub(super) fn untracked(top: &Path, rel: &str) -> bool {
    let mut git = crate::child::git_read(top);
    git.env("GIT_LITERAL_PATHSPECS", "1").args(["ls-files", "--others", "-z", "--", rel]);
    crate::child::run(git, DIFF_TIME, 64 * 1024).is_ok_and(|said| said.ok && !said.out.is_empty())
}

/// `git diff` of two files, in no repository.
const NO_INDEX: &str = "--no-index";

/// The change to the routine file at `path` since the user armed it: from its text's copy in `kept`
/// (`routines::keep_armed`). `Missing`: no copy.
fn read_armed_diff(
    path: &str,
    base: &review::Base,
    kept: Option<std::path::PathBuf>,
    space: bool,
) -> (Read, Option<Loaded>) {
    let hash = base.from.as_deref().unwrap_or_default();
    let copy = kept.and_then(|dir| {
        let copy = crate::routines::armed_copy(&dir, hash)?;
        Some((dir.to_str()?.to_string(), copy.to_str()?.to_string()))
    });
    let Some((dir, copy)) = copy else { return (Read::Missing, None) };
    match git_diff(
        &dir,
        &[NO_INDEX],
        &[&copy, path],
        path,
        Show { space, whole: true, filters: true },
        &Whole::default(),
    ) {
        (Read::NoChange, None) => (Read::NoChange, worktree_lines(path)),
        read => read,
    }
}

/// The commit checked out at `top`.
fn head_commit(top: &str) -> Option<String> {
    let mut git = crate::child::git_read(Path::new(top));
    git.args(["rev-parse", "--verify", "HEAD^{commit}"]);
    let said = crate::child::run(git, DIFF_TIME, 1024).ok().filter(|said| said.ok)?;
    Some(said.out.trim().to_string()).filter(|id| review::commit_id(id))
}

/// One file's patch from a review base, for a remote device: `None` binary or no line changed;
/// `Err` what kept it unread (`TooLarge`, `Unreadable`).
pub(crate) fn base_patch(path: &str, base: &review::Base, roots: &[String]) -> Result<Option<review::Patch>, Read> {
    match read_base(path, base, roots, Show { space: true, whole: false, filters: true }, &Whole::default()) {
        (_, Some(Loaded::Diff(patch, _))) => Ok(Some(patch)),
        (Read::Binary | Read::NoChange, _) => Ok(None),
        (read, _) => Err(read),
    }
}

/// What a diff shows: its changes of white space (else `-w`), and the whole file (else the 3 lines
/// around each change).
#[derive(Clone, Copy)]
pub(super) struct Show {
    pub(super) space: bool,
    pub(super) whole: bool,
    /// The clean filters the repository's own config names run, as git's own diff does.
    pub(super) filters: bool,
}

/// `git diff` of `rels` between `revs`.
fn git_patch(top: &str, revs: &[&str], rels: &[&str], show: Show) -> Result<review::Patch, Read> {
    let git = match show.filters {
        true => crate::child::git_read(Path::new(top)),
        false => crate::child::git_unfiltered(Path::new(top)).ok_or(Read::Unreadable)?,
    };
    patch_by(git, revs, rels, show)
}

/// `git_patch` by `diff`, a `git_read` or a `git_unfiltered` of the checkout.
pub(super) fn patch_by(
    mut diff: std::process::Command,
    revs: &[&str],
    rels: &[&str],
    show: Show,
) -> Result<review::Patch, Read> {
    if !show.filters {
        // Into no submodule either: its own config names programs too.
        // Nor is the index written: an agent's `git add` may be at it.
        diff.args(["-c", "diff.submodule=short", "-c", "diff.autoRefreshIndex=false"]);
    }
    // A fixed argv; the paths literal pathspecs, never patterns.
    diff.env("GIT_LITERAL_PATHSPECS", "1").env("GIT_NO_LAZY_FETCH", "1");
    diff.args(["diff", "--no-color", "--no-ext-diff", "--no-textconv"]);
    diff.args((!show.filters).then_some("--ignore-submodules=dirty"));
    // More lines than any file read has.
    diff.arg(if show.whole { "-U1000000" } else { "-U3" });
    diff.args((!show.space).then_some("-w")).args(revs).arg("--").args(rels);
    // Past the cap git is stopped: too large, never "no change". A git that failed: unread.
    let said = match crate::child::run(diff, DIFF_TIME, DIFF_BYTES) {
        Ok(said) if said.out.len() as u64 >= DIFF_BYTES => return Err(Read::TooLarge { bytes: DIFF_BYTES }),
        // `--no-index` ends with 1 where they differ: its output says, not its status.
        Ok(said) if said.ok || revs == [NO_INDEX] && !said.out.is_empty() => said,
        _ => return Err(Read::Unreadable),
    };
    let patch = review::parse(&said.out);
    if patch.binary {
        return Err(Read::Binary);
    }
    // No line changed: none at all, or only its mode, or a new empty file.
    if patch.rows.is_empty() {
        return Err(Read::NoChange);
    }
    Ok(patch)
}

/// `git diff` of `rels` in checkout `top` between `revs`, hardened (`child::git_read`), local
/// objects only, parsed, its lines coloured as `path`'s kind.
fn git_diff(top: &str, revs: &[&str], rels: &[&str], path: &str, show: Show, whole: &Whole) -> (Read, Option<Loaded>) {
    let patch = match git_patch(top, revs, rels, show) {
        // Too long to show whole: around its changes.
        Err(Read::TooLarge { .. }) if show.whole => git_patch(top, revs, rels, Show { whole: false, ..show }),
        Ok(patch) if show.whole && patch.cut => git_patch(top, revs, rels, Show { whole: false, ..show }),
        Ok(patch) if show.whole => Ok(patch.whole()),
        read => read,
    };
    let patch = match (patch, rels.last()) {
        (Ok(patch), Some(rel)) if show.whole => with_moves(top, path, rel, patch, whole.moves(top, revs, show.space)),
        (Ok(patch), _) => patch,
        (Err(read), _) => return (read, None),
    };
    // One line a row (a hunk's start an empty one), coloured as the file's kind.
    let text = patch.text();
    let marks = highlight::by_line(&text, &highlight::marks(extension(path), &text));
    let mut patch = review::Patch { outline: Arc::new(crate::outline::of_patch(path, &patch)), ..patch };
    name_moves(&mut patch.moved, &patch.outline);
    let read = Read::Diff {
        rows: patch.rows.len() as u32,
        hunks: patch.hunks(),
        ends: patch.ends(),
        added: patch.added,
        removed: patch.removed,
        cut: patch.cut,
        gone: patch.gone,
        folds: patch.stretches(),
        moved: patch.moved.clone(),
    };
    (read, Some(Loaded::Diff(patch, marks)))
}

/// The whole change between `revs` and the code that only moved in it, its white space hidden too unless `space`; renames only where `revs` ask for them, as the
/// pane's own read. `-U1`: with none git trims the files' shared end first, and may place a block otherwise. A change too large, or git too slow: as it is. It reads files
/// nobody opened: by no filter the repository names (`git_unfiltered`), and into no submodule.
fn moves_of(top: &str, revs: &[&str], space: bool) -> Option<Moves> {
    let mut diff = crate::child::git_unfiltered(Path::new(top))?;
    // Paths as they are, whatever the user's git says of them.
    diff.env("GIT_NO_LAZY_FETCH", "1").args(["-c", "core.quotePath=false"]);
    diff.args(["-c", "diff.autoRefreshIndex=false", "diff", "--no-color", "--no-ext-diff"]);
    diff.args(["--no-textconv", "--ignore-submodules=all"]);
    diff.args(["--src-prefix=a/", "--dst-prefix=b/", "--no-renames", "-U1"])
        .args((!space).then_some("-w"))
        .args(revs)
        .arg("--");
    let said = crate::child::run(diff, DIFF_TIME, DIFF_BYTES);
    let said = said.ok()?;
    // Past the cap git is stopped: too large, and so for its every file.
    if said.out.len() as u64 >= DIFF_BYTES {
        return Some(None);
    }
    if !said.ok {
        return None;
    }
    let files = review::parse_all(&said.out);
    let found = moves::find(&files);
    Some(Some(Arc::new((files, found))))
}

/// `patch`, the diff of `path`, with its change's moved code on its rows.
fn with_moves(top: &str, path: &str, rel: &str, patch: review::Patch, moves: Moves) -> review::Patch {
    let Some((files, found)) = moves.as_deref() else { return patch };
    let Some(file) = files.iter().position(|(path, _)| path == rel) else { return patch };
    // The other files as this pane's path names them: a list's folder, or git's own.
    let root = path.strip_suffix(rel).map_or(top, |root| root.trim_end_matches('/'));
    moves::mark(patch, file, files, found, root)
}

/// The function or type that starts in each moved block, the outermost first in it.
fn name_moves(moved: &mut [moves::Moved], [is, was]: &[Outline; 2]) {
    for half in moved {
        let outline = if half.away { was } else { is };
        let starts = |part: &&ottospace_core::outline::Part| (half.rows[0]..=half.rows[1]).contains(&part.at);
        half.name = (0..outline.len()).filter_map(|n| outline.get(n)).find(starts).map(|part| part.name.clone());
    }
}

/// Rows of a diff as a comment quotes them.
fn diff_texts(rows: &[review::Row]) -> Vec<String> {
    let said = |row: &review::Row| match row {
        review::Row::Hunk { old, new, .. } => format!("@@ -{old} +{new}"),
        review::Row::Line { sign, text, .. } => {
            let mark = match sign {
                Sign::Added => '+',
                Sign::Removed => '-',
                _ => ' ',
            };
            format!("{mark}{text}")
        }
    };
    rows.iter().map(said).collect()
}

/// Said of a diff whose white space shows though it is to be hidden.
const FOR_A_COMMENT: &str = "white space shown for a comment";

/// Where `quote`, written on lines `lines` of a diff, is in it now by those numbers: both ends, and every
/// line quoted between. An added line may read as unchanged where white space is hidden, or was.
fn quoted_at(quote: &[String], lines: [u32; 2], patch: &review::Patch, texts: &[String]) -> Option<[u32; 2]> {
    // As quoted: cut at a comment's length.
    let plain = |row: &str| {
        let row = ottospace_core::model::diff_comments::quoted(row);
        row.strip_prefix('+').map_or_else(|| row.clone(), |row| format!(" {row}"))
    };
    let at = |quoted: &String, line: u32| {
        let on = |(row, text): (&review::Row, &String)| match row {
            review::Row::Line { old, new, .. } => new.or(*old) == Some(line) && plain(text) == plain(quoted),
            review::Row::Hunk { .. } => false,
        };
        patch.rows.iter().zip(texts).position(on)
    };
    let (first, last) = (at(quote.first()?, lines[0])?, at(quote.last()?, lines[1])?);
    // Each as often as quoted.
    let mut there = HashMap::<String, usize>::new();
    texts.get(first..=last)?.iter().for_each(|row| *there.entry(plain(row)).or_default() += 1);
    let mut left = |row: &String| there.get_mut(&plain(row)).and_then(|n| Some(*n = n.checked_sub(1)?)).is_some();
    quote.iter().all(&mut left).then_some([first as u32, last as u32])
}

/// Where comment `c` is in what was read, its rows `texts`. A pull request's by its line numbers, at
/// their commit; at another, by what it quotes.
fn comment_at(c: &DiffComment, texts: &[String], patch: Option<&review::Patch>) -> Option<[u32; 2]> {
    let Some(patch) = patch.filter(|patch| patch.rows.iter().any(moves::stood)) else {
        return comment_on(c, c.rows, texts, patch);
    };
    // Without what edited moved lines were, as it quotes them: those come and go with the move.
    let kept: Vec<usize> = (0..patch.rows.len()).filter(|at| !moves::stood(&patch.rows[*at])).collect();
    let rows = kept.iter().map(|at| patch.rows[*at].clone()).collect();
    let fewer: Vec<String> = kept.iter().filter_map(|at| texts.get(*at).cloned()).collect();
    let was = c.rows.map(|row| kept.partition_point(|at| *at < row as usize) as u32);
    let (head, layers) = (patch.head.clone(), patch.layers.clone());
    let few = review::Patch { rows, head, layers, ..Default::default() };
    let at = comment_on(c, was, &fewer, Some(&few));
    // One on such a line alone.
    at.map(|at| at.map(|n| kept[n as usize] as u32)).or_else(|| comment_on(c, c.rows, texts, Some(patch)))
}

/// `comment_at` on rows all of the file's own, `was` where it was.
fn comment_on(c: &DiffComment, was: [u32; 2], texts: &[String], patch: Option<&review::Patch>) -> Option<[u32; 2]> {
    use ottospace_core::model::diff_comments::{anchor, anchor_alone};
    // A tour's stop, not placed yet: by its line, the old side's in a file the change deletes.
    if let (true, Some([line, _]), Some(patch)) = (c.tour && c.quote.is_empty(), c.lines, patch) {
        let on = |side| ottospace_core::pr_threads::rows_of([(side, line); 2], &patch.rows);
        let gone = !patch.rows.iter().any(|row| matches!(row, review::Row::Line { new: Some(_), .. }));
        return on(if gone { Side::Left } else { Side::Right });
    }
    if !c.for_pr() {
        let same = patch.zip(c.lines).and_then(|(patch, lines)| quoted_at(&c.quote, lines, patch, texts));
        return same.or_else(|| anchor(&c.quote, texts, was));
    }
    // Its lines are its own pull request's: a whole stack's are other ones.
    let there = c.spot.as_ref().zip(patch).and_then(|(spot, patch)| {
        let lines = spot.lines?;
        Some(match layer_of(&spot.of, &spot.path, patch)? {
            Some(at) => ottospace_core::layers::rows_of(&patch.rows, &patch.layers, at, lines),
            None => ottospace_core::pr_threads::rows_of(lines, &patch.rows),
        })
    });
    match there {
        Some(at) => at,
        // Alone among the lines of its hunks: the whole file has many a `}`.
        None => {
            let held = |(at, text): (usize, &String)| match patch {
                Some(patch) if !ottospace_core::pr_threads::near(&patch.rows, at) => String::new(),
                _ => text.clone(),
            };
            anchor_alone(&c.quote, &texts.iter().enumerate().map(held).collect::<Vec<_>>())
        }
    }
}

/// Where comment `c`, on rows `rows` of `whole`, is in `few`, the same diff without its changes of white
/// space. `None`: on one of those.
fn comment_within(c: &DiffComment, whole: &review::Patch, rows: [u32; 2], few: &review::Patch) -> Option<[u32; 2]> {
    let to = review::within(&whole.rows, rows, &few.rows)?;
    let lines = |row: u32| match few.rows.get(row as usize)? {
        review::Row::Line { old, new, .. } => new.or(*old),
        review::Row::Hunk { .. } => None,
    };
    // All it quotes there too.
    let lines = lines(to[0]).zip(lines(to[1]));
    let said = c.quote.is_empty()
        || lines.is_some_and(|(a, b)| quoted_at(&c.quote, [a, b], few, &diff_texts(&few.rows)).is_some());
    // Written on a line added, it is on a change: not where that reads as unchanged.
    let changed = |(quote, row): (&String, &review::Row)| !quote.starts_with('+') || row.changed();
    let kept = few.rows.get(to[0] as usize..=to[1] as usize)?;
    (said && c.quote.iter().zip(kept).all(changed)).then_some(to)
}

/// The layer of `patch`, a whole stack's diff, that is pull request `of`'s change of its file `path`; `Some(None)`: it
/// is that one's own diff. None: a commit not pushed, or of others: its lines are not those GitHub numbered.
fn layer_of(of: &Of, path: &str, patch: &review::Patch) -> Option<Option<usize>> {
    let head = Some(&of.head);
    if patch.layers.is_empty() {
        return (patch.head.as_ref() == head).then_some(None);
    }
    let its = |layer: &Layer| (layer.number, layer.head.as_ref()) == (Some(of.number), head) && layer.path == path;
    patch.layers.iter().position(its).map(Some)
}

/// Where each thread of viewer `pane`'s pull requests is on `patch`, its diff, and why beside its line.
fn threads_at<'a>(
    threads: &'a [(Of, Vec<&'a Thread>)],
    patch: &'a review::Patch,
) -> impl Iterator<Item = (&'a Thread, [u32; 2], Option<Off>)> {
    threads.iter().flat_map(|(of, all)| all.iter().map(move |thread| (of, *thread))).filter_map(|(of, thread)| {
        let (rows, off) = match layer_of(of, &thread.path, patch)? {
            Some(at) => ottospace_core::layers::place(thread, &patch.rows, &patch.layers, at)?,
            None => (ottospace_core::pr_threads::place(thread, &patch.rows)?, None),
        };
        Some((thread, rows, off))
    })
}

/// Whether a comment or a pull request's thread of viewer `pane` is on a line of `whole` that `few`, the
/// same diff without its changes of white space, leaves out.
fn commented_space(
    model: &ottospace_core::model::Model,
    pane: PaneId,
    few: Option<&review::Patch>,
    whole: &review::Patch,
) -> bool {
    let all = diff_texts(&whole.rows);
    let lost = |c: &DiffComment| {
        comment_at(c, &all, Some(whole))
            .is_some_and(|rows| few.is_none_or(|few| comment_within(c, whole, rows, few).is_none()))
    };
    if model.viewer_comments(pane).iter().any(|c| c.github.is_none() && lost(c)) {
        return true;
    }
    // As many changed lines there as here: one of white space alone reads as unchanged.
    let count = |all: &review::Patch, [first, last]: [u32; 2]| {
        all.rows[first as usize..=last as usize].iter().filter(|row| row.changed()).count()
    };
    let left_out = |rows| {
        few.is_none_or(|few| {
            review::within(&whole.rows, rows, &few.rows).is_none_or(|to| count(whole, rows) != count(few, to))
        })
    };
    threads_at(&model.viewer_pr_threads(pane), whole).any(|(_, rows, _)| left_out(rows))
}

/// The line row `row` is of the file as its page has it (`before`: as it was): none for the other
/// side's or a hunk's start.
fn page_line(body: &Body, row: u32, before: bool) -> Option<u32> {
    match body {
        Body::Diff(patch, _) => match patch.rows.get(row as usize)? {
            review::Row::Line { old, new, .. } => *(if before { old } else { new }),
            review::Row::Hunk { .. } => None,
        },
        Body::Lines(..) => Some(row + 1),
        _ => None,
    }
}

/// The first line of its page from the top of `core`'s view.
fn top_line(core: &ottospace_core::viewer::Viewer, body: &Body) -> Option<u32> {
    let row = core.insets.row(core.top);
    (row..=row.saturating_add(core.page.max(1))).find_map(|row| page_line(body, row, core.before))
}

/// What a diff says at line `line` of its page's side.
fn line_text(body: &Body, line: u32, before: bool) -> Option<&str> {
    let Body::Diff(patch, _) = body else { return None };
    let row = row_of_line(body, line, before)?;
    match patch.rows.get(row as usize)? {
        review::Row::Line { text, .. } => Some(text),
        review::Row::Hunk { .. } => None,
    }
}

/// `top_line` and what it says.
fn top_text(core: &ottospace_core::viewer::Viewer, body: &Body) -> Option<(u32, String)> {
    let line = top_line(core, body)?;
    Some((line, line_text(body, line, core.before).unwrap_or_default().to_string()))
}

/// The line that says `text`, the nearest to `line`: another pull request's has it elsewhere. Else `line`.
fn line_like(body: &Body, line: u32, text: &str, before: bool) -> u32 {
    let Body::Diff(patch, _) = body else { return line };
    let says = |(at, row): (usize, &review::Row)| match row {
        review::Row::Line { text: said, .. } if said == text => page_line(body, at as u32, before),
        _ => None,
    };
    let near = patch.rows.iter().enumerate().filter_map(says).min_by_key(|at| at.abs_diff(line));
    near.filter(|_| !text.trim().is_empty()).unwrap_or(line)
}

/// Viewer `pane` with line `line` of its file at the top.
fn held_at(model: &ottospace_core::model::Model, pane: PaneId, body: &Body, line: u32) -> Option<Action> {
    let core = model.viewer(pane)?;
    let (top, page) = (core.insets.shown(row_of_line(body, line, core.before)?), core.page);
    Some(Action::ViewerScrolled { pane, top, most: core.most.unwrap_or(top).max(top), page })
}

/// The row line `line` of the file is on, else the next one there: a diff's by its page's side.
fn row_of_line(body: &Body, line: u32, before: bool) -> Option<u32> {
    match body {
        Body::Diff(patch, _) => {
            let mut rows = 0..patch.rows.len() as u32;
            rows.find(|row| page_line(body, *row, before).is_some_and(|at| at >= line))
        }
        Body::Lines(..) => Some(line.saturating_sub(1)),
        _ => None,
    }
}

/// The extension of the file at `path`: `rs` of `src/main.rs`, empty for none.
pub(super) fn extension(path: &str) -> &str {
    Path::new(path).extension().and_then(|ext| ext.to_str()).unwrap_or("")
}

/// Lines as an editor numbers them: a last line with no newline counts, an empty file has none.
fn line_count(text: &str) -> u32 {
    let lines = text.split('\n').count() - usize::from(text.ends_with('\n') || text.is_empty());
    lines.min(u32::MAX as usize) as u32
}

/// A diff view's stamp: its file's, and its checkout's `HEAD` log (`repos::head_log`), so a
/// commit with the file untouched reads its diff again.
fn diff_stamp(path: &str) -> Stamp {
    let top = Path::new(path).parent().and_then(crate::repos::checkout_of).map(|(top, _)| top);
    let head = top.as_deref().and_then(crate::repos::head_log).unwrap_or(0);
    // The index too: `git add` changes a staged or unstaged diff, never the file.
    let index = top.as_deref().and_then(crate::repos::index_stamp).unwrap_or(0);
    let mix = head.rotate_left(32) ^ index;
    // A removed file's diff changes with them too.
    Some(stamp(path).map_or((std::time::UNIX_EPOCH, mix, 0), |(at, len, ino)| (at, len ^ mix, ino)))
}

fn stamp(path: &str) -> Stamp {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len(), meta.ino()))
}

/// A stamp as the core keeps it (`caret::Stamp`).
fn core_stamp(stamp: Stamp) -> ottospace_core::caret::Stamp {
    let (modified, len, ino) = stamp?;
    let ns = modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some([ns.min(u128::from(u64::MAX)) as u64, len, ino])
}

/// Why a client's `open_file` opens nothing: a path the viewer does not take, or no regular file
/// there now. `None`: it opens.
pub fn open_refusal(path: &str) -> Option<String> {
    if !viewer::sound(path) {
        return Some("open_file: the path must be absolute and one line".into());
    }
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() => None,
        Ok(_) => Some(format!("{path} is not a regular file")),
        Err(_) => Some(format!("no file at {path}")),
    }
}

/// The file name a viewer's header shows, and the folder its links are judged in.
pub fn name_and_dir(path: &str) -> (String, String) {
    let name = path.rsplit('/').next().unwrap_or(path).to_string();
    let dir = Path::new(path).parent().map_or_else(|| "/".into(), |dir| dir.to_string_lossy().into_owned());
    (name, dir)
}

/// The keys a viewer takes, named as `vim::Keys::press` reads them: the character typed, else
/// the key's name, `ctrl-` before it with ⌃. `None`: a ⌘ or ⌥ shortcut, which is not the viewer's.
pub(crate) fn key_name(event: &KeyDownEvent) -> Option<String> {
    let (key, m) = (&event.keystroke, event.keystroke.modifiers);
    if m.platform || m.alt || m.function {
        return None;
    }
    if m.control {
        return Some(format!("ctrl-{}", key.key));
    }
    match key.key_char.as_deref() {
        Some(typed) if typed.chars().count() == 1 && !typed.chars().any(char::is_control) => Some(typed.to_string()),
        _ if matches!(key.key.as_str(), "g" | "v") && m.shift => Some(key.key.to_uppercase()),
        _ => Some(key.key.clone()),
    }
}

/// ⌥Z, wrapping turned (`alt-z`). While text is typed not where it types a letter of the layout's (Polish
/// ż): the US one's Ω alone gives way.
fn wrap_key(event: &KeyDownEvent, types: bool) -> Option<String> {
    let name = with_mods(&event.keystroke);
    let letter = types && event.keystroke.key_char.as_deref().is_some_and(|typed| typed != "Ω");
    (name == "alt-z" && !letter && !event.is_held).then_some(name)
}

/// ⌘Y, ⇧⌘Space, F2, F12, ⇧F12, F8, ⇧F8, ⇧⇥ in a snippet, and ⌥Esc for ⌃Space, where macOS keeps that for its input sources.
fn language_key(event: &KeyDownEvent) -> Option<String> {
    let name = with_mods(&event.keystroke);
    (matches!(
        name.as_str(),
        "cmd-y" | "cmd-shift-space" | "f2" | "f12" | "shift-f12" | "f8" | "shift-f8" | "alt-escape" | "shift-tab"
    ) && !event.is_held)
        .then_some(name)
}

/// A character ⌥ types (`ä`, `€`), for vim's search: `None` with ⌘ or ⌃, or when it types none.
fn alt_typed(event: &KeyDownEvent) -> Option<String> {
    let m = event.keystroke.modifiers;
    let typed = event.keystroke.key_char.as_deref().filter(|_| m.alt && !m.platform && !m.control)?;
    (typed.chars().count() == 1 && !typed.chars().any(char::is_control)).then(|| typed.to_string())
}

impl Workspace {
    /// When `sync_viewers` next looks for a change on disk: the main loop sleeps until then.
    pub(crate) fn viewers_due(&self) -> Option<Instant> {
        let due = |view: &FileView| {
            let every = if view.seen.is_some() { SETTLE / 2 } else { LOOK };
            (view.reading.is_none() && view.looking.is_none()).then(|| view.looked + every)
        };
        // A message in the editor is on no disk.
        let disk =
            self.viewers.iter().filter(|(id, _)| ![DRAFT, RAIL].contains(id)).filter_map(|(_, view)| due(view)).min();
        // An animation on show: its next frame.
        let frames = self.animated_panes().into_iter().filter_map(|id| {
            let (view, core) = (self.viewers.get(&id)?, self.model.viewer(id)?);
            let Body::Picture(picture) = &view.body else { return None };
            playing(core).then(|| match &picture.stream {
                Some(stream) => stream.borrow().next_change(Instant::now()),
                None => picture.next_change(view.began.elapsed()).map(|at| view.began + at),
            })?
        });
        disk.into_iter().chain(frames).min()
    }

    /// The editor's view on a message, made as it opens and gone as it closes: drawn in the same frame.
    pub(crate) fn sync_draft(&mut self) {
        let given = self.model.editing.as_ref().map(|editing| editing.given.as_str());
        let shown = self.viewers.get(&DRAFT).and_then(|view| view.text.as_deref());
        if given != shown {
            self.viewers.remove(&DRAFT);
            self.viewers.extend(given.map(|text| (DRAFT, FileView::draft(text))));
        }
    }

    /// How far viewer `id` scrolls, in points: said by its text, which may be newer than what was last laid
    /// out. `None`: no text of lines, nor a diff.
    fn lines_max(&self, id: PaneId) -> Option<f32> {
        let (view, core) = (self.viewers.get(&id)?, self.model.viewer(id)?);
        let (lines, folded) = match &view.body {
            Body::Lines(..) => (self.model.viewer_buffer(id)?.lines(), 0),
            Body::Diff(patch, _) => (patch_rows(patch), core.insets.less() as usize),
            _ => return None,
        };
        let rows = lines + spare_rows(&self.model, id) + core.insets.rows() as usize - folded;
        Some((rows as f32 * LINE - f32::from(view.handle().bounds().size.height)).max(0.))
    }

    /// Where each viewer's long lines break, once its text, its width or the setting is another: after a
    /// key, in the same frame; and each tick, for a new size.
    pub(crate) fn wraps_due(&mut self, window: &Window, cx: &gpui::App) -> Vec<Action> {
        let ids: Vec<PaneId> = self.viewers.keys().copied().collect();
        ids.into_iter().filter_map(|id| self.wraps_of(id, window, cx)).collect()
    }

    /// A file read again counts its text's versions from 0: its lines are broken anew.
    pub(crate) fn reread(&mut self) {
        self.viewers.values_mut().for_each(|view| view.wrapped = None);
    }

    /// A diff's rows read again are broken anew, those that say what they did as they were.
    pub(crate) fn diff_reread(&mut self, pane: PaneId) {
        let diff = self.viewers.get_mut(&pane).filter(|view| matches!(view.body, Body::Diff(..)));
        if let Some(was) = diff.and_then(|view| view.wrapped.as_mut()) {
            was.version = u64::MAX;
        }
    }

    /// The rail's diff of file `path`, read: `rows` as its viewer has them. The actions tell the core.
    pub(crate) fn rail_viewer(&mut self, path: &str, rows: Option<Drawn>) -> Vec<Action> {
        if self.viewers.get(&RAIL).is_none_or(|view| view.path != path) {
            self.viewers.insert(RAIL, FileView { diff: true, ..FileView::empty(path.into()) });
        }
        let Some(view) = self.viewers.get_mut(&RAIL) else { return Vec::new() };
        // Lines folded: the one at its top is there still, as in `sync_viewers`.
        let core = self.model.viewer(RAIL).filter(|core| core.folds_any());
        let core = core.filter(|core| core.start_hunk.is_none() && !core.start_last);
        self.lines_held.extend(core.and_then(|core| top_line(core, &view.body)).map(|line| (RAIL, line)));
        view.body = rows.map_or(Body::None, |(patch, marks)| Body::Diff(patch, marks));
        view.place = true;
        let outline = Action::ViewerOutline { pane: RAIL, of: view.outline() };
        let told = diff_rows_text(RAIL, path, &view.body).into_iter().chain([outline]).collect();
        self.diff_reread(RAIL);
        told
    }

    /// The rail's diff was drawn narrower than `least`.
    pub(crate) fn rail_diff_under(&self, least: f32) -> bool {
        let width = self.viewers.get(&RAIL).map_or(0., |view| f32::from(view.handle().bounds().size.width));
        width > 1. && width < least
    }

    /// Where the rail's diff is scrolled.
    pub(crate) fn rail_list(&self) -> UniformListScrollHandle {
        self.viewers.get(&RAIL).map(|view| view.lines.clone()).unwrap_or_default()
    }

    fn wraps_of(&mut self, id: PaneId, window: &Window, cx: &gpui::App) -> Option<Action> {
        let (view, buffer) = (self.viewers.get_mut(&id)?, self.model.viewer_buffer(id));
        let version = match &view.body {
            Body::Diff(..) => 0,
            _ => buffer?.version(),
        };
        let gutter = gutter(&self.model, id, &view.body)?;
        let size = view.handle().bounds().size;
        // A message's rows on show are said with them.
        let height = if id == DRAFT { f32::from(size.height) } else { 0. };
        let columns = self.model.viewer_columns(id);
        let now =
            Wrapped { width: f32::from(size.width) - 2. * SIDE - gutter.text - BLOCK_W, height, version, columns };
        if size.width <= px(0.) || size.height <= px(0.) || view.wrapped == Some(now) {
            return None;
        }
        let kept = view.wrapped.is_some_and(|was| (was.width, was.columns) == (now.width, now.columns));
        let known = Some(std::mem::take(&mut view.breaks)).filter(|_| kept).unwrap_or_default();
        let (wraps, breaks) = match (columns, &view.body, buffer) {
            (Some(at), Body::Diff(patch, _), _) => {
                broken(diff_lines(patch, cell(cx)), now.width, at, known, window, cx)
            }
            (Some(at), _, Some(buffer)) => {
                let lines = (0..buffer.lines()).map(|line| (line as u32, buffer.line(line), 0.));
                broken(lines, now.width, at, known, window, cx)
            }
            _ => Default::default(),
        };
        let none = wraps.is_empty() && self.model.viewer(id)?.wraps.is_empty();
        let size = (id == DRAFT).then(|| {
            let next: usize = wraps.iter().map(|wrap| wrap.starts.len()).sum();
            let max = (draft_rows(&self.model, next as u32) as f32 * LINE - height).max(0.);
            [(max / LINE).ceil() as u32, (height / LINE).floor() as u32]
        });
        view.breaks = breaks;
        let edited = view.wrapped.replace(now).is_some_and(|was| was.version != now.version);
        if none && id != DRAFT {
            return None;
        }
        // Lines on their way into a fold were so many rows: there at once.
        view.motion.folding.replace(Vec::new());
        view.unlaid.set(true);
        Some(Action::ViewerWraps { pane: id, wraps, size, edited })
    }

    /// Lines were broken again: where `effects` scroll a view for it, it is at once.
    pub(crate) fn wrapped(&mut self, effects: &[Effect]) {
        for (id, view) in self.viewers.iter_mut().filter(|(_, view)| view.unlaid.get()) {
            view.snaps = effects.iter().any(|e| matches!(e, Effect::ViewerScroll { pane, .. } if pane == id));
        }
    }

    /// Each tick: a view for each viewer pane, the files read handed to the core, changes on
    /// disk read again once they settle, and the core told where each view on show is.
    pub(crate) fn sync_viewers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let files: HashMap<PaneId, (String, Shows, bool, Option<review::Base>)> = self
            .model
            .viewers
            .iter()
            .filter_map(|(id, view)| match &self.model.pane(*id)?.kind {
                ottospace_core::Kind::File { path } => {
                    Some((*id, (path.clone(), view.shows, view.diff, view.base.clone())))
                }
                _ => None,
            })
            .collect();
        // Pictures of viewers closed or reused since (`forget_viewer`), and those replaced below.
        let mut retired = std::mem::take(&mut self.retired_pictures);
        self.viewers.retain(|id, view| {
            // A file's view and its diff's are two: one going to the other is read again.
            let kept = files
                .get(id)
                .is_some_and(|(path, _, diff, base)| *path == view.path && *diff == view.diff && *base == view.base);
            // A description left and come back to before this look: drawn already, the core waits for it again.
            let told = view.brief.is_some() && view.reading.is_none();
            let kept = kept && !(told && self.model.viewer(*id).is_some_and(|core| core.read == Read::Reading));
            if !kept {
                retired.extend(view.frames());
            }
            kept || *id == DRAFT || *id == RAIL && self.model.viewer(RAIL).is_some_and(|view| !view.is_brief())
        });
        if self.viewers.get_mut(&DRAFT).and_then(|view| view.live.as_mut()).is_some_and(Live::take) {
            cx.notify();
        }
        let mut actions = Vec::new();
        // The checkouts Repos lists now: a diff read again asks git only of these.
        let roots = if files.values().any(|(_, _, diff, _)| *diff) { self.model.checkout_roots() } else { Vec::new() };
        let spaceless = self.model.whitespace_ignored();
        // Their top line put back by an action below: laid out once it is taken.
        let mut held = HashSet::new();
        for (id, (path, shows, diff, base)) in &files {
            // The rail reads its own diffs (`rail_diff_tick`), not its brief.
            if *id == RAIL && !self.model.rail_brief_shown() {
                continue;
            }
            // Code and text, not a diff: its text for the editor's caret. A Preview's too, of text it keeps.
            let buffer = self.model.viewer_buffer(*id);
            let keep = !*diff && (matches!(shows, Shows::Code | Shows::Text) || buffer.is_some());
            let unsaved = buffer.filter(|buffer| *shows == Shows::Markdown && buffer.dirty());
            let version = unsaved.map(Buffer::version);
            let unsaved = || unsaved.map(|buffer| (buffer.version(), Arc::from(buffer.text())));
            let view = (self.viewers.entry(*id)).or_insert_with(|| {
                let brief = base.as_ref().filter(|base| base.is_brief());
                let brief = brief.and_then(|base| self.model.brief_words(base));
                FileView::new(
                    path.clone(),
                    *shows,
                    *diff,
                    base.clone(),
                    roots.clone(),
                    keep,
                    spaceless,
                    brief,
                    unsaved(),
                )
            });
            view.keep = keep;
            if *diff {
                view.roots.clone_from(&roots);
            }
            // A comment typed there is on the rows it was begun on: what is read waits for its end.
            let waits = self.model.typed_comment(*id).is_some() && view.old_diff(self.diffs_held.get(id));
            if !waits && let Some(Ok((mut read, mut loaded, at))) = view.reading.as_ref().map(Receiver::try_recv) {
                view.reading = None;
                view.space = None;
                match loaded {
                    Some(Loaded::Spaceless(less, whole)) => {
                        let (all, patch, marks) = *whole;
                        let few = match less.as_deref() {
                            Some(Loaded::Diff(few, _)) => Some(few),
                            _ => None,
                        };
                        // A line changed is one removed and one added: counted once.
                        let by = |of: fn(&review::Patch) -> u32| of(&patch).saturating_sub(few.map_or(0, of));
                        let lines = (!patch.cut).then(|| by(|p| p.added).max(by(|p| p.removed)));
                        // A hunk picked in the city is a row of the whole diff.
                        let asked = self.model.viewer(*id).is_some_and(|core| core.start_hunk.is_some());
                        let why = match asked {
                            true => Some("white space shown"),
                            false => commented_space(&self.model, *id, few, &patch).then_some(FOR_A_COMMENT),
                        };
                        if let Some(why) = why {
                            view.space = Some(Space::Shown(why));
                            (read, loaded) = (all, Some(Loaded::Diff(patch, marks)));
                        } else {
                            let (whole, marks) = (Rc::new(patch), Rc::new(marks));
                            view.space = Some(Space::Hidden(Hidden { lines, read: all, whole, marks, owed: false }));
                            loaded = less.map(|less| *less);
                        }
                    }
                    Some(Loaded::Spaced(patch, marks)) => {
                        view.space = Some(Space::Shown("white space not hidden"));
                        loaded = Some(Loaded::Diff(patch, marks));
                    }
                    other => loaded = other,
                }
                view.stamp = at;
                let (_, dir) = name_and_dir(path);
                // The frames it drew before leave GPUI's atlas, whatever comes in their place.
                retired.extend(view.frames());
                let mut text = None;
                // Unsaved text over a file gone or no longer text: drawn as it was (`viewer_lost`).
                let drawn = matches!(loaded, Some(Loaded::Lines(..) | Loaded::Markdown(..)));
                let mut kept = self.model.viewer_dirty(*id) && !drawn;
                // Edit over a file gone: the typed text's lines.
                if kept && matches!(view.body, Body::None) {
                    let typed = self.model.viewer_buffer(*id).map(|buffer| buffer.text().to_string());
                    (kept, loaded) = (false, typed.map(|typed| lines_of(path, *shows, typed, false)));
                }
                // A diff with folded lines read again: the line at its top is there still.
                let core = self.model.viewer(*id).filter(|core| core.folds_any());
                let core = core.filter(|core| core.start_hunk.is_none() && !core.start_last);
                let line = core.and_then(|core| top_line(core, &view.body));
                // Read again by `gw`: the line that was at the top is there still; at the top now, if it was scrolled
                // under a comment meanwhile.
                let held_line = self.diffs_held.remove(id).filter(|held| held.path == *path);
                let held_line = held_line.and_then(|held| match &view.body {
                    Body::Diff(..) => top_text(self.model.viewer(*id)?, &view.body),
                    _ => held.line,
                });
                view.body = match loaded {
                    _ if kept => std::mem::replace(&mut view.body, Body::None),
                    Some(Loaded::Markdown(blocks, kept)) => {
                        text = kept;
                        Body::Markdown(Rc::new(blocks))
                    }
                    Some(Loaded::Lines(lines, marks, colours, kept)) => {
                        text = kept;
                        Body::Lines(Rc::new(lines), Rc::new(marks), colours.map(Rc::new))
                    }
                    Some(Loaded::Picture(picture)) => {
                        // A new picture (read again: maybe fewer frames) starts at its first.
                        (view.began, _) = (Instant::now(), view.frame.replace(0));
                        Body::Picture(Rc::new(picture))
                    }
                    Some(Loaded::Diff(patch, marks)) => Body::Diff(Rc::new(patch), Rc::new(marks)),
                    // The read thread made any text lines or markdown; a spaceless diff is one of these by now.
                    Some(Loaded::Text(_) | Loaded::Spaceless(..) | Loaded::Spaced(..)) | None => Body::None,
                };
                if let Body::Markdown(blocks) = &view.body {
                    // Each picture once, however often it is named: one read thread each.
                    let mut wanted = std::collections::BTreeSet::new();
                    crate::conversation::images(blocks, &mut |image| drop(wanted.insert(image.to_string())));
                    for image in wanted {
                        // Read again with the file: a picture beside it may have changed too.
                        let thumb = crate::conversation::read_thumb(image.clone(), Some(dir.clone()));
                        self.drawer.thumbs.insert(image, thumb);
                    }
                }
                view.place = true;
                actions.push(Action::ViewerRead { pane: *id, path: path.clone(), read });
                actions.extend(diff_rows_text(*id, path, &view.body));
                let before = self.model.viewer(*id).is_some_and(|core| core.before);
                let held_line = held_line.map(|(line, text)| line_like(&view.body, line, &text, before));
                self.lines_held.extend(held_line.or(line).map(|line| (*id, line)));
                if let Some((text, file)) = text {
                    let stamp = core_stamp(view.stamp);
                    // A text read anew may be a new buffer, its versions counted from 0 again.
                    (view.live, view.text) = (None, Some(text.clone()));
                    actions.push(Action::ViewerText { pane: *id, path: path.clone(), file, text, stamp });
                } else if view.keep && !kept && matches!(view.body, Body::Lines(..)) {
                    // Its read began while it was drawn: again, for its text.
                    view.read(*shows);
                }
                cx.notify();
            }
            if view.live.as_mut().is_some_and(Live::take) {
                cx.notify();
            }
            // A Preview of text typed in another pane, saved or undone since: drawn again.
            if view.reading.is_none() && version != view.unsaved.as_ref().map(|(version, _)| *version) {
                view.unsaved = unsaved();
                view.read(*shows);
            }
            let outline = view.outline();
            // By value too: an empty one is new each time, and sent each tick would never let the app rest.
            if !Arc::ptr_eq(&outline, &view.outlined) && outline != view.outlined {
                view.outlined = outline.clone();
                actions.push(Action::ViewerOutline { pane: *id, of: outline });
            }
            // A change on disk: read again once it has held still for `SETTLE` (an editor's save
            // may write twice). Looked at more often while a change settles.
            let every = if view.seen.is_some() { SETTLE / 2 } else { LOOK };
            if view.reading.is_none() && view.looking.is_none() && view.looked.elapsed() >= every {
                view.looked = Instant::now();
                let (send, looking) = channel();
                let (path, diff) = (path.clone(), view.diff);
                std::thread::spawn(move || {
                    let _ = send.send(if diff { diff_stamp(&path) } else { stamp(&path) });
                    ottospace_mac::wake::nudge();
                });
                view.looking = Some(looking);
            }
            let looked = view.looking.as_ref().map(Receiver::try_recv);
            if let Some(Ok(now)) = looked {
                view.looking = None;
                match &view.seen {
                    _ if now == view.stamp => view.seen = None,
                    Some((seen, since)) if *seen == now => {
                        if since.elapsed() >= SETTLE {
                            view.seen = None;
                            view.read(*shows);
                        }
                    }
                    _ => view.seen = Some((now, Instant::now())),
                }
            }
        }
        // Owed since lines were selected: shown now that none are.
        let owed = |(id, view): (&PaneId, &FileView)| match &view.space {
            Some(Space::Hidden(hidden)) if hidden.owed => Some(*id),
            _ => None,
        };
        for id in self.viewers.iter().filter_map(owed).collect::<Vec<_>>() {
            held.insert(id);
            actions.extend(self.space_shown(id));
        }
        // Turned while a comment was typed there: read again now that none is.
        let turned = |(id, view): (&PaneId, &FileView)| {
            (*id != RAIL && view.diff && view.spaceless != spaceless && self.model.typed_comment(*id).is_none())
                .then_some(*id)
        };
        for id in self.viewers.iter().filter_map(turned).collect::<Vec<_>>() {
            self.diff_again(id);
            cx.notify();
        }
        // Under the Curtain nothing is seen, though macOS may call the window visible (`Model::keeps_behind`).
        // SAFETY: GPUI's own view, on the main thread.
        let visible = crate::ns_view(window).is_none_or(|view| unsafe { ottospace_mac::window::visible(view) });
        let seen = visible && self.model.curtain.is_none();
        let rail_seen = self.rail_diff_seen(cx).unwrap_or(seen);
        // Where each drawn view is, once laid out: put at the core's line after a read, then told.
        let mut drawn = self.model.drawn_panes();
        drawn.extend(self.model.editor_drawn().then_some(DRAFT));
        drawn.extend((self.rail_diff_drawn() || self.model.rail_brief_shown()).then_some(RAIL));
        // Out of sight, no view is still: its moment starts when it is on show again.
        for (id, view) in &mut self.viewers {
            let seen = if *id == RAIL { rail_seen } else { seen };
            if view.still.is_some() && (!seen || !drawn.contains(id)) {
                view.still = Some(Instant::now());
            }
        }
        for wraps in self.wraps_due(window, cx) {
            if let Action::ViewerWraps { pane, .. } = &wraps {
                held.insert(*pane);
            }
            actions.push(wraps);
            cx.notify();
        }
        let draft = self.lines_max(DRAFT);
        for id in drawn {
            let (Some(view), Some(core)) = (self.viewers.get_mut(&id), self.model.viewer(id)) else { continue };
            // The pending read sets the requested hunk. Place it once its rows have layout.
            if core.start_hunk.is_some()
                || (view.reading.is_some() && self.model.typed_comment(id).is_none())
                || matches!(view.body, Body::None)
                || held.contains(&id)
                || (view.unlaid.get() && id != DRAFT)
                || self.lines_held.iter().any(|(on, _)| *on == id)
            {
                continue;
            }
            let handle = view.handle();
            let height = f32::from(handle.bounds().size.height);
            let max = draft.filter(|_| id == DRAFT).unwrap_or(f32::from(handle.max_offset().height));
            if height <= 0. {
                continue;
            }
            // Its comments' openings, at this width: the line at the top stays where it is.
            let mut said = measured(&self.model, id, &view.body, f32::from(handle.bounds().size.width), window);
            // Under a line now gone, none: as the core has it, or the two would never agree.
            said.retain(|said| said.inset.after < core.rows());
            let insets: Vec<Inset> = said.iter().map(|said| said.inset).collect();
            let was = view.said.replace(said);
            let now = core.opened(insets.clone());
            if now != core.insets && id != DRAFT {
                if let Some(was) = was.filter(|_| !crate::dial::calm()) {
                    view.ease_insets(&was, &core.insets, &now, height);
                }
                let (offset, top) = (view.motion.top_to(&handle), view.motion.top_row(&handle));
                let by = core.insets.moved(top, &now) as f32 - top as f32;
                if by != 0. {
                    view.motion.jump(&handle, (offset + by * LINE).max(0.));
                }
                view.told = None;
                actions.push(Action::ViewerInsets { pane: id, insets });
                cx.notify();
                continue;
            }
            if view.place {
                view.place = false;
                view.motion.jump(&handle, (core.top as f32 * LINE).min(max));
                view.told = None;
                cx.notify();
            }
            let (most, page) = ((max / LINE).ceil() as u32, (height / LINE).floor() as u32);
            // At the end is at `most`, though the last step is less than a line. Easing: where it ends.
            let offset = view.motion.top_to(&handle);
            let top = if offset >= max - 1. && max > 0. { most } else { view.motion.top_row(&handle) };
            let now = [top.min(most), most, page];
            if view.told != Some(now) {
                (view.told, view.still) = (Some(now), Some(Instant::now()));
                actions.push(Action::ViewerScrolled { pane: id, top: now[0], most, page });
            } else if core.diff && view.still.is_some_and(|since| since.elapsed() >= REST) {
                view.still = None;
                actions.push(Action::ViewerRested { pane: id });
            }
        }
        // An animation on show moves to its next frame when its time comes; none at rest, none
        // off show, none paused (or under Reduce Motion, until played).
        for id in self.animated_panes() {
            let (Some(view), Some(core)) = (self.viewers.get(&id), self.model.viewer(id)) else { continue };
            let Body::Picture(picture) = &view.body else { continue };
            // Paused, it stays on the frame on show (the first until it ever played).
            let mut left = Vec::new();
            let at = match &picture.stream {
                _ if !playing(core) => view.frame.get(),
                Some(stream) if !seen => {
                    stream.borrow_mut().hold(Instant::now());
                    view.frame.get()
                }
                Some(stream) => {
                    let mut stream = stream.borrow_mut();
                    left = stream.advance(Instant::now());
                    stream.frame().0
                }
                None => picture.frame_at(view.began.elapsed()),
            };
            if view.frame.replace(at) != at || !left.is_empty() {
                self.picture_frames += 1;
                cx.notify();
            }
            // The frames a stream leaves go from GPUI's atlas: only the one on show stays.
            retired.extend(left);
        }
        for image in retired {
            cx.drop_image(image, Some(window));
        }
        for action in actions {
            self.dispatch(action, Origin::System, window, cx);
        }
        // Once the rows are read, and folded.
        for (id, line) in std::mem::take(&mut self.lines_held) {
            let held = self.viewers.get(&id).and_then(|view| held_at(&self.model, id, &view.body, line));
            if let Some(held) = held {
                self.dispatch(held, Origin::System, window, cx);
            }
        }
    }

    /// "File…" in the picker: the open panel, then the file the user picked in a viewer, in a new
    /// tab first with `new_tab`. A test run shows no panel; it counts the ask.
    pub(crate) fn choose_file(&mut self, axis: Axis, new_tab: bool, window: &Window, cx: &mut Context<Self>) {
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            self.file_prompts += 1;
            return;
        }
        let options =
            gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Open".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.first().map(|path| path.to_string_lossy().into_owned()) else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                if new_tab {
                    this.dispatch(Action::NewEmptyTab, Origin::User, window, cx);
                }
                let open =
                    Action::OpenFile { path, axis, beside: None, reuse: false, at: None, owner: None, tab: false };
                this.dispatch(open, Origin::User, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// ⌘-click in terminal `id` at `at`: a path there to a text or markdown file (from the shell's
    /// folder, or `~`) opens in the viewer beside, reused for the next one, at the line written
    /// after it (`a.rs:12`, `a.rs:12-14`). False: no such file, and the click is the terminal's as before.
    pub(crate) fn terminal_path_click(
        &mut self,
        id: PaneId,
        at: CellPoint,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // A path a machine printed is not this Mac's file.
        let Some(terminal) = self.terminals.get(&id).filter(|t| !t.is_elsewhere()) else { return false };
        let Some((typed, lines)) = terminal.lines().get(at.row).and_then(|line| viewer::path_at(line, at.col)) else {
            return false;
        };
        let cwd = terminal.cwd().or_else(|| self.model.pane(id).and_then(|pane| pane.cwd.clone()));
        let home = std::env::var("HOME").ok();
        let Some(path) = viewer::absolute(&typed, cwd.as_deref(), home.as_deref()) else { return false };
        let Some(real) = fs::canonicalize(&path).ok().filter(|real| real.is_file()) else { return false };
        let real = real.to_string_lossy().into_owned();
        if !viewer::opens_on_click(&real) {
            return false;
        }
        let open = Action::OpenFile {
            path: real,
            axis: Axis::Right,
            beside: Some(id),
            reuse: true,
            at: lines,
            owner: None,
            tab: false,
        };
        self.dispatch(open, self.input, window, cx);
        cx.notify();
        true
    }

    /// The core moved a view (a key): there it eases, from where it is drawn; at once
    /// under Reduce Motion, and for an edit's follow (typing snaps).
    pub(crate) fn viewer_scroll(&mut self, pane: PaneId, top: u32, cx: &mut Context<Self>) {
        let edited = self.model.viewer_buffer(pane).map(Buffer::version);
        let unlaid = self.viewers.get(&pane).is_some_and(|view| pane == DRAFT || view.unlaid.get());
        let lines = self.lines_max(pane).filter(|_| unlaid);
        if let Some(view) = self.viewers.get_mut(&pane) {
            let still = crate::dial::calm() || std::mem::take(&mut view.snaps);
            let (handle, m) = (view.handle(), &view.motion);
            let height = f32::from(handle.bounds().size.height);
            let max = lines.unwrap_or(f32::from(handle.max_offset().height));
            let to = (top as f32 * LINE).min(max.max(0.));
            let drawn = -f32::from(handle.offset().y);
            let edited = m.aimed.get().is_some_and(|(_, version)| Some(version) != edited);
            if still || edited || height <= 0. {
                handle.set_offset(point(px(0.), -px(to)));
                m.top.set(snapped(to));
                m.set.set(None);
            } else {
                // From where it is drawn; the wheel's place if the wheel moved it since.
                let mut glide = m.top.get();
                if m.set.get() != Some(drawn) {
                    glide.snap(drawn);
                }
                let springs = crate::config::live().developer.springs();
                glide.aim(to, crate::loop_ms(), springs.spring, springs.zeta);
                m.top.set(glide);
                m.set.set(Some(drawn));
            }
            m.keyed.set(true);
            view.told = None;
            cx.notify();
        }
    }

    /// What viewer `id`'s board scrolls by, its keys' motion on it: the file's own, not on show under it.
    pub(crate) fn board_scroll(&self, id: PaneId, cx: &gpui::App) -> Option<ScrollHandle> {
        let view = self.viewers.get(&id)?;
        self.viewer_motion(id, view, cx);
        Some(view.handle())
    }

    /// `Effect::DiffFolded`.
    pub(crate) fn diff_folded(&mut self, pane: PaneId, was: &Insets, held: u32, cx: &mut Context<Self>) {
        let (Some(view), Some(core)) = (self.viewers.get_mut(&pane), self.model.viewer(pane)) else { return };
        view.ease_folds(was, &core.insets, held);
        cx.notify();
    }

    /// This frame's motion of viewer `id`: its scroll eased (or given way to the wheel); its
    /// caret's place measured and followed sideways, and its ride over the view aimed there: a
    /// key's move glides, an edit, a drag or the wheel snaps. All before its rows are laid out, so
    /// a snap shows in this frame.
    fn viewer_motion(&self, id: PaneId, view: &FileView, cx: &gpui::App) {
        let (m, handle, now) = (&view.motion, view.handle(), crate::loop_ms());
        view.unlaid.set(false);
        m.now.set(now);
        m.still.set(crate::dial::calm());
        m.head.set(false);
        let widest = m.widest.replace(0.);
        if let Some(set) = m.set.get() {
            let offset = handle.offset();
            if -f32::from(offset.y) != set {
                m.top.set(snapped(-f32::from(offset.y)));
                m.set.set(None);
            } else {
                // A bounce never past either end.
                let (top, max) = (m.top.get(), f32::from(handle.max_offset().height).max(0.));
                let y = top.at(now).clamp(0., max);
                handle.set_offset(point(offset.x, -px(y)));
                m.set.set(top.moving(now).then_some(y));
            }
        }
        m.shown_top.set(-f32::from(handle.offset().y));
        let caret = self.model.viewer(id).and_then(|view| view.caret.as_ref());
        let (Some(caret), Some(buffer)) = (caret, self.model.viewer_buffer(id)) else {
            // No caret : no text left scrolled sideways.
            m.aimed.set(None);
            m.left.set(snapped(0.));
            m.shown_left.set(0.);
            m.keyed.set(false);
            return;
        };
        let aim = (caret.head, buffer.version());
        let (keyed, remeasure) = (m.keyed.take(), m.remeasure.take());
        let moved = m.aimed.get() != Some(aim);
        let edited = m.aimed.get().is_some_and(|(_, version)| version != aim.1);
        let snap = m.still.get() || m.dragging.get() || edited || m.aimed.get().is_none();
        // An edit lands the view too, so the caret it snapped to shows.
        if let (true, Some(_)) = (edited, m.set.get()) {
            let y = m.top.get().to().clamp(0., f32::from(handle.max_offset().height).max(0.));
            handle.set_offset(point(handle.offset().x, -px(y)));
            m.top.set(snapped(y));
            m.set.set(None);
            m.shown_top.set(y);
        }
        m.dragging.set(m.dragging.get() && view.pressed);
        let width = m.area.get()[0];
        m.area.set([width, f32::from(handle.bounds().size.height)]);
        let wide = width != m.wide.replace(width);
        if moved || remeasure {
            let line = buffer.line_of(caret.head);
            m.line.set(line as u32);
            if !remeasure {
                let (row, indent) = self.model.viewer(id).map_or((0..0, 0), |v| {
                    let row = v.wraps.row(line, caret.head - buffer.line_start(line));
                    (v.wraps.span(buffer, line, row), v.wraps.indent(line, row))
                });
                let x = caret_x(&buffer.text()[row.clone()], caret.head - row.start, m.shaper.borrow().as_ref(), cx);
                m.x.set(x + indent as f32 * cell(cx));
            }
        }
        m.row.set(self.model.viewer(id).map_or(0, |v| v.caret_row(buffer, caret.head)) as f32 * LINE);
        // The caret's shape by vim's mode: a block, a line under it while an operator waits or in
        // Replace, else a bar; the change eases, at once at first.
        let waits = self.model.viewer(id).and_then(|v| v.vim.as_ref()).is_some_and(|vim| vim.operating());
        let block = match self.model.viewer_mode(id) {
            _ if waits => 2.,
            Some(Mode::Replace) => 2.,
            Some(mode) if mode != Mode::Insert => 1.,
            _ => 0.,
        };
        let mut shape = m.shape.get();
        if shape.to() != block {
            match m.still.get() || m.aimed.get().is_none() {
                true => shape.snap(block),
                false => {
                    let springs = crate::config::live().developer.springs();
                    shape.aim(block, now, springs.spring, springs.zeta)
                }
            }
            m.shape.set(shape);
        }
        m.aimed.set(Some(aim));
        // Sideways: the caret kept in sight on every key (once laid out), not only a move.
        let mut left = m.left.get();
        // An edit lands a sideways glide where it was going: typed text never slides.
        if snap && left.moving(now) {
            left.snap(left.to());
            m.left.set(left);
        }
        let springs = crate::config::live().developer.springs();
        // Wrapped, its line fits, unless too long to be; the wheel may be along another too long.
        let fits =
            self.model.viewer_columns(id).is_some() && buffer.line(buffer.line_of(caret.head)).len() <= MAX_WRAPPED;
        let follows = moved || keyed || wide || remeasure;
        if fits && (follows || widest <= width) {
            left.snap(0.);
            m.left.set(left);
        } else if !fits && width > 0. && follows {
            let goal = glide::across(left.to(), width, m.x.get());
            if goal != left.to() {
                match snap || wide {
                    true => left.snap(goal),
                    false => left.aim(goal, now, springs.spring, springs.zeta),
                }
                m.left.set(left);
            }
        }
        m.shown_left.set(left.at(now).max(0.));
        // Over the view: from where it shows to where it lands; the wheel carries it at once.
        let to = [m.x.get() - left.to(), m.row.get() - m.top_to(&handle)];
        let mut ride = m.ride.get();
        if snap {
            ride.snap(to);
        } else if to != ride.to() {
            // A key's move glides, as does a correction mid-way; the wheel carries it at once.
            match moved || keyed || (remeasure && ride.moving(now)) {
                true => ride.aim(to, now, &springs),
                false => ride.snap(to),
            }
        }
        m.ride.set(ride);
    }

    /// Viewer `pane`'s save wrote its file, `written` its stamp: no change to read again. A later
    /// write's stamp differs, and is read.
    pub(crate) fn viewer_written(&mut self, pane: PaneId, written: ottospace_core::caret::Stamp) {
        let shows = self.model.viewer(pane).map(|view| view.shows);
        if let Some(view) = self.viewers.get_mut(&pane) {
            // A read on its way may be of the text before it: read again.
            if let Some(shows) = shows.filter(|_| view.reading.is_some()) {
                view.read(shows);
            }
            let at = |[ns, len, ino]: [u64; 3]| (std::time::UNIX_EPOCH + std::time::Duration::from_nanos(ns), len, ino);
            (view.stamp, view.seen) = (written.map(at), None);
        }
    }

    /// Viewer `pane`'s save found its file changed: read now, for the conflict foot's Take theirs.
    pub(crate) fn viewer_reread(&mut self, pane: PaneId) {
        let shows = self.model.viewer(pane).map(|view| view.shows);
        if let (Some(view), Some(shows)) = (self.viewers.get_mut(&pane), shows)
            && view.reading.is_none()
        {
            view.read(shows);
        }
    }

    /// Viewer `id`'s colours brought up to its text once edited: moved with each edit,
    /// made again off the main thread (`recolour`). Before an edit the read's colours hold.
    fn follow_colours(&mut self, id: PaneId) {
        let Some(buffer) = self.model.viewer_buffer(id).filter(|b| b.version() > 0) else { return };
        let Some(view) = self.viewers.get_mut(&id) else { return };
        if view.live.is_none() {
            let (Body::Lines(_, marks, colours), Some(text)) = (&view.body, &view.text) else { return };
            let base = match colours {
                Some(colours) => Base::Tree(colours.clone()),
                None => Base::Lexed(marks.clone(), extension(&view.path).to_string()),
            };
            view.live = Some(Live::new(base, text.clone()));
        }
        if let Some(live) = &mut view.live {
            live.follow(buffer);
        }
    }

    /// A `#heading` or footnote link clicked in viewer `pane`: its block to the top, as a wheel
    /// would scroll it; the next frame tells the core where the view is.
    pub(crate) fn viewer_anchor(&mut self, pane: PaneId, anchor: &str, cx: &mut Context<Self>) {
        let Some(view) = self.viewers.get(&pane) else { return };
        let Body::Markdown(blocks) = &view.body else { return };
        if let Some(at) = markdown::anchor_at(blocks, anchor) {
            view.scroll.scroll_to_top_of_item(at);
            cx.notify();
        }
    }

    /// A key while the focused viewer has the keyboard. True: it was the viewer's. Esc with
    /// nothing typed and no lines marked is left for the toast, a shortcut for its binding.
    pub(crate) fn viewer_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) -> bool {
        // Editable: its editing keys, arrows, ⌃ moves, pages and Esc; what types is the input method's.
        if self.model.keyboard_editor().is_some() {
            let m = event.keystroke.modifiers;
            let scrolls = m.control || matches!(event.keystroke.key.as_str(), "escape" | "pageup" | "pagedown");
            // Vim's Normal and Visual modes (`editor.vim`): every key is named, letters are commands.
            let mode = self.model.keyboard_viewer().and_then(|id| self.model.viewer_mode(id));
            let commands = mode.is_some();
            // Text, or the character a command waits for.
            let types = mode.is_none_or(|mode| mode.types()) || self.model.viewer_pending().is_some();
            let named = crate::editing::edit_name(event)
                .or_else(|| arrow_name(event))
                .or_else(|| wrap_key(event, types).filter(|key| self.model.viewer_takes(key)))
                .or_else(|| language_key(event))
                .or_else(|| (scrolls || commands).then(|| key_name(event)).flatten())
                .or_else(|| commands.then(|| alt_typed(event)).flatten());
            let Some(key) = named.filter(|key| self.model.viewer_takes(key)) else { return false };
            let id = self.model.keyboard_viewer();
            self.dispatch(Action::ViewerKey { key }, self.input, window, cx);
            // The caret followed into sight again, even where it already was (⌘↓ at the end).
            if let Some(view) = id.and_then(|id| self.viewers.get(&id)) {
                view.motion.keyed.set(true);
            }
            cx.notify();
            return true;
        }
        // A diff's caret: ⇧ arrows, and what a search takes (⌫, a letter of ⌥).
        let caret = self.model.keyboard_viewer().filter(|id| self.model.viewer_mode(*id).is_some());
        let searches = caret.is_some_and(|id| self.model.viewer_search(id).is_some());
        let named = searches.then(|| crate::editing::edit_name(event).or_else(|| alt_typed(event))).flatten();
        let named = named.or_else(|| caret.and_then(|_| arrow_name(event).or_else(|| language_key(event))));
        // ⌘S on a Preview's unsaved text.
        let named = named.or_else(|| crate::editing::edit_name(event).filter(|key| key == "cmd-s"));
        let Some(key) = named.or_else(|| wrap_key(event, false)).or_else(|| key_name(event)) else { return false };
        // Not the viewer's (a shortcut such as ⌃Tab): it goes on to its binding, and drops a count.
        let takes = self.model.viewer_takes(&key);
        // Held, it would resolve a thread and reopen it, over and over, for all to see; Space, read a
        // review's every file.
        if event.is_held && takes && (key == "R" || self.model.viewer_reads(&key)) {
            return true;
        }
        if !takes && self.model.viewer_pending().is_none() {
            return false;
        }
        self.dispatch(Action::ViewerKey { key }, self.input, window, cx);
        // As a file's caret: followed into sight again.
        if let Some(view) = caret.and_then(|id| self.viewers.get(&id)) {
            view.motion.keyed.set(true);
        }
        cx.notify();
        takes
    }

    /// The pointer over viewer `id`'s `line` at byte `column`: a press, then its moves
    /// as a drag until it is let go; moves with none pressed are nothing.
    fn viewer_point(
        &mut self,
        id: PaneId,
        line: usize,
        column: u32,
        mut pointer: Pointer,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.viewers.get_mut(&id) else { return };
        // A drag's moves snap, up to the aim after it is let go.
        if pointer != Pointer::Up {
            view.motion.dragging.set(matches!(pointer, Pointer::Drag | Pointer::Column));
        }
        match pointer {
            Pointer::Down { .. } => view.pressed = true,
            Pointer::Another => view.column = true,
            Pointer::Drag if view.column => pointer = Pointer::Column,
            Pointer::Up if view.column => {
                view.column = false;
                view.motion.dragging.set(false);
                return;
            }
            _ if !view.pressed => return,
            Pointer::Up => view.pressed = false,
            Pointer::Drag | Pointer::Column => {}
        }
        let line = line.min(u32::MAX as usize) as u32;
        self.dispatch(Action::ViewerPoint { pane: id, line, column, pointer }, self.input, window, cx);
        // Let go where the drag's last move was drawn: the next move glides.
        let at = self.model.viewer(id).and_then(|v| v.caret.as_ref()).map(|c| c.head);
        let at = at.zip(self.model.viewer_buffer(id).map(Buffer::version));
        if let Some(view) = self.viewers.get(&id).filter(|_| pointer == Pointer::Up)
            && view.motion.aimed.get() == at
        {
            view.motion.dragging.set(false);
        }
        cx.notify();
    }

    /// The line of its file, from 0, that row `row` of diff `id` is; none: a line removed, or no line.
    pub(crate) fn diff_line(&self, id: PaneId, row: u32) -> Option<u32> {
        page_line(&self.viewers.get(&id)?.body, row, false)?.checked_sub(1)
    }

    /// ⌘-click in viewer `id`: to where that word is defined, if a server may be asked.
    fn definition_click(&mut self, id: PaneId, line: usize, column: u32, window: &Window, cx: &mut Context<Self>) {
        if self.model.language_reads(id) {
            // The pane's own click focuses it after this one's: too late to ask there.
            self.dispatch(Action::Focus { pane: id }, self.input, window, cx);
            if id == ottospace_core::model::rail_review::RAIL {
                // Its window takes it at the next tick: too late too.
                self.rail_keys_told(true, window, cx);
            }
            self.viewer_point(id, line, column, Pointer::Down { clicks: 1, shift: false }, window, cx);
            self.viewer_point(id, line, column, Pointer::Up, window, cx);
            let step = ottospace_core::model::language::Step::Definition;
            self.dispatch(Action::Language(step), self.input, window, cx);
        }
    }

    /// The gutter's slot left of viewer `id`'s line `at`: a speech bubble on the caret's line, whose click
    /// comments on it (`ViewerComment`); empty on the others, so the numbers stay put.
    fn gutter_plus(&self, id: PaneId, at: usize, first: bool, cx: &mut Context<Self>) -> gpui::AnyElement {
        // Not on the empty row after a last line break: no line to comment on (`Viewer::rows`).
        let view = self.model.viewer(id);
        let on = (self.model.viewer_buffer(id).zip(view.and_then(|v| v.caret.as_ref())))
            .is_some_and(|(buffer, caret)| buffer.line_of(caret.head) == at)
            && view.is_some_and(|v| at < v.rows() as usize)
            && first;
        let slot = div().flex_none().w(px(SLOT)).h(px(LINE));
        if !on {
            return slot.into_any_element();
        }
        let line = at.min(u32::MAX as usize) as u32;
        let vim = self.model.viewer_mode(id).is_some();
        let tip = if vim { "Comment on this line  gm" } else { "Comment on this line" };
        slot.id(ElementId::Name(format!("viewer-plus:{id}").into()))
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .hover(|d| d.bg(rgb(theme::SELECTED)))
            .cursor_pointer()
            .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.into()))))
            .child(gpui::svg().path("icons/comment.svg").size(px(12.)).text_color(rgb(theme::PRIMARY)))
            .child(crate::shown_mark(&self.marks, crate::Mark::ViewerPlus(id)))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::ViewerComment { pane: id, line }, this.input, window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    /// ⌘A in the focused viewer with the editor's caret: its whole text. False: not the viewer's.
    pub(crate) fn viewer_select_all(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let caret =
            self.model.keyboard_viewer().and_then(|id| self.model.viewer(id)).is_some_and(|v| v.caret.is_some());
        if caret {
            self.dispatch(Action::ViewerKey { key: "cmd-a".into() }, self.input, window, cx);
            cx.notify();
        }
        caret
    }

    /// ⌘C in the focused viewer: its selection to the clipboard, the user's alone. False: none.
    pub(crate) fn viewer_copy(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((id, text)) = self.model.viewer_copy().filter(|_| self.input == Origin::User) else { return false };
        let text = text.to_string();
        self.copy_text(text, Some(id), ottospace_core::clip::Verb::Copied, cx);
        true
    }

    /// A read on its way: nothing for `SPIN_DELAY` (most reads are done by then), then a spinner
    /// fading in over `SPIN_FADE`; at once under Reduce Motion.
    fn viewer_loading(&self, id: PaneId, view: Option<&FileView>, cx: &mut Context<Self>) -> AnyElement {
        let calm = crate::dial::calm();
        let age = view.map_or(SPIN_DELAY, |view| view.asked.elapsed()).saturating_sub(SPIN_DELAY);
        let shown = if calm { 1. } else { (age.as_secs_f32() / SPIN_FADE.as_secs_f32()).min(1.) };
        let line = div().opacity(shown).text_lg().child(self.spinner_glyph(calm));
        // An idea's page is typed in before its file is read.
        let ime = self.viewer_ime_canvas(id, cx);
        div().relative().size_full().flex().items_center().justify_center().children(ime).child(line).into_any_element()
    }

    /// The input method talks to an editable viewer with the keyboard while no field has it. Not in
    /// vim's Normal or Visual mode: there letters are commands, never text.
    fn viewer_ime_canvas(&self, id: PaneId, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let typing = self.model.viewer_mode(id).is_none_or(Mode::types);
        (self.model.keyboard_editor() == Some(id) && self.model.field().is_none() && typing).then(|| {
            let (focus, workspace) = (self.focus.clone(), cx.entity());
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    window.handle_input(&focus, gpui::ElementInputHandler::new(bounds, workspace), cx)
                },
            )
            .absolute()
            .size_full()
        })
    }

    /// A viewer pane's body: what the file is, else why it is not shown.
    pub(crate) fn viewer_body(&self, id: PaneId, path: &str, cx: &mut Context<Self>) -> AnyElement {
        let read = self.model.viewer(id).map(|view| view.read.clone()).unwrap_or_default();
        let said = |text: String| {
            div()
                .w_full()
                .px_4()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .text_sm()
                .text_center()
                .text_color(rgb(theme::MUTED))
                .child(div().max_w_full().child(text))
                .child(div().max_w_full().text_xs().child(path.to_string()))
        };
        // A picture not shown here: the browser may, the user's click opens it there.
        let picture_said = |text: String| {
            let control = format!("viewer-browser:{id}");
            let label = ui::Button::Secondary("Open in browser".into());
            let open = ui::button(ElementId::Name(control.clone().into()), label, ui::State::Rest)
                .mt_2()
                .child(self.controls.mark(control))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.dispatch(Action::WebPopOut { pane: id }, this.input, window, cx);
                }));
            said(text).child(open).into_any_element()
        };
        let said = |text: String| said(text).into_any_element();
        let view = self.viewers.get(&id);
        if let Some(view) = view {
            self.viewer_motion(id, view, cx);
        }
        if matches!(read, Read::Shown { .. })
            && let Some(factory) = self.model.factory_shown(id)
        {
            return self.factory_floor(id, factory, cx);
        }
        let from = self.model.viewer(id).and_then(|v| v.base.as_ref()).map(|b| b.base.as_str());
        let shown = match read {
            Read::Reading => return self.viewer_loading(id, view, cx),
            // Armed before its text was kept, or not kept yet (`routines::keep_armed`).
            Read::Missing if from == Some(review::ARMED) => {
                return said("No copy of it as you armed it: arm it again, and its next change shows here".into());
            }
            Read::Missing if from == Some(review::BRIEF) => {
                return said("Its pull request is not open any more".into());
            }
            Read::Missing => return said("File not found".into()),
            Read::TooLarge { bytes } => {
                let image = self.model.viewer(id).is_some_and(|v| v.shows == Shows::Image);
                let most = if image { viewer::MAX_IMAGE_BYTES } else { MAX_BYTES };
                let size = ottospace_core::calendar::fetch::size;
                let text = format!("Too large: {}; the viewer reads up to {}", size(bytes), size(most));
                return if image { picture_said(text) } else { said(text) };
            }
            Read::NotFile => return said("Not a regular file".into()),
            Read::Binary if self.model.viewer(id).is_some_and(|v| v.shows == Shows::Image) => {
                return picture_said("This picture could not be read".into());
            }
            Read::Binary => return said("Not text: the viewer shows text, markdown and pictures".into()),
            Read::Unreadable => return said("Could not be read".into()),
            Read::TooManyPixels { width, height, frames } => {
                let (most, of) = match frames > 1 {
                    true => (viewer::MAX_FRAME_PIXELS, " a frame of a long animation"),
                    false => (viewer::MAX_PIXELS, ""),
                };
                let most = most / 1_000_000;
                return picture_said(format!(
                    "Too large: {width} × {height} pixels; the viewer decodes up to {most} million{of}"
                ));
            }
            Read::Broken => return picture_said("This picture could not be read".into()),
            // The file itself, read when no line changed; its title says so.
            Read::NoChange if view.is_some_and(|view| matches!(view.body, Body::Lines(..))) => {
                view.map(|view| &view.body)
            }
            Read::NoChange => {
                let text = match from {
                    Some(review::STAGED) => "No line staged",
                    Some(review::UNSTAGED) => "No line changed since it was staged",
                    Some(review::ARMED) => "No line changed since it was armed",
                    _ => "No line changed since the last commit",
                };
                return said(text.into());
            }
            Read::Shown { .. } | Read::Diff { .. } => view.map(|view| &view.body),
            Read::Picture { .. } => match view {
                Some(view) => return self.picture_body(id, view, cx),
                None => return self.viewer_loading(id, view, cx),
            },
        };
        let (_, dir) = name_and_dir(path);
        // Under 1, the city behind its tab shows through (`city_behind`); its fades as see-through.
        let opacity = self.model.pane_opacity(id);
        let body = match shown {
            Some(Body::Markdown(blocks)) => {
                let of = Links::File { pane: id, dir };
                let (at, through) = (format!("viewer:{id}"), 1. - opacity);
                let blocks = blocks.clone();
                // Each block a child of the scrolled list: a `#link` scrolls to its block.
                let drawn = blocks
                    .iter()
                    .enumerate()
                    .map(|(n, block)| div().max_w(px(796.)).child(self.block(&of, &at, n, block, &[], through, cx)));
                div()
                    .id(ElementId::Name(format!("viewer-md:{id}").into()))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&view.map(|view| view.scroll.clone()).unwrap_or_default())
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .text_sm()
                    .children(drawn)
                    .into_any_element()
            }
            Some(Body::Lines(lines, marks, colours)) => {
                let (lines, marks, colours) = (lines.clone(), marks.clone(), colours.clone());
                // The editor's caret: rows as its text has them, a last empty one too.
                let caret = self.model.viewer(id).and_then(|view| view.caret.clone());
                let rows = self.model.viewer_buffer(id).map_or(lines.len(), |b| b.lines());
                // The gutter's bubble on the caret's line: a comment there.
                let plus = caret.is_some();
                let motion = view.map(|view| view.motion.clone()).unwrap_or_default();
                let scrolled = view.map(FileView::handle).unwrap_or_default();
                let left = motion.shown_left.get();
                // The marked lines, by place in `lines`; a test run notes where the first is drawn.
                let marked = self.model.viewer(id).and_then(|view| view.marked);
                let marked = marked.map(|at| at.first.saturating_sub(1) as usize..at.last as usize);
                let noted = std::env::var_os("OTTOSPACE_E2E").map(|_| self.marks.clone());
                if let Some(noted) = &noted {
                    noted.borrow_mut().remove(&crate::Mark::ViewerMarked(id));
                    noted.borrow_mut().remove(&crate::Mark::ViewerCaret(id));
                }
                let notes = self.row_notes(id);
                let spare = spare_rows(&self.model, id);
                let focused = self.model.keyboard_viewer() == Some(id);
                let vim = self.model.viewer_mode(id).is_some();
                let insets = self.insets_drawn(id);
                // Its width not known yet: no line shown unwrapped for a frame.
                let wraps = self.model.viewer_buffer(id).is_some() && self.model.viewer_columns(id).is_some();
                let unwrapped = wraps && view.is_some_and(|view| view.wrapped.is_none());
                let list = uniform_list(
                    ElementId::Name(format!("viewer-lines:{id}").into()),
                    rows + spare + insets.rows(),
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        // Edited: its colours moved with the text, made again when ready.
                        this.follow_colours(id);
                        let live = this.viewers.get(&id).and_then(|view| view.live.as_ref());
                        let styled = this.viewers.get(&id).filter(|_| noted.is_some()).map(|view| &view.styled);
                        let numbers = this.viewers.get(&id).filter(|_| noted.is_some()).map(|view| &view.numbers);
                        if let Some(numbers) = numbers {
                            numbers.borrow_mut().clear();
                        }
                        // Numbered from the caret's line, which keeps its own.
                        let from = this.model.viewer_counts_from(id);
                        if let Some(styled) = styled {
                            styled.borrow_mut().clear();
                        }
                        let all = rows + spare + insets.rows();
                        let others = this.model.viewer_others(id);
                        with_more(range, all, [insets.spare(), insets.more()], |shown| {
                            let (at, part) = match insets.insets.at(shown as u32) {
                                // Only a diff folds.
                                Shown::Line(row) | Shown::Fold { first: row, .. } => (row as usize, 0),
                                // A wrapped line's next rows.
                                Shown::Wrap { line, slice } => (line as usize, slice + 1),
                                // Drawn over the rows it takes (`ThreadsOver`).
                                Shown::Inset { .. } => return div().h(px(LINE)),
                            };
                            if at >= rows {
                                return div().h(px(LINE));
                            }
                            // The row's bytes in the text, where they start in the line, and whether it goes on.
                            let core = this.model.viewer(id).zip(this.model.viewer_buffer(id));
                            let indent = core.map_or(0, |(view, _)| view.wraps.indent(at, part));
                            let (row, from_line, goes_on) = core.map_or((0..0, 0, false), |(view, buffer)| {
                                let (row, start) = (view.wraps.span(buffer, at, part), buffer.line_start(at));
                                let goes_on = row.end < start + buffer.line(at).len();
                                (row.clone(), row.start - start, goes_on)
                            });
                            let line: String = match this.model.viewer_buffer(id) {
                                Some(buffer) => buffer.text()[row.clone()].chars().take(MAX_DRAWN).collect(),
                                None => lines.get(at).map_or("", String::as_str).chars().take(MAX_DRAWN).collect(),
                            };
                            // Runs past what is drawn of a long line are cut with it.
                            let runs = match (live, &colours) {
                                (Some(live), _) => highlight::within(&highlight::from(live.line(at), from_line), &line),
                                (None, colours) => {
                                    let first = || marks.get(at).cloned().unwrap_or_default();
                                    let of = colours.as_ref().map_or_else(first, |colours| colours.line(at));
                                    highlight::within(&highlight::from(of, from_line), &line)
                                }
                            };
                            if let Some(styled) = styled {
                                let span = |(run, token): &Mark| {
                                    let token = format!("{token:?}").to_lowercase();
                                    let [from, to] = [run.start, run.end].map(|at| at + from_line);
                                    serde_json::json!({ "row": at, "from": from, "to": to, "token": token })
                                };
                                styled.borrow_mut().extend(runs.iter().map(span));
                            }
                            let number = from.map(|from| at.abs_diff(from)).filter(|by| *by > 0).unwrap_or(at + 1);
                            if let Some(numbers) = numbers.filter(|_| part == 0) {
                                numbers.borrow_mut().push([at, number]);
                            }
                            let counted = if from == Some(at) { theme::TEXT } else { theme::MUTED };
                            let y = shown as f32 * LINE + insets.shift(at as u32);
                            let rides = insets.shift(motion.line.get());
                            let visual = this.model.viewer_visual(id);
                            let lit = (caret.as_ref().zip(this.model.viewer_buffer(id))).map(|(c, b)| {
                                let mut lit = lit_row(b, c, row.clone(), goes_on, visual.as_ref());
                                let uses = this.model.language_uses(id, at, Some(at as u32));
                                lit.uses = uses_on(uses, from_line, row.len());
                                lit.leads = leads_on(this.model.language_leads(id, at), from_line, row.len());
                                let stops = this.model.language_stops(id, at);
                                lit.stops = uses_on(&stops, from_line, row.len());
                                // An empty one at the end of a row that goes on is the next one's.
                                let here = |at: &usize| {
                                    (from_line..from_line + row.len() + usize::from(!goes_on)).contains(at)
                                };
                                let empty = stops.iter().filter(|at| at.is_empty()).map(|at| at.start).filter(here);
                                lit.stops.extend(empty.map(|at| at - from_line..at - from_line));
                                let problems = this.model.language_problems(id, at, Some(at as u32));
                                lit.problems = problems_on(problems, from_line, row.len(), goes_on);
                                (lit, Rc::<str>::from(line.as_str()))
                            });
                            // The other cursors on it.
                            let others: Vec<Lit> = (this.model.viewer_buffer(id).into_iter())
                                .flat_map(|b| others.iter().map(move |(c, v)| (b, c, v)))
                                // A block's thousands: only those that reach it are looked at closely.
                                .filter(|(_, c, v)| {
                                    let at = v.as_ref().map_or_else(|| c.selection(), |(v, _)| v.clone());
                                    at.start <= row.end && at.end >= row.start
                                })
                                .map(|(b, c, visual)| lit_row(b, c, row.clone(), goes_on, visual.as_ref()))
                                .filter(Lit::shows)
                                .collect();
                            // A press past the end of a row that goes on: before its last character.
                            let most = match goes_on {
                                true => line.char_indices().next_back().map_or(0, |(at, _)| at),
                                false => line.len(),
                            };
                            let in_line = move |column: u32| (from_line + (column as usize).min(most)) as u32;
                            let drawn = line.len();
                            let text = source_line(line, runs);
                            let layout = text.layout().clone();
                            let painted = (lit.as_ref()).map(|(lit, _)| {
                                lit_canvas(
                                    lit.clone(),
                                    layout.clone(),
                                    focused,
                                    [y, rides],
                                    motion.clone(),
                                    scrolled.clone(),
                                )
                            });
                            let beside = (!others.is_empty())
                                .then(|| others_canvas(others, layout.clone(), focused, vim, motion.clone()));
                            // Where ⌃N can go.
                            let nexts = this.model.viewer_nexts(id, row.start..row.start + drawn);
                            let under = (!nexts.is_empty()).then(|| under_canvas(nexts, row.start, layout.clone()));
                            let on = marked.as_ref().is_some_and(|marked| marked.contains(&at));
                            let row = div()
                                .h(px(LINE))
                                // The pane's width: a mark's tint spans the row; its text scrolls within.
                                .w_full()
                                .relative()
                                .when(on, |row| {
                                    // A tint and a bar at its left edge, in mark mode's colour.
                                    row.bg(gpui::Hsla::from(rgb(theme::MARK)).opacity(0.14)).child(
                                        div().absolute().left_0().top_0().bottom_0().w(px(2.)).bg(rgb(theme::MARK)),
                                    )
                                })
                                .when_some(
                                    noted
                                        .as_ref()
                                        .filter(|_| part == 0 && marked.as_ref().is_some_and(|m| m.start == at)),
                                    |row, noted| row.child(crate::shown_mark(noted, crate::Mark::ViewerMarked(id))),
                                )
                                .map(|row| notes.on(row, at, part == 0))
                                .when_some(lit, |row, (_, line)| {
                                    let (press, down) = (layout.clone(), line.clone());
                                    row.on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                                            if e.modifiers.platform {
                                                // On the character under the pointer, not the nearest gap.
                                                let column = in_line(column_at(&press, &down, e.position, false));
                                                return this.definition_click(id, at, column, window, cx);
                                            }
                                            let clicks = e.click_count.clamp(1, 3) as u8;
                                            let mut column = in_line(column_at(&press, &down, e.position, clicks == 1));
                                            // A column may start over the blank past the line's end.
                                            if e.modifiers.alt && !goes_on {
                                                column += columns_past(&press, e.position, cell(cx));
                                            }
                                            let pointer = match e.modifiers.alt {
                                                true => Pointer::Another,
                                                false => Pointer::Down { clicks, shift: e.modifiers.shift },
                                            };
                                            this.viewer_point(id, at, column, pointer, window, cx);
                                        }),
                                    )
                                    .on_mouse_move(cx.listener({
                                        let (layout, line) = (layout.clone(), line.clone());
                                        move |this, e: &gpui::MouseMoveEvent, window, cx| {
                                            let pointer = match e.pressed_button {
                                                Some(gpui::MouseButton::Left) => Pointer::Drag,
                                                _ => Pointer::Up,
                                            };
                                            let mut column = in_line(column_at(&layout, &line, e.position, true));
                                            // Past the line's end, a column's drag goes on over the blank.
                                            if this.viewers.get(&id).is_some_and(|view| view.column) && !goes_on {
                                                column += columns_past(&layout, e.position, cell(cx));
                                            }
                                            this.viewer_point(id, at, column, pointer, window, cx);
                                        }
                                    }))
                                    .on_mouse_up(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _: &gpui::MouseUpEvent, window, cx| {
                                            this.viewer_point(id, at, 0, Pointer::Up, window, cx);
                                        }),
                                    )
                                    // Let go off the rows: a later press there drags nothing.
                                    .on_mouse_up_out(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _: &gpui::MouseUpEvent, window, cx| {
                                            this.viewer_point(id, at, 0, Pointer::Up, window, cx);
                                        }),
                                    )
                                })
                                .flex()
                                .whitespace_nowrap()
                                .when(plus && id != DRAFT, |row| row.child(this.gutter_plus(id, at, part == 0, cx)))
                                .child(
                                    div()
                                        .flex_none()
                                        .w(px(file_numbers(rows)))
                                        .mr(px(NUMBERS_GAP))
                                        .text_right()
                                        .text_color(rgb(counted))
                                        .when(part == 0, |cell| cell.child(SharedString::from(number.to_string()))),
                                )
                                // Its text scrolled sideways (`left`), clipped with its lights.
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .relative()
                                        .overflow_hidden()
                                        .children(painted)
                                        .children(beside)
                                        .children(under)
                                        .child(
                                            div()
                                                .relative()
                                                .left(px(-left + indent as f32 * cell(cx)))
                                                .text_color(rgb(theme::TEXT))
                                                .child(text),
                                        ),
                                );
                            insets.line(at as u32, !goes_on, div().w_full().px(px(SIDE)).child(row))
                        })
                    }),
                )
                .with_decoration(self.threads_over(id, cx))
                .track_scroll(view.map(|view| view.lines.clone()).unwrap_or_default())
                .size_full()
                .font_family(crate::terminal::font_family())
                .text_xs()
                .when(unwrapped, |list| list.opacity(0.))
                // With a caret, a sideways wheel scrolls the text sideways, never down.
                .when(plus, |list| {
                    let mut list =
                        list.on_scroll_wheel(cx.listener(move |this, e: &gpui::ScrollWheelEvent, window, cx| {
                            this.viewer_wheel_across(id, e, window, cx)
                        }));
                    list.style().restrict_scroll_to_axis = Some(true);
                    list
                });
                list.into_any_element()
            }
            Some(Body::Diff(patch, marks)) => {
                let spare = spare_rows(&self.model, id);
                // As a file's: its caret, and no line shown unwrapped for a frame.
                let plus = self.model.viewer(id).is_some_and(|view| view.caret.is_some());
                if std::env::var_os("OTTOSPACE_E2E").is_some() {
                    self.marks.borrow_mut().remove(&crate::Mark::ViewerCaret(id));
                }
                let wraps = self.model.viewer_columns(id).is_some();
                let unwrapped = wraps && view.is_some_and(|view| view.wrapped.is_none());
                let list = {
                    let core = self.model.viewer(id);
                    let change = core.and_then(|view| view.change);
                    let act = |of: fn(PaneId, u32) -> Action| -> Rc<dyn Fn(u32, &mut Window, &mut gpui::App)> {
                        let workspace = cx.weak_entity();
                        Rc::new(move |at, window, cx| {
                            let _ = workspace.update(cx, |this, cx| {
                                this.dispatch(of(id, at), this.input, window, cx);
                                cx.notify();
                            });
                        })
                    };
                    let folds = Folds {
                        open: core.map(open_folds).unwrap_or_default(),
                        turn: act(|pane, at| Action::DiffFold { pane, at: Some(at) }),
                        go: act(|pane, at| Action::DiffMoved { pane, at }),
                        controls: self.controls.clone(),
                    };
                    diff_rows(
                        id,
                        patch.clone(),
                        marks.clone(),
                        self.row_notes(id),
                        self.insets_drawn(id),
                        core.map(|view| view.wraps.clone()).unwrap_or_default(),
                        spare,
                        change,
                        folds,
                        core.is_some_and(|view| view.before),
                        plus.then(|| DiffCaret {
                            workspace: cx.weak_entity(),
                            motion: view.map(|view| view.motion.clone()).unwrap_or_default(),
                            list: view.map(FileView::handle).unwrap_or_default(),
                        }),
                    )
                }
                .with_decoration(self.threads_over(id, cx))
                .track_scroll(view.map(|view| view.lines.clone()).unwrap_or_default())
                .size_full()
                .font_family(crate::terminal::font_family())
                .text_xs()
                .when(unwrapped, |list| list.opacity(0.))
                .when(plus, |list| {
                    let mut list =
                        list.on_scroll_wheel(cx.listener(move |this, e: &gpui::ScrollWheelEvent, window, cx| {
                            this.viewer_wheel_across(id, e, window, cx)
                        }));
                    list.style().restrict_scroll_to_axis = Some(true);
                    list
                });
                list.into_any_element()
            }
            _ => return self.viewer_loading(id, view, cx),
        };
        let handle = view.map(FileView::handle).unwrap_or_default();
        let fade = crate::scrollbar::Fade { through: 1. - opacity, ..crate::scrollbar::Fade::to(theme::BACKGROUND) };
        let body = self.bars.tracked_fade(&format!("viewer:{id}"), body, &handle, fade).size_full();
        let pane = div().absolute().size_full().when(opacity == 1., |d| d.bg(rgb(theme::BACKGROUND)));
        let ime = self.viewer_ime_canvas(id, cx);
        // A conflict asks over the comment foot.
        let foot =
            self.conflict_foot(id, cx).or_else(|| self.program_foot(id, cx)).or_else(|| self.comment_foot(id, cx));
        let motion = view.map(|view| self.motion_canvas(id, view));
        let front = self.front_bar(id, cx);
        let mode = self.vim_foot(id, foot.is_some());
        // Dictating into it: the chip over its foot, in place of what is there.
        let chip = self.dictate_chip(id, cx);
        let (mode, foot) = if chip.is_some() { (None, None) } else { (mode, foot) };
        let pane = pane.children(ime).child(body).children(motion).children(front).children(mode).children(foot);
        pane.children(self.dictate_ring(crate::dictate::Spot::Pane(id)))
            .children(chip)
            .children(self.language_hint(id, cx))
            .children(self.language_card(id, cx))
            .into_any_element()
    }

    /// Over viewer `id`'s rows, after them: its caret where it is drawn and its trail, clipped to
    /// the text; where it lands (the input method's window, a test run's `caret_rect`); a frame
    /// asked for while anything of it moves (`editor_frames`).
    fn motion_canvas(&self, id: PaneId, view: &FileView) -> impl IntoElement {
        let (m, caret_at, frames) = (view.motion.clone(), view.caret_at.clone(), self.editor_frames.clone());
        let caret =
            self.model.keyboard_viewer() == Some(id) && self.model.viewer(id).is_some_and(|v| v.caret.is_some());
        // Vim's caret stays without the keyboard: its block, outlined.
        let away = !caret && self.model.viewer_mode(id).is_some();
        let noted = std::env::var_os("OTTOSPACE_E2E").map(|_| self.marks.clone());
        // The main one of several is told apart: the others have its colour.
        let several = self.model.viewer(id).is_some_and(|v| !v.cursors.is_empty());
        let main = if several { theme::TEXT } else { theme::PRIMARY };
        let ticks = if several { self.model.cursor_ticks(id) } else { Vec::new() };
        let hovers = self.model.language_hover().is_some_and(|hover| hover.pane == id);
        let hovers = hovers && self.model.language_shown().is_some();
        let shift = self.insets_drawn(id).shift(view.motion.line.get());
        let list = view.handle();
        let foot = if self.model.viewer_foot(id) { FOOT_TOP } else { 0. };
        let paint = move |_: Bounds<Pixels>, _: (), window: &mut Window, _: &mut gpui::App| {
            let now = m.now.get();
            let mut moved = false;
            // A tick at the right edge for each of several cursors, by its place in the text; the main one's over them.
            let area = list.bounds();
            for (n, at) in ticks.iter().enumerate() {
                let y = (f32::from(area.size.height) - foot - 2.).max(0.) * at;
                let tick = Bounds::new(point(area.right() - px(7.), area.top() + px(y)), gpui::size(px(5.), px(2.)));
                window.paint_quad(gpui::fill(tick, rgb(if n + 1 == ticks.len() { main } else { theme::PRIMARY })));
            }
            if let Some(noted) = &noted {
                let mut noted = noted.borrow_mut();
                noted.remove(&crate::Mark::ViewerDrawn(id));
                noted.remove(&crate::Mark::ViewerTrail(id));
                noted.remove(&crate::Mark::ViewerGlow(id));
            }
            if let (true, Some(origin)) = (away, m.origin.get()) {
                let [width, height] = m.area.get();
                let clip = Bounds::new(origin, gpui::size(px(width), px(height)));
                let [x, y] = m.head();
                let drawn = caret_box(origin, [x, y + shift], 1., m.block.get());
                window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
                    window.paint_quad(gpui::outline(drawn, rgb(main), gpui::BorderStyle::Solid));
                });
                if let Some(noted) = &noted {
                    noted.borrow_mut().insert(crate::Mark::ViewerDrawn(id), drawn);
                }
            }
            if let (true, Some(origin)) = (caret, m.origin.get()) {
                let [width, height] = m.area.get();
                let clip = Bounds::new(origin, gpui::size(px(width), px(height)));
                let bar = |[x, y]: [f32; 2]| {
                    Bounds::new(origin + point(px(x - CARET_W / 2.), px(y)), gpui::size(px(CARET_W), px(LINE)))
                };
                // It rides with its line while an inset over it opens or closes.
                let along = |[x, y]: [f32; 2], s: f32| caret_box(origin, [x, y + shift], s, m.block.get());
                // A block lets its character show through.
                let s = m.shape.get().at(now);
                let drawn = along(m.head(), s);
                let ink = gpui::Hsla::from(rgb(main)).opacity(1. - 0.45 * (1. - (s - 1.).abs()).clamp(0., 1.));
                // The trail: a streak from its tail, thin and faint, to the caret, as thick as it.
                let trail = m.ride.get().trail(now, m.area.get(), [CARET_W, LINE]);
                let strength = crate::config::live().developer.springs().trail;
                window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
                    for (at, t) in &trail {
                        let step = bar([at[0], at[1] + shift]);
                        let thin = px(LINE * (1. - t) * 0.35);
                        let step = Bounds::from_corners(
                            step.origin + point(px(0.), thin),
                            step.bottom_right() - point(px(0.), thin),
                        );
                        window.paint_quad(gpui::fill(
                            step,
                            gpui::Hsla::from(rgb(main))
                                .opacity(strength * (glide::TRAIL_FAINT + (1. - glide::TRAIL_FAINT) * t)),
                        ));
                    }
                    window.paint_quad(gpui::fill(drawn, ink));
                });
                // Scrolled out of sight (or under a foot): a faint glow at the edge it is past, over its
                // column. Placed by the list: a comment taller than the view leaves no row to go by.
                let area = list.bounds();
                let left = area.left() + px(m.gutter.get());
                let (width, height) = (f32::from(area.right() - left), f32::from(area.size.height) - foot);
                let [x, y] = m.head();
                let away = glide::away(y + shift, height, LINE);
                if away != 0. {
                    let edge = if away < 0. { -1. } else { height - 1. };
                    let at = point(left + px(x.clamp(0., width.max(0.)) - GLOW_W / 2.), area.top() + px(edge));
                    let glow = Bounds::new(at, gpui::size(px(GLOW_W), px(2.)));
                    let shade = |opacity: f32, blur: f32, spread: f32| gpui::BoxShadow {
                        color: gpui::Hsla::from(rgb(main)).opacity(opacity * away.abs()),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(blur),
                        spread_radius: px(spread),
                    };
                    let round = gpui::Corners::all(px(1.));
                    let clip = Bounds::new(area.origin, gpui::size(area.size.width, px(height)));
                    window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
                        window.paint_shadows(glow, round, &[shade(0.45, 14., 4.), shade(0.5, 3., 0.)]);
                    });
                    if let Some(noted) = &noted {
                        noted.borrow_mut().insert(crate::Mark::ViewerGlow(id), glow);
                    }
                }
                // Where it lands: its ride's end, over the view as it will rest, in its shape; once its row shows.
                let landed = caret_box(origin, m.ride.get().to(), m.shape.get().to(), m.block.get());
                if m.head.get() {
                    // The hover beside it is placed by where it was: once more.
                    moved = caret_at.replace(Some(landed)) != Some(landed) && hovers;
                }
                if let Some(noted) = &noted {
                    let mut noted = noted.borrow_mut();
                    if m.head.get() {
                        noted.insert(crate::Mark::ViewerCaret(id), landed);
                    }
                    noted.insert(crate::Mark::ViewerDrawn(id), drawn);
                    if let Some((tail, _)) = trail.first() {
                        noted.insert(crate::Mark::ViewerTrail(id), bar([tail[0], tail[1] + shift]).union(&drawn));
                    }
                }
            }
            if m.moving(now) {
                frames.set(frames.get() + 1);
                window.request_animation_frame();
            } else if m.remeasure.get() || moved {
                window.request_animation_frame();
            }
        };
        canvas(|_, _, _| {}, paint).absolute().size_full()
    }

    /// Viewer `id`'s vim mode at its bottom right (`editor.vim`), and the search being typed;
    /// `over` a foot (a conflict's, the comments'), above it. Outlined without the keyboard, as its caret.
    fn vim_foot(&self, id: PaneId, over: bool) -> Option<gpui::Div> {
        let mode = self.model.viewer_mode(id);
        let colour = |mode| match mode {
            Mode::Normal => theme::MUTED,
            Mode::Insert | Mode::Replace => theme::PRIMARY,
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock => theme::VISUAL,
        };
        // How many cursors, and the key that leaves one.
        let count = self.model.viewer(id).map_or(0, |view| view.cursors.others.len()) + 1;
        let several = (count > 1).then(|| {
            let esc = if mode.is_none_or(|mode| mode == Mode::Normal) { "  esc one cursor" } else { "" };
            div().text_color(rgb(theme::MUTED)).child(format!("{count} cursors{esc}"))
        });
        let nexts = self.model.viewer_goes_next(id);
        let nexts = nexts.then(|| div().text_color(rgb(theme::MUTED)).child("⌃N next  ⌃X skip"));
        if mode.is_none() && several.is_none() && nexts.is_none() {
            return None;
        }
        let search = self.model.viewer_search(id).map(|typed| {
            div().px_2().rounded_md().bg(rgb(theme::RAISED)).text_color(rgb(theme::TEXT)).child(format!("{typed}▏"))
        });
        let foot =
            div().absolute().bottom(px(if over { 44. } else { 4. })).right_3().flex().items_center().gap_2().text_xs();
        let kind = match self.model.keyboard_viewer() == Some(id) {
            true => crate::ui::Pill::Mode,
            false => crate::ui::Pill::ModeAway,
        };
        // A diff is always in Normal: said once it is not.
        let diff = self.model.viewer(id).is_some_and(|view| view.diff);
        let mode = mode.filter(|mode| !diff || *mode != Mode::Normal);
        let pill = mode.map(|mode| crate::ui::pill(mode.word(), kind(colour(mode))));
        Some(foot.children(search).children(several).children(nexts).children(pill))
    }

    /// A sideways wheel or swipe over viewer `id`'s text: it follows at once, no further
    /// than the widest line on show goes.
    fn viewer_wheel_across(&mut self, id: PaneId, e: &gpui::ScrollWheelEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(view) = self.viewers.get(&id) else { return };
        let d = e.delta.pixel_delta(window.line_height());
        if d.x.abs() <= d.y.abs() {
            return;
        }
        let m = &view.motion;
        let width = m.area.get()[0];
        // Wrapped, all of it shows.
        if self.model.viewer_columns(id).is_some() && m.widest.get() <= width {
            return;
        }
        let most = (m.widest.get() + glide::MARGIN - width).max(0.);
        let left = (m.left.get().at(crate::loop_ms()) - f32::from(d.x)).clamp(0., most);
        m.left.set(snapped(left));
        cx.notify();
    }

    /// ⌘↵: the comment being typed alone, else all not sent. Held, once: the rest would follow the one.
    pub(crate) fn comments_go(&mut self, by: Origin, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(action) = self.model.comments_go() else { return false };
        if !ottospace_mac::window::key_repeating() {
            self.tray_go(action, by, window, cx);
        }
        true
    }

    /// Comments on their way. From the second display's diff, what asks more first (the new-task box, "Submit
    /// review?") is in ottospace's window: it comes forward.
    pub(crate) fn tray_go(&mut self, action: Action, by: Origin, window: &Window, cx: &mut Context<Self>) {
        let (review, composing) = (action == Action::ReviewSubmit, self.model.compose.is_some());
        self.dispatch(action, by, window, cx);
        let asks = if review { self.model.confirm.is_some() } else { !composing && self.model.compose.is_some() };
        if asks {
            self.side_rail_asked(window, cx);
        }
    }

    /// The tray: the workspace's comments, by file, and the way they go (⌘↵) or ×.
    fn comment_tray(&self, id: PaneId, cx: &mut Context<Self>) -> gpui::Div {
        let comments = self.model.space_comments();
        let n = comments.len();
        let mut files: Vec<&str> = Vec::new();
        for c in &comments {
            let name = c.shown.rsplit('/').next().unwrap_or(&c.shown);
            if !files.contains(&name) {
                files.push(name);
            }
        }
        let said = format!("{} · {}", counted(n), files.join(" · "));
        let go = if self.model.comments_reach_agent() { "Send to agent ⌘↵" } else { "New task with them ⌘↵" };
        let send = tray_button(go, true, &self.marks, crate::Mark::CommentTray(0))
            .child(self.controls.mark(format!("tray:send:{id}")))
            .on_click(
                cx.listener(|this, _, window, cx| this.tray_go(Action::DiffCommentsSend, this.input, window, cx)),
            );
        let discard = tray_button("×", false, &self.marks, crate::Mark::CommentTray(1)).on_click(
            cx.listener(|this, _, window, cx| drop(this.dispatch(Action::DiffCommentsDiscard, this.input, window, cx))),
        );
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().text_color(rgb(theme::TEXT)).child(crate::cut_text(said)))
            .child(send)
            .child(discard)
    }

    /// The tray's Undo, beside what else it holds.
    fn comments_back(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<gpui::Div>> {
        self.model.space_discarded()?;
        let undo = tray_button("Undo", false, &self.marks, crate::Mark::CommentTray(2));
        Some(undo.on_click(
            cx.listener(|this, _, window, cx| drop(this.dispatch(Action::DiffCommentsUndo, this.input, window, cx))),
        ))
    }

    /// The tray's part for a pull request (`pr_post`): how many wait for it and Submit review, or
    /// that they are on their way.
    fn review_tray(&self, id: PaneId, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let row = || div().flex().flex_none().items_center().gap_2().text_color(rgb(theme::TEXT));
        if let [going, rest @ ..] = &self.model.posting[..] {
            let then = rest.iter().map(|next| format!("#{}", next.of.number)).collect::<Vec<_>>().join(", ");
            let then = if then.is_empty() { then } else { format!(" then {then}") };
            return Some(row().child(format!("Posting {} to PR #{}…{then}", going.counted(), going.of.number)));
        }
        let (said, submit) = match &self.model.review_drafts_in(Some(id))[..] {
            [] => return None,
            [one] => (format!("{} for PR #{}", one.count(), one.of.number), "Submit review…"),
            all => {
                let n: usize = all.iter().map(|one| one.count()).sum();
                (format!("{n} for {} PRs", all.len()), "Submit reviews…")
            }
        };
        let submit = tray_button(submit, true, &self.marks, crate::Mark::CommentTray(3))
            .child(self.controls.mark(format!("tray:submit:{id}")))
            .on_click(cx.listener(|this, _, window, cx| this.tray_go(Action::ReviewSubmit, this.input, window, cx)));
        let discard = tray_button("Discard", false, &self.marks, crate::Mark::CommentTray(4)).on_click(
            cx.listener(|this, _, window, cx| drop(this.dispatch(Action::ReviewDiscard, this.input, window, cx))),
        );
        Some(row().child(said).child(submit).child(discard))
    }

    /// Viewer `id`'s selection and commented rows, as its rows draw them.
    fn row_notes(&self, id: PaneId) -> RowNotes {
        let picked = self.model.viewer(id).and_then(|view| view.selected());
        let threads = self.model.drawn_comments(id).into_iter();
        let mut noted: Vec<_> = threads.map(|c| (c.rows, colour(c.to))).collect();
        noted.extend(self.model.typed_comment(id).map(|typed| (typed.rows, colour(typed.to))));
        let body = self.viewers.get(&id).map(|view| &view.body).filter(|_| !noted.is_empty());
        let edge = body.and_then(|body| gutter(&self.model, id, body)).map_or(0., |gutter| gutter.edge);
        RowNotes { picked, noted: Rc::new(noted), edge }
    }

    /// What opens between viewer `id`'s lines as drawn this frame.
    fn insets_drawn(&self, id: PaneId) -> Rc<InsetsDrawn> {
        let (Some(core), Some(view)) = (self.model.viewer(id), self.viewers.get(&id)) else { return Rc::default() };
        let (m, insets) = (&view.motion, core.insets.clone());
        let now = m.now.get();
        m.opening.borrow_mut().retain(|(_, glide)| glide.moving(now));
        m.closing.borrow_mut().retain(|(_, glide)| glide.moving(now));
        // Lines opening past the view's end are drawn as far as the view was: scrolled, they are open.
        let scrolled = (m.folding_at.get() + f32::from(view.handle().offset().y)).abs() > 1.;
        m.folding.borrow_mut().retain(|fold| {
            let cut = !fold.folds && fold.tall.to() < insets.within([fold.from, fold.last]) as f32 * LINE;
            fold.tall.moving(now) && !(cut && scrolled)
        });
        let drawn =
            |&Folding { from, last, folds, tall }: &Folding| Folding { from, last, folds, tall: tall.at(now).max(0.) };
        let folding: Vec<_> = m.folding.borrow().iter().map(drawn).collect();
        let covered = |id: u32| m.opening.borrow().iter().find(|(of, _)| *of == id).map_or(0., |(_, g)| g.at(now));
        let said = view.said.as_deref().unwrap_or_default();
        let each = (0..).map_while(|index| insets.get(index)).map(|inset| {
            let known = said.iter().find(|said| said.inset.id == inset.id);
            (Said { inset: *inset, ..known.cloned().unwrap_or_default() }, covered(inset.id))
        });
        let each: Vec<_> = each.collect();
        let closing: Vec<_> =
            m.closing.borrow().iter().map(|(said, glide)| (said.clone(), glide.at(now).max(0.))).collect();
        if each.is_empty() && closing.is_empty() {
            return Rc::new(InsetsDrawn { insets, folding, ..InsetsDrawn::default() });
        }
        let gutter = gutter(&self.model, id, &view.body).unwrap_or_default();
        Rc::new(InsetsDrawn { each, insets, gutter, closing, folding })
    }

    /// Over viewer `id`'s rows, moving with them: what of its threads takes the pointer or types.
    fn threads_over(&self, id: PaneId, cx: &mut Context<Self>) -> ThreadsOver {
        let folded = self.model.drawn_comments(id).into_iter().filter(|c| c.folded);
        let mut folded: Vec<_> = folded.collect();
        folded.sort_by_key(|c| c.rows[1]);
        let chips = folded
            .into_iter()
            .map(|c| (c.id, c.rows[1], c.said.len(), Label::of(c, &self.model), colour(c.to)))
            .collect();
        ThreadsOver { workspace: cx.entity(), pane: id, insets: self.insets_drawn(id), chips }
    }

    /// The foot of thread `thread` in viewer `id`: the field of what is typed and who will see it, else
    /// a box to answer in, and its keys where they are the thread's.
    fn thread_foot(&self, id: PaneId, thread: u32, foot: Foot, room: f32, cx: &mut Context<Self>) -> gpui::Div {
        let workspace = cx.weak_entity();
        let act = |act: ThreadAct| {
            let does = does(&workspace, id, thread, act);
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut gpui::App| does(window, cx)
        };
        let keys = self.model.thread_keys_shown(id);
        let button = |n: u8, label: gpui::Div| {
            label
                .id(("thread-foot", n as usize))
                .relative()
                .cursor_pointer()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(crate::shown_mark(&self.marks, crate::Mark::ThreadFoot(n)))
        };
        let key = |key: &'static str| crate::ui::dialog::cap(key, false);
        let [least, _] = comment_rows(&self.model);
        let tall = |rows: usize| px(rows as f32 * LINE + 4.);
        let boxed =
            || div().w_full().px(px(BOX_SIDE - 1.)).py(px(1.)).rounded(px(4.)).border_1().bg(rgb(theme::BACKGROUND));
        // Little room: a line for the box and one for the actions, as tall as both beside each other.
        let narrow = room < BESIDE_ROOM;
        let gap = px(if narrow { 8. } else { 14. });
        let Some(typed) = foot.typed else {
            let hint = |word: &'static str, of: &'static str| {
                div()
                    .flex()
                    .flex_none()
                    .gap(px(5.))
                    .text_color(rgb(theme::MUTED))
                    .hover(|d| d.text_color(rgb(theme::TEXT)))
                    .child(word)
                    .when(keys && room >= KEYS_ROOM, |d| d.child(key(of)))
            };
            let on = self.model.focused_thread(id);
            let more = on.and_then(|c| c.github.as_ref()).filter(|on| on.more > 0);
            let more = more.map(|on| format!("{} more on GitHub", on.more));
            // A pull request's with `pr_post` off, or on its way there: nothing to write.
            if on.is_some_and(|c| !self.model.writes(c)) {
                return div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .whitespace_nowrap()
                    .child(button(1, hint("Collapse", "za")).on_click(act(ThreadAct::Fold)))
                    .children(more.map(|more| div().text_color(rgb(theme::MUTED)).child(more)));
            }
            let reply = boxed()
                .flex()
                .flex_1()
                .min_w_0()
                .min_h(if narrow { px(LINE) } else { tall(REPLY_ROWS) })
                .justify_between()
                .border_color(rgb(theme::BORDER))
                .text_color(rgb(theme::MUTED))
                .child(if on.is_some_and(|c| c.for_pr() || c.answered()) { "Edit" } else { "Reply" })
                .when(keys, |d| d.child(key("r")));
            // A thread on GitHub is not the user's to close: `x` takes their answer back.
            let close = match on {
                Some(c) if c.answered() => Some("Discard"),
                Some(c) if c.github.is_some() => None,
                _ => Some("Close"),
            };
            let resolve = on.filter(|c| self.model.resolves(c)).and_then(|c| c.github.as_ref());
            let resolve = resolve.map(|on| if on.resolved { "Reopen" } else { "Resolve" });
            let write = on.is_some_and(|c| self.model.written_up(id, c).is_some());
            // Who it is for, until it is sent: a click on it, as ⇥, is the next.
            let to = on.filter(|c| !c.shared() && self.model.seen_by(id, c.id).len() > 1).map(|c| {
                let pr = c.spot.as_ref().map(|spot| spot.of.number);
                let next = self.model.seen_next(id, c.id, c.to, pr);
                let word = div().flex().flex_none().gap(px(5.)).text_color(rgb(colour(c.to)));
                let word = word.child(format!("→ {}", named(c.to, pr)));
                button(TO, word.when(keys && room >= KEYS_ROOM, |d| d.child(key("⇥")))).on_click(act(next))
            });
            let row = || div().flex().items_center().gap(gap).whitespace_nowrap();
            let reply = button(0, reply).on_click(act(ThreadAct::Reply));
            // Little room: beside the box, or the last action is cut off.
            let (beside, first) = if narrow { (to, None) } else { (None, to) };
            let actions = row()
                .children(first)
                .child(button(1, hint("Collapse", "za")).on_click(act(ThreadAct::Fold)))
                .children(close.map(|word| button(2, hint(word, "x")).on_click(act(ThreadAct::Close))))
                .children(write.then(|| button(7, hint("Write up", "gp")).on_click(act(ThreadAct::WriteUp))))
                .children(resolve.map(|word| button(6, hint(word, "R")).on_click(act(ThreadAct::Resolve))))
                .children(more.map(|more| div().text_color(rgb(theme::MUTED)).child(more)));
            return match narrow {
                true => div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(row().flex_none().child(reply).children(beside))
                    .child(actions.overflow_hidden()),
                false => row().child(reply).child(actions.flex_none()),
            };
        };
        let words = if typed.adds && self.model.viewer_comments(id).iter().any(|c| c.id == thread) {
            "Reply"
        } else {
            "Comment"
        };
        let now = ThreadAct::shows(typed.to, typed.pr);
        let all = if typed.shared { vec![now] } else { self.model.seen_by(id, thread) };
        let each = all.into_iter().enumerate().map(|(at, on)| {
            let (to, pr) = on.shown().unwrap_or_default();
            let lit = on == now;
            let word = div().text_color(rgb(if lit { colour(to) } else { theme::MUTED })).child(named(to, pr));
            let word = word.when(lit, |d| d.font_weight(gpui::FontWeight::SEMIBOLD));
            // The first pull request is the third: 5; the others after every other button.
            button(if at < 3 { 3 + at as u8 } else { 7 + at as u8 }, word).on_click(act(on))
        });
        let editor = self.model.edits_comment();
        let seen = match typed.to {
            Audience::Agent if editor => "⌘↵ then sends it",
            Audience::Agent if self.model.typed_reaches_agent(id) => "⌘↵ sends it now",
            Audience::Agent => "⌘↵ starts a task with it",
            Audience::Me => "only you see it",
            Audience::Pr => "Submit review posts it",
        };
        let says = match (editor, typed.tall) {
            (true, _) => "⌃G back, then ↵ keeps",
            (false, true) => "↵ keeps · ⌃G smaller",
            (false, false) => "↵ keeps · ⌃G bigger",
        };
        let field = match editor {
            true => div()
                .relative()
                .flex_1()
                .min_w_0()
                .h(px(editor_rows(&self.model) as f32 * LINE))
                .occlude()
                .child(self.viewer_body(DRAFT, "", cx))
                .into_any_element(),
            false => self.render_field(words, cx).into_any_element(),
        };
        let switch = if typed.shared || editor { "" } else { "⇥ switches · " };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                boxed()
                    .flex()
                    .min_h(tall(least))
                    .border_color(rgb(colour(typed.to)))
                    .text_color(rgb(theme::TEXT))
                    .child(field),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .children(each)
                    .child(div().text_color(rgb(theme::MUTED)).child(format!("{switch}{says} · {seen}"))),
            )
            .child(crate::shown_mark(&self.marks, crate::Mark::ThreadTyped))
    }

    /// Viewer `id`'s rows as a comment quotes them: a file's lines, a diff's rows with their sign
    /// (`+`, `-`, ` `) or its hunk's header.
    fn row_texts(&self, id: PaneId, rows: Option<[u32; 2]>) -> Option<Vec<String>> {
        let range = |n: usize| match rows {
            Some([a, b]) => a as usize..b as usize + 1,
            None => 0..n,
        };
        match &self.viewers.get(&id)?.body {
            // Edited: its text's lines as they are now.
            Body::Lines(..) if let Some(buffer) = self.model.viewer_buffer(id) => {
                let range = range(buffer.lines());
                (range.end <= buffer.lines()).then(|| range.map(|n| buffer.line(n).to_string()).collect())
            }
            Body::Lines(lines, ..) => lines.get(range(lines.len())).map(<[String]>::to_vec),
            Body::Diff(patch, _) => Some(diff_texts(patch.rows.get(range(patch.rows.len()))?)),
            _ => None,
        }
    }

    /// What viewer `id`'s file was when it was last read.
    pub(crate) fn viewer_stamp(&self, id: PaneId) -> Stamp {
        self.viewers.get(&id).and_then(|view| view.stamp)
    }

    /// Viewer `id`'s scrolled list and the rows or markdown blocks on show in it, in window points,
    /// each with its text: what comment mode picks over ottospace's own window.
    pub(crate) fn viewer_parts(&self, id: PaneId) -> Vec<(&'static str, Bounds<Pixels>, String)> {
        let Some(view) = self.viewers.get(&id) else { return Vec::new() };
        if let Some(factory) = self.model.factory_shown(id) {
            let lines: &[String] = if let Body::Lines(lines, ..) = &view.body { lines } else { &[] };
            return self.floor_parts(id, factory, lines);
        }
        let handle = view.handle();
        let (shown, offset) = (handle.bounds(), handle.offset());
        let on_show = |b: Bounds<Pixels>| Some(b.intersect(&shown)).filter(|b| b.size.height > px(1.));
        let mut parts = vec![("AXList", shown, String::new())];
        match &view.body {
            // A block's bounds are laid out unscrolled.
            Body::Markdown(blocks) => parts.extend(blocks.iter().enumerate().filter_map(|(n, block)| {
                let b = handle.bounds_for_item(n)?;
                let at = on_show(Bounds::new(b.origin + point(px(0.), offset.y), b.size))?;
                Some(("AXGroup", at, markdown::plain(std::slice::from_ref(block))))
            })),
            Body::Lines(..) | Body::Diff(..) => {
                let count = match &view.body {
                    Body::Lines(lines, ..) => self.model.viewer_buffer(id).map_or(lines.len(), |b| b.lines()),
                    Body::Diff(patch, _) => patch.rows.len(),
                    _ => 0,
                };
                let insets = self.model.viewer(id).map(|view| view.insets.clone()).unwrap_or_default();
                let top = (-f32::from(offset.y) / LINE).floor().max(0.) as u32;
                let end = top + (f32::from(shown.size.height) / LINE).ceil() as u32 + 1;
                let first = (insets.row(top) as usize).min(count);
                let last = (insets.row(end) as usize + 1).min(count);
                // Only the rows on show are read: a long file's others are never copied.
                let texts = (first < last).then(|| self.row_texts(id, Some([first as u32, last as u32 - 1]))).flatten();
                parts.extend(texts.unwrap_or_default().into_iter().zip(first..).filter_map(|(text, row)| {
                    if insets.fold_of(row as u32).is_some() {
                        return None;
                    }
                    let y = shown.origin.y + offset.y + px(insets.shown(row as u32) as f32 * LINE);
                    let tall = (1 + insets.wrapped(row as u32)) as f32 * LINE;
                    let at = on_show(Bounds::new(point(shown.origin.x, y), gpui::size(shown.size.width, px(tall))))?;
                    Some(("AXRow", at, text))
                }));
            }
            _ => return Vec::new(),
        }
        parts
    }

    /// The file's first and last line `rows` are.
    fn rows_lines(&self, id: PaneId, rows: [u32; 2]) -> Option<[u32; 2]> {
        body_lines(&self.viewers.get(&id)?.body, rows, false)
    }

    /// `Effect::CommentQuote`: viewer `pane`'s `rows` as drawn, for the comment written on them.
    pub(crate) fn comment_quote(&mut self, pane: PaneId, rows: [u32; 2]) -> Option<Action> {
        // Begun while the diff is read again: on the one still in the model, before a tick made its view too.
        let held = self.diffs_held.get(&pane);
        let viewed = self.viewers.contains_key(&pane);
        if let Some(path) = held.map(|held| held.path.clone()) {
            self.viewers.entry(pane).or_insert_with(|| FileView::empty(path)).old_diff(held);
        }
        let said = self.rows_quote(pane, rows);
        if !viewed {
            self.viewers.remove(&pane);
        }
        said
    }

    /// Viewer `pane`'s `rows` as drawn.
    fn rows_quote(&self, pane: PaneId, rows: [u32; 2]) -> Option<Action> {
        let mut quote = self.row_texts(pane, Some(rows))?;
        // Not what an edited moved line was: no line of this file.
        if let Some(Body::Diff(patch, _)) = self.viewers.get(&pane).map(|view| &view.body) {
            let own: Vec<bool> = (rows[0]..=rows[1]).map(|at| !moves::stood(&patch.rows[at as usize])).collect();
            if own.contains(&true) {
                let mut own = own.into_iter();
                quote.retain(|_| own.next().unwrap_or(true));
            }
        }
        let (lines, on) = (self.rows_lines(pane, rows), self.rows_on(pane, rows));
        Some(Action::DiffCommentQuote { pane, rows, quote, lines, on })
    }

    /// `rows` as lines of the pull request viewer `pane`'s diff is, where it ends at its commit; on a whole stack,
    /// of each that has them.
    fn rows_on(&self, pane: PaneId, rows: [u32; 2]) -> Option<On> {
        let Body::Diff(patch, _) = &self.viewers.get(&pane)?.body else { return None };
        if !patch.layers.is_empty() {
            return Some(On::Stack(ottospace_core::layers::places(&patch.rows, rows, &patch.layers)));
        }
        self.model.viewer_pr(pane).filter(|of| patch.head.as_ref() == Some(&of.head))?;
        ottospace_core::pr_threads::spot(&patch.rows, rows).map(On::Pr)
    }

    /// `Effect::CommentsAnchor`: where viewer `pane`'s comments, and its pull request's threads, are
    /// in what it read.
    pub(crate) fn comments_anchor(&mut self, pane: PaneId) -> Vec<Action> {
        let shown = self.space_shown(pane);
        if !shown.is_empty() {
            return shown;
        }
        self.own_anchor(pane).into_iter().chain(self.threads_place(pane)).collect()
    }

    /// A comment or thread come since is on a line viewer `pane` hides as white space: its diff whole,
    /// its top line held. Once no lines are selected: they are other lines then.
    fn space_shown(&mut self, pane: PaneId) -> Vec<Action> {
        let (Some(view), Some(core)) = (self.viewers.get_mut(&pane), self.model.viewer(pane)) else {
            return Vec::new();
        };
        let Some(Space::Hidden(hidden)) = &mut view.space else { return Vec::new() };
        let few = match &view.body {
            Body::Diff(few, _) => Some(&**few),
            _ => None,
        };
        hidden.owed = commented_space(&self.model, pane, few, &hidden.whole);
        if !hidden.owed || core.select.is_some() {
            return Vec::new();
        }
        let (read, body) = (hidden.read.clone(), Body::Diff(hidden.whole.clone(), hidden.marks.clone()));
        self.lines_held.extend(top_line(core, &view.body).map(|line| (pane, line)));
        (view.body, view.space, view.place) = (body, Some(Space::Shown(FOR_A_COMMENT)), true);
        let read = Action::ViewerRead { pane, path: view.path.clone(), read };
        // Its rows are others: their text again, for the caret.
        [read].into_iter().chain(diff_rows_text(pane, &view.path, &view.body)).collect()
    }

    /// Where the threads of viewer `pane`'s pull request, or of each of its stack's, are on its diff.
    fn threads_place(&self, pane: PaneId) -> Option<Action> {
        let threads = Some(self.model.viewer_pr_threads(pane)).filter(|all| !all.is_empty())?;
        let Body::Diff(patch, _) = &self.viewers.get(&pane)?.body else { return None };
        // The diff before, held under a comment: its threads are other ones.
        let whole = self.model.viewer(pane)?.base.as_ref().is_some_and(|base| !base.layers.is_empty());
        if whole == patch.layers.is_empty() {
            return None;
        }
        let placed = threads_at(&threads, patch).map(|(thread, rows, off)| Placed {
            thread: thread.id.clone(),
            rows,
            lines: self.rows_lines(pane, rows),
            off,
        });
        Some(Action::PrThreadsPlaced { pane, placed: placed.collect() })
    }

    /// Where the comments written here are, by what they quote.
    fn own_anchor(&self, pane: PaneId) -> Option<Action> {
        let texts = self.row_texts(pane, None)?;
        let view = self.viewers.get(&pane)?;
        let patch = match &view.body {
            Body::Diff(patch, _) => Some(patch),
            _ => None,
        };
        let whole = match &view.space {
            Some(Space::Hidden(hidden)) => diff_texts(&hidden.whole.rows),
            _ => Vec::new(),
        };
        let moved: Vec<_> = (self.model.viewer_comments(pane).iter())
            .filter(|c| c.github.is_none())
            .map(|c| {
                // White space hidden: where the whole diff has it, as `commented_space` looks.
                let rows = match (&view.space, patch) {
                    (Some(Space::Hidden(hidden)), Some(few)) => comment_at(c, &whole, Some(&hidden.whole)).map_or_else(
                        || comment_at(c, &texts, Some(few)),
                        |rows| comment_within(c, &hidden.whole, rows, few),
                    ),
                    _ => comment_at(c, &texts, patch.map(|patch| &**patch)),
                };
                let lines = rows.and_then(|rows| self.rows_lines(pane, rows));
                let on = rows.and_then(|rows| self.rows_on(pane, rows));
                let quote = rows.filter(|_| c.quote.is_empty()).and_then(|rows| self.row_texts(pane, Some(rows)));
                let quote = quote.unwrap_or_default();
                ottospace_core::model::diff_comments::Anchored { id: c.id, rows, lines, on, quote }
            })
            .filter(|to| {
                let was = self.model.diff_comments.iter().find(|c| c.id == to.id);
                was.is_some_and(|c| {
                    let spots = self.model.comment_spots(pane, to.on.as_ref());
                    let moved = to.rows != Some(c.rows) || c.outdated || to.lines != c.lines;
                    moved || c.found_at(spots) != (c.spot.clone(), c.spots.clone())
                })
            })
            .collect();
        (!moved.is_empty()).then_some(Action::DiffCommentsAnchored { pane, moved })
    }

    /// Over the viewer's foot: the selection's keys, else the tray. Over its last rows, never moving them.
    fn comment_foot(&self, id: PaneId, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if !self.model.comment_foot_shows(id) {
            return None;
        }
        // A thread in focus says its own keys, in its inset.
        let picked =
            self.model.viewer(id).filter(|_| self.model.focused_thread(id).is_none()).and_then(|view| view.selected());
        let on = picked.is_some() && self.model.selected_comment(id).is_some_and(|c| c.github.is_none());
        let said: gpui::AnyElement = if on {
            let keys = "c writes it again · dc deletes it · esc ends the selection";
            div().text_color(rgb(theme::MUTED)).child(keys).into_any_element()
        } else if picked.is_some() {
            div().text_color(rgb(theme::MUTED)).child("c comments on the selection · esc ends it").into_any_element()
        } else if let Some(review) = self.review_tray(id, cx) {
            let agents = (!self.model.space_comments().is_empty()).then(|| self.comment_tray(id, cx));
            let gap = agents.is_none().then(|| div().flex_1());
            let row = div().flex().flex_1().min_w_0().gap_2().children(agents).child(review);
            row.children(self.comments_back(cx)).children(gap).into_any_element()
        } else if !self.model.space_comments().is_empty() {
            self.comment_tray(id, cx).children(self.comments_back(cx)).into_any_element()
        } else if let Some(gone) = self.model.space_discarded() {
            let said = format!("{} closed", counted(gone.count));
            div()
                .flex()
                .flex_1()
                .items_center()
                .gap_2()
                .text_color(rgb(theme::MUTED))
                .child(said)
                .children(self.comments_back(cx))
                .into_any_element()
        } else {
            return None;
        };
        // Numbered as the page numbers them.
        let (view, core) = (self.viewers.get(&id)?, self.model.viewer(id)?);
        let rows = picked.and_then(|rows| body_lines(&view.body, rows, core.before)).map(lines_label);
        Some(
            div()
                .absolute()
                .left_2()
                .right_2()
                .bottom_2()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(rgb(theme::RAISED))
                .border_1()
                .border_color(rgb(theme::BORDER))
                .text_xs()
                .child(div().flex_none().text_color(rgb(theme::PRIMARY)).child("✎"))
                .child(said)
                .children(rows.map(|rows| div().flex_none().text_color(rgb(theme::MUTED)).child(rows))),
        )
    }

    /// The viewers for the state: what is drawn of each, never its text. A picture's size, a
    /// markdown file's blocks by kind.
    pub(crate) fn viewers_snapshot(&self) -> serde_json::Value {
        let mut drawn_panes = self.model.drawn_panes();
        drawn_panes.extend(self.model.editor_drawn().then_some(DRAFT));
        drawn_panes.extend(self.rail_diff_drawn().then_some(RAIL));
        let marked = |id: PaneId| {
            std::env::var_os("OTTOSPACE_E2E")?;
            // A viewer off show draws no row: what it last drew is not where it is.
            drawn_panes.contains(&id).then_some(())?;
            self.marks.borrow().get(&crate::Mark::ViewerMarked(id)).copied().map(crate::rect)
        };
        // `syntax`: the grammar that coloured it, or null (the lexer, or plain). `marked_rect`, a
        // test run's: where the first marked line is drawn, if it shows.
        let lines = |id: PaneId, view: &FileView| match &view.body {
            Body::Lines(lines, _, colours) => serde_json::json!({
                "body": "lines",
                "lines": lines.len(),
                "syntax": colours.as_ref().map(|colours| colours.lang().grammar().name),
                "marked_rect": marked(id),
                "styled": std::env::var_os("OTTOSPACE_E2E").map(|_| view.styled.borrow().clone()),
                "numbers": (std::env::var_os("OTTOSPACE_E2E").is_some() && drawn_panes.contains(&id))
                    .then(|| view.numbers.borrow().clone()),
            }),
            _ => serde_json::Value::Null,
        };
        let drawn = |id: PaneId, view: &FileView| match &view.body {
            Body::None => serde_json::json!({ "body": null }),
            Body::Markdown(blocks) => {
                serde_json::json!({ "body": "markdown", "shape": crate::conversation::shape(blocks) })
            }
            // A test run's, with the editor's caret: where the caret and the lines are drawn.
            Body::Lines(..) => {
                let mut shape = lines(id, view);
                let caret = self.model.viewer(id).is_some_and(|v| v.caret.is_some());
                if caret && std::env::var_os("OTTOSPACE_E2E").is_some() && drawn_panes.contains(&id) {
                    let marks = self.marks.borrow();
                    let at = |mark| marks.get(&mark).copied().map(crate::rect);
                    shape["caret_rect"] = serde_json::json!(at(crate::Mark::ViewerCaret(id)));
                    shape["drawn_caret_rect"] = serde_json::json!(at(crate::Mark::ViewerDrawn(id)));
                    shape["trail_rect"] = serde_json::json!(at(crate::Mark::ViewerTrail(id)));
                    shape["caret_glow_rect"] = serde_json::json!(at(crate::Mark::ViewerGlow(id)));
                    shape["lines_rect"] = serde_json::json!(crate::rect(view.handle().bounds()));
                    // The gutter's +, and the conflict foot's Keep mine, Take theirs, Show diff.
                    shape["plus_rect"] = serde_json::json!(at(crate::Mark::ViewerPlus(id)));
                    shape["program_rects"] = serde_json::json!(
                        self.model
                            .program_edit(id)
                            .map(|_| { [at(crate::Mark::ProgramEdit(id, 0)), at(crate::Mark::ProgramEdit(id, 1))] })
                    );
                    let conflict = self.model.viewer(id).is_some_and(|v| v.conflict.is_some());
                    shape["conflict_rects"] = match conflict {
                        true => serde_json::json!({
                            "mine": at(crate::Mark::Conflict(id, 0)),
                            "theirs": at(crate::Mark::Conflict(id, 1)),
                            "diff": at(crate::Mark::Conflict(id, 2)),
                        }),
                        false => serde_json::Value::Null,
                    };
                }
                shape
            }
            // A diff's rows and hunks, never a line.
            Body::Diff(patch, _) => serde_json::json!({
                "body": "diff",
                "rows": patch.rows.len(),
                "hunks": patch.hunks().len(),
                "review": self.model.review_page(id).map(|(_, page, _)| serde_json::json!({
                    "done": page.done,
                    "seen": page.seen(),
                })),
                "added": patch.added,
                "removed": patch.removed,
                // The whole stack's: each pull request said, by its row and its place from the bottom; never a number.
                "owners": self.viewers.get(&id).and_then(|view| view.base.as_ref()).filter(|b| !b.layers.is_empty()).map(|base| {
                    let place = |number| base.layers.iter().position(|(n, _)| *n == number);
                    (0..patch.rows.len()).filter_map(|at| Some([at, place(owner_said(patch, at)?)?])).collect::<Vec<_>>()
                }),
                // Its moved blocks: rows and counts, never a name or the other file.
                "moved": patch.moved.iter().map(|half| {
                    serde_json::json!({
                        "rows": half.rows, "away": half.away, "lines": half.lines, "edited": half.edited,
                        "line": half.line, "to": half.to, "elsewhere": half.file.is_some(),
                    })
                }).collect::<Vec<_>>(),
                "space_hidden": match self.viewers.get(&id).and_then(|view| view.space.as_ref()) {
                    Some(Space::Hidden(hidden)) => hidden.lines,
                    _ => Some(0),
                },
                // A test run's, as a file's.
                "caret_rect": (std::env::var_os("OTTOSPACE_E2E").is_some() && drawn_panes.contains(&id))
                    .then(|| self.marks.borrow().get(&crate::Mark::ViewerCaret(id)).copied().map(crate::rect)),
            }),
            // `frame`: the frame on show (an animation's), never its pixels.
            Body::Picture(picture) => serde_json::json!({
                "body": "image",
                "frames": picture.count().0,
                "frame": view.frame.get(),
                "streams": picture.stream.is_some(),
            }),
        };
        let focused = if self.model.rail_keys() { Some(RAIL) } else { self.model.focused };
        // A test run's: where the comment tray's Send, × and Undo are drawn, on the focused viewer.
        let tray = |id: PaneId| {
            std::env::var_os("OTTOSPACE_E2E")?;
            (focused == Some(id) && self.model.comment_foot_shows(id)).then_some(())?;
            let marks = self.marks.borrow();
            let at = |n: u8| marks.get(&crate::Mark::CommentTray(n)).copied().map(crate::rect);
            Some(
                serde_json::json!({ "send": at(0), "discard": at(1), "undo": at(2), "submit": at(3), "review_discard": at(4) }),
            )
        };
        // And its thread's in focus: its foot's controls; each folded one's chip, by its id.
        let threads = |id: PaneId| {
            std::env::var_os("OTTOSPACE_E2E")?;
            (focused == Some(id)).then_some(())?;
            let marks = self.marks.borrow();
            let at = |mark: crate::Mark| marks.get(&mark).copied().map(crate::rect);
            let foot = |n: u8| at(crate::Mark::ThreadFoot(n));
            let ids = self.model.viewer_comments(id).into_iter().map(|c| c.id);
            let chips: serde_json::Map<_, _> = ids
                .filter_map(|id| Some((id.to_string(), serde_json::json!(at(crate::Mark::ThreadChip(id))?))))
                .collect();
            Some(serde_json::json!({
                "reply": foot(0), "collapse": foot(1), "close": foot(2), "resolve": foot(6), "write_up": foot(7), "agent": foot(3), "note": foot(4), "pr": foot(5), "pr_next": foot(10), "to": foot(TO), "chips": chips,
            }))
        };
        let all: serde_json::Map<String, serde_json::Value> = self
            .viewers
            .iter()
            // A message's, and the rail's diff's: a test run's alone.
            .filter(|(id, _)| ![DRAFT, RAIL].contains(id) || std::env::var_os("OTTOSPACE_E2E").is_some())
            .map(|(id, view)| {
                let mut shape = drawn(*id, view);
                shape["tray"] = serde_json::json!(tray(*id));
                shape["threads"] = serde_json::json!(threads(*id));
                // A factory's file shown as its city.
                let city = self.model.factory_shown(*id).map(|_| self.floor_state(*id));
                shape["factory"] = serde_json::json!(city);
                (id.to_string(), shape)
            })
            .collect();
        serde_json::Value::Object(all)
    }
}

/// A caret's box with its top-left at `[x, y]`'s bar: as its shape `s` makes it, a bar centred on `x`,
/// a block from it as wide as `block`, or a line under it.
fn caret_box(origin: Point<Pixels>, [x, y]: [f32; 2], s: f32, block: f32) -> Bounds<Pixels> {
    let low = (LINE - UNDER_H) * (s - 1.).clamp(0., 1.);
    let s = s.clamp(0., if low > 0. { 1. } else { 1.2 });
    let width = CARET_W + (block.max(CARET_W) - CARET_W) * s;
    let left = x - CARET_W / 2. * (1. - s.min(1.));
    Bounds::new(origin + point(px(left), px(y + low)), gpui::size(px(width), px(LINE - low)))
}

fn snapped(at: f32) -> Glide {
    let mut glide = Glide::default();
    glide.snap(at);
    glide
}

/// What the editor's caret lights on a row: its selected bytes, its line break
/// selected, the caret's byte. Bytes within the row's line.
#[derive(Clone)]
struct Lit {
    selected: Option<std::ops::Range<usize>>,
    broken: bool,
    caret: Option<usize>,
    /// The caret is the selection's end (selecting down), not its start.
    forward: bool,
    /// The input method's text being composed: underlined.
    marked: Option<std::ops::Range<usize>>,
    /// The end of the character under the caret: a block covers it.
    block_end: Option<usize>,
    /// Vim's Visual selection on the row (`editor.vim`), drawn in place of the caret's.
    visual: Option<Visual>,
    /// The uses on it of the word the caret rests on (`language`).
    uses: Vec<std::ops::Range<usize>>,
    /// The word the caret rests on, if it is defined elsewhere, and in how many places.
    leads: Option<(std::ops::Range<usize>, usize)>,
    /// A snippet's stops on it: one with nothing in it yet is a bar.
    stops: Vec<std::ops::Range<usize>>,
    /// What a server finds wrong on it, the worst last.
    problems: Vec<(std::ops::Range<usize>, Level)>,
}

impl Lit {
    /// Something of it is on its row.
    fn shows(&self) -> bool {
        let visual = self.visual.as_ref().is_some_and(|visual| visual.selected.is_some() || visual.broken);
        self.caret.is_some() || self.selected.is_some() || self.broken || visual
    }
}

/// Visual mode's selection on a row: its bytes, its line break, of whole lines.
#[derive(Clone)]
struct Visual {
    selected: Option<std::ops::Range<usize>>,
    broken: bool,
    lines: bool,
}

/// `visual`: Visual mode's selection (`Model::viewer_selection`), and whether it is of lines.
/// `row`: its bytes; `goes_on`: its line wraps onto the next row, where the caret at its end shows.
fn lit_row(
    buffer: &Buffer,
    caret: &Caret,
    row: std::ops::Range<usize>,
    goes_on: bool,
    visual: Option<&(std::ops::Range<usize>, bool)>,
) -> Lit {
    let std::ops::Range { start, end } = row;
    let on = |sel: &std::ops::Range<usize>| {
        let (from, to) = (sel.start.max(start), sel.end.min(end));
        ((from < to).then(|| from - start..to - start), !goes_on && sel.start <= end && sel.end > end)
    };
    let here = caret.head >= start && (caret.head < end || caret.head == end && !goes_on);
    let sel = if visual.is_some() { caret.head..caret.head } else { caret.selection() };
    let (selected, broken) = on(&sel);
    Lit {
        selected,
        broken,
        caret: here.then(|| caret.head - start),
        forward: caret.head == sel.end,
        marked: caret.marked.as_ref().and_then(|m| {
            let (from, to) = (m.start.max(start), m.end.min(end));
            (from < to).then(|| from - start..to - start)
        }),
        block_end: here.then(|| ottospace_core::vim_edit::next(buffer, caret.head).min(end) - start),
        visual: visual.map(|(sel, lines)| {
            let (selected, broken) = on(sel);
            Visual { selected, broken, lines: *lines }
        }),
        uses: Vec::new(),
        leads: None,
        stops: Vec::new(),
        problems: Vec::new(),
    }
}

/// As `uses_on`, of a line's `problems`; an empty one on the one row it is at: the next, if this `goes_on`.
fn problems_on(
    problems: Vec<(std::ops::Range<usize>, Level)>,
    from: usize,
    len: usize,
    goes_on: bool,
) -> Vec<(std::ops::Range<usize>, Level)> {
    let on = |(at, level): (std::ops::Range<usize>, Level)| {
        let cut = at.start.saturating_sub(from)..at.end.saturating_sub(from).min(len);
        let here = at.is_empty() && (from..from + len + usize::from(!goes_on)).contains(&at.start);
        (cut.start < cut.end || here).then_some((cut, level))
    };
    problems.into_iter().filter_map(on).collect()
}

/// Those of a line's `uses` that reach a row of it, `len` bytes from `from`: in the row's bytes.
fn uses_on(uses: &[std::ops::Range<usize>], from: usize, len: usize) -> Vec<std::ops::Range<usize>> {
    let on = uses.iter().map(|at| at.start.saturating_sub(from)..at.end.saturating_sub(from).min(len));
    on.filter(|at| at.start < at.end).collect()
}

/// As `uses_on`, of a line's word that `leads` elsewhere.
fn leads_on(
    leads: Option<(std::ops::Range<usize>, usize)>,
    from: usize,
    len: usize,
) -> Option<(std::ops::Range<usize>, usize)> {
    leads.and_then(|(at, places)| Some((uses_on(&[at], from, len).pop()?, places)))
}

impl FileView {
    /// How wide `text` is drawn here.
    pub(crate) fn width_of(&self, text: &str, cx: &gpui::App) -> f32 {
        caret_x(text, text.len(), self.motion.shaper.borrow().as_ref(), cx)
    }
}

/// Where byte `head` of the text on a `row` is drawn from its start, as far as a row draws
/// (`MAX_DRAWN`): shaped as its rows last were (`shaper`), else by its characters' advances in the
/// code font. Before layout, so a snap shows at once; the row as painted corrects it (`remeasure`).
fn caret_x(row: &str, head: usize, shaper: Option<&Shaper>, cx: &gpui::App) -> f32 {
    let text: String = row.chars().take(MAX_DRAWN).collect();
    let at = head.min(text.len());
    if let Some((system, font, size)) = shaper {
        let run = gpui::TextRun {
            len: text.len(),
            font: font.clone(),
            color: gpui::Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        return f32::from(system.layout_line(&text, *size, &[run], None).x_for_index(at));
    }
    let system = cx.text_system();
    let font = system.resolve_font(&gpui::font(crate::terminal::font_family()));
    let advance = |c: char| system.advance(font, px(12.), c).map_or(0., |a| f32::from(a.width));
    text[..at].chars().map(advance).sum()
}

/// The selection under row `at`'s text and its break as a nub past the line's end, where the text
/// was shaped (tabs, wide glyphs); dimmer without the keyboard. Notes where the text area is for
/// the caret drawn over the rows (`motion_canvas`), and on the caret's row whether `caret_x` put
/// it where the row has it. The selection reaches the caret as drawn, never ahead of it. `rides`:
/// how far insets on their way move the caret's line, as `y` has it for this row.
fn lit_canvas(
    lit: Lit,
    layout: gpui::TextLayout,
    focused: bool,
    [y, rides]: [f32; 2],
    m: Rc<Motion>,
    list: ScrollHandle,
) -> impl IntoElement {
    let paint = move |row: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut gpui::App| {
        let len = layout.len();
        let x = |at: usize| layout.position_for_index(at.min(len)).map(|p| p.x);
        let Some(start) = x(0) else { return };
        let origin = point(row.left(), row.top() - px(y - m.shown_top.get()));
        m.origin.set(Some(origin));
        m.gutter.set(f32::from(row.left() - list.bounds().left()));
        // Narrowed or widened: one more frame follows the caret in the new width.
        if m.area.get()[0] != f32::from(row.size.width) {
            m.remeasure.set(true);
        }
        m.area.set([f32::from(row.size.width), m.area.get()[1]]);
        if lit.caret.is_some() || m.shaper.borrow().is_none() {
            let style = window.text_style();
            let size = style.font_size.to_pixels(window.rem_size());
            m.shaper.replace(Some((window.text_system().clone(), style.font(), size)));
        }
        let width = x(len).map_or(0., |end| f32::from(end - start));
        m.widest.set(m.widest.get().max(width + f32::from(start - row.left()) + m.shown_left.get()));
        if let Some(head) = lit.caret {
            m.head.set(true);
            // A block as wide as its character; past the line's end, a space's.
            let block = (lit.block_end.filter(|end| *end > head).and_then(x).zip(x(head)))
                .map_or(BLOCK_W, |(to, from)| f32::from(to - from));
            m.block.set(block);
            // From the text area's edge: a wrapped line's next rows are drawn in.
            let laid = x(head).map_or(0., |p| f32::from(p - row.left()) + m.shown_left.get());
            if (laid - m.x.get()).abs() > 0.5 {
                m.x.set(laid);
                m.remeasure.set(true);
            }
        }
        for (from, to) in lit.uses.iter().chain(&lit.stops).filter_map(|at| x(at.start).zip(x(at.end))) {
            // An empty stop is a bar.
            let (to, opacity) = if from == to { (from + px(2.), 0.4) } else { (to, 0.14) };
            let used = Bounds::from_corners(point(from, row.top() + px(1.)), point(to, row.bottom() - px(1.)));
            let colour = gpui::Hsla::from(rgb(theme::TEXT)).opacity(opacity);
            window.paint_quad(gpui::fill(used, colour).corner_radii(px(2.)));
        }
        // Visual mode's selection (`editor.vim`): still while the caret glides.
        if let Some(visual) = &lit.visual {
            paint_visual(visual, row, &layout, focused, window);
        }
        let colour = rgb(if focused { theme::SELECTION } else { theme::SELECTED });
        // Up to the caret as drawn: across on its row, and no row past it.
        let [hx, hy] = m.head();
        let (drawn, top) = (row.left() + px(hx), origin.y + px(hy + rides));
        let (high, low) = match lit.forward {
            true => (row.top(), (top + px(LINE)).min(row.bottom())),
            false => (top.max(row.top()), row.bottom()),
        };
        if let Some(range) = lit.selected.as_ref() {
            let (mut from, mut to) = (x(range.start), x(range.end));
            // On the row the caret is drawn over (or its own): across only as far as it.
            let under = top >= row.top() - px(0.5) && top < row.bottom() - px(0.5);
            match lit.caret {
                Some(head) if head == range.end => to = Some(drawn),
                Some(head) if head == range.start => from = Some(drawn),
                _ if under && lit.forward => to = from.map(|from| drawn.max(from)),
                _ if under => from = to.map(|to| drawn.min(to)),
                _ => {}
            }
            if let (Some(from), Some(to)) = (from, to)
                && high < low
            {
                let lit = Bounds::from_corners(point(from.min(to), high), point(from.max(to), low));
                window.paint_quad(gpui::fill(lit, colour));
            }
        }
        let under = top >= row.top() - px(0.5) && top < row.bottom() - px(0.5);
        if let Some(end) = x(len).filter(|_| lit.broken && high < low && !(under && lit.forward)) {
            let nub = Bounds::from_corners(point(end, high), point(end + px(6.), low));
            window.paint_quad(gpui::fill(nub, colour));
        }
        // As a link: F12 leads from it. What is wrong there is said first.
        if let Some((at, places)) = &lit.leads
            && let Some((from, to)) = x(at.start).zip(x(at.end))
        {
            let wrong = lit.problems.iter().any(|(wrong, _)| wrong.start < at.end && at.start < wrong.end);
            let colour = gpui::Hsla::from(rgb(theme::PRIMARY));
            if !wrong {
                let style = gpui::UnderlineStyle { color: Some(colour), thickness: px(1.), wavy: false };
                window.paint_underline(point(from, row.bottom() - px(3.)), to - from, &style);
            }
            if *places > 1 {
                // Within the row, which cuts what is over it, and above the next letter.
                let text: SharedString = if *places > 9 { "9+".into() } else { places.to_string().into() };
                let run = gpui::TextRun {
                    len: text.len(),
                    font: window.text_style().font(),
                    color: colour,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let number = window.text_system().shape_line(text, px(7.), &[run], None);
                let _ = number.paint(point(to + px(0.5), row.top() - px(1.)), px(7.), window, cx);
            }
        }
        for (at, level) in &lit.problems {
            let Some((from, to)) = x(at.start).zip(x(at.end)) else { continue };
            let color = Some(rgb(crate::language::level_colour(*level)).into());
            let style = gpui::UnderlineStyle { color, thickness: px(1.), wavy: *level != Level::Hint };
            window.paint_underline(point(from, row.bottom() - px(3.)), (to - from).max(px(6.)), &style);
        }
        if let Some((from, to)) = lit.marked.as_ref().and_then(|r| Some((x(r.start)?, x(r.end)?))) {
            let under = Bounds::from_corners(point(from, row.bottom() - px(2.)), point(to, row.bottom() - px(1.)));
            window.paint_quad(gpui::fill(under, rgb(theme::TEXT)));
        }
    };
    canvas(|_, _, _| {}, paint).absolute().top_0().left_0().size_full()
}

/// Visual mode's selection on `row`, strong; of lines, the row across.
fn paint_visual(visual: &Visual, row: Bounds<Pixels>, layout: &gpui::TextLayout, focused: bool, window: &mut Window) {
    let len = layout.len();
    let x = |at: usize| layout.position_for_index(at.min(len)).map(|p| p.x);
    let colour = gpui::Hsla::from(rgb(theme::VISUAL)).opacity(if focused { 0.34 } else { 0.18 });
    let span = match (visual.lines, &visual.selected) {
        (true, _) if visual.selected.is_some() || visual.broken => Some((row.left(), row.right())),
        (false, Some(range)) => x(range.start).zip(x(range.end)),
        _ => None,
    };
    let nub = x(len).filter(|_| visual.broken && !visual.lines).map(|end| (end, end + px(6.)));
    for (from, to) in span.into_iter().chain(nub) {
        let lit = Bounds::from_corners(point(from, row.top()), point(to, row.bottom()));
        window.paint_quad(gpui::fill(lit, colour));
    }
}

/// The cursors beside the main one on a row, with what they select: in the main one's shape, still.
/// Without the keyboard, `vim`'s are outlined blocks and others are not drawn.
fn others_canvas(
    others: Vec<Lit>,
    layout: gpui::TextLayout,
    focused: bool,
    vim: bool,
    m: Rc<Motion>,
) -> impl IntoElement {
    let paint = move |row: Bounds<Pixels>, _: (), window: &mut Window, _: &mut gpui::App| {
        let len = layout.len();
        let x = |at: usize| layout.position_for_index(at.min(len)).map(|p| p.x);
        for lit in &others {
            if let Some(visual) = &lit.visual {
                paint_visual(visual, row, &layout, focused, window);
            }
            let nub = x(len).filter(|_| lit.broken).map(|end| (end, end + px(6.)));
            let selected = lit.selected.as_ref().and_then(|range| x(range.start).zip(x(range.end)));
            for (from, to) in selected.into_iter().chain(nub) {
                let lit = Bounds::from_corners(point(from, row.top()), point(to, row.bottom()));
                window.paint_quad(gpui::fill(lit, rgb(if focused { theme::SELECTION } else { theme::SELECTED })));
            }
            let Some((head, left)) = lit.caret.and_then(|head| Some((head, x(head)?))).filter(|_| focused || vim)
            else {
                continue;
            };
            let block = lit.block_end.filter(|end| *end > head).and_then(x);
            let shape = if focused { m.shape.get().to() } else { 1. };
            let at = [f32::from(left - row.left()), 0.];
            let drawn = caret_box(row.origin, at, shape, block.map_or(BLOCK_W, |to| f32::from(to - left)));
            if !focused {
                window.paint_quad(gpui::outline(drawn, rgb(theme::PRIMARY), gpui::BorderStyle::Solid));
                continue;
            }
            let ink = gpui::Hsla::from(rgb(theme::PRIMARY)).opacity(if shape == 1. { 0.55 } else { 1. });
            window.paint_quad(gpui::fill(drawn, ink));
        }
    };
    canvas(|_, _, _| {}, paint).absolute().top_0().left_0().size_full()
}

/// Over a row's text, from byte `start`: a line under each of `nexts`, where ⌃N can put a cursor.
fn under_canvas(nexts: Vec<std::ops::Range<usize>>, start: usize, layout: gpui::TextLayout) -> impl IntoElement {
    let paint = move |row: Bounds<Pixels>, _: (), window: &mut Window, _: &mut gpui::App| {
        let x = |at: usize| layout.position_for_index(at - start).map(|p| p.x);
        for (from, to) in nexts.iter().filter_map(|at| x(at.start).zip(x(at.end))) {
            let line = Bounds::from_corners(point(from, row.bottom() - px(3.)), point(to, row.bottom() - px(1.5)));
            window.paint_quad(gpui::fill(line, gpui::Hsla::from(rgb(theme::PRIMARY)).opacity(0.7)));
        }
    };
    canvas(|_, _, _| {}, paint).absolute().top_0().left_0().size_full()
}

/// The byte of `line` nearest `at` as its row's text was laid out: past a glyph's middle, the
/// boundary after it; not `nearest` (a word's click), the glyph under it. Left of the text, 0;
/// right of it, its end.
fn column_at(layout: &gpui::TextLayout, line: &str, at: Point<Pixels>, nearest: bool) -> u32 {
    let text = layout.bounds();
    let at = point(at.x, text.top() + text.size.height / 2.);
    let found = match layout.index_for_position(at) {
        Ok(found) | Err(found) => found.min(line.len()),
    };
    let next = line.get(found..).and_then(|rest| rest.chars().next()).map(|c| found + c.len_utf8());
    let edges = next.and_then(|next| Some((layout.position_for_index(found)?.x, layout.position_for_index(next)?.x)));
    let column = match (next, edges) {
        (Some(next), Some((from, to))) if nearest && at.x > from + (to - from) / 2. => next,
        _ => found,
    };
    column as u32
}

/// How many columns, each `cell` wide, `at` is past the end of a row's text.
fn columns_past(layout: &gpui::TextLayout, at: Point<Pixels>, cell: f32) -> u32 {
    let end = layout.position_for_index(layout.len()).map_or(at.x, |end| end.x);
    (f32::from(at.x - end) / cell).round().max(0.) as u32
}

/// An arrow with its ⌘, ⌥ and ⇧, as the editor's caret takes it (`cmd-shift-left`). `None`: not
/// an arrow, or with ⌃.
fn arrow_name(event: &KeyDownEvent) -> Option<String> {
    let (key, m) = (&event.keystroke.key, event.keystroke.modifiers);
    if m.control || !matches!(key.as_str(), "left" | "right" | "up" | "down") {
        return None;
    }
    Some(with_mods(&event.keystroke))
}

/// A key with its ⌃, ⌘, ⌥ and ⇧, in the order the core names them (`cmd-alt-shift-left`, `ctrl-w`).
pub(crate) fn with_mods(keystroke: &gpui::Keystroke) -> String {
    let (key, m) = (&keystroke.key, keystroke.modifiers);
    let on = |on: bool, name: &'static str| if on { name } else { "" };
    format!("{}{}{}{}{key}", on(m.control, "ctrl-"), on(m.platform, "cmd-"), on(m.alt, "alt-"), on(m.shift, "shift-"))
}

/// A button of the comment tray: Send (`primary`), × or Undo; a test run notes where (`tray`).
pub(crate) fn tray_button(
    label: &'static str,
    primary: bool,
    marks: &crate::Marks,
    mark: crate::Mark,
) -> gpui::Stateful<gpui::Div> {
    let kind = match primary {
        true => crate::ui::Button::Primary(label.into()),
        false => crate::ui::Button::Ghost(crate::ui::Face::Label(label.into())),
    };
    crate::ui::button((label, 0usize), kind, crate::ui::State::Rest)
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(crate::shown_mark(marks, mark))
}

/// Blank rows after a viewer's last, while the comment foot is over them: it covers no line.
const FOOT_ROWS: usize = ottospace_core::viewer::FOOT_ROWS as usize;
const END_ROWS: usize = 2;

/// A viewer's rows' comment marks: the selection, tinted; beside a comment's lines, a bracket down
/// the gutter's edge (`edge`) into its inset.
#[derive(Clone)]
struct RowNotes {
    picked: Option<[u32; 2]>,
    /// Each thread's lines, in its colour.
    noted: Rc<Vec<([u32; 2], theme::Token)>>,
    edge: f32,
}

impl RowNotes {
    /// `top`: the first of its line's rows.
    fn on(&self, row: gpui::Div, at: usize, top: bool) -> gpui::Div {
        let at = at as u32;
        let within = |[first, last]: [u32; 2]| first <= at && at <= last;
        let picked = self.picked.is_some_and(within);
        // The one typed is last: over the thread it is of.
        let noted = self.noted.iter().rev().find(|(rows, _)| within(*rows)).map(|(_, colour)| *colour);
        // Its top, unless another comment's lines go on above.
        let first = top && !self.noted.iter().any(|([first, last], _)| *first < at && at <= *last);
        row.relative().when(picked, |row| row.bg(gpui::Hsla::from(rgb(theme::SELECTION)).opacity(0.6))).when_some(
            noted,
            |row, colour| {
                let bar = div().absolute().left(px(self.edge)).bottom_0().w(px(BRACKET)).border_l_2();
                let bar = bar.border_color(rgb(colour));
                row.child(match first {
                    true => bar.top(px(4.)).border_t_2().rounded_tl(px(3.)),
                    false => bar.top_0(),
                })
            },
        )
    }
}

/// How far a comment's bracket reaches from the gutter's edge, in points.
const BRACKET: f32 = 6.;
/// The room for who wrote an inset's words, before them.
const WHO: f32 = 34.;
/// The most room others' names take.
const NAMES: f32 = 130.;
/// The comment button's slot before a file's numbers, and the room after them (the bracket's).
const SLOT: f32 = 14.;
const NUMBERS_GAP: f32 = 12.;
/// An inset's floor: a step over the page, less than `RAISED`, so its shadows stay soft.
fn inset_floor() -> gpui::Rgba {
    if crate::look::theme().is_light() { rgb(theme::WELL) } else { rgb(0x131316) }
}
/// The colour of a thread the user alone sees.
const ONLY_ME: theme::Token = theme::Token::OnlyMe;
/// Between a thread's words and the next's, or its box; beside a box's words; in a label.
const BETWEEN: f32 = 6.;
const BOX_SIDE: f32 = 7.;
const LABEL_GAP: f32 = 8.;
/// Words with less room than this take that of who wrote them.
const NARROW: f32 = 120.;
/// A tour's stop's title.
const TITLE: gpui::FontWeight = gpui::FontWeight::SEMIBOLD;
/// An inset's words, in the interface's font.
const WORDS_FONT: &str = ".SystemUIFont";
/// A row's padding at each side; an inset has none: its floor runs to the pane's edges.
const SIDE: f32 = 8.;

/// Where a view's bracket stands and its text starts, from its row's left.
#[derive(Clone, Copy, Default)]
struct Gutter {
    edge: f32,
    text: f32,
}

/// Viewer `id`'s gutter as its rows draw it: a file's numbers (after the +'s slot, with a caret), or
/// a diff's column and its sign.
fn gutter(model: &ottospace_core::Model, id: PaneId, body: &Body) -> Option<Gutter> {
    match body {
        Body::Lines(lines, ..) => {
            let rows = model.viewer_buffer(id).map_or(lines.len(), |b| b.lines());
            let plus = if model.viewer(id)?.caret.is_some() { SLOT } else { 0. };
            let end = plus + file_numbers(rows);
            Some(Gutter { edge: end + 2., text: end + NUMBERS_GAP })
        }
        Body::Diff(patch, _) => {
            let end = diff_owners(patch) + diff_numbers(patch);
            Some(Gutter { edge: end + 1., text: end + 24. })
        }
        _ => None,
    }
}

/// Viewer `id`'s threads as insets in a view `width` wide: each its words wrapped, the box to answer
/// the one in focus, and the comment being typed. One outdated has no lines to open under.
fn measured(model: &ottospace_core::Model, id: PaneId, body: &Body, width: f32, window: &Window) -> Vec<Said> {
    let typed = model.typed_comment(id);
    let threads: Vec<_> = model.drawn_comments(id);
    let new = typed.filter(|typed| threads.iter().all(|c| c.id != typed.id));
    let gutter = if threads.is_empty() && new.is_none() { None } else { gutter(model, id, body) };
    let Some(gutter) = gutter else { return Vec::new() };
    let shaped_as = |text: &str, room: Option<f32>, title: bool| {
        let font = gpui::font(WORDS_FONT);
        let run = gpui::TextRun {
            len: text.len(),
            font: if title { gpui::Font { weight: TITLE, ..font } } else { font },
            color: gpui::Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let (text, size) = (SharedString::from(text.to_string()), window.rem_size() * 0.75);
        window.text_system().shape_text(text, size, &[run], room.map(px), None).unwrap_or_default()
    };
    let shaped = |text: &str, room| shaped_as(text, room, false);
    let rows_as = |text: &str, room: f32, title| -> usize {
        shaped_as(text, Some(room), title).iter().map(|line| line.wrap_boundaries().len() + 1).sum::<usize>().max(1)
    };
    // `120–134`, or `120` where the gutter has no room for both.
    let before = model.viewer(id).is_some_and(|view| view.before);
    let numbers = |rows: [u32; 2]| {
        let fits = |label: &String| label.chars().count() as f32 * 7. <= SIDE + gutter.edge - 2.;
        let lines = body_lines(body, rows, before);
        let label = lines.map(|at| Some(lines_label(at)).filter(fits).unwrap_or(at[0].to_string()));
        SharedString::from(label.unwrap_or_default())
    };
    let focus = model.focused_thread(id).map(|c| c.id);
    let writes = |id: u32| model.diff_comments.iter().find(|c| c.id == id).is_none_or(|c| model.writes(c));
    let open = |id: u32, rows_on: [u32; 2], said: &[String], label: Label, colour: _, on: Option<&DiffComment>| {
        let by = on.and_then(|c| c.github.as_ref());
        let agents = on.map_or(&[][..], |c| &c.agents);
        // Who wrote each: the user, their agent, or a pull request's by their logins.
        let who = |n: usize| -> SharedString {
            if agents.contains(&n) {
                return AGENT.into();
            }
            let Some(by) = by else { return "You".into() };
            match by.by.get(n) {
                Some(by) => by.clone().unwrap_or("ghost".into()).into(),
                // The user's answer, not posted.
                None => "You".into(),
            }
        };
        let widest = (0..said.len())
            .filter(|n| by.is_some() || agents.contains(n))
            .map(|n| shaped(&who(n), None).iter().map(|line| f32::from(line.width())).sum::<f32>() * 1.1 + 10.);
        let names = widest.fold(WHO, f32::max).min(NAMES);
        // After who wrote them; in a narrow pane, from the bracket on.
        let wide = SIDE + gutter.text + names;
        let named = width - SIDE - wide >= NARROW;
        let left = if named { wide } else { SIDE + gutter.edge + BRACKET + 4. };
        let room = (width - SIDE - left).max(LINE);
        let typed = typed.filter(|typed| typed.id == id);
        // The last words written again are in the field.
        let said = &said[..said.len() - usize::from(typed.is_some_and(|typed| !typed.adds)).min(said.len())];
        let (mut y, mut parts): (f32, Vec<Part>) = (0., Vec::new());
        let part = |y: &mut f32, who: Option<SharedString>, words: &str, room: f32, title: bool| {
            let tall = rows_as(words, room, title) as f32 * LINE;
            *y += tall;
            Part { y: *y - tall, who, words: words.to_string().into(), title }
        };
        for (n, words) in said.iter().enumerate() {
            // With no room for names, another's are before their words.
            let words = &if (by.is_some() || !agents.is_empty()) && !named {
                format!("{}: {words}", who(n))
            } else {
                words.clone()
            };
            let said_by = named.then(|| who(n));
            // A tour's stop: its title, then its text.
            let stop = on.filter(|c| c.tour && n == 0).and_then(|_| words.split_once('\n'));
            let (words, text) = stop.map_or((words.as_str(), None), |(title, text)| (title, Some(text)));
            let title = text.is_some();
            // The first words' first line leaves who sees it its room; the lines under it are whole.
            let beside = label.width(|text| shaped(text, None).iter().map(|line| f32::from(line.width())).sum());
            let short = room - if n == 0 && beside > 0. { beside + 12. } else { 0. };
            let first = shaped_as(words, Some(short.max(LINE)), title);
            let at = first.first().map_or(words.len(), |line| match line.wrap_boundaries().first() {
                Some(b) => line.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix].index,
                None => line.len(),
            });
            let (head, rest) = words.split_at(at);
            if n > 0 || rest.trim().is_empty() {
                parts.push(part(&mut y, said_by, words, if n == 0 { short } else { room }, title));
            } else {
                parts.push(part(&mut y, said_by, head.trim_end(), short, title));
                parts.push(part(&mut y, None, rest.trim_start(), room, title));
            }
            parts.extend(text.map(|text| part(&mut y, None, text, room, false)));
            y += if n + 1 < said.len() { BETWEEN } else { 0. };
        }
        let foot = (typed.is_some() || focus == Some(id)).then(|| {
            let at = y + if parts.is_empty() { 0. } else { BETWEEN };
            let field = typed.and_then(|_| model.field_of("comment")).map(|field| {
                if model.edits_comment() {
                    return editor_rows(model);
                }
                let [least, most] = comment_rows(model);
                rows_as(field.text(), room - BOX_SIDE * 2., false).clamp(least, most)
            });
            // The box, and under a field who sees it.
            // Not the user's to write in: no box.
            let least = if writes(id) { REPLY_ROWS } else { 1 };
            y = at + field.unwrap_or(least) as f32 * LINE + 4. + if typed.is_some() { LINE + 4. } else { 0. };
            Foot { y: at, typed }
        });
        // Whole rows, what is left over half above and half below.
        let tall = ((y + LINE * 0.9) / LINE).ceil().max(2.);
        let pad = (tall * LINE - y) / 2.;
        for part in &mut parts {
            part.y += pad;
        }
        let foot = foot.map(|foot| Foot { y: foot.y + pad, ..foot });
        let inset = Inset { id, after: rows_on[1], rows: tall as u32 };
        Said { inset, at: [left, room], lines: numbers(rows_on), colour, label, parts, foot, pad }
    };
    let new = new.map(|t| open(t.id, t.rows, &[], Label::default(), colour(t.to), None));
    let threads = threads.into_iter().filter(|c| !c.folded || typed.is_some_and(|typed| typed.id == c.id));
    let threads = threads.map(|c| {
        let to = typed.filter(|typed| typed.id == c.id).map_or(c.to, |typed| typed.to);
        open(c.id, c.rows, &c.said, Label::of(c, model), colour(to), Some(c))
    });
    threads.chain(new).collect()
}

/// With less room, a thread's actions go under its reply box; with less than `KEYS_ROOM`, without their keys.
const BESIDE_ROOM: f32 = 320.;
const KEYS_ROOM: f32 = 240.;

/// The lines a thread's reply box is tall.
const REPLY_ROWS: usize = 2;

/// The rows of the editor on a comment: its text's, within the bigger field's.
fn editor_rows(model: &ottospace_core::model::Model) -> usize {
    let [least, most] = comment_rows(model);
    draft_rows(model, model.viewer(DRAFT).map_or(0, |view| view.insets.rows())).clamp(least, most)
}

/// The empty rows under viewer `id`'s last line: with a caret, at the end it rests clear of the edge.
fn spare_rows(model: &ottospace_core::Model, id: PaneId) -> usize {
    match model.viewer(id).is_some_and(|view| view.caret.is_some()) {
        _ if model.viewer_foot(id) => FOOT_ROWS,
        true => END_ROWS,
        false => 0,
    }
}

/// How wide a column of code is.
fn cell(cx: &gpui::App) -> f32 {
    let system = cx.text_system();
    let font = system.resolve_font(&gpui::font(crate::terminal::font_family()));
    system.advance(font, px(12.), ' ').map_or(7., |advance| f32::from(advance.width))
}

/// The longest line that wraps, in bytes. A longer one (a minified file's) is one row, cut at `MAX_DRAWN`.
const MAX_WRAPPED: usize = 20_000;

/// A diff's lines, each with the room a moved block's label takes beside it.
fn diff_lines(patch: &review::Patch, cell: f32) -> impl Iterator<Item = (u32, &str, f32)> {
    // Its margin, its padding and the row's gap.
    let label = move |half: &moves::Moved| (half.at, moved_label(half).chars().count() as f32 * cell + 32.);
    let labels: HashMap<u32, f32> = patch.moved.iter().map(label).collect();
    (0..).zip(&patch.rows).filter_map(move |(at, row)| match row {
        review::Row::Line { text, .. } => Some((at, text.as_str(), labels.get(&at).copied().unwrap_or(0.))),
        review::Row::Hunk { .. } => None,
    })
}

/// Where `lines` (each its number, its text, and the room something beside its first row takes) too long for `width`,
/// or for `columns`, break: at a word, each next row drawn in by the line's own indent. `known`: those
/// broken before at that width.
fn broken<'a>(
    lines: impl Iterator<Item = (u32, &'a str, f32)>,
    width: f32,
    columns: u32,
    mut known: Breaks,
    window: &Window,
    cx: &gpui::App,
) -> (Vec<Wrap>, Breaks) {
    let cell = cell(cx);
    let least = 4. * cell;
    let most = width.min(columns as f32 * cell).max(least);
    // Its text's size: `text_xs`.
    let mut wrapper = cx.text_system().line_wrapper(gpui::font(crate::terminal::font_family()), px(12.));
    let shaper: Shaper = (window.text_system().clone(), gpui::font(crate::terminal::font_family()), px(12.));
    // At its widest: from one stop to the next.
    let tab = caret_x("\t", 1, Some(&shaper), cx);
    let (mut wraps, mut breaks) = (Vec::new(), Breaks::default());
    for (line, text, beside) in lines {
        // What its first row lacks of the others' room.
        let short = most - (width - beside).max(least).min(most);
        let fits = text.len() as f32 * cell <= most - short && text.is_ascii() && !text.contains('\t');
        if fits || text.len() > MAX_WRAPPED {
            continue;
        }
        let mut measure = |text: &str| {
            let blanks = ottospace_core::vim_edit::blanks(text);
            // As drawn: a tab goes to its stop.
            let drawn = match text[..blanks].contains('\t') {
                true => (caret_x(&text[..blanks], blanks, Some(&shaper), cx) / cell).round(),
                false => blanks as f32,
            };
            // An indent of most of the room: no row is drawn in, and the wrapper sees none.
            let deep = drawn * cell > most * 0.6;
            let (from, indent) = if deep { (0, 0) } else { (blanks, drawn as u32) };
            let filled = deep.then(|| ".".repeat(blanks) + &text[blanks..]);
            let shown = filled.as_deref().unwrap_or(&text[from..]).split_inclusive('\t').flat_map(|part| {
                let words = part.strip_suffix('\t');
                let tab = words.map(|_| gpui::LineFragment::element(px(tab), 1));
                [Some(gpui::LineFragment::text(words.unwrap_or(part))), tab]
            });
            // As a first character that wide.
            let first = (short > 0.).then(|| gpui::LineFragment::element(px(short), 1));
            let ahead = usize::from(first.is_some());
            let shown: Vec<_> = first.into_iter().chain(shown.flatten()).collect();
            let breaks = wrapper.wrap_line(&shown, px(most - indent as f32 * cell));
            (ottospace_core::wraps::whole(text, breaks.map(|at| (from + at.ix).saturating_sub(ahead))), indent)
        };
        // Said twice, it breaks alike, in the same room.
        let (starts, indent) = match short > 0. {
            true => measure(text),
            false => (breaks.entry(text.to_string()))
                .or_insert_with_key(|text| known.remove(text).unwrap_or_else(|| measure(text)))
                .clone(),
        };
        if !starts.is_empty() {
            wraps.push(Wrap { line, starts, indent });
        }
    }
    (wraps, breaks)
}

/// The rows of the editor's text with `next` past its lines' first, and the room under them.
fn draft_rows(model: &ottospace_core::model::Model, next: u32) -> usize {
    model.viewer_buffer(DRAFT).map_or(0, |buffer| buffer.lines()) + END_ROWS + next as usize
}

/// The least and most rows of the comment's field being typed in: ⌃G's is the bigger.
pub(crate) fn comment_rows(model: &ottospace_core::model::Model) -> [usize; 2] {
    let mut panes = model.panes.iter().map(|pane| pane.id).chain([RAIL]);
    let tall = panes.any(|pane| model.typed_comment(pane).is_some_and(|typed| typed.tall));
    if tall { [10, 16] } else { [REPLY_ROWS, crate::field::ROWS] }
}

/// A thread's colour: who sees it.
fn colour(to: Audience) -> theme::Token {
    match to {
        Audience::Agent => theme::PRIMARY,
        Audience::Me => ONLY_ME,
        Audience::Pr => theme::MERGED,
    }
}

/// Who sees a thread and whether they have: at the right of its first line, or on its chip.
#[derive(Clone, Debug, Default)]
struct Label {
    to: SharedString,
    state: SharedString,
}

/// Why a thread is beside its line.
fn beside(off: Off) -> String {
    match off {
        Off::Changed(Some(by)) => format!("changed since in #{by}"),
        Off::Changed(None) => "changed since".into(),
        Off::Hidden => "line not shown".into(),
    }
}

impl Label {
    fn of(c: &DiffComment, model: &ottospace_core::model::Model) -> Self {
        if let Some((at, of)) = model.tour_stop(c.id) {
            let state = if c.outdated { "outdated" } else { "" };
            return Label { to: format!("Tour {at} of {of}").into(), state: state.into() };
        }
        let state = match c.to {
            _ if model.resolving(c) => {
                if c.github.as_ref().is_some_and(|on| on.resolved) {
                    "reopening…"
                } else {
                    "resolving…"
                }
            }
            _ if c.outdated => "outdated",
            Audience::Me => "",
            Audience::Pr if c.for_pr() || c.answered() => "draft",
            Audience::Pr => match &c.github {
                Some(on) if on.pending => "not submitted",
                Some(on) if on.resolved => "resolved",
                _ => "",
            },
            Audience::Agent if c.waits() => "draft",
            Audience::Agent if c.answered_by_agent() => "answered",
            Audience::Agent => "sent",
        };
        let pr = c.github.as_ref().map(|on| on.of.number).or(c.spot.as_ref().map(|spot| spot.of.number));
        let to = named(c.to, pr);
        // Which of the user's it is, over every file: `]n` goes through them.
        let state: SharedString = match model.comment_place_of(c) {
            Some((at, of)) => format!("{state} {at}/{of}").trim_start().to_string().into(),
            None => state.into(),
        };
        let off = c.github.as_ref().and_then(|on| on.off).map(beside);
        let state = match off {
            Some(off) if state.is_empty() => off.into(),
            Some(off) => format!("{off} · {state}").into(),
            None => state,
        };
        Label { to, state }
    }

    /// Its width, each word's by `of`.
    fn width(&self, of: impl Fn(&str) -> f32) -> f32 {
        let gap = if self.state.is_empty() { 0. } else { LABEL_GAP };
        if self.to.is_empty() { 0. } else { (of(&self.to) + gap + of(&self.state)).ceil() + 2. }
    }

    fn drawn(&self, colour: theme::Token) -> gpui::Div {
        div()
            .flex()
            .whitespace_nowrap()
            .gap(px(LABEL_GAP))
            .child(div().text_color(rgb(colour)).child(self.to.clone()))
            .when(!self.state.is_empty(), |d| d.child(div().text_color(rgb(theme::MUTED)).child(self.state.clone())))
    }
}

/// The button of who a comment not sent is for.
const TO: u8 = 32;

/// The agent, as a thread names it.
const AGENT: &str = "Agent";

/// Who `to` is, `pr` the pull request it would be.
fn named(to: Audience, pr: Option<u32>) -> SharedString {
    match to {
        Audience::Agent => AGENT.into(),
        Audience::Me => "Note".into(),
        Audience::Pr => pr.map_or("GitHub".into(), |n| format!("PR #{n}").into()),
    }
}

/// `12` or `12–14`.
fn lines_label([first, last]: [u32; 2]) -> String {
    if first == last { first.to_string() } else { format!("{first}–{last}") }
}

/// How wide a file of `rows` lines draws its numbers.
fn file_numbers(rows: usize) -> f32 {
    rows.max(1).to_string().len().max(2) as f32 * 7. + 2.
}

/// The file's first and last line `rows` of a view are, from 1: a diff's by its numbers (the new
/// side's, or `before` the old's, else the other's); none for a hunk's header.
fn body_lines(body: &Body, [first, last]: [u32; 2], before: bool) -> Option<[u32; 2]> {
    let line = |row: u32| match body {
        Body::Diff(patch, _) => match patch.rows.get(row as usize) {
            Some(review::Row::Line { old, new, .. }) => page_number(*old, *new, before),
            _ => None,
        },
        _ => Some(row + 1),
    };
    Some([(first..=last).find_map(line)?, (first..=last).rev().find_map(line)?])
}

/// A diff's line's number: in the file as its page has it, else its own side's.
fn page_number(old: Option<u32>, new: Option<u32>, before: bool) -> Option<u32> {
    if before { old.or(new) } else { new.or(old) }
}

/// The rows of `range`, of `all`, each made by `one`; `before` it drawn from its first row and
/// `after` it from its last: a list draws only the rows laid out in sight, and one drawn lower or
/// higher than that shows too.
fn with_more(
    range: std::ops::Range<usize>,
    all: usize,
    [before, after]: [usize; 2],
    mut one: impl FnMut(usize) -> gpui::Div,
) -> Vec<gpui::Div> {
    let std::ops::Range { start, end } = range;
    // Each in a row that stays: a list places its own items, whatever offset they ask for.
    let still = || div().w_full().h(px(LINE)).relative();
    let mut out = |rows: std::ops::Range<usize>, from: usize| -> Vec<_> {
        let top = |at: usize| px((at as f32 - from as f32) * LINE);
        rows.map(|at| still().absolute().top(top(at)).child(one(at))).collect()
    };
    let above = out(start.saturating_sub(before)..start, start);
    let below = out(end..all.min(end + after), end.saturating_sub(1));
    let mut rows: Vec<_> = range.map(|at| still().child(one(at))).collect();
    if let Some(first) = rows.first_mut() {
        first.extend(above.into_iter().map(IntoElement::into_any_element));
    }
    if let Some(last) = rows.last_mut() {
        last.extend(below.into_iter().map(IntoElement::into_any_element));
    }
    rows
}

/// A view's insets as drawn this frame: laid out at once, eased by drawing.
#[derive(Default)]
struct InsetsDrawn {
    insets: Insets,
    gutter: Gutter,
    /// Each laid out, in the insets' order, and how much of it is still covered.
    each: Vec<(Said, f32)>,
    /// Each closing, and how tall it still is.
    closing: Vec<(Said, f32)>,
    /// Unchanged lines folding or opening; no inset does then.
    folding: Vec<Folding<f32>>,
}

impl InsetsDrawn {
    /// How far below its laid-out place the file's `row` is drawn (above: less than 0).
    fn shift(&self, row: u32) -> f32 {
        let closing = self.closing.iter().filter(|(said, _)| said.inset.after < row).map(|(_, tall)| tall);
        let covered = self.each.iter().filter(|(said, _)| said.inset.after < row).map(|(_, covered)| covered);
        closing.sum::<f32>() - covered.sum::<f32>() + self.shift_folds(row)
    }

    /// As `shift`, by what folds or opens above `row`.
    fn shift_folds(&self, row: u32) -> f32 {
        let above = self.folding.iter().filter(|fold| fold.last < row);
        let open = |fold: &Folding<f32>| self.insets.within([fold.from, fold.last]) as f32 * LINE;
        above.map(|fold| if fold.folds { fold.tall } else { fold.tall - open(fold) }).sum()
    }

    /// What shows from the top of row `at` of the list to its end while lines fold or open: each, how
    /// far under that top, and how much of it.
    fn pieces(&self, at: usize) -> Vec<(Shown, f32, f32)> {
        let (top, mut out) = (at as f32 * LINE, Vec::new());
        // Rows one under another from `y` to `end`: the one that starts in this row.
        let mut put = |y: f32, end: f32, row: &dyn Fn(u32) -> Shown| {
            let n = ((top - y) / LINE).ceil().max(0.);
            let y = y + n * LINE;
            if y < end && y < top + LINE {
                out.push((row(n as u32), y - top, LINE.min(end - y)));
            }
        };
        let (mut next, mut y) = (0, 0.);
        for fold in &self.folding {
            let head = self.insets.shown(fold.from) + 1;
            let end = y + (head - next) as f32 * LINE;
            put(y, end, &|n| self.insets.at(next + n));
            // Its lines, as much of them as shows.
            put(end, end + fold.tall, &|n| self.insets.within_at(fold.from, n));
            let open = self.insets.within([fold.from, fold.last]);
            (next, y) = (head + if fold.folds { 0 } else { open }, end + fold.tall);
        }
        put(y, f32::INFINITY, &|n| self.insets.at(next + n));
        out
    }

    /// As `shift`, of the inset at `index`: under those before it, and any closing where it opens.
    fn shift_inset(&self, index: usize) -> f32 {
        let Some((said, _)) = self.each.get(index) else { return 0. };
        let closing =
            self.closing.iter().filter(|(gone, _)| gone.inset.after <= said.inset.after).map(|(_, tall)| tall);
        let covered = self.each[..index].iter().map(|(_, covered)| covered).sum::<f32>();
        closing.sum::<f32>() - covered + self.shift_folds(said.inset.after)
    }

    /// Rows laid out past the view's end that show while some are drawn higher.
    fn more(&self) -> usize {
        (self.each.iter().map(|(_, covered)| covered.max(0.)).sum::<f32>() / LINE).ceil() as usize
    }

    /// Rows the list keeps while an inset closes or shrinks, so its end is not pulled up at once.
    fn spare(&self) -> usize {
        let shrinks: f32 = self.each.iter().map(|(_, covered)| (-covered).max(0.)).sum();
        let folds: f32 = self.folding.iter().filter(|fold| fold.folds).map(|fold| fold.tall).sum();
        ((self.closing.iter().map(|(_, tall)| tall).sum::<f32>() + shrinks + folds) / LINE).ceil() as usize
    }

    /// Every row the list has beside the file's own.
    fn rows(&self) -> usize {
        self.insets.rows() as usize + self.spare()
    }

    /// The file's `row`, drawn where it is now, with any inset closing under it (under its last row, wrapped).
    fn line(&self, row: u32, last: bool, drawn: gpui::Div) -> gpui::Div {
        let mut under = 0.;
        let gone = self.closing.iter().filter(|(said, _)| last && said.inset.after == row).map(|(said, tall)| {
            under += tall;
            inset(self.gutter, said, *tall).top(px(LINE + under - tall))
        });
        drawn.relative().top(px(self.shift(row))).children(gone)
    }
}

/// The page's shadow on the floor under it, from an opening's top edge: dark at the edge alone, then
/// faint, quick to fall off, as light does.
fn shade_top() -> [gpui::Div; 2] {
    let stop = |alpha: f32, at: f32| gpui::linear_color_stop(crate::look::veil().opacity(alpha), at);
    let edge = gpui::linear_gradient(180., stop(0.6, 0.), stop(0.22, 1.));
    [div().absolute().left_0().right_0().top_0().h(px(3.)).bg(edge), crate::shade(true, 7., 0.22).top(px(3.))]
}

/// As `shade_top`, from its bottom edge.
fn shade_foot() -> gpui::Div {
    crate::shade(false, 6., 0.4)
}

/// An inset `tall` points of it uncovered: the document opens onto a lower floor, each edge's
/// shadow falling on it.
fn inset(gutter: Gutter, said: &Said, tall: f32) -> gpui::Div {
    let Gutter { edge, text } = gutter;
    let placed = |x: f32, y: f32| div().absolute().left(px(x)).top(px(y));
    let parts = said.parts.iter().flat_map(|part| {
        let who = placed(SIDE + text, part.y).text_color(rgb(theme::MUTED)).font_weight(gpui::FontWeight::SEMIBOLD);
        let words = placed(said.at[0], part.y).w(px(said.at[1])).text_color(rgb(theme::TEXT));
        let words = words.when(part.title, |words| words.font_weight(TITLE));
        [
            part.who.clone().map(|by| {
                let who = if by == AGENT { who.text_color(rgb(colour(Audience::Agent))) } else { who };
                who.w(px(said.at[0] - SIDE - text - 6.)).truncate().child(by)
            }),
            Some(words.child(part.words.clone())),
        ]
    });
    div()
        .absolute()
        .left_0()
        .right_0()
        .h(px(tall.max(0.)))
        .overflow_hidden()
        .bg(inset_floor())
        .font_family(WORDS_FONT)
        .line_height(px(LINE))
        .whitespace_normal()
        .child(
            placed(0., said.pad)
                .w(px(SIDE + edge - 2.))
                .text_right()
                .whitespace_nowrap()
                .text_color(rgb(said.colour))
                .child(said.lines.clone()),
        )
        .children(parts.flatten())
        .when(!said.parts.is_empty(), |inset| {
            inset.child(said.label.drawn(said.colour).absolute().right(px(SIDE)).top(px(said.pad)))
        })
        .children(shade_top())
        .child(shade_foot())
        // The bracket's foot, turned into the words' first line.
        .child(
            div()
                .absolute()
                .left(px(SIDE + edge))
                .top_0()
                .h(px(said.pad + LINE / 2. + 1.))
                .w(px(BRACKET))
                .border_l_2()
                .border_b_2()
                .rounded_bl(px(3.))
                .border_color(rgb(said.colour)),
        )
}

/// `act` on thread `thread` of viewer `pane`, as the input that asks.
fn does(
    workspace: &gpui::WeakEntity<Workspace>,
    pane: PaneId,
    thread: u32,
    act: ThreadAct,
) -> impl Fn(&mut Window, &mut gpui::App) + 'static {
    let workspace = workspace.clone();
    move |window, cx| {
        let _ = workspace.update(cx, |this, cx| {
            this.dispatch(Action::Thread { pane, thread, act }, this.input, window, cx);
            cx.notify();
        });
    }
}

/// Over a viewer's list (`threads_over`): each inset whole, taking a click, and its foot; each folded
/// thread's chip at the right of its last line.
struct ThreadsOver {
    workspace: gpui::Entity<Workspace>,
    pane: PaneId,
    insets: Rc<InsetsDrawn>,
    /// Each folded: its id, its last line, how many words it has, its label and colour.
    chips: Vec<(u32, u32, usize, Label, theme::Token)>,
}

impl gpui::UniformListDecoration for ThreadsOver {
    fn compute(
        &self,
        _: std::ops::Range<usize>,
        bounds: Bounds<Pixels>,
        scroll: Point<Pixels>,
        _: Pixels,
        _: usize,
        _: &mut Window,
        cx: &mut gpui::App,
    ) -> gpui::AnyElement {
        let (pane, drawn) = (self.pane, &self.insets);
        let height = f32::from(bounds.size.height);
        let shows = |y: f32, tall: f32| y < height && y + tall > 0.;
        let over = self.workspace.update(cx, |this, cx| {
            let workspace = cx.weak_entity();
            let focus = |thread: u32| {
                let does = does(&workspace, pane, thread, ThreadAct::Focus);
                move |_: &gpui::MouseDownEvent, window: &mut Window, cx: &mut gpui::App| {
                    cx.stop_propagation();
                    does(window, cx);
                }
            };
            let at = |y: f32, tall: f32| div().absolute().left_0().right_0().top(px(y)).h(px(tall));
            let mut over = Vec::new();
            for (index, (said, covered)) in drawn.each.iter().enumerate() {
                let Some([first, _]) = drawn.insets.span(said.inset.id) else { continue };
                let y = first as f32 * LINE + drawn.shift_inset(index) + f32::from(scroll.y);
                let tall = (said.inset.rows as f32 * LINE - covered).max(0.);
                // One typed in is painted off the view too: its field takes the keys.
                let typing = said.foot.is_some_and(|foot| foot.typed.is_some());
                if !shows(y, tall) && !typing {
                    continue;
                }
                let foot = said.foot.map(|foot| {
                    let [left, room] = said.at;
                    this.thread_foot(pane, said.inset.id, foot, room, cx)
                        .absolute()
                        .left(px(left))
                        .w(px(room))
                        .top(px(foot.y))
                });
                // What is typed there takes its own clicks.
                over.push(
                    at(y, tall)
                        .overflow_hidden()
                        .when(!typing, |d| d.on_mouse_down(gpui::MouseButton::Left, focus(said.inset.id)))
                        .child(inset(drawn.gutter, said, tall))
                        .children(foot),
                );
            }
            // Its inset opens a frame after `gm`: until then its field is drawn above the view, or the
            // first letters typed go nowhere.
            let opened = drawn.each.iter().any(|(said, _)| said.foot.is_some_and(|foot| foot.typed.is_some()));
            if !opened && this.model.typed_comment(pane).is_some() {
                over.push(at(-2. * LINE, LINE).child(this.render_field("comment", cx)));
            }
            // Those of one row side by side, the first at the right.
            let mut rows: Vec<(u32, gpui::Div)> = Vec::new();
            for (thread, row, count, label, colour) in &self.chips {
                let y = drawn.insets.shown(*row) as f32 * LINE + drawn.shift(*row) + f32::from(scroll.y);
                if !shows(y, LINE) {
                    continue;
                }
                let count = div().text_color(rgb(theme::MUTED)).child(count.to_string());
                let chip = div()
                    .relative()
                    .flex_none()
                    .px(px(6.))
                    .rounded(px(3.))
                    .bg(inset_floor())
                    .hover(|d| d.bg(rgb(theme::RAISED)))
                    .cursor_pointer()
                    .child(label.drawn(*colour).child(count))
                    .child(crate::shown_mark(&this.marks, crate::Mark::ThreadChip(*thread)))
                    .on_mouse_down(gpui::MouseButton::Left, focus(*thread));
                let on = || at(y, LINE).left_auto().right(px(SIDE)).flex().flex_row_reverse().gap(px(4.));
                match rows.last_mut().filter(|(of, _)| of == row) {
                    Some((_, on)) => on.extend([chip.into_any_element()]),
                    None => rows.push((*row, on().child(chip))),
                }
            }
            over.extend(rows.into_iter().map(|(_, on)| on));
            over
        });
        // The list puts this at its scrolled origin: back to the view's own.
        let view = div()
            .absolute()
            .left(-scroll.x)
            .top(-scroll.y)
            .size_full()
            .overflow_hidden()
            .font_family(WORDS_FONT)
            .text_xs()
            .line_height(px(LINE))
            .children(over);
        div().size_full().relative().child(view).into_any_element()
    }
}

/// How wide a diff's column of line numbers is.
fn diff_numbers(patch: &review::Patch) -> f32 {
    let numbers = patch.rows.iter().filter_map(|row| match row {
        review::Row::Line { old, new, .. } => (*old).max(*new),
        review::Row::Hunk { .. } => None,
    });
    numbers.max().unwrap_or(1).to_string().len() as f32 * 7. + 8.
}

/// How wide the whole stack's column of pull requests is, before the numbers; none for one alone.
fn diff_owners(patch: &review::Patch) -> f32 {
    let longest = patch.owners.iter().flatten().max().map(|number| number.to_string().len());
    longest.map_or(0., |digits| (digits + 1) as f32 * 7. + 8.)
}

/// The pull request said beside row `at`: at the first of its rows in each change.
fn owner_said(patch: &review::Patch, at: usize) -> Option<u32> {
    let owner = (*patch.owners.get(at)?)?;
    let over = at.checked_sub(1).and_then(|over| patch.owners.get(over).copied().flatten());
    (over != Some(owner)).then_some(owner)
}

/// A diff's unchanged stretches and moved blocks: the first row of each open one, a click's turn of
/// one, and a click on a moved block's label.
struct Folds {
    open: Vec<u32>,
    turn: Rc<dyn Fn(u32, &mut Window, &mut gpui::App)>,
    go: Rc<dyn Fn(u32, &mut Window, &mut gpui::App)>,
    /// Where each moved block's label is drawn, by its row.
    controls: crate::sneak::Controls,
}

/// A moved block's words: `moved from route/index.ts`, `moved to line 40`.
fn moved_label(half: &moves::Moved) -> String {
    let way = if half.away { "to" } else { "from" };
    match &half.file {
        Some(path) => {
            let last = path.rmatch_indices('/').nth(1).map_or(path.as_str(), |(at, _)| &path[at + 1..]);
            format!("moved {way} {last} ↗")
        }
        None => format!("moved {way} line {} ↗", half.to),
    }
}

/// A folded block's row: `9 lines, parcelIds, 1 edited`.
fn moved_row(half: &moves::Moved) -> String {
    let name = half.name.as_ref().map(|name| format!(", {name}")).unwrap_or_default();
    let edited = if half.edited > 0 { format!(", {} edited", half.edited) } else { String::new() };
    format!("▸ {} lines{name}{edited}", half.lines)
}

/// The side rail's diff of the file before, on its way out: its rows alone, no click taken.
pub(crate) fn rail_rows(view: &viewer::Viewer, (patch, marks): Drawn) -> gpui::UniformList {
    let nothing: Rc<dyn Fn(u32, &mut Window, &mut gpui::App)> = Rc::new(|_, _, _| ());
    let folds = Folds { open: open_folds(view), turn: nothing.clone(), go: nothing, controls: Default::default() };
    let notes = RowNotes { picked: None, noted: Rc::default(), edge: 0. };
    let insets = Rc::new(InsetsDrawn { insets: view.insets.clone(), ..InsetsDrawn::default() });
    // No pane has this id.
    let rows = diff_rows(
        0,
        patch,
        marks,
        notes,
        insets,
        Wraps::default(),
        0,
        None,
        folds,
        matches!(view.read, Read::Diff { gone: true, .. }),
        None,
    );
    rows.size_full().font_family(crate::terminal::font_family()).text_xs()
}

/// What draws a diff's caret and takes the pointer to it.
struct DiffCaret {
    workspace: gpui::WeakEntity<Workspace>,
    motion: Rc<Motion>,
    list: ScrollHandle,
}

impl DiffCaret {
    /// What the caret of diff `id` lights on row `part` of line `at`, drawn under its text.
    fn lit(
        &self,
        id: PaneId,
        (at, part): (usize, u32),
        insets: &InsetsDrawn,
        layout: &gpui::TextLayout,
        cx: &gpui::App,
    ) -> Option<impl IntoElement + use<>> {
        let this = self.workspace.upgrade()?;
        let model = &this.read(cx).model;
        let (view, buffer) = model.viewer(id).zip(model.viewer_buffer(id))?;
        let caret = view.caret.as_ref().filter(|_| at < buffer.lines())?;
        let row = view.wraps.span(buffer, at, part);
        let goes_on = row.end < buffer.line_start(at) + buffer.line(at).len();
        // Lines picked are lit by `RowNotes`, whole.
        let visual = model.viewer_visual(id).map(|(picked, lines)| (if lines { 0..0 } else { picked }, lines));
        let mut lit = lit_row(buffer, caret, row.clone(), goes_on, visual.as_ref());
        let line = this.read(cx).diff_line(id, at as u32);
        let from = row.start - buffer.line_start(at);
        lit.uses = uses_on(model.language_uses(id, at, line), from, row.len());
        lit.leads = leads_on(model.language_leads(id, at), from, row.len());
        lit.problems = problems_on(model.language_problems(id, at, line), from, row.len(), goes_on);
        let y = (insets.insets.shown(at as u32) + part) as f32 * LINE + insets.shift(at as u32);
        let rides = insets.shift(self.motion.line.get());
        let focused = model.keyboard_viewer() == Some(id);
        Some(lit_canvas(lit, layout.clone(), focused, [y, rides], self.motion.clone(), self.list.clone()))
    }

    /// `row` of line `at` takes a press and its drag, as a file's row. `from`: where it starts in its
    /// line; `goes_on`: its line wraps on.
    fn points(
        &self,
        row: gpui::Div,
        id: PaneId,
        [at, from]: [usize; 2],
        goes_on: bool,
        (layout, line): (gpui::TextLayout, Rc<str>),
    ) -> gpui::Div {
        let most = if goes_on { line.char_indices().next_back().map_or(0, |(at, _)| at) } else { line.len() };
        let column = Rc::new(move |at: Point<Pixels>, near: bool| {
            (from + (column_at(&layout, &line, at, near) as usize).min(most)) as u32
        });
        let send = {
            let workspace = self.workspace.clone();
            Rc::new(move |column: u32, pointer: Pointer, window: &mut Window, cx: &mut gpui::App| {
                let _ = workspace.update(cx, |this, cx| this.viewer_point(id, at, column, pointer, window, cx));
            })
        };
        let left = gpui::MouseButton::Left;
        let (press, drag, up, out) = (send.clone(), send.clone(), send.clone(), send);
        let (along, asks) = (column.clone(), self.workspace.clone());
        row.on_mouse_down(left, move |e, window, cx| {
            if e.modifiers.platform {
                let on = column(e.position, false);
                let _ = asks.update(cx, |this, cx| this.definition_click(id, at, on, window, cx));
            } else if !e.modifiers.alt {
                let clicks = e.click_count.clamp(1, 3) as u8;
                press(column(e.position, clicks == 1), Pointer::Down { clicks, shift: e.modifiers.shift }, window, cx);
            }
        })
        .on_mouse_move(move |e, window, cx| {
            let pointer = if e.pressed_button == Some(left) { Pointer::Drag } else { Pointer::Up };
            drag(along(e.position, true), pointer, window, cx);
        })
        .on_mouse_up(left, move |_, window, cx| up(0, Pointer::Up, window, cx))
        // Let go off the rows: a later press there drags nothing.
        .on_mouse_up_out(left, move |_, window, cx| out(0, Pointer::Up, window, cx))
    }
}

/// Diff `pane`'s rows as the text its caret is in, a line each: one that says what git left out is empty.
fn diff_rows_text(pane: PaneId, path: &str, body: &Body) -> Option<Action> {
    let Body::Diff(patch, _) = body else { return None };
    let text = patch.text().into();
    Some(Action::ViewerText { pane, path: path.into(), file: path.into(), text, stamp: None })
}

/// The first row of each unchanged stretch and moved block open in `view`.
fn open_folds(view: &viewer::Viewer) -> Vec<u32> {
    let open = view.stretches().iter().enumerate().filter(|(n, _)| !view.folded.contains(n));
    let moved = view.moved().iter().enumerate().filter(|(n, _)| !view.moved_folded.contains(n));
    open.map(|(_, [first, _])| *first).chain(moved.map(|(_, half)| half.rows[0])).collect()
}

/// A diff's rows in all: a cut patch ends with one that says so.
fn patch_rows(patch: &review::Patch) -> usize {
    patch.rows.len() + usize::from(patch.cut)
}

/// A diff's rows (`review`): a hunk's start says the unchanged lines git left out before it; a line
/// its number, its sign, and its text coloured, on a tint of added or removed where it is its page's.
fn diff_rows(
    id: PaneId,
    patch: Rc<review::Patch>,
    marks: Rc<Vec<Vec<Mark>>>,
    notes: RowNotes,
    insets: Rc<InsetsDrawn>,
    wraps: Wraps,
    spare: usize,
    change: Option<u32>,
    folds: Folds,
    before: bool,
    caret: Option<DiffCaret>,
) -> gpui::UniformList {
    let width = px(diff_numbers(&patch));
    let owners = Some(diff_owners(&patch)).filter(|wide| *wide > 0.).map(px);
    // The change `]c` went to: a bar beside its rows.
    let current = change.map_or(0..0, |at| {
        let (at, rows) = (at as usize, patch.rows.iter().skip(at as usize));
        at..at + rows.take_while(|row| row.changed()).count()
    });
    let count = patch_rows(&patch) + spare + insets.rows() - insets.insets.less() as usize;
    uniform_list(ElementId::Name(format!("viewer-diff:{id}").into()), count, move |range, _, cx| {
        let cell = cell(cx);
        let turns = |row: gpui::Div, at: u32| {
            let turn = folds.turn.clone();
            row.cursor_pointer().on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| turn(at, window, cx))
        };
        // The other side's lines.
        let other = if before { Sign::Added } else { Sign::Removed };
        let under = |at: usize| {
            let row = patch.rows.get(at);
            matches!(row, Some(review::Row::Line { sign, .. }) if *sign == other) || row.is_some_and(moves::stood)
        };
        // Where its other half is: a click goes there.
        let label = |half: &moves::Moved| {
            let (go, at) = (folds.go.clone(), half.rows[0]);
            div()
                .flex_none()
                .relative()
                .ml_3()
                .px(px(6.))
                .rounded(px(7.))
                .bg(rgb(theme::SELECTED))
                .text_color(rgb(theme::INSPECT))
                .hover(|label| label.text_color(rgb(theme::TEXT)))
                .cursor_pointer()
                .child(SharedString::from(moved_label(half)))
                .child(folds.controls.mark(format!("diff-moved:{id}:{at}")))
                .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    go(at, window, cx)
                })
        };
        let one = |shown: Shown| {
            // The line, and which of its rows.
            let (at, part) = match shown {
                Shown::Line(row) => (row as usize, 0),
                Shown::Wrap { line, slice } => (line as usize, slice + 1),
                // Drawn over the rows it takes (`ThreadsOver`).
                Shown::Inset { .. } => return div().h(px(LINE)),
                Shown::Fold { first, last } => {
                    let row =
                        div().h(px(LINE)).w_full().px(px(3.)).bg(rgb(theme::RAISED)).text_color(rgb(theme::MUTED));
                    let picked = notes.picked.is_some_and(|[from, to]| from <= last && first <= to);
                    let row = row.when(picked, |row| row.bg(gpui::Hsla::from(rgb(theme::SELECTION)).opacity(0.6)));
                    let half = patch.moved.iter().find(|half| half.rows[0] <= first && last <= half.rows[1]);
                    let said = half.map_or_else(|| format!("▸ {} unchanged lines", last - first + 1), moved_row);
                    let row = row.hover(|row| row.text_color(rgb(theme::TEXT))).whitespace_nowrap();
                    let row = row.flex().items_center().child(SharedString::from(said));
                    let row = turns(row.children(half.map(&label)), first);
                    return if insets.folding.is_empty() { insets.line(first, true, row) } else { row };
                }
            };
            let last = part == wraps.more(at);
            let row = notes.on(
                match patch.rows.get(at) {
                    None if at > patch.rows.len() || !patch.cut => div().h(px(LINE)),
                    None => div()
                        .h(px(LINE))
                        .px_2()
                        .text_color(rgb(theme::MUTED))
                        .child(format!("Cut at {} rows: open the file in a terminal for the rest", review::MAX_ROWS)),
                    Some(row) => match row {
                        review::Row::Hunk { skipped, old, new } => {
                            let said = match skipped {
                                0 => format!("@@ -{old} +{new}"),
                                1 => format!("⋯ 1 unchanged line · @@ -{old} +{new}"),
                                n => format!("⋯ {n} unchanged lines · @@ -{old} +{new}"),
                            };
                            div()
                                .h(px(LINE))
                                .min_w(gpui::relative(1.))
                                .flex()
                                .items_center()
                                .px_2()
                                .bg(rgb(theme::RAISED))
                                .text_color(rgb(theme::MUTED))
                                .whitespace_nowrap()
                                .child(SharedString::from(said))
                        }
                        review::Row::Line { sign, old, new, text } => {
                            let shown = wraps.part(text, at, part);
                            let from = shown.start;
                            let line: String = text[shown].chars().take(MAX_DRAWN).collect();
                            let runs = marks.get(at).cloned().unwrap_or_default();
                            let runs = highlight::within(&highlight::from(runs, from), &line);
                            let styles: Vec<_> = runs
                                .into_iter()
                                .map(|(range, token)| {
                                    let colour = rgb(highlight::colour(token)).into();
                                    (range, HighlightStyle { color: Some(colour), ..Default::default() })
                                })
                                .collect();
                            // An edited line of a move, with what it was: the words changed.
                            let half =
                                patch.moved.iter().find(|half| (half.rows[0]..=half.rows[1]).contains(&(at as u32)));
                            let said = |at: usize| match patch.rows.get(at) {
                                Some(review::Row::Line { text, .. }) => text.as_str(),
                                _ => "",
                            };
                            let was = moves::stood(row);
                            let now =
                                at.checked_sub(1).is_some_and(|over| patch.rows.get(over).is_some_and(moves::stood));
                            let changed = match (was, now) {
                                (true, _) => moves::words(text, said(at + 1))[0].clone(),
                                (_, true) => moves::words(said(at - 1), text)[1].clone(),
                                _ => 0..0,
                            };
                            let within = |at: usize| at.saturating_sub(from).min(line.len());
                            let changed = within(changed.start)..within(changed.end);
                            let lit = (!changed.is_empty()).then(|| {
                                let colour = gpui::Hsla::from(rgb(if was { theme::REMOVED } else { theme::ADDED }))
                                    .opacity(0.32);
                                (changed, HighlightStyle { background_color: Some(colour), ..Default::default() })
                            });
                            let styles: Vec<_> = gpui::combine_highlights(styles, lit).collect();
                            // The drawer's diff cards' marks and colours. Only moved: quiet, no colour.
                            let quiet = half.is_some() && !was && !now;
                            // Its label stays on show: a long line is cut before it.
                            let label = half.filter(|half| part == 0 && half.at == at as u32).map(&label);
                            let (mark, tint) = match sign {
                                _ if quiet => ("┊", None),
                                Sign::Added => ("+", Some(theme::ADDED)),
                                Sign::Removed => ("−", Some(theme::REMOVED)),
                                _ => (" ", None),
                            };
                            let number = page_number(*old, *new, before).map(|n| n.to_string()).unwrap_or_default();
                            let goes_on = part < wraps.more(at);
                            let drawn: Rc<str> = Rc::from(line.as_str());
                            let said = StyledText::new(SharedString::from(line)).with_highlights(styles);
                            let layout = said.layout().clone();
                            let lit = caret.as_ref().and_then(|c| c.lit(id, (at, part), &insets, &layout, cx));
                            let left = caret.as_ref().map_or(0., |c| c.motion.shown_left.get());
                            div()
                                .h(px(LINE))
                                .min_w(gpui::relative(1.))
                                .when_some(caret.as_ref(), |row, caret| {
                                    caret.points(row.w_full(), id, [at, from], goes_on, (layout, drawn))
                                })
                                .when(label.is_some(), |row| row.w_full())
                                .flex()
                                .gap_2()
                                .whitespace_nowrap()
                                .when_some(tint.filter(|_| !under(at)), |row, tint| {
                                    row.bg(gpui::Hsla::from(rgb(tint)).opacity(0.12))
                                })
                                // In the numbers' own gap: the gutter's width is told by both (`gutter`).
                                .when_some(owners, |row, wide| {
                                    // Bright where its lines start, then faint: known wherever the view is.
                                    let starts = owner_said(&patch, at).is_some();
                                    let owner = patch.owners.get(at).copied().flatten().filter(|_| part == 0);
                                    let cell = div().flex_none().w(wide).mr(px(-8.)).text_color(rgb(theme::INSPECT));
                                    let cell = cell.when(!starts, |cell| cell.opacity(0.35));
                                    row.child(cell.children(owner.map(|n| SharedString::from(format!("#{n}")))))
                                })
                                .child(
                                    div()
                                        .flex_none()
                                        .w(width)
                                        .text_right()
                                        .text_color(rgb(theme::MUTED))
                                        .when(part == 0, |cell| cell.child(SharedString::from(number))),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .w(px(8.))
                                        .text_color(rgb(tint.unwrap_or(theme::MUTED)))
                                        // A sign once; a move's bar goes on.
                                        .when(part == 0 || quiet, |cell| cell.child(mark)),
                                )
                                .child(
                                    div()
                                        .relative()
                                        .h_full()
                                        .flex()
                                        .when(caret.is_some(), |area| area.flex_1().overflow_hidden())
                                        .when(caret.is_some() || label.is_some(), |area| area.min_w_0())
                                        .children(lit)
                                        .child(
                                            div()
                                                .relative()
                                                .left(px(-left))
                                                .ml(px(wraps.indent(at, part) as f32 * cell))
                                                .text_color(rgb(theme::TEXT))
                                                .when(under(at), |text| text.opacity(0.8))
                                                .when(quiet, |text| text.opacity(0.62))
                                                .when(label.is_some(), |text| text.min_w_0().overflow_hidden())
                                                .child(said),
                                        )
                                        .children(label),
                                )
                        }
                    },
                },
                at,
                part == 0,
            );
            let bar = current
                .contains(&at)
                .then(|| div().absolute().left_0().top_0().w(px(2.)).h(px(LINE)).bg(rgb(theme::PRIMARY)));
            // The first of a stretch that folds: a click there folds it.
            let open = (part == 0 && folds.open.contains(&(at as u32))).then(|| {
                let mark = div().absolute().left_0().top_0().w(px(SIDE + 10.)).h(px(LINE)).pl(px(3.));
                turns(mark.text_color(rgb(theme::MUTED)).hover(|mark| mark.text_color(rgb(theme::TEXT))), at as u32)
                    .child("▾")
            });
            let row = div().relative().min_w(gpui::relative(1.)).px(px(SIDE)).children(bar).child(row).children(open);
            // The page opens onto the floor under it for them, its edges' shadows on the first and the last.
            let row = row.when(under(at), |row| {
                let row = row.bg(inset_floor());
                let row = row.when(part == 0 && (at == 0 || !under(at - 1)), |row| row.children(shade_top()));
                row.when(last && !under(at + 1), |row| row.child(shade_foot()))
            });
            if insets.folding.is_empty() { insets.line(at as u32, last, row) } else { row }
        };
        if insets.folding.is_empty() {
            return with_more(range, count, [insets.spare(), insets.more()], |at| one(insets.insets.at(at as u32)));
        }
        // One above the view reaches into it.
        with_more(range, count, [1, 0], |at| {
            div().children(insets.pieces(at).into_iter().map(|(shown, y, tall)| {
                let piece = div().absolute().left_0().min_w(gpui::relative(1.)).top(px(y)).h(px(tall));
                piece.when(tall < LINE, |piece| piece.overflow_hidden()).child(one(shown))
            }))
        })
    })
}

/// The foot under a picture: its size and zoom, an animation's control.
const FOOT: f32 = 22.;

/// An animation plays as the user set it, else unless Reduce Motion is on.
fn playing(core: &Viewer) -> bool {
    core.playing.unwrap_or_else(|| !crate::dial::calm())
}

impl Workspace {
    /// The viewers whose animation may move on: on show, and not under the zoomed-out canvas.
    fn animated_panes(&self) -> Vec<PaneId> {
        if self.model.zoom.is_some() { Vec::new() } else { self.model.drawn_panes() }
    }

    /// `Effect::DiffAgain`: diff `id` read again, the line at its top held.
    pub(crate) fn diff_again(&mut self, id: PaneId) {
        let shown =
            self.viewers.get(&id).zip(self.model.viewer(id)).filter(|(view, _)| !matches!(view.body, Body::None));
        let held = shown.map(|(view, core)| {
            let diff = match &view.body {
                Body::Diff(patch, marks) => Some((patch.clone(), marks.clone())),
                _ => None,
            };
            HeldDiff { path: view.path.clone(), line: top_text(core, &view.body), diff }
        });
        self.forget_viewer(id);
        // Still being read since the last one: what that held stays.
        self.diffs_held.extend(held.map(|held| (id, held)));
    }

    /// A viewer pane closed or reused: its view goes, its picture's frames with the next tick.
    pub(crate) fn forget_viewer(&mut self, id: PaneId) {
        if let Some(view) = self.viewers.remove(&id) {
            self.retired_pictures.extend(view.frames());
        }
    }

    /// A picture: fitted to the pane (never enlarged) or zoomed, moved by its pan, over a
    /// checker for what is transparent, its size in the foot; an animation's play control.
    fn picture_body(&self, id: PaneId, view: &FileView, cx: &mut Context<Self>) -> AnyElement {
        let (Body::Picture(picture), Some(core)) = (&view.body, self.model.viewer(id)) else {
            return div().into_any_element();
        };
        let area = view.area.get();
        // Above the foot: the picture never goes under it fitted.
        let room = (f32::from(area.size.width), (f32::from(area.size.height) - FOOT).max(0.));
        let fit = viewer_picture::fit(room, picture.width, picture.height);
        let scale = core.zoom.unwrap_or(fit);
        let (w, h) = (picture.width as f32 * scale, picture.height as f32 * scale);
        let (x, y) = ((room.0 - w) / 2. + core.pan[0], (room.1 - h) / 2. + core.pan[1]);
        let Some(frame) = picture.image(view.frame.get()) else { return div().into_any_element() };
        let laid = view.area.clone();
        // The checker under it: what is transparent shows as such.
        let checker = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, _| {
                // Laid out anew (the first frame, a split, a resize): drawn again at its place.
                if laid.replace(bounds) != bounds {
                    window.refresh();
                }
                let shown = Bounds::new(bounds.origin + point(px(x), px(y)), gpui::size(px(w), px(h)));
                let shown = shown.intersect(&bounds);
                const SQUARE: f32 = 8.;
                let (left, top) = (f32::from(shown.origin.x), f32::from(shown.origin.y));
                let (right, bottom) = (left + f32::from(shown.size.width), top + f32::from(shown.size.height));
                let (ox, oy) = (f32::from(bounds.origin.x) + x, f32::from(bounds.origin.y) + y);
                let mut row = ((top - oy) / SQUARE).floor();
                while oy + row * SQUARE < bottom {
                    let mut col = ((left - ox) / SQUARE).floor();
                    while ox + col * SQUARE < right {
                        if (row + col) as i64 % 2 == 0 {
                            let square = Bounds::new(
                                point(px(ox + col * SQUARE), px(oy + row * SQUARE)),
                                gpui::size(px(SQUARE), px(SQUARE)),
                            )
                            .intersect(&shown);
                            window.paint_quad(gpui::fill(square, rgb(theme::RAISED)));
                        }
                        col += 1.;
                    }
                    row += 1.;
                }
            },
        )
        .absolute()
        .size_full();
        let animated = picture.animated();
        let plays = playing(core);
        let control = format!("viewer-play:{id}");
        let play = animated.then(|| {
            div()
                .id(ElementId::Name(control.clone().into()))
                .relative()
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .child(if plays { "Pause" } else { "Play" })
                .child(self.controls.mark(control))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.dispatch(Action::ViewerPlay { pane: Some(id), play: !plays }, this.input, window, cx);
                }))
        });
        let of = core.read.clone();
        let bytes = match of {
            Read::Picture { bytes, .. } => ottospace_core::calendar::fetch::size(bytes),
            _ => String::new(),
        };
        // A long one's count is known once it has looped: `48+ frames` until then.
        let (count, whole) = picture.count();
        let more = if whole { "" } else { "+" };
        let frames = if animated { format!(" · {count}{more} frames") } else { String::new() };
        let said = format!("{} × {} px{frames} · {bytes} · {:.0}%", picture.width, picture.height, scale * 100.);
        let foot = div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(px(FOOT))
            .px_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .bg(rgb(theme::BACKGROUND))
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(said))
            .children(play);
        let (zoomed, room_now) = (core.zoom.is_some(), (room.0, room.1, w, h));
        div()
            .id(ElementId::Name(format!("viewer-img:{id}").into()))
            .absolute()
            .size_full()
            .overflow_hidden()
            // See-through at `opacity`, as the text body: the city behind shows round the picture.
            .when(self.model.pane_opacity(id) == 1., |d| d.bg(rgb(theme::BACKGROUND)))
            .child(checker)
            .child(img(ImageSource::Render(frame)).absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)))
            .child(foot)
            // Zoomed: the wheel and a drag move it, never past where it would leave the pane.
            .when(zoomed, |d| {
                d.on_scroll_wheel(cx.listener(move |this, e: &gpui::ScrollWheelEvent, window, cx| {
                    let delta = e.delta.pixel_delta(px(LINE));
                    let by = [f32::from(delta.x), f32::from(delta.y)];
                    this.picture_pan(id, by, room_now, window, cx);
                }))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, _| {
                        if let Some(view) = this.viewers.get(&id) {
                            view.dragged.set(Some(e.position));
                        }
                    }),
                )
                .on_mouse_move(cx.listener(move |this, e: &gpui::MouseMoveEvent, window, cx| {
                    let Some(from) = this.viewers.get(&id).and_then(|view| view.dragged.get()) else { return };
                    if e.pressed_button != Some(gpui::MouseButton::Left) {
                        return this.viewers.get(&id).iter().for_each(|view| view.dragged.set(None));
                    }
                    let by = [f32::from(e.position.x - from.x), f32::from(e.position.y - from.y)];
                    if let Some(view) = this.viewers.get(&id) {
                        view.dragged.set(Some(e.position));
                    }
                    this.picture_pan(id, by, room_now, window, cx);
                }))
                .on_mouse_up(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _: &gpui::MouseUpEvent, _, _| {
                        if let Some(view) = this.viewers.get(&id) {
                            view.dragged.set(None);
                        }
                    }),
                )
            })
            .into_any_element()
    }

    /// Moves a zoomed picture by `by`, kept so a quarter of the pane (or all of the picture, if
    /// smaller) still shows it. `room`: the pane's width and height, then the picture's drawn.
    fn picture_pan(
        &mut self,
        id: PaneId,
        by: [f32; 2],
        room: (f32, f32, f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pan) = self.model.viewer(id).map(|view| view.pan) else { return };
        let (rw, rh, w, h) = room;
        let most = |side: f32, drawn: f32| ((side + drawn) / 2. - (side.min(drawn) / 4.)).max(0.);
        let to = [(pan[0] + by[0]).clamp(-most(rw, w), most(rw, w)), (pan[1] + by[1]).clamp(-most(rh, h), most(rh, h))];
        let by = [to[0] - pan[0], to[1] - pan[1]];
        if by != [0., 0.] {
            self.dispatch(Action::ViewerPan { pane: id, by }, self.input, window, cx);
            cx.notify();
        }
    }

    /// The fit of the picture in viewer `id` as last laid out, in points a pixel.
    pub(crate) fn picture_fit(&self, id: PaneId) -> Option<f32> {
        let view = self.viewers.get(&id)?;
        let Body::Picture(picture) = &view.body else { return None };
        let area = view.area.get();
        let room = (f32::from(area.size.width), (f32::from(area.size.height) - FOOT).max(0.));
        Some(viewer_picture::fit(room, picture.width, picture.height))
    }

    /// The viewer whose picture is under `at`, in the main window (the one pinches are read in).
    pub(crate) fn picture_at(&self, at: Point<Pixels>) -> Option<PaneId> {
        let shown = self.model.drawn_panes();
        self.viewers.iter().find_map(|(id, view)| {
            let over = matches!(view.body, Body::Picture(_)) && view.area.get().contains(&at);
            (over && shown.contains(id)).then_some(*id)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// On the page before, a removed line is held, and named, by its own number.
    #[test]
    fn a_diffs_lines_are_named_and_held_by_its_page() {
        let patch = review::parse("@@ -1,3 +1,4 @@\n+new\n a\n-b\n+c\n d\n").whole();
        let body = Body::Diff(Rc::new(patch), Rc::default());
        for (before, lines, at) in [(false, [1, 4], [2, 3]), (true, [1, 3], [1, 2])] {
            assert_eq!(body_lines(&body, [0, 4], before), Some(lines), "{before}");
            assert_eq!([1, if before { 2 } else { 3 }].map(|row| page_line(&body, row, before)), at.map(Some));
            assert_eq!(row_of_line(&body, 2, before), Some(if before { 2 } else { 1 }));
        }
    }

    fn dir() -> Dir {
        let dir = std::env::temp_dir().join(format!("ottospace-viewer-{}-{:?}", std::process::id(), Instant::now()));
        fs::create_dir_all(&dir).expect("a folder");
        Dir(dir)
    }

    /// Folding or opening, half way: the lines on their way as far as they show, then those after them.
    #[test]
    fn lines_on_their_way_into_a_fold_show_above_those_after_it() {
        for folds in [true, false] {
            let insets = Insets::default().folding(if folds { vec![[5, 14]] } else { vec![] });
            let folding = vec![Folding { from: 5, last: 14, folds, tall: 2.5 * LINE }];
            let drawn = InsetsDrawn { insets, folding, ..InsetsDrawn::default() };
            let first = if folds { Shown::Fold { first: 5, last: 14 } } else { Shown::Line(5) };
            assert_eq!(drawn.pieces(5), [(first, 0., LINE)]);
            assert_eq!(drawn.pieces(6), [(Shown::Line(6), 0., LINE)]);
            assert_eq!(drawn.pieces(8), [(Shown::Line(8), 0., LINE / 2.), (Shown::Line(15), LINE / 2., LINE)]);
            assert_eq!(drawn.pieces(9), [(Shown::Line(16), LINE / 2., LINE)]);
            // A comment's opening under row 20 goes with them.
            let laid = drawn.insets.shown(20) as f32 * LINE;
            assert_eq!(laid + drawn.shift(20), 13.5 * LINE);
        }
    }

    /// As above, line 5 over two rows and line 7 over three: all of them are on their way.
    #[test]
    fn a_wrapped_lines_rows_fold_with_it() {
        let wraps = [(5, 1), (7, 2)];
        for folds in [true, false] {
            let insets = Insets::default().folding(if folds { vec![[5, 9]] } else { vec![] });
            let insets = insets.wrapping(wraps.into_iter());
            let folding = vec![Folding { from: 5, last: 9, folds, tall: 3.5 * LINE }];
            let drawn = InsetsDrawn { insets, folding, ..InsetsDrawn::default() };
            assert_eq!(drawn.pieces(6), [(Shown::Wrap { line: 5, slice: 0 }, 0., LINE)]);
            assert_eq!(drawn.pieces(8), [(Shown::Line(7), 0., LINE)]);
            let cut = [(Shown::Wrap { line: 7, slice: 0 }, 0., LINE / 2.), (Shown::Line(10), LINE / 2., LINE)];
            assert_eq!(drawn.pieces(9), cut);
            assert_eq!(drawn.insets.shown(10) as f32 * LINE + drawn.shift(10), 9.5 * LINE);
        }
    }

    /// ⌥Z is wrapping's, but where text is typed it is the letter its layout has there.
    #[test]
    fn alt_z_gives_way_to_a_letter_typed() {
        let press = |typed: &str| {
            let modifiers = gpui::Modifiers { alt: true, ..Default::default() };
            let keystroke = gpui::Keystroke { modifiers, key: "z".into(), key_char: Some(typed.into()) };
            KeyDownEvent { keystroke, is_held: false, native_key_code: None }
        };
        let turns = |typed, types| wrap_key(&press(typed), types).is_some();
        assert_eq!([turns("Ω", true), turns("ż", true), turns("ż", false)], [true, false, true]);
    }

    /// A diff's lines are broken, never a hunk's start; one beside a moved block's label in less room.
    #[test]
    fn a_diffs_lines_to_break_leave_a_moved_blocks_label_its_room() {
        let mut patch = review::parse("@@ -1,2 +1,2 @@\n a\n-b\n+c\n");
        let half = moves::Moved {
            rows: [2, 3],
            away: true,
            at: 2,
            line: 2,
            to: 40,
            file: None,
            from: None,
            name: None,
            lines: 2,
            edited: 0,
        };
        let label = moved_label(&half).chars().count() as f32;
        patch.moved = vec![half];
        let lines: Vec<_> = diff_lines(&patch, 7.).collect();
        assert_eq!(lines, [(1, "a", 0.), (2, "b", label * 7. + 32.), (3, "c", 0.)]);
    }

    #[test]
    fn only_a_regular_file_within_the_cap_is_read() {
        let dir = dir();
        let text = dir.0.join("a.md");
        fs::write(&text, "# A\n\nb\n").expect("written");
        assert!(matches!(read_file(&text, Shows::Markdown), (Read::Shown { lines: 3 }, Some(Loaded::Text(_)))));
        assert_eq!(read_file(&dir.0.join("gone.md"), Shows::Markdown).0, Read::Missing);
        assert_eq!(read_file(&dir.0, Shows::Text).0, Read::NotFile);
        assert_eq!(read_file(Path::new("/dev/zero"), Shows::Text).0, Read::NotFile);
        let fifo = dir.0.join("pipe");
        let made = std::ffi::CString::new(fifo.to_string_lossy().as_bytes()).expect("a path");
        assert_eq!(unsafe { libc::mkfifo(made.as_ptr(), 0o600) }, 0);
        assert_eq!(read_file(&fifo, Shows::Text).0, Read::NotFile, "a pipe is never waited on");
        let big = dir.0.join("big.txt");
        fs::write(&big, vec![b'a'; MAX_BYTES as usize + 1]).expect("written");
        assert_eq!(read_file(&big, Shows::Text).0, Read::TooLarge { bytes: MAX_BYTES + 1 });
        let binary = dir.0.join("x.txt");
        fs::write(&binary, b"a\0b").expect("written");
        assert_eq!(read_file(&binary, Shows::Text).0, Read::Binary);
        let not_png = dir.0.join("x.png");
        fs::write(&not_png, b"text").expect("written");
        assert_eq!(read_file(&not_png, Shows::Image).0, Read::Binary);
        // Through a link to a regular file: read.
        let link = dir.0.join("link.md");
        std::os::unix::fs::symlink(&text, &link).expect("a link");
        assert!(matches!(read_file(&link, Shows::Markdown).0, Read::Shown { .. }));
    }

    #[test]
    fn lines_are_counted_as_an_editor_numbers_them() {
        assert_eq!(
            (line_count(""), line_count("a"), line_count("a\n"), line_count("a\nb"), line_count("\n\n")),
            (0, 1, 1, 2, 2)
        );
    }

    #[test]
    fn a_name_and_its_folder() {
        assert_eq!(name_and_dir("/w/app/README.md"), ("README.md".into(), "/w/app".into()));
        assert_eq!(name_and_dir("/x"), ("x".into(), "/".into()));
    }

    /// A review's diff from its base: a renamed file read across both paths is a rename, its one
    /// edit only; a removed file's lines removed; a base that is also a folder's name still the base.
    /// A conflict's unstaged diff is a combined one, no rows: from `HEAD` it shows the markers.
    #[test]
    fn a_conflict_reads_from_head() {
        let dir = dir();
        let top = dir.0.canonicalize().expect("resolved");
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .arg("-C")
                .arg(&top)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .expect("git runs")
        };
        git(&["init", "-q", "-b", "main"]);
        fs::write(top.join("c.rs"), "made-up\n").expect("a file");
        git(&["add", "."]);
        // Nothing committed yet: all of it.
        let root = top.to_string_lossy().into_owned();
        let first = review::Base { root: root.clone(), base: review::UNCOMMITTED.into(), ..Default::default() };
        let read = read_base_diff(&format!("{root}/c.rs"), &first, &[root.clone()], true).0;
        assert!(matches!(read, Read::Diff { added: 1, .. }), "{read:?}");
        git(&["commit", "-q", "-m", "one"]);
        git(&["checkout", "-q", "-b", "other"]);
        fs::write(top.join("c.rs"), "made-up other\n").expect("an edit");
        git(&["commit", "-qam", "other"]);
        git(&["checkout", "-q", "main"]);
        fs::write(top.join("c.rs"), "made-up main\n").expect("an edit");
        git(&["commit", "-qam", "main"]);
        assert!(!git(&["merge", "-q", "other"]).status.success(), "a conflict");
        let root = top.to_string_lossy().into_owned();
        let roots = vec![root.clone()];
        let base = |name: &str| review::Base { root: root.clone(), base: name.into(), ..Default::default() };
        let path = format!("{root}/c.rs");
        assert_eq!(read_base_diff(&path, &base(review::UNSTAGED), &roots, true).0, Read::NoChange, "combined: no rows");
        let read = read_base_diff(&path, &base(review::CONFLICTED), &roots, true).0;
        assert!(matches!(read, Read::Diff { added, .. } if added >= 3), "{read:?}");
        // Not committed, a new file too: all of it. Committed: no line.
        fs::write(top.join("new.rs"), "one\ntwo\n").expect("a new file");
        let local = |name: &str| read_base_diff(&format!("{root}/{name}"), &base(review::UNCOMMITTED), &roots, true).0;
        assert!(matches!(local("new.rs"), Read::Diff { added: 2, removed: 0, .. }), "{:?}", local("new.rs"));
        git(&["add", "."]);
        assert!(matches!(local("new.rs"), Read::Diff { added: 2, removed: 0, .. }), "staged");
        git(&["commit", "-qam", "merged"]);
        assert_eq!(local("new.rs"), Read::NoChange);
        // A filter the repository names, or a submodule's own, never runs.
        let ran = top.join("ran");
        let filter = format!("sh -c 'touch {}; cat'", ran.display());
        let sub = top.join("sub");
        fs::create_dir(&sub).expect("a folder");
        let there = |args: &[&str]| git(&[&["-C", "sub"], args].concat());
        there(&["init", "-q"]);
        for name in [&top, &sub] {
            fs::write(name.join(".gitattributes"), "*.rs filter=made-up\n").expect("a file");
        }
        fs::write(sub.join("s.rs"), "one\n").expect("a file");
        there(&["add", "."]);
        there(&["commit", "-qm", "one"]);
        git(&["add", "."]);
        git(&["commit", "-qm", "sub"]);
        there(&["commit", "-q", "--allow-empty", "-m", "two"]);
        for (set, value) in [("filter.made-up.clean", filter.as_str()), ("diff.submodule", "diff")] {
            git(&["config", set, value]);
            there(&["config", set, value]);
        }
        fs::write(sub.join("s.rs"), "two\n").expect("an edit");
        fs::write(top.join("new.rs"), "one\nthree\n").expect("an edit");
        assert!(matches!(local("new.rs"), Read::Diff { added: 1, .. }));
        assert!(matches!(local("sub"), Read::Diff { .. }), "{:?}", local("sub"));
        assert!(!ran.exists(), "a filter ran");
    }

    /// A diff read without its changes of white space: fewer lines, and the whole beside them; with no
    /// other change, the file. None hidden: the diff alone.
    #[test]
    fn a_diff_leaves_out_white_space_and_keeps_the_whole() {
        let dir = dir();
        let top = dir.0.canonicalize().expect("its path");
        let git = |args: &[&str]| {
            let mut git = std::process::Command::new("git");
            git.args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).current_dir(&top);
            git.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
            assert!(git.status().is_ok_and(|s| s.success()), "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        let write = |name: &str, text: &str| fs::write(top.join(name), text).expect("a file");
        for name in ["both.rs", "space.rs", "words.rs"] {
            write(name, "one\ntwo\nthree\n");
        }
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "one"]);
        write("both.rs", "one\n    two\n3\n");
        write("space.rs", "one\n    two\nthree\n");
        write("words.rs", "one\n2\nthree\n");
        let roots = vec![top.to_string_lossy().into_owned()];
        let read = |name: &str| {
            let path = format!("{}/{name}", roots[0]);
            match read_diff(&path, &roots, true) {
                (all, Some(Loaded::Diff(patch, marks))) => {
                    without_space(read_diff(&path, &roots, false), all, patch, marks)
                }
                read => panic!("{:?}", read.0),
            }
        };
        let (few, both) = read("both.rs");
        assert!(matches!(few, Read::Diff { added: 1, removed: 1, .. }), "{few:?}");
        let Some(Loaded::Spaceless(Some(less), whole)) = both else { panic!("its white space hidden") };
        assert!(matches!(*less, Loaded::Diff(..)) && (whole.1.added, whole.1.removed) == (2, 2));
        // An added line reads as unchanged there: a comment on it is found in either.
        let Loaded::Diff(few, _) = *less else { panic!("a diff") };
        // An added line reads as unchanged there: found in either by its number, never another like it.
        let on = |quote: &str, line, patch: &review::Patch| {
            quoted_at(&[quote.to_string()], [line, line], patch, &diff_texts(&patch.rows)).is_some()
        };
        assert!(on("+    two", 2, &few) && on("     two", 2, &whole.1) && !on("+    two", 3, &few));
        assert!(on("-two", 2, &whole.1) && !on("-two", 2, &few), "a line left out");
        let twice = ["-two".to_string(), "-two".into(), "+    two".into()];
        let texts = diff_texts(&whole.1.rows);
        assert_eq!(quoted_at(&twice, [2, 2], &whole.1, &texts), None, "quoted twice, there once");
        let (same, space) = read("space.rs");
        assert!(
            same == Read::NoChange
                && matches!(space, Some(Loaded::Spaceless(Some(file), _)) if matches!(*file, Loaded::Lines(..)))
        );
        assert!(matches!(read("words.rs"), (Read::Diff { added: 1, .. }, Some(Loaded::Diff(..)))));
    }

    /// An agent's checkout asked whether all is committed (`child::git_dirty`): its own filter never runs.
    #[test]
    fn a_checkout_is_asked_what_is_not_committed_with_no_filter_of_its_own() {
        let dir = dir();
        let top = dir.0.canonicalize().expect("its path");
        let git = |args: &[&str]| {
            let mut git = std::process::Command::new("git");
            git.args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).current_dir(&top);
            git.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
            assert!(git.status().is_ok_and(|s| s.success()), "git {args:?}");
        };
        let ran = dir.0.join(".git/ran");
        fs::write(top.join("a.txt"), "one\n").expect("a file");
        fs::write(top.join(".gitattributes"), "a.txt filter=own\n").expect("a file");
        git(&["init", "-q", "-b", "main"]);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "one"]);
        assert!(!crate::child::git_dirty(&top));
        git(&["config", "filter.own.clean", &format!("touch '{}'; cat", ran.display())]);
        git(&["config", "status.showUntrackedFiles", "no"]);
        fs::write(top.join("a.txt"), "two\n").expect("a file");
        assert!(crate::child::git_dirty(&top) && !ran.exists());
        git(&["checkout", "-q", "--", "a.txt"]);
        fs::write(top.join("new.txt"), "").expect("a file");
        assert!(crate::child::git_dirty(&top), "one never added");
        assert!(crate::child::git_dirty(&top.join("none")), "git could not say");
    }

    /// The git of an agent that only reads: a filter or a signature's program never runs, a diff driver is refused.
    #[test]
    fn a_readers_git_runs_no_program_its_repository_names() {
        let dir = dir();
        let top = dir.0.canonicalize().expect("its path");
        let ran = dir.0.join(".git/ran");
        let touch = format!("touch '{}'; cat", ran.display());
        let git = |args: &[&str], reads: bool| {
            let mut git = std::process::Command::new("git");
            git.args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).current_dir(&top);
            git.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
            // The driver's `cat` would wait on a terminal's input, a pager on its keys.
            git.env("GIT_PAGER", "cat").stdin(std::process::Stdio::null());
            if reads {
                crate::child::git_only_reads(&mut git, &top)?;
            }
            Ok::<_, String>(git.status().is_ok_and(|s| s.success()))
        };
        fs::write(top.join("a.txt"), "one\n").expect("a file");
        fs::write(top.join(".gitattributes"), "a.txt filter=own diff=own\n").expect("a file");
        for args in [&["init", "-q"][..], &["add", "."], &["commit", "-q", "-m", "one"]] {
            assert_eq!(git(args, false), Ok(true));
        }
        for key in ["filter.own.clean", "core.fsmonitor", "gpg.program"] {
            assert_eq!(git(&["config", key, &touch], false), Ok(true));
        }
        fs::write(top.join("a.txt"), "two\n").expect("a file");
        for args in [&["status"][..], &["diff"], &["log", "--show-signature"]] {
            assert_eq!(git(args, true), Ok(true), "{args:?}");
        }
        assert!(!ran.exists());
        // A hook the config names, run as `status` writes the index.
        assert_eq!(git(&["config", "hook.own.command", &touch], false), Ok(true));
        assert_eq!(git(&["config", "hook.own.event", "post-index-change"], false), Ok(true));
        assert_eq!(git(&["add", "--refresh", "."], true), Ok(true));
        assert!(!ran.exists());
        // A merge's driver, run to show one again.
        assert_eq!(git(&["config", "--remove-section", "hook.own"], false), Ok(true));
        assert_eq!(git(&["config", "--unset", "filter.own.clean"], false), Ok(true));
        assert_eq!(git(&["config", "core.fsmonitor", "false"], false), Ok(true));
        fs::write(top.join(".gitattributes"), "a.txt merge=own\n").expect("a file");
        assert_eq!(git(&["checkout", "-q", "-b", "side"], false), Ok(true));
        assert_eq!(git(&["commit", "-qam", "two"], false), Ok(true));
        assert_eq!(git(&["checkout", "-q", "-"], false), Ok(true));
        fs::write(top.join("a.txt"), "three\n").expect("a file");
        fs::write(top.join(".gitattributes"), "a.txt merge=own\n").expect("a file");
        assert_eq!(git(&["commit", "-qam", "three"], false), Ok(true));
        assert_eq!(git(&["merge", "-q", "-s", "ours", "-m", "both", "side"], false), Ok(true));
        assert_eq!(git(&["config", "merge.own.driver", &touch], false), Ok(true));
        assert_eq!(git(&["show", "--remerge-diff"], true), Ok(true));
        assert!(!ran.exists());
        assert_eq!(git(&["show", "--remerge-diff"], false), Ok(true));
        assert!(ran.exists(), "it runs where nothing stops it");
        let remote = top.to_string_lossy();
        assert_eq!(git(&["ls-remote", &remote], true), Ok(false), "nothing is fetched");
        for key in ["diff.external", "diff.own.textconv", "diff.own.command"] {
            assert_eq!(git(&["config", key, &touch], false), Ok(true));
            assert!(git(&["diff"], true).unwrap_err().contains(key));
            assert_eq!(git(&["config", "--unset", key], false), Ok(true));
        }
        // Its config is read there alone.
        assert_eq!(git(&["init", "-q", "sub"], false), Ok(true));
        assert_eq!(git(&["-C", "sub", "commit", "-q", "--allow-empty", "-m", "one"], false), Ok(true));
        assert_eq!(git(&["add", "sub"], false), Ok(true));
        assert!(git(&["status"], true).unwrap_err().contains("submodule"));
    }

    /// A function moved to another file, its first line edited: each file's diff says where the other half
    /// is, and an edited line has what it was over it.
    #[test]
    fn a_diff_says_what_only_moved_from_another_file() {
        let dir = dir();
        let top = dir.0.canonicalize().expect("its path");
        let git = |args: &[&str]| {
            let mut git = std::process::Command::new("git");
            git.args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).current_dir(&top);
            git.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
            assert!(git.status().is_ok_and(|s| s.success()), "git {args:?}");
        };
        let write = |name: &str, text: &str| fs::write(top.join(name), text).expect("a file");
        let moved_text = "fn shorten(label: &str, most: usize) -> String {
    let mut words: Vec<&str> = label.split(' ').collect();
    while words.join(\" \").len() > most && words.pop().is_some() {}
    words.join(\" \")
}
";
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "diff.noprefix", "true"]);
        write("from.rs", &format!("fn one() {{}}\n\n{moved_text}\nfn two() {{}}\n"));
        write("to.rs", "fn three() {}\n");
        write("other.txt", "one\n");
        write(".gitattributes", "other.txt filter=own\n");
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "one"]);
        // A filter the repository names, on a file not opened: never run.
        let ran = top.join("ran");
        git(&["config", "filter.own.clean", &format!("touch '{}'; cat", ran.display())]);
        write("other.txt", "two\n");
        write("from.rs", "fn one() {}\n\nfn two() {}\n");
        write("to.rs", &format!("fn three() {{}}\n\npub {moved_text}"));
        let roots = vec![top.to_string_lossy().into_owned()];
        let read = |name: &str| match read_diff(&format!("{}/{name}", roots[0]), &roots, true) {
            (Read::Diff { moved, .. }, Some(Loaded::Diff(patch, _))) => (moved, patch),
            (read, _) => panic!("{read:?}"),
        };
        let (moved, patch) = read("to.rs");
        let [half] = &moved[..] else { panic!("one half: {moved:?}") };
        assert_eq!((half.away, half.lines, half.edited, half.name.as_deref()), (false, 5, 1, Some("shorten")));
        assert_eq!(half.file, Some(format!("{}/from.rs", roots[0])));
        assert_eq!(
            (moved_label(half), moved_row(half)),
            (
                format!("moved from {}/from.rs ↗", top.file_name().unwrap().to_string_lossy()),
                "▸ 5 lines, shorten, 1 edited".into(),
            )
        );
        assert!(patch.rows.iter().any(moves::stood));
        assert_eq!((patch.added, patch.removed), (6, 0), "git's own counts");
        let (moved, patch) = read("from.rs");
        assert_eq!(moved.iter().map(|half| (half.away, half.lines)).collect::<Vec<_>>(), [(true, 5)]);
        assert!(!patch.rows.iter().any(moves::stood));
        assert!(!ran.exists(), "the repository's filter ran");
        // The file it left is removed: its diff is still there to go to.
        fs::remove_file(top.join("from.rs")).expect("removed");
        let (moved, patch) = read("from.rs");
        assert_eq!((patch.gone, moved.len()), (true, 1));
        let never = read_diff(&format!("{}/never.rs", roots[0]), &roots, true);
        assert!(matches!(never, (Read::Missing, None)));
        // White space hidden: code only indented anew in another file took nothing from there.
        let inner: String = moved_text.lines().map(|line| format!("    {line}\n")).collect();
        write("to.rs", &format!("fn three() {{}}\n{moved_text}"));
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "two"]);
        write("from.rs", moved_text);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "three"]);
        fs::remove_file(top.join("from.rs")).expect("removed");
        write("to.rs", &format!("fn three() {{}}\n{inner}"));
        let (said, loaded) = read_diff(&format!("{}/from.rs", roots[0]), &roots, false);
        let Some(Loaded::Diff(patch, _)) = loaded else { panic!("{said:?}") };
        assert_eq!((patch.removed, patch.moved), (5, vec![]));
        // A rename not committed reads as one file gone and one new, as each one's own diff does: both say it.
        git(&["reset", "-q", "--hard"]);
        git(&["mv", "from.rs", "named.rs"]);
        for (name, away, other) in [("from.rs", true, "named.rs"), ("named.rs", false, "from.rs")] {
            let (moved, _) = read(name);
            let [half] = &moved[..] else { panic!("one half of {name}: {moved:?}") };
            assert_eq!((half.away, half.file.clone()), (away, Some(format!("{}/{other}", roots[0]))));
        }
    }

    /// A comment over an edited moved line quotes the file's own lines: found with the move said or not.
    /// A comment kept on the first two lines of a made-up diff.
    fn written() -> DiffComment {
        DiffComment {
            id: 1,
            space: ottospace_core::model::spaces::Owner::Home,
            path: "/w/a.rs".into(),
            shown: "a.rs".into(),
            diff: true,
            base: None,
            compared: None,
            rows: [0, 2],
            said: vec!["why?".into()],
            sent: 0,
            agents: vec![],
            asked: None,
            to: Default::default(),
            folded: false,
            quote: vec!["+/// Made up.".into(), "+pub fn a() {".into()],
            lines: Some([1, 2]),
            outdated: false,
            tour: false,
            github: None,
            spot: None,
            spots: Vec::new(),
        }
    }

    #[test]
    fn a_comment_over_an_edited_moved_line_stays_on_it() {
        let plain = review::parse("@@ -0,0 +1,3 @@\n+/// Made up.\n+pub fn a() {\n+}\n").whole();
        let mut said = plain.clone();
        let was = review::Row::Line { sign: Sign::Removed, old: None, new: None, text: "fn a() {".into() };
        said.rows.insert(1, was);
        let mut c = written();
        let at = |c: &DiffComment, patch: &review::Patch| comment_at(c, &diff_texts(&patch.rows), Some(patch));
        assert_eq!((at(&c, &said), at(&c, &plain)), (Some([0, 2]), Some([0, 1])));
        // On what the line was, alone: there while it is.
        (c.quote, c.rows, c.lines) = (vec!["-fn a() {".into()], [1, 1], None);
        assert_eq!((at(&c, &said), at(&c, &plain)), (Some([1, 1]), None));
    }

    /// On a whole stack a pull request's comment is on its own line of it, never one that has its number or reads the same.
    #[test]
    fn a_pull_requests_comment_is_on_its_own_line_of_the_whole_stack() {
        let layer = |number: u32, patch: &str| Layer {
            number: Some(number),
            patch: review::parse(patch),
            path: "a.rs".into(),
            head: Some(number.to_string()),
        };
        // a } b c › x a } y } b c › x a } y b c: #2 takes the second brace, and `c`.
        let layers = vec![
            layer(1, "@@ -0,0 +1 @@\n+x\n@@ -2,0 +4,2 @@\n+y\n+}\n"),
            layer(2, "@@ -5 +4,0 @@\n-}\n@@ -7 +5,0 @@\n-c\n"),
        ];
        let whole = review::parse("@@ -1,4 +1,5 @@\n+x\n a\n }\n+y\n b\n-c\n");
        let whole = review::Patch { head: Some("2".into()), layers, ..whole };
        let at = |number: u32, head: &str, line: (Side, u32), quote: &str| {
            let of = ottospace_core::model::pr_comments::Of {
                root: "/w".into(),
                slug: "o/app".into(),
                number,
                head: head.into(),
            };
            let lines = Some([line; 2]);
            let spot = ottospace_core::model::pr_post::Spot { of, path: "a.rs".into(), lines, text: None };
            let c = DiffComment { to: Audience::Pr, quote: vec![quote.into()], spot: Some(spot), ..written() };
            comment_at(&c, &diff_texts(&whole.rows), Some(&whole))
        };
        assert_eq!(at(2, "2", (Side::Left, 7), "-c"), Some([6, 6]));
        assert_eq!(at(1, "1", (Side::Right, 3), " }"), Some([3, 3]));
        assert_eq!(at(1, "1", (Side::Right, 5), " }"), None, "gone from the whole, though another reads the same");
        assert_eq!(at(1, "0", (Side::Right, 9), "+y"), Some([4, 4]), "pushed to since: by what it quotes");
    }

    #[test]
    fn an_armed_routines_diff_is_from_its_kept_copy_alone() {
        let dir = dir();
        let kept = dir.0.join("kept");
        fs::create_dir_all(&kept).expect("a folder");
        let file = dir.0.join("ci.md");
        let path = file.to_string_lossy().into_owned();
        let (armed, edited) = ("Check CI.\nReport.\n", "Check CI twice.\nReport.\n");
        let hash = ottospace_routines::hash(armed);
        let base = review::Base { base: review::ARMED.into(), from: Some(hash.clone()), ..Default::default() };
        let read = || read_armed_diff(&path, &base, Some(kept.clone()), true).0;
        fs::write(&file, edited).expect("an edit");
        assert_eq!(read(), Read::Missing, "no copy");
        fs::write(kept.join(format!("{hash}.md")), armed).expect("a copy");
        assert!(matches!(read(), Read::Diff { rows: 3, added: 1, removed: 1, .. }));
        fs::write(&file, armed).expect("put back");
        assert_eq!(read(), Read::NoChange);
        // A copy something else wrote is not what the user armed.
        fs::write(kept.join(format!("{hash}.md")), edited).expect("a forged copy");
        assert_eq!(read(), Read::Missing, "its hash is another's");
        // A copy there but git with no file to read: a failure, never "no copy".
        fs::write(kept.join(format!("{hash}.md")), armed).expect("a copy");
        fs::remove_file(&file).expect("gone");
        assert_eq!(read(), Read::Unreadable);
    }

    /// The files of a change share one read of it whole; another commit is another change.
    #[test]
    fn a_changes_files_share_its_moved_code() {
        let dir = dir();
        let top = dir.0.canonicalize().expect("its path");
        let git = |args: &[&str]| {
            let mut git = std::process::Command::new("git");
            git.args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).current_dir(&top);
            git.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
            assert!(git.status().is_ok_and(|s| s.success()), "git {args:?}");
        };
        let write = |name: &str, text: &str| fs::write(top.join(name), text).expect("a file");
        let block = "fn made_up(seats: u32) -> u32 {\n    let sold = seats / 2;\n    let held_back = sold / 3;\n    seats - sold - held_back\n}\n";
        git(&["init", "-q", "-b", "main"]);
        write("from.rs", &format!("fn one() {{}}\n{block}"));
        write("to.rs", "fn two() {}\n");
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "one"]);
        git(&["checkout", "-q", "-b", "feature"]);
        write("from.rs", "fn one() {}\n");
        write("to.rs", &format!("fn two() {{}}\n{block}"));
        git(&["commit", "-q", "-a", "-m", "moved"]);
        let root = top.to_string_lossy().into_owned();
        let base = review::Base { root: root.clone(), base: "main".into(), from: None, ..Default::default() };
        let whole = Whole::default();
        let of = |name: &str| Reads {
            path: format!("{root}/{name}"),
            base: base.clone(),
            seen: String::new(),
            spaceless: false,
        };
        let moved = |name: &str| match read_rail(&of(name), std::slice::from_ref(&root), &whole) {
            (Read::Diff { moved, .. }, _) => moved.iter().map(|half| (half.away, half.lines)).collect::<Vec<_>>(),
            (read, _) => panic!("{read:?}"),
        };
        let kept = || whole.0.lock().unwrap().values().map(|kept| kept.lock().unwrap().clone()).collect::<Vec<_>>();
        assert_eq!(moved("to.rs"), [(false, 5)]);
        let [Some(Some(first))] = &kept()[..] else { panic!("one change") };
        assert_eq!(moved("from.rs"), [(true, 5)]);
        assert!(matches!(&kept()[..], [Some(Some(now))] if Arc::ptr_eq(first, now)), "read once");
        write("from.rs", &format!("fn one() {{}}\n{block}"));
        git(&["commit", "-q", "-a", "-m", "back"]);
        assert_eq!(moved("to.rs"), []);
        assert_eq!(kept().len(), 2);
        // git failed: not kept, the next file asks again.
        assert!(whole.moves(&root, &["no-such"], true).is_none());
        assert_eq!(kept().iter().filter(|kept| kept.is_none()).count(), 1);
    }

    #[test]
    fn a_base_diff_reads_a_rename_as_one_and_a_removed_file() {
        let dir = dir();
        let top = dir.0.canonicalize().expect("resolved");
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(&top)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .status()
                .is_ok_and(|s| s.success());
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        let lines: String = (1..=30).map(|n| format!("made-up {n}\n")).collect();
        fs::write(top.join("old.rs"), &lines).expect("a file");
        fs::write(top.join("gone.rs"), "a\nb\n").expect("a file");
        fs::create_dir_all(top.join("main")).expect("a folder named as the base");
        fs::write(top.join("main/x"), "x\n").expect("a file");
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "one"]);
        git(&["checkout", "-q", "-b", "feature"]);
        git(&["mv", "old.rs", "new.rs"]);
        fs::write(top.join("new.rs"), lines.replace("made-up 7\n", "made-up seven\n")).expect("an edit");
        git(&["rm", "-q", "gone.rs"]);
        git(&["commit", "-qam", "two"]);
        let root = top.to_string_lossy().into_owned();
        let roots = vec![root.clone()];
        let base = |from: Option<&str>| review::Base {
            root: root.clone(),
            base: "main".into(),
            from: from.map(String::from),

            ..Default::default()
        };
        let counts = |read: Read| match read {
            Read::Diff { added, removed, .. } => Some((added, removed)),
            _ => None,
        };
        let renamed = read_base_diff(&format!("{root}/new.rs"), &base(Some("old.rs")), &roots, true).0;
        assert_eq!(counts(renamed), Some((1, 1)));
        let gone = read_base_diff(&format!("{root}/gone.rs"), &base(None), &roots, true).0;
        assert_eq!(counts(gone), Some((0, 2)));
        assert_eq!(
            read_base_diff(&format!("{root}/gone.rs"), &base(None), &[], true).0,
            Read::Unreadable,
            "not listed"
        );
        // Another pull request's commit, not checked out: its file's change all the same.
        let out = std::process::Command::new("git").args(["rev-parse", "HEAD"]).current_dir(&top).output();
        let feature = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        // The rows are of the commit checked out as they were read.
        let read = base_patch(&format!("{root}/gone.rs"), &base(None), &roots).ok().flatten();
        assert_eq!(read.and_then(|patch| patch.head), Some(feature.clone()));
        git(&["checkout", "-q", "main"]);
        let other = review::Base { head: Some(feature.clone()), ..base(Some("old.rs")) };
        assert_eq!(counts(read_base_diff(&format!("{root}/new.rs"), &other, &roots, true).0), Some((1, 1)));
        // The repository's first commit: all of each file is new.
        let out = std::process::Command::new("git").args(["rev-parse", "main"]).current_dir(&top).output();
        let first = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).ok();
        let first = review::Base { base: review::EMPTY_TREE.into(), head: first, ..base(None) };
        assert_eq!(counts(read_base_diff(&format!("{root}/gone.rs"), &first, &roots, true).0), Some((2, 0)));
        let named = review::Base { head: Some("feature".into()), ..base(None) };
        assert_eq!(read_base_diff(&format!("{root}/gone.rs"), &named, &roots, true).0, Read::Unreadable, "an id only");
        git(&["checkout", "-q", "feature"]);
        // Staged and unstaged apart: a file removed since, a rename staged as it was, a file staged
        // and changed again.
        fs::remove_file(top.join("new.rs")).expect("a removal");
        git(&["mv", "main/x", "main/y"]);
        let at = |name: &'static str| move |from: Option<&str>| review::Base { base: name.into(), ..base(from) };
        let (staged, unstaged) = (at(review::STAGED), at(review::UNSTAGED));
        let read = |path: &str, base: review::Base| read_base_diff(&format!("{root}/{path}"), &base, &roots, true).0;
        assert_eq!(counts(read("new.rs", unstaged(None))), Some((0, 30)));
        assert_eq!(read("new.rs", staged(None)), Read::NoChange, "nothing of it staged");
        assert_eq!(read("main/y", staged(Some("main/x"))), Read::NoChange);
        assert_eq!(counts(read("main/y", staged(None))), Some((1, 0)));
        fs::write(top.join("c.rs"), "a\n").expect("a file");
        git(&["add", "c.rs"]);
        git(&["commit", "-q", "-m", "three", "c.rs"]);
        fs::write(top.join("c.rs"), "a\nstaged\n").expect("an edit");
        git(&["add", "c.rs"]);
        fs::write(top.join("c.rs"), "b\nstaged\n").expect("an edit");
        assert_eq!(counts(read("c.rs", staged(None))), Some((1, 0)), "the index's line alone");
        assert_eq!(counts(read("c.rs", unstaged(None))), Some((1, 1)), "the working tree's alone");
        // No line changed (its mode alone staged): the file as the index has it, not the working tree.
        fs::write(top.join("d.rs"), "d\n").expect("a file");
        git(&["add", "d.rs"]);
        git(&["commit", "-q", "-m", "four", "d.rs"]);
        fs::set_permissions(top.join("d.rs"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).expect("a mode");
        git(&["add", "d.rs"]);
        fs::write(top.join("d.rs"), "unstaged\n").expect("an edit");
        let shown = |base: review::Base| match read_base_diff(&format!("{root}/d.rs"), &base, &roots, true) {
            (Read::NoChange, Some(Loaded::Lines(lines, ..))) => Some(lines),
            _ => None,
        };
        assert_eq!(shown(staged(None)), Some(vec!["d".to_string()]));
        assert_eq!(shown(unstaged(None)), None, "a line changed");
        // `git add` moves an open diff's stamp, the file unchanged: it is read again.
        let before = diff_stamp(&format!("{root}/c.rs"));
        git(&["add", "c.rs"]);
        assert_ne!(diff_stamp(&format!("{root}/c.rs")), before);
    }
}
