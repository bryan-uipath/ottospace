//! Which block of a window's accessibility tree a point picks: the message, row, paragraph or
//! control under the pointer, and ↑/↓ to widen or narrow it through its ancestors. Pure: the
//! shell reads the tree and draws the outline. See `docs/ai/comment-anywhere.md`.

use crate::ax::{Frame, Node};

/// The smallest block, in points: anything smaller is a part of one (an icon, a line's run).
pub(crate) const MIN_W: f64 = 16.0;
pub(crate) const MIN_H: f64 = 12.0;
/// How far above a part its list or table item may be and still be taken for it.
pub(crate) const ITEM_REACH: usize = 4;

/// Never a block: text runs and images are parts; the window, a web area or a scroll area is all
/// of what shows.
const SKIP: &[&str] =
    &["AXStaticText", "AXInlineTextBox", "AXImage", "AXUnknown", "AXWindow", "AXWebArea", "AXScrollArea"];
/// Taken as they are, not for the item round them: what the user points at.
const CONTROLS: &[&str] = &[
    "AXButton",
    "AXLink",
    "AXTextField",
    "AXTextArea",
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

/// A pick at a point: the blocks along the chain from the window down to the deepest node
/// holding it, outermost first, and the one chosen. A value of the tree it was made from: a tree
/// read again is picked again (paths move when nodes come and go).
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub blocks: Vec<Block>,
    /// Index into `blocks`.
    pub at: usize,
}

/// A block: its path from the window, frame (global points, as read) and role.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub path: Vec<usize>,
    pub frame: Frame,
    pub role: String,
}

impl Pick {
    /// What a click at `point` (global points) takes in the window `root`. From the deepest
    /// block up, within `ITEM_REACH`: a cell gives its row; else the nearest control, header or
    /// list item; else the deepest block. `None`: nothing there is a block, or the point is on
    /// the blank space of a container that is none of those.
    pub fn at(root: &Node, point: [f64; 2]) -> Option<Pick> {
        let path = chain_at(root, point)?;
        let chain = nodes(root, &path)?;
        let depths: Vec<usize> = (0..chain.len()).filter(|&d| is_block(chain[d])).collect();
        let start = *depths.last()?;
        let near = (start.saturating_sub(ITEM_REACH)..=start).rev().filter(|&d| is_block(chain[d]));
        let cell = near.clone().find(|&d| chain[d].role == "AXCell" && !is_header(chain[d]));
        let row = cell.and_then(|d| d.checked_sub(1)).filter(|&r| chain[r].role == "AXRow" && is_block(chain[r]));
        let taken = |d: &usize| is_control(chain[*d]) || is_header(chain[*d]) || is_item(&chain, *d);
        let chosen = row.or_else(|| near.clone().find(taken));
        // A container's own blank space: no child holds the point, and nothing round it is taken.
        if chosen.is_none() && !chain[chain.len() - 1].children.is_empty() {
            return None;
        }
        let chosen = chosen.unwrap_or(start);
        let blocks: Vec<Block> = depths
            .iter()
            .map(|&d| Block {
                path: path[..d].to_vec(),
                frame: chain[d].frame.unwrap_or_default(),
                role: chain[d].role.clone(),
            })
            .collect();
        let at = depths.iter().position(|&d| d == chosen)?;
        Some(Pick { blocks, at })
    }

    /// ↑: the next block round this one. False at the outermost.
    pub fn widen(&mut self) -> bool {
        let wider = self.at > 0;
        self.at -= usize::from(wider);
        wider
    }

    /// ↓: the next block inside this one, towards the point. False at the deepest.
    pub fn narrow(&mut self) -> bool {
        let narrower = self.at + 1 < self.blocks.len();
        self.at += usize::from(narrower);
        narrower
    }

    /// This pick, at the block `old` had chosen, if it is still round the point: the one of its role
    /// nearest in place and size, as paths move when nodes come and go.
    pub fn sized_as(mut self, old: &Pick) -> Pick {
        let old = old.block();
        let (was, off) = (old.frame, |a: f64, b: f64| (a - b).abs());
        let far = |f: Frame| off(f.x, was.x) + off(f.y, was.y) + off(f.w, was.w) + off(f.h, was.h);
        let alike = self.blocks.iter().enumerate().filter(|(_, block)| block.role == old.role);
        let nearest = alike.min_by(|(_, a), (_, b)| far(a.frame).total_cmp(&far(b.frame)));
        self.at = nearest.map_or(self.at, |(at, _)| at);
        self
    }

