//! Feature flags: parts that are not ready to be on for everyone. One registry: the settings'
//! `features`, the table in `docs/reference.md` and the palette's Features… read it. A flag is
//! temporary and about readiness; a preference is a normal setting.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// How ready a feature is. A stable one has no flag: its name goes to `RETIRED`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Off unless the settings turn it on.
    Experimental,
    /// On unless the settings turn it off.
    Preview,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Stage::Experimental => "Experimental",
            Stage::Preview => "Preview",
        }
    }
}

/// A part of ottospace behind a flag. Off, it is absent: no rail cell, section, key, command,
/// menu item or socket request of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    Marks,
    AppsSection,
    Transcripts,
    Slots,
    AgentMode,
    Decisions,
    CodeCity,
    SessionWaits,
    Projects,
    TerminalTasks,
    ZoomOut,
    DecisionSources,
    CityLiveLayer,
    Review,
    CityBehind,
    CityWallNames,
    CityKinds,
    WebPanes,
    CityGoto,
    Dictation,
    SystemUsage,
    Routines,
    PlaceBox,
    AxMode,
    CommentAnywhere,
    TaskNames,
    PaneTabs,
    TaskSummaries,
    Skills,
}

/// Every flag, in the order the docs and the palette list them.
pub const ALL: [Feature; 29] = [
    Feature::Marks,
    Feature::AppsSection,
    Feature::Transcripts,
    Feature::Slots,
    Feature::AgentMode,
    Feature::Decisions,
    Feature::CodeCity,
    Feature::SessionWaits,
    Feature::Projects,
    Feature::TerminalTasks,
    Feature::ZoomOut,
    Feature::DecisionSources,
    Feature::CityLiveLayer,
    Feature::Review,
    Feature::CityBehind,
    Feature::CityWallNames,
    Feature::CityKinds,
    Feature::WebPanes,
    Feature::CityGoto,
    Feature::Dictation,
    Feature::SystemUsage,
    Feature::Routines,
    Feature::PlaceBox,
    Feature::AxMode,
    Feature::CommentAnywhere,
    Feature::TaskNames,
    Feature::PaneTabs,
    Feature::TaskSummaries,
    Feature::Skills,
];

/// Flags whose feature is stable now or removed (`REMOVED`): a setting of one is ignored, with a warning.
pub const RETIRED: &[&str] = &["overlay_panels", "multi_monitor"];

/// Of `RETIRED`, the flags whose feature was removed.
const REMOVED: &[&str] = &["multi_monitor"];

