//! Accessibility trees as plain data, and the rules sneak mode and agents build on: which nodes
//! a user can act on, and the keyboard labels they get. The shell reads trees; nothing here does I/O.

use serde::{Deserialize, Serialize};

use crate::model::PaneId;

/// A rect in points, top-left origin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Frame {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn intersects(&self, other: &Frame) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }

    /// Whether `other` is inside it, edges shared.
    pub(crate) fn holds(&self, other: &Frame) -> bool {
        self.x <= other.x
            && self.y <= other.y
            && self.x + self.w >= other.x + other.w
            && self.y + self.h >= other.y + other.h
    }

    pub fn clip(&self, to: &Frame) -> Frame {
        let (x, y) = (self.x.max(to.x), self.y.max(to.y));
        let (r, b) = ((self.x + self.w).min(to.x + to.w), (self.y + self.h).min(to.y + to.h));
        Frame { x, y, w: (r - x).max(0.0), h: (b - y).max(0.0) }
    }

    /// Its left, top, width and height, as shares of `area`.
    pub fn share(&self, area: Frame) -> [f32; 4] {
        [(self.x - area.x) / area.w, (self.y - area.y) / area.h, self.w / area.w, self.h / area.h].map(|v| v as f32)
    }
}

/// One accessibility element. Strings are truncated (see [`MAX_TEXT`]); a missing or unreadable
/// attribute is `None`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Node {
    /// e.g. `AXButton`. Empty if the app did not say.
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subrole: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Global screen coordinates, as AX reports them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Frame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// e.g. `AXPress`, `AXShowMenu`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<String>,
    /// For the inspector, never in `ax_tree`'s reply: the developer's id (`AXIdentifier`), the
    /// node has the keyboard (`AXFocused`), its value can be set.
    #[serde(default, skip_serializing)]
    pub identifier: Option<String>,
    #[serde(default, skip_serializing)]
    pub focused: bool,
    #[serde(default, skip_serializing)]
    pub settable: bool,
    /// The id an act names the node by: a web page's (`web_click`), DevTools' `backendDOMNodeId`;
    /// an app's control (`app_press`, `app_set`), `agent_mode::app_refs`'s.
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
}

/// Bounds on a walk. Browser and Electron windows have trees of many thousands of nodes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    /// Nodes deeper than this are not read. The window is depth 0.
    pub depth: usize,
    pub nodes: usize,
    /// How long the whole walk may take, in milliseconds; it stops there (`Truncated::timeout`).
    /// None: no bound but the per-call timeout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub millis: Option<u64>,
}

impl Default for Limits {
    fn default() -> Self {
        Self { depth: 40, nodes: 3000, millis: None }
    }
}

/// Why a tree is incomplete. All false: it is the whole tree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Truncated {
    /// Some node at the depth limit had children.
    pub depth: bool,
    /// The node limit was reached.
    pub nodes: bool,
    /// The app did not answer in time (busy or hung), or the walk ran out of its time; it stopped there.
    pub timeout: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tree {
    pub root: Node,
    /// Nodes read, root included.
    pub count: usize,
    pub truncated: Truncated,
}

/// The part of a tree a read gives (`app_read`'s `root`, `query`): the subtree of node `root` (a web
/// page's `ref`), or of the first node, in reading order, whose name has `query` in it (any case).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pick {
    pub root: Option<u64>,
    pub query: Option<String>,
}

impl Pick {
    pub fn is_none(&self) -> bool {
        self.root.is_none() && self.query.is_none()
    }

    /// Refused before any read: both, or an empty query.
    pub fn check(&self) -> Result<(), String> {
        match (self.root, self.query.as_deref()) {
            (Some(_), Some(_)) => Err("root or query, not both".into()),
            (_, Some("")) => Err("an empty query".into()),
            _ => Ok(()),
        }
    }
}

