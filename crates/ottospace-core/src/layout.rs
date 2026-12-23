//! Binary split tree of panes. Leaves hold pane ids.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    #[default]
    Right,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Where on a pane another pane is dropped: an edge splits it there, the centre swaps the two.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zone {
    Left,
    Right,
    Top,
    Bottom,
    Center,
}

impl Zone {
    /// The zone under a point of a pane, as fractions of its width and height from the top-left:
    /// the middle (30% to 70% both ways) is the centre, else the nearest edge.
    pub fn at(x: f32, y: f32) -> Zone {
        let middle = 0.3..=0.7;
        if middle.contains(&x) && middle.contains(&y) {
            return Zone::Center;
        }
        let edges = [(x, Zone::Left), (1.0 - x, Zone::Right), (y, Zone::Top), (1.0 - y, Zone::Bottom)];
        edges.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).map_or(Zone::Center, |(_, zone)| zone)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// How long the edge between panes slides once one opened or closed, in milliseconds. Drawn only.
pub const PANE_SLIDE_MS: f32 = 180.;

/// What of the panes, laid out as they stay, is not drawn yet while that edge slides: `rect`, shrinking
/// onto its `onto` side. Opened, onto the edge it came to; closed, onto the side the pane left by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cover {
    pub rect: Rect,
    pub onto: Dir,
}

impl Cover {
    /// What shows of a pane at `r`, `share` of the way through.
    pub fn leaves(&self, r: Rect, share: f32) -> Rect {
        let cover = self.at(share);
        let (right, low) = (cover.x + cover.w, cover.y + cover.h);
        // Not under it: no overlap past float rounding.
        let least = 0.001;
        if cover.x + least >= r.x + r.w || r.x + least >= right || cover.y + least >= r.y + r.h || r.y + least >= low {
            return r;
        }
        match self.onto {
            Dir::Left => Rect { x: right, w: (r.x + r.w - right).max(0.), ..r },
            Dir::Right => Rect { w: (cover.x - r.x).max(0.), ..r },
            Dir::Up => Rect { y: low, h: (r.y + r.h - low).max(0.), ..r },
            Dir::Down => Rect { h: (cover.y - r.y).max(0.), ..r },
        }
    }