impl Feature {
    /// Its key under `features` in `settings.json`.
    pub fn name(self) -> &'static str {
        match self {
            Feature::Marks => "marks",
            Feature::AppsSection => "apps_section",
            Feature::Transcripts => "transcripts",
            Feature::Slots => "slots",
            Feature::AgentMode => "agent_mode",
            Feature::Decisions => "decisions",
            Feature::CodeCity => "code_city",
            Feature::SessionWaits => "session_waits",
            Feature::Projects => "projects",
            Feature::TerminalTasks => "terminal_tasks",
            Feature::ZoomOut => "zoom_out",
            Feature::DecisionSources => "decision_sources",
            Feature::CityLiveLayer => "city_live_layer",
            Feature::Review => "review",
            Feature::CityBehind => "city_behind",
            Feature::CityWallNames => "city_wall_names",
            Feature::CityKinds => "city_kinds",
            Feature::WebPanes => "web_panes",
            Feature::CityGoto => "city_goto",
            Feature::Dictation => "dictation",
            Feature::SystemUsage => "system_usage",
            Feature::Routines => "routines",
            Feature::PlaceBox => "place_box",
            Feature::AxMode => "ax_mode",
            Feature::CommentAnywhere => "comment_anywhere",
            Feature::TaskNames => "task_names",
            Feature::PaneTabs => "pane_tabs",
            Feature::TaskSummaries => "task_summaries",
            Feature::Skills => "skills",
        }
    }

    pub fn stage(self) -> Stage {
        match self {
            Feature::Marks
            | Feature::AppsSection
            | Feature::Transcripts
            | Feature::Slots
            | Feature::AgentMode
            | Feature::Decisions
            | Feature::CodeCity
            | Feature::SessionWaits
            | Feature::Projects
            | Feature::TerminalTasks
            | Feature::ZoomOut
            | Feature::DecisionSources
            | Feature::CityLiveLayer
            | Feature::Review
            | Feature::CityBehind
            | Feature::CityWallNames
            | Feature::CityKinds
            | Feature::WebPanes
            | Feature::CityGoto
            | Feature::Dictation
            | Feature::SystemUsage
            | Feature::Routines
            | Feature::AxMode
            | Feature::TaskNames
            | Feature::PaneTabs
            | Feature::TaskSummaries
            | Feature::CommentAnywhere
            | Feature::Skills => Stage::Experimental,
            Feature::PlaceBox => Stage::Preview,
        }
    }

    /// On when the settings say nothing of it.
    pub fn default_on(self) -> bool {
        self.stage() == Stage::Preview
    }

    /// Its name as the palette shows it, e.g. "Code city" for `code_city`.
    pub fn title(self) -> &'static str {
        match self {
            Feature::Marks => "Marks",
            Feature::AppsSection => "Apps section",
            Feature::Transcripts => "Transcripts",
            Feature::Slots => "Slots",
            Feature::AgentMode => "Agent mode",
            Feature::Decisions => "Decisions",
            Feature::CodeCity => "Code city",
            Feature::SessionWaits => "Waiting sessions",
            Feature::Projects => "Projects",
            Feature::TerminalTasks => "Terminal sessions as tasks",
            Feature::ZoomOut => "Zoom out",
            Feature::DecisionSources => "Decisions from any source",
            Feature::CityLiveLayer => "Code city on a live layer",
            Feature::Review => "Review a change",
            Feature::CityBehind => "Code city behind panes",
            Feature::CityWallNames => "Names drawn in the city",
            Feature::CityKinds => "Roofs by kind of file",
            Feature::WebPanes => "Web pages in a pane",
            Feature::CityGoto => "Go-to lights the city",
            Feature::Dictation => "Dictation",
            Feature::SystemUsage => "System usage",
            Feature::Routines => "Routines",
            Feature::PlaceBox => "New task in an empty place",
            Feature::AxMode => "Fuller accessibility trees",
            Feature::CommentAnywhere => "Comment anywhere",
            Feature::TaskNames => "Short task names",
            Feature::PaneTabs => "Tabs in panes",
            Feature::TaskSummaries => "Task summaries",
            Feature::Skills => "Skills",
        }
    }

    /// Its own key, if it has one.
    pub fn key(self) -> Option<&'static str> {
        match self {
            Feature::Transcripts => Some("⌘⌃T"),
            Feature::AgentMode => Some("⌘⌃V"),
            Feature::Decisions => Some("⌘J"),
            Feature::ZoomOut => Some("⌘⇧\\"),
            Feature::Dictation => Some("Right ⌥"),
            _ => None,
        }
    }

    /// What it does, after its title: no name, no key.
    pub fn description(self) -> &'static str {
        match self {
            Feature::Marks => "Name a pane or a tab, and go back to it with a letter",
            Feature::AppsSection => "The Dock's apps, pins, Not running and All apps",
            Feature::Transcripts => {
                "An app pane's audio, transcribed on this Mac (macOS 26), as lines in the drawer and a Markdown file"
            }
            Feature::Slots => "A pane that keeps its place and waits for a window you name (⋯ on an app pane's header)",
            Feature::AgentMode => "Let every task see the app panes, each one's level set by the robot in its header",
            Feature::Decisions => "A workspace that shows what waits on you, one question at a time",
            Feature::CodeCity => {
                "An empty tab or pane draws its folder (a task's checkout, a workspace's default, a repository's tab) as a 3D city, its files where they were last time"
            }
            Feature::SessionWaits => {
                "An agent CLI you started in a terminal pane needs you when its turn ends, at once when it asks"
            }
            Feature::Projects => "The projects in your projects_dir, on the left rail: read, never written",
            Feature::TerminalTasks => {
                "A live Claude Code or Codex you started in a terminal is listed with the tasks, read-only, until it ends"
            }
            Feature::ZoomOut => "Every tab of the workspace on show at once, as tiles on a grid",
            Feature::DecisionSources => {
                "Agents and routines file decisions over the socket (Slack, Jira, a session): they wait to be sorted"
            }
            Feature::CityLiveLayer => {
                "The code city drawn straight to a layer of its own under the window's content, a new picture each display refresh (with code_city)"
            }
            Feature::Review => {
                "A changed file's diff in the viewer (D in the explorer, ]c and [c between hunks); Review on a Repos row: a checkout's change from its base, in reading order (]f and [f between files); with code_city, a checkout's city lights its change by kind"
            }
            Feature::CityBehind => {
                "A tab's city drawn behind its panes, seen through terminals, explorers and file viewers at opacity (with code_city)"
            }
            Feature::CityWallNames => {
                "The code city's top folders named on the wall of their plinth that faces the camera, deeper folders and files on labels over them, drawn with the city (with code_city)"
            }
            Feature::CityKinds => {
                "A code city building's roof in its file's kind: code, test, docs, config or data; its walls keep its folder's colour (with code_city)"
            }
            Feature::WebPanes => {
                "A link you click in a chat, or Shift-Command-click in a terminal, opens beside it, drawn by Chromium, read-only (a build with the web feature); Command-click opens the browser"
            }
            Feature::CityGoto => {
                "While Go to lists a checkout's files, its city on show lights the best matches, the highlighted one brighter, and is not dimmed (with code_city)"
            }
            Feature::Dictation => {
                "Hold Right Option and talk: your words go into the new-task box, a reply or a terminal, heard on this Mac"
            }
            Feature::SystemUsage => {
                "The Mac's CPU, GPU, memory and free disk in the status bar, amber when one runs high"
            }
            Feature::Routines => {
                "Routine files (ottobot's format) in ~/.ottospace/routines, on the left rail with their next fire; ▶ runs one now as a task, ○ arms one to fire by itself"
            }
            Feature::PlaceBox => {
                "An empty tab keeps the new-task box at its foot, open and typing when you arrive; Esc puts it aside"
            }
            Feature::AxMode => {
                "While you are in sneak mode on an Electron or Chromium app's pane, ottospace asks the app for its full accessibility tree, and turns it off after"
            }
            Feature::CommentAnywhere => {
                "Pick a block of any window on screen by its accessibility tree (💬), and file it as a task"
            }
            Feature::TaskNames => {
                "A task whose title is too long for its row is named in a few words by your claude (summarize.model, haiku by default), its card keeps the title; a task that needs you says what under its row, from its agent's last reply"
            }
            Feature::PaneTabs => {
                "Each pane holds tabs of its own, one shown at a time: the new-tab key opens one in the focused pane, the tab keys step through its tabs"
            }
            Feature::TaskSummaries => {
                "When a task's agent ends its turn and waits for you, your claude (summarize.model) reads its title, its last exchanges and its pull request into a brief: where it is and what is next, in a row under its chat; what it needs from you, its row's line; and its links. A click on the row opens it: its links (on GitHub or summarize.hosts) open in the browser, Copy puts it as Markdown, ↻ asks again. Sends the task's text to that model"
            }
            Feature::Skills => {
                "The skills your agents can load, global and the workspace's, by runner, on the left rail; a row opens its SKILL.md"
            }
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        ALL.into_iter().find(|feature| feature.name() == name)
    }

    /// What a socket request of a feature that is off answers.
    pub fn off(self) -> &'static str {
        match self {
            Feature::Marks => "feature off: marks",
            Feature::AppsSection => "feature off: apps_section",
            Feature::Transcripts => "feature off: transcripts",
            Feature::Slots => "feature off: slots",
            Feature::AgentMode => "feature off: agent_mode",
            Feature::Decisions => "feature off: decisions",
            Feature::CodeCity => "feature off: code_city",
            Feature::SessionWaits => "feature off: session_waits",
            Feature::Projects => "feature off: projects",
            Feature::TerminalTasks => "feature off: terminal_tasks",
            Feature::ZoomOut => "feature off: zoom_out",
            Feature::DecisionSources => "feature off: decision_sources",
            Feature::CityLiveLayer => "feature off: city_live_layer",
            Feature::Review => "feature off: review",
            Feature::CityBehind => "feature off: city_behind",
            Feature::CityWallNames => "feature off: city_wall_names",
            Feature::CityKinds => "feature off: city_kinds",
            Feature::WebPanes => "feature off: web_panes",
            Feature::CityGoto => "feature off: city_goto",
            Feature::Dictation => "feature off: dictation",
            Feature::SystemUsage => "feature off: system_usage",
            Feature::Routines => "feature off: routines",
            Feature::PlaceBox => "feature off: place_box",
            Feature::AxMode => "feature off: ax_mode",
            Feature::CommentAnywhere => "feature off: comment_anywhere",
            Feature::TaskNames => "feature off: task_names",
            Feature::PaneTabs => "feature off: pane_tabs",
            Feature::TaskSummaries => "feature off: task_summaries",
            Feature::Skills => "feature off: skills",
        }
    }
}

