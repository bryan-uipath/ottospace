//! Which block of a window's accessibility tree a point picks: the message, row, paragraph or
//! control under the pointer, and ↑/↓ to widen or narrow it through its ancestors. Pure: the
//! shell reads the tree and draws the outline. See `docs/ai/comment-anywhere.md`.

use crate::ax::{Frame, Node};

/// The smallest block, in points: anything smaller is a part of one (an icon, a line's run).
pub const MIN_W: f64 = 16.0;
pub const MIN_H: f64 = 12.0;
/// How far above a part its list or table item may be and still be taken for it.
pub const ITEM_REACH: usize = 4;

/// Never a block: text runs and images are parts; the window, a web area or a scroll area is all
/// of what shows.
const SKIP: &[&str] =
    &["AXStaticText", "AXInlineTextBox", "AXImage", "AXUnknown", "AXWindow", "AXWebArea", "AXScrollArea"];
/// Taken as they are, not for the item round them: what the user points at.
const CONTROLS: &[&str] = &[
    "AXButton",
    "AXLink",
    "AXTextField",
    "AXSearchField",
    "AXComboBox",
    "AXCheckBox",
    "AXRadioButton",
    "AXPopUpButton",
    "AXMenuButton",
    "AXSlider",
    "AXHeading",
    "AXDisclosureTriangle",
];
/// The children of these are items: a message of a list, a row of a table.
const LISTS: &[&str] = &["AXList", "AXTable", "AXOutline"];

/// A pick at a point: the chain of nodes from the window down to the deepest one holding it, and
/// the depths along it that can be a block. `at` is the one chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    /// Child indices from the window to the deepest node holding the point.
    pub path: Vec<usize>,
    /// Depths along `path` (0: the window) that can be a block, outermost first.
    pub depths: Vec<usize>,
    /// Index into `depths`.
    pub at: usize,
}

/// The block chosen: its path from the window, frame (global points, as read) and role.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub path: Vec<usize>,
    pub frame: Frame,
    pub role: String,
}

impl Pick {
    /// What a click at `point` (global points) takes in the window `root`, by the box rules:
    /// a control or a header as it is, a cell's row, a list item over its parts, else the deepest block.
    /// `None`: nothing there is a block, or the point is on a container's own blank space.
    pub fn at(root: &Node, point: [f64; 2]) -> Option<Pick> {
        let path = chain_at(root, point)?;
        let chain = nodes(root, &path)?;
        let deepest = chain.last()?;
        let blank = !deepest.children.is_empty() && !is_control(deepest) && !is_item(&chain, chain.len() - 1);
        if blank {
            return None;
        }
        let depths: Vec<usize> = (0..chain.len()).filter(|&d| is_block(chain[d])).collect();
        let start = *depths.last()?;
        let chosen = if is_control(chain[start]) || is_header(chain[start]) {
            start
        } else if let Some(row) = row_of_cell(&chain, start) {
            row
        } else {
            let reach = start.saturating_sub(ITEM_REACH);
            (reach..=start).rev().find(|&d| is_block(chain[d]) && is_item(&chain, d)).unwrap_or(start)
        };
        let at = depths.iter().position(|&d| d == chosen)?;
        Some(Pick { path, depths, at })
    }

    /// ↑: the next block round this one. False at the outermost.
    pub fn widen(&mut self) -> bool {
        let wider = self.at > 0;
        self.at -= usize::from(wider);
        wider
    }

    /// ↓: the next block inside this one, towards the point. False at the deepest.
    pub fn narrow(&mut self) -> bool {
        let narrower = self.at + 1 < self.depths.len();
        self.at += usize::from(narrower);
        narrower
    }

    /// The block chosen, read from `root`. `None` if the tree no longer has it.
    pub fn block(&self, root: &Node) -> Option<Block> {
        let path = self.path.get(..*self.depths.get(self.at)?)?.to_vec();
        let node = nodes(root, &path)?.pop()?;
        Some(Block { path, frame: node.frame?, role: node.role.clone() })
    }
}