    /// What it covers `share` of the way through.
    pub fn at(&self, share: f32) -> Rect {
        let Rect { x, y, w, h } = self.rect;
        let left = 1. - share;
        match self.onto {
            Dir::Left => Rect { w: w * left, ..self.rect },
            Dir::Up => Rect { h: h * left, ..self.rect },
            Dir::Right => Rect { x: x + w * (1. - left), w: w * left, ..self.rect },
            Dir::Down => Rect { y: y + h * (1. - left), h: h * left, ..self.rect },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Node {
    Leaf(u32),
    /// `ratio`: the share of the split that `a` takes, e.g. 0.5 for equal halves.
    Split {
        axis: Axis,
        #[serde(serialize_with = "share")]
        ratio: f32,
        a: Box<Node>,
        b: Box<Node>,
    },
}

/// Writes a ratio to three places, e.g. 0.45: as an `f64`, the `f32` would read 0.44999998807907104.
fn share<S: serde::Serializer>(ratio: &f32, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_f64((f64::from(*ratio) * 1000.0).round() / 1000.0)
}

/// One resize step, as a share of the split it moves, and the least share either side keeps.
pub const RESIZE_STEP: f32 = 0.05;
pub const MIN_SHARE: f32 = 0.1;

impl Node {
    fn pair(axis: Axis, a: Node, b: Node) -> Node {
        Node::Split { axis, ratio: 0.5, a: Box::new(a), b: Box::new(b) }
    }

    /// Adds `new` after leaf `beside`, splitting it along `axis`. With no such leaf, splits the root.
    pub fn insert(self, beside: Option<u32>, new: u32, axis: Axis) -> Node {
        let mut root = self;
        if beside.is_some_and(|at| root.split(at, new, axis, false)) {
            return root;
        }
        Node::pair(axis, root, Node::Leaf(new))
    }

    /// Splits leaf `at` along `axis`; `new` takes the half after it, or with `before` the half
    /// before it (left or top). False if there is no such leaf.
    pub fn split(&mut self, at: u32, new: u32, axis: Axis, before: bool) -> bool {
        match self {
            Node::Leaf(id) if *id == at => {
                let (first, second) = if before { (new, at) } else { (at, new) };
                *self = Node::pair(axis, Node::Leaf(first), Node::Leaf(second));
                true
            }
            Node::Leaf(_) => false,
            Node::Split { a, b, .. } => a.split(at, new, axis, before) || b.split(at, new, axis, before),
        }
    }

    /// True if leaf `new` already sits beside leaf `at` as `split(at, new, axis, before)` would
    /// put it: the two are the halves of one split on `axis`, in that order.
    pub fn is_split(&self, at: u32, new: u32, axis: Axis, before: bool) -> bool {
        let (first, second) = if before { (new, at) } else { (at, new) };
        match self {
            Node::Leaf(_) => false,
            Node::Split { axis: on, a, b, .. } => {
                (*on == axis && **a == Node::Leaf(first) && **b == Node::Leaf(second))
                    || a.is_split(at, new, axis, before)
                    || b.is_split(at, new, axis, before)
            }
        }
    }

    /// Removes leaf `id`; its sibling takes the parent's place. `None` once the tree is empty.
    pub fn remove(self, id: u32) -> Option<Node> {
        let mut left = self.without(id)?;
        // With more than ten panes in a row `equalize` gives each less than `MIN_SHARE`. With
        // one gone, each side of a split is owed a little more: no ratio is left past it.
        let least = MIN_SHARE.min(1.0 / left.leaves().len() as f32);
        left.keep_within(least);
        Some(left)
    }

    fn without(self, id: u32) -> Option<Node> {
        match self {
            Node::Leaf(leaf) => (leaf != id).then_some(Node::Leaf(leaf)),
            Node::Split { axis, ratio, a, b } => match (a.without(id), b.without(id)) {
                (Some(a), Some(b)) => Some(Node::Split { axis, ratio, a: Box::new(a), b: Box::new(b) }),
                (a, b) => a.or(b),
            },
        }
    }

    /// Brings every ratio to where each side has at least `least` of its split.
    fn keep_within(&mut self, least: f32) {
        if let Node::Split { ratio, a, b, .. } = self {
            *ratio = ratio.clamp(least, 1.0 - least);
            a.keep_within(least);
            b.keep_within(least);
        }
    }

    /// Leaves in reading order: left to right, top to bottom within each split.
    pub fn leaves(&self) -> Vec<u32> {
        match self {
            Node::Leaf(id) => vec![*id],
            Node::Split { a, b, .. } => [a.leaves(), b.leaves()].concat(),
        }
    }

    /// From `was` to this tree, one pane opened or closed and no other edge moved: what slides, in
    /// shares of the whole, and that pane. `None`: anything else.
    pub fn slid_from(&self, was: &Node) -> Option<(Cover, u32)> {
        let whole = Rect { x: 0., y: 0., w: 1., h: 1. };
        let opened = self.leaves().len() > was.leaves().len();
        let (bigger, smaller) = if opened { (self, was) } else { (was, self) };
        let (more, fewer) = (bigger.rects(whole), smaller.rects(whole));
        if more.len() != fewer.len() + 1 {
            return None;
        }
        // A pane beside it only grows into its room, or gives it: `1 | (2 | 3)` less 1 moves 2 | 3's edge.
        let holds = |out: &Rect, r: &Rect| {
            let least = 0.001;
            out.x <= r.x + least
                && out.y <= r.y + least
                && out.x + out.w >= r.x + r.w - least
                && out.y + out.h >= r.y + r.h - least
        };
        let mut gone = None;
        for (id, r) in &more {
            match fewer.iter().find(|(leaf, _)| leaf == id) {
                Some((_, out)) if holds(out, r) => {}
                None if gone.is_none() => gone = Some((*id, *r)),
                _ => return None,
            }
        }
        let (id, rect) = gone?;
        let (axis, first) = bigger.side(id)?;
        let onto = match (axis, first == opened) {
            (Axis::Right, true) => Dir::Right,
            (Axis::Right, false) => Dir::Left,
            (Axis::Down, true) => Dir::Down,
            (Axis::Down, false) => Dir::Up,
        };
        Some((Cover { rect, onto }, id))
    }

    /// The axis of the split leaf `id` is a half of, and whether it is the first half.
    fn side(&self, id: u32) -> Option<(Axis, bool)> {
        let Node::Split { axis, a, b, .. } = self else { return None };
        let leaf = Node::Leaf(id);
        if **a == leaf || **b == leaf { Some((*axis, **a == leaf)) } else { a.side(id).or_else(|| b.side(id)) }
    }

    /// Each leaf's rect when the tree fills `area`.
    pub fn rects(&self, area: Rect) -> Vec<(u32, Rect)> {
        match self {
            Node::Leaf(id) => vec![(*id, area)],
            Node::Split { axis, ratio, a, b } => {
                let (first, second) = match axis {
                    Axis::Right => {
                        let w = area.w * ratio;
                        (Rect { w, ..area }, Rect { x: area.x + w, w: area.w - w, ..area })
                    }
                    Axis::Down => {
                        let h = area.h * ratio;
                        (Rect { h, ..area }, Rect { y: area.y + h, h: area.h - h, ..area })
                    }
                };
                let mut out = a.rects(first);
                out.extend(b.rects(second));
                out
            }
        }
    }

    /// The pane that touches `from` on its `dir` side. With several, the one nearest `from`'s
    /// top (for left/right) or left (for up/down) edge.
    pub fn neighbor(&self, from: u32, dir: Dir) -> Option<u32> {
        let rects = self.rects(Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 });
        let (_, me) = *rects.iter().find(|(id, _)| *id == from)?;
        // (`from`'s edge, the candidate's facing edge, both spans across the direction of travel)
        let facing = |r: &Rect| match dir {
            Dir::Left => (me.x, r.x + r.w, (me.y, me.h), (r.y, r.h)),
            Dir::Right => (me.x + me.w, r.x, (me.y, me.h), (r.y, r.h)),
            Dir::Up => (me.y, r.y + r.h, (me.x, me.w), (r.x, r.w)),
            Dir::Down => (me.y + me.h, r.y, (me.x, me.w), (r.x, r.w)),
        };
        const EPS: f32 = 1e-4;
        rects
            .iter()
            .filter(|(id, _)| *id != from)
            .filter_map(|(id, r)| {
                let (mine, theirs, (a, a_len), (b, b_len)) = facing(r);
                let touches = (mine - theirs).abs() < EPS;
                let overlaps = a < b + b_len - EPS && b < a + a_len - EPS;
                (touches && overlaps).then_some((*id, (b - a).abs()))
            })
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(id, _)| id)
    }

    /// Moves one boundary of `pane` on `dir`'s axis a step toward `dir`: its right or bottom
    /// border (the nearest split that holds it in `a`), else its left or top one. So the border
    /// that moves does not depend on how the tree is nested. Each side keeps `MIN_SHARE` of the
    /// split; a border at that limit stays, and no other moves instead. False if nothing moved.
    pub fn resize(&mut self, pane: u32, dir: Dir) -> bool {
        let (axis, step) = match dir {
            Dir::Left => (Axis::Right, -RESIZE_STEP),
            Dir::Right => (Axis::Right, RESIZE_STEP),
            Dir::Up => (Axis::Down, -RESIZE_STEP),
            Dir::Down => (Axis::Down, RESIZE_STEP),
        };
        let after = self.nudge(pane, axis, step, true);
        after.or_else(|| self.nudge(pane, axis, step, false)) == Some(true)
    }

    /// Steps the nearest split on `on` that holds `pane` in `a` (`in_a`) or in `b`.
    /// `None`: there is no such split. Else whether it moved: not if it was at its limit.
    fn nudge(&mut self, pane: u32, on: Axis, step: f32, in_a: bool) -> Option<bool> {
        let Node::Split { ratio, .. } = self.border(pane, on, in_a)? else { return None };
        let to = (*ratio + step).clamp(MIN_SHARE, 1.0 - MIN_SHARE);
        let moved = (to - *ratio).abs() > f32::EPSILON;
        *ratio = to;
        Some(moved)
    }

    /// The single pane across the right divider, even when another pane sits below this one.
    pub(crate) fn right_leaf(&mut self, pane: u32) -> Option<u32> {
        let Node::Split { b, .. } = self.border(pane, Axis::Right, true)? else { return None };
        match **b {
            Node::Leaf(id) => Some(id),
            _ => None,
        }
    }

    /// The nearest split on `on` that holds `pane` in `a` (`in_a`) or in `b`: with `in_a`, the
    /// split whose divider is the pane's right or bottom border.
    fn border(&mut self, pane: u32, on: Axis, in_a: bool) -> Option<&mut Node> {
        let path = self.path(pane)?;
        let at = (0..path.len())
            .rev()
            .find(|&at| path[at] != in_a && matches!(self.at(&path[..at]), Node::Split { axis, .. } if *axis == on))?;
        Some(self.at_mut(&path[..at]))
    }

    /// The way from the root to leaf `pane`: `true` where it goes into `b`.
    fn path(&self, pane: u32) -> Option<Vec<bool>> {
        match self {
            Node::Leaf(id) => (*id == pane).then(Vec::new),
            Node::Split { a, b, .. } => {
                let (rest, into_b) = a.path(pane).map(|p| (p, false)).or_else(|| Some((b.path(pane)?, true)))?;
                Some([vec![into_b], rest].concat())
            }
        }
    }

    fn at(&self, path: &[bool]) -> &Node {
        match (self, path.split_first()) {
            (Node::Split { a, b, .. }, Some((into_b, rest))) => (if *into_b { b } else { a }).at(rest),
            _ => self,
        }
    }

    fn at_mut(&mut self, path: &[bool]) -> &mut Node {
        match (self, path.split_first()) {
            (Node::Split { a, b, .. }, Some((into_b, rest))) => (if *into_b { b } else { a }).at_mut(rest),
            (node, _) => node,
        }
    }

    /// The divider of a split, as `drag` names it: the pane whose right (or bottom) border it
    /// is, and the split's axis. E.g. 1 | (2 | 3): `(1, Right)` for the root, `(2, Right)` inside.
    pub fn divider(&self) -> Option<(u32, Axis)> {
        // Down `a`'s edge toward the divider: past a split on the axis, its `b` touches it.
        fn edge(node: &Node, on: Axis) -> u32 {
            match node {
                Node::Leaf(id) => *id,
                Node::Split { axis, b, .. } if *axis == on => edge(b, on),
                Node::Split { a, .. } => edge(a, on),
            }
        }
        match self {
            Node::Split { axis, a, .. } => Some((edge(a, *axis), *axis)),
            Node::Leaf(_) => None,
        }
    }

    /// Puts the divider that is `pane`'s right (`on` is `Right`) or bottom border at share `to`
    /// of its split, e.g. 0.3. Each side keeps `MIN_SHARE`, as for `resize`. Every other
    /// divider on the axis stays where it is: only the panes beside this one change size, until
    /// one is at its least and pushes the next. False if there is no such divider or it did not move.
    pub fn drag(&mut self, pane: u32, on: Axis, to: f32) -> bool {
        // Not a number (a pointer of nowhere): no ratio may become one.
        if !to.is_finite() {
            return false;
        }
        let Some(Node::Split { ratio, a, b, .. }) = self.border(pane, on, true) else { return false };
        let (was, now) = (*ratio, to.clamp(MIN_SHARE, 1.0 - MIN_SHARE));
        // At its limit, or where it is by a rounding's worth: nothing moves.
        if (now - was).abs() <= f32::EPSILON {
            return false;
        }
        *ratio = now;
        a.hold(on, (0.0, was), (0.0, now));
        b.hold(on, (was, 1.0), (now, 1.0));
        true
    }

    /// The split whose divider is `pane`'s right or bottom border, as it is at a press and as the
    /// drag last left it: what `drag_held` counts from.
    pub fn held(&mut self, pane: u32, on: Axis) -> Option<(Node, Node)> {
        self.border(pane, on, true).map(|split| (split.clone(), split.clone()))
    }

    /// `drag` while the pointer holds the divider, counted from its split at the press (`held.0`):
    /// a drag back, or Esc, also puts back a divider it pushed. False, and nothing moves, if the
    /// split is not as the drag last left it (`held.1`), e.g. a pane split meanwhile: the hold is over.
    pub fn drag_held(&mut self, pane: u32, on: Axis, held: &mut (Node, Node), to: f32) -> bool {
        let Some(split) = self.border(pane, on, true).filter(|split| **split == held.1) else { return false };
        *split = held.0.clone();
        split.drag(pane, on, to);
        held.1 = split.clone();
        true
    }

    /// This node's span on `on` went from `was` to `now` (start and end, as shares of the dragged
    /// split): its dividers on `on` stay where they are, while each side keeps `MIN_SHARE`, e.g.
    /// 1 | 2 | 3 shrunk at its end: 3 shrinks, 1 and 2 keep their width.
    fn hold(&mut self, on: Axis, was: (f32, f32), now: (f32, f32)) {
        if was == now {
            return;
        }
        match self {
            Node::Leaf(_) => {}
            Node::Split { axis, a, b, .. } if *axis != on => {
                a.hold(on, was, now);
                b.hold(on, was, now);
            }
            Node::Split { ratio, a, b, .. } => {
                let at = was.0 + *ratio * (was.1 - was.0);
                *ratio = ((at - now.0) / (now.1 - now.0)).clamp(MIN_SHARE, 1.0 - MIN_SHARE);
                let to = now.0 + *ratio * (now.1 - now.0);
                a.hold(on, (was.0, at), (now.0, to));
                b.hold(on, (at, was.1), (to, now.1));
            }
        }
    }

    /// Evens out the divider that is `pane`'s right or bottom border, as `equalize` would its
    /// row: 1 | (2 | 3) at 1's border gives each a third; the split's other dividers off `on` keep theirs.
    /// False if there is no such divider or it did not move.
    pub fn even(&mut self, pane: u32, on: Axis) -> bool {
        let Some(split) = self.border(pane, on, true) else { return false };
        let was = split.clone();
        split.even_run(on);
        *split != was
    }

    /// `equalize` for the splits on `along` from here down, the others left as they are.
    fn even_run(&mut self, along: Axis) {
        if let Node::Split { axis, ratio, a, b } = self
            && *axis == along
        {
            let (first, second) = (a.run(along), b.run(along));
            *ratio = first / (first + second);
            a.even_run(along);
            b.even_run(along);
        }
    }

    /// Scales `pane`'s width (`on` is `Right`) or height by `by`, e.g. 1.2 for a fifth more, by
    /// moving the nearest split on that axis above it. Each side keeps `MIN_SHARE`; what a split
    /// at that limit could not give is asked of the next split above on the axis. False if no
    /// such split holds the pane, or none moved.
    pub fn scale(&mut self, pane: u32, on: Axis, by: f32) -> bool {
        // Not a number (a measure of nothing): no ratio may become one.
        if !by.is_finite() {
            return false;
        }
        let (mut left, mut moved) = (by, false);
        self.climb(pane, on, &mut |ratio, first| {
            // The pane's side of the split.
            let share = if first { *ratio } else { 1.0 - *ratio };
            let wanted = (share * left).clamp(MIN_SHARE, 1.0 - MIN_SHARE);
            let to = if first { wanted } else { 1.0 - wanted };
            moved |= (to - *ratio).abs() > f32::EPSILON;
            *ratio = to;
            left *= share / wanted;
            (left - 1.0).abs() < 1e-4
        });
        moved
    }

    /// What `scale` would do. `None`: no split on that axis holds the pane. Else whether one
    /// would move.
    pub fn scalable(&self, pane: u32, on: Axis, by: f32) -> Option<bool> {
        let (mut copy, mut splits) = (self.clone(), 0);
        copy.climb(pane, on, &mut |_, _| {
            splits += 1;
            false
        });
        (splits > 0).then(|| copy.scale(pane, on, by))
    }

    /// Visits the splits on `on` that hold `pane`, the nearest first, until `visit` says it is
    /// done. `visit` gets the split's ratio and whether the pane is in its first half.
    /// `None`: `pane` is not under this node. Else whether `visit` was done.
    fn climb(&mut self, pane: u32, on: Axis, visit: &mut dyn FnMut(&mut f32, bool) -> bool) -> Option<bool> {
        match self {
            Node::Leaf(id) => (*id == pane).then_some(false),
            Node::Split { axis, ratio, a, b } => {
                let (done, first) = match a.climb(pane, on, visit) {
                    Some(done) => (done, true),
                    None => (b.climb(pane, on, visit)?, false),
                };
                Some(done || (*axis == on && visit(ratio, first)))
            }
        }
    }

    /// Leaves `x` and `y` trade places. A tree that holds only one of them gets the other.
    pub fn swap(&mut self, x: u32, y: u32) {
        match self {
            Node::Leaf(id) if *id == x => *id = y,
            Node::Leaf(id) if *id == y => *id = x,
            Node::Leaf(_) => {}
            Node::Split { a, b, .. } => {
                a.swap(x, y);
                b.swap(x, y);
            }
        }
    }

    /// Evens out every split: panes side by side in a row (or stacked in a column) get equal
    /// shares, e.g. three in a row a third each.
    pub fn equalize(&mut self) {
        if let Node::Split { axis, ratio, a, b } = self {
            let (first, second) = (a.run(*axis), b.run(*axis));
            *ratio = first / (first + second);
            a.equalize();
            b.equalize();
        }
    }

    /// How many equal shares this node takes in a split along `along`: a split on the same axis
    /// is a run of its children; anything else is one.
    fn run(&self, along: Axis) -> f32 {
        match self {
            Node::Split { axis, a, b, .. } if *axis == along => a.run(along) + b.run(along),
            _ => 1.0,
        }
    }
}

#[cfg(test)]
impl Node {
    /// Every ratio is a number and leaves each side its least share: `MIN_SHARE`, or with more
    /// than ten panes in a row what `equalize` gives one (1 / the leaves). For the property
    /// tests of the tree and of the model.
    pub(crate) fn sound_ratios(&self) -> Result<(), String> {
        fn walk(node: &Node, least: f32) -> Result<(), String> {
            let Node::Split { ratio, a, b, .. } = node else { return Ok(()) };
            if !(least..=1.0 - least).contains(ratio) {
                return Err(format!("a split's ratio is {ratio}"));
            }
            walk(a, least).and_then(|_| walk(b, least))
        }
        walk(self, MIN_SHARE.min(1.0 / self.leaves().len() as f32) - 1e-6)
    }
}

#[cfg(test)]
mod tests {
    use super::{Axis, Axis::*, Cover, Dir, Node, Node::Leaf, Rect, Zone};

