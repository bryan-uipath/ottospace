//! `web_steps`: a task's list of steps on its web page, run in order in one call. What a step may
//! say, how many, and which node its target names; the shell runs them (`docs/ai/web-agent-tools.md`).

use serde::Deserialize;

use crate::agent_mode::AppUse;
use crate::ax::Node;

/// The most steps in one call, and of them pictures.
pub const MOST: usize = 20;
pub const PICTURES_MOST: usize = 5;
/// How long the whole list may take: unless named, and at most.
pub const TIME_MS: u64 = 30_000;
pub const TIME_MOST_MS: u64 = 60_000;
/// How long a step waits for its target unless it names another time.
pub const STEP_MS: u64 = 5_000;
/// The most nodes a `read` keeps, and the page's tree at a failure.
pub const READ_NODES: usize = 500;
pub const FAILED_NODES: usize = 200;
/// How deep a target may nest: itself, and each `within`.
pub const NESTED_MOST: usize = 4;
/// The most nodes named when a target is more than one.
pub const NAMED_MOST: usize = 5;

/// The farthest a drag's drop is from its node, in points, each way.
const BY_MOST: f64 = 5_000.;

/// The mouse button of a click. Right: the page's own menu, never the browser's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    #[default]
    Left,
    Right,
}

/// A page's last right presses, the user's and tasks', to tell whose a menu asked for later is: a slow
/// page asks late, one with its own menu never. Places in points of the page.
#[derive(Debug, Default)]
pub struct RightPresses(Vec<RightPress>);

#[derive(Debug)]
struct RightPress {
    at: (f64, f64),
    task: bool,
    refused: bool,
}

impl RightPress {
    fn is_at(&self, at: (f64, f64)) -> bool {
        (self.at.0 - at.0).abs() <= 1. && (self.at.1 - at.1).abs() <= 1.
    }
}

impl RightPresses {
    const KEPT: usize = 8;

    pub fn pressed(&mut self, at: (f64, f64), task: bool) {
        if self.0.len() == Self::KEPT {
            self.0.remove(0);
        }
        self.0.push(RightPress { at, task, refused: false });
    }

    /// Whether the menu asked for at `at` is a task's, and so refused: the newest press there says, or
    /// the newest of all. The user's is told once.
    pub fn refuses(&mut self, at: (f64, f64)) -> bool {
        let there = self.0.iter().rposition(|press| press.is_at(at));
        let Some(index) = there.or(self.0.len().checked_sub(1)) else { return false };
        let press = &mut self.0[index];
        if press.task {
            press.refused = true;
            return true;
        }
        self.0.remove(index);
        false
    }

    /// Whether the menu of a task's press at `at` was refused.
    pub fn refused(&self, at: (f64, f64)) -> bool {
        self.0.iter().rev().find(|press| press.task && press.is_at(at)).is_some_and(|press| press.refused)
    }
}