    /// The block chosen.
    pub fn block(&self) -> &Block {
        &self.blocks[self.at]
    }
}

/// The path to the deepest node whose own frame holds `point`; of two as deep, the smaller. A
/// node with no frame is passed through to its children, never chosen. `None`: the window does
/// not hold it.
pub(crate) fn chain_at(root: &Node, point: [f64; 2]) -> Option<Vec<usize>> {
    // (path, area) of the best found so far.
    fn walk(node: &Node, point: [f64; 2], path: &mut Vec<usize>, best: &mut Option<(Vec<usize>, f64)>) {
        match node.frame {
            Some(f) if f.contains(point[0], point[1]) => {
                let area = f.w * f.h;
                let better =
                    best.as_ref().is_none_or(|(p, a)| path.len() > p.len() || (path.len() == p.len() && area < *a));
                if better {
                    *best = Some((path.clone(), area));
                }
            }
            Some(_) => return,
            None => {}
        }
        for (i, child) in node.children.iter().enumerate() {
            path.push(i);
            walk(child, point, path, best);
            path.pop();
        }
    }
    root.frame.filter(|f| f.contains(point[0], point[1]))?;
    let mut best = None;
    walk(root, point, &mut Vec::new(), &mut best);
    best.map(|(path, _)| path)
}

/// The window, then each node along `path`. `None`: the tree has no such path.
pub(crate) fn nodes<'a>(root: &'a Node, path: &[usize]) -> Option<Vec<&'a Node>> {
    let mut chain = vec![root];
    for &i in path {
        chain.push(chain.last()?.children.get(i)?);
    }
    Some(chain)
}

/// It can be a block: big enough, and not a part or all of what shows.
fn is_block(node: &Node) -> bool {
    let big = node.frame.is_some_and(|f| f.w >= MIN_W && f.h >= MIN_H);
    big && !SKIP.contains(&node.role.as_str())
}

fn is_control(node: &Node) -> bool {
    CONTROLS.contains(&node.role.as_str())
}

/// A column's or a row's header: e.g. `AXColumnHeader`, or an `AXCell` with subrole `AXSortButton`.
fn is_header(node: &Node) -> bool {
    let sub = node.subrole.as_deref().unwrap_or_default();
    node.role.contains("Header") || sub.contains("Header") || sub == "AXSortButton"
}

/// The node at `depth` is an item of a list, a table or an outline: a row, or a list's child.
fn is_item(chain: &[&Node], depth: usize) -> bool {
    chain[depth].role == "AXRow" || depth > 0 && LISTS.contains(&chain[depth - 1].role.as_str())
}

/// A window on screen as the window server lists it, frontmost first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listed {
    /// Its `CGWindowID`.
    pub id: u32,
    pub pid: i32,
    /// 0 is an app's ordinary windows; menus, the Dock and overlays are above it.
    pub layer: i64,
    /// Global points.
    pub frame: Frame,
}

/// The highest layer comment mode picks from: floating panels (3) and system dialogs (8, macOS's
/// Force Quit). Its overlay sits one above; the Dock, menus and notifications are higher.
pub const TOP_LAYER: i64 = 8;

/// Whether `w` hides what is under it: an ordinary window, or a raised one up to `TOP_LAYER`, but one that
/// fills one of `displays` (their usable areas) is an app's clear overlay (a recorder's).
pub fn solid(w: &Listed, displays: &[Frame]) -> bool {
    w.layer == 0 || (1..=TOP_LAYER).contains(&w.layer) && !displays.iter().any(|d| w.frame.holds(d))
}

/// The layer of open menus: what is over them is the pointer's or the system's.
const MENU_LAYER: i64 = 101;

