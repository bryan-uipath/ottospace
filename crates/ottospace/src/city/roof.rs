//! A file expands into nested volumes in source order.
use super::*;
use ottospace_core::model::city::Hunk;
use ottospace_core::{
    diff::Sign,
    review::{self, Row},
    viewer::Lines,
};
use std::{io::Read, os::unix::fs::OpenOptionsExt};

pub(super) struct Roof {
    pub(super) plan: std::sync::Weak<Atlas>,
    source: Source,
    pub(super) block: usize,
    turn: i32,
    revisions: Option<(String, String)>,
    requested: Instant,
    base: Option<review::Base>,
    parts: Vec<Part>,
}

#[derive(Default)]
struct Source {
    text: String,
    rows: Vec<(u32, u16)>,
}

impl Source {
    fn new(text: String, parts: &mut Vec<Part>) -> Self {
        // The backing slab carries imports and lines outside any syntax node.
        let mut rows: Vec<_> = std::iter::once(0)
            .chain(text.match_indices('\n').filter(|(i, _)| i + 1 < text.len()).map(|(i, _)| (i + 1) as u32))
            .map(|offset| (offset, 0))
            .collect();
        parts.sort_by_key(|p| (p.hunk.is_some(), p.depth, p.start));
        parts
            .insert(0, Part { start: 0, end: rows.len(), depth: 0, label: "file".into(), color: 0x455477, hunk: None });
        // A line appears once, on the deepest face. Offsets and owners fit the byte and node caps.
        for (index, p) in parts.iter().enumerate().take_while(|(_, p)| p.hunk.is_none()) {
            for (_, owner) in rows.iter_mut().take(p.end).skip(p.start) {
                *owner = index as u16;
            }
        }
        Self { text, rows }
    }

    fn line(&self, row: usize, index: usize) -> Option<String> {
        let &(offset, owner) = self.rows.get(row)?;
        if owner as usize != index {
            return None;
        }
        let mut chars = self.text[offset as usize..].chars().take_while(|c| *c != '\n');
        let mut line: String = chars.by_ref().take(150).filter(|c| !c.is_control() || *c == '\t').collect();
        if chars.next().is_some() {
            line.push('…');
        }
        Some(format!("{:>3}    {}", row + 1, line.trim().replace('\t', "    ")))
    }
}

struct Part {
    label: String,
    color: u32,
    depth: usize,
    start: usize,
    end: usize,
    hunk: Option<u32>,
}

fn scopes(id: &str, text: &str) -> Option<Vec<Part>> {
    let lang = ottospace_core::viewer::lang_of(id)?;
    let until = crate::syntax::deadline(Duration::from_millis(100));
    let tree = crate::syntax::parse(lang, text, until)?;
    if tree.root_node().has_error() {
        return None;
    }
    let mut cursor = tree.walk();
    let mut parts = Vec::new();
    let mut stack = Vec::new();
    for _ in 0..30_000 {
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
            | "arrow_function"
            | "closure_expression" => Some(("fn", theme::PRIMARY)),
            "if_expression" | "if_statement" | "match_expression" | "match_statement" | "switch_statement" => {
                Some(("branch", theme::SNEAK))
            }
            "for_expression" | "while_expression" | "loop_expression" | "for_statement" | "for_in_statement"
            | "while_statement" => Some(("loop", theme::SNEAK)),
            "return_expression"
            | "return_statement"
            | "break_expression"
            | "break_statement"
            | "continue_expression"
            | "continue_statement"
            | "throw_statement" => Some(("exit", theme::ERROR)),
            "call_expression" | "call" | "macro_invocation" => Some(("call", theme::PICK)),
            _ => None,
        };
        if let Some((kind, color)) = kind {
            let name = ["name", "type", "function", "macro"]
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
                return Some(parts);
            }
        }
    }
    Some(parts)
}

