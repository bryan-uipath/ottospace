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
    SideQuestions,
    Whisper,
    Remote,
    NativeEditing,
    WebDevtools,
    Workers,
    ChangeDots,
    PrThreads,
    PrPost,
    SideRail,
    Calls,
    Apps,
    TerminalEditor,
    NetworkUsage,
    /// Only the most urgent tasks' commands at full speed while the Mac is busy (`full_speed`).
    FullSpeed,
    Language,
    Factories,
    /// Agents reach the windows of the apps the user granted, outside panes (`window_read`, `window_look`).
    DesktopApps,
    /// They act on them too, at See and act (`window_press`, `window_set`).
    DesktopAct,
    ConfigTs,
}

/// Every flag, in the order the docs and the palette list them.
pub const ALL: [Feature; 20] = [
    Feature::SideQuestions,
    Feature::Whisper,
    Feature::Remote,
    Feature::NativeEditing,
    Feature::WebDevtools,
    Feature::Workers,
    Feature::ChangeDots,
    Feature::PrThreads,
    Feature::PrPost,
    Feature::SideRail,
    Feature::Calls,
    Feature::Apps,
    Feature::TerminalEditor,
    Feature::NetworkUsage,
    Feature::FullSpeed,
    Feature::Language,
    Feature::Factories,
    Feature::DesktopApps,
    Feature::DesktopAct,
    Feature::ConfigTs,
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
    "comment_anywhere",
    "routines",
    "skills",
    "ax_mode",
    "diff_comments",
    "changes",
    "say_warm",
    "parakeet",
    "agents",
    "later",
    "history",
    "curtain",
    "place_box",
    "task_names",
    "task_summaries",
    "suggested_reply",
    "pane_tabs",
    "desktop_tools",
    "awake",
    "ask",
    "cookie_import",
    "editor",
    "ghost_cursor",
    "warm_target",
    "usage_limits",
    "themes",
    "session_send",
];

/// Flags of removed features: a setting of one is ignored, never said. e.g. `apps_section`.
pub const ORPHANED: &[&str] = &["apps_section"];

/// Of `RETIRED`, the flags whose feature was removed.
const REMOVED: &[&str] = &["multi_monitor", "decisions", "decision_sources", "marks"];

/// Of `RETIRED`, the flags that are settings now, and each one's key; until the file has it, an opt-out by
/// the flag holds (`settings::Briefing::of`, `Settings::read`).
const SETTINGS: &[(&str, &str)] = &[
    ("task_names", "summarize.task_names"),
    ("task_summaries", "summarize.task_summaries"),
    ("suggested_reply", "summarize.suggested_reply"),
    ("warm_target", "warm_target"),
];

