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
    Routines,
    PlaceBox,
    AxMode,
    CommentAnywhere,
    TaskNames,
    PaneTabs,
    TaskSummaries,
    Skills,
    SuggestedReply,
    Changes,
    DiffComments,
    SideQuestions,
    Whisper,
    Parakeet,
    Remote,
    Agents,
    Later,
    SayWarm,
    DesktopTools,
    Awake,
    CookieImport,
    Ask,
    History,
    Curtain,
    NativeEditing,
    ChangeDots,
}

/// Every flag, in the order the docs and the palette list them.
pub const ALL: [Feature; 26] = [
    Feature::Routines,
    Feature::PlaceBox,
    Feature::AxMode,
    Feature::CommentAnywhere,
    Feature::TaskNames,
    Feature::PaneTabs,
    Feature::TaskSummaries,
    Feature::Skills,
    Feature::SuggestedReply,
    Feature::Changes,
    Feature::DiffComments,
    Feature::SideQuestions,
    Feature::Whisper,
    Feature::Parakeet,
    Feature::Remote,
    Feature::Agents,
    Feature::Later,
    Feature::SayWarm,
    Feature::DesktopTools,
    Feature::Awake,
    Feature::CookieImport,
    Feature::Ask,
    Feature::History,
    Feature::Curtain,
    Feature::NativeEditing,
    Feature::ChangeDots,
];

/// Flags whose feature is stable now or removed (`REMOVED`): a setting of one is ignored, with a warning.
pub const RETIRED: &[&str] = &[
    "overlay_panels",
    "multi_monitor",
    "marks",
    "transcripts",
    "dictation",
    "system_usage",
    "slots",
    "agent_mode",
    "zoom_out",
    "web_panes",
    "decisions",
    "session_waits",
    "projects",
    "terminal_tasks",
    "decision_sources",
    "code_city",
    "city_live_layer",
    "review",
    "city_behind",
    "city_wall_names",
    "city_kinds",
    "city_goto",
    "web_conversation",
];

/// Flags of removed features: a setting of one is ignored, never said. e.g. `apps_section`.
pub const ORPHANED: &[&str] = &["apps_section"];

/// Of `RETIRED`, the flags whose feature was removed.
const REMOVED: &[&str] = &["multi_monitor"];

