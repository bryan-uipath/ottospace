//! The extended accessibility mode (`docs/ai/pick-and-app-profiles.md` §3, §5): an Electron or
//! Chromium app builds its full accessibility tree only once a client asks, by writing one
//! attribute on the app. ottospace asks only while a reason holds (the user's own sneak mode on one
//! of the app's panes, or the user's comment mode over one of its windows), never writes over a mode already on, and writes off only what it
//! wrote on. What differs between apps is its profile, asked by capability.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::PaneId;

/// Why a client's step that only the shell may take is refused.
pub const SHELLS_ALONE: &str = "only ottospace says what an app is and what its accessibility tree did";
/// Why turning the mode off is refused to anyone but the user.
pub const USERS_ALONE: &str = "only the user turns an app's accessibility mode off";

/// Electron's own framework, in an Electron app's `Contents/Frameworks`.
pub const ELECTRON_FRAMEWORK: &str = "Electron Framework.framework";

/// What an app is built with, from its bundle's frameworks: the core decides, the platform reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    #[default]
    AppKit,
    Electron,
    Chromium,
}

/// The family of an app whose bundle holds `frameworks` (folder names under
/// `Contents/Frameworks`): Electron's own framework first, a Chromium one next.
pub fn family(frameworks: &[String]) -> Family {
    let has = |name: &str| frameworks.iter().any(|framework| framework == name);
    if has(ELECTRON_FRAMEWORK) {
        Family::Electron
    } else if frameworks.iter().any(|framework| framework.ends_with(" Framework.framework") && chromium(framework)) {
        Family::Chromium
    } else {
        Family::AppKit
    }
}

/// Chrome, Chromium, Edge, Brave, Arc: each ships its engine as `<Name> Framework.framework`.
fn chromium(framework: &str) -> bool {
    ["Chrome", "Chromium", "Edge", "Brave", "Arc", "Vivaldi", "Opera"].iter().any(|name| framework.contains(name))
}

/// The attribute that asks an app for its full tree. A closed set: the crash record names one of
/// these, never a string read from a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Attribute {
    #[serde(rename = "AXManualAccessibility")]
    ManualAccessibility,
    #[serde(rename = "AXEnhancedUserInterface")]
    EnhancedUserInterface,
}

impl Attribute {
    pub fn name(self) -> &'static str {
        match self {
            Attribute::ManualAccessibility => "AXManualAccessibility",
            Attribute::EnhancedUserInterface => "AXEnhancedUserInterface",
        }
    }
}

/// How an app's mode is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Mode {
    pub attribute: Attribute,
    /// How long the tree is watched for after the write: it fills in about 2.1–2.5 s, later on a busy Mac.
    pub settle_ms: u64,
    /// The app animates accessibility moves while the mode is on (Chrome, about 300 ms): ottospace
    /// turns it off before it parks or moves one of its windows, and on again after.
    pub animates_moves: bool,
}

const ELECTRON: Mode = Mode { attribute: Attribute::ManualAccessibility, settle_ms: 6000, animates_moves: false };
const CHROMIUM: Mode = Mode { attribute: Attribute::EnhancedUserInterface, settle_ms: 6000, animates_moves: true };

/// Apps that get no write until measured, by bundle id: Zoom's and Teams' trees are their own.
const UNMEASURED: &[&str] = &["us.zoom.xos", "com.microsoft.teams2", "com.microsoft.teams"];

/// The mode of an app (`bundle`, of `family`): by app first, then by family. `None`: nothing to
/// write (an AppKit app's tree is whole already, or the app is not measured).
pub fn profile(bundle: Option<&str>, family: Family) -> Option<Mode> {
    if bundle.is_some_and(|bundle| UNMEASURED.contains(&bundle)) {
        return None;
    }
    match family {
        Family::Electron => Some(ELECTRON),
        Family::Chromium => Some(CHROMIUM),
        Family::AppKit => None,
    }
}

/// Whether a window's tree is the full one: its page is in it, as with the mode on (VoiceOver's,
/// another tool's). Off, Chrome and Slack show no web area at all; a count of nodes cannot tell
/// (Chrome's toolbar and tabs alone were 82, a page and its toolbar 96).
pub fn built(root: &crate::ax::Node) -> bool {
    (root.role == "AXWebArea" && !root.children.is_empty()) || root.children.iter().any(built)
}