    #[test]
    fn a_pane_opened_or_closed_slides_its_edge_and_nothing_else_does() {
        let one = Leaf(1);
        let two = one.clone().insert(Some(1), 2, Right);
        let right = Rect { x: 0.5, y: 0., w: 0.5, h: 1. };
        let (opened, pane) = two.slid_from(&one).unwrap();
        assert_eq!(pane, 2);
        // Opened on the right: uncovered from the far side to the edge between them.
        assert_eq!(opened, Cover { rect: right, onto: Dir::Left });
        assert_eq!((opened.at(0.), opened.at(0.5), opened.at(1.).w), (right, Rect { w: 0.25, ..right }, 0.));
        // Closed: the one that stays is uncovered towards where the other went.
        let closed = one.slid_from(&two).unwrap().0;
        assert_eq!(closed, Cover { rect: right, onto: Dir::Right });
        assert_eq!(closed.at(0.5), Rect { x: 0.75, w: 0.25, ..right });
        // Halfway, what shows: the opened pane's far half; three quarters of the one that stays.
        let whole = Rect { x: 0., y: 0., w: 1., h: 1. };
        assert_eq!(opened.leaves(right, 0.5), Rect { x: 0.75, w: 0.25, ..right });
        assert_eq!(opened.leaves(Rect { w: 0.5, ..whole }, 0.5), Rect { w: 0.5, ..whole }, "the other, whole");
        assert_eq!(closed.leaves(whole, 0.5), Rect { w: 0.75, ..whole });
        // The first half closed: the edge goes left.
        assert_eq!(Leaf(2).slid_from(&two).unwrap().0.onto, Dir::Left);
        // Under another, in its half alone.
        let three = two.clone().insert(Some(2), 3, Down);
        let low = Cover { rect: Rect { y: 0.5, h: 0.5, ..right }, onto: Dir::Up };
        assert_eq!(three.slid_from(&two), Some((low, 3)));
        // Beside a split of the other axis: one edge moves.
        assert_eq!(Node::pair(Down, Leaf(2), Leaf(3)).slid_from(&three).map(|(_, id)| id), Some(1));
        // The same panes moved or resized, two at once, another tab's.
        let mut swapped = two.clone();
        swapped.swap(1, 2);
        let row = Node::pair(Right, Leaf(1), Node::pair(Right, Leaf(2), Leaf(3)));
        let rest = Node::pair(Right, Leaf(2), Leaf(3));
        let mut wider = two.clone();
        assert!(wider.resize(1, Dir::Right));
        for (now, was) in
            [(&two, &two), (&swapped, &two), (&wider, &two), (&three, &one), (&Leaf(9), &one), (&rest, &row)]
        {
            assert_eq!(now.slid_from(was), None, "{was:?} to {now:?}");
        }
    }

