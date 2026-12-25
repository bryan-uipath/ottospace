//! The History section: the past agent sessions of the listed repositories and
//! their worktrees, as the shell last read them, newest first. Read-only (`docs/ai/history.md`).

use serde::Serialize;

use crate::sessions::{Found, kept};

/// Why only the user opens a past session: it takes the drawer from what they were doing.
pub const USERS_ALONE: &str = "only the user opens a past session";
/// The most sessions listed.
pub const MAX_HISTORY: usize = 500;
/// The most read: room for hidden ones, left out after (`Model::history_shown`).
pub const MAX_READ: usize = 600;

/// The section's list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    /// Sessions can be read (`sessions` not off): the section shows.
    pub on: bool,
    /// Cleaned as the poller's (`sessions::kept`), newest first.
    pub listed: Vec<Found>,
    /// A done task's session as go-to last looked at it: no list may have it.
    pub looked: Option<Found>,
    /// The session the drawer shows read-only (`Action::HistoryOpen`), by runner and id.
    pub open: Option<(String, String)>,
    /// A session's tokens as last tallied (`Action::HistoryUsage`), by runner and id.
    pub usage: Option<((String, String), Tokens)>,
}

/// A session's tokens, as the shell tallied its files (`ottospace_sessions::tally`). Model names
/// and skills' labels are drawn, never in the state (`Tokens::state`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tokens {
    /// By model, a sub-agent's apart (`sub`), as recorded.
    pub models: Vec<ModelTokens>,
    /// The context each main-loop request used (prompt and reply), oldest first.
    pub steps: Vec<u64>,
    /// Each compaction, as how many `steps` came before it.
    pub compactions: Vec<usize>,
    /// `Skill` calls by the skill's label, most first.
    pub skills: Vec<(String, u32)>,
    /// Tokens in the context now: after the last request, or the compaction after it.
    pub context: Option<u64>,
    /// The context window, when known (Claude's is an estimate).
    pub window: Option<u64>,
}

/// One model's tokens. `input` counts every prompt token: `cached` read from the cache,
/// `cache_write` written to it (None: not recorded, Codex).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelTokens {
    pub model: String,
    pub sub: bool,
    pub input: u64,
    pub cached: u64,
    pub cache_write: Option<u64>,
    pub output: u64,
}

impl ModelTokens {
    /// Prompt tokens neither read from nor written to the cache.
    pub fn fresh(&self) -> u64 {
        self.input.saturating_sub(self.cached).saturating_sub(self.cache_write.unwrap_or(0))
    }

    fn add(&mut self, other: &ModelTokens) {
        self.input = self.input.saturating_add(other.input);
        self.cached = self.cached.saturating_add(other.cached);
        self.output = self.output.saturating_add(other.output);
        if let Some(written) = other.cache_write {
            self.cache_write = Some(self.cache_write.unwrap_or(0).saturating_add(written));
        }
    }
}

fn line(m: &ModelTokens) -> String {
    let tokens = crate::working::tokens;
    let name = crate::sessions::short_model(&m.model).unwrap_or_else(|| m.model.clone());
    let who = if m.sub { format!("sub-agents · {name}") } else { name };
    let written = m.cache_write.map(|w| format!(" · {} cache write", tokens(w))).unwrap_or_default();
    let (fresh, cached, output) = (tokens(m.fresh()), tokens(m.cached), tokens(m.output));
    format!("{who} · {fresh} in · {cached} cache read{written} · {output} out")
}

/// What the state says of a session's tokens: numbers only.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TokensState {
    pub models: usize,
    pub sub_models: usize,
    pub fresh: u64,
    pub cached: u64,
    /// None: no model recorded it.
    pub cache_write: Option<u64>,
    pub output: u64,
    pub steps: usize,
    pub compactions: usize,
    pub skill_calls: u32,
    pub context: Option<u64>,
    pub window: Option<u64>,
}

impl Tokens {
    /// The sums of the main loop's models (`sub` false), or of the sub-agents'.
    pub fn sum(&self, sub: bool) -> ModelTokens {
        let mut sum = ModelTokens { sub, ..ModelTokens::default() };
        self.models.iter().filter(|m| m.sub == sub).for_each(|m| sum.add(m));
        sum
    }

