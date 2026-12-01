//! A web page's accessibility tree as Chromium's DevTools give it (`Accessibility.getFullAXTree`:
//! a flat list, each node naming its children), made into the tree `app_read` answers with
//! (`ax::Tree`), so a task reads a web pane as it reads an app's.

use std::collections::{HashMap, VecDeque};

use serde::Deserialize;

use crate::ax::{Limits, Node, Tree, Truncated};

/// One node of `Accessibility.getFullAXTree`'s `nodes`: only the fields read here.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CdpNode {
    pub node_id: String,
    #[serde(default)]
    pub ignored: bool,
    #[serde(default)]
    pub role: Option<CdpValue>,
    #[serde(default)]
    pub name: Option<CdpValue>,
    #[serde(default)]
    pub description: Option<CdpValue>,
    #[serde(default)]
    pub value: Option<CdpValue>,
    #[serde(default)]
    pub properties: Vec<CdpProperty>,
    #[serde(default)]
    pub child_ids: Vec<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default, rename = "backendDOMNodeId")]
    pub backend_dom_node_id: Option<u64>,
}

/// An `AXValue`: its `value` is a string, a number or a boolean.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct CdpValue {
    #[serde(default)]
    pub value: Option<Value>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CdpProperty {
    pub name: String,
    pub value: CdpValue,
}

/// A value DevTools sends, read without a JSON crate in the core: a string, number or boolean.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Bool(bool),
    Number(f64),
    Text(String),
    /// Anything else (a list, an object): not read.
    Other(serde::de::IgnoredAny),
}

impl CdpValue {
    fn text(&self) -> Option<String> {
        match &self.value {
            Some(Value::Text(text)) if !text.is_empty() => Some(text.clone()),
            Some(Value::Number(n)) => Some(n.to_string()),
            _ => None,
        }
    }
}

/// Roles that say nothing a reader needs: dropped with what is under them. A text box's runs
/// repeat its text; a line break is layout.
const DROPPED: [&str; 2] = ["InlineTextBox", "LineBreak"];

/// Roles that only group: with no name of their own, their children stand in their place.
const GROUPING: [&str; 4] = ["generic", "none", "presentation", "LineBreak"];

/// The page's tree from DevTools' `nodes`, breadth first within `limits`. An ignored node, and one
/// that only groups, gives way to its children. A password field (Chromium masks its value with
/// `•`) is an `AXSecureTextField`: `agent_mode::seen` keeps no value of it, nor of its children.
pub fn tree(nodes: Vec<CdpNode>, limits: Limits, secret: &[u64]) -> Tree {
    let by_id: HashMap<&str, &CdpNode> = nodes.iter().map(|node| (node.node_id.as_str(), node)).collect();
    let root = nodes.iter().find(|node| node.parent_id.is_none()).or(nodes.first());
    let mut truncated = Truncated::default();
    let Some(root) = root else {
        return Tree { root: Node { role: "RootWebArea".into(), ..Node::default() }, count: 1, truncated };
    };
    // Each kept node's place in `kept`, with its depth; `parent` links them after.
    let mut kept: Vec<(Node, Option<usize>)> = vec![(node_of(root, secret), None)];
    let mut queue: VecDeque<(&CdpNode, usize, usize)> = VecDeque::from([(root, 0, 0)]);
    while let Some((node, at, depth)) = queue.pop_front() {
        // The children it shows: an ignored or grouping one stands aside for its own.
        let mut children = Vec::new();
        let mut look: VecDeque<&str> = node.child_ids.iter().map(String::as_str).collect();
        let mut seen = 0;
        while let Some(id) = look.pop_front() {
            seen += 1;
            if seen > limits.nodes * 4 {
                truncated.nodes = true;
                break;
            }
            let Some(child) = by_id.get(id) else { continue };
            if dropped(child, node) {
                continue;
            }
            if stands_aside(child) {
                for (i, grand) in child.child_ids.iter().enumerate() {
                    look.insert(i, grand.as_str());
                }
            } else {
                children.push(*child);
            }
        }
        if children.is_empty() {
            continue;
        }
        if depth + 1 > limits.depth {
            truncated.depth = true;
            continue;
        }
        for child in children {
            if kept.len() >= limits.nodes {
                truncated.nodes = true;
                break;
            }
            kept.push((node_of(child, secret), Some(at)));
            queue.push_back((child, kept.len() - 1, depth + 1));
        }
        if truncated.nodes {
            break;
        }
    }
    let count = kept.len();
    // Children joined to their parents, the last first: each node is whole when its parent takes it.
    let mut slots: Vec<Option<Node>> = Vec::with_capacity(count);
    let mut parents = Vec::with_capacity(count);
    for (node, parent) in kept {
        slots.push(Some(node));
        parents.push(parent);
    }
    for at in (1..count).rev() {
        if let (Some(parent), Some(node)) = (parents[at], slots[at].take())
            && let Some(Some(parent)) = slots.get_mut(parent)
        {
            parent.children.insert(0, node);
        }
    }
    let root = slots.into_iter().next().flatten().unwrap_or_default();
    Tree { root, count, truncated }
}