impl Feature {
    /// Its key under `features` in `settings.json`.
    pub fn name(self) -> &'static str {
        match self {
            Feature::SideQuestions => "side_questions",
            Feature::Whisper => "whisper",
            Feature::Remote => "remote",
            Feature::NativeEditing => "native_editing",
            Feature::WebDevtools => "web_devtools",
            Feature::Workers => "workers",
            Feature::ChangeDots => "change_dots",
            Feature::PrThreads => "pr_threads",
            Feature::PrPost => "pr_post",
            Feature::SideRail => "side_rail",
            Feature::Calls => "calls",
            Feature::Apps => "apps",
            Feature::TerminalEditor => "terminal_editor",
            Feature::NetworkUsage => "network_usage",
            Feature::FullSpeed => "full_speed",
            Feature::Language => "language",
            Feature::Factories => "factories",
            Feature::DesktopApps => "desktop_apps",
            Feature::DesktopAct => "desktop_act",
            Feature::ConfigTs => "config_ts",
        }
    }

    pub fn stage(self) -> Stage {
        match self {
            Feature::SideQuestions
            | Feature::Whisper
            | Feature::Remote
            | Feature::NativeEditing
            | Feature::WebDevtools
            | Feature::SideRail
            | Feature::TerminalEditor
            | Feature::NetworkUsage
            | Feature::FullSpeed
            | Feature::Language
            | Feature::Factories
            | Feature::DesktopApps
            | Feature::DesktopAct
            | Feature::ConfigTs => Stage::Experimental,
            Feature::Workers
            | Feature::ChangeDots
            | Feature::PrThreads
            | Feature::PrPost
            | Feature::Calls
            | Feature::Apps => Stage::Preview,
        }
    }

    /// On when the settings say nothing of it.
    pub fn default_on(self) -> bool {
        self.stage() == Stage::Preview
    }

    /// Its name as the palette shows it, e.g. "Whisper speech to text" for `whisper`.
    pub fn title(self) -> &'static str {
        match self {
            Feature::SideQuestions => "Side questions (btw)",
            Feature::Whisper => "Whisper speech to text",
            Feature::Remote => "Remote devices (dev transport)",
            Feature::NativeEditing => "Native editing",
            Feature::WebDevtools => "Web DevTools for agents",
            Feature::Workers => "Remote workers",
            Feature::ChangeDots => "Change dots in the city",
            Feature::PrThreads => "Pull request threads in diffs",
            Feature::PrPost => "Pull request reviews from diffs",
            Feature::SideRail => "Side rail on a second display",
            Feature::Calls => "Several agents on one task",
            Feature::Apps => "Apps",
            Feature::TerminalEditor => "The editor for programs in terminals",
            Feature::NetworkUsage => "Network use in the status bar",
            Feature::FullSpeed => "Full speed by priority",
            Feature::Language => "Language servers in the editor",
            Feature::Factories => "Factories",
            Feature::DesktopApps => "Agents read your apps' windows",
            Feature::DesktopAct => "Agents act on your apps' windows",
            Feature::ConfigTs => {
                "Your own commands, sections, status bar items, tags, city layers and services (config.ts)"
            }
        }
    }

    /// Its own key, if it has one: ⌘⇧K for `side_questions`.
    pub fn key(self) -> Option<&'static str> {
        match self {
            Feature::SideQuestions => Some("⌘⇧K"),
            Feature::Language => Some("⌘Y"),
            _ => None,
        }
    }

    /// What it does, after its title: no name, no key.
    pub fn description(self) -> &'static str {
        match self {
            Feature::SideQuestions => {
                "In a Claude Code conversation, ⌘⇧K opens a column beside it: a side question to the running agent, answered from its context without entering the conversation; \"Use as my answer\" fills the card's Other… or the composer, unsent"
            }
            Feature::Whisper => {
                "Transcripts and dictation heard by Whisper on this Mac when settings say speech.engine \"whisper\"; its model downloaded once, on your first start"
            }
            Feature::Remote => {
                "A device on your network (a headset's app, or a phone's browser at the URL `ottospace remote` prints) reads your tasks, their workspaces, cards and conversations, answers cards, messages a task's agent and starts tasks, by text or by a spoken clip the Mac turns into words, over plain HTTP and WebSocket with a token (`ottospace remote` prints it). On loopback and the interfaces remote.interfaces names; remote.control lets it type into terminals. No encryption: for your own network or a tailnet"
            }
            Feature::NativeEditing => {
                "Draw the New Task text field in the app while Chromium draws the surrounding controls"
            }
            Feature::WebDevtools => {
                "A task's agent reads a web pane's console errors and warnings at See and act (design: docs/ai/web-agent-tools.md)"
            }
            Feature::Workers => {
                "Other machines paired with this Mac run its tasks; a %name tag picks one. Machines pairs a worker by its code and shows it online; a task tagged for it runs there, its approvals answered here (design: docs/ai/remote-workers/plan.md)"
            }
            Feature::ChangeDots => {
                "In a review's code city, a changed file too small to see, or in a closed folder, is a dot at its own footprint, the same at every zoom; large enough, its building shows it at its base, its footprint glowing. Off: a closed folder glows whole for the change under it"
            }
            Feature::PrThreads => {
                "A pull request's review threads on GitHub shown in its diffs, between the lines they are on, and its description as the first page of Review: read with gh while such a diff or its Review is open, every minute; a settled thread folded. Answering them is `pr_post` (design: docs/ai/editor/plan.md)"
            }
            Feature::PrPost => {
                "With `pr_threads`: answer a pull request's threads and comment on its lines, kept on this Mac until Submit review, which asks, then posts all of them with gh as one review under your GitHub account (a whole stack: one per pull request). `R` resolves a thread there at once, or reopens it. Never by an agent (design: docs/ai/editor/plan.md)"
            }
            Feature::SideRail => {
                "With a second display, a thin rail at its edge far from Taloplex: rest the pointer there and it slides out, with a button that brings Taloplex forward, one for the workspace's code city and changes (it fills that display, under your apps; a changed file's diff opens there, the city a map; click it for vim's keys and comments; the function the caret is in shows who calls it and what it uses, as arcs over the city; the checkout's name lists your other worktrees and repositories to show instead), your pinned apps (`rail_apps`; drag one up or down to reorder them, right-click one to save where its windows go), Comment, New task, the apps agents use in no pane (`desktop_apps`; click one for its task) and a pin. Drag it, or Taloplex, onto the other's display and the two swap. The top row's Code button opens the same code view; with one display, in place of the workspace's panes, and back. `rail_one_display` has the rail at the right edge with one display too (design: docs/ai/side-rail/plan.md)"
            }
            Feature::Calls => {
                "Two or more @agents tagged in a new task each answer it alone, in a worktree of their own; then the agent in the picker reads them all, makes the change and answers. Each keeps its own tab in the task's conversation (design: docs/ai/agents-call.md)"
            }
            Feature::TerminalEditor => {
                "A program in a terminal that opens `$EDITOR` (`git commit`, `git rebase -i`, `crontab -e`, ⌃G in an agent's CLI) opens its file in Taloplex's editor beside it, and waits. Terminals opened from then on have it as `$EDITOR` in zsh, bash and fish. Done, or closing the pane, lets it go on; Cancel ends it with an error, so git aborts (design: docs/ai/editor/terminal-editor.md)"
            }
            Feature::NetworkUsage => {
                "Beside the Mac's load, what it receives and sends now; its hover names the three tasks moving the most, each with its programs. Read every 2 seconds from the kernel's counters: no address is kept, nothing is sent"
            }
            Feature::FullSpeed => {
                "While the Mac is busy, only the two most urgent tasks' builds and tests run at full speed; the others' run slower, on the efficiency cores, and their rows say `slowed`. P4 and lower run slower then even if they are the only ones. All run at full speed under the Curtain, none in a call. A task's menu, or the phone's in the status bar, pushes one to full speed; Run slower in a task's menu slows one until you undo it (design: docs/ai/full-speed.md)"
            }
            Feature::Language => {
                "What the word at the caret is, in a diff too (vim's `gh` or `K`), where it is defined (F12, `gd`, ⌘-click) and used (⇧F12, `gr`), its name changed everywhere (F2), what may finish it (⌃Space), a call's parameters as you type it (⇧⌘Space), its other uses in the file and what is wrong in it (F8), from TypeScript 7's own server, which `editor.language_servers` names. It runs as you and reads the repository's code, so it starts only in one you turned it on for, asked at the first question there (design: docs/ai/language-support/plan.md)"
            }
            Feature::Factories => {
                "The factory files of `~/.ottospace/factories` and of each listed repository's `.ottospace/factories`, in a Factories section: each one's routines, queues, agents and gates and where an item goes next, or what is wrong with it. Turn one on: what its routines find waits in its queue, and ▶ sends a packet to its agent, or the queue does (`release: auto`); reviews and landing don't run yet (design: docs/ai/factories.md)"
            }
            Feature::DesktopApps => {
                "A task's agent reads the window of an app you set to See or more in the status bar's robot, or takes a picture of it, in no pane, while it is in view: on screen and not mostly covered (the Curtain does not count, nor Taloplex's window while it fills the display). It never brings a window forward and takes no focus; each read or picture is a row in the task's conversation (design: docs/ai/desktop-tools.md)"
            }
            Feature::DesktopAct => {
                "With `desktop_apps`: a task's agent presses a control or fills a field in the window of an app you set to See and act in the status bar's robot (those you set before count too), in no pane, its cursor drawn over the window while you see it, and a frame in the task's colour round it until a minute after its last use. Only what shows uncovered (the Curtain does not count, nor Taloplex's window while it fills the display: there only once a picture from before the act is kept for you), never in the window you are in; click into the window to take it back. It takes no focus and no keys, never a password field; each act is a row in the task's conversation (design: docs/ai/desktop-tools.md)"
            }
            Feature::ConfigTs => {
                "TypeScript in `~/.ottospace/config.ts` registers them, run by the bun in the app. It runs as you, so only once you turn it on in the command palette: this version alone, or each save after it too. Its commands are rows of the palette, run by you alone. Skills, a section that comes with Taloplex, needs no flag (design: docs/ai/config-ts/plan.md)"
            }
            Feature::Apps => {
                "Small web pages of your own, each a folder of `~/.ottospace/apps` with an `app.json` and an `index.html`, opened in a pane from the Apps section, in the theme's colours, keeping its data on this Mac, with no network but the hosts you allow it. Made there from a sentence or an HTML file, and changed in the pane; a repository's own are in its `.ottospace/apps` (design: docs/ai/apps/plan.md)"
            }
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        ALL.into_iter().find(|feature| feature.name() == name)
    }

    /// What a socket request of a feature that is off answers.
    pub fn off(self) -> &'static str {
        match self {
            Feature::SideQuestions => "feature off: side_questions",
            Feature::Whisper => "feature off: whisper",
            Feature::Remote => "feature off: remote",
            Feature::NativeEditing => "feature off: native_editing",
            Feature::WebDevtools => "feature off: web_devtools",
            Feature::Workers => "feature off: workers",
            Feature::ChangeDots => "feature off: change_dots",
            Feature::PrThreads => "feature off: pr_threads",
            Feature::PrPost => "feature off: pr_post",
            Feature::SideRail => "feature off: side_rail",
            Feature::Calls => "feature off: calls",
            Feature::Apps => "feature off: apps",
            Feature::TerminalEditor => "feature off: terminal_editor",
            Feature::NetworkUsage => "feature off: network_usage",
            Feature::FullSpeed => "feature off: full_speed",
            Feature::Language => "feature off: language",
            Feature::Factories => "feature off: factories",
            Feature::DesktopApps => "feature off: desktop_apps",
            Feature::DesktopAct => "feature off: desktop_act",
            Feature::ConfigTs => "feature off: config_ts",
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

    /// e.g. `OTTOSPACE_FEATURES=whisper,remote`: these on, the others off. A retired name is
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
    retired.contains(&name).then(|| {
        if REMOVED.contains(&name) {
            format!("{name:?}'s feature was removed: the setting does nothing")
        } else if let Some((_, key)) = SETTINGS.iter().find(|(flag, _)| *flag == name) {
            format!("{name:?} is a setting now: set {key} instead")
        } else {
            format!("{name:?} is stable now and has no flag: the setting does nothing")
        }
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
            Feature::Remote,
            Feature::NativeEditing,
            Feature::WebDevtools,
            Feature::SideRail,
            Feature::TerminalEditor,
            Feature::NetworkUsage,
            Feature::FullSpeed,
            Feature::Language,
            Feature::Factories,
            Feature::DesktopApps,
            Feature::DesktopAct,
            Feature::ConfigTs,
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
        // Each preview flag, if any: on unnamed, off when the settings say so.
        for preview in ALL.into_iter().filter(|f| f.default_on()) {
            assert!(Features::from_settings(&set(&[])).on(preview));
            assert!(!Features::from_settings(&set(&[(preview.name(), false)])).on(preview));
        }
        assert_eq!(
            Features::all().with(Feature::Whisper, false),
            Features(vec![
                Feature::SideQuestions,
                Feature::Remote,
                Feature::NativeEditing,
                Feature::WebDevtools,
                Feature::Workers,
                Feature::ChangeDots,
                Feature::PrThreads,
                Feature::PrPost,
                Feature::SideRail,
                Feature::Calls,
                Feature::Apps,
                Feature::TerminalEditor,
                Feature::NetworkUsage,
                Feature::FullSpeed,
                Feature::Language,
                Feature::Factories,
                Feature::DesktopApps,
                Feature::DesktopAct,
                Feature::ConfigTs,
            ])
        );
        assert_eq!(
            Features::default()
                .with(Feature::SideQuestions, true)
                .with(Feature::Whisper, true)
                .with(Feature::Remote, true)
                .with(Feature::NativeEditing, true)
                .with(Feature::WebDevtools, true)
                .with(Feature::SideRail, true)
                .with(Feature::TerminalEditor, true)
                .with(Feature::NetworkUsage, true)
                .with(Feature::FullSpeed, true)
                .with(Feature::Language, true)
                .with(Feature::Factories, true)
                .with(Feature::DesktopApps, true)
                .with(Feature::DesktopAct, true)
                .with(Feature::ConfigTs, true),
            Features::all()
        );
        let list = " config_ts,desktop_act,desktop_apps,factories,language,full_speed,network_usage,terminal_editor,apps,calls,side_rail,pr_post,pr_threads,change_dots,workers,web_devtools,native_editing,remote,whisper,side_questions ";
        assert_eq!(Features::parse_list(list).unwrap(), Features::all());
        assert_eq!(Features::parse_list("").unwrap(), Features(Vec::new()));
        assert_eq!(Features::parse_list("code_city,place_box,whisper").unwrap(), Features(vec![Feature::Whisper]));
        assert!(Features::parse_list("whisper,tabs").unwrap_err().contains("side_questions, whisper"));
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
            assert_eq!(
                crate::commands::rank("features", &[], &[])[0],
                crate::commands::Row::Command(Command::Features)
            );
            assert!(m.update(Action::PaletteFeatures.sent_by(Origin::Socket)).is_empty());
            assert!(m.palette.is_none());
            m.update(Action::PaletteFeatures);
            let flags = m.palette.as_ref().map(|p| p.feature_matches().into_iter().cloned().collect::<Vec<_>>());
            let names: Vec<(&str, bool)> = flags.iter().flatten().map(|c| (c.feature.name(), c.on)).collect();
            assert_eq!(
                names,
                [
                    ("side_questions", false),
                    ("whisper", false),
                    ("remote", false),
                    ("native_editing", false),
                    ("web_devtools", false),
                    ("workers", true),
                    ("change_dots", true),
                    ("pr_threads", true),
                    ("pr_post", true),
                    ("side_rail", false),
                    ("calls", true),
                    ("apps", true),
                    ("terminal_editor", false),
                    ("network_usage", false),
                    ("full_speed", false),
                    ("language", false),
                    ("factories", false),
                    ("desktop_apps", false),
                    ("desktop_act", false),
                    ("config_ts", false)
                ]
            );
            assert_eq!(m.palette.as_ref().map(|p| p.matches()), Some(Vec::new()), "flags, not commands");
            // Its id or its title finds it, first.
            for query in ["side_questions", "Side quest"] {
                m.update(Action::FieldEdit { edit: crate::edit::Edit::SelectAll });
                m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert(query.into()) });
                let first = m.palette.as_ref().and_then(|p| p.feature_matches().first().map(|c| c.feature));
                assert_eq!(first, Some(Feature::SideQuestions), "{query}");
            }
            m.update(Action::FieldEdit { edit: crate::edit::Edit::SelectAll });
            m.update(crate::model::Action::FieldEdit { edit: crate::edit::Edit::Insert("whisper".into()) });
            let effects = m.update(Action::PaletteChoose { index: None });
            assert_eq!(effects, [Effect::SaveFeature { feature: Feature::Whisper, on: true }]);
            // It stays open on its row, which says On once the shell has written it; again: off.
            m.update(set(Features::default().with(Feature::Whisper, true)));
            let row = |m: &Model| m.palette.as_ref().and_then(|p| Some(p.feature_matches().get(p.selected)?.on));
            assert_eq!(row(&m), Some(true));
            let effects = m.update(Action::PaletteChoose { index: None });
            assert_eq!(effects, [Effect::SaveFeature { feature: Feature::Whisper, on: false }]);
            // A click highlights the row it turns: space after it turns that one again.
            m.update(Action::FieldEdit { edit: crate::edit::Edit::SelectAll });
            m.update(Action::FieldEdit { edit: crate::edit::Edit::Delete { to: crate::edit::Motion::Start } });
            let clicked = m.update(Action::PaletteChoose { index: Some(3) });
            assert_eq!(clicked, m.update(Action::PaletteChoose { index: None }));
        }
    }

    #[test]
    fn an_unknown_name_lists_the_flags_and_a_retired_one_only_warns() {
        let yes = serde_json::json!(true);
        assert_eq!(wrong("whisper", &yes), None);
        assert_eq!(
            wrong("bookmarks", &yes).unwrap(),
            "\"bookmarks\" is not a feature: the features are side_questions, whisper, remote, native_editing, web_devtools, workers, change_dots, pr_threads, pr_post, side_rail, calls, apps, terminal_editor, network_usage, full_speed, language, factories, desktop_apps, desktop_act, config_ts"
        );
        assert_eq!(wrong("whisper", &serde_json::json!("on")).unwrap(), "\"whisper\" must be true or false");
        assert!(retired("tabs", &["tabs"]).unwrap().contains("stable now") && retired("routines", RETIRED).is_some());
        assert!(retired("multi_monitor", RETIRED).unwrap().contains("was removed"));
        assert!(retired("marks", RETIRED).unwrap().contains("was removed"));
        assert!(retired("task_names", RETIRED).unwrap().contains("a setting now: set summarize.task_names"));
        assert!(retired("warm_target", RETIRED).unwrap().contains("a setting now: set warm_target instead"));
    }
}