/// The path to the deepest node whose frame holds `point`; of two as deep, the smaller. A node
/// with no frame is passed through to its children. `None`: the window does not hold it.
pub fn chain_at(root: &Node, point: [f64; 2]) -> Option<Vec<usize>> {
    // (path, area of its last framed node) of the best found so far.
    fn walk(node: &Node, point: [f64; 2], path: &mut Vec<usize>, area: f64, best: &mut Option<(Vec<usize>, f64)>) {
        let area = match node.frame {
            Some(f) if holds(&f, point) => f.w * f.h,
            Some(_) => return,
            None => area,
        };
        let better = best.as_ref().is_none_or(|(p, a)| path.len() > p.len() || (path.len() == p.len() && area < *a));
        if better {
            *best = Some((path.clone(), area));
        }
        for (i, child) in node.children.iter().enumerate() {
            path.push(i);
            walk(child, point, path, area, best);
            path.pop();
        }
    }
    root.frame.filter(|f| holds(f, point))?;
    let mut best = None;
    walk(root, point, &mut Vec::new(), f64::INFINITY, &mut best);
    best.map(|(path, _)| path)
}

/// The window, then each node along `path`. `None`: the tree has no such path.
fn nodes<'a>(root: &'a Node, path: &[usize]) -> Option<Vec<&'a Node>> {
    let mut chain = vec![root];
    for &i in path {
        chain.push(chain.last()?.children.get(i)?);
    }
    Some(chain)
}

fn holds(f: &Frame, [x, y]: [f64; 2]) -> bool {
    x >= f.x && x < f.x + f.w && y >= f.y && y < f.y + f.h
}

/// It can be a block: big enough, and not a part or all of what shows.
fn is_block(node: &Node) -> bool {
    let big = node.frame.is_some_and(|f| f.w >= MIN_W && f.h >= MIN_H);
    big && !SKIP.contains(&node.role.as_str())
}

fn is_control(node: &Node) -> bool {
    CONTROLS.contains(&node.role.as_str())
}

/// e.g. `AXCell` with subrole `AXSortButton`... any header: a column's or a row's.
fn is_header(node: &Node) -> bool {
    node.role.contains("Header") || node.subrole.as_deref().is_some_and(|s| s.contains("Header"))
}

/// The node at `depth` is an item of a list, a table or an outline: a row, or a list's child.
fn is_item(chain: &[&Node], depth: usize) -> bool {
    chain[depth].role == "AXRow" || depth > 0 && LISTS.contains(&chain[depth - 1].role.as_str())
}

