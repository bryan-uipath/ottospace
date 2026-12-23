//! Agent Permissions…: the dialog that edits what agents may do in one web profile (`web_profiles`
//! in the settings): how much of its pages they get, where they use DevTools and where they go.

use crate::agent_mode::{Devtools, Level, WebReach};

/// Why a client's request opens, changes or saves no profile's rule.
pub const USERS_ALONE: &str = "only the user says what agents may do in a profile";
/// Why it neither opens nor saves while the settings have a mistake: a file with one is not
/// applied, so the rule shown may be old, and one saved would not hold.
pub const UNREAD: &str = "settings.json has a mistake, so permissions saved now would not apply: fix it there first";
/// Why what is behind it waits.
pub const OPEN: &str = "Agent Permissions is open";

/// A profile's `agents`, `devtools` and `reach`.
pub type Rule = (Level, Devtools, WebReach);

/// What the user changed of a rule: only that is written, so a newer edit of the file's rest stands.
pub type Change = (Option<Level>, Option<Devtools>, Option<WebReach>);

const DEVTOOLS: [Devtools; 3] = [Devtools::Off, Devtools::Local, Devtools::On];
const REACHES: [WebReach; 3] = [WebReach::Public, WebReach::Local, WebReach::Network];

/// A row of the dialog: one key of the rule, three options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Agents,
    DevTools,
    Reach,
}

impl Row {
    pub const ALL: [Row; 3] = [Row::Agents, Row::DevTools, Row::Reach];

    pub fn label(self) -> &'static str {
        match self {
            Row::Agents => "Agents",
            Row::DevTools => "DevTools",
            Row::Reach => "Can go to",
        }
    }

    /// Its options, strictest first.
    pub fn options(self) -> [&'static str; 3] {
        match self {
            Row::Agents => Level::ALL.map(Level::label),
            Row::DevTools => ["Off", "This Mac", "Any site"],
            Row::Reach => ["Internet", "+ This Mac", "+ Local network"],
        }
    }
}

/// The open dialog: whose rule, as picked so far, and the row the keys are on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dialog {
    pub profile: String,
    pub rule: Rule,
    /// The rule as it was when the dialog opened.
    pub opened: Rule,
    pub row: Row,
}

impl Dialog {
    /// What the picks change of the rule it opened with.
    pub fn change(&self) -> Change {
        let ((agents, devtools, reach), was) = (self.rule, self.opened);
        (
            (agents != was.0).then_some(agents),
            (devtools != was.1).then_some(devtools),
            (reach != was.2).then_some(reach),
        )
    }

    /// The option of `row` picked.
    pub fn picked(&self, row: Row) -> usize {
        let (agents, devtools, reach) = self.rule;
        let at = match row {
            Row::Agents => Level::ALL.iter().position(|l| *l == agents),
            Row::DevTools => DEVTOOLS.iter().position(|d| *d == devtools),
            Row::Reach => REACHES.iter().position(|r| *r == reach),
        };
        at.unwrap_or_default()
    }

    /// `option` of `row` picked; one there is not changes nothing.
    pub fn pick(&mut self, row: Row, option: usize) {
        self.row = row;
        match row {
            Row::Agents => self.rule.0 = Level::ALL.get(option).copied().unwrap_or(self.rule.0),
            Row::DevTools => self.rule.1 = DEVTOOLS.get(option).copied().unwrap_or(self.rule.1),
            Row::Reach => self.rule.2 = REACHES.get(option).copied().unwrap_or(self.rule.2),
        }
    }

    /// What `row`'s pick does. `devtools_on`: the `web_devtools` feature; `public_only`: `web_go_loopback: false`.
    pub fn consequence(&self, row: Row, devtools_on: bool, public_only: bool) -> &'static str {
        let (agents, devtools, reach) = self.rule;
        match row {
            Row::Agents => match agents {
                Level::Off => "They see none of its pages, nor that it exists",
                Level::See => "They read its pages, and click or type nothing",
                Level::Act => "They read, click and type; a pane's robot can lower it",
            },
            Row::DevTools if devtools == Devtools::Off => {
                "They run no JavaScript in its pages, and read no request's contents"
            }
            Row::DevTools if agents < Level::Act => "Needs Agents at See and act",
            Row::DevTools if !devtools_on => "Needs the feature web_devtools, off now (Features…)",
            Row::DevTools if devtools == Devtools::Local => {
                "They run JavaScript and read requests on localhost pages alone"
            }
            Row::DevTools => "They run JavaScript and read requests on any site, as you",
            Row::Reach if public_only && reach != WebReach::Public => {
                "Internet alone while the settings say web_go_loopback: false"
            }
            Row::Reach => match reach {
                WebReach::Public => "They send its pages to internet sites alone",
                WebReach::Local => "Also to this Mac: a dev server on localhost",
                WebReach::Network => "Also to this Mac and other machines on your network",
            },
        }
    }
}
