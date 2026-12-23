//! A near file's roof is a page of its code: its types and functions, top to bottom, as long as their
//! lines, a nested one indented; its edits in a gutter beside the lines they are at.
use super::*;
use ottospace_core::model::city::Hunk;
use ottospace_core::{
    diff::Sign,
    review::{self, Row},
    viewer::Lines,
};
use std::{io::Read, os::unix::fs::OpenOptionsExt};

/// A roof's shorter side on screen, in points: its parts are read and start to show, then show
/// whole, answer clicks and the camera faces them.
const FAINT: f32 = 90.;
const FULL: f32 = 140.;

pub(super) struct Roof {
    /// Its box in the newest plan drawn: an edit makes a new plan, the roof stays (`Roof::block`).
    on: RefCell<(std::sync::Weak<Atlas>, Option<usize>)>,
    /// Whether it is on show, and the camera that was found from.
    visible: std::cell::Cell<Option<(Camera, bool)>>,
    /// The camera turned to face it once.
    faced: bool,
    pub(super) path: String,
    turn: i32,
    revisions: Option<(String, String)>,
    requested: Instant,
    /// A read of it is on its way; its file may have changed since the last was asked for.
    reading: bool,
    stale: bool,
    base: Option<review::Base>,
    parts: Vec<Part>,
    lines: usize,
    pub(super) selected: Option<Lines>,
}

/// What was read of a file: its sections (none: it does not parse), its edits, its lines, and the
/// commits its edits are between (none: some are not committed).
struct Found {
    sections: Option<Vec<Part>>,
    edits: Vec<Part>,
    lines: usize,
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

fn edits(patch: review::Patch, lines: usize) -> Vec<Part> {
    let mut parts = Vec::new();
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
            Row::Line { sign, new, .. } => {
                let added = *sign == Sign::Added;
                let color = if added { theme::PICK } else { theme::ERROR };
                let line = pos.min(lines - 1);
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
    parts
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
    Some(Found {
        sections: scopes(rel, &text),
        edits: patch.map(|patch| edits(patch, lines)).unwrap_or_default(),
        lines,
        revisions: commits.and_then(|(ancestor, head)| Some((ancestor, head?))),
    })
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
        let shown = shown(made, block, place.bounds).filter(|_| near && !target.group);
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
                (roof.turn, roof.faced) = ((from.yaw / 90.).round() as i32, faced || frame);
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
            turn: 0,
            revisions: None,
            requested: Instant::now(),
            reading: false,
            stale: false,
            base: None,
            parts: Vec::new(),
            lines: 1,
            selected: None,
        }
    }

