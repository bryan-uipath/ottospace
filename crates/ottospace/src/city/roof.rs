//! A near file's roof is a page of its code, small: its lines as bars in their syntax's colours, an
//! edit's green and red, drawn in the picture (`Scene::open`); here, its sections' names over them.
use super::*;
use ottospace_core::model::city::Hunk;
use ottospace_core::{
    diff::Sign,
    review::{self, Row},
    viewer::Lines,
};
use std::{io::Read, os::unix::fs::OpenOptionsExt};

pub(super) struct Roof {
    /// Its box in the newest plan drawn: an edit makes a new plan, the roof stays (`Roof::block`).
    on: RefCell<(std::sync::Weak<Atlas>, Option<usize>)>,
    /// Whether it is on show, and the camera that was found from.
    visible: std::cell::Cell<Option<(Camera, bool)>>,
    /// The camera turned to face it once.
    faced: bool,
    pub(super) path: String,
    revisions: Option<(String, String)>,
    requested: Instant,
    /// A read of it is on its way; its file may have changed since the last was asked for.
    reading: bool,
    stale: bool,
    base: Option<review::Base>,
    parts: Vec<Part>,
    page: Page,
    pub(super) selected: Option<Lines>,
}

/// What was read of a file: its sections (none: it does not parse), its edits, its page, and the
/// commits its edits are between (none: some are not committed).
struct Found {
    sections: Option<Vec<Part>>,
    edits: Vec<Part>,
    page: Page,
    revisions: Option<(String, String)>,
}

/// What is under a point of a roof: a section's lines, or an edit's and its hunk (none: not committed).
pub(super) enum Spot {
    Section(Lines),
    Edit(Lines, Option<Hunk>),
}

/// Why a roof is looked at: chosen (⌥-click), or the zoom goes over it or stopped there. Only a zoom
/// under way never turns the camera.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Look {
    Chosen,
    Passing,
    Stopped,
}

struct Part {
    /// A section's kind and name; an edit's is empty.
    label: String,
    color: theme::Token,
    depth: usize,
    start: usize,
    end: usize,
    hunk: Option<u32>,
}

impl Part {
    fn lines(&self) -> Lines {
        Lines { first: self.start as u32 + 1, last: self.end as u32 }
    }
}

fn scopes(id: &str, text: &str) -> Option<Vec<Part>> {
    let lang = ottospace_core::viewer::lang_of(id)?;
    let until = crate::syntax::deadline(Duration::from_millis(100));
    let (tree, until) = crate::syntax::parse_with_deadline(lang, text, until)?;
    if tree.root_node().has_error() {
        return None;
    }
    let mut cursor = tree.walk();
    let mut parts = Vec::new();
    let mut stack = Vec::new();
    'nodes: loop {
        if Instant::now() >= until || parts.len() >= 256 {
            break;
        }
        let n = cursor.node();
        while stack.last().is_some_and(|end| *end <= n.start_byte()) {
            stack.pop();
        }
        let kind = match n.kind() {
            "struct_item"
            | "enum_item"
            | "type_item"
            | "class_definition"
            | "class_declaration"
            | "trait_item"
            | "interface_declaration"
            | "type_alias_declaration"
            | "type_spec" => Some(("type", theme::VISUAL)),
            "impl_item" => Some(("impl", theme::VISUAL)),
            "function_item"
            | "function_definition"
            | "function_declaration"
            | "method_declaration"
            | "method_definition"
            | "arrow_function" => Some(("fn", theme::PRIMARY)),
            _ => None,
        };
        if let Some((kind, color)) = kind {
            let name = ["name", "type"]
                .into_iter()
                .find_map(|f| n.child_by_field_name(f))
                .or_else(|| (n.kind() == "arrow_function").then(|| n.parent()?.child_by_field_name("name")).flatten())
                .and_then(|v| text.get(v.byte_range()))
                .filter(|s| s.len() <= 48 && !s.contains(char::is_control));
            let label = name.map_or_else(|| kind.to_string(), |name| format!("{kind} {name}"));
            parts.push(Part {
                label,
                color,
                depth: stack.len(),
                start: n.start_position().row,
                end: n.end_position().row + 1,
                hunk: None,
            });
            stack.push(n.end_byte());
        }
        if stack.len() < 6 && cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                break 'nodes;
            }
        }
    }
    Some(parts)
}