    #[test]
    fn a_drop_zone_is_the_centre_or_the_nearest_edge() {
        assert_eq!(Zone::at(0.5, 0.5), Zone::Center);
        assert_eq!(Zone::at(0.35, 0.65), Zone::Center);
        assert_eq!(Zone::at(0.1, 0.5), Zone::Left);
        assert_eq!(Zone::at(0.9, 0.5), Zone::Right);
        assert_eq!(Zone::at(0.5, 0.05), Zone::Top);
        assert_eq!(Zone::at(0.5, 0.95), Zone::Bottom);
        // A corner goes to the nearer edge.
        assert_eq!(Zone::at(0.1, 0.2), Zone::Left);
        assert_eq!(Zone::at(0.8, 0.9), Zone::Bottom);
    }

    #[test]
    fn split_can_put_the_new_leaf_first() {
        let mut tree = Leaf(1).insert(Some(1), 2, Right);
        assert!(tree.split(2, 3, Down, true));
        assert_eq!(tree, Node::pair(Right, Leaf(1), Node::pair(Down, Leaf(3), Leaf(2))));
        assert!(!tree.split(9, 4, Down, true));
    }

    #[test]
    fn insert_splits_the_given_leaf() {
        let tree = Leaf(1).insert(Some(1), 2, Right).insert(Some(1), 3, Down);
        // 1 is split down into 1/3; 2 stays to the right.
        assert_eq!(tree, Node::pair(Right, Node::pair(Down, Leaf(1), Leaf(3)), Leaf(2)));
    }

    #[test]
    fn insert_without_target_splits_the_root() {
        let tree = Leaf(1).insert(Some(1), 2, Right).insert(None, 3, Down).insert(Some(9), 4, Right);
        let top = Node::pair(Right, Leaf(1), Leaf(2));
        assert_eq!(tree, Node::pair(Right, Node::pair(Down, top, Leaf(3)), Leaf(4)));
    }

    #[test]
    fn remove_collapses_to_the_sibling() {
        let tree = Leaf(1).insert(Some(1), 2, Right).insert(Some(1), 3, Down);
        let tree = tree.remove(1).unwrap();
        assert_eq!(tree, Node::pair(Right, Leaf(3), Leaf(2)));
        assert_eq!(tree.remove(3).unwrap().remove(2), None);
    }

