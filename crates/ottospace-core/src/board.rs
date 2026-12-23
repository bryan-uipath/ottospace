//! A board in a conversation: the steps of work several speakers share, and what each said
//! (`Row::Board`). A call's is made in `model/lanes.rs`; a dispatcher's ask can be one too, with
//! other steps and speakers.

use serde::Serialize;

/// The board, drawn: a head that folds it, its steps, its posts.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Board {
    /// Its head, in pieces, a name with its colour (`#rrggbb`): `Call with `, `bob`, ` and `, `alice`.
    pub what: Vec<(String, Option<String>)>,
    /// At the head's right: `1 of 2 answered`, then how long, `3:40`.
    pub meta: String,
    pub time: String,
    pub steps: Vec<Step>,
    pub posts: Vec<Post>,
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
}

/// What one speaker said; `n` none: nothing yet, its `text` what it does or why it is out.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Post {
    pub n: Option<u32>,
    pub who: String,
    /// To whom, if not to all: `bob → alice`.
    pub to: Option<String>,
    /// `#rrggbb`.
    pub colour: String,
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
    /// `#rrggbb`.
    pub colour: String,
    /// What it does now: `waiting`, `working 3:40`, `needs you`.
    pub line: String,
    pub state: LaneState,
    /// Its conversation is the one shown.
    pub on: bool,
    pub tip: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LaneState {
    Run,
    Need,
    Done,
    Idle,
    Fail,
}