/// A node with nothing of its own to say: a dropped role, or a text that only repeats its parent's
/// name (a button's `Next` under the button `Next`).
fn dropped(node: &CdpNode, parent: &CdpNode) -> bool {
    let text = |value: &Option<CdpValue>| value.as_ref().and_then(CdpValue::text);
    let role = text(&node.role).unwrap_or_default();
    DROPPED.contains(&role.as_str())
        || (role == "StaticText" && text(&node.name).is_some() && text(&node.name) == text(&parent.name))
}

fn stands_aside(node: &CdpNode) -> bool {
    let role = node.role.as_ref().and_then(CdpValue::text).unwrap_or_default();
    node.ignored || (GROUPING.contains(&role.as_str()) && node.name.as_ref().and_then(CdpValue::text).is_none())
}

fn node_of(node: &CdpNode, secret: &[u64]) -> Node {
    let role = node.role.as_ref().and_then(CdpValue::text).unwrap_or_default();
    let value = node.value.as_ref().and_then(CdpValue::text);
    let property = |name: &str| node.properties.iter().find(|p| p.name == name).map(|p| &p.value.value);
    let disabled = matches!(property("disabled"), Some(Some(Value::Bool(true))));
    // A credential field the DOM names (`secret`), shown or not; or a value all bullets,
    // as Chromium masks a password.
    let masked = node.backend_dom_node_id.is_some_and(|id| secret.contains(&id))
        || value.as_deref().is_some_and(|value| value.chars().all(|c| c == '•'));
    Node {
        role,
        subrole: masked.then(|| "AXSecureTextField".into()),
        title: node.name.as_ref().and_then(CdpValue::text),
        description: node.description.as_ref().and_then(CdpValue::text),
        value,
        enabled: disabled.then_some(false),
        ..Node::default()
    }
}

/// The most fields of a page asked of the DOM at a read: those past it keep no value.
pub const FIELDS_ASKED: usize = 200;

/// Roles of a field that holds what is typed.
const FIELDS: [&str; 4] = ["textbox", "searchbox", "combobox", "spinbutton"];

impl CdpNode {
    /// A field that holds typed text: its value is read only once the DOM says it is no credential.
    pub fn field(&self) -> bool {
        let role = self.role.as_ref().and_then(CdpValue::text).unwrap_or_default();
        FIELDS.contains(&role.as_str())
    }
}