/// Whether `w` may hide a control from the user: as `solid`, or the Dock, a menu or a notification. Not one of
/// ottospace's own (`own`) up there: a ghost cursor's panel hides nothing.
pub fn hides(w: &Listed, own: i32, displays: &[Frame]) -> bool {
    let high = w.pid != own && (TOP_LAYER + 1..=MENU_LAYER).contains(&w.layer);
    solid(w, displays) || high && !displays.iter().any(|d| w.frame.holds(d))
}

/// The frontmost window up to `TOP_LAYER` holding `point`: of process `own`'s (ottospace), only one of
/// `picked` (its main one, the second display's; their trees the shell's), the code backdrop too, under layer 0; no window behind one is picked unseen.
/// A clear overlay is looked through (`solid`). `None`: the desktop, or another of ottospace's (a toast's card).
pub fn front_at(windows: &[Listed], point: [f64; 2], own: i32, picked: &[u32], displays: &[Frame]) -> Option<Listed> {
    let own_picked = |w: &Listed| picked.contains(&w.id);
    let seen = |w: &&Listed| solid(w, displays) || own_picked(w);
    let front = windows.iter().filter(seen).find(|w| w.frame.contains(point[0], point[1]));
    front.filter(|w| w.pid != own || own_picked(w)).copied()
}

