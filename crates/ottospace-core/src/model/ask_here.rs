//! What Ask does to ottospace itself: a setting changed, windows arranged, a command run. What the
//! router is told of each, and the check of what it chose.

use std::collections::BTreeMap;

use super::ask_bar::Intent;
use super::desktop::Region;
use super::remote_say::Decision;
use super::{Effect, Model, Origin};
use crate::commands::Command;

/// The settings Ask may change besides those an agent may propose: the user asks for these, sees
/// the value and says yes. Never one that grants, or names a program, a folder or an address.
const MORE: [&str; 9] = [
    "hide_dock",
    "editor",
    "theme",
    "restore_layout",
    "restore_apps",
    "return_double_cmd",
    "return_caps_lock",
    "done_style",
    "paste_confirm",
];

/// The longest a setting's description is told, in characters.
const MAX_ABOUT: usize = 260;

/// Commands run at once: each shows or arranges something, and its key takes it back.
const QUICK: &[Command] = &[
    Command::SplitRight,
    Command::SplitDown,
    Command::NewWebPage,
    Command::Equalize,
    Command::SwapLeft,
    Command::SwapRight,
    Command::SwapUp,
    Command::SwapDown,
    Command::NewTab,
    Command::NextTab,
    Command::PrevTab,
    Command::FileExplorer,
    Command::CodeCity,
    Command::ReviewChanges,
    Command::ShowChanges,
    Command::ZoomOut,
    Command::NextNeedsYou,
    Command::GoHome,
    Command::GoBack,
    Command::GoForward,
    Command::DrawerToggle,
    Command::DrawerWide,
    Command::DialToggle,
    Command::SidebarToggle,
    Command::SidebarPin,
    Command::FillDisplay,
    Command::ShowKeys,
    Command::ShowNotices,
    Command::EditSettings,
    Command::Features,
    Command::ColorTheme,
];

/// Commands that wait for the user's yes: each closes, stops or covers something.
const ASKED: &[Command] = &[
    Command::ClosePane,
    Command::CloseTab,
    Command::HideSpace,
    Command::PauseRoutines,
    Command::DrawCurtain,
    Command::BringBack,
];

/// Whether `command` runs with no yes first.
pub(super) fn quick(command: Command) -> bool {
    QUICK.contains(&command)
}

/// `command`'s id, as the router names it: `split_right`.
fn id(command: Command) -> String {
    serde_json::to_value(command).ok().and_then(|id| id.as_str().map(str::to_string)).unwrap_or_default()
}

/// The command `name` names, if Ask runs it.
pub(super) fn command(name: &str) -> Option<Command> {
    QUICK.iter().chain(ASKED).copied().find(|command| id(*command) == name)
}

pub(super) fn settable() -> impl Iterator<Item = &'static str> {
    crate::setting_ask::PROPOSABLE.into_iter().chain(MORE)
}

/// The settings Ask may change as the file `text` sets them, as JSON text: never another key's value.
pub fn known(text: &str) -> BTreeMap<String, String> {
    settable().filter_map(|key| Some((key.to_string(), crate::settings::value_of(text, key)?))).collect()
}

/// What setting `key` does, its first lines.
fn about(key: &str) -> String {
    let whole = crate::settings::description(key).unwrap_or_default();
    let line = crate::spoken::one_line(whole);
    if line.chars().count() <= MAX_ABOUT { line } else { line.chars().take(MAX_ABOUT).collect::<String>() + "…" }
}

/// `about`'s first clause, for the card: `The Dock is hidden while ottospace runs.`
fn brief(key: &str) -> String {
    let whole = about(key);
    let end = [". ", ": ", " ("].iter().filter_map(|stop| whole.find(stop)).min().unwrap_or(whole.len());
    format!("{}.", whole[..end].trim_end_matches('.'))
}

/// A value as the card says it: `on` for `true`.
fn said_value(value: Option<&str>) -> &str {
    match value {
        None => "default",
        Some("true") => "on",
        Some("false") => "off",
        Some(value) => value.trim_matches('"'),
    }
}