    /// Each model's line as the strip says it, main loop's first: `opus-5.5 · 12k in · 1.2M cache
    /// read · 40k cache write · 900 out`; a sub-agent's starts `sub-agents · `. No cache write
    /// recorded: none said.
    pub fn lines(&self) -> Vec<String> {
        let (main, subs) = self.models.iter().partition::<Vec<_>, _>(|m| !m.sub);
        main.into_iter().chain(subs).map(line).collect()
    }

    /// The context of the main loop's requests as at most `n` bars, each 0 to 1 of the window
    /// (else of the most context used), a bucket's most; and the bars a compaction came before
    /// (`bars.len()`: after the last).
    pub fn bars(&self, n: usize) -> (Vec<f32>, Vec<usize>) {
        let (len, n) = (self.steps.len(), n.max(1));
        let most = self.steps.iter().copied().max().unwrap_or(0);
        let scale = self.window.unwrap_or(most).max(most).max(1) as f32;
        let bucket = |at: usize| at * n.min(len) / len.max(1);
        let mut bars = vec![0f32; n.min(len)];
        for (at, context) in self.steps.iter().enumerate() {
            let bar = &mut bars[bucket(at)];
            *bar = bar.max(*context as f32 / scale);
        }
        // A compaction after the last request: a mark after the last bar (`bars.len()`).
        let mut marks: Vec<usize> = self.compactions.iter().filter(|at| **at <= len).map(|at| bucket(*at)).collect();
        marks.dedup();
        (bars, marks)
    }

    /// The context line: `context 105k of 200k (estimated)`, or `context 105k`.
    pub fn context_line(&self, estimated: bool) -> Option<String> {
        let used = crate::working::tokens(self.context?);
        Some(match self.window {
            Some(window) if estimated => format!("context {used} of {} (estimated)", crate::working::tokens(window)),
            Some(window) => format!("context {used} of {}", crate::working::tokens(window)),
            None => format!("context {used}"),
        })
    }

    /// The skills line: `skills · review ×2 · ship`, or None with none.
    pub fn skills_line(&self) -> Option<String> {
        let each = self.skills.iter().map(|(name, n)| if *n > 1 { format!("{name} ×{n}") } else { name.clone() });
        let each: Vec<String> = each.collect();
        (!each.is_empty()).then(|| format!("skills · {}", each.join(" · ")))
    }

    pub fn state(&self) -> TokensState {
        let mut all = self.sum(false);
        all.add(&self.sum(true));
        TokensState {
            models: self.models.iter().filter(|m| !m.sub).count(),
            sub_models: self.models.iter().filter(|m| m.sub).count(),
            fresh: all.fresh(),
            cached: all.cached,
            cache_write: all.cache_write,
            output: all.output,
            steps: self.steps.len(),
            compactions: self.compactions.len(),
            skill_calls: self.skills.iter().map(|(_, n)| n).sum(),
            context: self.context,
            window: self.window,
        }
    }
}

/// A row as the state gives it: never a title, model or path.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    pub runner: String,
    /// When its file last changed (ms since 1970).
    pub last_activity: Option<u64>,
    /// It has a title to show; else the row names its repository.
    pub titled: bool,
}

impl History {
    /// A read: cleaned, newest first, at most `MAX_READ`.
    pub fn set(&mut self, on: bool, listed: Vec<Found>) {
        let mut listed = kept(listed);
        listed.sort_by_key(|s| std::cmp::Reverse(s.last_activity));
        listed.truncate(MAX_READ);
        (self.on, self.listed) = (on, listed);
    }

    /// The open session's tokens, once tallied.
    pub fn open_usage(&self) -> Option<&Tokens> {
        self.usage.as_ref().filter(|(key, _)| Some(key) == self.open.as_ref()).map(|(_, usage)| usage)
    }

    /// A listed session, or the one go-to looks at, by runner and id.
    pub fn find(&self, runner: &str, id: &str) -> Option<&Found> {
        self.listed.iter().chain(&self.looked).find(|s| s.runner == runner && s.id == id)
    }
}

