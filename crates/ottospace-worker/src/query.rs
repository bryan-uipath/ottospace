//! What a job's agent asks of its main (`docs/ai/remote-workers/plan.md` §14), until it is answered: which machines
//! there are, a task to file, or a note on this one to keep. The main decides; nothing is asked twice.

use std::collections::BTreeMap;

use ottospace_agents::attach::Call;
use ottospace_core::memory;
use ottospace_core::tasks::MAX_PROMPT;
use ottospace_link::Key;
use ottospace_link::msg::{self, JobId};

/// How long a main may take: past it the call fails, for the agent to go on.
const WITHIN_MS: u64 = 60_000;
/// The most of a job waiting at once.
const MOST: usize = 8;

type Of = (Key, JobId);

struct Asked {
    of: Of,
    call: Call,
    /// The connection it went on: no other answers it.
    link: u64,
    at: u64,
    /// What the agent is told of it when no answer came: it may be done.
    maybe: &'static str,
}

#[derive(Default)]
pub(crate) struct Queries {
    waiting: BTreeMap<u64, Asked>,
    count: u64,
}

impl Queries {
    /// `of`'s agent asked `query`: its number, or why it does not go. `link`: the main's connection, if it answers any.
    pub(crate) fn asked(
        &mut self,
        of: Of,
        query: &msg::Query,
        call: Call,
        link: Option<u64>,
        at: u64,
    ) -> Result<u64, String> {
        let link = link.ok_or("the user's machine is not connected now. Try again later, or go on")?;
        // Bounded here for the link; the main has the exact rule.
        let long = |texts: [Option<&String>; 3]| {
            texts.into_iter().flatten().map(|text| text.chars().count()).sum::<usize>() > MAX_PROMPT
        };
        let maybe = match query {
            msg::Query::Machines => "",
            msg::Query::TaskNew { line, body, machine } => {
                if long([Some(line), body.as_ref(), machine.as_ref()]) {
                    return Err(format!("no task filed: longer than {MAX_PROMPT} characters"));
                }
                ". The task may be filed: do not file it again unasked"
            }
            msg::Query::Note { key, note } => {
                // As sent: `checked` counts it without its spaces.
                if long([Some(key), note.as_ref(), None]) {
                    return Err(format!("not saved: longer than {MAX_PROMPT} characters"));
                }
                memory::checked(Some(key), note.as_deref())?;
                ". It may be done all the same"
            }
        };
        if self.waiting.values().filter(|asked| asked.of == of).count() >= MOST {
            return Err("too many at once: wait for the others' answers".into());
        }
        self.count += 1;
        self.waiting.insert(self.count, Asked { of, call, link, at, maybe });
        Ok(self.count)
    }

    /// The main answered `n` of `of` on `link`: the call to answer, once.
    pub(crate) fn answered(&mut self, of: &Of, n: u64, link: u64) -> Option<Call> {
        self.waiting.get(&n).filter(|asked| asked.of == *of && asked.link == link)?;
        self.waiting.remove(&n).map(|asked| asked.call)
    }

    /// Those no answer will come for, and why. `link`: a main's connection now.
    pub(crate) fn due(&mut self, now: u64, link: impl Fn(&Key) -> Option<u64>) -> Vec<(Of, Call, String)> {
        let mut due = Vec::new();
        self.waiting.retain(|_, asked| {
            let why = match link(&asked.of.0) == Some(asked.link) {
                true if now.saturating_sub(asked.at) <= WITHIN_MS => return true,
                true => "the user's machine did not answer",
                false => "the user's machine went away meanwhile",
            };
            due.push((asked.of.clone(), asked.call.clone(), format!("{why}{}", asked.maybe)));
            false
        });
        due
    }

    /// Those of a job that ended, or a main forgotten, are dropped.
    pub(crate) fn keep(&mut self, keeps: impl Fn(&Of) -> bool) {
        self.waiting.retain(|_, asked| keeps(&asked.of));
    }
}