    #[test]
    fn neighbor_follows_the_shared_edge() {
        // 1 | 2
        //   | 3
        let tree = Leaf(1).insert(Some(1), 2, Right).insert(Some(2), 3, Down);
        assert_eq!(tree.neighbor(1, Dir::Right), Some(2)); // nearest 1's top edge
        assert_eq!(tree.neighbor(3, Dir::Left), Some(1));
        assert_eq!(tree.neighbor(2, Dir::Down), Some(3));
        assert_eq!(tree.neighbor(3, Dir::Up), Some(2));
        assert_eq!(tree.neighbor(1, Dir::Left), None);
        assert_eq!(tree.neighbor(9, Dir::Left), None);
    }

    fn widths(tree: &Node) -> Vec<(u32, f32, f32)> {
        let unit = Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
        tree.rects(unit).into_iter().map(|(id, r)| (id, (r.w * 100.0).round(), (r.h * 100.0).round())).collect()
    }

    /// Each leaf's width and height when the tree fills 1000 by 800.
    fn sizes(tree: &Node) -> Vec<(u32, f32, f32)> {
        let rects = tree.rects(Rect { x: 0.0, y: 0.0, w: 1000.0, h: 800.0 });
        rects.into_iter().map(|(id, r)| (id, r.w.round(), r.h.round())).collect()
    }

    #[test]
    fn scale_moves_the_nearest_split_on_each_axis() {
        // 1 | (2 | 3): the inner split moves, and 1 keeps its half.
        let mut row = Leaf(1).insert(Some(1), 2, Right).insert(Some(2), 3, Right);
        assert!(row.scale(3, Right, 1.4));
        assert_eq!(sizes(&row), [(1, 500., 800.), (2, 150., 800.), (3, 350., 800.)]);
        assert!(row.scale(2, Right, 2.0));
        assert_eq!(sizes(&row), [(1, 500., 800.), (2, 300., 800.), (3, 200., 800.)]);
        // (1 over 3) | 2: 3's width is the column's; its height is its own.
        let mut nested = Leaf(1).insert(Some(1), 2, Right).insert(Some(1), 3, Down);
        assert!(nested.scale(3, Right, 1.2));
        assert!(nested.scale(3, Down, 0.5));
        assert_eq!(sizes(&nested), [(1, 600., 600.), (3, 600., 200.), (2, 400., 800.)]);
    }

    #[test]
    fn scale_asks_the_next_split_above_for_what_the_nearest_could_not_give() {
        // 1 | (2 | 3) in 1000 pt: pane 3 has 250 and wants 600. The inner split stops at 90%
        // of its half; the outer one gives the rest.
        let mut row = Leaf(1).insert(Some(1), 2, Right).insert(Some(2), 3, Right);
        assert!(row.scale(3, Right, 600. / 250.));
        assert_eq!(sizes(&row), [(1, 333., 800.), (2, 67., 800.), (3, 600., 800.)]);
        // Shrinking carries too: pane 2 wants 20 of its 67, gets the inner minimum, and the
        // outer split takes the rest from the pair.
        assert!(row.scale(2, Right, 20. / 67.));
        let [(_, one, _), (_, two, _), (_, three, _)] = sizes(&row)[..] else { panic!() };
        assert!((one + two + three - 1000.).abs() <= 1. && two < 67. && one > 333., "{one} {two} {three}");
        // A split on the other axis between them is passed over.
        let mut nested = Leaf(1).insert(Some(1), 2, Right).insert(Some(2), 3, Down).insert(Some(3), 4, Right);
        assert!(nested.scale(4, Right, 3.0));
        let width = |tree: &Node, id| sizes(tree).iter().find(|(pane, ..)| *pane == id).map(|s| s.1);
        assert_eq!(width(&nested, 4), Some(750.), "250 × 3: inner to 90%, the outer split to 833");
        assert_eq!(width(&nested, 2), Some(833.));
    }

    #[test]
    fn scalable_says_what_scale_would_do_and_moves_nothing() {
        let mut tree = Leaf(1).insert(Some(1), 2, Right);
        assert_eq!(tree.scalable(2, Right, 1.5), Some(true));
        assert_eq!(tree.scalable(2, Down, 1.5), None, "the pane spans the tab's height");
        assert_eq!(tree.scalable(9, Right, 1.5), None, "no such pane");
        assert_eq!(Leaf(1).scalable(1, Right, 1.5), None, "a single pane");
        assert_eq!(sizes(&tree), [(1, 500., 800.), (2, 500., 800.)]);
        tree.scale(2, Right, 5.0);
        assert_eq!(tree.scalable(2, Right, 1.5), Some(false), "at the limit");
        assert_eq!(tree.scalable(2, Right, 0.5), Some(true));
    }

    #[test]
    fn scale_stops_at_the_minimum_share_and_needs_a_split_on_the_axis() {
        let mut tree = Leaf(1).insert(Some(1), 2, Right);
        assert!(tree.scale(2, Right, 5.0));
        assert_eq!(sizes(&tree), [(1, 100., 800.), (2, 900., 800.)]);
        assert!(!tree.scale(2, Right, 5.0), "at the limit");
        assert!(tree.scale(2, Right, 0.01));
        assert_eq!(sizes(&tree), [(1, 900., 800.), (2, 100., 800.)]);
        // Both panes span the tab's height: nothing to move.
        assert!(!tree.scale(2, Down, 0.5));
        assert!(!tree.scale(9, Right, 0.5), "no such pane");
        assert_eq!(sizes(&tree), [(1, 900., 800.), (2, 100., 800.)]);
    }

    #[test]
    fn resize_moves_the_nearest_split_on_that_axis_and_stops_at_the_minimum() {
        // 1 | 2
        //   | 3
        let mut tree = Leaf(1).insert(Some(1), 2, Right).insert(Some(2), 3, Down);
        // From 3, the nearest left/right split is the root: its boundary moves left, 1 shrinks.
        assert!(tree.resize(3, Dir::Left));
        assert_eq!(widths(&tree), [(1, 45.0, 100.0), (2, 55.0, 50.0), (3, 55.0, 50.0)]);
        // Up/down moves the 2/3 split only.
        assert!(tree.resize(3, Dir::Down));
        assert_eq!(widths(&tree), [(1, 45.0, 100.0), (2, 55.0, 55.0), (3, 55.0, 45.0)]);
        // 1 has no up/down split around it; an unknown pane has none at all.
        assert!(!tree.resize(1, Dir::Up));
        assert!(!tree.resize(9, Dir::Left));
        for _ in 0..30 {
            tree.resize(1, Dir::Left);
        }
        assert_eq!(widths(&tree)[0], (1, 10.0, 100.0));
        assert!(!tree.resize(1, Dir::Left));
    }

    #[test]
    fn a_split_at_its_limit_stops_and_its_parent_does_not_move_instead() {
        // 1 | 2 | 3, nested as 1 | (2 | 3).
        let mut tree = Leaf(1).insert(Some(1), 2, Right).insert(Some(2), 3, Right);
        // From 3, only the 2|3 border moves left, until 2 is at its minimum.
        for _ in 0..8 {
            assert!(tree.resize(3, Dir::Left));
        }
        assert_eq!(widths(&tree), [(1, 50.0, 100.0), (2, 5.0, 100.0), (3, 45.0, 100.0)]);
        // More presses do nothing: the 1|2 border is not 3's to move.
        assert!(!tree.resize(3, Dir::Left));
        assert!(!tree.resize(3, Dir::Left));
        assert_eq!(widths(&tree), [(1, 50.0, 100.0), (2, 5.0, 100.0), (3, 45.0, 100.0)]);
    }