/// The runs of lines a change adds and removes, and each line removed with the one it was before.
fn edits(patch: review::Patch, lines: usize) -> (Vec<Part>, Vec<(usize, String)>) {
    let (mut parts, mut gone) = (Vec::new(), Vec::new());
    // Which change it is, by its place among them (`Patch::hunks`).
    let (mut hunk, mut pos) = (0u32, 0);
    let mut editing = false;
    let mut changes = 0u32;
    for row in &patch.rows {
        match row {
            Row::Hunk { new, .. } => {
                pos = new.saturating_sub(1) as usize;
                editing = false;
            }
            Row::Line { sign: Sign::Context, new, .. } => {
                pos = new.unwrap_or_default() as usize;
                editing = false;
            }
            Row::Line { sign, new, text, .. } => {
                let added = *sign == Sign::Added;
                let color = if added { theme::PICK } else { theme::ERROR };
                let line = pos.min(lines - 1);
                if !added {
                    gone.push((pos, text.clone()));
                }
                if !editing {
                    (hunk, changes) = (changes, changes + 1);
                }
                if editing
                    && let Some(Part { color: last, end, .. }) = parts.last_mut()
                    && *last == color
                {
                    *end = line + 1;
                } else {
                    if parts.len() >= 128 {
                        break;
                    }
                    parts.push(Part {
                        label: String::new(),
                        color,
                        depth: 0,
                        start: line,
                        end: line + 1,
                        hunk: Some(hunk),
                    });
                }
                editing = true;
                if let Some(n) = new {
                    pos = *n as usize
                }
            }
        }
    }
    (parts, gone)
}

/// The file `rel` as it is now, with its edits since `base` (the reviewed change), else since the
/// last commit.
fn read(dir: &str, rel: &str, base: Option<review::Base>, roots: &[String]) -> Option<Found> {
    let top = crate::explorer_pane::listed_top(dir, roots)?;
    if !rel.split('/').all(ottospace_core::explorer::listable) {
        return None;
    }
    let f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
        .open(top.join(rel))
        .ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    f.take(1_000_001).read_to_string(&mut text).ok()?;
    if text.len() > 1_000_000 || text.contains('\0') {
        return None;
    }
    let mut base = base;
    let mut commits = None;
    if let Some(base) = &mut base {
        let head = head(&top, Instant::now() + TIMEOUT, &|| false).filter(|s| review::commit_id(s))?;
        let name = review::moved_base(&base.base, &head);
        if !review::ref_name(&name) && base.base != review::LAST_COMMIT {
            return None;
        }
        let mut git = crate::child::git_read(&top);
        git.env("GIT_NO_LAZY_FETCH", "1").args(["merge-base", &name, &head]);
        let said = crate::child::run(git, TIMEOUT, 256).ok()?;
        let ancestor = said.out.trim();
        if !said.ok || !review::commit_id(ancestor) {
            return None;
        }
        base.base = ancestor.to_string();
        base.head = Some(head.clone());
        // Its edits are the review's only while it is as committed.
        let clean = crate::viewer::revision_text(top.to_str()?, base, rel).is_some_and(|at_head| at_head == text);
        commits = Some((base.base.clone(), clean.then_some(head)));
    }
    let lines = text.lines().count().max(1);
    let from = base.as_ref().and_then(|b| b.from.as_deref());
    let from = from.filter(|s| s.split('/').all(ottospace_core::explorer::listable));
    let rels: Vec<_> = from.into_iter().chain([rel]).collect();
    let between = match &commits {
        Some((ancestor, head)) => ["-M", ancestor.as_str()].into_iter().chain(head.as_deref()).collect(),
        None => vec!["HEAD"],
    };
    let show = crate::viewer::Show { space: true, whole: false };
    let patch = crate::viewer::git_patch(top.to_str()?, &between, &rels, show);
    let (edits, gone) = patch.map(|patch| edits(patch, lines)).unwrap_or_default();
    let sections = scopes(rel, &text);
    let page = Page::new(rel, &text, sections.as_deref().unwrap_or_default(), &edits, gone);
    Some(Found { sections, edits, page, revisions: commits.and_then(|(ancestor, head)| Some((ancestor, head?))) })
}

impl Workspace {
    pub(crate) fn inspecting_city(&self, floor: Floor) -> bool {
        // Keep shortcuts off the district a breadcrumb framed, until the camera moves.
        let at = self.at_of(floor);
        if self.city_crumb.get() == Some((at, self.model.city_view(at))) {
            return true;
        }
        let drawn = self.city_drawn.borrow();
        drawn.places.get(&floor).is_some_and(|p| {
            p.roof.as_ref().zip(drawn.picture(p)).is_some_and(|(roof, made)| roof.whole(made, p.bounds))
        })
    }

    pub(super) fn city_tile(&self, floor: Floor, p: Point<Pixels>) -> Option<Spot> {
        let drawn = self.city_drawn.borrow();
        let place = drawn.places.get(&floor)?;
        let roof = place.roof.as_ref()?;
        if Some(drawn.under(floor, p, self.home.borrow().hints_at(floor))?) != roof.block(drawn.picture(place)?) {
            return None;
        }
        let tile = place.tiles.iter().rev().find(|t| t.contains(p))?;
        let Some(row) = tile.hunk else { return Some(Spot::Section(tile.lines)) };
        let hunk = roof.revisions.clone().map(|(base, head)| Hunk { row, base, head });
        Some(Spot::Edit(tile.lines, hunk))
    }

