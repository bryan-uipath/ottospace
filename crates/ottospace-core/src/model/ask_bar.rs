//! Ask (`ask` flag): the pop-up ⌥Space opens over any app, for quick asks. Words a local match
//! knows ("open Slack", "tile Slack and Zoom", "Zoom left", "undo") are done at once as the user's
//! own desktop actions; the rest go to the dispatcher (`Effect::AskDispatch`).
//! Design: `docs/ai/desktop-tools.md`, "The front door: Ask".

use super::desktop::{self, Region, Window};
use super::{Action, Effect, Model, Origin};
use crate::features::Feature;

/// Why only the user opens, sends or closes Ask: its words are the user's.
pub const USERS_ALONE: &str = "only the user asks";

/// The open panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AskBar {
    /// What the last ask did, for the panel's line: `Opened Slack`. Never the words asked.
    pub said: Option<String>,
    /// The last ask went to the dispatcher and waits for it.
    pub dispatched: bool,
}

/// What a local match makes of the words.
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    Open { app: String, region: Option<Region> },
    Place { app: String, region: Region },
    Tile { apps: Vec<String> },
    Undo,
}

/// `left`, `right`, `full` and their ways of saying it, at the end of `words`: the rest, and it.
fn region_at_end(words: &str) -> (&str, Option<Region>) {
    const SAID: &[(&str, Region)] = &[
        ("on the left", Region::Left),
        ("on the right", Region::Right),
        ("to the left", Region::Left),
        ("to the right", Region::Right),
        ("full screen", Region::Full),
        ("fullscreen", Region::Full),
        ("left", Region::Left),
        ("right", Region::Right),
        ("full", Region::Full),
    ];
    for (said, region) in SAID {
        if let Some(rest) = words.strip_suffix(said).filter(|rest| rest.is_empty() || rest.ends_with(' ')) {
            return (rest.trim_end(), Some(*region));
        }
    }
    (words, None)
}

/// The words as an intent, if a local match knows them: `open slack on the left`,
/// `tile slack and zoom`, `put zoom right`, `zoom full`, `undo`. Case and a trailing `.` ignored.
/// Apps are names as typed; `Model::ask_bar_submit` finds their windows.
pub(crate) fn intent(words: &str) -> Option<Intent> {
    let words = words.trim().trim_end_matches(['.', '!']).to_lowercase();
    let words = words.as_str();
    if words == "undo" || words == "undo that" {
        return Some(Intent::Undo);
    }
    if let Some(rest) = words.strip_prefix("open ") {
        let (app, region) = region_at_end(rest.trim());
        return (!app.is_empty()).then(|| Intent::Open { app: app.into(), region });
    }
    let rest = words.strip_prefix("put ").or_else(|| words.strip_prefix("move ")).unwrap_or(words);
    if let Some(list) = rest.strip_prefix("tile ") {
        let (list, region) = region_at_end(list.trim());
        let apps: Vec<String> =
            list.split([',', ' ']).filter(|w| !w.is_empty() && *w != "and").map(String::from).collect();
        return match (apps.len(), region) {
            (0, _) => None,
            (1, Some(region)) => Some(Intent::Place { app: apps[0].clone(), region }),
            (1, None) => None,
            (_, None) => Some(Intent::Tile { apps }),
            (_, Some(_)) => None,
        };
    }
    match region_at_end(rest) {
        (app, Some(region)) if !app.is_empty() && !app.contains(' ') => Some(Intent::Place { app: app.into(), region }),
        _ => None,
    }
}

/// The window an app's name stands for: its front window, else its first.
fn window_of<'a>(windows: &'a [Window], app: &str) -> Option<&'a Window> {
    let of = |w: &&Window| desktop::names(w, app);
    windows.iter().filter(of).find(|w| w.front).or_else(|| windows.iter().find(of))
}