    #[test]
    fn a_middle_pane_moves_its_right_border_however_the_tree_is_nested() {
        // 1 | 2 | 3 nested as 1 | (2 | 3), and 1 | 3 | 2 nested as (1 | 3) | 2.
        let right_heavy = Leaf(1).insert(Some(1), 2, Right).insert(Some(2), 3, Right);
        let left_heavy = Leaf(1).insert(Some(1), 2, Right).insert(Some(1), 3, Right);
        for (mut tree, middle) in [(right_heavy, 2), (left_heavy, 3)] {
            let right = |tree: &Node| {
                let unit = Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
                tree.rects(unit).into_iter().map(|(_, r)| r.x + r.w).collect::<Vec<_>>()[1]
            };
            let before = right(&tree);
            assert!(tree.resize(middle, Dir::Right));
            assert!(right(&tree) > before, "the middle pane's right border moves right");
            assert!(tree.resize(middle, Dir::Left));
            assert!(tree.resize(middle, Dir::Left));
            assert!(right(&tree) < before, "and left");
        }
        // The last pane of a row has no right border: its left one moves.
        let mut tree = Leaf(1).insert(Some(1), 2, Right);
        assert!(tree.resize(2, Dir::Left));
        assert_eq!(widths(&tree), [(1, 45.0, 100.0), (2, 55.0, 100.0)]);
    }

    #[test]
    fn swap_trades_two_leaves_and_keeps_the_splits() {
        let mut tree = Leaf(1).insert(Some(1), 2, Right).insert(Some(2), 3, Down);
        tree.resize(1, Dir::Left);
        tree.swap(1, 3);
        assert_eq!(tree.leaves(), [3, 2, 1]);
        assert_eq!(widths(&tree)[0], (3, 45.0, 100.0));
    }

    #[test]
    fn equalize_gives_panes_in_a_row_equal_shares() {
        // 1 | 2 | 3, with 3 split down into 3/4.
        let mut tree = Leaf(1).insert(Some(1), 2, Right).insert(Some(2), 3, Right).insert(Some(3), 4, Down);
        tree.resize(4, Dir::Up);
        tree.equalize();
        assert_eq!(widths(&tree), [(1, 33.0, 100.0), (2, 33.0, 100.0), (3, 33.0, 50.0), (4, 33.0, 50.0)]);
    }

    #[test]
    fn a_drag_moves_only_its_divider_and_the_others_keep_their_place() {
        // 1 | (2 | 3): the root's divider is 1's right border, the inner one 2's.
        let mut row = Leaf(1).insert(Some(1), 2, Right).insert(Some(2), 3, Right);
        assert_eq!(row.divider(), Some((1, Right)));
        assert!(row.drag(1, Right, 0.3));
        assert_eq!(sizes(&row), [(1, 300., 800.), (2, 450., 800.), (3, 250., 800.)], "3 keeps its width");
        assert!(row.drag(2, Right, 0.2));
        assert_eq!(sizes(&row), [(1, 300., 800.), (2, 140., 800.), (3, 560., 800.)], "1 keeps its width");
        // The last pane has no right border; an unknown pane none at all; nothing moves.
        assert!(!row.drag(3, Right, 0.5));
        assert!(!row.drag(9, Right, 0.5));
        assert!(!row.drag(1, Down, 0.5));
        assert!(!row.drag(1, Right, f32::NAN));
        assert_eq!(sizes(&row), [(1, 300., 800.), (2, 140., 800.), (3, 560., 800.)]);
    }

    #[test]
    fn a_drag_stops_at_the_minimum_share_and_then_pushes_the_next_divider() {
        let mut row = Leaf(1).insert(Some(1), 2, Right).insert(Some(2), 3, Right);
        assert!(row.drag(1, Right, -4.0));
        assert_eq!(sizes(&row)[0], (1, 100., 800.), "the key resize's least share");
        assert!(!row.drag(1, Right, 0.0), "at the limit");
        // Far right: 2 gets to its least, then 3 gives way; 1 stops at 90%.
        assert!(row.drag(1, Right, 2.0));
        assert_eq!(sizes(&row)[0], (1, 900., 800.));
        row.sound_ratios().unwrap();
        let [(_, _, _), (_, two, _), (_, three, _)] = sizes(&row)[..] else { panic!() };
        assert_eq!((two, three), (10., 90.), "each keeps a tenth of its split");
    }

    #[test]
    fn a_pushed_divider_moves_alone_and_a_held_drag_back_puts_it_back() {
        // 1 | ((2 | 3) | 4), borders at 500, 725 and 950 of 1000: 4 is at its least.
        let mut row = Leaf(1).insert(Some(1), 2, Right).insert(Some(2), 4, Right).insert(Some(2), 3, Right);
        let Node::Split { b, .. } = &mut row else { panic!() };
        let Node::Split { ratio, .. } = &mut **b else { panic!() };
        *ratio = 0.9;
        let widths = |row: &Node| sizes(row).iter().map(|s| s.1).collect::<Vec<_>>();
        assert_eq!(widths(&row), [500., 225., 225., 50.]);
        let (before, mut held) = (row.clone(), row.held(1, Right).unwrap());
        // 4 grows to keep its tenth and pushes its own divider; the one between 2 and 3 stays at 725.
        assert!(row.drag_held(1, Right, &mut held, 0.4));
        assert_eq!(widths(&row), [400., 325., 215., 60.]);
        // Back where it began, as Esc asks: every divider is where it was.
        assert!(row.drag_held(1, Right, &mut held, 0.5));
        assert_eq!(row, before);
        // The split changed by anything else: the hold is over, nothing moves.
        assert!(row.even(3, Right));
        let evened = row.clone();
        assert!(!row.drag_held(1, Right, &mut held, 0.3));
        assert_eq!(row, evened);
    }

    #[test]
    fn a_drag_at_a_nested_split_moves_that_split_alone() {
        // (1 over 3) | 2: 1's and 3's right border is the root's divider; 1's bottom the inner one.
        let mut tree = Leaf(1).insert(Some(1), 2, Right).insert(Some(1), 3, Down);
        assert!(tree.drag(3, Right, 0.6));
        assert_eq!(sizes(&tree), [(1, 600., 400.), (3, 600., 400.), (2, 400., 800.)]);
        assert!(tree.drag(1, Down, 0.25));
        assert_eq!(sizes(&tree), [(1, 600., 200.), (3, 600., 600.), (2, 400., 800.)]);
        assert!(!tree.drag(2, Down, 0.5), "2 spans the tab's height");
        // Each split's divider names a pane whose border it is.
        let Node::Split { a, .. } = &tree else { panic!() };
        assert_eq!((tree.divider(), a.divider(), Leaf(1).divider()), (Some((1, Right)), Some((1, Down)), None));
    }