fn edits(patch: review::Patch, lines: usize) -> Vec<Part> {
    let mut parts = Vec::new();
    let (mut hunk, mut pos) = (0, 0);
    let mut editing = false;
    for (i, row) in patch.rows.iter().enumerate() {
        match row {
            Row::Hunk { new, .. } => {
                hunk = i as u32;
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
) -> Option<(Source, Vec<Part>, Option<(String, String)>)> {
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
    let mut parts = scopes(rel, &text).unwrap_or_default();
    let source = Source::new(text, &mut parts);
    if let (Some(base), Some((ancestor, head))) = (base, &revisions) {
        let rels: Vec<_> = base
            .from
            .as_deref()
            .filter(|s| s.split('/').all(ottospace_core::explorer::listable))
            .into_iter()
            .chain([rel])
            .collect();
        if let Ok(patch) = crate::viewer::git_patch(top.to_str()?, &["-M", ancestor, head], &rels) {
            parts.extend(edits(patch, source.rows.len()));
        }
    }
    Some((source, parts, revisions))
}

impl Workspace {
    pub(crate) fn inspecting_city(&self, floor: Floor) -> bool {
        let drawn = self.city_drawn.borrow();
        drawn.places.get(&floor).is_some_and(|p| {
            p.roof.as_ref().is_some_and(|r| {
                !r.parts.is_empty()
                    && drawn
                        .picture(p)
                        .is_some_and(|m| r.plan.as_ptr() == Arc::as_ptr(&m.plan) && large(m, r.block, p.bounds))
            })
        })
    }

    pub(super) fn zoom_tile(&self, at: At, p: Point<Pixels>, factor: f32) -> Option<View> {
        let floor = self.floor_of(at);
        let (camera, b, _) = self.city_camera(floor, at)?;
        let drawn = self.city_drawn.borrow();
        let place = drawn.places.get(&floor)?;
        let tile = place.tiles.iter().rev().find(|t| t.contains(p))?;
        let view = self.eased_view(at, self.model.city_view(at));
        camera.zoom_face(
            view,
            factor,
            [f32::from(p.x - b.left()) / f32::from(b.size.width), f32::from(p.y - b.top()) / f32::from(b.size.height)],
            drawn.picture(place)?.scene.blocks.get(place.roof.as_ref()?.block)?.interior(),
            tile.axis,
            tile.plane,
        )
    }

    pub(super) fn city_tile(&self, floor: Floor, p: Point<Pixels>) -> Option<(Lines, Option<Hunk>)> {
        let drawn = self.city_drawn.borrow();
        let place = drawn.places.get(&floor)?;
        let roof = place.roof.as_ref()?;
        if drawn.under(floor, p, self.home.borrow().hints_at(floor))? != roof.block {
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
        window: Option<&Window>,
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
        if window.is_none() && place.tiles.iter().any(|t| t.contains(position)) {
            return;
        }
        let view = window.and_then(|_| {
            if target.group {
                made.scene.folder_view(&made.plan, &id, from)
            } else {
                made.scene.interior_view(made.scene.blocks[block].interior(), from)
            }
        });
        if !target.group && (window.is_some() || (made.key.view().zoom < 0.95 && broad_roof(made, block, place.bounds)))
        {
            let plan = Arc::downgrade(&made.plan);
            let base = self.model.city_base(at, id.trim_end_matches('/'));
            if window.is_none()
                && place.roof.as_ref().is_some_and(|r| {
                    r.block == block
                        && r.plan.ptr_eq(&plan)
                        && r.base == base
                        && r.requested.elapsed() < Duration::from_secs(5)
                })
            {
                return;
            }
            let fallback = window.zip(view).and_then(|(w, expected)| {
                Some((w.window_handle(), expected, made.scene.folder_view(&made.plan, &id, from)?))
            });
            let dir = made.key.dir.clone();
            let requested = Instant::now();
            let roots = self.model.checkout_roots();
            if let Some(place) = drawn.places.get_mut(&floor) {
                place.roof = Some(Roof {
                    plan,
                    source: Source::default(),
                    block,
                    turn: from.quarter_turn(),
                    revisions: None,
                    requested,
                    base: base.clone(),
                    parts: Vec::new(),
                });
            }
            cx.spawn(async move |this, cx| {
                let result = cx.background_executor().spawn(async move { read(dir, id, base, roots) }).await;
                // A binary or unavailable file has only a roof. Never undo a later camera gesture.
                if result.is_none()
                    && let Some((handle, expected, to)) = fallback
                {
                    let _ = handle.update(cx, |_, window, cx| {
                        this.update(cx, |this, cx| {
                            if this.model.city_view(at) == expected
                                && this
                                    .city_drawn
                                    .borrow()
                                    .places
                                    .get(&floor)
                                    .and_then(|p| p.roof.as_ref())
                                    .is_some_and(|r| r.requested == requested)
                            {
                                let current = this.eased_view(at, expected);
                                this.frame_inspection(at, current, to, window, cx);
                            }
                        })
                    });
                    return;
                }
                let _ = this.update(cx, |this, cx| {
                    if let Some((source, parts, revisions)) = result
                        && let Some(roof) = this
                            .city_drawn
                            .borrow_mut()
                            .places
                            .get_mut(&floor)
                            .and_then(|p| p.roof.as_mut())
                            .filter(|r| r.requested == requested)
                    {
                        roof.parts = parts;
                        roof.source = source;
                        roof.revisions = revisions;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        drop(drawn);
        if let (Some(view), Some(window)) = (view, window) {
            self.frame_inspection(at, from, view, window, cx);
        }
    }

    fn frame_inspection(&mut self, at: At, from: View, view: View, window: &Window, cx: &mut Context<Self>) {
        self.city_step(at, CameraStep::Frame(view), window, cx);
        if !crate::dial::calm() {
            self.city_ease.set(Some((at, from, Instant::now(), EASE)));
        }
    }
}

fn large(made: &Made, i: usize, b: Bounds<Pixels>) -> bool {
    let Some(camera) = made.scene.camera else { return false };
    let Some(block) = made.scene.blocks.get(i) else { return false };
    let volume = block.interior();
    if let Some([_, _, _, h]) = camera.inspection(volume).bounds(&volume)
        && h * f32::from(b.size.height) > 160.
    {
        return true;
    }
    broad_roof(made, i, b)
}

fn broad_roof(made: &Made, i: usize, b: Bounds<Pixels>) -> bool {
    made.scene.outline(i).is_some_and(|corners| {
        let edge = |j: usize| {
            ((corners[0].0 - corners[j].0) * f32::from(b.size.width))
                .hypot((corners[0].1 - corners[j].1) * f32::from(b.size.height))
        };
        edge(1).min(edge(3)) > 140.
    })
}

type Face = [Point<Pixels>; 4];
pub(super) struct Tile {
    face: Face,
    axis: usize,
    plane: f32,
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

pub(super) fn paint(
    place: &Place,
    made: &Made,
    window: &mut Window,
    cx: &mut gpui::App,
    shape: &impl Fn(&str, Hsla, f32, bool, &mut Window) -> gpui::ShapedLine,
) -> Vec<Tile> {
    let Some(roof) = &place.roof else { return vec![] };
    let i = roof.block;
    let s = &made.scene;
    let b = place.bounds;
    if roof.plan.as_ptr() != Arc::as_ptr(&made.plan) || roof.parts.is_empty() || !s.is_shown(i) || !large(made, i, b) {
        return vec![];
    }
    let Some(camera) = s.camera else { return vec![] };
    let block = s.blocks[i].interior();
    let camera = camera.inspection(block);
    let turn = roof.turn.rem_euclid(4);
    let world = |u: f32, row: f32, v: f32| {
        let (a, c) = match turn {
            0 => (1. - u, 1. - v),
            1 => (1. - v, u),
            2 => (u, v),
            _ => (v, 1. - u),
        };
        let at = |j: usize, t: f32| block.min[j] + (block.max[j] - block.min[j]) * t;
        [at(0, a), at(1, 1. - row / roof.source.rows.len() as f32), at(2, c)]
    };
    let matrix = camera.matrix();
    let project = |p| {
        let (x, y) = camera.project_by(&matrix, p)?;
        Some(b.origin + point(b.size.width * x, b.size.height * y))
    };
    let mut tiles = Vec::new();
    let mut hovered = None;
    let mut remaining = [0usize; 2];
    for p in &roof.parts {
        if p.hunk.is_some() {
            remaining[usize::from(p.color == theme::PICK)] += 1;
        }
    }
    let mut prev = [0.; 2];
    let span = project(world(0.5, 0., 0.5))
        .zip(project(world(0.5, roof.source.rows.len() as f32, 0.5)))
        .map_or(1., |(a, c)| f32::from(c.y - a.y).max(1.));
    // Shallow steps at reading distance keep neighboring lines in view.
    let spacing = span / roof.source.rows.len() as f32;
    let code = spacing > 21.;
    let detail = ((spacing - 13.) / 10.).clamp(0., 1.);
    let scale = (31. / roof.source.rows.len() as f32).min(1.);
    let relief = (0.069 - 0.055 * detail) * scale;
    let backing = 0.44 - (0.25 - 0.21 * detail) * scale;
    // Perspective changes row spacing. Search the projected baselines once for the file.
    let left = b.center().x - (b.size.width * 0.24).min(px(280.));
    let baseline = |y| {
        let a = project(world(0., y, 0.44))?;
        let c = project(world(1., y, 0.44))?;
        let fraction = (f32::from(left + px(76.) - a.x) / f32::from(c.x - a.x)).clamp(0., 1.);
        Some(a.y + (c.y - a.y) * fraction)
    };
    let first_at = |edge| {
        let (mut lo, mut hi) = (0, roof.source.rows.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if baseline(mid as f32 + 0.5).is_some_and(|y| y < edge) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    };
    let visible = if code { first_at(b.top())..first_at(b.bottom()) } else { 0..0 };
    let mut labels = Vec::new();
    let minimum = remaining.map(|n| (5.0_f32 / span).min(1. / n.max(1) as f32) * roof.source.rows.len() as f32);
    for (index, part) in roof.parts.iter().enumerate() {
        let depth = part.depth as f32;
        let mut t = part.start as f32;
        let mut d = part.end as f32;
        let (l, r, back, front) = if index == 0 {
            (0., 1., 0., backing)
        } else if part.hunk.is_some() {
            let lane = usize::from(part.color == theme::PICK);
            let min = minimum[lane];
            remaining[lane] -= 1;
            let limit = roof.source.rows.len() as f32 - remaining[lane] as f32 * min;
            t = ((t + d - min) * 0.5).min(t).max(prev[lane]).min(limit - min);
            d = d.max(t + min).min(limit);
            prev[lane] = d;
            let x = 0.9 + lane as f32 * 0.05;
            (x, x + 0.044, backing, 0.44 + 0.04 * scale)
        } else {
            t += 0.045;
            d -= 0.045;
            let front = 0.44 + depth * relief;
            (
                0.015 + depth * (0.069 - 0.055 * detail),
                0.88 - depth * 0.012,
                if part.depth == 0 { backing } else { front - relief },
                front,
            )
        };
        let color = Hsla::from(rgb(part.color));
        let corners = |v| [world(l, t, v), world(r, t, v), world(r, d, v), world(l, d, v)];
        let [a, c, e, f] = corners(front);
        let [g, h, j, k] = corners(back);
        let z = if turn % 2 == 0 { 2 } else { 0 };
        let x = 2 - z;
        for (face, axis, opposite, shade) in [
            ([g, h, c, a], 1, f, 0.56),
            ([f, e, j, k], 1, a, 0.14),
            ([g, a, f, k], x, c, 0.22),
            ([c, h, j, e], x, a, 0.27),
            ([h, g, k, j], z, a, 0.18),
            ([a, c, e, f], z, g, 0.36),
        ] {
            let plane = face[0][axis];
            if (camera.eye[axis] - plane) * (opposite[axis] - plane) >= 0. {
                continue;
            }
            let [Some(a), Some(c), Some(e), Some(f)] = face.map(project) else { continue };
            let face = [a, c, e, f];
            if face.iter().all(|v| v.y < b.top())
                || face.iter().all(|v| v.y > b.bottom())
                || face.iter().all(|v| v.x < b.left())
                || face.iter().all(|v| v.x > b.right())
            {
                continue;
            }
            let tile = Tile {
                face,
                axis,
                plane,
                lines: Lines { first: part.start as u32 + 1, last: part.end as u32 },
                hunk: part.hunk,
            };
            let over = place.pointer.is_some_and(|p| tile.contains(p));
            if over {
                hovered = Some(part);
            }
            fill_face(&face, Hsla::from(rgb(0x0b1122)), window);
            fill_face(
                &face,
                color.opacity(if part.hunk.is_some() {
                    0.92
                } else if over {
                    0.54
                } else {
                    shade
                }),
                window,
            );
            tiles.push(tile);
            if axis != z || part.hunk.is_some() || c.x <= a.x {
                continue;
            }
            let edge = (c - a) * (3.0_f32 / f32::from(c.x - a.x)).min(0.12);
            fill_face(&[a, a + edge, f + edge, f], color, window);
            let count = part.end - part.start;
            let leading = f32::from(f.y - a.y) / (d - t);

            if !code
                && (index == 0 || roof.source.rows.get(part.start).is_some_and(|&(_, owner)| owner as usize != index))
            {
                continue;
            }
            let width = f32::from((c.x - a.x).min(e.x - f.x));
            if leading * (count as f32) < 15. || width < 30. {
                continue;
            }
            let rows = if code {
                part.start.max(visible.start)..part.end.min(visible.end)
            } else {
                part.start..part.start + 1
            };
            for row in rows {
                let y = if code { row as f32 + 0.5 } else { t + (0.5 * (d - t)).min((12. / leading).max(0.5)) };
                let Some(mut anchor) = project(world(l, y, front)) else { continue };
                if code {
                    let Some(y) = baseline(y) else { continue };
                    anchor.y = y;
                }
                anchor.x = anchor.x.max(left);
                let Some(right) = project(world(r, y, front)) else { continue };
                let width = f32::from(right.x.min(b.right()) - anchor.x);
                if !b.contains(&anchor) || width < 30. {
                    continue;
                }
                let text = if code {
                    let Some(text) = roof.source.line(row, index) else {
                        continue;
                    };
                    text
                } else {
                    part.label.clone()
                };
                let typeset = |text: &str, window: &mut Window| {
                    shape(text, gpui::white(), if code { 14. } else { 13. }, code, window)
                };
                let mut line = typeset(&text, window);
                if let Some(end) = line.index_for_x(px(width - 27.))
                    && f32::from(line.width) >= width - 12.
                {
                    line = typeset(&format!("{}…", &text[..end]), window);
                }
                if f32::from(line.width) < width - 12. {
                    labels.push((anchor, line));
                }
            }
        }
    }
    for (anchor, line) in labels {
        let _ = line.paint(anchor + point(px(9.), px(-9.)), px(18.), window, cx);
    }
    if !code
        && !tiles.is_empty()
        && let Some(id) = block.place.and_then(|i| made.plan.places.get(i))
    {
        let file = id.id.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        let info = match hovered {
            Some(part) => format!("{}   ·   {}    L{}–{}", file, part.label, part.start + 1, part.end),
            None if roof.base.is_some() => format!("{file}    ·    Click an edit to open its hunk"),
            None => format!("{file}    ·    Zoom for code · Double-click to open"),
        };
        if !info.contains(char::is_control) {
            let line = shape(&info, gpui::white(), 13., false, window);
            if line.width + px(32.) < b.size.width {
                let origin = point(b.center().x - line.width * 0.5, b.top() + px(16.));
                window.paint_quad(
                    fill(
                        Bounds::new(origin - point(px(10.), px(4.)), gpui::size(line.width + px(20.), px(26.))),
                        Hsla::from(rgb(theme::BACKGROUND)).opacity(0.94),
                    )
                    .corner_radii(px(6.)),
                );
                let _ = line.paint(origin, px(18.), window, cx);
            }
        }
    }
    tiles
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_line_belongs_to_the_innermost_scope() {
        let text = "use a::b;\r\nfn f() {\n    go();\n}\n";
        let mut parts = scopes("x.rs", text).unwrap();
        let source = Source::new(text.into(), &mut parts);
        assert_eq!(source.rows.len(), 4);
        assert_eq!(source.line(0, 0).unwrap().trim(), "1    use a::b;");
        assert_eq!(source.line(2, 1), None);
        assert_eq!(source.line(2, 2).unwrap().trim(), "3    go();");
    }

    #[test]
    fn nesting_and_source_ranges() {
        let text = "impl A {\n fn go() {\n  if ok { send(); }\n }\n}\nfn next() {}";
        let parts = scopes("a.rs", text).unwrap();
        assert_eq!(
            parts.iter().map(|p| (p.label.as_str(), p.depth, p.start, p.end)).collect::<Vec<_>>(),
            vec![
                ("impl A", 0, 0, 5),
                ("fn go", 1, 1, 4),
                ("branch", 2, 2, 3),
                ("call send", 3, 2, 3),
                ("fn next", 0, 5, 6)
            ]
        );
        assert!(scopes("x.rs", "fn broken( {").is_none());
        assert!(scopes("x.unknown", text).is_none());
    }
    #[test]
    fn replacements_and_trailing_deletion_keep_their_hunk() {
        let patch = review::parse("@@ -2 +2,2 @@\n-old\n+first\n+second\n@@ -13 +13,0 @@\n-gone\n");
        let parts = edits(patch, 13);
        assert_eq!(
            parts.iter().map(|p| (p.color, p.start, p.end, p.hunk)).collect::<Vec<_>>(),
            vec![(theme::ERROR, 1, 2, Some(0)), (theme::PICK, 1, 3, Some(0)), (theme::ERROR, 12, 13, Some(4))]
        );
    }
}
