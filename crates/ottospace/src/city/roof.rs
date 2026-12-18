//! A close building's roof is a flame chart. Across is source order, back to front is nesting.
use super::*;
use ottospace_core::model::city::Hunk;
use ottospace_core::{
    diff::Sign,
    review::{self, Row},
    viewer::Lines,
};
use std::{io::Read, os::unix::fs::OpenOptionsExt};

pub(super) struct Roof {
    plan: std::sync::Weak<Atlas>,
    visible: std::cell::Cell<Option<(Camera, bool)>>,
    block: usize,
    turn: i32,
    revisions: Option<(String, String)>,
    requested: Instant,
    base: Option<review::Base>,
    parts: Vec<Part>,
    lines: usize,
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
    let (tree, until) = crate::syntax::parse_with_deadline(lang, text, until)?;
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
    if let (Some(base), Some((ancestor, head))) = (base, &revisions) {
        let rels: Vec<_> = base
            .from
            .as_deref()
            .filter(|s| s.split('/').all(ottospace_core::explorer::listable))
            .into_iter()
            .chain([rel])
            .collect();
        if let Ok(patch) = crate::viewer::git_patch(top.to_str()?, &["-M", ancestor, head], &rels) {
            parts.extend(edits(patch, lines));
        }
    }
    Some((parts, lines, revisions))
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
        let view = window.and_then(|_| made.scene.folder_view(&made.plan, &id, from));
        if !target.group && (window.is_some() || (made.key.view().zoom < 0.95 && large(made, block, place.bounds))) {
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
            let dir = made.key.dir.clone();
            let requested = Instant::now();
            let roots = self.model.checkout_roots();
            if let Some(place) = drawn.places.get_mut(&floor) {
                place.roof = Some(Roof {
                    plan,
                    visible: Default::default(),
                    block,
                    turn: (from.yaw / 90.).round() as i32,
                    revisions: None,
                    requested,
                    base: base.clone(),
                    parts: Vec::new(),
                    lines: 1,
                });
            }
            cx.spawn(async move |this, cx| {
                let result = cx.background_executor().spawn(async move { read(dir, id, base, roots) }).await;
                let _ = this.update(cx, |this, cx| {
                    if let Some((parts, lines, revisions)) = result
                        && let Some(roof) = this
                            .city_drawn
                            .borrow_mut()
                            .places
                            .get_mut(&floor)
                            .and_then(|p| p.roof.as_mut())
                            .filter(|r| r.requested == requested)
                    {
                        roof.parts = parts;
                        roof.lines = lines;
                        roof.revisions = revisions;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        drop(drawn);
        if let (Some(view), Some(window)) = (view, window) {
            self.city_step(at, CameraStep::Frame(view), window, cx);
            if !crate::dial::calm() {
                self.city_ease.set(Some((at, from, Instant::now(), EASE)));
            }
        }
    }
}

fn large(made: &Made, i: usize, b: Bounds<Pixels>) -> bool {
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
    shape: &impl Fn(&str, Hsla, f32, &mut Window) -> gpui::ShapedLine,
) -> Vec<Tile> {
    let Some(roof) = &place.roof else { return vec![] };
    let i = roof.block;
    let s = &made.scene;
    let b = place.bounds;
    if roof.plan.as_ptr() != Arc::as_ptr(&made.plan) || roof.parts.is_empty() || !s.is_shown(i) || !large(made, i, b) {
        return vec![];
    }
    let Some(camera) = s.camera else { return vec![] };
    let block = s.blocks[i];
    let Some((x, y)) = camera.project(block.top()) else { return vec![] };
    let visible = if made.key.moving {
        roof.visible.get().is_some_and(|(_, v)| v)
    } else {
        roof.visible.get().filter(|(c, _)| *c == camera).map(|(_, v)| v).unwrap_or_else(|| {
            let v = s.hit(x, y) == Some(i);
            roof.visible.set(Some((camera, v)));
            v
        })
    };
    if !visible {
        return vec![];
    }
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
    let rows = roof.parts.iter().filter(|p| p.hunk.is_none()).map(|p| p.depth + 1).max().unwrap_or(0);
    let lanes = rows + if roof.base.is_some() { 2 } else { 0 };
    let mut remaining = [0usize; 2];
    for p in &roof.parts {
        if p.hunk.is_some() {
            remaining[usize::from(p.color == theme::PICK)] += 1;
        }
    }
    let mut prev = [0.025; 2];
    let span = project(0., 0.).zip(project(1., 0.)).map_or(1., |(a, c)| ((c - a).magnitude() as f32).max(1.));
    let minimum = remaining.map(|n| (5. / span).min(0.95 / n.max(1) as f32));
    let mut tiles = Vec::new();
    let mut hovered = None;
    for part in &roof.parts {
        let lane = if part.hunk.is_some() { usize::from(part.color == theme::PICK) } else { part.depth + lanes - rows };
        let x = |n: usize| 0.025 + 0.95 * n as f32 / roof.lines as f32;
        let y = |n: usize| 0.04 + 0.92 * n as f32 / lanes as f32;
        let (mut l, mut r, t, d) = (x(part.start), x(part.end), y(lane), y(lane + 1));
        if part.hunk.is_some() {
            // Reserve a separate hit area for every edit, even on adjacent lines.
            let min = minimum[lane];
            remaining[lane] -= 1;
            let limit = 0.975 - remaining[lane] as f32 * min;
            l = ((l + r - min) * 0.5).min(l).max(prev[lane]).min(limit - min);
            r = r.max(l + min).min(limit);
            prev[lane] = r;
        }
        let (Some(a), Some(c), Some(e), Some(f)) = (project(l, t), project(r, t), project(r, d), project(l, d)) else {
            continue;
        };
        let center = a + (e - a) * 0.5;
        let width = f32::from(c.x - a.x).abs();
        let height = f32::from(f.y - a.y).abs();
        if ((c - a).magnitude() as f32) < 0.1 || ((f - a).magnitude() as f32) < 2. {
            continue;
        }
        let tile = Tile {
            face: [a, c, e, f].map(|p| p + (center - p) * 0.04),
            lines: Lines { first: part.start as u32 + 1, last: part.end as u32 },
            hunk: part.hunk,
        };
        let over = place.pointer.is_some_and(|p| tile.contains(p));
        if over {
            hovered = Some(part);
        }
        let color = Hsla::from(rgb(part.color));
        fill_face(&tile.face, Hsla::from(rgb(theme::BACKGROUND)), window);
        fill_face(
            &tile.face,
            color.opacity(if over {
                0.8
            } else if part.hunk.is_some() {
                0.65
            } else {
                0.32
            }),
            window,
        );
        if height > 17. && width > 23. && b.contains(&center) {
            let text = if width > part.label.len() as f32 * 6.2 + 5. {
                part.label.as_str()
            } else if let Some((_, name)) = part.label.split_once(' ') {
                name
            } else {
                &part.label
            };
            let line = shape(&text, gpui::white(), 12., window);
            if f32::from(line.width) < width - 4. {
                let _ = line.paint(center - point(line.width * 0.5, px(8.)), px(16.), window, cx);
            }
        }
        tiles.push(tile);
    }
    if !tiles.is_empty()
        && let Some(id) = block.place.and_then(|i| made.plan.places.get(i))
    {
        let file = id.id.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        let info = match hovered {
            Some(part) => format!("{}   ·   {}    L{}–{}", file, part.label, part.start + 1, part.end),
            None if roof.base.is_some() => format!("{file}    ·    Click an edit to open its hunk"),
            None => format!("{file}    ·    Double-click a scope for source"),
        };
        if !info.contains(char::is_control) {
            let line = shape(&info, gpui::white(), 13., window);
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