/// One step, by its `do`. e.g. `{"do":"click","target":{"role":"menuitem","name":"Debug"}}`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    Click {
        target: Target,
        #[serde(default)]
        button: Button,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// The pointer onto its target, left there: what shows under it stays for the next steps.
    Hover {
        target: Target,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// Its target pressed, carried and let go on `to`'s middle, or `by` points from there (no `to`: from its own).
    Drag {
        target: Target,
        #[serde(default)]
        to: Option<Target>,
        #[serde(default)]
        by: Option<(f64, f64)>,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// `replace`: what the field holds goes first.
    Type {
        target: Target,
        text: String,
        #[serde(default)]
        replace: bool,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// An option of a native `<select>`, by the label it shows (`choose`).
    Select {
        target: Target,
        option: String,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    Key {
        key: String,
    },
    /// Until the target shows; `gone`, until none does.
    Wait {
        target: Target,
        #[serde(default)]
        gone: bool,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// The target's subtree; none, the page's.
    Read {
        #[serde(default)]
        target: Option<Target>,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// A picture of the page.
    Snapshot,
    /// The page's requests, as `web_network` lists them.
    Requests {
        #[serde(default)]
        pattern: Option<String>,
    },
}

/// The node a step is on, looked for as it runs: by `ref`, or by `role` and `name` (a part of it,
/// any case; `exact`, all of it), under a node `within` names.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    #[serde(default, rename = "ref")]
    pub reference: Option<u64>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub exact: bool,
    #[serde(default)]
    pub within: Option<Box<Target>>,
}

impl Step {
    /// Its word, as a call names it.
    pub fn word(&self) -> &'static str {
        match self {
            Step::Click { .. } => "click",
            Step::Hover { .. } => "hover",
            Step::Drag { .. } => "drag",
            Step::Type { .. } => "type",
            Step::Select { .. } => "select",
            Step::Key { .. } => "key",
            Step::Wait { .. } => "wait",
            Step::Read { .. } => "read",
            Step::Snapshot => "snapshot",
            Step::Requests { .. } => "requests",
        }
    }

    /// The single tool's use it is: the same grant, the same row in the task's conversation.
    pub fn used(&self) -> AppUse {
        match self {
            Step::Click { .. } => AppUse::Click,
            Step::Hover { .. } => AppUse::Hover,
            Step::Drag { .. } => AppUse::Drag,
            Step::Type { .. } => AppUse::Type,
            Step::Select { .. } => AppUse::Select,
            Step::Key { .. } => AppUse::Key,
            Step::Wait { .. } => AppUse::Wait,
            Step::Read { .. } => AppUse::Read,
            Step::Snapshot => AppUse::Look,
            Step::Requests { .. } => AppUse::Network,
        }
    }

    pub fn target(&self) -> Option<&Target> {
        match self {
            Step::Click { target, .. }
            | Step::Hover { target, .. }
            | Step::Drag { target, .. }
            | Step::Type { target, .. }
            | Step::Select { target, .. }
            | Step::Wait { target, .. } => Some(target),
            Step::Read { target, .. } => target.as_ref(),
            Step::Key { .. } | Step::Snapshot | Step::Requests { .. } => None,
        }
    }

    /// How long it waits for its target.
    pub fn waits_ms(&self) -> u64 {
        match self {
            Step::Click { timeout_ms, .. }
            | Step::Hover { timeout_ms, .. }
            | Step::Drag { timeout_ms, .. }
            | Step::Type { timeout_ms, .. }
            | Step::Select { timeout_ms, .. }
            | Step::Wait { timeout_ms, .. }
            | Step::Read { timeout_ms, .. } => timeout_ms.unwrap_or(STEP_MS),
            Step::Key { .. } | Step::Snapshot | Step::Requests { .. } => STEP_MS,
        }
    }

    fn check(&self) -> Result<(), String> {
        self.target().map_or(Ok(()), |target| target.check(NESTED_MOST))?;
        match self {
            Step::Type { text, .. } => crate::ax_web::typed(text),
            Step::Drag { to: None, by: None, .. } => Err("a drag needs a to, a by or both".into()),
            Step::Drag { by: Some((x, y)), .. } if ![x, y].iter().all(|d| d.abs() <= BY_MOST) => {
                Err(format!("by: at most {BY_MOST} points each way"))
            }
            Step::Drag { to: Some(to), .. } => to.check(NESTED_MOST).map_err(|why| format!("to: {why}")),
            Step::Select { option, .. } if option.trim().is_empty() => Err("an empty option".into()),
            Step::Key { key } if crate::ax_web::key(key).is_none() => Err(crate::ax_web::no_key(key)),
            _ => Ok(()),
        }
    }
}

/// What is wrong with `steps` before any runs, by the step's number (the first is 1).
pub fn check(steps: &[Step]) -> Result<(), String> {
    if steps.is_empty() || steps.len() > MOST {
        return Err(format!("1 to {MOST} steps at once, not {}", steps.len()));
    }
    if steps.iter().filter(|step| **step == Step::Snapshot).count() > PICTURES_MOST {
        return Err(format!("at most {PICTURES_MOST} snapshots at once"));
    }
    for (at, step) in steps.iter().enumerate() {
        step.check().map_err(|why| format!("step {} ({}): {why}", at + 1, step.word()))?;
    }
    Ok(())
}

impl Target {
    /// `most`: how deep it may still nest.
    fn check(&self, most: usize) -> Result<(), String> {
        let named = self.role.is_some() || self.name.is_some();
        let empty = |text: &Option<String>| text.as_ref().is_some_and(|text| text.trim().is_empty());
        match () {
            _ if most == 0 => Err(format!("within: at most {} deep", NESTED_MOST - 1)),
            _ if empty(&self.role) || empty(&self.name) => Err("an empty role or name".into()),
            _ if self.reference.is_some() && (named || self.within.is_some()) => {
                Err("a target by ref takes no role, name or within".into())
            }
            _ if self.reference.is_none() && !named => Err("a target needs a role, a name or a ref".into()),
            _ if self.exact && self.name.is_none() => Err("exact is of a name".into()),
            _ => self.within.as_ref().map_or(Ok(()), |within| within.check(most - 1)),
        }
    }

    /// Whether `node` itself is one it names, wherever it is. `root`: the page itself, whose name is
    /// its title: only by its role or ref, as a title often says what a button does.
    fn names(&self, node: &Node, root: bool) -> bool {
        if let Some(reference) = self.reference {
            return node.reference == Some(reference);
        }
        if root && self.role.is_none() {
            return false;
        }
        let role = self.role.as_ref().is_none_or(|role| node.role.eq_ignore_ascii_case(role));
        role && self.name.as_ref().is_none_or(|name| {
            let title = node.title.as_deref().unwrap_or_default();
            if self.exact { title == name } else { crate::ax::folded(title).contains(&crate::ax::folded(name)) }
        })
    }

    /// Whether the last of `path` (the page's root first) is one, under what `within` names. Up the
    /// path once: the nearest that fits leaves the most above it for the next `within`.
    fn fits(&self, path: &[&Node]) -> bool {
        let Some((node, above)) = path.split_last() else { return false };
        if !self.names(node, above.is_empty()) {
            return false;
        }
        let mut wanted = self.within.as_deref();
        for (at, node) in above.iter().enumerate().rev() {
            match wanted {
                Some(target) if target.names(node, at == 0) => wanted = target.within.as_deref(),
                Some(_) => {}
                None => break,
            }
        }
        wanted.is_none()
    }
}

/// Where a drag's pointer goes after its press at `from`, one move each: a few points at first, as a page
/// takes a press for a drag only past its own threshold, then even steps, the last twice (a page marks where a
/// drop goes as the pointer rests there).
pub fn path(from: (f64, f64), to: (f64, f64)) -> Vec<(f64, f64)> {
    const NEAR: [f64; 3] = [2., 5., 10.];
    const STEPS: u32 = 12;
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let far = dx.hypot(dy);
    let at = |share: f64| (from.0 + dx * share, from.1 + dy * share);
    let near = NEAR.iter().filter(|near| **near < far / f64::from(STEPS)).map(|near| at(near / far));
    near.chain((1..STEPS).map(|n| at(f64::from(n) / f64::from(STEPS)))).chain([to, to]).collect()
}

/// A `<select>`'s option as its page gives it; `off`: one no hand can choose (disabled, hidden).
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Choice {
    pub label: String,
    pub off: bool,
}

/// Which of `options` `wanted` names: its whole label as written, else in any case, else a part. Never
/// one of two, nor one that is off. e.g. `Port` is `Port`, not `Portugal`.
pub fn choose(options: &[Choice], wanted: &str) -> Result<usize, String> {
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let wanted = words(wanted);
    let folded = crate::ax::folded(&wanted);
    let fits: [&dyn Fn(&str) -> bool; 3] =
        [&|label| label == wanted, &|label| crate::ax::folded(label) == folded, &|label| {
            crate::ax::folded(label).contains(&folded)
        }];
    for fit in fits {
        let named: Vec<usize> = (0..options.len()).filter(|at| fit(&words(&options[*at].label))).collect();
        let open: Vec<usize> = named.iter().copied().filter(|at| !options[*at].off).collect();
        match (open.as_slice(), named.is_empty()) {
            ([], true) => {}
            ([], false) => return Err("that option is disabled".into()),
            ([at], _) => return Ok(*at),
            (many, _) => return Err(format!("{} options fit: give one's whole label", many.len())),
        }
    }
    Err("no option fits".into())
}

/// The nodes of the page `target` names, in reading order.
pub fn find<'a>(root: &'a Node, target: &Target) -> Vec<&'a Node> {
    fn walk<'a>(path: &mut Vec<&'a Node>, target: &Target, out: &mut Vec<&'a Node>) {
        let Some(node) = path.last().copied() else { return };
        if target.fits(path) {
            out.push(node);
        }
        for child in &node.children {
            path.push(child);
            walk(path, target, out);
            path.pop();
        }
    }
    let mut out = Vec::new();
    walk(&mut vec![root], target, &mut out);
    out
}

