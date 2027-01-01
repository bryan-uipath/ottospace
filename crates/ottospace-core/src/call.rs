//! A call: the agents a task's line tagged, what each came to, and what they posted
//! (`docs/ai/agents-call.md`). Its rules run in `model/rounds.rs`. The words are in the task's file
//! alone (`Task::file_json`).

use serde::{Deserialize, Serialize};

use crate::tasks::{Pasted, TaskId};

/// The most agents in one call, its mediator not counted.
pub const MOST: usize = 4;
/// How long a member may work apart, its cards' waits not counted (ms).
pub const APART_MS: u64 = 20 * 60_000;
/// Under this much free disk (bytes) members are told not to build.
pub const LOW_DISK: u64 = 20_000_000_000;
/// The mediator starts this long after the members were stopped, though one has not gone yet (ms).
pub const CLOSE_MS: u64 = 15_000;
/// A post is cut here (bytes).
const MOST_TEXT: usize = 16_000;
/// The most posts kept, the user's messages with them.
const MOST_POSTS: usize = 60;

/// Where a call is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Filed: its task's start begins it.
    Filed,
    /// A round in a running task (`Round`): its agent saves a handoff for the members first.
    Handoff,
    /// Each member works alone, none told of another's words.
    Apart,
    /// The members are through: they stop and their clean worktrees go.
    Closing,
    /// The mediator works.
    Answer,
    Over,
    /// ottospace quit while the members or the mediator worked: nothing starts by itself.
    Paused,
}

impl Phase {
    /// The members have the task: its own agent does not start.
    pub fn waits(self) -> bool {
        matches!(self, Phase::Apart | Phase::Closing)
    }

    /// Not over, nor paused: another round waits for it.
    pub fn goes(self) -> bool {
        self.waits() || matches!(self, Phase::Handoff | Phase::Answer)
    }
}

/// What a member came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seat {
    /// Git makes its worktree, or its agent comes up.
    Making,
    Working,
    /// Its turn is over and its post is in.
    Through,
    /// It is out, and why: "hit its limit".
    Out(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// As tagged, its effort apart: `bob`, `claude-opus-5-5`.
    pub name: String,
    /// The alias it was tagged by (`opus`), its model settled in `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The permission mode the user picked for the call, where its runner takes one: its agent starts in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::agents::Permission>,
    /// Its own task (`Task::member_of`), once the call began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    pub seat: Seat,
    /// How long it has worked, its cards' waits not counted (ms).
    #[serde(default)]
    pub spent: u64,
    /// The checkout's untracked files its worktree does not have.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
    /// Its agent's memory as the call began (`memory_given`).
    #[serde(skip)]
    pub memory: Option<String>,
}

impl Member {
    pub fn new(name: String, effort: Option<String>) -> Self {
        let (alias, mode, task, memory) = (None, None, None, None);
        Self { name, alias, effort, mode, task, seat: Seat::Making, spent: 0, left: Vec::new(), memory }
    }

    /// As the user tagged it: `opus`, else `bob`.
    pub fn called(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.name)
    }

    /// Nothing more is waited for from it.
    pub fn settled(&self) -> bool {
        matches!(self.seat, Seat::Through | Seat::Out(_))
    }
}

/// A member's post, or (`by` none) what the user told the members meanwhile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Post {
    /// `#3`; the user's have none (0).
    pub n: u32,
    pub by: Option<TaskId>,
    /// The members it is to; none: all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<TaskId>,
    pub at: u64,
    pub text: String,
}

/// What a call in a running task answers: the user's message that tagged its members.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Round {
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Pasted>,
    /// The user's messages over it then: its board is under it (`Model::lane_rows`).
    #[serde(default)]
    pub before: Option<u32>,
    /// When the task's handoff then was saved: only a newer one is for the members.
    #[serde(default)]
    pub was: Option<u64>,
    /// Its agent saved one for them.
    #[serde(default)]
    pub handed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Call {
    /// A running task's round; none: the call its task started with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<Round>,
    pub phase: Phase,
    pub members: Vec<Member>,
    #[serde(default)]
    pub posts: Vec<Post>,
    /// The disk was nearly full at its start: members were told not to build.
    #[serde(default)]
    pub no_builds: bool,
    /// The user's line said `+shared`: the members reach each other's panes (`Model::apart`).
    #[serde(default)]
    pub shared: bool,
    /// The permission mode the user picked for it, whoever of it takes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::agents::Permission>,
    /// When its members were called, and when they were through or stopped (ms since 1970).
    #[serde(default)]
    pub began: u64,
    #[serde(default)]
    pub ended: Option<u64>,
    /// A turn of the mediator's ended with an answer: its session may go (a move to a machine and back), not this.
    #[serde(default)]
    pub answered: bool,
}

impl Call {
    pub fn new(members: Vec<Member>) -> Self {
        Self {
            round: None,
            phase: Phase::Filed,
            members,
            posts: Vec::new(),
            no_builds: false,
            shared: false,
            mode: None,
            began: 0,
            ended: None,
            answered: false,
        }
    }