impl Row {
    pub fn of(session: &Found) -> Self {
        Row { runner: session.runner.clone(), last_activity: session.last_activity, titled: session.title.is_some() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(id: &str, at: Option<u64>) -> Found {
        Found {
            runner: "claude".into(),
            id: id.into(),
            cwd: "/r/app".into(),
            repo: "/r/app".into(),
            started: None,
            last_activity: at,
            len: None,
            active: false,
            station: None,
            label: None,
            title: Some("fix\nthe zoom".into()),
            model: Some("claude-opus-4-7".into()),
            held: false,
            subagents: 0,
            sub_files: Vec::new(),
        }
    }

    #[test]
    fn a_read_is_cleaned_newest_first_once_each_and_capped() {
        let mut h = History::default();
        let bad = Found { runner: "vim".into(), ..found("x", Some(9)) };
        h.set(true, vec![found("a", Some(1)), found("b", None), found("c", Some(3)), found("a", Some(5)), bad]);
        let ids: Vec<&str> = h.listed.iter().map(|s| s.id.as_str()).collect();
        assert_eq!((h.on, ids), (true, vec!["c", "a", "b"]));
        // A title's first line, a model in short: as Elsewhere shows them.
        assert_eq!((h.listed[0].title.as_deref(), h.listed[0].model.as_deref()), (Some("fix"), Some("opus-4.7")));
        assert_eq!(Row::of(&h.listed[0]), Row { runner: "claude".into(), last_activity: Some(3), titled: true });
        h.set(true, (0..MAX_READ as u64 + 9).map(|n| found(&n.to_string(), Some(n))).collect());
        assert_eq!((h.listed.len(), h.listed[0].id.as_str()), (MAX_READ, "608"));
        h.set(false, Vec::new());
        assert_eq!(h, History::default());
    }

    #[test]
    fn list_mode_stays_on_its_session_when_a_read_reorders_the_rows() {
        use crate::list::ListRow;
        use crate::model::{Action, Model, Section};
        let mut m = Model::default();
        m.update(Action::SetHistory { on: true, listed: vec![found("a", Some(1)), found("b", Some(2))] });
        m.update(Action::ToggleSection { section: Section::History });
        m.list = Some(1);
        let past = |id: &str| ListRow::Past("claude".into(), id.into());
        assert_eq!(m.list_rows().get(1), Some(&past("a")));
        // C works: it goes first, and the cursor keeps A.
        m.update(Action::SetHistory {
            on: true,
            listed: vec![found("a", Some(1)), found("b", Some(2)), found("c", Some(3))],
        });
        assert_eq!(m.list.and_then(|at| m.list_rows().get(at).cloned()), Some(past("a")));
    }

    /// ↵ on a row: its transcript in the drawer from its file, read-only. Nothing starts or is
    /// read for a resume, and no Take over; Elsewhere's open of it after is its own again.
    #[test]
    fn a_rows_open_shows_its_session_read_only_and_starts_nothing() {
        use crate::layout::Axis;
        use crate::model::{Action, Effect, Model, Origin, Section};
        use crate::talk::Subject;
        use crate::transcript::{Event, Text};
        let mut m = Model::default();
        m.update(Action::SetHistory { on: true, listed: vec![found("a", Some(1))] });
        let subject = Subject::Session { runner: "claude".into(), id: "a".into() };
        m.update(Action::HistoryOpen { runner: "claude".into(), id: "x".into() });
        assert!(m.talk.is_none(), "not listed");
        m.update(Action::ToggleSection { section: Section::History });
        m.list = Some(0);
        let effects = m.update(Action::ListChoose { axis: Axis::Right });
        assert!(!effects.iter().any(|e| matches!(e, Effect::StartAgent { .. } | Effect::ReadSession { .. })));
        assert_eq!(m.talk.as_ref().map(|t| (&t.task, t.open, t.keys)), Some((&subject, true, false)));
        // Not read yet: no Resume, and ⌘↵'s start starts nothing.
        assert!(m.talk_resumes().is_none());
        assert!(m.update(Action::TalkStart).iter().all(|e| !matches!(e, Effect::StartAgent { .. })));
        assert_eq!(m.session_title("claude", "a"), "fix");
        assert_eq!(m.watch_target().map(|(s, .., cwd)| (s, cwd)), Some((subject.clone(), "/r/app".into())));
        let said = Event::UserText { text: Text::new("made-up"), images: Vec::new() };
        let events = vec![Event::WatchFromStart, said, Event::CaughtUp];
        m.update(Action::AgentEvents { task: subject.clone(), events, at: 1 }.sent_by(Origin::System));
        let t = &m.chat(&subject).expect("its transcript").transcript;
        assert!(t.watched && !t.past && !t.live && t.items().len() == 1, "{t:?}");
        assert!(m.composer_button().is_none() && !m.take_over_ready(&subject) && m.shown_draft_chat().is_none());
        // Elsewhere's open of the same session: no longer History's look.
        m.update(Action::SessionOpen { runner: "claude".into(), id: "a".into() });
        assert!(!m.history_inspects(&subject));
    }

    /// A tally is kept only for the session History shows; its state is numbers only.
    #[test]
    fn a_tally_is_kept_for_the_shown_session_and_its_state_is_numbers() {
        use crate::model::{Action, Model, Origin};
        let mut m = Model::default();
        m.update(Action::SetHistory { on: true, listed: vec![found("a", Some(1)), found("b", Some(2))] });
        m.update(Action::HistoryOpen { runner: "claude".into(), id: "a".into() });
        let model = |sub, cache_write| ModelTokens {
            model: "claude-opus-5-5".into(),
            sub,
            input: 1_000,
            cached: 600,
            cache_write,
            output: 50,
        };
        let usage = Tokens {
            models: vec![model(false, Some(300)), model(true, None)],
            steps: vec![700, 1_050],
            compactions: vec![1],
            // Compacted after: the context now is what the compaction left.
            context: Some(400),
            skills: vec![("review".into(), 2), ("ship".into(), 1)],
            window: Some(200_000),
        };
        let tally = |id: &str| Action::HistoryUsage { runner: "claude".into(), id: id.into(), usage: usage.clone() };
        m.update(tally("b").sent_by(Origin::System));
        assert!(m.history.usage.is_none(), "not the one shown");
        m.update(tally("a").sent_by(Origin::System));
        assert_eq!(m.history_looked().map(|s| s.id.as_str()), Some("a"));
        let state = m.history.open_usage().expect("kept").state();
        let expected = TokensState {
            models: 1,
            sub_models: 1,
            fresh: 100 + 400,
            cached: 1_200,
            cache_write: Some(300),
            output: 100,
            steps: 2,
            compactions: 1,
            skill_calls: 3,
            context: Some(400),
            window: Some(200_000),
        };
        assert_eq!(state, expected);
        let json = serde_json::to_string(&state).unwrap();
        assert!(!json.contains("opus") && !json.contains("review"), "{json}");
        let usage = m.history.open_usage().expect("kept");
        assert_eq!(
            usage.lines(),
            [
                "opus-5.5 · 100 in · 600 cache read · 300 cache write · 50 out",
                "sub-agents · opus-5.5 · 400 in · 600 cache read · 50 out"
            ]
        );
        assert_eq!(usage.skills_line().as_deref(), Some("skills · review ×2 · ship"));
        assert_eq!(usage.context_line(true).as_deref(), Some("context 400 of 200k (estimated)"));
    }

    /// Many requests fold into at most so many bars, each a bucket's most of the window, and a
    /// compaction marks the bar it came before (after the last: `bars.len()`).
    #[test]
    fn requests_fold_into_bars_of_the_window() {
        let usage =
            Tokens { steps: vec![10, 50, 20, 100], compactions: vec![2, 4], window: Some(200), ..Tokens::default() };
        assert_eq!(usage.bars(8), (vec![0.05, 0.25, 0.1, 0.5], vec![2, 4]));
        assert_eq!(usage.bars(2), (vec![0.25, 0.5], vec![1, 2]));
        // No window: of the most used.
        let usage = Tokens { window: None, ..usage };
        assert_eq!(usage.bars(2).0, [0.5, 1.0]);
        assert_eq!(Tokens::default().bars(4), (Vec::new(), Vec::new()));
    }

    /// History's look at a session nothing holds: ended at its file's last change. One another
    /// process holds, or the look closed: not ended.
    #[test]
    fn a_looked_at_session_ends_at_its_files_last_change_while_nothing_holds_it() {
        use crate::activity::Ended;
        use crate::model::{Action, Model, Origin};
        use crate::talk::Subject;
        use crate::transcript::Event;
        let mut m = Model::default();
        // Opened, its file read: a watched transcript.
        let open = |m: &mut Model, id: &str| {
            m.update(Action::HistoryOpen { runner: "claude".into(), id: id.into() });
            let task = Subject::Session { runner: "claude".into(), id: id.into() };
            let events = vec![Event::Text { text: crate::transcript::Text::new("made-up") }];
            m.update(Action::AgentEvents { task, events, at: 100 }.sent_by(Origin::System));
        };
        let held = Found { held: true, ..found("b", Some(9)) };
        m.update(Action::SetHistory {
            on: true,
            listed: vec![Found { started: Some(1), ..found("a", Some(5)) }, held],
        });
        let (a, b) = ["a", "b"].map(|id| Subject::Session { runner: "claude".into(), id: id.into() }).into();
        assert_eq!(m.watched_ended(&a), None, "not looked at");
        open(&mut m, "a");
        assert_eq!(m.watched_ended(&a), Some(Ended { started: Some(1), at: 5 }));
        open(&mut m, "b");
        assert_eq!((m.watched_ended(&a), m.watched_ended(&b)), (None, None), "another process holds it");
        // History's list read before a resume elsewhere: the sessions' newer read says it is held.
        open(&mut m, "a");
        let resumed = Found { held: true, ..found("a", Some(8)) };
        m.update(Action::SetSessions { found: vec![resumed], day: 0 });
        assert_eq!(m.watched_ended(&a), None, "held now");
    }

    /// An ended session's calls its file never closed end with it, once its file is read to its
    /// end: no spinner. Not before (a result may come in the next read), not past a record newer
    /// than the listing (resumed since), and not while another process holds it; once its holder
    /// lets go, they end then.
    #[test]
    fn an_ended_sessions_unclosed_calls_end_with_it() {
        use crate::model::{Action, Model, Origin};
        use crate::talk::Subject;
        use crate::transcript::{Call, Entry, Event};
        let mut m = Model::default();
        let listed = |held| vec![found("a", Some(5_000)), Found { held, ..found("b", Some(9_000)) }];
        m.update(Action::SetHistory { on: true, listed: listed(true) });
        let start = |id: &str| Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: "Bash".into(),
            station: crate::activity::Station::Shell,
            label: "cargo test".into(),
            detail: Default::default(),
            diff: None,
            gist: None,
        };
        let read = |m: &mut Model, id: &str, events: Vec<Event>| {
            let task = Subject::Session { runner: "claude".into(), id: id.into() };
            m.update(Action::AgentEvents { task: task.clone(), events, at: 100 }.sent_by(Origin::System));
            let t = &m.chat(&task).expect("read").transcript;
            let states = t.items().filter_map(|item| match item.entry {
                Entry::Tool { state, .. } => Some(state),
                _ => None,
            });
            states.collect::<Vec<_>>()
        };
        m.update(Action::HistoryOpen { runner: "claude".into(), id: "a".into() });
        assert_eq!(read(&mut m, "a", vec![Event::Recorded { at: 4_000 }, start("t")]), [Call::Running], "read in part");
        assert_eq!(read(&mut m, "a", vec![Event::CaughtUp]), [Call::Failed], "read whole: never finished");
        // Resumed since the listing: a newer record's call runs.
        assert_eq!(read(&mut m, "a", vec![Event::Recorded { at: 6_000 }, start("u")]), [Call::Failed, Call::Running]);
        // Held elsewhere: runs, until its holder lets go.
        m.update(Action::HistoryOpen { runner: "claude".into(), id: "b".into() });
        assert_eq!(read(&mut m, "b", vec![start("t"), Event::CaughtUp]), [Call::Running], "held");
        m.update(Action::SetHistory { on: true, listed: listed(false) });
        assert_eq!(read(&mut m, "b", Vec::new()), [Call::Failed], "let go");
    }

    /// A task's session, looked at from History: the look stays (a glance at a task's session
    /// otherwise gives way to the space's conversation).
    #[test]
    fn a_tasks_session_opened_from_history_stays_on_show() {
        use crate::model::{Action, Model};
        use crate::sessions::Link;
        use crate::talk::Subject;
        use crate::tasks::State;
        let mut m = Model::default();
        m.tasks.add("made-up".into(), 3, State::Running);
        m.tasks.list[0].session = Some(Link { runner: "claude".into(), id: "a".into(), state: None });
        m.update(Action::SetHistory { on: true, listed: vec![found("a", Some(1))] });
        m.update(Action::HistoryOpen { runner: "claude".into(), id: "a".into() });
        let subject = Subject::Session { runner: "claude".into(), id: "a".into() };
        assert!(m.history_inspects(&subject), "{:?}", m.talk);
        assert_eq!(m.watch_target().map(|(s, ..)| s), Some(subject));
    }
}
