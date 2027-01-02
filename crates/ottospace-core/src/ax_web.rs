//! A web page's accessibility tree as Chromium's DevTools give it (`Accessibility.getFullAXTree`:
//! a flat list, each node naming its children), made into the tree `app_read` answers with
//! (`ax::Tree`), so a task reads a web pane as it reads an app's.

use std::collections::{HashMap, VecDeque};

use serde::Deserialize;

use crate::agent_mode::{Devtools, WebReach};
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
        if let (Some(parent), Some(mut node)) = (parents[at], slots[at].take())
            && let Some(Some(parent)) = slots.get_mut(parent)
        {
            // Last first, turned round once whole: a page of many siblings stays linear.
            node.children.reverse();
            parent.children.push(node);
        }
    }
    let mut root = slots.into_iter().next().flatten().unwrap_or_default();
    root.children.reverse();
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
        reference: node.backend_dom_node_id,
        ..Node::default()
    }
}

/// The most fields of a page asked of the DOM at a read: those past it keep no value.
pub const FIELDS_ASKED: usize = 200;

impl CdpNode {
    /// A node with a value (a field, whatever role a page gives it): its value is read only once
    /// the DOM says it is no credential field.
    pub fn valued(&self) -> bool {
        self.value.as_ref().and_then(CdpValue::text).is_some()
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

/// The longest text a task types at once (`web_type`).
pub const MAX_TYPED: usize = 4000;

/// A key a task presses on a page (`web_key`), as DevTools' `Input.dispatchKeyEvent` takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub key: &'static str,
    pub code: &'static str,
    pub windows: u32,
    /// What it types (Enter's `\r` submits a form).
    pub text: Option<&'static str>,
}

/// A key by its name: `enter`, `tab`, `escape`, `backspace`, `delete`, `space`, the arrows,
/// `home`, `end`, `pageup`, `pagedown`. None: any other (a letter is typed with `web_type`).
pub fn key(name: &str) -> Option<Key> {
    let key = |key, code, windows, text| Key { key, code, windows, text };
    Some(match name {
        "enter" => key("Enter", "Enter", 13, Some("\r")),
        "tab" => key("Tab", "Tab", 9, None),
        "escape" => key("Escape", "Escape", 27, None),
        "backspace" => key("Backspace", "Backspace", 8, None),
        "delete" => key("Delete", "Delete", 46, None),
        "space" => key(" ", "Space", 32, Some(" ")),
        "left" => key("ArrowLeft", "ArrowLeft", 37, None),
        "up" => key("ArrowUp", "ArrowUp", 38, None),
        "right" => key("ArrowRight", "ArrowRight", 39, None),
        "down" => key("ArrowDown", "ArrowDown", 40, None),
        "home" => key("Home", "Home", 36, None),
        "end" => key("End", "End", 35, None),
        "pageup" => key("PageUp", "PageUp", 33, None),
        "pagedown" => key("PageDown", "PageDown", 34, None),
        _ => return None,
    })
}

/// Whether a task types `text` at once.
pub fn typed(text: &str) -> Result<(), String> {
    (text.chars().count() <= MAX_TYPED).then_some(()).ok_or_else(|| format!("at most {MAX_TYPED} characters at once"))
}

/// Why `name` is no key a task presses.
pub fn no_key(name: &str) -> String {
    format!("no key {name:?}: enter, tab, escape, backspace, delete, space, an arrow, home, end, pageup or pagedown")
}

/// Whether a node a task types into is a text field, by `DOM.describeNode`'s `nodeName` and
/// attributes: an `INPUT` of text (no `type`, `text`, `search`, `email`, `url`, `tel`, `number`),
/// a `TEXTAREA`, or an element made editable; never a credential field (`secret`), a label, a
/// frame or a shadow host that hands the keys to something else.
pub fn typable(node_name: &str, attributes: &[String]) -> bool {
    let attribute = |name: &str| {
        attributes.chunks(2).find_map(|pair| match pair {
            [n, value] if n.eq_ignore_ascii_case(name) => Some(value.to_ascii_lowercase()),
            _ => None,
        })
    };
    let text = ["text", "search", "email", "url", "tel", "number"];
    let field = match node_name.to_ascii_uppercase().as_str() {
        "INPUT" => attribute("type").is_none_or(|kind| text.contains(&kind.as_str())),
        "TEXTAREA" => true,
        // An element that holds another document (whose keys go there) is never one, whatever it says.
        "IFRAME" | "FRAME" | "FRAMESET" | "OBJECT" | "EMBED" | "FENCEDFRAME" | "PORTAL" => false,
        _ => attribute("contenteditable").is_some_and(|value| value != "false"),
    };
    field && !secret(attributes)
}

/// Whether a named key changes what a field holds (Space types, Backspace and Delete take away):
/// pressed only while a text field a task may type into (`typable`) has the keys.
pub fn edits(key: &Key) -> bool {
    key.text == Some(" ") || matches!(key.key, "Backspace" | "Delete")
}

/// What a host is to a task's page (`web_go`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    Internet,
    /// This Mac: `localhost`, `127.0.0.0/8`, `::1`.
    Loopback,
    /// The local network.
    Local,
    /// A host that cannot be read (escapes, not ASCII, a bad number): refused whatever the reach.
    Unread,
    /// No machine to send a page to: unspecified (`0.0.0.0`, `::`), multicast, broadcast, a cloud
    /// metadata service (`169.254.169.254`, `fd00:ec2::254`). Refused whatever the reach.
    Never,
}

/// Refused at reach `public`.
const NOT_INTERNET: &str = "not on the internet: this page's profile has reach public (web_profiles in the settings: the user changes it in Agent Permissions…, in the pane's ⋯; web_go_loopback: false caps every profile there)";
/// Refused at reach `local` (the default).
const NOT_LOOPBACK: &str = "on the local network: this page's profile has reach local, not network (web_profiles in the settings: the user changes it in Agent Permissions…, in the pane's ⋯)";
/// Refused at any reach.
const UNREAD: &str = "a host that cannot be read as an address";
/// Refused at any reach.
pub const NEVER: &str = "an address no task may reach: unspecified, multicast, broadcast or a cloud metadata service";

/// Where a task may send its page (`web_go`, `web_open`): a web address (`model::web::address`) as
/// far as its profile's `reach` lets: the internet; this Mac (`localhost`, `127.x`, `::1`) from
/// `local`; the local network (a `.local` or one-word host, `10.x`, `172.16-31.x`, `192.168.x`,
/// `169.254.x`, `0.x`, IPv6 link-local or unique-local) only at `network`: with the user's logins
/// there, the page reaches what the agent's shell cannot. An address is read as a browser reads it
/// (`reach`). Also the name the shell must look up before going (`agent_resolved`), at every
/// reach: none for an address or `localhost`. `network` is any machine that answers but those
/// `Reach::Never` names, the internet's and this Mac's too.
pub fn agent_address(typed: &str, allow: WebReach) -> Result<(String, Option<String>), &'static str> {
    // A file is the user's to open, never a task's (`file:` is no web address).
    let url = crate::model::web::address(typed)
        .filter(|url| crate::model::web::web_url(url).is_some())
        .ok_or("not a web address: http or https only")?;
    let host = host_of(&url);
    let (reach, named) = reach(&host);
    allowed(reach, allow)?;
    let lookup = (named && reach != Reach::Loopback).then_some(host);
    Ok((url, lookup))
}

/// An address's host, lower case, without its port, brackets or a last `.`: `https://[::1]:8/` is `::1`.
fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, rest)| rest).unwrap_or_default();
    let host_port = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // A sign-in before the host (`user:pass@`) is not it.
    let host_port = host_port.rsplit_once('@').map_or(host_port, |(_, host)| host).to_ascii_lowercase();
    let host = match host_port.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default().to_string(),
        None => host_port.rsplit_once(':').map_or(host_port.clone(), |(host, _)| host.to_string()),
    };
    // One last dot, as Chromium drops it: `localhost.` is `localhost`, `localhost..` is not.
    host.strip_suffix('.').unwrap_or(&host).to_string()
}

/// Why a page at `url` takes no Develop tools (`web_eval`) under its profile's `devtools`: `off`,
/// none; `local`, only a page on this Mac (by name, never a DNS answer); `on`, any web page. The
/// profile is never named: an `off` one's name is the user's data.
pub fn develops(url: &str, devtools: Devtools) -> Result<(), &'static str> {
    match devtools {
        Devtools::Off => Err(DEVTOOLS_OFF),
        Devtools::Local if !on_this_mac(url) => Err(DEVTOOLS_LOCAL),
        Devtools::On if !is_web(url) => Err(DEVTOOLS_WEB),
        _ => Ok(()),
    }
}

/// Whether an address is `http:` or `https:`, in any case.
fn is_web(url: &str) -> bool {
    ["http://", "https://"].iter().any(|s| url.get(..s.len()).is_some_and(|u| u.eq_ignore_ascii_case(s)))
}

pub const DEVTOOLS_OFF: &str = "this page's profile takes no script (its `devtools` is off): ask the user to change DevTools in Agent Permissions…, in the pane's ⋯ (`web_profiles`)";
pub const DEVTOOLS_LOCAL: &str = "this page's profile takes script only on a page on this Mac (`devtools: local`): \
     run it on a localhost page, or ask the user to set DevTools to Any site in Agent Permissions…, in the pane's ⋯ (`web_profiles`)";
pub const DEVTOOLS_WEB: &str = "this page has no web address of its own (http, https): no script runs in it";

/// The longest `web_eval` expression, and result (its JSON).
pub const EVAL_MOST: usize = 32 * 1024;

/// What a task's script gave, from `Runtime.evaluate`'s answer: its `type` and `value`, or what it
/// `threw`. e.g. `throw "expired"` is `{"threw": "expired"}`. Err: a value over `EVAL_MOST`.
pub fn evaled(ran: &serde_json::Value) -> Result<serde_json::Value, String> {
    let thrown = &ran["exceptionDetails"];
    if !thrown.is_null() {
        // An Error says itself in its description; a thrown string or number is a value; a plain object is only `Object`.
        let exception = &thrown["exception"];
        let said = match (exception["description"].as_str(), &exception["value"]) {
            (Some(text), _) => text.to_string(),
            (None, serde_json::Value::String(text)) => text.clone(),
            (None, serde_json::Value::Null) => thrown["text"].as_str().unwrap_or("it threw").to_string(),
            (None, value) => value.to_string(),
        };
        return Ok(serde_json::json!({ "threw": said.chars().take(2000).collect::<String>() }));
    }
    let result = &ran["result"];
    let mut captured = serde_json::json!({ "type": result["type"] });
    // `NaN`, `-0`, a BigInt: no JSON of their own, given as text.
    if let Some(value) = result.get("unserializableValue").or(result.get("value")) {
        if value.to_string().len() > EVAL_MOST {
            return Err(eval_over());
        }
        captured["value"] = value.clone();
    }
    Ok(captured)
}