    pub(super) fn inspect_roof(
        &mut self,
        floor: Floor,
        position: Point<Pixels>,
        window: &Window,
        look: Look,
        cx: &mut Context<Self>,
    ) {
        let at = self.at_of(floor);
        let from = self.eased_view(at, self.model.city_view(at));
        let mut drawn = self.city_drawn.borrow_mut();
        let Some(block) = drawn.under(floor, position, self.home.borrow().hints_at(floor)) else { return };
        let Some(place) = drawn.places.get(&floor) else { return };
        let Some(made) = drawn.picture(place) else { return };
        let Some(target) = made.scene.blocks[block].place.and_then(|i| made.plan.places.get(i)) else { return };
        let id = target.id.clone();
        let path = id.trim_end_matches('/').to_owned();
        let near = !made.key.view().is_whole();
        let height = f32::from(place.bounds.size.height);
        let shown = Some(made.scene.nearness(block, height)).filter(|shown| *shown > 0. && near && !target.group);
        let same = place.roof.as_ref().filter(|r| r.path == path);
        let faced = same.is_some_and(|r| r.faced);
        let explicit = look == Look::Chosen;
        let frame = explicit || (look == Look::Stopped && shown.is_some_and(|t| t >= 1.) && !faced);
        let view = if frame { made.scene.folder_view(&made.plan, &id, from) } else { None };
        if !target.group && (explicit || shown.is_some()) {
            let base = self.model.city_base(at, &path);
            // Its parts stay while they are read again.
            let fresh = same.is_some_and(|r| r.base == base && r.requested.elapsed() < Duration::from_secs(5));
            let known = same.is_some();
            if let Some(place) = drawn.places.get_mut(&floor) {
                let roof = if known { place.roof.take() } else { None };
                let roof = place.roof.insert(roof.unwrap_or_else(|| Roof::new(path)));
                roof.base = base;
                roof.faced = faced || frame;
            }
            drop(drawn);
            if explicit || !fresh {
                self.read_parts(floor, cx);
            }
        } else {
            drop(drawn);
        }
        if let Some(view) = view {
            self.frame_city(at, from, view, window, cx);
        }
    }

    /// Reads the open roofs' files again where one may have changed (its folder is among those just
    /// `read`) or is compared with another commit: one read at a time each, none while it is too far to show.
    pub(super) fn refresh_roofs(&self, floors: &HashSet<Floor>, read: &[String], cx: &mut Context<Self>) {
        for floor in floors {
            let mut drawn = self.city_drawn.borrow_mut();
            let near = drawn.places.get(floor).is_some_and(|p| {
                p.roof.as_ref().zip(drawn.picture(p)).is_some_and(|(roof, made)| roof.shown(made, p.bounds) > 0.)
            });
            let Some(place) = drawn.places.get_mut(floor) else { continue };
            let Some(roof) = place.roof.as_mut() else { continue };
            let base = self.model.city_base(self.at_of(*floor), &roof.path);
            roof.stale |= roof.base != base || place.of.as_ref().is_some_and(|dir| read.contains(dir));
            roof.base = base;
            let due = near && roof.stale && !roof.reading;
            drop(drawn);
            if due {
                self.read_parts(*floor, cx);
            }
        }
    }