/// Whether a node, by its DOM attributes (`DOM.describeNode`'s `[name, value, …]`), is a credential
/// field: `type=password`, also one shown as text (`autocomplete` `current-password`,
/// `new-password`), or a one-time code. Its value is never read.
pub fn secret(attributes: &[String]) -> bool {
    let credential = ["current-password", "new-password", "one-time-code"];
    attributes.chunks(2).any(|pair| match pair {
        [name, value] if name.eq_ignore_ascii_case("type") => value.eq_ignore_ascii_case("password"),
        [name, value] if name.eq_ignore_ascii_case("autocomplete") => {
            value.split_whitespace().any(|token| credential.iter().any(|c| token.eq_ignore_ascii_case(c)))
        }
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, role: &str, name: &str, children: &[&str], parent: Option<&str>) -> CdpNode {
        let text = |t: &str| (!t.is_empty()).then(|| CdpValue { value: Some(Value::Text(t.into())) });
        CdpNode {
            node_id: id.into(),
            role: text(role),
            name: text(name),
            child_ids: children.iter().map(|c| c.to_string()).collect(),
            parent_id: parent.map(Into::into),
            ..CdpNode::default()
        }
    }

    #[test]
    fn a_page_is_a_tree_its_groups_and_ignored_nodes_give_way_to_their_children() {
        let mut ignored = node("4", "none", "", &["5"], Some("2"));
        ignored.ignored = true;
        let mut password = node("6", "textbox", "Password", &[], Some("1"));
        password.value = Some(CdpValue { value: Some(Value::Text("•••".into())) });
        let nodes = vec![
            node("1", "RootWebArea", "Sign in", &["2", "6"], None),
            node("2", "generic", "", &["3", "4"], Some("1")),
            node("3", "button", "Next", &["7"], Some("2")),
            node("7", "StaticText", "Next", &["8"], Some("3")),
            node("8", "InlineTextBox", "Next", &[], Some("7")),
            ignored,
            node("5", "link", "Help", &[], Some("4")),
            password,
        ];
        let tree = tree(nodes, Limits::default(), &[]);
        let roles: Vec<(&str, Option<&str>)> =
            tree.root.children.iter().map(|n| (n.role.as_str(), n.title.as_deref())).collect();
        assert_eq!(roles, [("button", Some("Next")), ("link", Some("Help")), ("textbox", Some("Password"))]);
        // The button's own text, and its run, say nothing more.
        assert_eq!((tree.count, tree.root.children[0].children.len()), (4, 0));
        // The password's value goes once the agent sees it.
        let seen = crate::agent_mode::seen(tree.root);
        assert_eq!(seen.children[2].value, None);
        // One the user shows as text: the DOM names it (`secret`), and its value goes too.
        let mut shown = node("2", "textbox", "Password", &[], Some("1"));
        shown.value = Some(CdpValue { value: Some(Value::Text("hunter22".into())) });
        shown.backend_dom_node_id = Some(9);
        let page = vec![node("1", "RootWebArea", "", &["2"], None), shown];
        let seen = crate::agent_mode::seen(super::tree(page, Limits::default(), &[9]).root);
        assert_eq!(seen.children[0].value, None);
    }

    #[test]
    fn a_credential_field_is_known_by_its_dom_attributes() {
        let attrs = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(secret(&attrs(&["id", "p", "type", "Password"])));
        assert!(secret(&attrs(&["type", "text", "autocomplete", "username current-password"])));
        assert!(secret(&attrs(&["autocomplete", "one-time-code"])));
        assert!(!secret(&attrs(&["type", "email", "name", "password"])));
        assert!(node("1", "textbox", "", &[], None).field() && !node("1", "button", "", &[], None).field());
    }

    #[test]
    fn a_large_page_is_cut_at_its_limits() {
        let ids: Vec<String> = (2..50).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let mut nodes = vec![node("1", "RootWebArea", "", &refs, None)];
        nodes.extend(ids.iter().map(|id| node(id, "link", id, &[], Some("1"))));
        let tree = tree(nodes, Limits { depth: 40, nodes: 10, millis: None }, &[]);
        assert_eq!((tree.count, tree.truncated.nodes), (10, true));
        let flat = vec![
            node("1", "RootWebArea", "", &["2"], None),
            node("2", "list", "", &["3"], Some("1")),
            node("3", "listitem", "", &[], Some("2")),
        ];
        let shallow = super::tree(flat, Limits { depth: 1, nodes: 10, millis: None }, &[]);
        assert_eq!((shallow.count, shallow.truncated.depth), (2, true));
    }
}