pub fn eval_over() -> String {
    format!("the script ran, but its result is over {} KB: return less", EVAL_MOST / 1024)
}

/// Why a script gave no result, from DevTools' error (none: no answer in time), and whether it
/// may have run. Only a document gone before it started is sure not to have run it: a task told so
/// runs it again, and a script that posts would post twice.
pub fn eval_failed(error: Option<&str>) -> (bool, &'static str) {
    match error {
        Some(why) if why.contains("uniqueContextId not found") => {
            (false, "the page changed before the script ran: run it again")
        }
        Some(why) if why.contains("returned by value") || why.contains("reference chain") => {
            (true, "the script ran, but its result is not JSON: return what you need from it")
        }
        Some(_) => (
            true,
            "the page gave no result (it changed, or the script was stopped): the script may have run, check the page before running it again",
        ),
        None => (
            true,
            "no result in 5 s: the script may have run, and may still be running, check the page before running it again",
        ),
    }
}

/// Whether a page's address is on this Mac (`localhost`, `*.localhost`, `127.x`, `::1`), as a
/// browser reads it. e.g. `https://localhost:5174/` is; `https://10.0.0.5/` and `https://made.up/` are not.
fn on_this_mac(url: &str) -> bool {
    is_web(url) && reach(&host_of(url)).0 == Reach::Loopback
}

/// An address's scheme, host and port, lower case: `HTTPS://LocalHost:5174/a` is `https://localhost:5174`.
fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host_port = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = host_port.rsplit_once('@').map_or(host_port, |(_, host)| host);
    Some(format!("{scheme}://{host_port}").to_ascii_lowercase())
}

/// A web page's site, as Chromium keeps its permissions: `https://App.example/a?b` is `https://app.example`.
pub fn site(url: &str) -> Option<String> {
    is_web(url).then(|| origin(url)).flatten()
}

/// Whether a web pane's page goes on past a certificate error at `url` (`web.rs`): a dev server's
/// own (self-signed, `vite --https`) on this Mac, when the pane was sent there (`asked`: the user's
/// address, `web_go`'s, `web_open`'s; same scheme, host and port) or the page it leaves is on this
/// Mac (`from`). A page from elsewhere never sends it, or a form, to one: a local admin page's
/// certificate is still refused. e.g. asked `https://localhost:5174/`, `https://localhost:5174/a` goes.
pub fn certificate_passes(url: &str, asked: Option<&str>, from: Option<&str>) -> bool {
    let https = url.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://"));
    let asked = asked.and_then(origin).is_some_and(|asked| Some(asked) == origin(url));
    https && on_this_mac(url) && (asked || from.is_some_and(on_this_mac))
}

/// Whether the addresses a name looked up (`agent_address`'s) are all where a task may go at
/// reach `allow`. e.g. a name of `127.0.0.1` goes from `local`; a public name that answers
/// `10.0.0.1` only at `network`. None found: refused.
pub fn agent_resolved(found: &[std::net::IpAddr], allow: WebReach) -> Result<(), &'static str> {
    if found.is_empty() {
        return Err("its host could not be looked up");
    }
    found.iter().try_for_each(|ip| allowed(ip_reach(*ip), allow))
}

/// Whether a page may stay given where a response came from: DevTools' `remoteIPAddress`
/// (`10.0.0.5`, `::1`, `[::1]`) and `remotePort`, and the request's `url`, the address checked at
/// `allow` as a name's answers are. A name that looked up public when checked and answered from the
/// local network when fetched (rebinding) is refused. A port other than the address's is a proxy's
/// (Chromium connects to a name at its own port): passes. No address, or one that cannot be read (a
/// service worker's): passes, nothing to check.
pub fn came_from((ip, port, url): (Option<&str>, Option<u64>, &str), allow: WebReach) -> Result<(), &'static str> {
    let ip = ip.map(|ip| ip.trim_start_matches('[').trim_end_matches(']'));
    let Some(ip) = ip.and_then(|ip| ip.parse::<std::net::IpAddr>().ok()) else { return Ok(()) };
    let rest = url.split_once("://").map(|(scheme, rest)| (scheme.to_ascii_lowercase(), rest));
    let own = rest.and_then(|(scheme, rest)| {
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
        let explicit = host.rsplit_once(':').filter(|(_, p)| !p.contains(']')).and_then(|(_, p)| p.parse().ok());
        explicit.or(match scheme.as_str() {
            "http" | "ws" => Some(80),
            "https" | "wss" => Some(443),
            _ => None,
        })
    });
    if port.is_some() && own.is_some() && port != own {
        return Ok(());
    }
    agent_resolved(&[ip], allow)
}

fn allowed(reach: Reach, allow: WebReach) -> Result<(), &'static str> {
    match (reach, allow) {
        (Reach::Unread, _) => Err(UNREAD),
        (Reach::Never, _) => Err(NEVER),
        (Reach::Internet, _) | (Reach::Loopback, WebReach::Local | WebReach::Network) => Ok(()),
        (Reach::Local, WebReach::Network) => Ok(()),
        (_, WebReach::Public) => Err(NOT_INTERNET),
        (_, _) => Err(NOT_LOOPBACK),
    }
}

/// An address's reach: `calendar::public_address` judges the internet (IPv4 inside IPv6 as that
/// IPv4: `::ffff:127.0.0.1` is local, not this Mac).
fn ip_reach(ip: std::net::IpAddr) -> Reach {
    // `64:ff9b::/32` outside NAT64's `/96`: its IPv4 sits elsewhere (`64:ff9b:0:a00:1::`), refused.
    let nat64_elsewhere = match ip {
        std::net::IpAddr::V6(v6) => v6.segments()[..2] == [0x64, 0xff9b] && v6.segments()[2..6] != [0; 4],
        std::net::IpAddr::V4(_) => false,
    };
    // IPv4 inside IPv6 (mapped, compatible, NAT64, 6to4) is that IPv4's, but never this Mac
    // (`::ffff:127.0.0.1` is local; `::169.254.169.254` never).
    if let std::net::IpAddr::V6(v6) = ip
        && let Some(v4) = embedded_v4(v6)
    {
        return match ip_reach(v4.into()) {
            Reach::Loopback => Reach::Local,
            reach => reach,
        };
    }
    let never = match ip {
        std::net::IpAddr::V4(v4) => {
            v4.octets()[0] == 0
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4 == std::net::Ipv4Addr::new(169, 254, 169, 254)
        }
        std::net::IpAddr::V6(v6) => {
            v6.is_unspecified()
                || v6.is_multicast()
                || v6 == std::net::Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254)
        }
    };
    if nat64_elsewhere {
        Reach::Unread
    } else if never {
        Reach::Never
    } else if ip.is_loopback() {
        Reach::Loopback
    } else if crate::calendar::public_address(ip) {
        Reach::Internet
    } else {
        Reach::Local
    }
}

/// What one step of a navigation (a redirect, a script's, a click's) in a page a task holds may do,
/// at its profile's reach: go, go once `host`'s answers pass (`agent_resolved`), or stop. A page's
/// own `about:`, `data:`, `blob:` and `javascript:` steps go: they reach no host.
#[derive(Debug, PartialEq, Eq)]
pub enum Hop {
    Go,
    Look(String),
    Stop(&'static str),
}

pub fn hop(url: &str, reach: WebReach) -> Hop {
    let scheme = url.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase()).unwrap_or_default();
    if matches!(scheme.as_str(), "about" | "data" | "blob" | "javascript") {
        return Hop::Go;
    }
    match agent_address(url, reach) {
        Err(why) => Hop::Stop(why),
        Ok((_, Some(host))) => Hop::Look(host),
        Ok((_, None)) => Hop::Go,
    }
}

/// `hop` for a frame within `page` (the main frame's address): a local file's frames may show local
/// files, as its images do, since no task reads such a page. e.g. a mockup's `<iframe src="a.html">`.
pub fn frame_hop(url: &str, page: &str, reach: WebReach) -> Hop {
    let file = |url: &str| url.get(..8).is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:///"));
    if file(url) && file(page) { Hop::Go } else { hop(url, reach) }
}

/// Whether two addresses are one as Chromium writes it: scheme and host in any case, an empty path
/// `/`. e.g. `HTTPS://Example.com` is `https://example.com/`.
pub fn same_address(a: &str, b: &str) -> bool {
    let canon = |url: &str| {
        let rest = url.split_once("://")?.1;
        let tail = &rest[rest.find(['/', '?', '#']).unwrap_or(rest.len())..];
        let slash = if tail.starts_with('/') { "" } else { "/" };
        Some(format!("{}{slash}{tail}", origin(url)?))
    };
    canon(a).is_some_and(|a| Some(a) == canon(b))
}

/// How long after the user's own click, key or address a new navigation is still theirs.
const USERS_HOP: std::time::Duration = std::time::Duration::from_secs(2);

/// When the user last acted on a page, and the task: each `None` for never, else how long ago.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lately {
    /// Their address or ‹ › ↻: the browser's own controls.
    pub ui: Option<std::time::Duration>,
    /// Their click or key in the page.
    pub input: Option<std::time::Duration>,
    pub task: Option<std::time::Duration>,
}

/// Whether the user's click or ↵ in a page, `input` ago, still speaks for what it asks: lately, and after the task's
/// last act there.
pub fn users_click(input: std::time::Duration, task: Option<std::time::Duration>) -> bool {
    input <= USERS_HOP && task.is_none_or(|task| input < task)
}