    pub fn member(&self, task: TaskId) -> Option<&Member> {
        self.members.iter().find(|member| member.task == Some(task))
    }

    pub fn member_mut(&mut self, task: TaskId) -> Option<&mut Member> {
        self.members.iter_mut().find(|member| member.task == Some(task))
    }

    /// The members' posts, the user's messages not among them.
    pub fn said(&self) -> impl Iterator<Item = &Post> {
        self.posts.iter().filter(|post| post.by.is_some())
    }

    /// Keeps `text`: a member's post under the next number, or the user's message; `MOST_POSTS` of
    /// each, so the user's never take a member's place.
    pub fn post(&mut self, by: Option<TaskId>, to: Vec<TaskId>, text: &str, at: u64) {
        if self.posts.iter().filter(|post| post.by.is_some() == by.is_some()).count() >= MOST_POSTS {
            return;
        }
        let n = if by.is_some() { self.said().map(|post| post.n).max().unwrap_or(0) + 1 } else { 0 };
        let kept = crate::transcript::cut(text.trim(), MOST_TEXT);
        let text = if kept.len() < text.trim().len() { format!("{kept}… (cut)") } else { kept.to_string() };
        self.posts.push(Post { n, by, to, at, text });
    }

    /// The members stop here: `phase` next, and those not through are out, `why`.
    pub fn end(&mut self, phase: Phase, why: &str, at: u64) {
        self.phase = phase;
        self.ended.get_or_insert(at);
        for member in self.members.iter_mut().filter(|member| !member.settled()) {
            member.seat = Seat::Out(why.into());
        }
    }

    /// An old round's words, dropped: who was in it stays, for their worktrees and its board.
    pub(crate) fn forget(&mut self) {
        self.posts.iter_mut().for_each(|post| post.text = "No longer kept: too many rounds since.".into());
        if let Some(round) = &mut self.round {
            (round.message, round.images) = (String::new(), Vec::new());
        }
    }

    /// Read back from its task's file: `member` says whether an id is a member of this task.
    /// Under way when ottospace quit, it is paused; nothing in it starts by itself.
    pub(crate) fn restored(&mut self, member: impl Fn(TaskId) -> bool) {
        self.members.truncate(MOST);
        for seat in &mut self.members {
            seat.task = seat.task.filter(|id| member(*id));
        }
        match self.phase {
            // Answered, a later turn of its agent's cut by the quit.
            Phase::Answer if self.answered => self.end(Phase::Over, "stopped", self.began),
            Phase::Apart | Phase::Closing | Phase::Answer => self.end(Phase::Paused, "Taloplex quit", self.began),
            // No member was called yet.
            Phase::Handoff | Phase::Over => self.end(Phase::Over, "stopped", self.began),
            Phase::Paused => self.end(Phase::Paused, "stopped", self.began),
            // Not begun: only who it calls counts.
            Phase::Filed => {
                let kept = |m: Member| Member { mode: m.mode, ..Member::new(m.name, m.effort) };
                let members = self.members.drain(..).map(kept).collect();
                *self = Self { shared: self.shared, mode: self.mode, ..Self::new(members) };
            }
        }
    }
}

/// Whose words a round's own turn is drawn as.
pub(crate) const TALOPLEX: &str = "Taloplex";

/// What Taloplex adds to a round's message, or sends by itself, starts and ends with these.
const TOLD: &str = "<taloplex-round>\n";
const TOLD_END: &str = "\n</taloplex-round>";

/// `words` to the task's agent, after the user's `message` (maybe none).
pub(crate) fn told(message: &str, words: &str) -> String {
    let gap = if message.is_empty() { "" } else { "\n\n" };
    format!("{message}{gap}{TOLD}{words}{TOLD_END}")
}

/// What `told` wrote, apart: the user's message and Taloplex's words. `None`: any other text.
pub(crate) fn heard(text: &str) -> Option<(&str, &str)> {
    let (message, words) = text.strip_suffix(TOLD_END)?.split_once(TOLD)?;
    Some((message.strip_suffix("\n\n").unwrap_or(message), words))
}

/// `paths` of the checkout at `top`, apart: those a handoff's `items` name, and the rest. An item names one:
/// the longest, as `a b.md` is not `a`.
pub fn named_files(items: &[String], top: &str, paths: Vec<String>) -> (Vec<String>, Vec<String>) {
    let named = |item: &String| paths.iter().filter(|path| names_file(item, top, path)).max_by_key(|path| path.len());
    let named: Vec<String> = items.iter().filter_map(named).cloned().collect();
    paths.into_iter().partition(|path| named.contains(path))
}