/// The features that are on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Features(Vec<Feature>);

impl Default for Features {
    /// Each feature as its stage says.
    fn default() -> Self {
        Self::from_settings(&BTreeMap::new())
    }
}

impl Features {
    pub fn all() -> Self {
        Self(ALL.to_vec())
    }

    /// As the settings' `features` say, the defaults for what they do not name.
    pub fn from_settings(set: &BTreeMap<String, bool>) -> Self {
        Self(ALL.into_iter().filter(|f| set.get(f.name()).copied().unwrap_or(f.default_on())).collect())
    }

    /// e.g. `OTTOSPACE_FEATURES=marks,apps_section`: these on, the others off. `Err`: a name no flag has.
    pub fn parse_list(list: &str) -> Result<Self, String> {
        let mut on = Vec::new();
        for name in list.split(',').map(str::trim).filter(|name| !name.is_empty()) {
            on.push(Feature::named(name).ok_or_else(|| unknown(name))?);
        }
        Ok(Self(ALL.into_iter().filter(|f| on.contains(f)).collect()))
    }

    /// These, but those `keep` refuses.
    pub fn only(&self, keep: impl Fn(Feature) -> bool) -> Self {
        Self(self.0.iter().copied().filter(|f| keep(*f)).collect())
    }

    pub fn on(&self, feature: Feature) -> bool {
        self.0.contains(&feature)
    }