/// Whether a step of a main frame's navigation is the user's, never checked: a redirect is its
/// navigation's (`was`). A new one is theirs after their address or ‹ › ↻, or a click or key the
/// page turned into a navigation (`gesture`, Chromium's word), within `USERS_HOP` and after the
/// task's last act. e.g. a link the user clicked 0.3 s ago, the task idle: theirs; a page's timer
/// after their click (no gesture), or a frame's step: checked.
pub fn users_hop(redirect: bool, was: bool, gesture: bool, lately: Lately) -> bool {
    let recent = |ago: Option<std::time::Duration>| ago.is_some_and(|ago| users_click(ago, lately.task));
    match redirect {
        true => was,
        false => recent(lately.ui) || (gesture && recent(lately.input)),
    }
}

/// The IPv4 an IPv6 address carries: `::ffff:a.b.c.d`, `::a.b.c.d` (not `::` or `::1`),
/// NAT64's `64:ff9b::a.b.c.d`, 6to4's `2002:aabb:ccdd::`. As `calendar::public_address` reads them.
fn embedded_v4(v6: std::net::Ipv6Addr) -> Option<std::net::Ipv4Addr> {
    let ip = u128::from(v6);
    let within = |net: u128, len: u32| ip >> (128 - len) == net >> (128 - len);
    if within(0xffff << 32, 96) || (within(0, 96) && ip > 1) || within(0x0064_ff9b << 96, 96) {
        Some((ip as u32).into())
    } else if within(0x2002 << 112, 16) {
        Some(((ip >> 80) as u32).into())
    } else {
        None
    }
}

/// What `host` (lower case, no port) is, read as a browser reads it: an IPv4 address in any form
/// it takes (`0x7f.1`, `2130706433`, `0177.0.0.1`), IPv6, or a name; and whether it is a name
/// (to look up). A host it cannot read, or not ASCII, is unread: refused.
fn reach(host: &str) -> (Reach, bool) {
    // Escapes, and what IDNA maps (`１２７．０．０．１` is 127.0.0.1): refused; a name goes as punycode.
    if host.contains('%') || !host.is_ascii() {
        return (Reach::Unread, false);
    }
    if host.contains(':') {
        return (host.parse::<std::net::Ipv6Addr>().map_or(Reach::Unread, |ip| ip_reach(ip.into())), false);
    }
    // WHATWG: a host whose last part is a number is an IPv4 address, each part decimal, `0x` hex or `0` octal.
    let number = |part: &str| match part.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(if hex.is_empty() { "0" } else { hex }, 16).ok(),
        None if part.len() > 1 && part.starts_with('0') => u64::from_str_radix(&part[1..], 8).ok(),
        None => part.parse().ok(),
    };
    let parts: Vec<&str> = host.split('.').collect();
    let last = parts.last().copied().unwrap_or_default();
    let numeric = !last.is_empty() && (last.chars().all(|c| c.is_ascii_digit()) || last.starts_with("0x"));
    if numeric {
        let values: Option<Vec<u64>> = parts.iter().map(|part| number(part)).collect();
        let Some(values) = values.filter(|values| (1..=4).contains(&values.len())) else {
            return (Reach::Unread, false);
        };
        let (head, tail) = values.split_at(values.len() - 1);
        if head.iter().any(|v| *v > 255) || tail[0] >= 1u64 << (8 * (5 - values.len())) {
            return (Reach::Unread, false);
        }
        let ip = head.iter().enumerate().fold(tail[0], |ip, (i, v)| ip | (v << (8 * (3 - i))));
        return (u32::try_from(ip).map_or(Reach::Unread, |ip| ip_reach(std::net::Ipv4Addr::from(ip).into())), false);
    }
    // Chromium keeps `localhost` and `*.localhost` on this Mac, never asking DNS.
    if host == "localhost" || host.ends_with(".localhost") {
        return (Reach::Loopback, false);
    }
    let local = host.ends_with(".local") || !host.contains('.');
    (if local { Reach::Local } else { Reach::Internet }, true)
}