/// A handoff's `item` names the file at `path` of the checkout at `top`: `docs/plan.md: the proposal`.
fn names_file(item: &str, top: &str, path: &str) -> bool {
    let item = item.trim().trim_start_matches('`');
    let item = item.strip_prefix(top).map_or(item, |rest| rest.trim_start_matches('/'));
    let rest = item.strip_prefix("./").unwrap_or(item).strip_prefix(path);
    rest.is_some_and(|rest| rest.chars().next().is_none_or(|c| c.is_whitespace() || "`:,(".contains(c)))
}

/// A task's call in the state: where it is and who is in it, never a word of theirs.
pub(crate) fn seen<S: serde::Serializer>(call: &Option<Call>, serializer: S) -> Result<S::Ok, S::Error> {
    let seat = |member: &Member| {
        let seat = match member.seat {
            Seat::Making => "making",
            Seat::Working => "working",
            Seat::Through => "through",
            Seat::Out(_) => "out",
        };
        serde_json::json!({ "task": member.task, "name": member.name, "seat": seat })
    };
    let seen = call.as_ref().map(|call| {
        serde_json::json!({
            "phase": call.phase,
            "members": call.members.iter().map(seat).collect::<Vec<_>>(),
            "posts": call.said().count(),
            "no_builds": call.no_builds,
        })
    });
    seen.serialize(serializer)
}

/// `Task::board` from a task's file; the state's (no words) brings none back.
pub(crate) fn kept<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Call>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| serde_json::from_value(value).ok()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posts_are_numbered_and_the_users_words_are_not() {
        let mut call = Call::new(vec![Member::new("bob".into(), None)]);
        call.post(Some(2), Vec::new(), " one ", 1);
        call.post(None, vec![2], "look at auth", 2);
        call.post(Some(3), Vec::new(), &"é".repeat(MOST_TEXT), 3);
        let seen: Vec<_> = call.posts.iter().map(|p| (p.n, p.by, p.text.len() <= MOST_TEXT + 12)).collect();
        assert_eq!(seen, [(1, Some(2), true), (0, None, true), (2, Some(3), true)]);
        assert!(call.posts[0].text == "one" && call.posts[2].text.ends_with("… (cut)"));
    }

    #[test]
    fn taloplexs_words_come_apart_from_the_users() {
        for message in ["", "@a @b review\n\nthis"] {
            assert_eq!(heard(&told(message, "Save a handoff.")), Some((message, "Save a handoff.")));
        }
        assert_eq!(heard("say <taloplex-round>"), None);
    }

    #[test]
    fn a_handoffs_item_names_a_file_by_its_whole_path() {
        let names = |item: &str| names_file(item, "/code/app", "docs/plan.md");
        for item in ["docs/plan.md", "`docs/plan.md`", "docs/plan.md: the proposal", "/code/app/docs/plan.md:12"] {
            assert!(names(item), "{item}");
        }
        assert!(!["docs/plan.mdx", "plan.md", "see docs/plan.md", "/code/docs/plan.md"].into_iter().any(names));
    }

    #[test]
    fn a_handoffs_item_brings_one_file() {
        let paths = ["proposal", "proposal draft.md", "notes.txt"].map(String::from).to_vec();
        let (with, left) = named_files(&["proposal draft.md: read this".to_string()], "/code/app", paths);
        assert_eq!((with, left), (vec!["proposal draft.md".into()], vec!["proposal".into(), "notes.txt".into()]));
    }

    #[test]
    fn a_call_cut_by_a_quit_is_paused_and_its_words_are_never_in_the_state() {
        let mut task = {
            let mut tasks = crate::tasks::Tasks::default();
            tasks.add("t".into(), 3, crate::tasks::State::Running);
            tasks.list.remove(0)
        };
        let mut call = Call::new(vec![Member::new("bob".into(), None), Member::new("ana".into(), None)]);
        (call.phase, call.members[0].task, call.members[1].task) = (Phase::Apart, Some(2), Some(9));
        call.members[0].seat = Seat::Through;
        call.post(Some(2), Vec::new(), "secret words", 1);
        task.board = Some(call.clone());
        let state = serde_json::to_string(&task).unwrap();
        assert!(!state.contains("secret") && state.contains(r#""phase":"apart""#), "{state}");
        assert_eq!(serde_json::from_str::<crate::tasks::Task>(&state).unwrap().board, None);
        let file: crate::tasks::Task = serde_json::from_value(task.file_json()).unwrap();
        assert_eq!(file.board, Some(call.clone()));
        let mut answers = Call { phase: Phase::Answer, ..call.clone() };
        answers.restored(|_| true);
        assert_eq!(answers.phase, Phase::Paused, "a mediator cut by the quit does not go on by itself");
        let mut over = Call { phase: Phase::Over, answered: true, ..call.clone() };
        over = serde_json::from_value(serde_json::to_value(&over).unwrap()).unwrap();
        over.restored(|_| true);
        assert!(over.answered, "a quit does not take its answer");
        call.restored(|id| id == 2);
        assert_eq!((call.phase, call.members[1].task), (Phase::Paused, None));
        assert_eq!((&call.members[0].seat, call.members[1].settled()), (&Seat::Through, true));
    }
}