    #[test]
    fn even_out_a_divider_as_equalize_would_its_row() {
        let mut row = Leaf(1).insert(Some(1), 2, Right).insert(Some(2), 3, Right).insert(Some(3), 4, Down);
        row.drag(1, Right, 0.2);
        row.drag(2, Right, 0.7);
        row.drag(3, Down, 0.8);
        assert!(row.even(2, Right));
        assert_eq!(sizes(&row), [(1, 200., 800.), (2, 400., 800.), (3, 400., 640.), (4, 400., 160.)]);
        assert!(row.even(1, Right));
        assert_eq!(sizes(&row), [(1, 333., 800.), (2, 333., 800.), (3, 333., 640.), (4, 333., 160.)], "3 over 4 kept");
        assert!(!row.even(1, Right), "even already");
        assert!(!row.even(4, Right), "no right border");
    }

    /// One change to a tree. A new leaf's id is the next unused one.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Op {
        Insert(Option<u32>, Axis),
        Split(u32, Axis, bool),
        Remove(u32),
        Resize(u32, Dir),
        Swap(u32, u32),
        Equalize,
        /// As the model drops a pane on another: an edge splits the target, the centre swaps.
        Drop(u32, u32, Zone),
        /// A fit: the pane's extent on the axis times this.
        Scale(u32, Axis, f32),
        /// A divider dragged to that share of its split, or evened out.
        Drag(u32, Axis, f32),
        Even(u32, Axis),
    }

    /// The ratios of the splits on `on` above `pane`, nearest first.
    fn above(tree: &Node, pane: u32, on: Axis) -> Option<Vec<f32>> {
        match tree {
            Node::Leaf(id) => (*id == pane).then(Vec::new),
            Node::Split { axis, ratio, a, b } => {
                let mut found = above(a, pane, on).or_else(|| above(b, pane, on))?;
                found.extend((*axis == on).then_some(*ratio));
                Some(found)
            }
        }
    }