/// `text` with every address in it (`scheme://…`: `https`, `wss`, `ftp`, `blob:https`) cut to its
/// host and path: no sign-in (`user:pass@`), no query, no fragment (a token may be in any). An
/// address ends at a space, `"`, `<`, `>` or a backtick (an apostrophe is a path's). e.g. `at f (https://a.b/x.js?key=1:2:3)` is `at f (https://a.b/x.js`.
pub fn scrubbed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(mark) = rest.find("://") {
        // The scheme before it: letters, digits, `+`, `-`, `.`.
        let scheme = rest[..mark].rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')));
        let at = scheme.map_or(0, |i| i + 1);
        if at == mark {
            out.push_str(&rest[..mark + 3]);
            rest = &rest[mark + 3..];
            continue;
        }
        out.push_str(&rest[..mark + 3]);
        let address = &rest[mark + 3..];
        let end =
            address.find(|c: char| c.is_whitespace() || matches!(c, '"' | '<' | '>' | '`')).unwrap_or(address.len());
        let (tail, after) = address.split_at(end);
        let host_end = tail.find(['/', '?', '#']).unwrap_or(tail.len());
        let host = &tail[..host_end];
        out.push_str(host.rsplit_once('@').map_or(host, |(_, host)| host));
        let path = tail[host_end..].split(['?', '#']).next().unwrap_or_default();
        // Another address in its path (`'https://a/x','https://b/y'`): scrubbed from its scheme on.
        // The first `://` with a scheme before it; one without (`/a/://x`) is path, not an address.
        let next = path.match_indices("://").find_map(|(mark, _)| {
            let scheme = path[..mark].rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')));
            Some(scheme.map_or(0, |i| i + 1)).filter(|&at| at < mark)
        });
        match next {
            Some(at) => {
                out.push_str(&path[..at]);
                rest = &address[host_end + at..];
            }
            None => {
                out.push_str(path);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A page's address as a reply may carry it: no sign-in, query or fragment (a token rides there),
/// cut before it is read (a page's address may run to megabytes). e.g. `https://u:p@a.example/x?t=1`
/// is `https://a.example/x`. None for an empty one.
fn bare_url(url: &str) -> Option<String> {
    let url = url.split(['?', '#']).next().unwrap_or_default();
    let url: String = url.chars().take(2048).collect();
    Some(crate::capture::plain(&scrubbed(&url), NET_URL)).filter(|url| !url.is_empty())
}

/// One request `web_network` lists: its address without sign-in, query or fragment (a token rides
/// there), method, Chromium's type (`Document`, `XHR`, `Fetch`, `Script`..), status (none until
/// answered), why it failed (`net::ERR_..`, `canceled`), bytes over the wire and its time in ms.
/// Never a header. `body`: what it sent, only from a document under Develop (`Net::develop`), its
/// first `NET_BODY` bytes; `body_cut`: there was more, or it is not given.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct NetRow {
    pub url: String,
    pub method: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    pub bytes: Option<u64>,
    pub ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub body_cut: bool,
}

impl NetRow {
    fn forget(&mut self) {
        self.body_cut |= self.body.take().is_some();
    }
}

/// The requests a page a task holds made, heard from its DevTools `Network` events: at most
/// `NET_KEPT`, the oldest dropped first. A redirect ends its row (its status) and starts the next.
#[derive(Clone, Debug, Default)]
pub struct Net {
    /// Each row's request id (none once a redirect ended it or it ended), start, in Chromium's
    /// seconds, and number in the order heard (`Quiet`: a new one is activity).
    rows: Vec<(Option<String>, f64, NetRow, u64)>,
    heard: u64,
    /// Bodies are kept, from a document its profile's `devtools` lets a task develop; none: never.
    develop: Option<Devtools>,
    /// The page's documents by frame, each its loader id, since it last went to another; none: it has
    /// not since bodies are kept, so every request is its own.
    live: Option<HashMap<String, String>>,
}

/// The most of one request's body kept, of a page's bodies together (the oldest go first), and of a
/// reply's (the newest are given), in bytes.
pub const NET_BODY: usize = 8 * 1024;
const NET_BODIES: usize = 256 * 1024;
const NET_BODIES_LISTED: usize = 64 * 1024;
/// The longest body Chromium sends with its request's event; a longer one comes as cut, with none.
pub const NET_BODY_SENT: usize = 64 * 1024;

/// The most requests a page keeps, and a reply lists (`web_network`'s `limit`, default 50).
pub const NET_KEPT: usize = 500;
pub const NET_LISTED: usize = 200;
/// The longest address listed.
const NET_URL: usize = 300;

impl Net {
    /// The `Network` events `heard` reads: others are dropped unread (a busy page's `dataReceived`, a
    /// socket's frames).
    pub const EVENTS: [&str; 7] = [
        "Network.requestWillBeSent",
        "Network.responseReceived",
        "Network.loadingFinished",
        "Network.loadingFailed",
        "Network.webSocketCreated",
        "Network.webSocketHandshakeResponseReceived",
        "Network.webSocketClosed",
    ];

    /// Whether bodies are kept from now, and where (`Model::web_bodies`). Any change forgets those kept.
    pub fn develop(&mut self, devtools: Option<Devtools>) {
        if self.develop != devtools {
            (self.develop, self.live) = (devtools, None);
            self.rows.iter_mut().for_each(|(_, _, row, _)| row.forget());
        }
    }

    /// Whether bodies are kept: then `navigated` is to hear each `Page.frameNavigated`.
    pub fn developed(&self) -> bool {
        self.develop.is_some()
    }

    /// A `Page.frameNavigated`: a frame's document committed, an error page or one Back restored too,
    /// never a `pushState`. The page's own: the bodies of the one before are forgotten, and one it
    /// sends as it goes (a beacon) is no longer kept.
    pub fn navigated(&mut self, params: &serde_json::Value) {
        let frame = &params["frame"];
        let text = |key: &str| frame[key].as_str().unwrap_or_default().to_string();
        let document = (text("id"), text("loaderId"));
        if frame["parentId"].is_string() {
            if let Some(live) = &mut self.live {
                live.insert(document.0, document.1);
            }
            return;
        }
        self.live = Some([document].into());
        self.rows.iter_mut().for_each(|(_, _, row, _)| row.forget());
    }

    /// A `Page.frameDetached`: that frame's document is gone.
    pub fn detached(&mut self, params: &serde_json::Value) {
        if let (Some(live), Some(frame)) = (&mut self.live, params["frameId"].as_str()) {
            live.remove(frame);
        }
    }

    /// What request `params` sent, on its row, the last one.
    fn keep_body(&mut self, params: &serde_json::Value) {
        let request = &params["request"];
        let from = params["documentURL"].as_str().unwrap_or_default();
        // A navigation's form was the page before's, whose address this event does not say.
        let kept = params["type"].as_str() != Some("Document")
            && self.develop.is_some_and(|devtools| develops(from, devtools).is_ok())
            && self.live.as_ref().is_none_or(|live| live.values().any(|of| params["loaderId"].as_str() == Some(of)));
        let on = self.develop.is_some();
        let Some((_, _, row, _)) = self.rows.last_mut().filter(|_| on) else { return };
        let Some(sent) = request["postData"].as_str().filter(|_| kept) else {
            // Another document's, a navigation's, over `NET_BODY_SENT` or a file's: said, not given.
            row.body_cut = request["hasPostData"].as_bool() == Some(true);
            return;
        };
        let body = crate::transcript::cut(sent, NET_BODY).to_string();
        (row.body_cut, row.body) = (body.len() < sent.len(), Some(body));
        self.cap_bodies(NET_BODIES);
    }

    fn cap_bodies(&mut self, most: usize) {
        cap_bodies(self.rows.iter_mut().rev().map(|(_, _, row, _)| row), most);
    }

    /// One `Network` event of `EVENTS`.
    pub fn heard(&mut self, method: &str, params: &serde_json::Value) {
        let Some(id) = params["requestId"].as_str() else { return };
        let at = params["timestamp"].as_f64().unwrap_or_default();
        let ms = |start: f64| ((at - start).max(0.) * 1000.).round() as u64;
        let row = self.rows.iter_mut().rev().find(|(of, ..)| of.as_deref() == Some(id));
        // Only a request to the network: a `data:` address is its body, a `file:` one the user's path.
        let web = |url: &str| {
            let scheme = url.split_once(':').map(|(s, _)| s.to_ascii_lowercase()).unwrap_or_default();
            matches!(scheme.as_str(), "http" | "https" | "ws" | "wss")
        };
        let push = |net: &mut Net, url: &str, method: &str, kind: &str| {
            let Some(url) = bare_url(url).filter(|_| web(url)) else { return false };
            let (method, kind) = (method.chars().take(16).collect(), kind.chars().take(32).collect());
            let row = NetRow {
                url,
                method,
                kind,
                status: None,
                failed: None,
                bytes: None,
                ms: None,
                body: None,
                body_cut: false,
            };
            // Full: the oldest ended row goes, one in flight only if none has ended (`Quiet` counts them).
            if net.rows.len() >= NET_KEPT {
                let ended = net.rows.iter().position(|(of, ..)| of.is_none()).unwrap_or(0);
                net.rows.remove(ended);
            }
            net.heard += 1;
            net.rows.push((Some(id.to_string()), at, row, net.heard));
            true
        };
        match method {
            "Network.requestWillBeSent" => {
                // A redirect: the row it ends takes the redirect's status and size.
                if let Some((of, start, row, _)) = row
                    && let Some(status) = params["redirectResponse"]["status"].as_f64()
                {
                    let bytes = params["redirectResponse"]["encodedDataLength"].as_f64().map(|b| b as u64);
                    (*of, row.status, row.bytes, row.ms) = (None, Some(status as u16), bytes, Some(ms(*start)));
                }
                let request = &params["request"];
                let url = request["url"].as_str().unwrap_or_default();
                let method = request["method"].as_str().unwrap_or("GET");
                if push(self, url, method, params["type"].as_str().unwrap_or("Other")) {
                    self.keep_body(params);
                }
            }
            // A WebSocket's handshake (its frames never).
            "Network.webSocketCreated" => {
                push(self, params["url"].as_str().unwrap_or_default(), "GET", "WebSocket");
                // Its start: the handshake's time, once sent.
                if let Some((_, start, ..)) = self.rows.last_mut().filter(|(of, ..)| of.as_deref() == Some(id)) {
                    *start = 0.;
                }
            }
            "Network.webSocketHandshakeResponseReceived" => {
                if let Some((_, start, row, _)) = row {
                    row.status = params["response"]["status"].as_f64().map(|status| status as u16);
                    if *start == 0. {
                        *start = at;
                    }
                }
            }
            "Network.webSocketClosed" => {
                if let Some((of, start, row, _)) = row {
                    row.ms = (*start > 0.).then(|| ms(*start));
                    *of = None;
                }
            }
            "Network.responseReceived" => {
                if let Some((_, _, row, _)) = row {
                    row.status = params["response"]["status"].as_f64().map(|status| status as u16);
                }
            }
            "Network.loadingFinished" => {
                if let Some((of, start, row, _)) = row {
                    (row.bytes, row.ms) = (params["encodedDataLength"].as_f64().map(|b| b as u64), Some(ms(*start)));
                    *of = None;
                }
            }
            "Network.loadingFailed" => {
                if let Some((of, start, row, _)) = row {
                    let why = match params["canceled"].as_bool() {
                        Some(true) => "canceled",
                        _ => params["errorText"].as_str().unwrap_or("failed"),
                    };
                    (row.failed, row.ms) = (Some(crate::capture::plain(why, 100)), Some(ms(*start)));
                    *of = None;
                }
            }
            _ => {}
        }
    }

    /// The last `limit` (at most `NET_LISTED`) requests whose address has `pattern` (any case),
    /// oldest first, and how many have it.
    pub fn list(&self, pattern: Option<&str>, limit: Option<usize>) -> (Vec<NetRow>, usize) {
        let matched: Vec<&NetRow> =
            (self.rows.iter().map(|(_, _, row, _)| row)).filter(|row| holds(&row.url, pattern)).collect();
        let limit = limit.unwrap_or(50).min(NET_LISTED);
        let mut shown: Vec<NetRow> =
            matched[matched.len().saturating_sub(limit)..].iter().map(|row| (*row).clone()).collect();
        cap_bodies(shown.iter_mut().rev(), NET_BODIES_LISTED);
        (shown, matched.len())
    }
}

/// The bodies of `rows`, newest first, kept while they fit in `most` bytes; an older one is cut whole.
fn cap_bodies<'a>(rows: impl Iterator<Item = &'a mut NetRow>, most: usize) {
    let mut left = Some(most);
    for row in rows {
        let Some(size) = row.body.as_ref().map(String::len) else { continue };
        left = left.and_then(|left| left.checked_sub(size));
        if left.is_none() {
            (row.body, row.body_cut) = (None, true);
        }
    }
}

/// Whether address `url` holds `pattern` (any case); none: every address.
fn holds(url: &str, pattern: Option<&str>) -> bool {
    pattern.is_none_or(|p| url.to_lowercase().contains(&p.to_lowercase()))
}

/// A wait for a page's network to go quiet (`web_wait`'s `quiet`): no request in flight for
/// `quiet_ms`, as Playwright's `networkidle`. Only requests whose address holds `pattern` count
/// (any case). Never counted: a WebSocket or an EventSource (open by design), a request still in
/// flight `LONG_MS` after this wait first saw it (a long poll). WebRTC is no `Network` event.
#[derive(Debug, Default)]
pub struct Quiet {
    /// Since when nothing counted was in flight (ms, the caller's clock).
    since: Option<u64>,
    /// The newest counted request's number (`Net::rows`): a later one is activity.
    newest: u64,
    /// When each request in flight was first seen, by its id and start (a redirect's next leg anew).
    seen: std::collections::HashMap<(String, u64), u64>,
}

/// How long a request may be in flight and still keep a wait from quiet.
pub const LONG_MS: u64 = 5_000;

impl Quiet {
    /// At `now`: quiet for `quiet_ms` (Ok), or not yet: the addresses still in flight (Err, none
    /// while it is only waiting out `quiet_ms`).
    pub fn look(&mut self, net: &Net, pattern: Option<&str>, now: u64, quiet_ms: u64) -> Result<(), Vec<String>> {
        let counted = net.rows.iter().filter(|(_, _, row, _)| {
            !matches!(row.kind.as_str(), "WebSocket" | "EventSource") && holds(&row.url, pattern)
        });
        let mut pending = Vec::new();
        let mut fresh = false;
        let newest = self.newest;
        for (id, start, row, number) in counted {
            if *number > newest {
                (fresh, self.newest) = (true, self.newest.max(*number));
            }
            let Some(id) = id else { continue };
            let first = *self.seen.entry((id.clone(), start.to_bits())).or_insert(now);
            if now.saturating_sub(first) < LONG_MS {
                pending.push(row.url.clone());
            }
        }
        if !pending.is_empty() {
            self.since = None;
            return Err(pending);
        }
        if fresh || self.since.is_none() {
            self.since = Some(now);
        }
        match self.since {
            Some(since) if now.saturating_sub(since) >= quiet_ms => Ok(()),
            _ => Err(Vec::new()),
        }
    }
}

/// One console line `web_console` answers with: an error or warning the page logged, threw, or
/// Chromium reported for it (a failed load).
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct ConsoleLine {
    /// `error` or `warning`.
    pub level: &'static str,
    /// `console` (the page's `console.error`), `exception` (thrown, uncaught) or `browser` (Chromium's).
    pub source: &'static str,
    pub text: String,
    /// Where it came from, without its query or fragment (a sign-in link's token).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
}

/// Longest text kept of a console line, in characters.
pub const CONSOLE_TEXT: usize = 500;

/// Lines kept of a read, the last ones.
pub const CONSOLE_LINES: usize = 100;

/// The errors and warnings among DevTools' console events (`Runtime.consoleAPICalled`,
/// `Runtime.exceptionThrown`, `Log.entryAdded`), as `(method, params)`: the newest `CONSOLE_LINES`,
/// oldest first by their time (Chromium sends each domain's again in turn, not in order). e.g. `console.error("boom")` is `{error, console, "boom"}`; a `log` is dropped.
pub fn console(events: &[(String, serde_json::Value)]) -> Vec<ConsoleLine> {
    let bare = |url: &serde_json::Value| bare_url(url.as_str()?);
    let text = |text: &str| crate::capture::plain(&scrubbed(text), CONSOLE_TEXT);
    let lines = events.iter().filter_map(|(method, params)| match method.as_str() {
        "Runtime.consoleAPICalled" => {
            let level = match params["type"].as_str()? {
                "error" | "assert" => "error",
                "warning" => "warning",
                _ => return None,
            };
            let args = params["args"].as_array().into_iter().flatten();
            let words: Vec<String> = args
                .filter_map(|arg| match &arg["value"] {
                    serde_json::Value::String(text) => Some(text.clone()),
                    serde_json::Value::Null => arg["description"].as_str().map(str::to_string),
                    other => Some(other.to_string()),
                })
                .collect();
            let frame = &params["stackTrace"]["callFrames"][0];
            Some((
                params["timestamp"].as_f64().unwrap_or_default(),
                ConsoleLine {
                    level,
                    source: "console",
                    text: text(&words.join(" ")),
                    url: bare(&frame["url"]),
                    line: frame["lineNumber"].as_u64().map(|line| line + 1),
                },
            ))
        }
        "Runtime.exceptionThrown" => {
            let details = &params["exceptionDetails"];
            let said = details["exception"]["description"].as_str().or(details["text"].as_str()).unwrap_or_default();
            Some((
                params["timestamp"].as_f64().unwrap_or_default(),
                ConsoleLine {
                    level: "error",
                    source: "exception",
                    text: text(said),
                    url: bare(&details["url"]),
                    line: details["lineNumber"].as_u64().map(|line| line + 1),
                },
            ))
        }
        "Log.entryAdded" => {
            let entry = &params["entry"];
            let level = match entry["level"].as_str()? {
                "error" => "error",
                "warning" => "warning",
                _ => return None,
            };
            Some((
                entry["timestamp"].as_f64().unwrap_or_default(),
                ConsoleLine {
                    level,
                    source: "browser",
                    text: text(entry["text"].as_str().unwrap_or_default()),
                    url: bare(&entry["url"]),
                    line: entry["lineNumber"].as_u64().map(|line| line + 1),
                },
            ))
        }
        _ => None,
    });
    let mut lines: Vec<(f64, ConsoleLine)> = lines.collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let old = lines.len().saturating_sub(CONSOLE_LINES);
    lines.drain(..old);
    lines.into_iter().map(|(_, line)| line).collect()
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn a_page_on_this_mac_is_read_as_a_browser_reads_it() {
        for url in [
            "https://localhost:5174/",
            "https://LOCALHOST/a",
            "https://app.localhost/",
            "https://127.0.0.1:8443/x",
            "https://127.1/",
            "https://[::1]:3000/",
            "https://localhost./",
            "http://localhost/",
            "https://made.up@localhost/",
        ] {
            assert!(on_this_mac(url), "{url}");
        }
        for url in [
            "https://made.up/",
            "https://10.0.0.5/",
            "https://192.168.1.1/",
            "https://localhost.made.up/",
            "https://127.0.0.1.nip.io/",
            "https://made.up@127.0.0.1.made.up/",
            "https://[::ffff:127.0.0.1]/",
            "https://０x7f.1/",
            "https://localhost@made.up/",
            "https://localhost../",
            "ftp://localhost/",
        ] {
            assert!(!on_this_mac(url), "{url}");
        }
    }

    /// Past a certificate error only on this Mac, and only where the pane was sent or from a page
    /// there: a page from elsewhere never takes it to a local admin page.
    #[test]
    fn a_certificate_error_passes_only_where_the_pane_was_sent_on_this_mac() {
        let dev = "https://localhost:5174/app";
        assert!(certificate_passes(dev, Some("https://localhost:5174/"), None));
        assert!(certificate_passes(dev, Some("HTTPS://LocalHost:5174"), Some("https://made.up/")));
        // From a page on this Mac (its reload, a link of it), http or https.
        assert!(certificate_passes(dev, None, Some("http://127.0.0.1:3000/")));
        assert!(certificate_passes(dev, Some("https://made.up/"), Some("https://localhost:5174/")));
        // A page from elsewhere, or a redirect from where it was sent, to another port or host here.
        assert!(!certificate_passes(
            "https://localhost:9443/admin",
            Some("https://made.up/"),
            Some("https://made.up/")
        ));
        assert!(!certificate_passes("https://localhost:9443/", Some("https://localhost:5174/"), Some("about:blank")));
        assert!(!certificate_passes("https://localhost:9443/", None, None));
        // Never off this Mac, never plain http.
        assert!(!certificate_passes("https://made.up/", Some("https://made.up/"), Some("https://localhost/")));
        assert!(!certificate_passes("https://10.0.0.5/", Some("https://10.0.0.5/"), None));
        assert!(!certificate_passes("http://localhost:5174/", Some("http://localhost:5174/"), None));
    }

    #[test]
    fn a_pages_console_keeps_its_errors_and_warnings_and_no_query() {
        use serde_json::json;
        let event = |method: &str, params: serde_json::Value| (method.to_string(), params);
        let frame = json!({"callFrames": [{"url": "https://made.up/app.js?token=secret", "lineNumber": 9}]});
        let events = [
            event("Runtime.consoleAPICalled", json!({"type": "log", "args": [{"type": "string", "value": "chatter"}]})),
            event(
                "Runtime.consoleAPICalled",
                json!({"type": "error", "args": [{"type": "string", "value": "boom"}, {"type": "number", "value": 4},
                    {"type": "object", "description": "Error: deep"}], "stackTrace": frame}),
            ),
            event(
                "Runtime.consoleAPICalled",
                json!({"type": "warning", "args": [{"type": "string", "value": "slow\u{7}"}]}),
            ),
            event(
                "Runtime.exceptionThrown",
                json!({"exceptionDetails": {"text": "Uncaught", "exception": {"description": "TypeError: x is undefined"},
                    "url": "https://made.up/app.js#frag", "lineNumber": 0}}),
            ),
            event(
                "Log.entryAdded",
                json!({"entry": {"level": "error", "source": "network", "url": "https://made.up/v4/execute?key=secret",
                    "text": "Failed to load resource: 404 (https://made.up/v4/execute?key=secret)"}}),
            ),
            event("Log.entryAdded", json!({"entry": {"level": "info", "text": "fine"}})),
            event("Network.requestWillBeSent", json!({})),
        ];
        let lines = console(&events);
        let short: Vec<(&str, &str, &str)> = lines.iter().map(|l| (l.level, l.source, l.text.as_str())).collect();
        assert_eq!(
            short,
            [
                ("error", "console", "boom 4 Error: deep"),
                ("warning", "console", "slow"),
                ("error", "exception", "TypeError: x is undefined"),
                // A query ends its address: what followed it goes too.
                ("error", "browser", "Failed to load resource: 404 (https://made.up/v4/execute"),
            ]
        );
        // No query or fragment anywhere; lines count from 1.
        assert_eq!((lines[0].url.as_deref(), lines[0].line), (Some("https://made.up/app.js"), Some(10)));
        assert_eq!(lines[2].url.as_deref(), Some("https://made.up/app.js"));
        assert!(!serde_json::to_string(&lines).unwrap().contains("secret"));
        // Every address in a text, a stack's frames too, loses its sign-in, query and fragment.
        let stack =
            "TypeError: x\n    at f (https://made.up/a.js?key=secret:2:3)\n    at g (HTTP://user:pw@made.up:81/b.js:4)";
        assert_eq!(
            scrubbed(stack),
            "TypeError: x\n    at f (https://made.up/a.js\n    at g (HTTP://made.up:81/b.js:4)"
        );
        // Any scheme; a `)` is a path's, not an end.
        let others = "wss://made.up/s?t=secret blob:https://made.up/(x)?k=secret 'ftp://u:p@made.up/f#secret' a://";
        assert_eq!(scrubbed(others), "wss://made.up/s blob:https://made.up/(x) 'ftp://made.up/f a://");
        let line = |url: &str| {
            console(&[event("Log.entryAdded", json!({"entry": {"level": "error", "text": "x", "url": url}}))])
        };
        assert_eq!(line("wss://made.up/s?t=secret")[0].url.as_deref(), Some("wss://made.up/s"));
        assert_eq!(line("data:text/plain,a?b")[0].url.as_deref(), Some("data:text/plain,a"));
        // An apostrophe is a path's: the query after it goes.
        assert_eq!(scrubbed("at https://o'b:pw@made.up/O'Reilly?t=secret#x"), "at https://made.up/O'Reilly");
        // Two addresses with no space between: each scrubbed.
        let two = "'https://made.up/x','https://u:secret@made.up/y?k=secret'";
        assert_eq!(scrubbed(two), "'https://made.up/x','https://made.up/y");
        assert_eq!(scrubbed("https://made.up/a/://x?k=secret"), "https://made.up/a/://x");
        let both = "https://made.up/a/://b,'https://u:secret@made.up/y?k=secret'";
        assert_eq!(scrubbed(both), "https://made.up/a/://b,'https://made.up/y");
        // In time order, whatever order the domains were sent again in: the newest kept.
        let at = |method: &str, t: f64, text: &str| match method {
            "Log.entryAdded" => event(method, json!({"entry": {"level": "error", "text": text, "timestamp": t}})),
            _ => event(method, json!({"type": "error", "timestamp": t, "args": [{"type": "string", "value": text}]})),
        };
        let mut sent: Vec<_> =
            (0..CONSOLE_LINES).map(|n| at("Runtime.consoleAPICalled", 10. + n as f64, "new")).collect();
        sent.push(at("Log.entryAdded", 1., "old"));
        let kept = console(&sent);
        assert_eq!((kept.len(), kept.iter().any(|l| l.text == "old")), (CONSOLE_LINES, false));
        // The last `CONSOLE_LINES`, each cut to `CONSOLE_TEXT`.
        let many: Vec<_> = (0..CONSOLE_LINES + 5)
            .map(|n| {
                event(
                    "Runtime.consoleAPICalled",
                    json!({"type": "error", "args": [{"type": "string", "value": format!("{n}{}", "x".repeat(600))}]}),
                )
            })
            .collect();
        let kept = console(&many);
        assert_eq!(kept.len(), CONSOLE_LINES);
        assert!(kept[0].text.starts_with('5') && kept[0].text.chars().count() <= CONSOLE_TEXT + 1);
    }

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
        let mut valued = node("1", "presentation", "", &[], None);
        assert!(!valued.valued());
        valued.value = Some(CdpValue { value: Some(Value::Text("hunter22".into())) });
        assert!(valued.valued());
    }

    #[test]
    fn a_task_presses_named_keys() {
        assert_eq!(key("enter").map(|k| (k.key, k.text)), Some(("Enter", Some("\r"))));
        assert_eq!(key("down").map(|k| k.windows), Some(40));
        assert_eq!(key("a"), None);
        assert_eq!(key("cmd-q"), None);
    }

    #[test]
    fn a_task_types_only_into_a_text_field() {
        let attrs = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(typable("INPUT", &attrs(&["id", "e"])));
        assert!(typable("input", &attrs(&["type", "Email"])));
        assert!(typable("TEXTAREA", &[]));
        assert!(typable("DIV", &attrs(&["contenteditable", "true"])));
        assert!(!typable("DIV", &attrs(&["contenteditable", "false"])));
        assert!(!typable("INPUT", &attrs(&["type", "password"])));
        assert!(!typable("INPUT", &attrs(&["type", "text", "autocomplete", "current-password"])));
        assert!(!typable("LABEL", &attrs(&["for", "pw"])));
        assert!(!typable("IFRAME", &[]));
        assert!(!typable("iframe", &attrs(&["contenteditable", "true"])));
        assert!(!typable("FENCEDFRAME", &attrs(&["contenteditable", ""])));
        assert!(!typable("INPUT", &attrs(&["type", "checkbox"])));
        assert!(key("space").is_some_and(|k| edits(&k)) && key("backspace").is_some_and(|k| edits(&k)));
        assert!(key("enter").is_some_and(|k| !edits(&k)));
    }

    #[test]
    fn a_task_sends_its_page_to_the_internet_and_this_mac_never_the_local_network() {
        let go = |typed: &str| agent_address(typed, WebReach::Local).map(|(url, _)| url);
        assert_eq!(go("example.com/a"), Ok("https://example.com/a".into()));
        assert_eq!(go("https://172.32.0.1/"), Ok("https://172.32.0.1/".into()));
        assert_eq!(go("https://8.8.8.8/"), Ok("https://8.8.8.8/".into()));
        assert_eq!(go("https://0x8.0x8.0x8.0x8/").map(|_| ()), Ok(()));
        assert_eq!(go("https://[2606:4700::1111]/").map(|_| ()), Ok(()));
        assert_eq!(go("https://xn--bcher-kva.example/").map(|_| ()), Ok(()));
        assert_eq!(go("https://[64:ff9b::808:808]/").map(|_| ()), Ok(()));
        for local in [
            "http://10.0.0.1/admin",
            "http://192.168.1.1",
            "http://172.20.0.5",
            "http://169.254.169.254/latest/meta-data",
            "http://[fd00::1]/",
            "http://printer.local/",
            "http://intranet/",
            "file:///etc/passwd",
            "/etc/passwd",
            // As a browser reads them: other forms of an IPv4 address, IPv4 in IPv6; a sign-in before `@` (`web_url`).
            "http://x@127.0.0.1/",
            "http://0.0.0.0/",
            "http://[::]/",
            "http://user:pw@10.0.0.1:8080/",
            "http://[::ffff:127.0.0.1]/",
            "http://[::ffff:7f00:1]/",
            "http://[fe80::1]/",
            "http://100.64.0.1/",
            "http://１２７．０．０．１/",
            "http://127。0。0。1/",
            "http://ｌｏｃａｌｈｏｓｔ/",
            "http://127.0.0.1\u{ad}/",
            "http://[64:ff9b::10.0.0.1]/",
            "http://[2002:a00:1::]/",
            "http://[fec0::1]/",
            "http://[64:ff9b:1::a00:1]/",
            "http://[64:ff9b:0:a00:1::]/",
            "http://[2001:0:4136:e378:8000:63bf:3fff:fdd2]/",
        ] {
            assert!(go(local).is_err(), "{local}");
            assert!(agent_address(local, WebReach::Public).is_err(), "{local}");
        }
        // Read as a browser reads it, a name or no lookup at all.
        assert_eq!(
            agent_address("example.com/a", WebReach::Local),
            Ok(("https://example.com/a".into(), Some("example.com".into())))
        );
        assert_eq!(agent_address("https://8.8.8.8/", WebReach::Local).map(|(_, lookup)| lookup), Ok(None));
    }

    #[test]
    fn this_mac_is_a_tasks_by_default_and_never_at_reach_public() {
        for mac in [
            "localhost:3000",
            "https://localhost:5175/",
            "http://127.0.0.1:8799/",
            "http://127.9.8.7/",
            "http://[::1]:8080/",
            "http://api.localhost/",
            "http://0x7f.0.0.1/",
            "http://0177.0.0.1/",
            "http://2130706433/",
            "http://127.1/",
            "http://0x7f000001/",
            "http://127.0.0.1./",
        ] {
            assert_eq!(agent_address(mac, WebReach::Local).map(|(_, lookup)| lookup), Ok(None), "{mac}");
            assert_eq!(agent_address(mac, WebReach::Public), Err(NOT_INTERNET), "{mac}");
        }
        assert_eq!(agent_address("http://10.0.0.1/", WebReach::Local), Err(NOT_LOOPBACK));
    }

    #[test]
    fn a_name_goes_only_where_every_address_it_looked_up_may() {
        let ips = |list: &[&str]| list.iter().map(|ip| ip.parse().unwrap()).collect::<Vec<std::net::IpAddr>>();
        assert_eq!(agent_resolved(&ips(&["93.184.215.14", "2606:2800::1"]), WebReach::Local), Ok(()));
        assert_eq!(agent_resolved(&ips(&["127.0.0.1", "::1"]), WebReach::Local), Ok(()));
        assert_eq!(agent_resolved(&ips(&["127.0.0.1"]), WebReach::Public), Err(NOT_INTERNET));
        // A public name rebinding to the local network, wholly or in part.
        for local in [
            &["10.0.0.1"][..],
            &["192.168.1.1"],
            &["172.16.0.1"],
            &["198.18.0.1"],
            &["fd00::1"],
            &["::ffff:10.0.0.1"],
            &["93.184.215.14", "10.0.0.1"],
        ] {
            assert_eq!(agent_resolved(&ips(local), WebReach::Local), Err(NOT_LOOPBACK), "{local:?}");
            assert_eq!(agent_resolved(&ips(local), WebReach::Public), Err(NOT_INTERNET), "{local:?}");
            assert_eq!(agent_resolved(&ips(local), WebReach::Network), Ok(()), "{local:?}");
        }
        // NAT64 outside its `/96`: where its IPv4 sits cannot be read, refused at any reach.
        for unread in [&["64:ff9b:0:a00:1::"][..], &["64:ff9b:1:a00:1::"]] {
            assert_eq!(agent_resolved(&ips(unread), WebReach::Network), Err(UNREAD), "{unread:?}");
        }
        assert!(agent_resolved(&[], WebReach::Network).is_err());
    }

    /// At reach `network` the local network goes too; a host that cannot be read, and an address no
    /// task may reach, never do.
    #[test]
    fn a_document_is_checked_where_it_came_from() {
        let at = |ip, port, url| came_from((Some(ip), port, url), WebReach::Local);
        assert_eq!(at("10.0.0.5", Some(80), "http://made-up.example/"), Err(NOT_LOOPBACK), "rebinding");
        assert_eq!(at("10.0.0.5", Some(8080), "http://made-up.example:8080/x"), Err(NOT_LOOPBACK));
        assert_eq!(at("10.0.0.5", Some(3128), "https://made-up.example/"), Ok(()), "a proxy's port");
        assert_eq!(at("10.0.0.5", None, "http://made-up.example/"), Err(NOT_LOOPBACK), "no port: checked");
        assert_eq!(at("::1", Some(5174), "https://localhost:5174/"), Ok(()));
        let public = |ip| came_from((Some(ip), Some(443), "https://made-up.example/"), WebReach::Public);
        assert_eq!(public("[::1]"), Err(NOT_INTERNET));
        assert_eq!(public("93.184.216.34"), Ok(()));
        let network = came_from((Some("169.254.169.254"), Some(80), "http://made-up.example/"), WebReach::Network);
        assert_eq!(network, Err(NEVER));
        assert_eq!(came_from((None, None, "https://made-up.example/"), WebReach::Public), Ok(()), "a service worker's");
        assert_eq!(came_from((Some(""), Some(443), "https://made-up.example/"), WebReach::Public), Ok(()));
    }

    #[test]
    fn a_step_of_a_tasks_page_is_checked_at_its_reach() {
        assert_eq!(hop("http://127.0.0.1:5174/login", WebReach::Local), Hop::Go);
        assert_eq!(hop("http://127.0.0.1/", WebReach::Public), Hop::Stop(NOT_INTERNET));
        assert_eq!(hop("http://192.168.1.1/", WebReach::Local), Hop::Stop(NOT_LOOPBACK));
        assert_eq!(hop("http://router.local/", WebReach::Local), Hop::Stop(NOT_LOOPBACK));
        assert_eq!(hop("http://169.254.169.254/", WebReach::Network), Hop::Stop(NEVER));
        assert_eq!(hop("https://example.com/a", WebReach::Public), Hop::Look("example.com".into()));
        assert!(matches!(hop("file:///etc/passwd", WebReach::Network), Hop::Stop(_)));
        assert_eq!(hop("about:blank", WebReach::Public), Hop::Go);
    }

    #[test]
    fn a_local_files_frame_shows_a_local_file_and_a_web_pages_never() {
        let page = "file:///w/index.html";
        let frame = |url, page| frame_hop(url, page, WebReach::Local);
        assert_eq!(frame("file:///w/opus/index.html#b", page), Hop::Go);
        for web in ["https://made-up.example/", "http://127.0.0.1:5174/", "about:blank", ""] {
            assert!(matches!(frame("file:///w/a.html", web), Hop::Stop(_)), "{web}");
        }
        assert!(matches!(frame("file://host/a.html", page), Hop::Stop(_)), "another machine's");
        assert_eq!(frame("http://192.168.1.1/", page), Hop::Stop(NOT_LOOPBACK), "the web is still checked");
        assert_eq!(frame("https://example.com/a", page), Hop::Look("example.com".into()));
    }

    #[test]
    fn script_runs_only_where_a_profiles_devtools_lets_it() {
        assert_eq!(develops("https://localhost:5174/", Devtools::Local), Ok(()));
        assert_eq!(develops("http://127.0.0.1:8080/x", Devtools::Local), Ok(()));
        assert_eq!(develops("http://app.localhost/", Devtools::Local), Ok(()));
        assert_eq!(develops("https://made-up.example/", Devtools::Local), Err(DEVTOOLS_LOCAL));
        assert_eq!(
            develops("https://10.0.0.5/", Devtools::Local),
            Err(DEVTOOLS_LOCAL),
            "the local network is not this Mac"
        );
        assert_eq!(develops("https://localhost:5174/", Devtools::Off), Err(DEVTOOLS_OFF));
        assert_eq!(develops("https://made-up.example/", Devtools::On), Ok(()));
        assert_eq!(develops("file:///Users/made-up/a.html", Devtools::On), Err(DEVTOOLS_WEB));
        assert_eq!(develops("null", Devtools::On), Err(DEVTOOLS_WEB), "a sandboxed page's origin");
        assert_eq!(develops("about:blank", Devtools::Local), Err(DEVTOOLS_LOCAL));
    }

    #[test]
    fn a_scripts_result_is_its_value_or_what_it_threw() {
        use serde_json::json;
        assert_eq!(
            evaled(&json!({"result": {"type": "number", "value": 2}})),
            Ok(json!({"type": "number", "value": 2}))
        );
        assert_eq!(evaled(&json!({"result": {"type": "undefined"}})), Ok(json!({"type": "undefined"})));
        let nan = json!({"result": {"type": "number", "unserializableValue": "NaN"}});
        assert_eq!(evaled(&nan), Ok(json!({"type": "number", "value": "NaN"})));
        let big = json!({"result": {"type": "string", "value": "x".repeat(EVAL_MOST)}});
        assert!(evaled(&big).is_err_and(|why| why.contains("over 32 KB")));
        let threw = |exception| evaled(&json!({"exceptionDetails": {"text": "Uncaught", "exception": exception}}));
        assert_eq!(threw(json!({"description": "Error: made-up"})), Ok(json!({"threw": "Error: made-up"})));
        assert_eq!(threw(json!({"type": "string", "value": "expired"})), Ok(json!({"threw": "expired"})));
        assert_eq!(threw(json!({"type": "number", "value": 401})), Ok(json!({"threw": "401"})));
        assert_eq!(threw(json!({"type": "undefined"})), Ok(json!({"threw": "Uncaught"})));
    }

    /// Only a script sure not to have run is one to run again.
    #[test]
    fn a_script_that_may_have_run_is_never_said_not_to_have() {
        assert!(!eval_failed(Some("uniqueContextId not found")).0);
        for error in [
            None,
            Some("Promise was collected"),
            Some("Cannot find context with specified id"),
            Some("Object reference chain is too long"),
        ] {
            assert!(eval_failed(error).0, "{error:?}");
        }
        assert!(eval_failed(None).1.contains("may have run"));
    }

    #[test]
    fn a_pages_network_is_quiet_once_nothing_counted_is_in_flight() {
        let sent = |id: &str, url: &str, kind: &str, at: f64| {
            let params = serde_json::json!({"requestId": id, "timestamp": at, "type": kind, "request": {"url": url, "method": "GET"}});
            ("Network.requestWillBeSent", params)
        };
        let done =
            |id: &str, at: f64| ("Network.loadingFinished", serde_json::json!({"requestId": id, "timestamp": at}));
        let mut net = Net::default();
        let hear = |net: &mut Net, (method, params): (&str, serde_json::Value)| net.heard(method, &params);
        hear(&mut net, sent("1", "https://made-up.example/api/save?token=made-up", "Fetch", 1.));
        hear(&mut net, sent("2", "wss://made-up.example/live", "WebSocket", 1.));
        hear(&mut net, sent("3", "https://made-up.example/poll", "XHR", 1.));
        let mut quiet = Quiet::default();
        let pending = quiet.look(&net, None, 0, 500).unwrap_err();
        assert_eq!(
            pending,
            ["https://made-up.example/api/save", "https://made-up.example/poll"],
            "a socket never counts"
        );
        // Filtered: the poll alone keeps `/api/` from quiet no longer.
        let mut api = Quiet::default();
        assert_eq!(api.look(&net, Some("/API/"), 0, 500).unwrap_err().len(), 1);
        hear(&mut net, done("1", 2.));
        assert_eq!(api.look(&net, Some("/api/"), 100, 500), Err(vec![]), "quiet, but not for 500 ms yet");
        assert_eq!(api.look(&net, Some("/api/"), 600, 500), Ok(()));
        // A new request is activity, even if done before the next look.
        hear(&mut net, sent("4", "https://made-up.example/api/more", "Fetch", 3.));
        hear(&mut net, done("4", 3.1));
        assert_eq!(api.look(&net, Some("/api/"), 700, 500), Err(vec![]));
        assert_eq!(api.look(&net, Some("/api/"), 1200, 500), Ok(()));
        // A long poll stops counting `LONG_MS` after this wait first saw it.
        assert_eq!(quiet.look(&net, None, LONG_MS - 1, 500).unwrap_err(), ["https://made-up.example/poll"]);
        assert_eq!(quiet.look(&net, None, LONG_MS, 500), Err(vec![]));
        assert_eq!(quiet.look(&net, None, LONG_MS + 500, 500), Ok(()));
        // A request at the same time as the last, heard and done between looks: activity still.
        hear(&mut net, sent("5", "https://made-up.example/api/same", "Fetch", 3.));
        hear(&mut net, done("5", 3.2));
        assert_eq!(api.look(&net, Some("/api/"), 1300, 500), Err(vec![]));
        // A redirect's next leg is new: its age starts when this wait first sees it.
        hear(&mut net, sent("6", "https://made-up.example/api/start", "Fetch", 4.));
        assert!(api.look(&net, Some("/api/"), 1400, 500).is_err());
        let next = serde_json::json!({"requestId": "6", "timestamp": 9., "type": "Fetch",
            "redirectResponse": {"status": 302}, "request": {"url": "https://made-up.example/api/finish", "method": "GET"}});
        hear(&mut net, ("Network.requestWillBeSent", next));
        let at = 1400 + LONG_MS - 100;
        assert_eq!(api.look(&net, Some("/api/"), at, 500).unwrap_err(), ["https://made-up.example/api/finish"]);
        // Full, the ended rows go first: one still in flight stays counted.
        for n in 0..NET_KEPT {
            hear(&mut net, sent(&format!("img{n}"), "https://made-up.example/i.png", "Image", 10.));
            hear(&mut net, done(&format!("img{n}"), 10.1));
        }
        assert_eq!(api.look(&net, Some("/api/"), at + 1, 500).unwrap_err(), ["https://made-up.example/api/finish"]);
    }

    #[test]
    fn a_pages_requests_are_listed_without_query_headers_or_bodies() {
        use serde_json::json;
        let mut net = Net::default();
        let sent = |id: &str, url: &str, at: f64| {
            json!({"requestId": id, "timestamp": at, "type": "Fetch",
                "request": {"url": url, "method": "POST", "headers": {"Authorization": "Bearer made-up"}}})
        };
        net.heard("Network.requestWillBeSent", &sent("1", "https://u:p@api.example/v4/execute?token=made-up#x", 1.0));
        net.heard("Network.responseReceived", &json!({"requestId": "1", "response": {"status": 404}}));
        net.heard("Network.loadingFinished", &json!({"requestId": "1", "timestamp": 1.25, "encodedDataLength": 120}));
        net.heard("Network.requestWillBeSent", &sent("2", "https://cdn.example/a.js", 2.0));
        net.heard(
            "Network.loadingFailed",
            &json!({"requestId": "2", "timestamp": 2.5, "errorText": "net::ERR_FAILED"}),
        );
        // A redirect: the first row ends with its status, the next starts under the same id.
        net.heard("Network.requestWillBeSent", &sent("3", "https://a.example/old", 3.0));
        let moved = json!({"requestId": "3", "timestamp": 3.1, "type": "Document",
            "request": {"url": "https://a.example/new", "method": "GET"},
            "redirectResponse": {"status": 302, "encodedDataLength": 80}});
        net.heard("Network.requestWillBeSent", &moved);
        net.heard("Network.responseReceived", &json!({"requestId": "3", "response": {"status": 200}}));
        let (rows, total) = net.list(None, None);
        assert_eq!(total, 4);
        let first = &rows[0];
        assert_eq!(first.url, "https://api.example/v4/execute", "no sign-in, query or fragment");
        assert_eq!((first.status, first.bytes, first.ms), (Some(404), Some(120), Some(250)));
        assert_eq!(rows[1].failed.as_deref(), Some("net::ERR_FAILED"));
        assert_eq!(
            (rows[2].url.as_str(), rows[2].status, rows[2].bytes),
            ("https://a.example/old", Some(302), Some(80))
        );
        assert_eq!(
            (rows[3].url.as_str(), rows[3].status, rows[3].kind.as_str()),
            ("https://a.example/new", Some(200), "Document")
        );
        let said = serde_json::to_string(&rows).unwrap_or_default();
        assert!(!said.contains("made-up") && !said.contains("Bearer"), "{said}");
        // A query past a backtick is gone too; `data:` and `file:` are no request to the network.
        net.heard("Network.requestWillBeSent", &sent("4", "https://b.example/a?q=ok`&token=made-up", 4.0));
        net.heard("Network.requestWillBeSent", &sent("5", "data:application/json,{\"made-up\":1}", 4.0));
        net.heard("Network.requestWillBeSent", &sent("6", "file:///Users/made-up/taxes.html", 4.0));
        let long = format!("https://x.example/{}", "a://".repeat(200_000));
        net.heard("Network.requestWillBeSent", &sent("7", &long, 4.0));
        // A WebSocket's handshake.
        net.heard("Network.webSocketCreated", &json!({"requestId": "8", "url": "wss://live.example/socket?t=made-up"}));
        let shook = json!({"requestId": "8", "timestamp": 5.0, "response": {"status": 101}});
        net.heard("Network.webSocketHandshakeResponseReceived", &shook);
        let (rows, _) = net.list(None, None);
        assert_eq!(rows[4].url, "https://b.example/a");
        // Cut, read in a moment (300 characters and an ellipsis).
        assert!(rows[5].url.chars().count() <= 301 && rows[5].url.starts_with("https://x.example/"));
        assert_eq!(
            (rows[6].url.as_str(), rows[6].kind.as_str(), rows[6].status),
            ("wss://live.example/socket", "WebSocket", Some(101))
        );
        assert_eq!(rows.len(), 7, "no data: or file: row");
        let said = serde_json::to_string(&rows).unwrap_or_default();
        assert!(!said.contains("made-up"), "{said}");
        // By pattern, any case; the last `limit`.
        let (rows, total) = net.list(Some("V4/EXEC"), None);
        assert_eq!((rows.len(), total), (1, 1));
        assert_eq!(net.list(None, Some(1)).0[0].url, "wss://live.example/socket");
        // At most `NET_KEPT`: the oldest go.
        for n in 0..NET_KEPT {
            net.heard("Network.requestWillBeSent", &sent(&format!("k{n}"), "https://made.up/k", 9.0));
        }
        assert_eq!(net.list(Some("api.example"), None).1, 0);
        assert_eq!(net.list(None, Some(9999)).0.len(), NET_LISTED);
    }

    /// What a page's own document posts, `body` from `document`, its loader `loader`.
    fn posted(id: &str, document: &str, loader: &str, body: serde_json::Value) -> serde_json::Value {
        serde_json::json!({"requestId": id, "loaderId": loader, "documentURL": document, "timestamp": 1.0, "type": "Fetch",
            "request": {"url": format!("https://api.example/{id}"), "method": "POST", "hasPostData": true, "postData": body}})
    }

    #[test]
    fn a_requests_body_is_kept_only_from_a_document_under_develop() {
        use serde_json::json;
        const DEV: &str = "http://localhost:5174/";
        let body = |net: &Net, id: &str| {
            let (rows, _) = net.list(Some(&format!("example/{id}")), None);
            rows.last().and_then(|row| row.body.clone())
        };
        let mut net = Net::default();
        let send = "Network.requestWillBeSent";
        net.heard(send, &posted("before", DEV, "L1", json!("made-up")));
        assert_eq!(body(&net, "before"), None, "not under Develop");
        net.develop(Some(Devtools::Local));
        assert_eq!(body(&net, "before"), None, "nor once it is: never kept");
        net.heard(send, &posted("a", DEV, "L1", json!("{\"n\":1}")));
        net.heard(send, &posted("site", "https://made-up.example/", "L1", json!("made-up")));
        assert_eq!((body(&net, "a").as_deref(), body(&net, "site")), (Some("{\"n\":1}"), None), "devtools: local");
        // The same grant again keeps them; another forgets them.
        net.develop(Some(Devtools::Local));
        assert!(body(&net, "a").is_some());
        net.develop(None);
        net.develop(Some(Devtools::Local));
        assert_eq!(body(&net, "a"), None, "a grant taken away and given back");
        // A form that navigates: the page before's, never kept.
        net.heard(send, &posted("b", DEV, "L1", json!("old")));
        let mut form = posted("form", DEV, "L2", json!("made-up"));
        form["type"] = json!("Document");
        net.heard(send, &form);
        assert!(body(&net, "b").is_some() && body(&net, "form").is_none());
        assert!(net.list(Some("example/form"), None).0[0].body_cut, "said, not given");
        // A frame within the page forgets nothing; the page's next document (an error page too) does.
        let went = |frame: &str, parent: Option<&str>, loader: &str| json!({"frame": {"id": frame, "parentId": parent, "loaderId": loader}});
        net.navigated(&went("inner", Some("top"), "L1a"));
        assert!(body(&net, "b").is_some());
        net.navigated(&went("top", None, "L2"));
        let row = net.list(Some("example/b"), None).0.remove(1);
        assert_eq!((row.body, row.body_cut), (None, true), "it had one");
        // The last page's beacon, or its redirect, heard late: not kept. The page's own and its frames' are.
        net.heard(send, &posted("beacon", DEV, "L1", json!("late")));
        net.navigated(&went("inner", Some("top"), "L2a"));
        net.heard(send, &posted("c", DEV, "L2", json!("new")));
        net.heard(send, &posted("d", DEV, "L2a", json!("inner")));
        assert_eq!(body(&net, "beacon"), None);
        assert_eq!((body(&net, "c").as_deref(), body(&net, "d").as_deref()), (Some("new"), Some("inner")));
        net.detached(&json!({"frameId": "inner", "reason": "remove"}));
        assert_eq!(net.live.as_ref().map(HashMap::len), Some(1), "a frame gone is forgotten");
        assert_eq!(net.list(None, None).1, 8, "their rows stay");
    }

    #[test]
    fn a_requests_body_is_cut_and_so_are_a_pages_and_a_replys() {
        use serde_json::json;
        let mut net = Net::default();
        net.develop(Some(Devtools::On));
        let send = |net: &mut Net, id: &str, body: serde_json::Value| {
            net.heard("Network.requestWillBeSent", &posted(id, "https://made-up.example/", "L1", body));
            net.list(None, Some(1)).0.remove(0)
        };
        // Cut between characters: `é` is two bytes.
        let row = send(&mut net, "long", json!(format!("x{}", "é".repeat(NET_BODY))));
        assert_eq!((row.body.map(|b| b.len()), row.body_cut), (Some(NET_BODY - 1), true));
        let row = send(&mut net, "unsent", json!(null));
        assert_eq!((row.body, row.body_cut), (None, true), "too long for the event");
        for n in 0..40 {
            send(&mut net, &format!("n{n}"), json!("y".repeat(NET_BODY)));
        }
        let (rows, _) = net.list(None, None);
        let given: Vec<bool> = rows.iter().map(|row| row.body.is_some()).collect();
        assert_eq!(given.iter().filter(|given| **given).count(), NET_BODIES_LISTED / NET_BODY);
        assert!(given[rows.len() - 1] && !given[2] && rows[2].body_cut, "the newest");
        let kept = net.rows.iter().filter_map(|(_, _, row, _)| row.body.as_ref()).map(String::len).sum::<usize>();
        assert_eq!(kept, NET_BODIES);
    }

    #[test]
    fn an_address_is_one_as_chromium_writes_it() {
        assert!(same_address("https://Example.com", "https://example.com/"));
        assert!(same_address("http://127.0.0.1:8/a?b", "http://127.0.0.1:8/a?b"));
        assert!(same_address("https://x.example?q", "https://x.example/?q"));
        assert!(!same_address("https://example.com/a", "https://example.com/b"));
        assert!(!same_address("about:blank", "about:blank"), "no host: never the same");
    }

    #[test]
    fn a_navigation_is_the_users_only_just_after_their_own_input() {
        let s = |ms| Some(std::time::Duration::from_millis(ms));
        let input = |ago, task| Lately { input: ago, task, ..Lately::default() };
        let ms = std::time::Duration::from_millis;
        assert!(users_click(ms(300), None) && !users_click(ms(2500), None), "lately");
        assert!(users_click(ms(300), s(5000)) && !users_click(ms(300), s(100)), "the task acted since");
        assert!(users_hop(false, false, true, input(s(300), None)), "their click, the task idle");
        assert!(users_hop(false, false, true, input(s(300), s(5000))), "the task acted before");
        assert!(!users_hop(false, false, true, input(s(300), s(100))), "the task acted since");
        assert!(!users_hop(false, false, false, input(s(300), None)), "no gesture: the page's timer");
        assert!(!users_hop(false, false, true, input(s(2500), None)), "too long ago: a page's own");
        assert!(users_hop(false, false, false, Lately { ui: s(50), ..Lately::default() }), "their address");
        assert!(
            !users_hop(false, false, false, Lately { ui: s(300), task: s(100), input: None }),
            "a task's script since"
        );
        assert!(!users_hop(false, false, true, Lately::default()));
        assert!(users_hop(true, true, false, input(None, s(1))), "a redirect is its navigation's");
        assert!(!users_hop(true, false, true, input(s(1), None)));
    }

    #[test]
    fn at_reach_network_the_local_network_goes_and_an_unread_host_never() {
        for lan in [
            "http://10.0.0.1/admin",
            "http://192.168.64.2:8080/",
            "http://172.20.0.5",
            "http://[fd00::1]/",
            "http://printer.local/",
            "http://intranet/",
            "http://[fe80::1]/",
            "http://localhost:5174/",
        ] {
            assert!(agent_address(lan, WebReach::Network).is_ok(), "{lan}");
        }
        // A name is looked up at every reach: an answer no task may reach is refused there too.
        assert_eq!(agent_address("example.com", WebReach::Network).map(|(_, l)| l), Ok(Some("example.com".into())));
        assert_eq!(agent_address("printer.local", WebReach::Network).map(|(_, l)| l), Ok(Some("printer.local".into())));
        let ips = |list: &[&str]| list.iter().map(|ip| ip.parse().unwrap()).collect::<Vec<std::net::IpAddr>>();
        assert_eq!(agent_resolved(&ips(&["10.0.0.1", "93.184.215.14"]), WebReach::Network), Ok(()));
        for never in [
            "0.0.0.0",
            "0.1.2.3",
            "224.0.0.1",
            "255.255.255.255",
            "169.254.169.254",
            "::",
            "ff02::1",
            "fd00:ec2::254",
            "::ffff:169.254.169.254",
            "::ffff:0.0.0.0",
            "::169.254.169.254",
            "64:ff9b::a9fe:a9fe",
            "2002:a9fe:a9fe::",
            "2002:e000:1::",
        ] {
            assert_eq!(agent_resolved(&ips(&[never]), WebReach::Network), Err(NEVER), "{never}");
        }
        for never in [
            "http://0.0.0.0:8080/",
            "http://169.254.169.254/latest/meta-data",
            "http://[ff02::1]/",
            "http://[::]/",
            "http://224.0.0.1/",
            "http://[::ffff:169.254.169.254]/",
            "http://[::169.254.169.254]/",
            "http://[2002:a9fe:a9fe::]/",
        ] {
            assert_eq!(agent_address(never, WebReach::Network), Err(NEVER), "{never}");
        }
        assert!(agent_address("http://169.254.1.1/", WebReach::Network).is_ok(), "link-local, not metadata");
        assert!(agent_address("http://[::1]/", WebReach::Local).is_ok(), "::1 stays this Mac");
        for unread in [
            "http://１２７．０．０．１/",
            "http://127.0.0.1\u{ad}/",
            "http://[64:ff9b:0:a00:1::]/",
            "http://1.2.3.4.5/",
        ] {
            assert!(agent_address(unread, WebReach::Network).is_err(), "{unread}");
        }
        assert_eq!(agent_address("http://999.1.1.1/", WebReach::Network), Err(UNREAD));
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