impl Model {
    /// Why `origin` may not send `action`, an Ask one: only the user may.
    pub(super) fn ask_bar_refusal(&self, action: &Action, origin: Origin) -> Option<&'static str> {
        let ask = matches!(action, Action::AskBarOpen | Action::AskBarClose | Action::AskBarSubmit { .. });
        (ask && origin != Origin::User).then_some(USERS_ALONE)
    }

    pub(super) fn ask_bar_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            Action::AskBarOpen => self.ask_bar = Some(AskBar::default()),
            Action::AskBarClose => self.ask_bar = None,
            Action::AskBarSubmit { text } => self.ask_bar_submit(text, effects),
            _ => {}
        }
    }

    /// The user's words: done here if the local match knows them and their windows are there,
    /// else the dispatcher's.
    fn ask_bar_submit(&mut self, text: String, effects: &mut Vec<Effect>) {
        if text.trim().is_empty() {
            return;
        }
        let local = self.features.on(Feature::DesktopTools).then(|| intent(&text)).flatten();
        let done = local.and_then(|intent| self.ask_bar_action(intent));
        let bar = match done {
            Some((action, said)) => {
                let before = effects.len();
                self.desktop_act(action, Origin::User, effects);
                // Nothing moved (no undo left, already there): it says so, never that it did.
                let said = if effects.len() > before { said } else { "Nothing to move".into() };
                AskBar { said: Some(said), dispatched: false }
            }
            None => {
                effects.push(Effect::AskDispatch { text });
                AskBar { said: None, dispatched: true }
            }
        };
        self.ask_bar = Some(bar);
    }

    /// The desktop action an intent is, and what the panel says of it; none when a window it
    /// names is not there.
    fn ask_bar_action(&self, intent: Intent) -> Option<(Action, String)> {
        let windows = &self.desktop.windows;
        let named = |app: &str| window_of(windows, app).map(|w| w.name.clone()).unwrap_or_else(|| app.to_string());
        match intent {
            Intent::Undo => Some((Action::LayoutUndo, "Undid the last move".into())),
            // Only an app ottospace knows: installed, running or with a window. Else the words are
            // the dispatcher's ("open the PR Sam sent").
            Intent::Open { app, region } => {
                let (installed, running) = &self.installed;
                let known = installed.iter().any(|i| i.name.eq_ignore_ascii_case(&app))
                    || running.iter().any(|name| name.eq_ignore_ascii_case(&app))
                    || window_of(windows, &app).is_some();
                let said = format!("Opened {}", named(&app));
                known.then_some((Action::AppOpen { app, region }, said))
            }
            Intent::Place { app, region } => {
                let window = window_of(windows, &app)?;
                let said = format!("Moved {}", window.name);
                Some((Action::WindowPlace { window: window.id, display: None, region }, said))
            }
            Intent::Tile { apps } => {
                let found: Vec<&Window> = apps.iter().map(|app| window_of(windows, app)).collect::<Option<_>>()?;
                // One window named twice ("slack and slack") is no tile.
                if found.iter().enumerate().any(|(i, w)| found[..i].iter().any(|v| v.id == w.id)) {
                    return None;
                }
                let names: Vec<&str> = found.iter().map(|w| w.name.as_str()).collect();
                let said = format!("Tiled {}", names.join(" and "));
                Some((Action::WindowTile { windows: found.iter().map(|w| w.id).collect(), display: None }, said))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ax::Frame;
    use crate::features::Features;
    use crate::model::displays::Display;

    #[test]
    fn the_local_match_knows_open_tile_place_and_undo() {
        let open = |app: &str, region| Some(Intent::Open { app: app.into(), region });
        assert_eq!(intent("Open Slack"), open("slack", None));
        assert_eq!(intent("open slack on the left."), open("slack", Some(Region::Left)));
        assert_eq!(intent("open visual studio code"), open("visual studio code", None));
        let apps = |a: &[&str]| Some(Intent::Tile { apps: a.iter().map(|s| s.to_string()).collect() });
        assert_eq!(intent("tile Slack and Zoom"), apps(&["slack", "zoom"]));
        assert_eq!(intent("tile slack, zoom, notes"), apps(&["slack", "zoom", "notes"]));
        let place = |app: &str, region| Some(Intent::Place { app: app.into(), region });
        assert_eq!(intent("tile Zoom left"), place("zoom", Region::Left));
        assert_eq!(intent("put zoom to the right"), place("zoom", Region::Right));
        assert_eq!(intent("Zoom full screen"), place("zoom", Region::Full));
        assert_eq!(intent("undo"), Some(Intent::Undo));
        // Anything else is the dispatcher's.
        for words in ["what did Sam ask me in Slack?", "open", "tile", "tile zoom and slack left", "bright"] {
            assert_eq!(intent(words), None, "{words}");
        }
    }

    fn model() -> Model {
        let mut m = Model::default();
        let displays = vec![Display { uid: "a".into(), frame: Frame::new(0., 0., 1600., 1000.), scale: 2. }];
        m.update(Action::SetDisplays { displays, main: Some("a".into()) }.sent_by(Origin::System));
        let window = |id: u32, name: &str, front| Window {
            id,
            pid: id as i32,
            app: format!("com.example.{}", name.to_lowercase()),
            name: name.into(),
            frame: Frame::new(100., 100., 500., 400.),
            title: String::new(),
            front,
        };
        let windows = vec![window(1, "Slack", false), window(2, "Zoom", true)];
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        m.update(Action::AskBarOpen.sent_by(Origin::User));
        m
    }

    fn submit(m: &mut Model, text: &str) -> Vec<Effect> {
        m.update(Action::AskBarSubmit { text: text.into() }.sent_by(Origin::User))
    }

    #[test]
    fn known_words_move_windows_at_once_even_the_one_the_user_is_in() {
        let mut m = model();
        let effects = submit(&mut m, "tile slack and zoom");
        assert!(matches!(&effects[..], [Effect::MoveWindows { moves }] if moves.len() == 2), "{effects:?}");
        assert_eq!(m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref()), Some("Tiled Slack and Zoom"));
        assert!(matches!(&submit(&mut m, "undo")[..], [Effect::MoveWindows { .. }]));
        assert_eq!(submit(&mut m, "open slack"), [Effect::OpenApp { app: "slack".into() }]);
        assert_eq!(m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref()), Some("Opened Slack"));
        // Nothing left to undo: it says so.
        assert_eq!(submit(&mut m, "undo"), []);
        assert_eq!(m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref()), Some("Nothing to move"));
    }

    #[test]
    fn an_app_it_does_not_know_and_one_window_named_twice_are_the_dispatchers() {
        let mut m = model();
        let asked = "open the PR Sam sent";
        assert_eq!(submit(&mut m, asked), [Effect::AskDispatch { text: asked.into() }]);
        assert_eq!(
            submit(&mut m, "tile slack and slack"),
            [Effect::AskDispatch { text: "tile slack and slack".into() }]
        );
        // Installed and not running: known.
        m.installed.0.push(crate::settings::Installed { name: "Notes".into(), path: "/Applications/Notes.app".into() });
        assert_eq!(submit(&mut m, "open notes"), [Effect::OpenApp { app: "notes".into() }]);
    }

    #[test]
    fn turning_ask_off_closes_its_panel() {
        let mut m = model();
        let features = Features::all().with(Feature::Ask, false);
        m.update(Action::SetFeatures { features }.sent_by(Origin::System));
        assert_eq!(m.ask_bar, None);
    }

    #[test]
    fn the_rest_goes_to_the_dispatcher() {
        let mut m = model();
        let asked = "what did Sam ask me in Slack?";
        assert_eq!(submit(&mut m, asked), [Effect::AskDispatch { text: asked.into() }]);
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.dispatched && bar.said.is_none()));
        // A window it names that is not there: the dispatcher's too.
        assert_eq!(submit(&mut m, "notes left"), [Effect::AskDispatch { text: "notes left".into() }]);
        assert_eq!(submit(&mut m, "  "), []);
    }

    #[test]
    fn without_desktop_tools_every_ask_is_dispatched() {
        let mut m = model();
        let features = Features::all().with(Feature::DesktopTools, false);
        m.update(Action::SetFeatures { features }.sent_by(Origin::System));
        assert_eq!(submit(&mut m, "open slack"), [Effect::AskDispatch { text: "open slack".into() }]);
    }

    #[test]
    fn only_the_user_asks() {
        let mut m = model();
        for action in [Action::AskBarOpen, Action::AskBarClose, Action::AskBarSubmit { text: "open slack".into() }] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(USERS_ALONE));
            assert_eq!(m.update(action.sent_by(Origin::Socket)), []);
        }
        m.update(Action::AskBarClose.sent_by(Origin::User));
        assert_eq!(m.ask_bar, None);
    }
}