impl Feature {
    /// Its key under `features` in `settings.json`.
    pub fn name(self) -> &'static str {
        match self {
            Feature::Routines => "routines",
            Feature::PlaceBox => "place_box",
            Feature::AxMode => "ax_mode",
            Feature::CommentAnywhere => "comment_anywhere",
            Feature::TaskNames => "task_names",
            Feature::PaneTabs => "pane_tabs",
            Feature::TaskSummaries => "task_summaries",
            Feature::Skills => "skills",
            Feature::Agents => "agents",
            Feature::SuggestedReply => "suggested_reply",
            Feature::Changes => "changes",
            Feature::DiffComments => "diff_comments",
            Feature::SideQuestions => "side_questions",
            Feature::Whisper => "whisper",
            Feature::Parakeet => "parakeet",
            Feature::Remote => "remote",
            Feature::Later => "later",
            Feature::SayWarm => "say_warm",
            Feature::DesktopTools => "desktop_tools",
            Feature::Awake => "awake",
            Feature::CookieImport => "cookie_import",
            Feature::Ask => "ask",
            Feature::History => "history",
            Feature::NativeEditing => "native_editing",
            Feature::Curtain => "curtain",
            Feature::ChangeDots => "change_dots",
        }
    }

    pub fn stage(self) -> Stage {
        match self {
            Feature::SideQuestions
            | Feature::Whisper
            | Feature::Parakeet
            | Feature::Remote
            | Feature::Agents
            | Feature::Later
            | Feature::SayWarm
            | Feature::DesktopTools
            | Feature::Awake
            | Feature::CookieImport
            | Feature::Ask
            | Feature::History
            | Feature::Curtain
            | Feature::NativeEditing
            | Feature::ChangeDots => Stage::Experimental,
            Feature::Routines
            | Feature::PlaceBox
            | Feature::AxMode
            | Feature::CommentAnywhere
            | Feature::TaskNames
            | Feature::PaneTabs
            | Feature::TaskSummaries
            | Feature::Skills
            | Feature::SuggestedReply
            | Feature::Changes
            | Feature::DiffComments => Stage::Preview,
        }
    }

    /// On when the settings say nothing of it.
    pub fn default_on(self) -> bool {
        self.stage() == Stage::Preview
    }

    /// Its name as the palette shows it, e.g. "Fuller accessibility trees" for `ax_mode`.
    pub fn title(self) -> &'static str {
        match self {
            Feature::Routines => "Routines",
            Feature::PlaceBox => "New task in an empty place",
            Feature::AxMode => "Fuller accessibility trees",
            Feature::CommentAnywhere => "Comment anywhere",
            Feature::TaskNames => "Short task names",
            Feature::PaneTabs => "Tabs in panes",
            Feature::TaskSummaries => "Task summaries",
            Feature::Skills => "Skills",
            Feature::Agents => "Agents",
            Feature::SuggestedReply => "Suggested reply",
            Feature::Changes => "Changes",
            Feature::DiffComments => "Diff comments",
            Feature::SideQuestions => "Side questions (btw)",
            Feature::Whisper => "Whisper speech to text",
            Feature::Parakeet => "Parakeet speech to text",
            Feature::Remote => "Remote devices (dev transport)",
            Feature::Later => "Later, with a When",
            Feature::SayWarm => "Say's router kept running",
            Feature::DesktopTools => "Desktop tools: agents arrange the desktop's windows",
            Feature::Awake => "Stay awake",
            Feature::CookieImport => "Import sign-ins from Chrome",
            Feature::Ask => "Ask: quick asks from any app",
            Feature::History => "History",
            Feature::NativeEditing => "Native editing",
            Feature::Curtain => "The Curtain",
            Feature::ChangeDots => "Change dots in the city",
        }
    }

    /// Its own key, if it has one: ⌘⇧K for `side_questions`.
    pub fn key(self) -> Option<&'static str> {
        (self == Feature::SideQuestions).then_some("⌘⇧K")
    }

    /// What it does, after its title: no name, no key.
    pub fn description(self) -> &'static str {
        match self {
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
                "Pick a block of any window on screen by its accessibility tree (the top bar's comment button), and file it as a task, or add it to a conversation's message (its composer's comment button)"
            }
            Feature::TaskNames => {
                "A task whose title is too long for its row is named in a few words by your claude (the briefer: agents/briefer.md, else summarize.model, haiku by default), its card keeps the title; a task that needs you says what under its row, from its agent's last reply"
            }
            Feature::PaneTabs => {
                "Each pane holds tabs of its own, one shown at a time: the new-tab key opens one in the focused pane, the tab keys step through its tabs"
            }
            Feature::TaskSummaries => {
                "When a task's agent ends its turn and waits for you, your claude (the briefer, as for names) reads its title, its last exchanges and its pull request into a brief: where it is and what is next, in a row under its chat; what it needs from you, its row's line; and its links. A new brief comes open, a click on its row folds it: its links (on GitHub or summarize.hosts) open in a web pane, in the browser with Command held, Copy puts it as Markdown, ↻ asks again. Sends the task's text to that model"
            }
            Feature::Agents => {
                "Your agents on the left rail: the worker (the default agent), the dispatcher (who routes what you say to ottospace and turns dictation into commands), the briefer (who names and briefs tasks) and each saved agent, with what each runs and the tasks each works; a task opens its conversation"
            }
            Feature::Skills => {
                "The skills your agents can load, global and the workspace's, by runner, on the left rail; a row opens its SKILL.md"
            }
            Feature::SuggestedReply => {
                "With task_summaries on, its brief also drafts your likely answer: ghost text in the empty composer that ⇥ takes, or up to three choices over it that ⌥1–3 or a click takes. Only fills the composer, never sends; typing hides it"
            }
            Feature::Changes => {
                "The workspace's staged, unstaged and untracked files on the left rail, then what its branch adds to its base; a row opens its diff"
            }
            Feature::DiffComments => {
                "Comments on a diff's lines: V selects them in a diff or file viewer and moves extend it, c writes a comment, ]n and [n go between them, dc deletes one; the tray sends the workspace's to its agent as one message"
            }
            Feature::SideQuestions => {
                "In a Claude Code conversation, \"btw\" at the composer's foot opens a column beside it: a side question to the running agent, answered from its context without entering the conversation; \"Use as my answer\" fills the card's Other… or the composer, unsent"
            }
            Feature::Whisper => {
                "Transcripts and dictation heard by Whisper on this Mac when settings say speech.engine \"whisper\"; its model downloaded once, on your first start"
            }
            Feature::Parakeet => {
                "Transcripts and dictation heard by NVIDIA's Parakeet TDT v3 (25 languages) on this Mac's Neural Engine when settings say speech.engine \"parakeet\"; its model downloaded once, on your first start"
            }
            Feature::Remote => {
                "A device on your network (a headset's app, or a phone's browser at the URL `ottospace remote` prints) reads your tasks, their workspaces, cards and conversations, answers cards, messages a task's agent and starts tasks, by text or by a spoken clip the Mac turns into words, over plain HTTP and WebSocket with a token (`ottospace remote` prints it). On loopback and the interfaces remote.interfaces names; remote.control lets it type into terminals. No encryption: for your own network or a tailnet"
            }
            Feature::Later => {
                "One Later heading in Tasks for what waits: snoozed tasks (back at their time, or when they need you), captured ones and those on hold (someday), soonest back first, each row saying when"
            }
            Feature::Awake => {
                "Keeps the Mac from sleeping, and its screen from locking, while an agent works on the adapter (Auto), for a time you pick (On), or never (Off)"
            }
            Feature::SayWarm => {
                "With remote on, the router of a say with no tools (a device without control, or a preview) is one Claude Code process kept between says, the dispatcher's model with no tools, not one started for each: about half a second a say in place of four. It remembers the says before it (their words, titles and conversation rows), until it is started again: after 20 says, 10 idle minutes, or a change of the device's grants or token"
            }
            Feature::DesktopTools => {
                "Agents open apps and place or tile windows on the desktop, not in panes; each app's windows are read only once you grant it See (design: docs/ai/desktop-tools.md)"
            }
            Feature::CookieImport => {
                "In the web build, a web pane's ⋯ imports the sites you tick from a Chrome profile into the pane's profile (a filter and Tick N tick many at once); with it on, every profile keeps session cookies over a quit. Unfinished: no Refresh yet, and the profile keeps them under Chromium's fixed key, not your Keychain (docs/ai/web-sign-in-via-chrome.md)"
            }
            Feature::NativeEditing => {
                "Draw the New Task text field in the app while Chromium draws the surrounding controls"
            }
            Feature::Curtain => {
                "Dims every display, blurred, and keeps the Mac awake and unlocked while you are away; Touch ID or your password lifts it. Not a lock: Force Quit still gets past it (design: docs/ai/curtain/proposals.md)"
            }
            Feature::Ask => {
                "A pop-up for quick asks: \"open Slack\", \"tile Slack and Zoom\" and \"undo\" are done at once (with desktop_tools on), anything else goes to the dispatcher (design: docs/ai/desktop-tools.md)"
            }
            Feature::ChangeDots => {
                "In a review's code city, a changed file too small to see, or in a closed folder, is a dot at its own footprint, the same at every zoom; large enough, its building shows it at its base, its footprint glowing. Off: a closed folder glows whole for the change under it"
            }
            Feature::History => {
                "The past Claude Code and Codex sessions of your listed repositories on the left rail, newest first; a row shows its transcript, read-only (design: docs/ai/history.md)"
            }
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        ALL.into_iter().find(|feature| feature.name() == name)
    }

    /// What a socket request of a feature that is off answers.
    pub fn off(self) -> &'static str {
        match self {
            Feature::Routines => "feature off: routines",
            Feature::PlaceBox => "feature off: place_box",
            Feature::AxMode => "feature off: ax_mode",
            Feature::CommentAnywhere => "feature off: comment_anywhere",
            Feature::TaskNames => "feature off: task_names",
            Feature::PaneTabs => "feature off: pane_tabs",
            Feature::TaskSummaries => "feature off: task_summaries",
            Feature::Skills => "feature off: skills",
            Feature::Agents => "feature off: agents",
            Feature::SuggestedReply => "feature off: suggested_reply",
            Feature::Changes => "feature off: changes",
            Feature::DiffComments => "feature off: diff_comments",
            Feature::SideQuestions => "feature off: side_questions",
            Feature::Whisper => "feature off: whisper",
            Feature::Parakeet => "feature off: parakeet",
            Feature::Remote => "feature off: remote",
            Feature::Later => "feature off: later",
            Feature::SayWarm => "feature off: say_warm",
            Feature::DesktopTools => "feature off: desktop_tools",
            Feature::Awake => "feature off: awake",
            Feature::CookieImport => "feature off: cookie_import",
            Feature::Ask => "feature off: ask",
            Feature::History => "feature off: history",
            Feature::NativeEditing => "feature off: native_editing",
            Feature::Curtain => "feature off: curtain",
            Feature::ChangeDots => "feature off: change_dots",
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

    /// e.g. `OTTOSPACE_FEATURES=routines,ax_mode`: these on, the others off. A retired name is
    /// skipped (a bench names one for an older build). `Err`: a name no flag has.
    pub fn parse_list(list: &str) -> Result<Self, String> {
        let mut on = Vec::new();
        for name in list.split(',').map(str::trim).filter(|name| !name.is_empty() && !RETIRED.contains(name)) {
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
        let experimental = [
            Feature::SideQuestions,
            Feature::Whisper,
            Feature::Parakeet,
            Feature::Remote,
            Feature::Agents,
            Feature::Later,
            Feature::SayWarm,
            Feature::DesktopTools,
            Feature::Awake,
            Feature::CookieImport,
            Feature::Ask,
            Feature::History,
            Feature::Curtain,
            Feature::NativeEditing,
            Feature::ChangeDots,
        ];
        assert_eq!(Features::default(), Features::all().only(|f| !experimental.contains(&f)), "the previews today");
    }

    #[test]
    fn the_settings_turn_flags_on_and_off_and_the_rest_keep_their_default() {
        let set = |pairs: &[(&str, bool)]| pairs.iter().map(|(name, on)| (name.to_string(), *on)).collect();
        assert_eq!(
            Features::from_settings(&set(&[("whisper", true)])),
            Features::default().with(Feature::Whisper, true)
        );
        assert_eq!(
            Features::from_settings(&set(&[
                ("routines", false),
                ("ax_mode", true),
                ("place_box", false),
                ("pane_tabs", false)
            ]))
            .0,
            [
                Feature::AxMode,
                Feature::CommentAnywhere,
                Feature::TaskNames,
                Feature::TaskSummaries,
                Feature::Skills,
                Feature::SuggestedReply,
                Feature::Changes,
                Feature::DiffComments
            ]
        );
        assert_eq!(
            Features::all().with(Feature::Routines, false),
            Features(vec![
                Feature::PlaceBox,
                Feature::AxMode,
                Feature::CommentAnywhere,
                Feature::TaskNames,
                Feature::PaneTabs,
                Feature::TaskSummaries,
                Feature::Skills,
                Feature::SuggestedReply,
                Feature::Changes,
                Feature::DiffComments,
                Feature::SideQuestions,
                Feature::Whisper,
                Feature::Parakeet,
                Feature::Remote,
                Feature::Agents,
                Feature::Later,
                Feature::SayWarm,
                Feature::DesktopTools,
                Feature::Awake,
                Feature::CookieImport,
                Feature::Ask,
                Feature::History,
                Feature::Curtain,
                Feature::NativeEditing,
                Feature::ChangeDots
            ])
        );
        let three = Features::default().with(Feature::Routines, true);
        assert_eq!(
            three
                .with(Feature::PlaceBox, true)
                .with(Feature::AxMode, true)
                .with(Feature::TaskNames, true)
                .with(Feature::PaneTabs, true)
                .with(Feature::TaskSummaries, true)
                .with(Feature::CommentAnywhere, true)
                .with(Feature::Skills, true)
                .with(Feature::SuggestedReply, true)
                .with(Feature::Changes, true)
                .with(Feature::DiffComments, true)
                .with(Feature::SideQuestions, true)
                .with(Feature::Whisper, true)
                .with(Feature::Parakeet, true)
                .with(Feature::Remote, true)
                .with(Feature::Agents, true)
                .with(Feature::Later, true)
                .with(Feature::SayWarm, true)
                .with(Feature::DesktopTools, true)
                .with(Feature::Awake, true)
                .with(Feature::CookieImport, true)
                .with(Feature::Ask, true)
                .with(Feature::History, true)
                .with(Feature::Curtain, true)
                .with(Feature::NativeEditing, true)
                .with(Feature::ChangeDots, true),
            Features::all()
        );
        let list = " change_dots,native_editing,curtain,history,ask,cookie_import,awake,desktop_tools,say_warm,later,agents,remote,parakeet,whisper,side_questions,diff_comments,changes,suggested_reply,skills,comment_anywhere,task_summaries,pane_tabs,task_names,ax_mode,place_box,routines ";
        assert_eq!(Features::parse_list(list).unwrap(), Features::all());
        assert_eq!(Features::parse_list("").unwrap(), Features(Vec::new()));
        assert_eq!(Features::parse_list("code_city,routines").unwrap(), Features(vec![Feature::Routines]));
        assert!(Features::parse_list("routines,tabs").unwrap_err().contains("routines, place_box, ax_mode"));
    }

    /// What the model does with a feature off, and on again.
    mod model {
        use super::*;
        use crate::Axis;
        use crate::commands::Command;
        use crate::model::{Action, Effect, Kind, Model, Origin};

        fn set(features: Features) -> crate::model::Envelope {
            Action::SetFeatures { features }.sent_by(Origin::System)
        }

        fn terminal() -> Model {
            let mut m = Model::default();
            m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
            m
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
                    ("routines", true),
                    ("place_box", true),
                    ("ax_mode", true),
                    ("comment_anywhere", true),
                    ("task_names", true),
                    ("pane_tabs", true),
                    ("task_summaries", true),
                    ("skills", true),
                    ("suggested_reply", true),
                    ("changes", true),
                    ("diff_comments", true),
                    ("side_questions", false),
                    ("whisper", false),
                    ("parakeet", false),
                    ("remote", false),
                    ("agents", false),
                    ("later", false),
                    ("say_warm", false),
                    ("desktop_tools", false),
                    ("awake", false),
                    ("cookie_import", false),
                    ("ask", false),
                    ("history", false),
                    ("curtain", false),
                    ("native_editing", false),
                    ("change_dots", false)
                ]
            );
            assert_eq!(m.palette.as_ref().map(|p| p.matches()), Some(Vec::new()), "flags, not commands");
            // Its id or its title finds it, first.
            for query in ["routines", "rout", "Routines"] {
                m.update(Action::FieldEdit { edit: crate::edit::Edit::SelectAll });
                m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert(query.into()) });
                let first = m.palette.as_ref().and_then(|p| p.feature_matches().first().map(|c| c.feature));
                assert_eq!(first, Some(Feature::Routines), "{query}");
            }
            m.update(Action::FieldEdit { edit: crate::edit::Edit::SelectAll });
            m.update(crate::model::Action::FieldEdit { edit: crate::edit::Edit::Insert("ax_mode".into()) });
            let effects = m.update(Action::PaletteChoose { index: None });
            assert_eq!(effects, [Effect::SaveFeature { feature: Feature::AxMode, on: false }]);
            assert!(m.palette.is_none());
        }
    }

    #[test]
    fn an_unknown_name_lists_the_flags_and_a_retired_one_only_warns() {
        let yes = serde_json::json!(true);
        assert_eq!(wrong("routines", &yes), None);
        assert_eq!(
            wrong("bookmarks", &yes).unwrap(),
            "\"bookmarks\" is not a feature: the features are routines, place_box, ax_mode, comment_anywhere, task_names, pane_tabs, task_summaries, skills, suggested_reply, changes, diff_comments, side_questions, whisper, parakeet, remote, agents, later, say_warm, desktop_tools, awake, cookie_import, ask, history, curtain, native_editing, change_dots"
        );
        assert_eq!(wrong("routines", &serde_json::json!("on")).unwrap(), "\"routines\" must be true or false");
        assert!(retired("tabs", &["tabs"]).unwrap().contains("stable now") && retired("marks", RETIRED).is_some());
        assert!(retired("multi_monitor", RETIRED).unwrap().contains("was removed"));
    }
}