/// A tree of `root` and `parts` listed flat (ottospace's own window: what it drew, as the shell
/// lists it): each part under the smallest one that holds it, larger first (of two the same, the
/// one listed first), siblings top to bottom. A part without a frame is left out.
pub fn nest(mut root: Node, parts: Vec<Node>) -> Node {
    let mut parts: Vec<Node> = parts.into_iter().filter(|p| p.frame.is_some()).collect();
    let area = |n: &Node| n.frame.map_or(0.0, |f| f.w * f.h);
    parts.sort_by(|a, b| area(b).total_cmp(&area(a)));
    // Each part's parent: the last placed before it that holds it, the smallest so far.
    let parents: Vec<Option<usize>> = (0..parts.len())
        .map(|i| {
            let frame = parts[i].frame.unwrap_or_default();
            (0..i).rev().find(|&j| parts[j].frame.is_some_and(|outer| outer.holds(&frame)))
        })
        .collect();
    let place = |n: &Node| n.frame.map_or((0.0, 0.0), |f| (f.y, f.x));
    let by_place = |a: &Node, b: &Node| place(a).partial_cmp(&place(b)).unwrap_or(std::cmp::Ordering::Equal);
    // Children are taken from the last part back: a parent always comes before its children.
    let mut kids: Vec<Vec<Node>> = vec![Vec::new(); parts.len()];
    let mut top = Vec::new();
    for i in (0..parts.len()).rev() {
        let mut part = std::mem::take(&mut parts[i]);
        part.children.extend(std::mem::take(&mut kids[i]));
        part.children.sort_by(by_place);
        match parents[i] {
            Some(j) => kids[j].push(part),
            None => top.push(part),
        }
    }
    root.children.extend(top);
    root.children.sort_by(by_place);
    root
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
        let block = Pick::at(root, point)?.block().clone();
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
        // Inside the text's group, 2 levels under the message: the item beats its parts.
        assert_eq!(picked(&chat(), [100., 140.]), Some(("AXGroup".into(), vec![0, 0, 1])));
        // Below the text's one line, in its group's blank space: still the message.
        assert_eq!(picked(&chat(), [100., 150.]), Some(("AXGroup".into(), vec![0, 0, 1])));
    }

    #[test]
    fn widen_and_narrow_walk_the_blocks_along_the_chain() {
        let root = chat();
        let mut pick = Pick::at(&root, [100., 140.]).unwrap();
        assert_eq!(pick.block().path, vec![0, 0, 1]);
        assert!(pick.narrow());
        assert_eq!(pick.block().path, vec![0, 0, 1, 1]);
        assert!(!pick.narrow(), "the deepest block: the static text is a part");
        assert!(pick.widen() && pick.widen());
        assert_eq!(pick.block().role, "AXList");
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
    fn parts_listed_flat_nest_by_what_holds_them_and_a_row_is_picked() {
        // ottospace's window: a pane, its rows in a list, a button in the status bar, and a
        // control as large as the pane, listed after it.
        let row = |y: f64, text: &str| {
            let mut n = node("AXRow", [10., y, 380., 18.], vec![]);
            n.value = Some(text.into());
            n
        };
        let parts = vec![
            row(58., "two"),
            node("AXButton", [770., 580., 20., 14.], vec![]),
            node("AXGroup", [0., 0., 400., 560.], vec![]),
            row(40., "one"),
            node("AXList", [10., 30., 380., 500.], vec![]),
            node("AXButton", [0., 0., 400., 560.], vec![]),
        ];
        let root = nest(window(vec![]), parts);
        let roles = |n: &Node| n.children.iter().map(|c| c.role.clone()).collect::<Vec<_>>();
        assert_eq!(roles(&root), ["AXGroup", "AXButton"], "the pane, then the status bar's button");
        let pane = &root.children[0];
        assert_eq!(roles(pane), ["AXButton"], "the pane's own control, under the pane listed first");
        let list = &pane.children[0].children[0];
        assert_eq!(
            list.children.iter().map(|r| r.value.clone().unwrap_or_default()).collect::<Vec<_>>(),
            ["one", "two"]
        );
        assert_eq!(picked(&root, [50., 60.]), Some(("AXRow".into(), vec![0, 0, 0, 1])));
        assert_eq!(picked(&root, [775., 585.]), Some(("AXButton".into(), vec![1])));
    }

    #[test]
    fn the_window_under_a_point_is_the_frontmost_ordinary_one_or_ottospaces_main() {
        let at = |id, pid, layer, x| Listed { id, pid, layer, frame: Frame::new(x, 0., 100., 100.) };
        // Front to back: ottospace's overlay (over dialogs, layer 9), a menu (25), a chat, a browser
        // half behind it, ottospace's main window over a mail window, another of its own over a note.
        let windows = [
            at(1, 99, TOP_LAYER + 1, 0.),
            at(2, 10, 25, 0.),
            at(3, 20, 0, 0.),
            at(4, 30, 0, 50.),
            at(5, 99, 0, 200.),
            at(6, 40, 0, 200.),
            at(7, 99, 0, 400.),
            at(8, 50, 0, 400.),
        ];
        assert_eq!(front_at(&windows, [60., 10.], 99, &[5], &[]).map(|w| w.id), Some(3));
        assert_eq!(front_at(&windows, [120., 10.], 99, &[5], &[]).map(|w| w.id), Some(4));
        assert_eq!(front_at(&windows, [250., 10.], 99, &[5], &[]).map(|w| w.id), Some(5), "Taloplex's own");
        assert_eq!(front_at(&windows, [250., 10.], 99, &[], &[]), None, "never the mail window behind Taloplex's");
        assert_eq!(front_at(&windows, [450., 10.], 99, &[5], &[]), None, "never the note behind its other window");
        assert_eq!(front_at(&windows, [600., 10.], 99, &[5], &[]), None);
    }

    /// A menu or a notification hides a control; ottospace's cursor panel, an app's clear overlay and the pointer do not.
    #[test]
    fn what_floats_over_a_window_hides_its_controls() {
        let display = Frame::new(0., 0., 1600., 1000.);
        let hides = |pid, layer, frame| hides(&Listed { id: 1, pid, layer, frame }, 99, &[display]);
        let part = Frame::new(0., 0., 300., 100.);
        assert!(hides(20, 0, part) && hides(20, 25, part) && hides(20, MENU_LAYER, part));
        assert!(!hides(99, TOP_LAYER + 1, part) && !hides(20, 20, display) && !hides(20, 2_000, part));
    }

    /// The second display's: its rail (3) over all, its code backdrop (-1) under every app.
    #[test]
    fn the_second_displays_windows_are_picked_where_no_app_is_over_them() {
        let at = |id, pid, layer, frame| Listed { id, pid, layer, frame };
        let screen = Frame::new(0., 0., 1920., 1080.);
        let windows = [
            at(1, 99, 3, Frame::new(1860., 0., 60., 1080.)),
            at(2, 20, 0, Frame::new(0., 0., 800., 1080.)),
            at(3, 99, -1, screen),
        ];
        let picked = |x, own: &[u32]| front_at(&windows, [x, 50.], 99, own, &[screen]).map(|w| w.id);
        assert_eq!([1900., 100., 1000.].map(|x| picked(x, &[1, 3])), [Some(1), Some(2), Some(3)]);
        assert_eq!(picked(1000., &[1]), None, "one not named is not picked");
    }

    #[test]
    fn a_dialog_or_panel_over_a_window_is_picked_but_no_clear_overlay_or_menu() {
        let at = |id, pid, layer, frame| Listed { id, pid, layer, frame };
        let small = Frame::new(0., 0., 100., 100.);
        let screen = Frame::new(0., 0., 1920., 1080.);
        // Notification Center's clear window (21), Force Quit (8), a recorder's overlay under the
        // menu bar (3), a floating panel (3), ottospace's toast (3), the browser under them all.
        let windows = [
            at(1, 10, 21, screen),
            at(2, 20, 8, small),
            at(3, 30, 3, Frame::new(0., 25., 1920., 1055.)),
            at(4, 40, 3, Frame::new(200., 0., 100., 100.)),
            at(6, 99, 3, Frame::new(400., 0., 100., 100.)),
            at(5, 50, 0, screen),
        ];
        let usable = [Frame::new(0., 25., 1920., 1055.)];
        let picked = |x| front_at(&windows, [x, 50.], 99, &[], &usable).map(|w| w.id);
        assert_eq!((picked(50.), picked(250.), picked(600.)), (Some(2), Some(4), Some(5)));
        assert_eq!(picked(450.), None, "never the browser behind Taloplex's own card");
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
    fn the_nearest_control_beats_the_item_round_it() {
        // AXList > AXRow > AXButton > AXGroup > text: the button, not the row.
        let inner = node("AXGroup", [20., 20., 60., 20.], vec![node("AXStaticText", [20., 20., 60., 14.], vec![])]);
        let button = node("AXButton", [20., 20., 80., 30.], vec![inner]);
        let row = node("AXRow", [0., 0., 300., 60.], vec![button]);
        let root = window(vec![node("AXList", [0., 0., 300., 200.], vec![row])]);
        assert_eq!(picked(&root, [30., 25.]), Some(("AXButton".into(), vec![0, 0, 0])));
        // A text area in a row is taken as it is.
        let area = node("AXTextArea", [10., 10., 100., 40.], vec![]);
        let root =
            window(vec![node("AXList", [0., 0., 300., 200.], vec![node("AXRow", [0., 0., 300., 60.], vec![area])])]);
        assert_eq!(picked(&root, [20., 20.]), Some(("AXTextArea".into(), vec![0, 0, 0])));
    }

    #[test]
    fn a_cell_gives_its_row_even_from_a_field_inside_it() {
        // Finder's list view: the name is a text field in a cell.
        let field = node("AXTextField", [20., 20., 80., 16.], vec![]);
        let cell = node("AXCell", [0., 20., 120., 20.], vec![field]);
        let row = node("AXRow", [0., 20., 300., 20.], vec![cell]);
        let root = window(vec![node("AXTable", [0., 0., 300., 200.], vec![row])]);
        assert_eq!(picked(&root, [30., 25.]), Some(("AXRow".into(), vec![0, 0])));
    }

    #[test]
    fn a_sort_button_cell_is_a_header() {
        let mut header = node("AXCell", [0., 0., 100., 20.], vec![]);
        header.subrole = Some("AXSortButton".into());
        let row = node("AXRow", [0., 0., 300., 20.], vec![header]);
        let root = window(vec![node("AXTable", [0., 0., 300., 200.], vec![row])]);
        assert_eq!(picked(&root, [10., 10.]), Some(("AXCell".into(), vec![0, 0, 0])));
    }

    #[test]
    fn a_frameless_leaf_never_hides_what_holds_the_point() {
        let mut empty = node("AXGroup", [0., 0., 0., 0.], vec![node("AXGroup", [0., 0., 0., 0.], vec![])]);
        empty.frame = None;
        empty.children[0].frame = None;
        let root = window(vec![node("AXButton", [10., 10., 80., 20.], vec![]), empty]);
        assert_eq!(picked(&root, [20., 20.]), Some(("AXButton".into(), vec![0])));
    }
}
