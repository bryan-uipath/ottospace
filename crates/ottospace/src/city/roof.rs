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
const WHOLE: f32 = 140.;

pub(super) struct Roof {
    /// Its box in the newest plan drawn: an edit makes a new plan, the roof stays (`Roof::block`).
    on: RefCell<(std::sync::Weak<Atlas>, Option<usize>)>,
    visible: std::cell::Cell<Option<(Camera, bool)>>,
    /// The camera turned to face it once.
    faced: bool,
    pub(super) path: String,
    turn: i32,
    revisions: Option<(String, String)>,
    requested: Instant,
    base: Option<review::Base>,
    parts: Vec<Part>,
    lines: usize,
    pub(super) selected: Option<Lines>,
}
struct Part {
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
                        label: format!("{} L{}", if added { "+" } else { "−" }, line + 1),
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

fn read(
    dir: String,
    id: String,
    base: Option<review::Base>,
    roots: Vec<String>,
) -> Option<(Vec<Part>, usize, Option<(String, String)>)> {
    let top = crate::explorer_pane::listed_top(&dir, &roots)?;
    let rel = id.trim_end_matches('/');
    if !rel.split('/').all(ottospace_core::explorer::listable) {
        return None;
    }
    let mut base = base;
    let mut revisions = None;
    let text = if let Some(base) = &mut base {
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
        revisions = Some((ancestor.to_string(), head.clone()));
        base.base = ancestor.to_string();
        base.head = Some(head);
        crate::viewer::revision_text(top.to_str()?, base, rel)?
    } else {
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
        text
    };
    if text.len() > 1_000_000 || text.contains('\0') {
        return None;
    }
    let lines = text.lines().count().max(1);
    let mut parts = scopes(rel, &text).unwrap_or_default();
    // The reviewed change's edits, else what is not committed yet.
    let from = base.as_ref().and_then(|b| b.from.as_deref());
    let from = from.filter(|s| s.split('/').all(ottospace_core::explorer::listable));
    let rels: Vec<_> = from.into_iter().chain([rel]).collect();
    let between = match &revisions {
        Some((ancestor, head)) => vec!["-M", ancestor.as_str(), head.as_str()],
        None => vec!["HEAD"],
    };
    let show = crate::viewer::Show { space: true, whole: false };
    if let Ok(patch) = crate::viewer::git_patch(top.to_str()?, &between, &rels, show) {
        parts.extend(edits(patch, lines));
    }
    Some((parts, lines, revisions))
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
            p.roof
                .as_ref()
                .is_some_and(|r| !r.parts.is_empty() && drawn.picture(p).is_some_and(|m| r.shown(m, p.bounds) >= 1.))
        })
    }

    pub(super) fn city_tile(&self, floor: Floor, p: Point<Pixels>) -> Option<(Lines, Option<Hunk>)> {
        let drawn = self.city_drawn.borrow();
        let place = drawn.places.get(&floor)?;
        let roof = place.roof.as_ref()?;
        if Some(drawn.under(floor, p, self.home.borrow().hints_at(floor))?) != roof.block(drawn.picture(place)?) {
            return None;
        }
        let tile = place.tiles.iter().rev().find(|t| t.contains(p))?;
        Some((
            tile.lines,
            tile.hunk.and_then(|row| {
                let (base, head) = roof.revisions.clone()?;
                Some(Hunk { row, base, head })
            }),
        ))
    }

    pub(super) fn inspect_roof(
        &mut self,
        floor: Floor,
        position: Point<Pixels>,
        window: &Window,
        explicit: bool,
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
        let near = made.key.view().zoom < 0.95;
        let shown = shown(made, block, place.bounds).filter(|_| near && !target.group);
        let same = place.roof.as_ref().filter(|r| r.path == path);
        let faced = same.is_some_and(|r| r.faced);
        let frame = explicit || (shown.is_some_and(|t| t >= 1.) && !faced);
        let view = if frame { made.scene.folder_view(&made.plan, &id, from) } else { None };
        if !target.group && (explicit || shown.is_some()) {
            let base = self.model.city_base(at, &path);
            // Its parts stay while they are read again.
            let known = same.is_some_and(|r| r.base == base);
            if known && !explicit && same.is_some_and(|r| r.requested.elapsed() < Duration::from_secs(5)) && !frame {
                return;
            }
            if let Some(place) = drawn.places.get_mut(&floor) {
                if !known {
                    place.roof = Some(Roof {
                        on: Default::default(),
                        visible: Default::default(),
                        faced: false,
                        path,
                        turn: 0,
                        revisions: None,
                        requested: Instant::now(),
                        base,
                        parts: Vec::new(),
                        lines: 1,
                        selected: None,
                    });
                }
                if let Some(roof) = place.roof.as_mut().filter(|_| frame || !known) {
                    (roof.turn, roof.faced) = ((from.yaw / 90.).round() as i32, faced || frame);
                }
            }
            drop(drawn);
            self.read_parts(floor, cx);
        } else {
            drop(drawn);
        }
        if let Some(view) = view {
            self.frame_city(at, from, view, window, cx);
        }
    }

    /// Reads the open roof's file, first or again (its folder was read again: an agent may have
    /// edited it). What it showed stays until then.
    pub(super) fn read_parts(&self, floor: Floor, cx: &mut Context<Self>) {
        let mut drawn = self.city_drawn.borrow_mut();
        let Some(place) = drawn.places.get_mut(&floor) else { return };
        let (Some(roof), Some(dir)) = (place.roof.as_mut(), place.of.clone()) else { return };
        let requested = Instant::now();
        roof.requested = requested;
        let (id, base, roots) = (roof.path.clone(), roof.base.clone(), self.model.checkout_roots());
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { read(dir, id, base, roots) }).await;
            let _ = this.update(cx, |this, cx| {
                let mut drawn = this.city_drawn.borrow_mut();
                let roof = drawn.places.get_mut(&floor).and_then(|p| p.roof.as_mut());
                if let Some((parts, lines, revisions)) = result
                    && let Some(roof) = roof.filter(|r| r.requested == requested)
                {
                    roof.take(parts, lines, revisions);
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
    /// What was read of its file. With no section (half an edit does not parse) what it showed stays.
    fn take(&mut self, parts: Vec<Part>, lines: usize, revisions: Option<(String, String)>) {
        let sections = |parts: &[Part]| parts.iter().any(|p| p.hunk.is_none());
        if !sections(&parts) && sections(&self.parts) {
            return;
        }
        let still = |of: Lines| parts.iter().any(|p| p.hunk.is_none() && p.lines() == of);
        self.selected = self.selected.filter(|of| still(*of));
        (self.parts, self.lines, self.revisions) = (parts, lines, revisions);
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

/// How much box `i`'s parts show at its size: none under `FAINT`, 1 from `WHOLE`.
fn shown(made: &Made, i: usize, b: Bounds<Pixels>) -> Option<f32> {
    let [x, z] = made.scene.roof_edges(i)?;
    let side = x.min(z) * f32::from(b.size.height);
    (side > FAINT).then(|| ((side - FAINT) / (WHOLE - FAINT)).min(1.))
}

/// Whether the roof's building is on show and faces the camera, as `paint` draws it.
fn on_screen(roof: &Roof, made: &Made) -> bool {
    let s = &made.scene;
    let Some((camera, i)) = s.camera.zip(roof.block(made)) else { return false };
    let Some((x, y)) = camera.project(s.blocks[i].top()) else { return false };
    if made.key.moving {
        return roof.visible.get().is_some_and(|(_, v)| v);
    }
    roof.visible.get().filter(|(c, _)| *c == camera).map(|(_, v)| v).unwrap_or_else(|| {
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

/// For the state (test runs only): how many parts the open roof has and how much they show.
pub(super) fn state(place: &Place, made: &Made) -> Option<(usize, f32)> {
    let roof = place.roof.as_ref()?;
    Some((roof.parts.len(), roof.shown(made, place.bounds)))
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
    let (Some(i), shown) = (roof.block(made), roof.shown(made, b)) else { return vec![] };
    if roof.parts.is_empty() || shown <= 0. {
        return vec![];
    }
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
    let edited = roof.parts.iter().any(|p| p.hunk.is_some());
    let mut remaining = [0usize; 2];
    for p in roof.parts.iter().filter(|p| p.hunk.is_some()) {
        remaining[usize::from(p.color == theme::PICK)] += 1;
    }
    let mut prev = [TOP; 2];
    let tall = project(0., 0.).zip(project(0., 1.)).map_or(1., |(a, c)| ((c - a).magnitude() as f32).max(1.));
    let minimum = remaining.map(|n| (5. / tall).min((1. - 2. * TOP) / n.max(1) as f32));
    let starts: Vec<usize> = roof.parts.iter().filter(|p| p.hunk.is_none()).map(|p| p.start).collect();
    let down = |line: usize, headed: usize| TOP + (1. - 2. * TOP) * down(line, headed, roof.lines, starts.len());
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
            ([left, 0.97 - 0.01 * part.depth as f32], [down(part.start, section - 1), down(part.end, end)])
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
            let room = next.map_or(height, |next| height * (next - along[0]) / (along[1] - along[0]).max(1e-6));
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
        if roof.parts.is_empty() || roof.shown(made, place.bounds) < 1. || !on_screen(roof, made) {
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
    /// old ones; a section chosen stays chosen while its lines are still one.
    #[test]
    fn an_edit_keeps_the_roof_open() {
        let mut roof = Roof {
            on: Default::default(),
            visible: Default::default(),
            faced: true,
            path: "a.rs".into(),
            turn: 0,
            revisions: None,
            requested: Instant::now(),
            base: None,
            parts: Vec::new(),
            lines: 1,
            selected: Some(Lines { first: 1, last: 1 }),
        };
        let mut take = |text: &str| {
            roof.take(scopes("a.rs", text).unwrap_or_default(), text.lines().count(), None);
            (roof.parts.len(), roof.lines, roof.selected.is_some())
        };
        assert_eq!(take("fn a() {}\nfn b() {}"), (2, 2, true));
        assert_eq!(take("fn a() {}\nfn b( {"), (2, 2, true));
        assert_eq!(take("fn a() {\n}\nfn b() {}\nfn c() {}"), (3, 4, false));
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