/// `text` for a match in any case: lower case, a final sigma as any other (`ΟΣ` in `ΟΣΑ`).
pub(crate) fn folded(text: &str) -> String {
    text.to_lowercase().replace('ς', "σ")
}

/// `tree`'s part `pick`, within `limits` from the node picked (its depth 0). A tree read partly
/// stays marked so. e.g. a page's properties panel, not the whole page.
pub fn pick(tree: Tree, pick: &Pick, limits: Limits) -> Result<Tree, String> {
    pick.check()?;
    if pick.is_none() {
        return Ok(tree);
    }
    if limits.nodes == 0 {
        return Err("nodes: at least 1 with root or query".into());
    }
    let query = pick.query.as_deref().map(folded);
    let path = flatten(&tree.root)
        .into_iter()
        .find(|f| match (pick.root, query.as_deref()) {
            (Some(root), _) => f.node.reference == Some(root),
            (_, query) => f.node.title.as_deref().is_some_and(|title| query.is_some_and(|q| folded(title).contains(q))),
        })
        .map(|f| f.path);
    let Some(path) = path else {
        return Err(match pick.root {
            Some(root) => format!("no node {root} in the tree read"),
            None => "no node's name has the query in it".into(),
        });
    };
    // Moved out, not copied: a large subtree is cut in place.
    let mut root = tree.root;
    for i in path {
        root = std::mem::take(&mut root.children[i]);
    }
    Ok(cut(root, limits, tree.truncated))
}

/// `root`'s tree cut to `limits` (its depth 0), of a tree read as `truncated` says.
pub fn cut(mut root: Node, limits: Limits, mut truncated: Truncated) -> Tree {
    let mut count = 0;
    trim(&mut root, 0, limits, &mut count, &mut truncated);
    Tree { root, count, truncated }
}

/// `node` and its children cut to `limits`: depth from where the walk began, nodes in reading order.
fn trim(node: &mut Node, depth: usize, limits: Limits, count: &mut usize, truncated: &mut Truncated) {
    *count += 1;
    if depth >= limits.depth {
        truncated.depth |= !node.children.is_empty();
        node.children.clear();
        return;
    }
    let mut kept = 0;
    for child in &mut node.children {
        if *count >= limits.nodes {
            truncated.nodes = true;
            break;
        }
        trim(child, depth + 1, limits, count, truncated);
        kept += 1;
    }
    node.children.truncate(kept);
}

/// Longest string kept per attribute, in characters.
pub const MAX_TEXT: usize = 120;

/// `text` cut to `max` characters, with `…` marking the cut. e.g. a text area's whole document.
pub fn truncate(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// A node and where it is: child indices from the root (the root's path is empty).
#[derive(Debug, PartialEq)]
pub struct Flat<'a> {
    pub path: Vec<usize>,
    pub node: &'a Node,
}

/// Every node, in reading (pre-) order.
pub fn flatten(root: &Node) -> Vec<Flat<'_>> {
    fn walk<'a>(node: &'a Node, path: &mut Vec<usize>, out: &mut Vec<Flat<'a>>) {
        out.push(Flat { path: path.clone(), node });
        for (i, child) in node.children.iter().enumerate() {
            path.push(i);
            walk(child, path, out);
            path.pop();
        }
    }
    let mut out = Vec::new();
    walk(root, &mut Vec::new(), &mut out);
    out
}

/// Actions that do what a click would. Not `AXShowMenu`: web views put it on nearly everything.
const PRESS: &[&str] = &["AXPress", "AXPick", "AXConfirm", "AXOpen"];
/// Roles that take typing or a value even without a press action.
const INPUT: &[&str] = &["AXTextField", "AXTextArea", "AXComboBox", "AXSearchField", "AXSlider"];

/// A node with an action that does what a click would.
pub fn presses(node: &Node) -> bool {
    node.actions.iter().any(|a| PRESS.contains(&a.as_str()))
}

