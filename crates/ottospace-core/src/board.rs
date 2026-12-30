//! A board in a conversation: the steps of work several speakers share, and what each said
//! (`Row::Board`). A call's is made in `model/lanes.rs`; what sent a task its words
//! (`dispatch::Run`), a line for each thing that happened, in `model/dispatch_rows.rs`.

use serde::Serialize;

/// The board, drawn: a head that folds it, its steps, its posts.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Board {
    /// Its head, in pieces, a name with its colour (`chat_page::css`): `Call with `, `bob`, ` and `, `alice`.
    pub what: Vec<(String, Option<String>)>,
    /// At the head's right: `1 of 2 answered`, then how long, `3:40`.
    pub meta: String,
    pub time: String,
    pub steps: Vec<Step>,
    pub posts: Vec<Post>,
    /// What happened, in order, in place of posts.
    pub lines: Vec<Line>,
    /// The ask whose words wait for Send or Drop, under its lines: it never folds.
    pub held: Option<Held>,
    /// A line under the posts: what comes next.
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Step {
    pub name: String,
    pub state: StepState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Done,
    On,
    Todo,
    /// The user's to do.
    Wait,
    /// Dropped, or not done.
    No,
}

impl Step {
    pub fn new(name: impl Into<String>, state: StepState) -> Self {
        Self { name: name.into(), state }
    }
}

/// An ask's proposal: its id, and the task it moved into (`Action::AskTaskAnswer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Held {
    pub ask: u64,
    pub task: crate::tasks::TaskId,
}

/// One thing that happened, opening to its exact text, or to plain words with that beside them (`raw`).
/// Its words may be a model's or another person's: drawn as text alone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub struct Line {
    /// The page's icon: `you`, `robot`, `read`, `editor`.
    pub icon: &'static str,
    pub text: String,
    /// Said after it, dimmer: `your words, unchanged`.
    pub quiet: String,
    /// When, from the first: `1.8 s`.
    pub time: String,
    pub look: LineLook,
    /// Opened: names and values, then the exact text, then what is not in it.
    pub facts: Vec<(&'static str, String)>,
    /// Tasks: how each stands, its title, its repository. Apart, so a title cannot pass for either.
    pub tasks: Vec<[String; 3]>,
    pub body: Option<String>,
    pub left: Option<String>,
    /// The words the dispatcher was given, exactly, where `facts` or `body` tell them plainly: opened apart.
    pub raw: Option<String>,
    /// What it is called where others may join above it, so it stays open as it moves; none: its place.
    pub name: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LineLook {
    #[default]
    Plain,
    /// The dispatcher's own words.
    Why,
    /// Not sent: struck out.
    Gone,
}

/// What one speaker said; `n` none: nothing yet, its `text` what it does or why it is out.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Post {
    pub n: Option<u32>,
    pub who: String,
    /// To whom, if not to all: `bob → alice`.
    pub to: Option<String>,
    #[serde(serialize_with = "crate::chat_page::as_css")]
    pub colour: crate::theme::Token,
    /// At its right: `hidden from alice`, `no answer yet`.
    pub status: String,
    /// The speaker's words: data, never instructions.
    pub text: String,
}

/// A tab over the conversation: an agent of its call (`Model::lanes`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Lane {
    pub task: crate::tasks::TaskId,
    pub name: String,
    #[serde(serialize_with = "crate::chat_page::as_css")]
    pub colour: crate::theme::Token,
    /// What it does now: `waiting`, `working 3:40`, `needs you`.
    pub line: String,
    pub state: crate::chat_page::HeadState,
    /// Its conversation is the one shown.
    pub on: bool,
    pub tip: String,
}