    /// Reads the open roof's file. What it showed stays until then.
    fn read_parts(&self, floor: Floor, cx: &mut Context<Self>) {
        let mut drawn = self.city_drawn.borrow_mut();
        let Some(place) = drawn.places.get_mut(&floor) else { return };
        let (Some(roof), Some(dir)) = (place.roof.as_mut(), place.of.clone()) else { return };
        let requested = Instant::now();
        (roof.requested, roof.reading, roof.stale) = (requested, true, false);
        let (id, base, roots) = (roof.path.clone(), roof.base.clone(), self.model.checkout_roots());
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { read(&dir, &id, base, &roots) }).await;
            let _ = this.update(cx, |this, cx| {
                let mut drawn = this.city_drawn.borrow_mut();
                let roof = drawn.places.get_mut(&floor).and_then(|p| p.roof.as_mut());
                if let Some(roof) = roof.filter(|r| r.requested == requested) {
                    roof.take(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn frame_city(&mut self, at: At, from: View, view: View, window: &Window, cx: &mut Context<Self>) {
        self.city_step(at, CameraStep::Frame(view), window, cx);
        self.city_ease_from(at, from);
    }
}

impl Roof {
    fn new(path: String) -> Roof {
        Roof {
            on: Default::default(),
            visible: Default::default(),
            faced: false,
            path,
            revisions: None,
            requested: Instant::now(),
            reading: false,
            stale: false,
            base: None,
            parts: Vec::new(),
            page: Page::default(),
            selected: None,
        }
    }

    /// What was read of its file: nothing (gone, too large) closes its page; one that does not parse
    /// (half an edit) leaves what it showed. The section chosen is followed by its name.
    fn take(&mut self, found: Option<Found>) {
        self.reading = false;
        let Some(found) = found else {
            (self.parts, self.page, self.revisions, self.selected) = (Vec::new(), Page::default(), None, None);
            return;
        };
        if found.sections.is_none() && self.parts.iter().any(|p| p.hunk.is_none()) {
            return;
        }
        let sections = found.sections.unwrap_or_default();
        self.selected = self.selected.and_then(|of| {
            let was = self.parts.iter().find(|p| p.hunk.is_none() && p.lines() == of)?;
            let named = || sections.iter().filter(|p| p.label == was.label).map(Part::lines);
            named().find(|lines| *lines == of).or_else(|| named().next().filter(|_| named().count() == 1))
        });
        self.parts = sections.into_iter().chain(found.edits).collect();
        (self.page, self.revisions) = (found.page, found.revisions);
    }

    /// Its lines, for its place's picture: none read yet.
    pub(super) fn lined(&self) -> Option<(String, Lined)> {
        (!self.page.bars.is_empty()).then(|| (self.path.clone(), Lined(self.page.bars.clone())))
    }

    /// Whether its page shows whole: it answers clicks, and its path is named.
    fn whole(&self, made: &Made, b: Bounds<Pixels>) -> bool {
        !self.page.bars.is_empty() && self.shown(made, b) >= 1. && on_screen(self, made)
    }

    /// Its box in `made`'s picture, found once a plan; none where its file is gone or in a closed folder.
    fn block(&self, made: &Made) -> Option<usize> {
        let mut on = self.on.borrow_mut();
        if on.0.as_ptr() != Arc::as_ptr(&made.plan) {
            *on = (Arc::downgrade(&made.plan), box_of(made, &self.path));
            self.visible.set(None);
        }
        on.1.filter(|i| made.scene.is_shown(*i))
    }

    /// How much its parts show in `made`'s picture: 0 not at all, 1 whole.
    fn shown(&self, made: &Made, b: Bounds<Pixels>) -> f32 {
        self.block(made).map_or(0., |i| made.scene.nearness(i, f32::from(b.size.height)))
    }
}

/// Whether the roof's building is on show and faces the camera, as `paint` draws it.
fn on_screen(roof: &Roof, made: &Made) -> bool {
    let s = &made.scene;
    let Some((camera, i)) = s.camera.zip(roof.block(made)) else { return false };
    let Some((x, y)) = camera.project(s.blocks[i].top()) else { return false };
    // While the camera moves, as last found: once a plan, not each frame.
    let found = roof.visible.get().filter(|(of, _)| made.key.moving || *of == camera).map(|(_, v)| v);
    found.unwrap_or_else(|| {
        let v = s.hit(x, y) == Some(i);
        roof.visible.set(Some((camera, v)));
        v
    })
}

/// The room at each end of a page, a share of it.
const TOP: f32 = 0.03;
/// Where its edits' strips are across it, and where its lines begin and end.
const GUTTER: [f32; 2] = [0.02, 0.045];
const CODE: [f32; 2] = [0.07, 0.97];
/// The most rows drawn: a longer file shows one in so many. The most runs of a row, and lines removed.
const ROWS: usize = 1600;
const RUNS: usize = 12;
const GONE: usize = 1000;

/// A page as laid out: its rows are the file's lines and, before the line each was at, those removed;
/// a section has a row for its name too, all of them a third as long as the code.
struct Page {
    /// Where each line is among the rows; last, how many rows.
    rows: Vec<u32>,
    /// The line each section starts at.
    starts: Vec<usize>,
    bars: Arc<[scene::Bar]>,
}

impl Default for Page {
    fn default() -> Page {
        Page { rows: vec![0, 1], starts: Vec::new(), bars: Arc::new([]) }
    }
}

impl Page {
    fn new(path: &str, text: &str, sections: &[Part], edits: &[Part], mut gone: Vec<(usize, String)>) -> Page {
        gone.truncate(GONE);
        let lines: Vec<&str> = text.lines().collect();
        let marks = crate::syntax::once(crate::viewer::extension(path), text, Duration::from_millis(100));
        let marks = crate::highlight::by_line(text, &marks);
        let mut added = vec![false; lines.len()];
        for edit in edits.iter().filter(|e| e.color == theme::PICK) {
            added.iter_mut().take(edit.end).skip(edit.start).for_each(|line| *line = true);
        }
        // Each row: the line it is at, its text, its colour if an edit's.
        let (red, green) = (Status::Removed.colour(), Status::Added.colour());
        let mut gone = gone.iter().peekable();
        let (mut rows, mut all) = (Vec::with_capacity(lines.len() + 1), Vec::new());
        for at in 0..=lines.len() {
            while let Some((_, text)) = gone.next_if(|(line, _)| *line <= at) {
                all.push((at, text.as_str(), Some(red)));
            }
            rows.push(all.len() as u32);
            if let Some(line) = lines.get(at) {
                all.push((at, line, added[at].then_some(green)));
            }
        }
        // Lines removed at the end are past the last one.
        *rows.last_mut().expect("one a line and one more") = all.len().max(1) as u32;
        if lines.is_empty() {
            rows.push(1);
        }
        let mut page = Page { rows, starts: sections.iter().map(|p| p.start).collect(), bars: Arc::new([]) };
        let edited = all.iter().any(|(.., edit)| edit.is_some());
        let columns = all.iter().map(|(_, text, _)| columns(text)).max().unwrap_or(1).clamp(60, 120) as f32;
        let across = |column: usize| CODE[0] + (CODE[1] - CODE[0]) * (column as f32 / columns).min(1.);
        let step = all.len().div_ceil(ROWS).max(1);
        let mut bars = Vec::new();
        for (n, group) in all.chunks(step).enumerate() {
            // Of the rows one stands for: an edit first, else one with code.
            let of = group.iter().position(|(.., edit)| edit.is_some());
            let of = of.or_else(|| group.iter().position(|(_, text, _)| !text.trim().is_empty())).unwrap_or(0);
            let (at, text, edit) = group[of];
            let row = (n * step) as f32;
            let headed = page.starts.partition_point(|s| *s <= at);
            let tall = page.at(row + group.len() as f32, headed) - page.at(row, headed);
            let top = page.at(row, headed) + tall * 0.12;
            let marks = marks.get(at).filter(|_| edit.is_none()).map_or(&[][..], |marks| marks);
            bars.extend(runs(text, marks).into_iter().take(RUNS).filter(|run| run.0 < columns as usize).map(
                |(from, to, token)| {
                    // Plain words are most of it: quieter than what has a colour.
                    let (own, quiet) = token.map_or((theme::TEXT, 0.45), |token| (crate::highlight::colour(token), 0.));
                    let own = ottospace_core::palette::mix(crate::look::hex(own), 0x12141c, quiet);
                    // Beside an edit, code steps back.
                    let own = if edited { ottospace_core::palette::mix(own, 0x12141c, 0.25) } else { own };
                    let down = [top, top + tall * 0.76];
                    scene::Bar { across: [across(from), across(to)], down, colour: edit.unwrap_or(own) }
                },
            ));
        }
        page.bars = bars.into();
        page
    }

    /// How far down it `row` is (0 to 1), after `headed` of its sections began.
    fn at(&self, row: f32, headed: usize) -> f32 {
        let sections = self.starts.len();
        let names = if sections == 0 { 0. } else { 1. / 3. };
        let rows = self.rows.last().copied().unwrap_or(1).max(1) as f32;
        TOP + (1. - 2. * TOP) * (row / rows + names * headed as f32 / sections.max(1) as f32) / (1. + names)
    }

    /// The same, of a line of the file.
    fn line(&self, line: usize, headed: usize) -> f32 {
        self.at(self.rows.get(line).or(self.rows.last()).copied().unwrap_or(0) as f32, headed)
    }
}

/// How wide a line of code is, a tab four columns.
fn columns(text: &str) -> usize {
    text.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// A line's words as runs of one colour, from and to in columns.
fn runs(text: &str, marks: &[crate::highlight::Mark]) -> Vec<(usize, usize, Option<crate::highlight::Token>)> {
    let mut runs: Vec<(usize, usize, Option<crate::highlight::Token>)> = Vec::new();
    let (mut column, mut next) = (0, 0);
    for (at, c) in text.char_indices() {
        let wide = if c == '\t' { 4 } else { 1 };
        if !c.is_whitespace() {
            while marks.get(next).is_some_and(|(range, _)| range.end <= at) {
                next += 1;
            }
            let token = marks.get(next).filter(|(range, _)| range.contains(&at)).map(|(_, token)| *token);
            // Brackets and dots go with the word they follow.
            let token = token.filter(|token| *token != crate::highlight::Token::Punctuation);
            match runs.last_mut() {
                Some((_, to, last)) if column == *to && *last == token => *to = column + 1,
                _ => runs.push((column, column + 1, token)),
            }
        }
        column += wide;
    }
    runs
}

type Face = [Point<Pixels>; 4];
pub(super) struct Tile {
    face: Face,
    lines: Lines,
    hunk: Option<u32>,
}
impl Tile {
    pub(super) fn contains(&self, p: Point<Pixels>) -> bool {
        let cross = |i: usize| {
            let v = self.face[(i + 1) % 4] - self.face[i];
            let w = p - self.face[i];
            f32::from(v.x) * f32::from(w.y) - f32::from(v.y) * f32::from(w.x)
        };
        (0..4).all(|i| cross(i) >= 0.) || (0..4).all(|i| cross(i) <= 0.)
    }
}

/// For the state (test runs only): how many parts the open roof has and how much they show, 1 only
/// once it answers clicks.
pub(super) fn state(place: &Place, made: &Made) -> Option<serde_json::Value> {
    let roof = place.roof.as_ref()?;
    let shown = if on_screen(roof, made) { roof.shown(made, place.bounds) } else { 0. };
    Some(serde_json::json!({ "parts": roof.parts.len(), "shown": f64::from((shown * 100.).floor()) / 100. }))
}

pub(super) fn paint(
    place: &Place,
    made: &Made,
    window: &mut Window,
    cx: &mut gpui::App,
    shape: &impl Fn(&str, Hsla, f32, &mut Window) -> gpui::ShapedLine,
) -> Vec<Tile> {
    let Some(roof) = &place.roof else { return vec![] };
    let s = &made.scene;
    let b = place.bounds;
    let Some(i) = roof.block(made).filter(|_| roof.whole(made, b)) else { return vec![] };
    let (Some(camera), Some(page)) = (s.camera, s.page(i)) else { return vec![] };
    let top = crate::city_gpu::roof_top(&s.blocks[i]);
    let project = |u: f32, v: f32| {
        let [x, z] = s.on_page(page, u, v);
        let (x, y) = camera.project([x, top, z])?;
        Some(b.origin + point(b.size.width * x, b.size.height * y))
    };
    let face =
        |[l, r]: [f32; 2], [t, d]: [f32; 2]| Some([project(l, t)?, project(r, t)?, project(r, d)?, project(l, d)?]);
    let Some([a, _, _, f]) = face([0., 1.], [0., 1.]) else { return vec![] };
    let tall = ((f - a).magnitude() as f32).max(1.);
    let page = &roof.page;
    let headed = |line: usize| page.starts.partition_point(|s| *s <= line);
    let mut tiles = Vec::new();
    let mut names = Vec::new();
    // The page's sections, then its edits' strips over them; a strip five points tall at least.
    let (least, mut last) = (5. / tall, 0f32);
    let (mut section, mut named) = (0, f32::MIN);
    for part in &roof.parts {
        let (across, [t, d]) = if part.hunk.is_some() {
            let (t, d) = (page.line(part.start, headed(part.start)), page.line(part.end, headed(part.end - 1)));
            let t = t.max(last).min(1. - TOP - least);
            last = d.max(t + least);
            (GUTTER, [t, last])
        } else {
            section += 1;
            let end = page.starts.partition_point(|s| *s < part.end);
            let left = CODE[0] - 0.01 + 0.012 * part.depth as f32;
            ([left, CODE[1] + 0.01], [page.line(part.start, section - 1), page.line(part.end, end)])
        };
        let Some(face) = face(across, [t, d]) else { continue };
        let tile = Tile { face, lines: part.lines(), hunk: part.hunk };
        let over = place.pointer.is_some_and(|p| tile.contains(p));
        let color = Hsla::from(rgb(part.color));
        if part.hunk.is_some() {
            // A thin strip in the room it is clicked in.
            let [a, c, e, f] = tile.face;
            let share = if over { 1. } else { 0.35 };
            fill_face(&[a, a + (c - a) * share, f + (e - f) * share, f], color.opacity(0.85), window);
        } else {
            // Its name where it starts, once there is room under the one before.
            let y = f32::from(face[0].y);
            if y - named > 17. && (d - t) * tall > 9. && part.label.contains(' ') {
                named = y;
                names.push((face[0], part, over));
            }
        }
        tiles.push(tile);
    }
    // The section under the pointer, else the one chosen: a frame round its code, the code left as it is.
    let sections = || tiles.iter().rev().filter(|t| t.hunk.is_none());
    let under = place.pointer.and_then(|p| tiles.iter().rev().find(|t| t.contains(p)));
    let framed = under.filter(|t| t.hunk.is_none()).or_else(|| sections().find(|t| Some(t.lines) == roof.selected));
    if let Some(tile) = framed {
        fill_face(&tile.face, gpui::white().opacity(0.06), window);
        for (i, p) in tile.face.iter().enumerate() {
            let mut path = PathBuilder::stroke(px(1.));
            path.move_to(*p);
            path.line_to(tile.face[(i + 1) % 4]);
            crate::dial::stroke(window, path, gpui::white().opacity(0.5));
        }
    }
    // Names last, each on a pill: what it is in its colour, then its name.
    for (at, part, over) in names {
        let Some((kind, name)) = part.label.split_once(' ') else { continue };
        let kind = shape(kind, Hsla::from(rgb(part.color)), 10., window);
        let name = shape(name, Hsla::from(rgb(theme::TEXT)).opacity(if over { 1. } else { 0.9 }), 10., window);
        let gap = px(5.);
        let size = gpui::size(kind.width + gap + name.width + px(10.), px(15.));
        let pill = Bounds { origin: at + point(px(2.), px(0.)), size };
        if !b.contains(&pill.origin) || !b.contains(&pill.bottom_right()) {
            continue;
        }
        window.paint_quad(gpui::fill(pill, Hsla::from(rgb(theme::BACKGROUND)).opacity(0.86)).corner_radii(px(4.)));
        let (at, next) = (pill.origin + point(px(5.), px(0.)), point(kind.width + gap, px(0.)));
        let _ = kind.paint(at, px(15.), window, cx);
        let _ = name.paint(at + next, px(15.), window, cx);
    }
    tiles
}

impl Workspace {
    /// Read →: its file at the lines chosen, as a double-click there opens it.
    pub(crate) fn read_roof(&mut self, floor: Floor, window: &Window, cx: &mut Context<Self>) {
        let drawn = self.city_drawn.borrow();
        let Some(roof) = drawn.places.get(&floor).and_then(|p| p.roof.as_ref()) else { return };
        let (id, lines) = (roof.path.clone(), roof.selected);
        drop(drawn);
        self.dispatch(Action::CityOpen { at: self.at_of(floor), id, folder: false, lines }, self.input, window, cx);
    }

    pub(super) fn roof_controls(&self, floor: Floor, at: At, cx: &mut Context<Self>) -> Option<AnyElement> {
        let drawn = self.city_drawn.borrow();
        let place = drawn.places.get(&floor)?;
        let roof = place.roof.as_ref()?;
        let made = drawn.picture(place)?;
        if !roof.whole(made, place.bounds) {
            return None;
        }
        let path = roof.path.as_str();
        let file = path.rsplit('/').next()?;
        let selected = roof.selected;
        let mut bar = div()
            .id(SharedString::from(format!("city-crumbs-{floor:?}")))
            .max_w(gpui::relative(1.))
            .overflow_x_scroll()
            .whitespace_nowrap()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .items_center()
            .gap_1()
            .bg(rgb(theme::BACKGROUND))
            .text_color(rgb(theme::TEXT))
            .text_sm()
            .p_1()
            .rounded_md()
            .occlude();
        let button = |label: String| {
            div()
                .px_2()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .text_color(rgb(theme::PRIMARY))
                .hover(|d| d.bg(rgb(theme::VISUAL)))
                .child(SharedString::from(label))
        };
        let folders = path.match_indices('/').map(|(end, _)| {
            let folder = &path[..end];
            (folder.rsplit('/').next().unwrap_or(folder), folder)
        });
        for (label, path) in std::iter::once(("City", "")).chain(folders) {
            let path = path.to_string();
            bar = bar
                .child(button(label.to_string()).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        let from = this.eased_view(at, this.model.city_view(at));
                        let mut drawn = this.city_drawn.borrow_mut();
                        let Some(view) = drawn
                            .places
                            .get(&floor)
                            .and_then(|p| drawn.picture(p))
                            .and_then(|m| m.scene.folder_view(&m.plan, &path, from))
                        else {
                            return;
                        };
                        if let Some(p) = drawn.places.get_mut(&floor) {
                            p.roof = None;
                        }
                        drop(drawn);
                        this.frame_city(at, from, view, window, cx);
                        this.city_crumb.set((!path.is_empty()).then(|| (at, this.model.city_view(at))));
                    }),
                ))
                .child("›");
        }
        bar = bar.child(SharedString::from(file.to_owned()));
        if let Some(lines) = selected {
            bar = bar.child(SharedString::from(format!("  L{}–{}", lines.first, lines.last)));
        }
        let id = match floor {
            Floor::Main => "tab".to_string(),
            Floor::Pane(id) => id.to_string(),
        };
        let read = button("Read →".into()).relative().child(self.controls.mark(format!("city:read:{id}")));
        bar = bar.child(read.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.read_roof(floor, window, cx);
            }),
        ));
        let bar = div().absolute().top(px(10.)).left_0().right_0().flex().justify_center().child(bar);
        Some(bar.into_any_element())
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Down the page: a section's name, its lines, one nested inside it, the next; a removed line has a
    /// row, red, before the line it was at, an added one is green.
    #[test]
    fn a_page_goes_down_as_its_code_does() {
        let text = "impl A {\n    fn go() {\n\tsend(1);\n    }\n}\nfn next() {}";
        let sections = scopes("a.rs", text).unwrap();
        let (edits, gone) = edits(review::parse("@@ -3 +3 @@\n-old();\n+\tsend(1);\n"), 6);
        let page = Page::new("a.rs", text, &sections, &edits, gone);
        assert_eq!((page.rows.as_slice(), page.starts.as_slice()), (&[0, 1, 3, 4, 5, 6, 7][..], &[0, 1, 5][..]));
        assert!(page.line(0, 0) < page.line(1, 1) && page.line(4, 2) < page.line(5, 2));
        assert!((page.line(6, 3) - (1. - TOP)).abs() < 1e-5, "all of it in the page");
        let down: Vec<f32> = page.bars.iter().map(|bar| bar.down[0]).collect();
        assert!(down.is_sorted() && page.bars.iter().all(|b| b.across[0] < b.across[1] && b.across[1] <= CODE[1]));
        let edit = |of: Status| page.bars.iter().position(|bar| bar.colour == of.colour()).unwrap();
        assert!(edit(Status::Removed) < edit(Status::Added));
        // A long file: one row in so many, no more bars.
        let long = "let a = f(b, \"c\", 1);\n".repeat(50_000);
        assert!(Page::new("a.rs", &long, &[], &[], Vec::new()).bars.len() <= ROWS * RUNS);
        assert_eq!(Page::new("a.rs", "", &[], &[], Vec::new()).bars.len(), 0);
    }