/// Nodes a tree must gain after the write to count as filled: a redraw moves a few.
const GROWN: usize = 10;

/// Whether a tree of `before` nodes before the write, `now` after, filled (the spike: Chrome
/// 41 → 96, VS Code 13 → 260). It may keep growing: nothing depends on the last count.
pub fn filled(before: usize, now: usize) -> bool {
    now >= before + GROWN
}

/// Why the mode is on for an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The user's sneak mode on one of its panes.
    Sneak,
    /// The user's comment mode went over one of its windows, while the mode lasts.
    Comment,
}

/// Who has an app's mode on, as far as ottospace knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// A reason holds; the shell reads whether the mode is on already. Nothing written yet.
    Checking,
    /// It was on before ottospace asked (or that could not be told): ottospace never writes it.
    Already,
    /// ottospace wrote it on.
    Ottospace,
}

/// One app's mode, by its process.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct App {
    pub pid: i32,
    /// Its name, as its panes have it.
    pub app: String,
    pub by: By,
    /// ottospace's write filled the tree: it grew within the settle time.
    pub filled: bool,
    pub reasons: Vec<Reason>,
    #[serde(skip)]
    pub mode: Mode,
    /// The check its entry asked (`Effect::AxModeCheck`): only that one's answer counts.
    #[serde(skip)]
    pub check: u64,
    /// ottospace's write on is made and its tree watched: the app is building its tree (Slack:
    /// about 2.1 s).
    #[serde(skip)]
    pub settling: bool,
}

impl App {
    /// ottospace wrote this app's mode on, and has not written it off.
    pub fn ours(&self) -> bool {
        self.by == By::Ottospace
    }
}

/// What the shell said of an app pane's process: its pid and its family.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facts {
    pub pid: i32,
    pub family: Family,
}

/// The mode of every app ottospace has a reason for. In the state as `ax_mode`: apps, who has
/// the mode on, and why; no text of any app. An app comment mode alone went over is not listed:
/// which windows the user's pointer visited is not a client's to see.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct AxMode {
    #[serde(serialize_with = "listed")]
    pub apps: Vec<App>,
    /// Each app pane's process, as the shell said when it hosted the window.
    #[serde(skip)]
    pub facts: BTreeMap<PaneId, Facts>,
    /// The app pane the user's own sneak mode started on: its app's reason, while the mode lasts.
    #[serde(skip)]
    pub sneak: Option<PaneId>,
    /// The last check asked: each gets the next number.
    #[serde(skip)]
    pub checks: u64,
    /// Processes ottospace wrote off this run: a full tree after is no sign someone else has it on
    /// (Chrome may keep its tree).
    #[serde(skip)]
    pub wrote_off: std::collections::BTreeSet<i32>,
}

/// The apps the state lists: those with the user's sneak among their reasons.
fn listed<S: serde::Serializer>(apps: &[App], to: S) -> Result<S::Ok, S::Error> {
    to.collect_seq(apps.iter().filter(|app| app.reasons.contains(&Reason::Sneak)))
}

impl AxMode {
    pub fn app(&self, pid: i32) -> Option<&App> {
        self.apps.iter().find(|app| app.pid == pid)
    }

    /// The app of `pane`'s process, if a reason holds for it.
    pub fn of_pane(&self, pane: PaneId) -> Option<&App> {
        self.facts.get(&pane).and_then(|facts| self.app(facts.pid))
    }

    /// What ottospace wrote on and must write off: at a quit, every one.
    pub fn ours(&self) -> Vec<(i32, Attribute)> {
        self.apps.iter().filter(|app| app.ours()).map(|app| (app.pid, app.mode.attribute)).collect()
    }
}

/// The pane-header icon's tooltip for an app's mode.
pub fn tooltip(app: &App) -> String {
    match app.by {
        By::Already => format!("Accessibility already on for {}: not ottospace's", app.app),
        By::Checking | By::Ottospace => {
            let mode = if app.reasons.contains(&Reason::Sneak) { "sneak" } else { "comment" };
            format!("Accessibility on for {}: you are in {mode} mode, until it ends. Click to turn it off", app.app)
        }
    }
}