    /// What was read of its file: nothing (gone, too large) closes its page; one that does not parse
    /// (half an edit) leaves what it showed. The section chosen is followed by its name.
    fn take(&mut self, found: Option<Found>) {
        self.reading = false;
        let Some(found) = found else {
            (self.parts, self.revisions, self.selected) = (Vec::new(), None, None);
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
        (self.lines, self.revisions) = (found.lines, found.revisions);
    }

    /// Whether its page shows whole: it answers clicks, and its path is named.
    fn whole(&self, made: &Made, b: Bounds<Pixels>) -> bool {
        !self.parts.is_empty() && self.shown(made, b) >= 1. && on_screen(self, made)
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
        self.block(made).and_then(|i| shown(made, i, b)).unwrap_or(0.)
    }
}

/// How much box `i`'s parts show at its size: none under `FAINT`, 1 from `FULL`.
fn shown(made: &Made, i: usize, b: Bounds<Pixels>) -> Option<f32> {
    let [x, z] = made.scene.roof_edges(i)?;
    let side = x.min(z) * f32::from(b.size.height);
    (side > FAINT).then(|| ((side - FAINT) / (FULL - FAINT)).min(1.))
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

/// How far down a page of `lines` its `line` is (0 to 1), after `headed` of its `sections` began: each
/// has a row for its name too, all of them half as long as the code.
fn down(line: usize, headed: usize, lines: usize, sections: usize) -> f32 {
    let names = if sections == 0 { 0. } else { 0.5 };
    let headed = names * headed as f32 / sections.max(1) as f32;
    (line as f32 / lines.max(1) as f32 + headed) / (1. + names)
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
    let Some(i) = roof.block(made).filter(|_| !roof.parts.is_empty()) else { return vec![] };
    let Some(shown) = shown(made, i, b) else { return vec![] };
    let Some(camera) = s.camera.filter(|_| on_screen(roof, made)) else { return vec![] };
    let block = s.blocks[i];
    let turn = roof.turn;
    let project = |u: f32, v: f32| {
        let (a, c) = match turn.rem_euclid(4) {
            0 => (1. - u, 1. - v),
            1 => (1. - v, u),
            2 => (u, v),
            _ => (v, 1. - u),
        };
        let p = |j: usize, t: f32| block.min[j] + (block.max[j] - block.min[j]) * t;
        let (x, y) = camera.project([p(0, a), block.max[1], p(2, c)])?;
        Some(b.origin + point(b.size.width * x, b.size.height * y))
    };
    // The page, over the rows of code of a roof worked on; its lit rim left.
    let face =
        |[l, r]: [f32; 2], [t, d]: [f32; 2]| Some([project(l, t)?, project(r, t)?, project(r, d)?, project(l, d)?]);
    if let Some(page) = face([0., 1.], [0., 1.]) {
        fill_face(&page, Hsla::from(rgb(theme::BACKGROUND)).opacity(0.94 * shown), window);
    }
    let mut remaining = [0usize; 2];
    for p in roof.parts.iter().filter(|p| p.hunk.is_some()) {
        remaining[usize::from(p.color == theme::PICK)] += 1;
    }
    let edited = remaining != [0; 2];
    let mut prev = [TOP; 2];
    let tall = project(0., 0.).zip(project(0., 1.)).map_or(1., |(a, c)| ((c - a).magnitude() as f32).max(1.));
    let minimum = remaining.map(|n| (5. / tall).min((1. - 2. * TOP) / n.max(1) as f32));
    let starts: Vec<usize> = roof.parts.iter().filter(|p| p.hunk.is_none()).map(|p| p.start).collect();
    let down = |line: usize, headed: usize| TOP + (1. - 2. * TOP) * down(line, headed, roof.lines, starts.len());
    // Sections under two points tall: one in every two points, so a file of hundreds paints few.
    let (least, mut thin) = (2. / tall, 0.);
    let mut section = 0;
    let mut tiles = Vec::new();

    for part in &roof.parts {
        let (across, along) = if part.hunk.is_some() {
            let lane = usize::from(part.color == theme::PICK);
            let headed = |line: usize| starts.partition_point(|s| *s <= line);
            let (mut t, mut d) = (down(part.start, headed(part.start)), down(part.end, headed(part.end - 1)));
            // Reserve a separate hit area for every edit, even on adjacent lines.
            let min = minimum[lane];
            remaining[lane] -= 1;
            let limit = 1. - TOP - remaining[lane] as f32 * min;
            t = ((t + d - min) * 0.5).min(t).max(prev[lane]).min(limit - min);
            d = d.max(t + min).min(limit);
            prev[lane] = d;
            ([TOP + 0.03 * lane as f32, TOP + 0.03 * (lane + 1) as f32], [t, d])
        } else {
            section += 1;
            let left = if edited { 0.11 } else { 0.03 } + 0.05 * part.depth as f32;
            let end = starts.partition_point(|s| *s < part.end);
            let (t, mut d) = (down(part.start, section - 1), down(part.end, end));
            if d - t < least {
                if t < thin {
                    continue;
                }
                d = t + least;
                thin = d;
            }
            ([left, 0.97 - 0.01 * part.depth as f32], [t, d])
        };
        let Some([a, c, e, f]) = face(across, along) else { continue };
        let (width, height) = ((c - a).magnitude() as f32, (f - a).magnitude() as f32);
        if width < 2. || height < 0.5 {
            continue;
        }
        // A gap between sections, never more than a point or two.
        let gap = (f - a) * (1.5 / height).min(0.12);
        let tile = Tile { face: [a, c, e - gap, f - gap], lines: part.lines(), hunk: part.hunk };
        let over = place.pointer.is_some_and(|p| tile.contains(p));
        let color = Hsla::from(rgb(part.color));
        let chosen = over || (part.hunk.is_none() && roof.selected == Some(tile.lines));
        let share = match part.hunk {
            _ if chosen => 0.6,
            Some(_) => 0.85,
            None => 0.24,
        };
        fill_face(&tile.face, color.opacity(share * shown), window);
        if part.hunk.is_none() {
            // Its left edge lit, as a line of code begins.
            let edge = (c - a) * (2. / width);
            fill_face(&[a, a + edge, f + edge - gap, f - gap], color.opacity(0.9 * shown), window);
            // Its name on its first row: over what is nested in it.
            let next = starts.get(section).filter(|s| **s < part.end).map(|s| down(*s, section));
            let room = next.map_or(height, |next| height * (next - along[0]) / (along[1] - along[0]));
            let at = a + (f - a) * (room.min(22.) / 2. / height) + point(px(8.), px(-8.));
            // None while it fades in, on a roof still seen from the side.
            if shown >= 1. && room > 13. && b.contains(&at) {
                let sized = format!("{}  ·  {}", part.label, part.end - part.start);
                let name = part.label.split_once(' ').map_or(part.label.as_str(), |(_, name)| name);
                let ink = gpui::white().opacity(0.9);
                let line = [sized.as_str(), &part.label, name]
                    .into_iter()
                    .map(|text| shape(text, ink, 12., window))
                    .find(|line| f32::from(line.width) < width - 14.);
                if let Some(line) = line {
                    let _ = line.paint(at, px(16.), window, cx);
                }
            }
        }
        tiles.push(tile);
    }
    // Not whole yet: a click is the building's.
    if shown < 1. { vec![] } else { tiles }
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

    /// Down the page: sections in order, a nested one inside its own, under its name's row; all in it.
    #[test]
    fn a_page_goes_down_as_its_code_does() {
        // `impl A` (0 to 5) holding `fn go` (1 to 4), then `fn next` (5 to 6).
        let (outer, inner, next) = (
            [down(0, 0, 6, 3), down(5, 2, 6, 3)],
            [down(1, 1, 6, 3), down(4, 2, 6, 3)],
            [down(5, 2, 6, 3), down(6, 3, 6, 3)],
        );
        assert!(outer[0] < inner[0] && inner[0] < inner[1] && inner[1] < outer[1] && outer[1] <= next[0]);
        assert_eq!((outer[0], next[1]), (0., 1.));
        assert_eq!(down(3, 0, 6, 0), 0.5);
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
                lines: text.lines().count(),
                revisions: None,
            }));
            // The first read's second section chosen.
            if roof.selected.is_none() && roof.parts.len() == 2 {
                roof.selected = Some(roof.parts[1].lines());
            }
            (roof.parts.len(), roof.lines, roof.selected.map(|l| l.first))
        };
        assert_eq!(take(Some("fn a() {}\nfn b() {}")), (2, 2, Some(2)));
        assert_eq!(take(Some("fn a() {}\nfn b( {")), (2, 2, Some(2)));
        assert_eq!(take(Some("fn a() {}\nfn c() {}\nfn b() {}")), (3, 3, Some(3)), "followed, not its lines");
        assert_eq!(take(Some("const A: u8 = 1;")), (0, 1, None), "parsed, no section left");
        assert_eq!(take(Some("fn a() {}")), (1, 1, None));
        assert_eq!(take(None).0, 0, "its file gone");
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
        let parts = edits(patch, 13);
        assert_eq!(parts.last().and_then(|p| p.hunk), Some(changes as u32 - 1), "as `Patch::hunks` counts");
        assert_eq!(
            parts.iter().map(|p| (p.color, p.start, p.end, p.hunk)).collect::<Vec<_>>(),
            vec![(theme::ERROR, 1, 2, Some(0)), (theme::PICK, 1, 3, Some(0)), (theme::ERROR, 12, 13, Some(1))]
        );
    }
}