/// A cell (not a header) at `depth` gives the row just above it.
fn row_of_cell(chain: &[&Node], depth: usize) -> Option<usize> {
    let cell = chain[depth];
    if cell.role != "AXCell" || is_header(cell) {
        return None;
    }
    let row = depth.checked_sub(1)?;
    (chain[row].role == "AXRow" && is_block(chain[row])).then_some(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(role: &str, frame: [f64; 4], children: Vec<Node>) -> Node {
        Node {
            role: role.into(),
            frame: Some(Frame { x: frame[0], y: frame[1], w: frame[2], h: frame[3] }),
            children,
            ..Node::default()
        }
    }

    fn window(children: Vec<Node>) -> Node {
        node("AXWindow", [0., 0., 800., 600.], children)
    }

    fn picked(root: &Node, point: [f64; 2]) -> Option<(String, Vec<usize>)> {
        let block = Pick::at(root, point)?.block(root)?;
        Some((block.role, block.path))
    }

    /// A chat: a web area holding a list of messages, each a group of a name and a text.
    fn chat() -> Node {
        let message = |y: f64| {
            node(
                "AXGroup",
                [20., y, 500., 60.],
                vec![
                    node("AXStaticText", [30., y + 5., 80., 14.], vec![]),
                    node(
                        "AXGroup",
                        [30., y + 22., 400., 30.],
                        vec![node("AXStaticText", [30., y + 22., 400., 14.], vec![])],
                    ),
                ],
            )
        };
        let list = node("AXList", [10., 40., 600., 300.], vec![message(40.), message(110.)]);
        window(vec![node("AXWebArea", [0., 0., 800., 600.], vec![list])])
    }

    #[test]
    fn a_point_in_a_message_picks_the_message_not_its_line() {
        // The text's group is 3 levels under the message: the item beats its parts.
        assert_eq!(picked(&chat(), [100., 130.]), Some(("AXGroup".into(), vec![0, 0, 1])));
    }

    #[test]
    fn widen_and_narrow_walk_the_blocks_along_the_chain() {
        let root = chat();
        let mut pick = Pick::at(&root, [100., 140.]).unwrap();
        assert_eq!(pick.block(&root).unwrap().path, vec![0, 0, 1]);
        assert!(pick.narrow());
        assert_eq!(pick.block(&root).unwrap().path, vec![0, 0, 1, 1]);
        assert!(!pick.narrow(), "the deepest block: the static text is a part");
        assert!(pick.widen() && pick.widen());
        assert_eq!(pick.block(&root).unwrap().role, "AXList");
        assert!(!pick.widen(), "the web area and the window are never blocks");
    }

    #[test]
    fn a_control_is_taken_as_it_is_inside_an_item() {
        let link = node("AXLink", [40., 75., 60., 14.], vec![node("AXStaticText", [40., 75., 60., 14.], vec![])]);
        let message = node("AXGroup", [20., 40., 500., 60.], vec![link]);
        let root = window(vec![node("AXList", [10., 40., 600., 300.], vec![message])]);
        assert_eq!(picked(&root, [50., 80.]), Some(("AXLink".into(), vec![0, 0, 0])));
    }

    #[test]
    fn a_cell_gives_its_row_but_a_header_cell_does_not() {
        let cell = |x: f64, y: f64, role: &str| node(role, [x, y, 100., 20.], vec![]);
        let header = node("AXRow", [0., 0., 300., 20.], vec![cell(0., 0., "AXCell"), cell(100., 0., "AXColumnHeader")]);
        let row = node("AXRow", [0., 20., 300., 20.], vec![cell(0., 20., "AXCell"), cell(100., 20., "AXCell")]);
        let root = window(vec![node("AXTable", [0., 0., 300., 200.], vec![header, row])]);
        assert_eq!(picked(&root, [150., 30.]), Some(("AXRow".into(), vec![0, 1])));
        assert_eq!(picked(&root, [150., 10.]), Some(("AXColumnHeader".into(), vec![0, 0, 1])));
    }

    #[test]
    fn a_containers_blank_space_picks_nothing() {
        // Right of the messages, inside the list: no child holds the point.
        assert_eq!(Pick::at(&chat(), [580., 300.]), None);
        // Outside the window.
        assert_eq!(Pick::at(&chat(), [900., 10.]), None);
    }

    #[test]
    fn a_tiny_or_skipped_node_is_passed_over_for_the_block_round_it() {
        // A 10x10 icon in a toolbar group: the group is the block.
        let icon = node("AXImage", [5., 5., 10., 10.], vec![]);
        let root = window(vec![node("AXGroup", [0., 0., 200., 30.], vec![icon])]);
        assert_eq!(picked(&root, [8., 8.]), Some(("AXGroup".into(), vec![0])));
    }

    #[test]
    fn of_two_nodes_as_deep_the_smaller_is_the_one_on_top() {
        let big = node("AXGroup", [0., 0., 400., 400.], vec![]);
        let small = node("AXGroup", [10., 10., 100., 100.], vec![]);
        let root = window(vec![big, small]);
        assert_eq!(chain_at(&root, [20., 20.]), Some(vec![1]));
    }

    #[test]
    fn a_node_with_no_frame_is_passed_through() {
        let mut group = node("AXGroup", [0., 0., 0., 0.], vec![node("AXButton", [10., 10., 80., 20.], vec![])]);
        group.frame = None;
        let root = window(vec![group]);
        assert_eq!(picked(&root, [20., 20.]), Some(("AXButton".into(), vec![0, 0])));
    }

    #[test]
    fn a_block_gone_from_a_tree_read_again_is_none() {
        let root = chat();
        let pick = Pick::at(&root, [100., 130.]).unwrap();
        assert_eq!(pick.block(&window(vec![])), None);
    }
}