/// One mode ottospace wrote on, in `<home>/ax_mode.json`: if ottospace ends without a quit, the
/// guardian, or the next start, writes it off while that process still runs. Numbers and a
/// closed attribute only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The ottospace process that wrote it.
    pub owner: u32,
    pub pid: i32,
    /// When that process started (ms since 1970): a later process with its pid is another app's.
    pub started: u64,
    pub attribute: Attribute,
}

/// The record's entries; one that does not read, or names no process, is dropped.
pub fn parse(text: &str) -> Vec<Entry> {
    let entries: Vec<serde_json::Value> = serde_json::from_str(text).unwrap_or_default();
    let entries = entries.into_iter().filter_map(|entry| serde_json::from_value::<Entry>(entry).ok());
    entries.filter(|entry| entry.pid > 0 && entry.owner > 0 && entry.started > 0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_apps_profile_is_by_app_then_by_family() {
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        let slack = names(&["Electron Framework.framework", "Squirrel.framework"]);
        let chrome = names(&["Google Chrome Framework.framework"]);
        let edge = names(&["Microsoft Edge Framework.framework"]);
        let other = names(&["Sparkle.framework", "Some Framework.framework"]);
        assert_eq!(
            [family(&slack), family(&chrome), family(&edge)],
            [Family::Electron, Family::Chromium, Family::Chromium]
        );
        assert_eq!((family(&other), family(&[])), (Family::AppKit, Family::AppKit));
        let attribute = |bundle, family| profile(bundle, family).map(|mode| mode.attribute);
        assert_eq!(
            attribute(Some("com.tinyspeck.slackmacgap"), Family::Electron),
            Some(Attribute::ManualAccessibility)
        );
        assert_eq!(attribute(Some("com.google.Chrome"), Family::Chromium), Some(Attribute::EnhancedUserInterface));
        assert_eq!(profile(None, Family::Chromium).map(|mode| mode.animates_moves), Some(true));
        // Not measured: no write, whatever it is built with.
        assert_eq!(attribute(Some("com.microsoft.teams2"), Family::Electron), None);
        assert_eq!(attribute(Some("com.apple.TextEdit"), Family::AppKit), None);
    }

    #[test]
    fn a_browsers_many_tabs_are_no_page_and_only_a_page_is_the_full_tree() {
        let node = |role: &str, children: Vec<crate::ax::Node>| crate::ax::Node {
            role: role.into(),
            children,
            ..crate::ax::Node::default()
        };
        let tabs = || (0..100).map(|_| node("AXRadioButton", vec![])).collect::<Vec<_>>();
        assert!(!built(&node("AXWindow", vec![node("AXTabGroup", tabs())])));
        let page = |inside| node("AXWindow", vec![node("AXGroup", vec![node("AXWebArea", inside)])]);
        assert!(!built(&page(vec![])), "named, not built yet");
        assert!(built(&page(vec![node("AXHeading", vec![])])));
    }

    #[test]
    fn the_record_keeps_numbers_and_a_known_attribute_only() {
        let entry = Entry { owner: 9, pid: 42, started: 7, attribute: Attribute::ManualAccessibility };
        assert_eq!(parse(&crate::restore::to_text(&[entry])), [entry]);
        let text = r#"[{"owner":9,"pid":42,"started":7,"attribute":"AXManualAccessibility"},
            {"owner":9,"pid":43,"started":7,"attribute":"AXSomethingElse"},
            {"owner":9,"pid":0,"started":7,"attribute":"AXEnhancedUserInterface"},
            {"owner":9,"pid":45,"attribute":"AXEnhancedUserInterface"},
            {"owner":9,"pid":44,"started":7,"attribute":"AXEnhancedUserInterface"}]"#;
        let pids: Vec<i32> = parse(text).iter().map(|entry| entry.pid).collect();
        assert_eq!(pids, [42, 44]);
        assert_eq!(parse("{,"), []);
        assert!(filled(41, 96) && filled(13, 260) && !filled(41, 45));
    }
}