/// The one node a step is on, or why it cannot be yet: none, or more than one (never guessed at).
pub fn one<'a>(root: &'a Node, target: &Target) -> Result<&'a Node, String> {
    match find(root, target).as_slice() {
        [] => Err("no node fits its target".into()),
        [node] => Ok(node),
        many => Err(format!(
            "{} nodes fit its target (`captured.matches`): name one by role, exact, within or ref",
            many.len()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(role: &str, title: &str, reference: u64, children: Vec<Node>) -> Node {
        Node { role: role.into(), title: Some(title.into()), reference: Some(reference), children, ..Node::default() }
    }

    /// A made-up page: a toolbar's Debug button before a menu's Debug and Debug step.
    fn page() -> Node {
        let bar = node("toolbar", "Main", 2, vec![node("button", "Debug", 3, vec![])]);
        let items = vec![node("menuitem", "Debug", 5, vec![]), node("menuitem", "Debug step", 6, vec![])];
        let dialogs = |title, at| node("dialog", title, at, vec![node("button", "Cancel", at + 1, vec![])]);
        let menu = node("menu", "Run", 4, items);
        node("RootWebArea", "Debug - made-up", 1, vec![bar, menu, dialogs("First", 7), dialogs("Second", 9)])
    }

    fn step(json: &str) -> Step {
        serde_json::from_str(json).unwrap()
    }

    fn refs(json: &str) -> Vec<u64> {
        let target: Target = serde_json::from_str(json).unwrap();
        target.check(NESTED_MOST).unwrap();
        find(&page(), &target).iter().filter_map(|node| node.reference).collect()
    }

    #[test]
    fn a_target_is_found_by_role_and_name_within_a_parent() {
        assert_eq!(refs(r#"{"name":"debug"}"#), [3, 5, 6], "a part, any case; never the page's title");
        assert_eq!(refs(r#"{"role":"menuitem","name":"Debug"}"#), [5, 6]);
        assert_eq!(refs(r#"{"role":"MenuItem","name":"Debug","exact":true}"#), [5]);
        assert_eq!(refs(r#"{"name":"debug","exact":true}"#), [] as [u64; 0], "exact: as written");
        assert_eq!(refs(r#"{"role":"button","name":"Cancel"}"#), [8, 10]);
        assert_eq!(refs(r#"{"role":"button","within":{"role":"dialog","name":"Second"}}"#), [10]);
        // A node is not within itself, and a within may have its own.
        assert_eq!(refs(r#"{"role":"dialog","within":{"role":"dialog"}}"#), [] as [u64; 0]);
        let deep = r#"{"name":"Cancel","within":{"name":"First","within":{"role":"rootwebarea"}}}"#;
        assert_eq!(refs(deep), [8]);
        assert_eq!(refs(r#"{"ref":4}"#), [4]);
    }

    #[test]
    fn a_step_never_guesses_between_two_nodes() {
        let page = page();
        let target = |json: &str| serde_json::from_str::<Target>(json).unwrap();
        assert_eq!(one(&page, &target(r#"{"role":"menu"}"#)).map(|node| node.reference), Ok(Some(4)));
        assert!(one(&page, &target(r#"{"name":"Cancel"}"#)).is_err_and(|why| why.starts_with("2 nodes fit")));
        assert!(one(&page, &target(r#"{"name":"Nowhere"}"#)).is_err_and(|why| why.starts_with("no node")));
    }

    #[test]
    fn a_drag_starts_slowly_and_rests_where_it_ends() {
        let far = path((10., 10.), (250., 10.));
        assert_eq!(far[..3], [(12., 10.), (15., 10.), (20., 10.)], "past a page's threshold");
        assert_eq!(far[3], (30., 10.));
        assert_eq!(far[far.len() - 2..], [(250., 10.); 2]);
        assert!(far.windows(2).all(|two| two[0].0 <= two[1].0), "never back: {far:?}");
        // A short one, back and up; one to where it is stays there.
        let short = path((10., 10.), (4., 2.));
        assert!(short.len() == 13 && short.windows(2).all(|two| two[0].1 >= two[1].1), "{short:?}");
        assert!(path((5., 5.), (5., 5.)).iter().all(|at| *at == (5., 5.)));
    }

    #[test]
    fn an_option_is_chosen_by_its_label_and_never_guessed() {
        let options = |labels: &[&str]| -> Vec<Choice> {
            let choice =
                |label: &&str| Choice { label: label.trim_start_matches('!').into(), off: label.starts_with('!') };
            labels.iter().map(choice).collect()
        };
        let countries = options(&["!Pick one", "Portugal", "Port", "port", "Spain  (north)", "!Peru", "Spain (south)"]);
        assert_eq!(choose(&countries, "Port"), Ok(2), "the whole label, over a part or another case");
        assert_eq!(choose(&countries, "portugal"), Ok(1));
        assert_eq!(choose(&countries, "  Spain (north) "), Ok(4), "spaces as drawn");
        assert_eq!(choose(&countries, "south"), Ok(6));
        for (wanted, why) in
            [("PORT", "2 options"), ("spain", "2 options"), ("Peru", "disabled"), ("Chile", "no option")]
        {
            assert!(choose(&countries, wanted).is_err_and(|said| said.contains(why)), "{wanted}");
        }
        assert_eq!(choose(&options(&["!Made-up", "Made-up"]), "Made-up"), Ok(1), "the one a hand could");
    }

    #[test]
    fn a_click_is_left_unless_it_says_right() {
        let button = |json: &str| match step(json) {
            Step::Click { button, .. } => button,
            other => panic!("{other:?}"),
        };
        assert_eq!(button(r#"{"do":"click","target":{"ref":3}}"#), Button::Left);
        assert_eq!(button(r#"{"do":"click","target":{"ref":3},"button":"right"}"#), Button::Right);
        for bad in
            [r#"{"do":"click","target":{"ref":3},"button":"middle"}"#, r#"{"do":"key","key":"tab","button":"right"}"#]
        {
            assert!(serde_json::from_str::<Step>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_tasks_menu_is_refused_and_the_users_opens_whichever_came_first() {
        let (a, b, c) = ((10., 10.), (50., 50.), (90., 90.));
        // The user's before the task's, both still to ask; the task's page showed its own.
        let mut presses = RightPresses::default();
        presses.pressed(b, false);
        presses.pressed(a, true);
        assert!(!presses.refuses(b), "the user's opens");
        assert!(!presses.refused(a), "not said of the task's");
        // The user's after the task's: the late one is still the task's.
        presses.pressed(b, false);
        assert!(presses.refuses((10.6, 9.5)) && presses.refused(a) && !presses.refuses(b));
        // Two tasks': each its own.
        presses.pressed(b, true);
        presses.pressed(c, true);
        assert!(presses.refuses(b) && presses.refused(b) && !presses.refused(c));
        // At one place, one opens for the user's, never a second for the task's.
        let mut presses = RightPresses::default();
        presses.pressed(a, true);
        presses.pressed(a, false);
        assert_eq!((presses.refuses(a), presses.refuses(a)), (false, true));
        // Asked for elsewhere: the newest press's. None: the user's.
        assert!(presses.refuses(c));
        assert!(!RightPresses::default().refuses(a));
    }

    #[test]
    fn a_list_is_checked_whole_before_any_step_runs() {
        let click = step(r#"{"do":"click","target":{"name":"Run"}}"#);
        assert_eq!(check(&[click.clone(), step(r#"{"do":"snapshot"}"#), step(r#"{"do":"read"}"#)]), Ok(()));
        assert!(check(&[]).is_err());
        assert!(check(&vec![click.clone(); MOST]).is_ok());
        assert!(check(&vec![click.clone(); MOST + 1]).is_err());
        assert!(check(&vec![Step::Snapshot; PICTURES_MOST + 1]).is_err());
        for (bad, why) in [
            (r#"{"do":"click","target":{}}"#, "needs a role"),
            (r#"{"do":"hover","target":{}}"#, "needs a role"),
            (r#"{"do":"select","target":{"ref":3},"option":" "}"#, "empty option"),
            (r#"{"do":"drag","target":{"ref":3}}"#, "needs a to"),
            (r#"{"do":"drag","target":{"ref":3},"to":{}}"#, "to: a target needs"),
            (r#"{"do":"drag","target":{"ref":3},"to":{"ref":4},"by":[0,5001]}"#, "at most 5000"),
            (r#"{"do":"click","target":{"name":" "}}"#, "empty"),
            (r#"{"do":"click","target":{"ref":3,"name":"Run"}}"#, "by ref"),
            (r#"{"do":"wait","target":{"role":"dialog","exact":true}}"#, "exact"),
            (r#"{"do":"wait","target":{"role":"dialog","within":{}}}"#, "needs a role"),
            (
                r#"{"do":"wait","target":{"role":"a","within":{"role":"b","within":{"role":"c","within":{"role":"d","within":{"role":"e"}}}}}}"#,
                "at most 3 deep",
            ),
            (r#"{"do":"key","key":"q"}"#, "no key"),
        ] {
            let refused = check(&[click.clone(), step(bad)]).unwrap_err();
            assert!(refused.starts_with("step 2 (") && refused.contains(why), "{bad}: {refused}");
        }
        let long = Step::Type {
            target: Target { reference: Some(3), ..Target::default() },
            text: "a".repeat(crate::ax_web::MAX_TYPED + 1),
            replace: false,
            timeout_ms: None,
        };
        assert!(check(&[long]).is_err());
        // A word no step takes is an error, not dropped.
        for bad in
            [r#"{"do":"click","target":{"text":"Run"}}"#, r#"{"do":"eval"}"#, r#"{"do":"key","key":"tab","x":1}"#]
        {
            assert!(serde_json::from_str::<Step>(bad).is_err(), "{bad}");
        }
    }
}