    pub fn with(&self, feature: Feature, on: bool) -> Self {
        Self(ALL.into_iter().filter(|f| if *f == feature { on } else { self.on(*f) }).collect())
    }
}

/// The warning for a flag in `retired` (`RETIRED`, given so a test can name one): no error.
pub fn retired(name: &str, retired: &[&str]) -> Option<String> {
    retired.contains(&name).then(|| match REMOVED.contains(&name) {
        true => format!("{name:?}'s feature was removed: the setting does nothing"),
        false => format!("{name:?} is stable now and has no flag: the setting does nothing"),
    })
}

/// What is wrong with `"name": value` under `features`: `None` if it is a flag and a bool.
pub fn wrong(name: &str, value: &serde_json::Value) -> Option<String> {
    if Feature::named(name).is_none() {
        return Some(unknown(name));
    }
    (!value.is_boolean()).then(|| format!("{name:?} must be true or false"))
}

fn unknown(name: &str) -> String {
    let names: Vec<&str> = ALL.into_iter().map(Feature::name).collect();
    format!("{name:?} is not a feature: the features are {}", names.join(", "))
}

/// The table of flags in `docs/reference.md`, written from the registry.
pub fn table() -> String {
    let mut table = String::from("| Feature | Stage | Default | What it is |\n| --- | --- | --- | --- |\n");
    for feature in ALL {
        let default = if feature.default_on() { "on" } else { "off" };
        let (name, stage, title) = (feature.name(), feature.stage().label(), feature.title());
        // Markdown: ⌘⇧\ is written `⌘⇧\\`.
        let key = feature.key().map(|key| format!(" ({})", key.replace('\\', "\\\\"))).unwrap_or_default();
        table += &format!("| `{name}` | {stage} | {default} | {title}{key}: {} |\n", feature.description());
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_docs_table_is_the_registry() {
        let reference = include_str!("../../../docs/reference.md");
        let table = table();
        assert!(reference.contains(&table), "docs/reference.md must hold:\n{table}");
    }

    #[test]
    fn a_description_does_not_repeat_its_title_or_key() {
        for feature in ALL {
            let (title, about) = (feature.title().to_lowercase(), feature.description().to_lowercase());
            assert!(!about.starts_with(&title) && !about.contains(&format!("{title}:")), "{about}");
            assert!(!about.contains(feature.key().unwrap_or("⌘")), "{about}");
            assert!(feature.description().starts_with(char::is_uppercase), "{about}");
        }
    }

    #[test]
    fn each_flag_has_one_name_and_its_stage_says_its_default() {
        for (at, feature) in ALL.iter().enumerate() {
            assert_eq!(Feature::named(feature.name()), Some(*feature));
            assert!(!ALL[..at].iter().any(|f| f.name() == feature.name()));
            assert_eq!(feature.default_on(), feature.stage() == Stage::Preview);
            assert_eq!(serde_json::to_value(feature).unwrap(), feature.name());
            assert!(feature.off().ends_with(feature.name()) && !RETIRED.contains(&feature.name()));
        }
        assert_eq!(Features::default(), Features(vec![Feature::PlaceBox]), "the one preview today");
    }

    #[test]
    fn the_settings_turn_flags_on_and_off_and_the_rest_keep_their_default() {
        let set = |pairs: &[(&str, bool)]| pairs.iter().map(|(name, on)| (name.to_string(), *on)).collect();
        assert_eq!(
            Features::from_settings(&set(&[("marks", true)])),
            Features(vec![Feature::Marks, Feature::PlaceBox])
        );
        assert_eq!(
            Features::from_settings(&set(&[("marks", false), ("apps_section", true), ("place_box", false)])).0,
            [Feature::AppsSection]
        );
        assert_eq!(
            Features::all().with(Feature::Marks, false),
            Features(vec![
                Feature::AppsSection,
                Feature::Transcripts,
                Feature::Slots,
                Feature::AgentMode,
                Feature::Decisions,
                Feature::CodeCity,
                Feature::SessionWaits,
                Feature::Projects,
                Feature::TerminalTasks,
                Feature::ZoomOut,
                Feature::DecisionSources,
                Feature::CityLiveLayer,
                Feature::Review,
                Feature::CityBehind,
                Feature::CityWallNames,
                Feature::CityKinds,
                Feature::WebPanes,
                Feature::CityGoto,
                Feature::Dictation,
                Feature::SystemUsage,
                Feature::Routines,
                Feature::PlaceBox,
                Feature::AxMode,
                Feature::CommentAnywhere,
                Feature::TaskNames,
                Feature::PaneTabs,
                Feature::TaskSummaries,
                Feature::Skills
            ])
        );
        let three = Features::default().with(Feature::Marks, true).with(Feature::AppsSection, true);
        assert_eq!(
            three
                .with(Feature::Transcripts, true)
                .with(Feature::Slots, true)
                .with(Feature::AgentMode, true)
                .with(Feature::Decisions, true)
                .with(Feature::CodeCity, true)
                .with(Feature::SessionWaits, true)
                .with(Feature::Projects, true)
                .with(Feature::TerminalTasks, true)
                .with(Feature::ZoomOut, true)
                .with(Feature::DecisionSources, true)
                .with(Feature::CityLiveLayer, true)
                .with(Feature::Review, true)
                .with(Feature::CityBehind, true)
                .with(Feature::CityWallNames, true)
                .with(Feature::CityKinds, true)
                .with(Feature::WebPanes, true)
                .with(Feature::CityGoto, true)
                .with(Feature::Dictation, true)
                .with(Feature::SystemUsage, true)
                .with(Feature::Routines, true)
                .with(Feature::PlaceBox, true)
                .with(Feature::AxMode, true)
                .with(Feature::TaskNames, true)
                .with(Feature::PaneTabs, true)
                .with(Feature::TaskSummaries, true)
                .with(Feature::CommentAnywhere, true)
                .with(Feature::Skills, true),
            Features::all()
        );
        let list = " skills,comment_anywhere,task_summaries,pane_tabs,task_names,ax_mode,place_box,routines,system_usage,dictation,city_goto,web_panes,city_kinds,city_wall_names,city_behind,review,city_live_layer,decision_sources,zoom_out,terminal_tasks,projects,session_waits,code_city,decisions,agent_mode,slots,transcripts,apps_section,marks ";
        assert_eq!(Features::parse_list(list).unwrap(), Features::all());
        assert_eq!(Features::parse_list("").unwrap(), Features(Vec::new()));
        assert!(Features::parse_list("marks,tabs").unwrap_err().contains("marks, apps_section, transcripts, slots"));
    }

    /// What the model does with a feature off, and on again.
    mod model {
        use super::*;
        use crate::commands::Command;
        use crate::marks::{MarkOf, MarkRef};
        use crate::model::{Action, Effect, Kind, Mode, Model, Origin, Section};
        use crate::{Axis, list::ListRow};

        fn set(features: Features) -> crate::model::Envelope {
            Action::SetFeatures { features }.sent_by(Origin::System)
        }

        fn mark(key: char, uid: &str) -> Action {
            Action::MarkAdd { of: MarkOf::Pane(None), name: None, key: Some(key), uid: uid.into(), cwds: Vec::new() }
        }

        fn terminal() -> Model {
            let mut m = Model::default();
            m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
            m
        }

        #[test]
        fn off_a_feature_has_no_rail_cell_section_key_or_command() {
            let mut m = terminal();
            m.update(set(Features::default()));
            // Repos, Tasks, Workbook: no Apps, no Marks.
            assert_eq!(m.sections(), [Section::Repos, Section::Tasks, Section::Workbook]);
            for section in [Section::Marks, Section::Apps] {
                assert!(m.update(Action::ToggleSection { section }).is_empty());
                assert_eq!(m.sidebar, None);
            }
            // A mark's key or request does nothing, whoever sends it.
            for origin in [Origin::User, Origin::Socket, Origin::System] {
                assert!(m.update(mark('a', "u1").sent_by(origin)).is_empty());
                assert!(m.update(Action::MarkPrefix.sent_by(origin)).is_empty());
            }
            assert_eq!((m.marks.list.len(), m.mode()), (0, Mode::Normal));
            assert_eq!(m.disabled(&Action::MarkPrefix), Some(Feature::Marks));
            // ⌘⌃E drives the rail's first section, not the Apps section; a pin there does nothing.
            m.update(Action::FocusList);
            assert_eq!((m.mode(), m.sidebar), (Mode::List, Some(Section::Repos)));
            assert!(m.update(Action::ListPin).is_empty());
            // The palette lists no mark command, and lists Features….
            m.update(Action::LeaveList);
            m.update(Action::PaletteOpen);
            let listed = m.palette.as_ref().map(|p| p.matches()).unwrap_or_default();
            assert!(!listed.contains(&Command::MarkPane) && listed.contains(&Command::Features), "{listed:?}");
        }

        #[test]
        fn marks_kept_while_off_come_back_when_turned_on() {
            let mut m = terminal();
            m.update(mark('a', "u1"));
            let stored = serde_json::to_string(&m.marks.list).unwrap();
            m.update(set(Features::default()));
            // Neither gone to, renamed nor removed; what is on disk stays as it was.
            m.update(Action::MarkRemove { mark: MarkRef::Key('a') });
            m.update(Action::MarkRename { mark: MarkRef::Key('a'), name: "x".into() });
            assert!(m.update(Action::MarkGo { mark: MarkRef::Key('a'), axis: Axis::Right }).is_empty());
            assert_eq!(serde_json::to_string(&m.marks.list).unwrap(), stored);
            // On again, live: the section lists the mark.
            m.update(set(Features::default().with(Feature::Marks, true)));
            m.update(Action::ToggleSection { section: Section::Marks });
            assert_eq!(m.list_rows(), [ListRow::Mark(m.marks.list[0].id)]);
        }

        #[test]
        fn a_feature_turned_off_takes_its_section_wait_and_filter_with_it() {
            let mut m = terminal();
            m.update(Action::ToggleSection { section: Section::Marks });
            m.update(Action::MarkPrefix);
            m.update(set(Features::default().with(Feature::AppsSection, true)));
            assert_eq!((m.sidebar, m.mark_input.clone(), m.mode()), (None, None, Mode::Normal));
            m.update(Action::ToggleSection { section: Section::Apps });
            m.update(Action::AppsFilter { on: true });
            assert!(m.app_lists.filtering);
            m.update(set(Features::default()));
            assert_eq!((m.sidebar, m.app_lists.filtering), (None, false));
        }

        #[test]
        fn features_lists_the_flags_and_the_users_choice_writes_one() {
            let mut m = terminal();
            m.update(set(Features::default()));
            // Its name finds it first in the palette. No client opens it.
            assert_eq!(crate::commands::rank("features")[0], Command::Features);
            assert!(m.update(Action::PaletteFeatures.sent_by(Origin::Socket)).is_empty());
            assert!(m.palette.is_none());
            m.update(Action::PaletteFeatures);
            let flags = m.palette.as_ref().map(|p| p.feature_matches().into_iter().cloned().collect::<Vec<_>>());
            let names: Vec<(&str, bool)> = flags.iter().flatten().map(|c| (c.feature.name(), c.on)).collect();
            assert_eq!(
                names,
                [
                    ("marks", false),
                    ("apps_section", false),
                    ("transcripts", false),
                    ("slots", false),
                    ("agent_mode", false),
                    ("decisions", false),
                    ("code_city", false),
                    ("session_waits", false),
                    ("projects", false),
                    ("terminal_tasks", false),
                    ("zoom_out", false),
                    ("decision_sources", false),
                    ("city_live_layer", false),
                    ("review", false),
                    ("city_behind", false),
                    ("city_wall_names", false),
                    ("city_kinds", false),
                    ("web_panes", false),
                    ("city_goto", false),
                    ("dictation", false),
                    ("system_usage", false),
                    ("routines", false),
                    ("place_box", true),
                    ("ax_mode", false),
                    ("comment_anywhere", false),
                    ("task_names", false),
                    ("pane_tabs", false),
                    ("task_summaries", false),
                    ("skills", false)
                ]
            );
            assert_eq!(m.palette.as_ref().map(|p| p.matches()), Some(Vec::new()), "flags, not commands");
            // Its id or its title finds it, first.
            for query in ["code_city", "city", "Code city"] {
                m.update(Action::FieldEdit { edit: crate::edit::Edit::SelectAll });
                m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert(query.into()) });
                let first = m.palette.as_ref().and_then(|p| p.feature_matches().first().map(|c| c.feature));
                assert_eq!(first, Some(Feature::CodeCity), "{query}");
            }
            m.update(Action::FieldEdit { edit: crate::edit::Edit::SelectAll });
            m.update(crate::model::Action::FieldEdit { edit: crate::edit::Edit::Insert("apps".into()) });
            let effects = m.update(Action::PaletteChoose { index: None });
            assert_eq!(effects, [Effect::SaveFeature { feature: Feature::AppsSection, on: true }]);
            assert!(m.palette.is_none());
        }
    }

    #[test]
    fn an_unknown_name_lists_the_flags_and_a_retired_one_only_warns() {
        let yes = serde_json::json!(true);
        assert_eq!(wrong("marks", &yes), None);
        assert_eq!(
            wrong("bookmarks", &yes).unwrap(),
            "\"bookmarks\" is not a feature: the features are marks, apps_section, transcripts, slots, agent_mode, decisions, code_city, session_waits, projects, terminal_tasks, zoom_out, decision_sources, city_live_layer, review, city_behind, city_wall_names, city_kinds, web_panes, city_goto, dictation, system_usage, routines, place_box, ax_mode, comment_anywhere, task_names, pane_tabs, task_summaries, skills"
        );
        assert_eq!(wrong("marks", &serde_json::json!("on")).unwrap(), "\"marks\" must be true or false");
        assert!(retired("tabs", &["tabs"]).unwrap().contains("stable now") && retired("marks", RETIRED).is_none());
        assert!(retired("multi_monitor", RETIRED).unwrap().contains("was removed"));
    }
}