    /// A file read again after an edit: its new parts; half an edit, which does not parse, keeps the
    /// old ones; a section chosen is followed by its name.
    #[test]
    fn an_edit_keeps_the_roof_open() {
        let mut roof = Roof::new("a.rs".into());
        let mut take = |text: Option<&str>| {
            roof.take(text.map(|text| Found {
                sections: scopes("a.rs", text),
                edits: Vec::new(),
                page: Page::new("a.rs", text, &[], &[], Vec::new()),
                revisions: None,
            }));
            // The first read's second section chosen.
            if roof.selected.is_none() && roof.parts.len() == 2 {
                roof.selected = Some(roof.parts[1].lines());
            }
            (roof.parts.len(), roof.page.rows.len() - 1, roof.selected.map(|l| l.first))
        };
        assert_eq!(take(Some("fn a() {}\nfn b() {}")), (2, 2, Some(2)));
        assert_eq!(take(Some("fn a() {}\nfn b( {")), (2, 2, Some(2)));
        assert_eq!(take(Some("fn a() {}\nfn c() {}\nfn b() {}")), (3, 3, Some(3)), "followed, not its lines");
        assert_eq!(take(Some("const A: u8 = 1;")), (0, 1, None), "parsed, no section left");
        assert_eq!(take(Some("fn a() {}")), (1, 1, None));
        assert_eq!(take(None).0, 0, "its file gone");
    }