/// A node the user can act on: it presses like a button or takes input, is not disabled, and has
/// an area on screen to put a label on.
pub fn is_interactive(node: &Node) -> bool {
    let acts = presses(node) || INPUT.contains(&node.role.as_str());
    let visible = node.frame.is_some_and(|f| f.w > 0.0 && f.h > 0.0);
    acts && visible && node.enabled != Some(false)
}

/// Home row first, then the keys above it: the order labels are handed out in.
pub const ALPHABET: &str = "asdfghjklqwertyuiop";

/// `n` distinct labels from `alphabet`, none a prefix of another, so a label is chosen as soon
/// as it is typed. Short labels go first; e.g. 3 letters, 4 targets: `s d aa as`.
pub fn labels(n: usize, alphabet: &str) -> Vec<String> {
    let letters: Vec<char> = alphabet.chars().collect();
    if n == 0 || letters.is_empty() {
        return Vec::new();
    }
    // Breadth first: replace the shortest label with its one-letter extensions until there are
    // enough. One letter cannot make two prefix-free labels, so it labels one target.
    let mut queue = std::collections::VecDeque::from([String::new()]);
    while queue[0].is_empty() || (queue.len() < n && letters.len() > 1) {
        let prefix = queue.pop_front().unwrap_or_default();
        queue.extend(letters.iter().map(|c| format!("{prefix}{c}")));
    }
    queue.into_iter().take(n).collect()
}

/// What a label activates.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Source {
    /// A hosted app's accessibility node, by path from its window: activating it presses the node.
    /// `at`: its frame as read, from the window's top left, which a press checks again.
    App {
        pane: PaneId,
        path: Vec<usize>,
        role: String,
        #[serde(skip_serializing)]
        at: Frame,
    },
    /// One of ottospace's own controls, by an id the shell picks (e.g. `rail:apps`): activating it
    /// does what clicking it does.
    Own { id: String },
}

/// Something a label can go on, in ottospace window coordinates.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Target {
    pub frame: Frame,
    pub source: Source,
    /// Where a sneak label for it may be drawn: what its scroll area or pane shows. None: anywhere.
    #[serde(skip)]
    pub clip: Option<Frame>,
    /// The control's own key: sneak mode gives it no letters (`sneak::assign`). In the state only
    /// a key its pill says.
    #[serde(skip_serializing_if = "shows_none")]
    pub key: Option<Shortcut>,
    /// On the side rail's display, its frames from that display's top left: labelled after the window's own.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub beside: bool,
}

fn shows_none(key: &Option<Shortcut>) -> bool {
    !matches!(key, Some(Shortcut::Key(_)))
}

/// A control's key, which sneak mode shows in place of a label. In the state, its text.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Shortcut {
    /// Its key as the docs write it, e.g. `⌃⌘B`: its pill says it.
    Key(String),
    /// The control draws its key already (Home's key caps): no pill.
    Drawn,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Labelled {
    pub label: String,
    #[serde(flatten)]
    pub target: Target,
    /// Sneak mode's only: where the label is drawn (`sneak::place`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pill: Option<Frame>,
}

impl Labelled {
    /// What its pill says: its letters, or its control's key.
    pub fn text(&self) -> &str {
        match &self.target.key {
            Some(Shortcut::Key(key)) => key,
            _ => &self.label,
        }
    }
}

/// A hosted window's interactive nodes as targets. `window` is its frame (global) when read;
/// `crop` the title-bar height cut off its stream; `content` the pane area showing the rest, in
/// ottospace window coordinates. The stream shows the window unscaled from its top left, as the
/// live window sits, so a window that refused the pane's size is cut off or leaves a gap. Nodes
/// the pane does not show (e.g. traffic lights in a cropped bar) are left out.
pub fn app_targets(pane: PaneId, root: &Node, window: Frame, crop: f64, content: Frame) -> Vec<Target> {
    flatten(root)
        .into_iter()
        .filter(|f| is_interactive(f.node))
        .filter_map(|f| {
            let g = f.node.frame?;
            let frame = on_pane(g, window, crop, content)?;
            let at = Frame { x: g.x - window.x, y: g.y - window.y, ..g };
            let source = Source::App { pane, path: f.path, role: f.node.role.clone(), at };
            Some(Target { beside: false, frame, source, clip: None, key: None })
        })
        .collect()
}