    fn extent(tree: &Node, pane: u32, on: Axis) -> Option<f32> {
        let rects = tree.rects(Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 });
        rects.iter().find(|(id, _)| *id == pane).map(|(_, r)| if on == Right { r.w } else { r.h })
    }

    fn ratios(tree: &Node) -> Vec<f32> {
        match tree {
            Node::Leaf(_) => Vec::new(),
            Node::Split { ratio, a, b, .. } => [vec![*ratio], ratios(a), ratios(b)].concat(),
        }
    }

    /// The ops from an empty tree, with what must hold after each. The error names the op.
    fn run(ops: &[Op]) -> Result<(), String> {
        use super::MIN_SHARE;
        let (mut tree, mut next): (Option<Node>, u32) = (None, 0);
        // The leaves the tree must hold.
        let mut held: Vec<u32> = Vec::new();
        for (at, op) in ops.iter().enumerate() {
            let fail = |why: String| Err(format!("op {at} {op:?}: {why}"));
            let before = tree.clone();
            match *op {
                Op::Insert(beside, axis) => {
                    next += 1;
                    tree = Some(tree.take().map_or(Leaf(next), |root| root.insert(beside, next, axis)));
                    let split = beside.is_some_and(|beside| held.contains(&beside));
                    if split && !tree.as_ref().is_some_and(|t| t.is_split(beside.unwrap_or(0), next, axis, false)) {
                        return fail("the new leaf is not beside the one named".into());
                    }
                    held.push(next);
                }
                Op::Split(target, axis, first) => {
                    let Some(root) = &mut tree else { continue };
                    let done = root.split(target, next + 1, axis, first);
                    if done != held.contains(&target) || (done && !root.is_split(target, next + 1, axis, first)) {
                        return fail(format!("split said {done}"));
                    }
                    if done {
                        next += 1;
                        held.push(next);
                    }
                }
                Op::Remove(id) => {
                    tree = tree.take().and_then(|root| root.remove(id));
                    held.retain(|leaf| *leaf != id);
                }
                Op::Resize(pane, dir) => {
                    let Some(root) = &mut tree else { continue };
                    let moved = root.resize(pane, dir);
                    // A border at its limit may settle on it by a rounding's worth: that is no move.
                    let was = before.as_ref().map(ratios).unwrap_or_default();
                    if moved == ratios(root).iter().zip(&was).all(|(now, was)| (now - was).abs() < 1e-6) {
                        return fail(format!("resize said {moved}"));
                    }
                }
                Op::Swap(x, y) => {
                    // Only ids given out: a leaf must not take one a later leaf will get.
                    let Some(root) = tree.as_mut().filter(|_| x.max(y) <= next) else { continue };
                    let was = root.leaves();
                    root.swap(x, y);
                    let trade = |id: &u32| {
                        if *id == x {
                            y
                        } else if *id == y {
                            x
                        } else {
                            *id
                        }
                    };
                    // A tree that holds one of the two gets the other.
                    if root.leaves() != was.iter().map(trade).collect::<Vec<_>>() {
                        return fail(format!("{was:?} became {:?}", root.leaves()));
                    }
                    held = root.leaves();
                }
                Op::Equalize => {
                    let Some(root) = &mut tree else { continue };
                    root.equalize();
                    let once = root.clone();
                    root.equalize();
                    if *root != once {
                        return fail("a second equalize moved a split".into());
                    }
                }
                Op::Drop(source, target, zone) => {
                    let Some(root) = tree.take() else { continue };
                    if source == target || !held.contains(&source) || !held.contains(&target) {
                        tree = Some(root);
                        continue;
                    }
                    let (axis, first) = match zone {
                        Zone::Left => (Right, true),
                        Zone::Right => (Right, false),
                        Zone::Top => (Down, true),
                        Zone::Bottom => (Down, false),
                        Zone::Center => {
                            let mut root = root;
                            root.swap(source, target);
                            tree = Some(root);
                            continue;
                        }
                    };
                    let mut root =
                        if root.is_split(target, source, axis, first) { Some(root) } else { root.remove(source) };
                    let there = root.as_mut().is_some_and(|root| {
                        root.is_split(target, source, axis, first) || root.split(target, source, axis, first)
                    });
                    if !there || !root.as_ref().is_some_and(|root| root.is_split(target, source, axis, first)) {
                        return fail("the dropped pane is not where it was dropped".into());
                    }
                    tree = root;
                }
                Op::Scale(pane, on, by) => {
                    let Some(root) = &mut tree else { continue };
                    let (said, was) = (root.scalable(pane, on, by), extent(root, pane, on));
                    let moved = root.scale(pane, on, by);
                    if said.unwrap_or(false) != moved || (said.is_none() && Some(&*root) != before.as_ref()) {
                        return fail(format!("scalable said {said:?}, scale {moved}"));
                    }
                    // The pane has the size asked for, or every split that could give it more
                    // (or take more) is at its limit. Only of a factor that is a size.
                    if let (Some(was), Some(now), true) = (was, extent(root, pane, on), by.is_finite() && by > 0.0) {
                        let splits = above(root, pane, on).unwrap_or_default();
                        let exact = (now / was / by - 1.0).abs() < 2e-3;
                        let limit =
                            |ratio: &f32| (ratio - MIN_SHARE).abs() < 1e-6 || (ratio - (1.0 - MIN_SHARE)).abs() < 1e-6;
                        if !splits.is_empty() && !exact && !splits.iter().all(limit) {
                            return fail(format!("the pane is {} times its size, with splits {splits:?}", now / was));
                        }
                        if splits.is_empty() && now != was {
                            return fail("a pane with no split on the axis changed size".into());
                        }
                    }
                }
                Op::Drag(pane, on, to) => {
                    let Some(root) = &mut tree else { continue };
                    let moved = root.drag(pane, on, to);
                    let was = before.as_ref().map(ratios).unwrap_or_default();
                    if moved == (ratios(root) == was) {
                        return fail(format!("drag said {moved}"));
                    }
                    // The divider is where it was asked to be, or at its least share.
                    if let Some(Node::Split { ratio, .. }) = root.border(pane, on, true).map(|split| &*split)
                        && moved
                        && (ratio - to.clamp(MIN_SHARE, 1.0 - MIN_SHARE)).abs() > 1e-6
                    {
                        return fail(format!("the divider is at {ratio}"));
                    }
                }
                Op::Even(pane, on) => {
                    let Some(root) = &mut tree else { continue };
                    root.even(pane, on);
                    let once = root.clone();
                    if root.even(pane, on) || *root != once {
                        return fail("a second even moved a split".into());
                    }
                }
            }
            // Every leaf once, and no other.
            let mut leaves = tree.as_ref().map(Node::leaves).unwrap_or_default();
            leaves.sort_unstable();
            held.sort_unstable();
            if leaves != held || leaves.windows(2).any(|pair| pair[0] == pair[1]) {
                return fail(format!("the tree holds {leaves:?}, not {held:?}"));
            }
            let Some(root) = &tree else { continue };
            if let Err(why) = root.sound_ratios() {
                return fail(why);
            }
            // The panes tile the area, and a neighbour is another pane across a shared edge.
            let rects = root.rects(Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 });
            let area: f32 = rects.iter().map(|(_, r)| r.w * r.h).sum();
            if rects.iter().any(|(_, r)| r.w <= 0.0 || r.h <= 0.0 || r.x < -1e-4 || r.y < -1e-4)
                || (area - 1.0).abs() > 1e-3
            {
                return fail(format!("the panes do not tile the area: {rects:?}"));
            }
            for (pane, mine) in &rects {
                for dir in [Dir::Left, Dir::Right, Dir::Up, Dir::Down] {
                    let Some(other) = root.neighbor(*pane, dir) else { continue };
                    let Some((_, theirs)) = rects.iter().find(|(id, _)| *id == other && id != pane) else {
                        return fail(format!("pane {pane}'s neighbour {dir:?} is {other}"));
                    };
                    let gap = match dir {
                        Dir::Left => mine.x - (theirs.x + theirs.w),
                        Dir::Right => theirs.x - (mine.x + mine.w),
                        Dir::Up => mine.y - (theirs.y + theirs.h),
                        Dir::Down => theirs.y - (mine.y + mine.h),
                    };
                    if gap.abs() > 1e-3 {
                        return fail(format!("pane {pane}'s neighbour {dir:?}, {other}, does not touch it"));
                    }
                }
            }
        }
        Ok(())
    }

    /// An op as Rust, for a failure's report.
    fn code(op: &Op) -> String {
        match op {
            Op::Insert(beside, axis) => format!("Op::Insert({beside:?}, {axis:?})"),
            Op::Split(at, axis, first) => format!("Op::Split({at}, {axis:?}, {first})"),
            Op::Resize(pane, dir) => format!("Op::Resize({pane}, Dir::{dir:?})"),
            Op::Drag(pane, axis, to) if !to.is_finite() => format!("Op::Drag({pane}, {axis:?}, f32::NAN)"),
            Op::Drop(source, target, zone) => format!("Op::Drop({source}, {target}, Zone::{zone:?})"),
            Op::Scale(pane, axis, by) if by.is_nan() => format!("Op::Scale({pane}, {axis:?}, f32::NAN)"),
            Op::Scale(pane, axis, by) if by.is_infinite() => format!("Op::Scale({pane}, {axis:?}, f32::INFINITY)"),
            op => format!("Op::{op:?}"),
        }
    }

    /// Random splits, closes, resizes, swaps, drops, fits, drags and equalizes, in any order. A failure
    /// prints the least ops that still fail, as the argument of `run`.
    #[test]
    fn any_changes_in_any_order_leave_a_sound_tree() {
        use crate::fuzz::{self, Rng};
        let one = |seed: u64| {
            let mut rng = Rng::new(seed);
            // Ids near the ones in use: most name a leaf, some name none.
            let mut ops: Vec<Op> = Vec::new();
            for _ in 0..80 {
                let grown = ops.iter().filter(|op| matches!(op, Op::Insert(..) | Op::Split(..))).count() as u32;
                let leaf = |rng: &mut Rng| rng.below(grown as usize + 2) as u32;
                let axis = rng.pick(&[Right, Down]);
                let dir = rng.pick(&[Dir::Left, Dir::Right, Dir::Up, Dir::Down]);
                let by = rng.pick(&[1.2, 0.8, 2.0, 0.5, 1.0, 1.0001, 10.0, 0.01, 0.0, -1.0, f32::NAN, f32::INFINITY]);
                ops.push(match rng.below(14) {
                    0 | 1 => Op::Insert(rng.coin().then(|| leaf(&mut rng)), axis),
                    2 | 3 => Op::Split(leaf(&mut rng), axis, rng.coin()),
                    4 => Op::Remove(leaf(&mut rng)),
                    5 | 6 => Op::Resize(leaf(&mut rng), dir),
                    7 => Op::Swap(leaf(&mut rng), leaf(&mut rng)),
                    8 => Op::Equalize,
                    9 => {
                        let zone = rng.pick(&[Zone::Left, Zone::Right, Zone::Top, Zone::Bottom, Zone::Center]);
                        Op::Drop(leaf(&mut rng), leaf(&mut rng), zone)
                    }
                    10 | 11 => Op::Scale(leaf(&mut rng), axis, by),
                    12 => {
                        Op::Drag(leaf(&mut rng), axis, rng.pick(&[0.0, 0.05, 0.3, 0.5, 0.7, 0.95, 1.0, -1.0, f32::NAN]))
                    }
                    _ => Op::Even(leaf(&mut rng), axis),
                });
            }
            let fails = |ops: &[Op]| fuzz::caught(|| run(ops)).unwrap_or_else(Err).is_err();
            fails(&ops).then(|| {
                let least = fuzz::shrink(ops, fails);
                let why = fuzz::caught(|| run(&least)).unwrap_or_else(Err).err().unwrap_or_default();
                let ops: Vec<String> = least.iter().map(code).collect();
                format!("seed {seed}: {why}\n    run(&[{}]).unwrap();", ops.join(", "))
            })
        };
        if let Some(report) = fuzz::each_seed(0, 1_000, one) {
            panic!("{report}");
        }
    }
}