    /// A roof is read as the camera goes over it: a filter the repository's config names never runs.
    #[test]
    fn a_roofs_edits_run_no_filter_of_the_repository() {
        let dir = std::env::temp_dir().join(format!("ottospace-roof-filter-{}", std::process::id()));
        struct Gone(std::path::PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _gone = Gone(dir.clone());
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| {
            let mut git = std::process::Command::new("git");
            git.arg("-C").arg(&dir).args(["-c", "user.name=a", "-c", "user.email=a@b.c"]).args(args);
            git.env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .stdout(std::process::Stdio::null());
            assert!(git.status().unwrap().success(), "git {args:?}");
        };
        std::fs::write(dir.join("a.rs"), "fn a() {}\n").unwrap();
        std::fs::write(dir.join(".gitattributes"), "* filter=evil\n").unwrap();
        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["commit", "-qm", "x"]);
        let ran = dir.join("ran");
        git(&["config", "filter.evil.clean", &format!("touch '{}'; cat", ran.display())]);
        std::fs::write(dir.join("a.rs"), "fn a() {}\nfn b() {}\n").unwrap();
        git(&["diff", "HEAD"]);
        assert!(ran.exists(), "git ran no filter: the test proves nothing");
        std::fs::remove_file(&ran).unwrap();
        let root = dir.canonicalize().unwrap().to_string_lossy().into_owned();
        let found = read(&root, "a.rs", None, std::slice::from_ref(&root)).unwrap();
        assert_eq!(found.edits.iter().map(|p| (p.start, p.end)).collect::<Vec<_>>(), [(1, 2)]);
        assert!(!ran.exists(), "the repository's filter ran");
    }