/// Where a node's frame `g` (global) shows on its pane, as `app_targets` places it. Clipped to
/// what shows (the pane, and no more than the window), so a partly scrolled-out control is
/// placed where it shows. None: it does not show.
pub fn on_pane(g: Frame, window: Frame, crop: f64, content: Frame) -> Option<Frame> {
    let shown = shown(window, crop, content);
    let window = Frame { y: window.y + crop, h: window.h - crop, ..window };
    let frame = Frame { x: content.x + g.x - window.x, y: content.y + g.y - window.y, ..g };
    frame.intersects(&shown).then(|| frame.clip(&shown))
}

/// The part of the pane `content` that shows the window: no more than the window, below `crop`.
pub fn shown(window: Frame, crop: f64, content: Frame) -> Frame {
    Frame { w: content.w.min(window.w), h: content.h.min(window.h - crop), ..content }
}

/// Top to bottom, then left to right.
pub fn reading_order(targets: &mut [Target]) {
    targets.sort_by(|a, b| a.frame.y.total_cmp(&b.frame.y).then(a.frame.x.total_cmp(&b.frame.x)));
}

/// Labels for targets from any source, in one namespace for the whole window. Reading order (top
/// to bottom, then left to right) hands them out, so a control keeps its label while the targets
/// above and left of it stay the same.
pub fn assign(mut targets: Vec<Target>, alphabet: &str) -> Vec<Labelled> {
    reading_order(&mut targets);
    let labels = labels(targets.len(), alphabet);
    targets.into_iter().zip(labels).map(|(target, label)| Labelled { label, target, pill: None }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pick_gives_one_subtree_within_its_limits() {
        let leaf = |title: &str, reference: u64| Node {
            role: "button".into(),
            title: Some(title.into()),
            reference: Some(reference),
            ..Node::default()
        };
        let panel = Node {
            role: "region".into(),
            title: Some("Properties".into()),
            reference: Some(2),
            children: vec![leaf("Name", 3), leaf("Save", 4)],
            ..Node::default()
        };
        let tree = Tree {
            root: Node {
                role: "document".into(),
                children: vec![leaf("Properties help", 1), panel.clone()],
                ..Node::default()
            },
            count: 6,
            truncated: Truncated::default(),
        };
        let all = Limits::default();
        let by = |root: Option<u64>, query: Option<&str>, limits: Limits| {
            pick(tree.clone(), &Pick { root, query: query.map(str::to_string) }, limits)
        };
        // None: the tree as read.
        assert_eq!(by(None, None, all), Ok(tree.clone()));
        // By ref, and by name (any case): the first in reading order whose name has it, a button's
        // "Properties help" before the region.
        assert_eq!(by(Some(2), None, all).map(|t| (t.root, t.count)), Ok((panel.clone(), 3)));
        assert_eq!(by(None, Some("SAVE"), all).map(|t| t.root.reference), Ok(Some(4)));
        assert_eq!(by(None, Some("properties"), all).map(|t| t.root.reference), Ok(Some(1)));
        // Depth and nodes count from the node picked.
        let shallow = by(Some(2), None, Limits { depth: 0, ..all }).unwrap();
        assert!(shallow.root.children.is_empty() && shallow.truncated.depth && shallow.count == 1);
        let few = by(Some(2), None, Limits { nodes: 2, ..all }).unwrap();
        assert_eq!((few.root.children.len(), few.count, few.truncated.nodes), (1, 2, true));
        // A read cut short stays so.
        let cut = Tree { truncated: Truncated { timeout: true, ..Truncated::default() }, ..tree.clone() };
        let part = pick(cut, &Pick { root: Some(2), query: None }, all).unwrap();
        assert!(part.truncated.timeout);
        // Refused: both, an empty query, none found.
        assert_eq!(by(Some(2), Some("x"), all), Err("root or query, not both".into()));
        assert_eq!(by(None, Some(""), all), Err("an empty query".into()));
        assert_eq!(by(Some(9), None, all), Err("no node 9 in the tree read".into()));
        assert_eq!(by(None, Some("nope"), all), Err("no node's name has the query in it".into()));
        assert_eq!(by(Some(2), None, Limits { nodes: 0, ..all }), Err("nodes: at least 1 with root or query".into()));
        // Any case, a final sigma too.
        let greek = Tree { root: leaf("ΟΣΑ", 7), count: 1, truncated: Truncated::default() };
        let found = pick(greek, &Pick { root: None, query: Some("ΟΣ".into()) }, all);
        assert_eq!(found.map(|t| t.root.reference), Ok(Some(7)));
    }

    fn node(role: &str, actions: &[&str], frame: [f64; 4], children: Vec<Node>) -> Node {
        Node {
            role: role.into(),
            actions: actions.iter().map(|a| a.to_string()).collect(),
            frame: Some(Frame { x: frame[0], y: frame[1], w: frame[2], h: frame[3] }),
            children,
            ..Node::default()
        }
    }

    /// A window at (100, 50): a toolbar with two buttons, a text field, and a label.
    fn window() -> Node {
        node(
            "AXWindow",
            &["AXRaise"],
            [100., 50., 400., 300.],
            vec![
                node(
                    "AXToolbar",
                    &[],
                    [100., 50., 400., 40.],
                    vec![
                        node("AXButton", &["AXPress"], [110., 55., 30., 30.], vec![]),
                        node("AXButton", &["AXPress", "AXShowMenu"], [150., 55., 30., 30.], vec![]),
                    ],
                ),
                node("AXTextField", &[], [110., 100., 200., 24.], vec![]),
                node("AXStaticText", &["AXShowMenu"], [110., 130., 200., 20.], vec![]),
            ],
        )
    }

    #[test]
    fn flatten_is_reading_order_with_paths() {
        let tree = window();
        let flat: Vec<(Vec<usize>, &str)> =
            flatten(&tree).into_iter().map(|f| (f.path, f.node.role.as_str())).collect();
        assert_eq!(
            flat,
            vec![
                (vec![], "AXWindow"),
                (vec![0], "AXToolbar"),
                (vec![0, 0], "AXButton"),
                (vec![0, 1], "AXButton"),
                (vec![1], "AXTextField"),
                (vec![2], "AXStaticText"),
            ]
        );
    }

    #[test]
    fn interactive_means_press_or_input_enabled_and_visible() {
        let press = node("AXGroup", &["AXPress"], [0., 0., 10., 10.], vec![]);
        assert!(is_interactive(&press), "a clickable group, as web views make them");
        assert!(is_interactive(&node("AXTextArea", &[], [0., 0., 10., 10.], vec![])));
        assert!(!is_interactive(&node("AXStaticText", &["AXShowMenu"], [0., 0., 10., 10.], vec![])));
        assert!(!is_interactive(&node("AXWindow", &["AXRaise"], [0., 0., 10., 10.], vec![])));
        assert!(!is_interactive(&Node { enabled: Some(false), ..press.clone() }), "disabled");
        assert!(!is_interactive(&Node { frame: None, ..press.clone() }), "no frame");
        assert!(!is_interactive(&node("AXButton", &["AXPress"], [5., 5., 0., 10.], vec![])), "no area");
    }

    #[test]
    fn labels_are_short_first_and_prefix_free() {
        assert_eq!(labels(0, "asd"), Vec::<String>::new());
        assert_eq!(labels(1, "asd"), ["a"]);
        assert_eq!(labels(3, "asd"), ["a", "s", "d"]);
        // One more than the alphabet: `a` becomes a prefix, so it goes.
        assert_eq!(labels(4, "asd"), ["s", "d", "aa", "as"]);
        assert_eq!(labels(9, "asd"), ["aa", "as", "ad", "sa", "ss", "sd", "da", "ds", "dd"]);
        for n in [5, 19, 20, 100, 400] {
            let got = labels(n, ALPHABET);
            assert_eq!(got.len(), n);
            for (i, a) in got.iter().enumerate() {
                for (j, b) in got.iter().enumerate() {
                    assert!(i == j || !b.starts_with(a.as_str()), "{a} is a prefix of {b} (n={n})");
                }
            }
            assert!(got.windows(2).all(|w| w[0].len() <= w[1].len()), "short labels first (n={n})");
        }
        assert_eq!(labels(3, "a"), ["a"], "one letter can label one target");
    }

    #[test]
    fn labels_are_stable_for_the_same_count() {
        assert_eq!(labels(25, ALPHABET), labels(25, ALPHABET));
        assert_eq!(&labels(19, ALPHABET)[..3], ["a", "s", "d"]);
    }

    fn own(id: &str, frame: [f64; 4]) -> Target {
        Target {
            beside: false,
            frame: Frame { x: frame[0], y: frame[1], w: frame[2], h: frame[3] },
            source: Source::Own { id: id.into() },
            clip: None,
            key: None,
        }
    }

    fn app_path(t: &Target) -> Option<&[usize]> {
        match &t.source {
            Source::App { path, .. } => Some(path),
            Source::Own { .. } => None,
        }
    }

    #[test]
    fn app_targets_move_from_the_app_window_into_the_pane() {
        // The window (global 100,50) shows in a pane whose content starts at (300, 60) in ottospace.
        let content = Frame { x: 300., y: 60., w: 400., h: 300. };
        let got = app_targets(7, &window(), Frame { x: 100., y: 50., w: 400., h: 300. }, 0., content);
        let at: Vec<[f64; 2]> = got.iter().map(|t| [t.frame.x, t.frame.y]).collect();
        assert_eq!(at, [[310., 65.], [350., 65.], [310., 110.]]);
        let at = Frame { x: 50., y: 5., w: 30., h: 30. };
        assert_eq!(got[1].source, Source::App { pane: 7, path: vec![0, 1], role: "AXButton".into(), at });
    }

    #[test]
    fn a_window_that_kept_its_own_size_is_not_scaled() {
        // A fixed-size 200x150 window in a 400x300 pane sits at the pane's top left, as it is.
        let tree = node(
            "AXWindow",
            &[],
            [0., 0., 200., 150.],
            vec![node("AXButton", &["AXPress"], [50., 20., 10., 10.], vec![])],
        );
        let got = app_targets(
            1,
            &tree,
            Frame { x: 0., y: 0., w: 200., h: 150. },
            0.,
            Frame { x: 10., y: 0., w: 400., h: 300. },
        );
        assert_eq!(got[0].frame, Frame { x: 60., y: 20., w: 10., h: 10. });
    }

    #[test]
    fn a_node_outside_a_window_smaller_than_the_pane_gets_no_label() {
        let tree = node(
            "AXWindow",
            &[],
            [0., 0., 200., 150.],
            vec![node("AXButton", &["AXPress"], [10., 200., 20., 20.], vec![])], // scrolled below the window
        );
        let window = Frame { x: 0., y: 0., w: 200., h: 150. };
        assert!(app_targets(1, &tree, window, 0., Frame { x: 0., y: 0., w: 400., h: 300. }).is_empty());
    }

    #[test]
    fn a_window_larger_than_the_pane_is_cut_off_not_shrunk() {
        // Outlook refuses to be narrower than 800: a 400x300 pane shows its top-left 400x300.
        let tree = node(
            "AXWindow",
            &[],
            [0., 0., 800., 600.],
            vec![
                node("AXButton", &["AXPress"], [50., 20., 10., 10.], vec![]),
                node("AXButton", &["AXPress"], [390., 20., 20., 10.], vec![]), // crosses the pane's edge
                node("AXButton", &["AXPress"], [700., 500., 10., 10.], vec![]), // beyond the pane
            ],
        );
        let window = Frame { x: 0., y: 0., w: 800., h: 600. };
        let got = app_targets(1, &tree, window, 0., Frame { x: 10., y: 0., w: 400., h: 300. });
        assert_eq!(got.iter().filter_map(app_path).collect::<Vec<_>>(), [[0], [1]]);
        assert_eq!(got[0].frame, Frame { x: 60., y: 20., w: 10., h: 10. });
        assert_eq!(got[1].frame, Frame { x: 400., y: 20., w: 10., h: 10. }, "the visible part");
    }

    #[test]
    fn a_cropped_title_bar_shifts_targets_up_and_hides_its_own_controls() {
        // A 200x182 window with a 32pt bar: its 200x150 content starts at the pane's top left (60, 30).
        let tree = node(
            "AXWindow",
            &[],
            [100., 50., 200., 182.],
            vec![
                node("AXButton", &["AXPress"], [108., 58., 16., 16.], vec![]), // close: in the bar
                node("AXButton", &["AXPress"], [110., 92., 10., 10.], vec![]), // 10,10 into the content
                node("AXButton", &["AXPress"], [150., 75., 10., 20.], vec![]), // straddles the bar's edge
            ],
        );
        let window = Frame { x: 100., y: 50., w: 200., h: 182. };
        let got = app_targets(1, &tree, window, 32., Frame { x: 60., y: 30., w: 400., h: 300. });
        assert_eq!(got.iter().filter_map(app_path).collect::<Vec<_>>(), [[1], [2]]);
        assert_eq!(got[0].frame, Frame { x: 70., y: 40., w: 10., h: 10. });
        assert_eq!(got[1].frame, Frame { x: 110., y: 30., w: 10., h: 13. }, "the visible part");
    }

    #[test]
    fn app_targets_outside_the_pane_are_left_out() {
        let tree = node(
            "AXWindow",
            &[],
            [0., 0., 100., 100.],
            vec![
                node("AXButton", &["AXPress"], [10., 200., 20., 20.], vec![]), // scrolled below
                node("AXButton", &["AXPress"], [90., 90., 20., 20.], vec![]),  // partly inside
            ],
        );
        let window = Frame { x: 0., y: 0., w: 100., h: 100. };
        let got = app_targets(1, &tree, window, 0., window);
        assert_eq!(got.iter().filter_map(app_path).collect::<Vec<_>>(), [[1]]);
        assert_eq!(got[0].frame, Frame { x: 90., y: 90., w: 10., h: 10. }, "clipped to the pane");
    }

    #[test]
    fn one_namespace_for_own_controls_and_app_nodes_in_reading_order() {
        let content = Frame { x: 60., y: 30., w: 400., h: 300. };
        let mut all = vec![own("rail:apps", [8., 40., 44., 44.]), own("tab:1", [80., 0., 60., 28.])];
        all.extend(app_targets(1, &window(), Frame { x: 100., y: 50., w: 400., h: 300. }, 0., content));
        all.push(own("pane:1:close", [440., 30., 16., 16.]));
        let got = assign(all, "asdf");
        let order: Vec<(&str, String)> = got
            .iter()
            .map(|l| {
                let what = match &l.target.source {
                    Source::Own { id } => id.clone(),
                    Source::App { path, .. } => format!("app{path:?}"),
                };
                (l.label.as_str(), what)
            })
            .collect();
        // Rows: tab (y 0), close (30), the app's toolbar (35), rail (40), the app's text field (80).
        let expected = [
            ("s", "tab:1"),
            ("d", "pane:1:close"),
            ("f", "app[0, 0]"),
            ("aa", "app[0, 1]"),
            ("as", "rail:apps"),
            ("ad", "app[1]"),
        ];
        assert_eq!(order, expected.map(|(l, w)| (l, w.to_string())));
        // The same targets in another order get the same labels.
        let mut shuffled: Vec<Target> = got.iter().map(|l| l.target.clone()).collect();
        shuffled.reverse();
        assert_eq!(assign(shuffled, "asdf"), got);
    }

    /// Calculator's window as the reader returned it (values stripped, moved to (100, 50)).
    #[test]
    fn a_recorded_calculator_window_labels_its_buttons() {
        #[derive(Deserialize)]
        struct Recorded {
            window: Frame,
            tree: Tree,
        }
        let recorded: Recorded = serde_json::from_str(include_str!("fixtures/ax-calculator.json")).unwrap();
        assert_eq!(flatten(&recorded.tree.root).len(), recorded.tree.count);
        let w = recorded.window;
        let got = assign(app_targets(1, &recorded.tree.root, w, 0., w), ALPHABET);
        // 20 keys, 2 toolbar buttons, close and minimise. Zoom is disabled; the displays only scroll.
        assert_eq!(got.len(), 24);
        let node =
            |l: &Labelled| app_path(&l.target).map(|p| p.iter().fold(&recorded.tree.root, |n, &i| &n.children[i]));
        let nodes: Vec<&Node> = got.iter().filter_map(node).collect();
        assert!(nodes.iter().all(|n| n.role == "AXButton"));
        let names: Vec<&str> = nodes.iter().filter_map(|n| n.description.as_deref()).take(3).collect();
        assert_eq!(names, ["Show Sidebar", "Mode", "Delete"], "toolbar, then traffic lights, then keys");
        assert_eq!(nodes[2].subrole.as_deref(), Some("AXCloseButton"));
        assert!(!nodes.iter().any(|n| n.subrole.as_deref() == Some("AXZoomButton")));
        // More targets than letters: 18 single letters, then two-letter labels after `a`.
        assert_eq!((got[0].label.as_str(), got[17].label.as_str(), got[18].label.as_str()), ("s", "p", "aa"));
    }

    #[test]
    fn truncate_counts_characters_not_bytes() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("abcdef", 3), "abc…");
        assert_eq!(truncate("ééé", 2), "éé…");
    }

    #[test]
    fn a_tree_round_trips_through_json_without_empty_fields() {
        let tree = Tree { root: window(), count: 6, truncated: Truncated::default() };
        let json = serde_json::to_string(&tree).unwrap();
        assert!(!json.contains("subrole"), "absent fields are left out: {json}");
        assert_eq!(serde_json::from_str::<Tree>(&json).unwrap(), tree);
    }

    /// `ax_overlay.targets` in the state: its shape, pinned by a fixture.
    #[test]
    fn a_labelled_target_serializes_as_the_fixture_says() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!("fixtures/ax-overlay.json")).unwrap();
        let app = Source::App { pane: 4, path: vec![0, 2], role: "AXButton".into(), at: Frame::default() };
        let targets = vec![
            Labelled {
                label: "a".into(),
                target: Target {
                    beside: false,
                    frame: Frame { x: 10., y: 20., w: 30., h: 12. },
                    source: app,
                    clip: None,
                    key: None,
                },
                pill: None,
            },
            Labelled {
                label: "s".into(),
                target: Target {
                    beside: false,
                    frame: Frame { x: 0., y: 40., w: 48., h: 48. },
                    source: Source::Own { id: "rail:apps".into() },
                    clip: None,
                    key: None,
                },
                pill: None,
            },
        ];
        assert_eq!(serde_json::to_value(&targets).unwrap(), fixture["targets"]);
    }
}