/// `value` as the file is to hold it, as JSON text: an object's fields join those there.
/// E.g. `{"font_size":15}` over `{"font":"Menlo"}` keeps the font.
fn joined(value: serde_json::Value, now: Option<&String>) -> String {
    use serde_json::Value::Object;
    let now = now.and_then(|now| serde_json::from_str(now).ok());
    match (value, now) {
        (Object(new), Some(Object(mut all))) => {
            all.extend(new);
            Object(all).to_string()
        }
        (value, _) => value.to_string(),
    }
}

impl Model {
    /// The lines the router is told of ottospace itself.
    pub(super) fn ask_here_said(&self) -> String {
        let mut said = String::from("settings, each with its value now:\n");
        for key in settable() {
            let now = self.here_settings.get(key).map_or("not set", String::as_str);
            said.push_str(&format!("{key} = {now}: {}\n", about(key)));
        }
        said.push_str("commands:\n");
        for command in QUICK.iter().chain(ASKED) {
            // A toggle says how it stands, so "hide the sidebar" never opens it.
            let now = match command {
                Command::SidebarToggle if self.sidebar().is_some() => " Open now.",
                Command::SidebarToggle => " Hidden now.",
                _ => "",
            };
            said.push_str(&format!("{}: {}. {}.{now}\n", id(*command), command.name(), command.description()));
        }
        said
    }

    /// The names of the apps with a window on the desktop, each once: other people's words.
    pub(super) fn ask_windows_said(&self) -> String {
        let mut names: Vec<String> = Vec::new();
        for window in self.desktop().windows() {
            let name: String = crate::spoken::one_line(&window.name).chars().take(40).collect();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names.join(", ")
    }

    /// The router's change of ottospace itself, checked: a setting it may change to a value the file
    /// takes, windows that are there. Else what to say.
    pub(super) fn ask_here_check(&self, decision: Decision) -> Decision {
        let none = |why: String| Decision::Nothing { why };
        match decision {
            Decision::Setting { key, value } => {
                if !settable().any(|known| known == key) {
                    let key = crate::capture::plain(&key, 64);
                    return none(format!("{key} is not a setting to change from here: Open Settings has them all"));
                }
                let Ok(value) = serde_json::from_str(&value) else { return none("the value is not JSON".into()) };
                let now = self.here_settings.get(&key);
                let value = joined(value, now);
                if let Some(why) = crate::setting_ask::unfit(&key, &value) {
                    return none(why);
                }
                if now == Some(&value) {
                    return Decision::Reply {
                        task: None,
                        text: format!("{key} is {} already.", said_value(Some(&value))),
                    };
                }
                Decision::Setting { key, value }
            }
            Decision::Windows(intent) if self.ask_bar_action(intent.clone()).is_none() => {
                none("no such window or app here".into())
            }
            decision => decision,
        }
    }

    /// What to say of a toggle that stands as `whole` asks: "hide the sidebar" never opens it.
    pub(super) fn ask_here_stands(&self, command: Command, whole: &str) -> Option<&'static str> {
        let words = super::remote_say::lower_words(whole);
        let any = |of: &[&str]| words.iter().any(|word| of.contains(&word.as_ref()));
        match (command, self.sidebar().is_some()) {
            (Command::SidebarToggle, false) if any(&["hide", "close", "collapse"]) => {
                Some("The sidebar is hidden already.")
            }
            (Command::SidebarToggle, true) if any(&["show", "open"]) => Some("The sidebar is open already."),
            _ => None,
        }
    }

    /// Whether `decision`, one of ottospace itself, is done with no yes first: a move, which Undo takes
    /// back; an app the user named; a `quick` command. A setting never.
    pub(super) fn ask_here_applies(decision: &Decision, whole: &str) -> bool {
        match decision {
            Decision::Windows(Intent::Open { app, .. }) => super::remote_say::of_words(app, whole),
            Decision::Windows(_) => true,
            Decision::Command { command } => quick(*command),
            _ => false,
        }
    }

    /// Does it, as the user's: what the card says.
    pub(super) fn ask_here_carry(&mut self, decision: Decision, effects: &mut Vec<Effect>) -> String {
        match decision {
            Decision::Setting { key, value } => {
                let was = self.here_settings.get(&key).map(String::as_str);
                let when = if crate::settings::at_restart(&key, was, &value) { "from the next start" } else { "now" };
                let said = format!("{key} is {} {when}", said_value(Some(&value)));
                self.here_settings.insert(key.clone(), value.clone());
                effects.push(Effect::WriteSetting { key, value });
                said
            }
            Decision::Command { command } => {
                effects.push(Effect::RunCommand { command });
                command.name().trim_end_matches('…').to_string()
            }
            Decision::Windows(intent) => {
                let Some((action, said)) = self.ask_bar_action(intent) else { return "Nothing to move".into() };
                let before = effects.len();
                self.desktop_act(action, Origin::User, effects);
                if effects.len() > before { said } else { "Nothing to move".into() }
            }
            _ => String::new(),
        }
    }