    #[test]
    fn nesting_and_source_ranges() {
        let text = "impl A {\n fn go() {\n  if ok { send(); }\n }\n}\nfn next() {}";
        let parts = scopes("a.rs", text).unwrap();
        assert_eq!(
            parts.iter().map(|p| (p.label.as_str(), p.depth, p.start, p.end)).collect::<Vec<_>>(),
            vec![("impl A", 0, 0, 5), ("fn go", 1, 1, 4), ("fn next", 0, 5, 6)]
        );
        assert!(scopes("x.rs", "fn broken( {").is_none());
        assert!(scopes("x.unknown", text).is_none());
    }
    #[test]
    fn only_types_and_functions_occupy_the_roof() {
        let text = "class Routes {\n  send() { while (active) { next(); } }\n}\nconst show = () => routes.send();";
        let parts = scopes("routes.ts", text).unwrap();
        assert_eq!(
            parts.iter().map(|p| (p.label.as_str(), p.depth, p.end - p.start)).collect::<Vec<_>>(),
            [("type Routes", 0, 3), ("fn send", 1, 1), ("fn show", 0, 1)]
        );
    }
    #[test]
    fn replacements_and_trailing_deletion_keep_their_hunk() {
        let patch = review::parse("@@ -2 +2,2 @@\n-old\n+first\n+second\n@@ -13 +13,0 @@\n-gone\n");
        let changes = patch.hunks().len();
        let (parts, gone) = edits(patch, 13);
        assert_eq!(gone, [(1, "old".to_string()), (13, "gone".to_string())]);
        assert_eq!(parts.last().and_then(|p| p.hunk), Some(changes as u32 - 1), "as `Patch::hunks` counts");
        assert_eq!(
            parts.iter().map(|p| (p.color, p.start, p.end, p.hunk)).collect::<Vec<_>>(),
            vec![(theme::ERROR, 1, 2, Some(0)), (theme::PICK, 1, 3, Some(0)), (theme::ERROR, 12, 13, Some(1))]
        );
    }
}