    /// A change of ottospace itself in words: its title, and what the card holds for the user's yes.
    pub(super) fn ask_here_shown(&self, decision: &Decision) -> (String, String) {
        match decision {
            Decision::Setting { key, value } => {
                let was = self.here_settings.get(key).map(String::as_str);
                let start = crate::settings::at_restart(key, was, value);
                let start = if start { "\nIt takes effect the next time ottospace starts." } else { "" };
                let (now, then) = (said_value(was), said_value(Some(value)));
                (format!("{key}: {now} → {then}"), format!("{}{start}", brief(key)))
            }
            Decision::Command { command } => (command.name().into(), command.description().into()),
            Decision::Windows(intent) => {
                let what = match intent {
                    Intent::Open { app, .. } => format!("Open {app}"),
                    Intent::Place { app, .. } => format!("Move {app}"),
                    Intent::Tile { apps } => format!("Tile {}", apps.join(" and ")),
                    Intent::Undo => "Undo the last move".into(),
                };
                (what.clone(), what)
            }
            _ => Default::default(),
        }
    }
}

/// The router's `windows` decision: `act` with its apps, and a side.
pub(super) fn windows(act: &str, apps: Vec<String>, side: Option<&str>) -> Option<Intent> {
    let region = match side {
        None => None,
        Some("left") => Some(Region::Left),
        Some("right") => Some(Region::Right),
        Some("full") => Some(Region::Full),
        Some(_) => return None,
    };
    let one = || <[String; 1]>::try_from(apps.clone()).ok().map(|[app]| app);
    match (act, region) {
        ("open", region) => Some(Intent::Open { app: one()?, region }),
        ("place", Some(region)) => Some(Intent::Place { app: one()?, region }),
        ("tile", None) if (2..=6).contains(&apps.len()) => Some(Intent::Tile { apps }),
        ("undo", None) if apps.is_empty() => Some(Intent::Undo),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::remote_say::Context;
    use super::super::{Action, ask_bar::USER};
    use super::*;
    use crate::ax::Frame;

    fn asked(m: &Model, words: &str, answer: &str) -> (Decision, bool) {
        let context = Context { machines: true, ..Context::default() };
        m.remote_say_decide(answer, words, &context, USER)
    }

    fn with(settings: &str) -> Model {
        let mut m = Model::default();
        let here = Action::HereLoad { cpu: None, memory: None, settings: known(settings) };
        m.update(here.sent_by(Origin::System));
        m
    }

    #[test]
    fn a_setting_asked_for_is_shown_and_written_only_on_a_yes() {
        let m = with(r#"{"calendar_ics":"https://secret","terminal":{"font":"Menlo"}}"#);
        let input = m.remote_say_input("x", &Context { machines: true, ..Context::default() }, USER, &|s| s.into());
        assert!(input.contains("hide_dock = not set: ") && input.contains(r#"terminal = {"font":"Menlo"}"#), "{input}");
        assert!(!input.contains("secret") && !input.contains("agent_commands"), "a private key is never told");
        let (hide, at_once) = asked(&m, "hide the dock", r#"{"do":"setting","key":"hide_dock","value":true}"#);
        assert_eq!((&hide, at_once), (&Decision::Setting { key: "hide_dock".into(), value: "true".into() }, false));
        // One field of an object keeps the others.
        let (font, _) = asked(&m, "bigger text", r#"{"do":"setting","key":"terminal","value":{"font_size":15}}"#);
        let Decision::Setting { value, .. } = font else { panic!("{font:?}") };
        assert_eq!(value, r#"{"font":"Menlo","font_size":15}"#);
        // The user's yes writes it.
        let mut m = m;
        let mut effects = Vec::new();
        let shown = m.ask_here_shown(&hide);
        let start = "The Dock is hidden while ottospace runs.\nIt takes effect the next time ottospace starts.";
        assert_eq!(shown, ("hide_dock: default → on".into(), start.into()));
        let opacity = Decision::Setting { key: "opacity".into(), value: "0.8".into() };
        assert_eq!(m.ask_here_shown(&opacity).0, "opacity: default → 0.8");
        assert!(!m.ask_here_shown(&opacity).1.contains("starts"), "at once");
        assert_eq!(m.ask_here_carry(hide, &mut effects), "hide_dock is on from the next start");
        assert_eq!(effects, [Effect::WriteSetting { key: "hide_dock".into(), value: "true".into() }]);
        let (same, _) = asked(&m, "hide the dock", r#"{"do":"setting","key":"hide_dock","value":true}"#);
        assert!(matches!(&same, Decision::Reply { text, .. } if text.contains("already")), "{same:?}");
    }

    #[test]
    fn a_key_that_grants_or_a_value_the_file_refuses_is_nothing() {
        let m = with("{}");
        for key in ["agent_mode", "agent_commands", "features", "dispatcher", "desktop_grants", "remote", "nope"] {
            let answer = serde_json::json!({ "do": "setting", "key": key, "value": true }).to_string();
            assert!(matches!(asked(&m, "x", &answer).0, Decision::Nothing { .. }), "{key}");
        }
        let wrong = asked(&m, "x", r#"{"do":"setting","key":"hide_dock","value":"maybe"}"#).0;
        assert!(matches!(wrong, Decision::Nothing { .. }), "{wrong:?}");
        // A device's say changes nothing here.
        let device = Context::default();
        let hide = r#"{"do":"setting","key":"hide_dock","value":true}"#;
        assert!(matches!(m.remote_say_decide(hide, "hide the dock", &device, USER).0, Decision::Nothing { .. }));
    }

    #[test]
    fn a_command_that_closes_waits_for_a_yes_and_one_that_shows_does_not() {
        let mut m = with("{}");
        let run = |name: &str| format!(r#"{{"do":"command","id":"{name}"}}"#);
        // As asked already: said, never toggled the other way.
        assert!(asked(&m, "show the sidebar", &run("sidebar_toggle")).1);
        assert!(matches!(asked(&m, "hide the sidebar", &run("sidebar_toggle")).0, Decision::Reply { .. }));
        m.update(Action::ToggleSection { section: m.sidebar_toggled() }.sent_by(Origin::User));
        assert!(asked(&m, "hide the sidebar", &run("sidebar_toggle")).1);
        assert!(matches!(asked(&m, "show the sidebar", &run("sidebar_toggle")).0, Decision::Reply { .. }));
        assert_eq!(asked(&m, "close this pane", &run("close_pane")).1, false);
        for never in ["quit", "stop_agent", "agent_act", "start_fresh"] {
            assert!(matches!(asked(&m, "x", &run(never)).0, Decision::Nothing { .. }), "{never}");
        }
        let mut effects = Vec::new();
        m.ask_here_carry(Decision::Command { command: Command::SidebarToggle }, &mut effects);
        assert_eq!(effects, [Effect::RunCommand { command: Command::SidebarToggle }]);
    }

    #[test]
    fn windows_there_are_arranged_at_once_and_others_are_nothing() {
        let mut m = with("{}");
        let window = |id: u32, name: &str| crate::model::desktop::Window {
            id,
            pid: 1,
            app: format!("com.{name}"),
            name: name.into(),
            frame: Frame::new(0., 0., 400., 300.),
            title: "made up".into(),
            front: false,
        };
        let windows = vec![window(1, "Slack"), window(2, "Notes")];
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        let tile = r#"{"do":"windows","act":"tile","apps":["Slack","Notes"]}"#;
        let (decision, at_once) = asked(&m, "slack and my notes side by side", tile);
        assert!(matches!(decision, Decision::Windows(Intent::Tile { .. })) && at_once, "{decision:?}");
        let gone = r#"{"do":"windows","act":"place","apps":["Zoom"],"side":"left"}"#;
        assert!(matches!(asked(&m, "zoom left", gone).0, Decision::Nothing { .. }));
        // An app the user did not name opens only on a yes.
        let open = r#"{"do":"windows","act":"open","apps":["Slack"]}"#;
        assert_eq!((asked(&m, "open slack please", open).1, asked(&m, "open my chat", open).1), (true, false));
    }
}
