//! Short task names (`summarize.task_names`): a title too long for its row is named in a few words by
//! the summarizer, once; the row draws the name, its card the title. And under a task that needs
//! you with no card waiting, a line of what its agent's last reply asks of you, once a reply.
//! With `task_summaries`, that one call is a brief instead (`summary`, `docs/ai/task-summaries.md`):
//! where it is, what is next, its links; its `needs_you` is the line.

use std::hash::{DefaultHasher, Hash, Hasher};

use super::{Action, Effect, Model};
use crate::talk::Subject;
use crate::tasks::{self, Group, Heading, TaskId};
use crate::transcript::{Entry, View};

/// The most of a reply sent to the summarizer: its end, where an agent asks.
pub(crate) const REPLY_MOST: usize = 4000;
/// The most messages a brief reads: three exchanges.
const BRIEF_TURNS: usize = 6;
/// The most bytes of messages a brief reads.
const BRIEF_MOST: usize = 12_000;
/// The most characters of a title a brief reads, as a name's (`summarize::input`).
const TITLE_MOST: usize = 2000;

impl Model {
    /// Each task on show whose title is too long for its row, not yet asked for this run: what
    /// needs you, runs, waits, or was done today (an older done task is not drawn). None while
    /// the setting is off.
    pub(super) fn names_wanted(&self) -> impl Iterator<Item = (TaskId, String)> {
        let on = self.briefing.names;
        let places = if on { self.task_places() } else { Vec::new() };
        let wanted = places.into_iter().filter(|place| place.heading != Heading::Done && place.task.needs_name());
        let wanted: Vec<(TaskId, String)> = wanted
            .filter(|place| !self.naming.contains(&place.task.id))
            .map(|place| (place.task.id, place.task.title.clone()))
            .collect();
        wanted.into_iter()
    }

    /// On a tick, which every path carries out (`due` asks for one), asks once a run for each
    /// wanted name. The setting off: what was asked and not answered may be asked again.
    pub(super) fn settle_names(&mut self, ticked: bool, effects: &mut Vec<Effect>) {
        if !self.briefing.names {
            let tasks = &self.tasks;
            self.naming.retain(|id| tasks.get(*id).is_some_and(|task| task.name.is_some()));
            return;
        }
        // A refused briefer: nothing asked, so a fixed file asks at the next tick.
        if !ticked || self.briefer().is_err() {
            return;
        }
        for (id, title) in self.names_wanted().collect::<Vec<_>>() {
            self.naming.push(id);
            effects.push(Effect::NameTask { id, title });
        }
    }

    /// The summarizer's answer for task `id`: its name, if the answer reads as one. A failed or
    /// unreadable one leaves the title: it is not asked again this run.
    pub(super) fn task_named(&mut self, id: TaskId, answer: Result<String, String>) {
        let name = answer.ok().as_deref().and_then(|a| tasks::line_from(a, tasks::NAME_MOST));
        if let Some(task) =
            self.tasks.list.iter_mut().find(|task| task.id == id && task.name.is_none() && !task.renamed)
        {
            task.name = name;
        }
    }
}

impl Model {
    /// A task's conversation's last reply, when the task needs you for it: no turn runs, no card
    /// waits (a card has its own line), nothing was said after it, and its transcript is drawn (a
    /// terminal's is not kept up). Its key (its item and words: a rebuilt chat numbers items again)
    /// and its words.
    pub(super) fn last_reply(&self, id: TaskId) -> Option<(u64, &str)> {
        // A call's ask is no word of its own agent's.
        let needs = self.tasks.get(id).is_some_and(|t| t.call.is_none() && t.group() == Some(Group::NeedsYou));
        let subject = Subject::Task(id);
        let native = needs && self.talk_view(&subject) == View::Native;
        let transcript = &self.chat(&subject).filter(|_| native)?.transcript;
        if transcript.busy() {
            return None;
        }
        let said = |entry: &Entry| matches!(entry, Entry::Assistant { .. } | Entry::User { .. } | Entry::Peer { .. });
        let last = transcript.items().rev().find(|item| said(&item.entry));
        let Entry::Assistant { text, streaming: false } = &last?.entry else { return None };
        let mut key = DefaultHasher::new();
        (last?.id, text.text()).hash(&mut key);
        Some((key.finish(), text.text()))
    }

    /// Each reply a needs line is wanted for, not yet asked this run: task, key, its end.
    pub(super) fn needs_wanted(&self) -> impl Iterator<Item = (TaskId, u64, String)> {
        let ids: Vec<TaskId> = match self.needs_on() {
            true => self
                .tasks
                .list
                .iter()
                .filter(|task| task.group() == Some(Group::NeedsYou))
                .map(|task| task.id)
                .collect(),
            false => Vec::new(),
        };
        let wanted: Vec<(TaskId, u64, String)> = ids
            .into_iter()
            .filter_map(|id| self.last_reply(id).map(|(item, text)| (id, item, text)))
            .filter(|(id, item, _)| !self.needs_asked.contains(&(*id, *item)))
            .map(|(id, item, text)| (id, item, tail(text, REPLY_MOST).to_string()))
            .collect();
        wanted.into_iter()
    }

    /// Whether a needs line is wanted: by `task_names`, or as a brief's (`task_summaries`).
    fn needs_on(&self) -> bool {
        self.briefing.names || self.briefing.briefs
    }

    /// On a tick, as `settle_names`: asks once a reply, for a brief with `task_summaries`, else a
    /// line. A setting off: what it made and asked is forgotten.
    pub(super) fn settle_needs(&mut self, ticked: bool, effects: &mut Vec<Effect>) {
        if !self.briefing.briefs {
            // A brief asked and not answered: its reply may be asked for a line instead.
            let (asked, briefs) = (std::mem::take(&mut self.brief_urls), std::mem::take(&mut self.briefs));
            (self.briefs_folded, self.briefs_before) = (Vec::new(), Vec::new());
            let open = |at: &(TaskId, u64)| {
                let read = briefs.iter().any(|(t, i, brief)| (*t, *i) == *at && brief.is_some());
                asked.iter().any(|(t, i, _)| (*t, *i) == *at) && !read
            };
            self.needs_asked.retain(|at| !open(at));
        } else {
            // A reply asked for a line only, before the setting was on: asked again, for a brief.
            let briefed = &self.brief_urls;
            self.needs_asked.retain(|at| briefed.iter().any(|(t, i, _)| (*t, *i) == *at));
        }
        if !self.needs_on() {
            (self.needs_asked, self.needs_lines) = (Vec::new(), Vec::new());
            return;
        }
        if !ticked || self.briefer().is_err() {
            return;
        }
        for (id, item, reply) in self.needs_wanted().collect::<Vec<_>>() {
            self.needs_asked.push((id, item));
            if !self.briefing.briefs {
                effects.push(Effect::SummarizeNeeds { id, item, reply });
                continue;
            }
            let (input, urls) = self.brief_input(id);
            // A newer reply's brief replaces the older's, kept meanwhile as stale (`brief_stale`).
            self.brief_urls.retain(|(task, _, _)| *task != id);
            let read = self.brief_read.iter().find(|(task, _)| *task == id).map(|(_, at)| *at);
            let old = self.briefs.iter().find_map(|(task, _, brief)| brief.clone().filter(|_| *task == id));
            if let (Some(old), Some(read)) = (old, read) {
                self.briefs_before.retain(|(task, _, _)| *task != id);
                self.briefs_before.push((id, read, old));
            }
            self.briefs.retain(|(task, _, _)| *task != id);
            self.brief_urls.push((id, item, urls));
            let suggest = self.briefing.suggest;
            effects.push(Effect::SummarizeTask { id, item, input, suggest });
            // The turn's end: its shelf checked against what the turn left.
            if self.evidence.of(id).next().is_some() {
                self.evidence_check(id, effects);
            }
        }
    }

    /// Task `id`'s messages, newest first: the user's, other agents' to it, and its finished replies.
    pub(super) fn exchanges(&self, id: TaskId) -> impl Iterator<Item = (&'static str, &str)> {
        let items = self.chat(&Subject::Task(id)).map(|chat| chat.transcript.items().rev());
        items.into_iter().flatten().filter_map(|item| match &item.entry {
            // Another agent's message is never the user's words (`session_send`).
            Entry::User { text, .. } if crate::drafts::from_agent(text.text()) => Some(("other-agent", text.text())),
            Entry::Peer { text, .. } => Some(("other-agent", text.text())),
            Entry::User { text, .. } => Some(("user", text.text())),
            Entry::Assistant { text, streaming: false } => Some(("agent", text.text())),
            _ => None,
        })
    }

    /// What a brief of task `id` reads, each part fenced as data (`summary::fence`): its title
    /// (cut to `TITLE_MOST`), its last exchanges (at most `BRIEF_TURNS` messages, `BRIEF_MOST`
    /// bytes in all once escaped, the newest kept), and its checkout's pull request. And the URLs
    /// those parts hold, read before escaping: the links its answer may keep.
    pub(super) fn brief_input(&self, id: TaskId) -> (String, Vec<String>) {
        let title = self.tasks.get(id).map(|task| task.title.as_str()).unwrap_or_default();
        let title = title.char_indices().nth(TITLE_MOST).map_or(title, |(at, _)| &title[..at]);
        let mut parts: Vec<(&str, &str)> = Vec::new();
        let mut room = BRIEF_MOST;
        for (tag, text) in self.exchanges(id) {
            let kept = tail_escaped(text, REPLY_MOST.min(room));
            room -= escaped_len(kept);
            parts.push((tag, kept));
            if parts.len() == BRIEF_TURNS || room == 0 {
                break;
            }
        }
        parts.push(("title", title));
        parts.reverse();
        let pr = self.task_worktree(id).and_then(|path| self.checkout_pr(path)).and_then(|pr| pr.url.as_deref());
        parts.extend(pr.map(|url| ("pr", url)));
        let input: String = parts.iter().map(|(tag, text)| crate::summary::fence(tag, text)).collect();
        let urls = parts.iter().flat_map(|(_, text)| crate::summary::urls(text)).collect();
        (format!("<task>\n{input}</task>\n"), urls)
    }

    /// The summarizer's brief for reply `item` of task `id`, if it reads as one
    /// (`Summary::parse`: its links only those its input held, on GitHub or `summarize.hosts`). Its
    /// `needs_you` is the task's needs line.
    pub(super) fn task_summarized(&mut self, id: TaskId, item: u64, answer: Result<String, String>) {
        let hosts = &self.brief_hosts;
        let seen = self.brief_urls.iter().find(|(task, at, _)| (*task, *at) == (id, item)).map(|(_, _, urls)| urls);
        let Some(seen) = seen else { return };
        let Ok(mut brief) = answer.and_then(|answer| crate::summary::Summary::parse(&answer, seen, hosts)) else {
            // Failed: its row says none will come, unless a brief of that reply came before.
            if !self.briefs.iter().any(|(task, at, _)| (*task, *at) == (id, item)) {
                self.briefs.push((id, item, None));
            }
            return;
        };
        // Not asked for with the setting off: dropped if it came.
        if !self.briefing.suggest {
            brief = brief.unsuggested();
        }
        let line = brief.needs_you.as_deref().and_then(tasks::needs_from);
        self.needs_lines.retain(|(task, _, _)| *task != id);
        self.needs_lines.extend(line.map(|line| (id, item, line)));
        self.briefs.retain(|(task, _, _)| *task != id);
        self.briefs.push((id, item, Some(brief)));
        // A new brief comes open, even one the user folded before: it is what they come back to.
        self.briefs_folded.retain(|folded| *folded != id);
        self.old_proof_open.retain(|open| *open != id);
        self.briefs_before.retain(|(task, _, _)| *task != id);
        self.brief_read.retain(|(task, _)| *task != id);
        self.brief_read.push((id, self.now));
    }

    /// Task `id`'s brief, while it needs you for the reply that brief read. Model text: drawn
    /// only, never in the state.
    pub fn brief(&self, id: TaskId) -> Option<&crate::summary::Summary> {
        match self.brief_row(id)? {
            crate::summary::Row::Ready(brief) => Some(brief),
            _ => None,
        }
    }

    /// Whether task `id`'s summary row is open: unless the user folded it (while it has a brief,
    /// or the previous reply's while the next is on its way: `brief_stale`).
    pub fn brief_open(&self, id: TaskId) -> bool {
        !self.briefs_folded.contains(&id) && (self.brief(id).is_some() || self.brief_stale(id).is_some())
    }

    /// Artifact `n`'s link in task `id`'s brief, if its host is still allowed (`summary::on_hosts`).
    pub fn brief_link(&self, id: TaskId, n: usize) -> Option<String> {
        self.brief_links(id).into_iter().nth(n).flatten()
    }

    /// Each artifact's link in task `id`'s brief, `None` where it has none or its host is no
    /// longer allowed: what is drawn, opened and copied as a link. A bare `#N` with none links to
    /// the task's GitHub repository (`summary::repo_link`): its branch's pull request's (a fork's
    /// numbers are upstream's), else where it pushes.
    pub fn brief_links(&self, id: TaskId) -> Vec<Option<String>> {
        let Some(brief) = self.brief(id) else { return Vec::new() };
        let allowed = |url: &&str| crate::summary::on_hosts(url, &self.brief_hosts);
        let branch = self.task_worktree(id).and_then(|path| self.checkout_branch(path));
        let prs = branch.and_then(|branch| branch.prs.as_deref()).unwrap_or_default();
        let slug =
            prs.iter().find_map(crate::prs::Pr::base_slug).or_else(|| branch.and_then(|branch| branch.slug.clone()));
        let link = |artifact: &crate::summary::Artifact| match artifact.url.as_deref() {
            Some(url) => Some(url).filter(allowed).map(str::to_string),
            None => match slug.as_deref() {
                Some(slug) => crate::summary::repo_link(artifact, slug),
                // No repository at all (a routine's folder): not one whose read is pending.
                None if self.task_worktree(id).is_none() => self.known_pr(artifact),
                None => None,
            },
        };
        brief.artifacts.iter().map(link).collect()
    }

    /// A bare `#N` pull request of a task with no repository (a routine's folder): the one pull
    /// request of that number gh read in the listed repositories. Two or none: no link.
    fn known_pr<'a>(&'a self, artifact: &crate::summary::Artifact) -> Option<String> {
        let digits = artifact.label.strip_prefix('#')?;
        let bare = !digits.is_empty() && !digits.starts_with('0') && digits.bytes().all(|b| b.is_ascii_digit());
        if artifact.kind != crate::summary::Kind::Pr || !bare {
            return None;
        }
        let number: u32 = digits.parse().ok()?;
        let read = |branch: &'a crate::prs::Branch| branch.prs.as_deref().unwrap_or_default();
        // Only repositories listed now: an unlisted one's read is kept until its next.
        let listed = |repo: &&String| self.repos.iter().any(|listed| listed.path == **repo);
        let mut urls: Vec<&str> = (self.prs.iter())
            .filter(|(repo, ..)| listed(&repo))
            .flat_map(|(_, open, branches)| open.iter().chain(branches.iter().flat_map(read)))
            .filter(|pr| pr.number == number)
            .filter_map(crate::prs::Pr::link)
            .filter(|url| url.rsplit('/').next() == Some(digits))
            .collect();
        urls.sort_unstable();
        urls.dedup();
        match urls[..] {
            [url] => Some(url.to_string()),
            _ => None,
        }
    }

    /// The user's `act` on task `id`'s summary row.
    pub(super) fn brief_act(&mut self, id: TaskId, act: crate::summary::Act, effects: &mut Vec<Effect>) {
        use crate::summary::{Act, Row};
        // The shelf's own: drawn with the brief, its piece opens while on it, an older code's too.
        if let Act::Proof(n) = act {
            if self.evidence.statuses(id).is_some_and(|pieces| crate::evidence::on_brief(&pieces, n)) {
                effects.push(Effect::OpenEvidence { task: id, n });
            }
            return;
        }
        if act == Act::OldProof {
            match self.old_proof_open.iter().position(|open| *open == id) {
                Some(at) => drop(self.old_proof_open.remove(at)),
                None if self
                    .evidence
                    .statuses(id)
                    .is_some_and(|pieces| !crate::evidence::stale(&pieces).is_empty()) =>
                {
                    self.old_proof_open.push(id)
                }
                None => {}
            }
            return;
        }
        let Some(row) = self.brief_row(id) else { return };
        match act {
            Act::Toggle if self.briefs_folded.contains(&id) => self.briefs_folded.retain(|folded| *folded != id),
            // The previous reply's too, while the next's is on its way.
            Act::Toggle if matches!(row, Row::Ready(_)) || self.brief_stale(id).is_some() => {
                self.briefs_folded.push(id)
            }
            Act::Toggle => {}
            // Asked again at the next tick, as at the reply (one at a time: none while one is on its way).
            Act::Refresh if !matches!(row, Row::Pending) => {
                let Some((item, _)) = self.last_reply(id) else { return };
                self.needs_asked.retain(|at| *at != (id, item));
                self.briefs.retain(|(task, _, _)| *task != id);
            }
            Act::Refresh => {}
            Act::Copy => {
                let Row::Ready(brief) = row else { return };
                let mut brief = brief.clone();
                for (artifact, link) in brief.artifacts.iter_mut().zip(self.brief_links(id)) {
                    artifact.url = link;
                }
                let title = self.tasks.get(id).map(|task| task.title.as_str()).unwrap_or_default();
                effects.push(Effect::CopyText { text: brief.markdown(title) });
            }
            Act::Open { n, browser } => {
                if let Some(url) = self.brief_link(id, n) {
                    self.link_open(url, None, browser, crate::Axis::Right, effects);
                }
            }
            Act::Take(which) => self.suggestion_take(id, which),
            Act::Proof(_) | Act::OldProof => {}
        }
    }

    /// What task `id`'s brief suggests the user answer (`suggested_reply`), while its composer is
    /// the one on show, empty and free to write in, and no answer of theirs is queued. Model text:
    /// drawn only, never in the state.
    pub fn suggestion(&self, id: TaskId) -> Option<crate::summary::Suggestion<'_>> {
        if !self.briefing.suggest {
            return None;
        }
        let chat = self.shown_draft_chat().filter(|chat| chat.subject == Subject::Task(id))?;
        let btw = chat.btw.as_ref().is_some_and(|btw| btw.keys);
        let free = chat.transcript.cards.is_empty() && !chat.deny && !btw && !self.edits(&chat.subject);
        let empty = chat.draft.text().is_empty() && chat.images.is_empty() && chat.queued.is_none();
        // Theirs only: another task's message in the queue does not answer it.
        let answered = self.queue_of(&chat.subject).iter().any(|queued| queued.draft.is_none());
        self.brief(id).filter(|_| free && empty && !answered)?.suggestion()
    }

    /// The suggestion's key in the shown composer, if one shows: ⇥ takes the free reply, ⌥1–3 a
    /// choice. Else `None`: the key does what it did.
    pub fn suggestion_key(&self, key: &str, mods: crate::keys::Mods) -> Option<Action> {
        use crate::summary::{Act, Suggestion};
        let tab = key == "tab" && mods == crate::keys::Mods::default();
        let alt = crate::keys::Mods { alt: true, ..Default::default() };
        let digit = key.parse::<usize>().ok().filter(|n| key.len() == 1 && *n > 0 && mods == alt);
        // Any other key: no brief looked up.
        if !tab && digit.is_none() {
            return None;
        }
        let id = self.shown_draft_chat()?.subject.task()?;
        let take = |which| Some(Action::Brief { id, does: Act::Take(which) });
        match self.suggestion(id)? {
            Suggestion::Reply(_) if tab => take(None),
            Suggestion::Choices(choices, _) => digit.filter(|n| *n <= choices.len()).and_then(|n| take(Some(n - 1))),
            Suggestion::Reply(_) => None,
        }
    }

    /// The user's ⇥, ⌥1–3 or click: the suggestion into the empty composer, never sent. Its words
    /// are the model's: the draft keeps them out of the state (`Chat::untrusted`).
    fn suggestion_take(&mut self, id: TaskId, which: Option<usize>) {
        use crate::summary::Suggestion;
        let text = match (self.suggestion(id), which) {
            (Some(Suggestion::Reply(text)), None) => text.to_string(),
            (Some(Suggestion::Choices(choices, _)), Some(n)) => {
                let Some(text) = choices.get(n) else { return };
                text.clone()
            }
            _ => return,
        };
        let Some(chat) = self.chat_mut(&Subject::Task(id)) else { return };
        chat.draft.apply(crate::edit::Edit::Paste(text));
        chat.untrusted = true;
    }

    /// Task `id`'s brief of an earlier reply while the latest's is on its way, and how long ago it
    /// was read (ms): what the readout shows dim, "previous turn". Model text: drawn only.
    pub fn brief_stale(&self, id: TaskId) -> Option<(&crate::summary::Summary, u64)> {
        if !matches!(self.brief_row(id)?, crate::summary::Row::Pending) {
            return None;
        }
        let (_, read, brief) = self.briefs_before.iter().find(|(task, _, _)| *task == id)?;
        Some((brief, self.now.saturating_sub(*read)))
    }

    /// The row at the foot of task `id`'s chat (`task_summaries`), while it needs you for a
    /// reply: its brief, one on its way, or none coming. `None`: no row.
    pub fn brief_row(&self, id: TaskId) -> Option<crate::summary::Row<'_>> {
        if !self.briefing.briefs {
            return None;
        }
        let (item, _) = self.last_reply(id)?;
        let kept = self.briefs.iter().find(|(task, at, _)| (*task, *at) == (id, item));
        Some(match kept {
            None => crate::summary::Row::Pending,
            Some((_, _, Some(brief))) => crate::summary::Row::Ready(brief),
            Some((_, _, None)) => crate::summary::Row::Failed,
        })
    }

    /// The summarizer's line for reply `item` of task `id`, if it reads as one.
    pub(super) fn task_needs(&mut self, id: TaskId, item: u64, answer: Result<String, String>) {
        let Some(line) = answer.ok().as_deref().and_then(|a| tasks::needs_from(a)) else { return };
        self.needs_lines.retain(|(task, _, _)| *task != id);
        self.needs_lines.push((id, item, line));
    }

    /// What task `id` needs, in one line, while it needs you for the reply that line read.
    /// The agent's words, summarized: drawn only, never in the state.
    pub fn needs_line(&self, id: TaskId) -> Option<&str> {
        let (item, _) = self.last_reply(id)?;
        self.needs_lines.iter().find(|(task, at, _)| (*task, *at) == (id, item)).map(|(_, _, line)| line.as_str())
    }
}

/// The last `most` bytes of `text`, cut at a character.
/// `text`'s bytes once `summary::fence` escapes it.
fn escaped_len(text: &str) -> usize {
    text.chars()
        .map(|c| match c {
            '&' => 5,
            '<' | '>' => 4,
            c => c.len_utf8(),
        })
        .sum()
}

/// The end of `text` that takes at most `most` bytes once escaped.
fn tail_escaped(text: &str, most: usize) -> &str {
    let mut used = 0;
    let mut at = text.len();
    for (i, c) in text.char_indices().rev() {
        used += escaped_len(&text[i..i + c.len_utf8()]);
        if used > most {
            break;
        }
        at = i;
    }
    &text[at..]
}

fn tail(text: &str, most: usize) -> &str {
    let mut at = text.len().saturating_sub(most);
    while !text.is_char_boundary(at) {
        at += 1;
    }
    &text[at..]
}

#[cfg(test)]
pub(in crate::model) mod tests {
    use crate::agents::Saved;
    use crate::model::{Action, Effect, Model, Origin};
    use crate::tasks::{Assign, State};

    const LONG: &str = "hi, can you help me investigate why the snooze button loses focus";

    fn add(m: &mut Model, title: &str, state: State) -> Vec<Effect> {
        m.update(Action::TaskAdd { title: title.into(), priority: 3, state, tab: None, assign: Assign::default() })
    }

    fn asked(effects: &[Effect]) -> Vec<u32> {
        effects.iter().filter_map(|e| if let Effect::NameTask { id, .. } = e { Some(*id) } else { None }).collect()
    }

    fn named(m: &mut Model, id: u32, answer: Result<String, String>) {
        m.update(Action::TaskNamed { id, answer }.sent_by(Origin::System));
    }

    fn tick(m: &mut Model) -> Vec<u32> {
        asked(&m.update(Action::Tick { now: 5 }))
    }

    #[test]
    fn the_briefers_file_picks_its_model_over_the_setting_and_a_refused_one_asks_nothing() {
        let model = |m: &Model| m.briefer().ok().map(|one| one.model);
        let mut m = Model::default();
        let text = r#"{"summarize": {"model": "sonnet"}}"#.into();
        m.update(Action::SettingsRead { text, written: false }.sent_by(Origin::System));
        assert_eq!(model(&m), Some("sonnet".into()));
        let briefer = |runner: &str, model: &str| Saved::new("briefer".into(), Some(runner), Some(model), "");
        let set = |m: &mut Model, saved| {
            m.update(Action::SetSavedAgents { saved: vec![saved], dir: None }.sent_by(Origin::System))
        };
        set(&mut m, briefer("claude", "claude-opus-5-5"));
        assert_eq!(model(&m), Some("claude-opus-5-5".into()));
        // A runner that can read files: no title goes out, and none is marked asked.
        set(&mut m, briefer("codex", "gpt-6-luna"));
        add(&mut m, LONG, State::NeedsYou);
        assert!(tick(&mut m).is_empty());
        set(&mut m, briefer("claude", "haiku"));
        assert_eq!(tick(&mut m), [1]);
    }

    #[test]
    fn a_long_title_is_named_once_at_the_next_tick_and_its_row_draws_the_name() {
        let mut m = Model::default();
        // Asked only on a tick: every path carries a tick's effects out (a restore's at start too).
        assert!(asked(&add(&mut m, LONG, State::NeedsYou)).is_empty());
        assert!(m.due(5));
        let effects = m.update(Action::Tick { now: 5 });
        assert!(effects.contains(&Effect::NameTask { id: 1, title: LONG.into() }));
        // Asked: not again, answered or not, and no tick is due for it.
        assert!(!m.due(5) && tick(&mut m).is_empty());
        named(&mut m, 1, Ok("\"Snooze loses focus\".\n".into()));
        let task = m.tasks.get(1).unwrap();
        assert_eq!((task.row_title(), task.title.as_str()), ("Snooze loses focus", LONG));
        assert_eq!(m.card(1, 0).map(|card| card.title), Some(LONG.to_string()));
        // A second answer changes nothing.
        named(&mut m, 1, Ok("Other words".into()));
        assert_eq!(m.tasks.get(1).and_then(|t| t.name.clone()).as_deref(), Some("Snooze loses focus"));
    }

    #[test]
    fn a_short_title_an_old_done_task_and_a_setting_off_ask_for_none() {
        let mut m = Model::default();
        add(&mut m, "Fix login", State::NeedsYou);
        add(&mut m, LONG, State::Done);
        assert!(tick(&mut m).is_empty());
        summarize(&mut m, r#"{"task_names": false}"#);
        add(&mut m, LONG, State::Running);
        assert!(!m.due(5) && tick(&mut m).is_empty());
        // On again: the running one is asked for, the done one still not.
        summarize(&mut m, "{}");
        assert!(m.briefing.names);
        assert_eq!(tick(&mut m), [3]);
    }

    /// An opt-out holds: the retired flag's `false`, and one beside a wrong `summarize.hosts` at start.
    #[test]
    fn an_old_flags_opt_out_holds_and_a_wrong_sibling_turns_none_back_on() {
        use crate::settings::Briefing;
        assert!(!Briefing::of(r#"{"features": {"task_summaries": false}}"#).briefs);
        let both = r#"{"features": {"task_summaries": false}, "summarize": {"task_summaries": true}}"#;
        assert!(Briefing::of(both).briefs, "the setting wins");
        let mut m = Model::default();
        let text = r#"{"summarize": {"task_names": false, "hosts": ["not a host"]}}"#;
        m.update(Action::SettingsRead { text: text.into(), written: false }.sent_by(Origin::System));
        assert!(m.settings_line().is_some(), "the file is wrong");
        add(&mut m, LONG, State::NeedsYou);
        assert!(tick(&mut m).is_empty());
        assert!(m.briefing.briefs);
    }

    #[test]
    fn asked_then_off_and_on_again_is_asked_again() {
        let mut m = Model::default();
        add(&mut m, LONG, State::NeedsYou);
        assert_eq!(tick(&mut m), [1]);
        summarize(&mut m, r#"{"task_names": false}"#);
        // Its answer while off is dropped.
        named(&mut m, 1, Ok("Snooze loses focus".into()));
        summarize(&mut m, "{}");
        assert_eq!(tick(&mut m), [1]);
    }

    #[test]
    fn a_failed_long_or_empty_answer_keeps_the_title_and_a_client_names_none() {
        let mut m = Model::default();
        add(&mut m, LONG, State::NeedsYou);
        named(&mut m, 1, Err("timed out".into()));
        named(&mut m, 1, Ok("  \n".into()));
        named(&mut m, 1, Ok("x".repeat(41)));
        assert_eq!(m.tasks.get(1).map(|t| t.row_title()), Some(LONG));
        m.update(Action::TaskNamed { id: 1, answer: Ok("Forged".into()) }.sent_by(Origin::Socket));
        assert_eq!(m.tasks.get(1).and_then(|t| t.name.clone()), None);
    }

    fn said(m: &mut Model, id: u32, words: &str) {
        use crate::transcript::{Event, Outcome, Text};
        let events = vec![
            Event::TurnStarted,
            Event::Text { text: Text::new(words) },
            Event::TurnFinished { outcome: Outcome::Completed },
        ];
        let task = crate::talk::Subject::Task(id);
        m.update(Action::AgentEvents { task, events, at: 5 }.sent_by(Origin::System));
    }

    fn needs_asked(effects: &[Effect]) -> Vec<(u32, String)> {
        let asked = effects.iter().filter_map(|e| match e {
            Effect::SummarizeNeeds { id, reply, .. } => Some((*id, reply.clone())),
            _ => None,
        });
        asked.collect()
    }

    /// `summarize`'s settings as `settings.json` says them, e.g. `{"task_names": false}`.
    pub(in crate::model) fn summarize(m: &mut Model, keys: &str) {
        let text = format!(r#"{{"summarize": {keys}}}"#);
        m.update(Action::SettingsRead { text, written: false }.sent_by(Origin::System));
    }

    /// `task_names` alone: a line, no brief.
    fn lines_only(m: &mut Model) {
        summarize(m, r#"{"task_summaries": false}"#);
    }

    #[test]
    fn a_reply_that_needs_you_gets_one_line_until_the_next_reply() {
        let mut m = crate::model::chat::tests::two_live();
        lines_only(&mut m);
        let id = m.tasks.list[0].id;
        said(&mut m, id, "Done. Shall I merge #12, or keep the made-up flag?");
        assert_eq!(m.tasks.get(id).and_then(|t| t.group()), Some(crate::tasks::Group::NeedsYou));
        let effects = m.update(Action::Tick { now: 6 });
        let asked = needs_asked(&effects);
        assert!(asked.contains(&(id, "Done. Shall I merge #12, or keep the made-up flag?".into())), "{asked:?}");
        // Once a reply.
        assert!(needs_asked(&m.update(Action::Tick { now: 7 })).iter().all(|(task, _)| *task != id));
        let item = effects.iter().find_map(|e| match e {
            Effect::SummarizeNeeds { id: task, item, .. } if *task == id => Some(*item),
            _ => None,
        });
        let item = item.unwrap_or_default();
        m.update(
            Action::TaskNeeds { id, item, answer: Ok("Merge #12 or keep the flag?\n".into()) }.sent_by(Origin::System),
        );
        assert_eq!(m.needs_line(id), Some("Merge #12 or keep the flag?"));
        // Never in the state: the agent's words.
        assert!(!serde_json::to_string(&m).unwrap_or_default().contains("Merge #12"));
        // A newer reply: the old line goes, a new one is asked for.
        said(&mut m, id, "Merged. Anything else?");
        assert_eq!(m.needs_line(id), None);
        assert_eq!(needs_asked(&m.update(Action::Tick { now: 8 })).iter().filter(|(task, _)| *task == id).count(), 1);
    }

    #[test]
    fn a_running_task_or_a_setting_off_asks_for_no_line() {
        let mut m = crate::model::chat::tests::two_live();
        summarize(&mut m, r#"{"task_names": false, "task_summaries": false}"#);
        let id = m.tasks.list[0].id;
        said(&mut m, id, "Shall I merge?");
        assert!(needs_asked(&m.update(Action::Tick { now: 6 })).is_empty());
        lines_only(&mut m);
        m.update(Action::TaskSetState { id, state: State::Running }.sent_by(Origin::System));
        assert!(needs_asked(&m.update(Action::Tick { now: 7 })).iter().all(|(task, _)| *task != id));
    }

    #[test]
    fn a_line_goes_once_the_user_answers_elsewhere_or_the_conversation_shows_in_a_terminal() {
        use crate::transcript::{Event, Text, View};
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        said(&mut m, id, "Shall I merge?");
        let item = m.last_reply(id).map(|(item, _)| item).unwrap_or_default();
        m.update(Action::TaskNeeds { id, item, answer: Ok("Merge or not".into()) }.sent_by(Origin::System));
        assert_eq!(m.needs_line(id), Some("Merge or not"));
        // A long line is kept, cut at NEEDS_MOST with an ellipsis: the row cuts it shorter.
        let long = format!("Choose: {}", "rebase and fix comments ".repeat(20));
        m.update(Action::TaskNeeds { id, item, answer: Ok(long.clone()) }.sent_by(Origin::System));
        let kept = m.needs_line(id).unwrap_or_default();
        assert!(
            long.starts_with(kept.trim_end_matches('…')) && kept.chars().count() == crate::tasks::NEEDS_MOST + 1,
            "{kept}"
        );
        m.update(Action::TaskNeeds { id, item, answer: Ok("Merge or not".into()) }.sent_by(Origin::System));
        // Its terminal's transcript is not kept up: no line.
        m.restore_views(vec![(id, View::Terminal)]);
        assert_eq!(m.needs_line(id), None);
        m.restore_views(vec![(id, View::Native)]);
        // Answered in a terminal of the user's own: the reply needs nothing more.
        let events = vec![Event::UserText { text: Text::new("yes"), images: Vec::new() }];
        m.update(Action::AgentEvents { task: crate::talk::Subject::Task(id), events, at: 6 }.sent_by(Origin::System));
        assert_eq!(m.needs_line(id), None);
    }

    fn brief_asked(effects: &[Effect]) -> Vec<(u32, u64, String)> {
        let asked = effects.iter().filter_map(|e| match e {
            Effect::SummarizeTask { id, item, input, .. } => Some((*id, *item, input.clone())),
            _ => None,
        });
        asked.collect()
    }

    fn summarized(m: &mut Model, id: u32, item: u64, answer: &str, hosts: &[&str], origin: Origin) {
        m.brief_hosts = hosts.iter().map(|host| host.to_string()).collect();
        m.update(Action::TaskSummarized { id, item, answer: Ok(answer.into()) }.sent_by(origin));
    }

    const PR: &str = "https://github.com/o/r/pull/12";
    const JIRA: &str = "https://made-up.atlassian.net/browse/APP-4";

    /// With `task_summaries`, the one call per reply is a brief: the title and the last exchanges
    /// fenced, escaped; its `needs_you` is the row's line, its links only those the input held.
    #[test]
    fn a_reply_that_needs_you_is_briefed_once_and_its_needs_is_the_line() {
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        said(&mut m, id, &format!("Opened {PR} for <b>APP-4</b> ({JIRA}). Merge?"));
        let asked = brief_asked(&m.update(Action::Tick { now: 6 }));
        let Some((_, item, input)) = asked.into_iter().find(|(task, _, _)| *task == id) else { panic!("not asked") };
        assert!(input.starts_with("<task>\n<title>") && input.contains("<agent>Opened "), "{input}");
        assert!(input.contains("&lt;b&gt;APP-4&lt;/b&gt;") && !input.contains("<b>"), "{input}");
        assert!(needs_asked(&m.update(Action::Tick { now: 7 })).is_empty(), "no line asked as well");
        assert!(brief_asked(&m.update(Action::Tick { now: 7 })).is_empty(), "once a reply");
        let answer = format!(
            r##"{{"status":"PR open","next":"Merge","needs_you":"Approve the merge","artifacts":[
            {{"kind":"pr","ref":"#99","url":"{PR}"}},{{"kind":"ticket","ref":"APP-4","url":"{JIRA}"}},
            {{"kind":"url","ref":"made up","url":"https://github.com/o/r/pull/13"}}]}}"##
        );
        // A client's brief is refused; the shell's is kept, its Jira link only with its host listed.
        summarized(&mut m, id, item, &answer, &[], Origin::Socket);
        assert_eq!(m.brief(id), None);
        summarized(&mut m, id, item, &answer, &[], Origin::System);
        let urls = |m: &Model| m.brief(id).map(|b| b.artifacts.iter().map(|a| a.url.clone()).collect::<Vec<_>>());
        assert_eq!(urls(&m), Some(vec![Some(PR.to_string()), None, None]));
        assert_eq!(m.brief(id).map(|b| b.artifacts[0].label.as_str()), Some("#12"));
        summarized(&mut m, id, item, &answer, &["made-up.atlassian.net"], Origin::System);
        assert_eq!(urls(&m), Some(vec![Some(PR.to_string()), Some(JIRA.to_string()), None]));
        assert_eq!(m.needs_line(id), Some("Approve the merge"));
        assert!(!serde_json::to_string(&m).unwrap_or_default().contains("Approve the merge"), "never in the state");
        // An answer that does not read keeps what was there; an old reply's is dropped.
        summarized(&mut m, id, item, "Sure! Here is a brief", &[], Origin::System);
        assert_eq!(m.needs_line(id), Some("Approve the merge"));
        said(&mut m, id, "Merged. Anything else?");
        assert_eq!((m.brief(id), m.needs_line(id)), (None, None));
        summarized(&mut m, id, item, &answer, &[], Origin::System);
        assert_eq!(m.brief(id), None);
        assert_eq!(brief_asked(&m.update(Action::Tick { now: 8 })).iter().filter(|(t, _, _)| *t == id).count(), 1);
        // The setting off forgets them; `task_names` alone asks for a line again.
        lines_only(&mut m);
        assert!(m.briefs.is_empty() && m.brief_urls.is_empty());
        // The brief of that reply was never answered: a line is asked for it.
        assert_eq!(needs_asked(&m.update(Action::Tick { now: 9 })).iter().filter(|(t, _)| *t == id).count(), 1);
    }

    /// The row at the chat's foot: on its way from the reply, then the brief, or none coming.
    #[test]
    fn a_briefs_row_waits_then_reads_or_says_none_will_come() {
        use crate::summary::Row;
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        assert_eq!(m.brief_row(id), None, "no reply waits");
        said(&mut m, id, "Done. Merge?");
        assert_eq!(m.brief_row(id), Some(Row::Pending), "before the tick asks, too");
        let (_, item, _) =
            brief_asked(&m.update(Action::Tick { now: 6 })).into_iter().find(|(t, _, _)| *t == id).unwrap();
        assert_eq!(m.brief_row(id), Some(Row::Pending));
        summarized(&mut m, id, item, "no JSON", &[], Origin::System);
        assert_eq!(m.brief_row(id), Some(Row::Failed));
        summarized(&mut m, id, item, r#"{"status":"Done","next":"Merge"}"#, &[], Origin::System);
        assert!(matches!(m.brief_row(id), Some(Row::Ready(brief)) if brief.status == "Done"));
        summarized(&mut m, id, item, "no JSON", &[], Origin::System);
        assert!(matches!(m.brief_row(id), Some(Row::Ready(_))), "a failure after keeps the brief");
        lines_only(&mut m);
        assert_eq!(m.brief_row(id), None, "the setting off");
    }

    /// A bare `#N` with no URL read links to the task's GitHub repository; none off GitHub.
    #[test]
    fn a_bare_number_in_a_brief_links_to_its_tasks_repository() {
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        let repo = crate::repos::Repo {
            name: "app".into(),
            path: "/code/app".into(),
            branch: Some("main".into()),
            worktrees: Vec::new(),
        };
        m.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
        m.tasks.list[0].worktree = Some("/code/app".into());
        said(&mut m, id, "Merged #1001. Start #1010?");
        let (_, item, _) =
            brief_asked(&m.update(Action::Tick { now: 6 })).into_iter().find(|(t, _, _)| *t == id).unwrap();
        let answer = r##"{"status":"Merged","next":"Start","artifacts":[{"kind":"pr","ref":"#1001"},
            {"kind":"issue","ref":"#1010"},{"kind":"ticket","ref":"APP-4"}]}"##;
        summarized(&mut m, id, item, answer, &[], Origin::System);
        assert_eq!(m.brief_links(id), [None, None, None], "the repository not read: not on GitHub");
        let branch = crate::prs::Branch {
            path: "/code/app".into(),
            name: "main".into(),
            slug: Some("o/app".into()),
            ..Default::default()
        };
        let set = Action::SetPrs { repo: "/code/app".into(), prs: Vec::new(), branches: vec![branch] };
        m.update(set.sent_by(Origin::System));
        let links = m.brief_links(id);
        let pr = Some("https://github.com/o/app/pull/1001".to_string());
        assert_eq!(links, [pr.clone(), Some("https://github.com/o/app/issues/1010".into()), None]);
        let opened = m.update(
            Action::Brief { id, does: crate::summary::Act::Open { n: 0, browser: true } }.sent_by(Origin::User),
        );
        assert_eq!(opened, [Effect::OpenWeb { url: pr.unwrap_or_default() }]);
        // Pushed to a fork: its pull request's repository numbers them.
        let upstream = crate::prs::Pr { url: Some("https://github.com/org/app/pull/7".into()), ..Default::default() };
        let fork = crate::prs::Branch {
            path: "/code/app".into(),
            name: "main".into(),
            slug: Some("me/app".into()),
            tracked: true,
            prs: Some(vec![upstream]),
            ..Default::default()
        };
        let set = Action::SetPrs { repo: "/code/app".into(), prs: Vec::new(), branches: vec![fork] };
        m.update(set.sent_by(Origin::System));
        assert_eq!(m.brief_links(id)[1].as_deref(), Some("https://github.com/org/app/issues/1010"));
    }

    /// A task with no repository (a routine's folder): a bare `#N` links to the one pull request of
    /// that number gh read; two of that number, or none: text.
    #[test]
    fn a_bare_number_in_a_brief_of_no_repository_links_to_the_one_known_pull_request() {
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        said(&mut m, id, "Rebased #1129 and #7.");
        let (_, item, _) =
            brief_asked(&m.update(Action::Tick { now: 6 })).into_iter().find(|(t, _, _)| *t == id).unwrap();
        let answer = r##"{"status":"Rebased","next":"Review","artifacts":[{"kind":"pr","ref":"#1129"},
            {"kind":"pr","ref":"#7"},{"kind":"issue","ref":"#1129"},{"kind":"pr","ref":"#+1129"}]}"##;
        summarized(&mut m, id, item, answer, &[], Origin::System);
        assert_eq!(m.brief_links(id), [None, None, None, None], "no pull request read");
        let pr = |url: &str, number| crate::prs::Pr { number, url: Some(url.into()), ..Default::default() };
        let ours = "https://github.com/o/app/pull/1129";
        let set = |repo: &str, prs| {
            let branch = crate::prs::Branch { path: repo.into(), name: "main".into(), ..Default::default() };
            Action::SetPrs { repo: repo.into(), prs, branches: vec![branch] }
        };
        m.update(
            set("/code/app", vec![pr(ours, 1129), pr("https://github.com/o/app/pull/7", 7)]).sent_by(Origin::System),
        );
        m.update(set("/code/web", vec![pr("https://github.com/o/web/pull/7", 7)]).sent_by(Origin::System));
        assert_eq!(m.brief_links(id), [None, None, None, None], "no repository listed");
        let repo = |path: &str| crate::repos::Repo {
            name: "r".into(),
            path: path.into(),
            branch: Some("main".into()),
            worktrees: Vec::new(),
        };
        m.update(Action::SetRepos { repos: vec![repo("/code/app"), repo("/code/web")] }.sent_by(Origin::System));
        assert_eq!(
            m.brief_links(id),
            [Some(ours.into()), None, None, None],
            "#7 is in two repositories; an issue and `#+1129` none"
        );
        let opened = m.update(
            Action::Brief { id, does: crate::summary::Act::Open { n: 0, browser: true } }.sent_by(Origin::User),
        );
        assert_eq!(opened, [Effect::OpenWeb { url: ours.into() }]);
        // `web` unlisted: #7 is `app`'s alone.
        m.update(Action::SetRepos { repos: vec![repo("/code/app")] }.sent_by(Origin::System));
        assert_eq!(m.brief_links(id)[1].as_deref(), Some("https://github.com/o/app/pull/7"));
        // A task in a listed repository whose read is not in: none of another's.
        m.tasks.list[0].worktree = Some("/code/web".into());
        m.update(Action::SetRepos { repos: vec![repo("/code/app"), repo("/code/web")] }.sent_by(Origin::System));
        m.update(set("/code/web", Vec::new()).sent_by(Origin::System));
        assert_eq!(m.brief_links(id), [None, None, None, None], "web's read has no #1129: not app's");
    }

    /// The user opens a brief, asks again, copies it and opens its links: only checked ones, on
    /// the hosts the settings allow now; never a client.
    #[test]
    fn the_users_brief_opens_asks_again_copies_and_opens_only_its_checked_links() {
        use crate::summary::Act;
        let mut m = crate::model::chat::tests::two_live();
        let hosts = |m: &mut Model, hosts: &str| {
            let text = format!(r#"{{"summarize":{{"hosts":[{hosts}]}}}}"#);
            m.update(Action::SettingsRead { text, written: false }.sent_by(Origin::System));
        };
        hosts(&mut m, r#""made-up.atlassian.net""#);
        let id = m.tasks.list[0].id;
        said(&mut m, id, &format!("Opened {PR} for APP-4 ({JIRA}). Merge?"));
        let act = |m: &mut Model, does: Act, origin: Origin| m.update(Action::Brief { id, does }.sent_by(origin));
        act(&mut m, Act::Toggle, Origin::User);
        assert!(!m.brief_open(id), "nothing to open yet");
        let (_, item, _) =
            brief_asked(&m.update(Action::Tick { now: 6 })).into_iter().find(|(t, _, _)| *t == id).unwrap();
        assert!(act(&mut m, Act::Refresh, Origin::User).is_empty());
        assert!(brief_asked(&m.update(Action::Tick { now: 7 })).is_empty(), "none again while one is on its way");
        let answer = format!(
            r##"{{"status":"PR open","next":"Merge","artifacts":[{{"kind":"pr","ref":"#12","url":"{PR}"}},{{"kind":"ticket","ref":"APP-4","url":"{JIRA}"}}]}}"##
        );
        summarized(&mut m, id, item, &answer, &["made-up.atlassian.net"], Origin::System);
        assert!(m.brief_open(id), "a new brief comes open");
        for origin in [Origin::Socket, Origin::System] {
            assert!(
                act(&mut m, Act::Open { n: 1, browser: true }, origin).is_empty()
                    && act(&mut m, Act::Copy, origin).is_empty()
            );
            act(&mut m, Act::Toggle, origin);
            assert!(m.brief_open(id), "a client folds none");
        }
        act(&mut m, Act::Toggle, Origin::User);
        assert!(!m.brief_open(id), "the user folds it");
        act(&mut m, Act::Toggle, Origin::User);
        assert!(m.brief_open(id));
        assert_eq!(
            act(&mut m, Act::Open { n: 1, browser: true }, Origin::User),
            [Effect::OpenWeb { url: JIRA.into() }]
        );
        // A plain click: a web pane on it.
        let pane = act(&mut m, Act::Open { n: 1, browser: false }, Origin::User);
        assert!(!pane.contains(&Effect::OpenWeb { url: JIRA.into() }), "{pane:?}");
        assert!(m.panes.iter().any(|p| matches!(&p.kind, crate::model::Kind::Web { url, .. } if url == JIRA)));
        assert!(act(&mut m, Act::Open { n: 7, browser: true }, Origin::User).is_empty());
        // The host taken out of the settings: its link is text now, opened or copied.
        hosts(&mut m, "");
        assert!(
            act(&mut m, Act::Open { n: 1, browser: true }, Origin::User).is_empty() && m.brief_link(id, 1).is_none()
        );
        let copied = act(&mut m, Act::Copy, Origin::User);
        let [Effect::CopyText { text }] = &copied[..] else { panic!("{copied:?}") };
        assert!(text.contains(&format!(r"[\#12]({PR})")) && text.contains("- APP-4") && !text.contains(JIRA), "{text}");
        // Asked again: none to show while on its way, then asked at the next tick, once.
        act(&mut m, Act::Refresh, Origin::User);
        assert_eq!((m.brief_open(id), m.brief_row(id)), (false, Some(crate::summary::Row::Pending)));
        assert_eq!(brief_asked(&m.update(Action::Tick { now: 8 })).iter().filter(|(t, _, _)| *t == id).count(), 1);
    }

    /// A newer reply's brief on its way: the last one stays, stale, with its age; gone once the new
    /// one is read.
    #[test]
    fn a_brief_of_the_reply_before_is_stale_while_the_next_is_asked() {
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        let asked = |effects: &[Effect]| brief_asked(effects).into_iter().find(|(t, _, _)| *t == id).map(|(_, i, _)| i);
        said(&mut m, id, "Done. Merge?");
        let item = asked(&m.update(Action::Tick { now: 1_000 })).unwrap_or_default();
        summarized(&mut m, id, item, r#"{"status":"Done","next":"Merge"}"#, &[], Origin::System);
        assert!(m.brief_stale(id).is_none(), "the latest is ready");
        said(&mut m, id, "Pushed. Merge now?");
        let next = asked(&m.update(Action::Tick { now: 7_201_000 })).unwrap_or_default();
        let stale = m.brief_stale(id).map(|(brief, age)| (brief.status.clone(), age));
        assert_eq!(stale, Some(("Done".into(), 7_200_000)));
        summarized(&mut m, id, next, r#"{"status":"Pushed","next":"Merge"}"#, &[], Origin::System);
        assert!(m.brief_stale(id).is_none(), "the new one read");
    }

    /// The stale row folds on the user's toggle; the next brief read comes open again.
    #[test]
    fn a_folded_brief_opens_again_with_the_next() {
        use crate::summary::Act;
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        let act = |m: &mut Model, does: Act, origin: Origin| m.update(Action::Brief { id, does }.sent_by(origin));
        let asked = |effects: &[Effect]| brief_asked(effects).into_iter().find(|(t, _, _)| *t == id).map(|(_, i, _)| i);
        said(&mut m, id, "Done. Merge?");
        let item = asked(&m.update(Action::Tick { now: 1_000 })).unwrap_or_default();
        summarized(&mut m, id, item, r#"{"status":"Done","next":"Merge"}"#, &[], Origin::System);
        said(&mut m, id, "Pushed. Merge now?");
        let next = asked(&m.update(Action::Tick { now: 60_000 })).unwrap_or_default();
        let foot = crate::chat_page::brief(&m, id).expect("its row");
        assert_eq!((foot.state, foot.open, foot.status.as_str()), (crate::chat_page::BriefState::Stale, true, "Done"));
        act(&mut m, Act::Toggle, Origin::Socket);
        assert!(m.brief_open(id), "a client folds none");
        act(&mut m, Act::Toggle, Origin::User);
        assert!(m.brief_stale(id).is_some() && !m.brief_open(id), "the user folded it");
        summarized(&mut m, id, next, r#"{"status":"Pushed","next":"Merge"}"#, &[], Origin::System);
        assert!(m.brief_open(id), "the next comes open");
    }

    /// A reply that had its line before the setting was on is briefed once it is: never a `…` for ever.
    #[test]
    fn a_reply_lined_before_the_setting_is_briefed_once_it_is_on() {
        let mut m = crate::model::chat::tests::two_live();
        lines_only(&mut m);
        let id = m.tasks.list[0].id;
        said(&mut m, id, "Done. Merge?");
        assert_eq!(needs_asked(&m.update(Action::Tick { now: 6 })).iter().filter(|(t, _)| *t == id).count(), 1);
        summarize(&mut m, "{}");
        let asked = brief_asked(&m.update(Action::Tick { now: 7 }));
        assert_eq!(asked.iter().filter(|(t, _, _)| *t == id).count(), 1, "briefed");
        assert!(brief_asked(&m.update(Action::Tick { now: 8 })).is_empty(), "once");
    }

    /// A link in `<…>` is the link, not its escape; an escaped reply keeps to `BRIEF_MOST`.
    #[test]
    fn a_brief_keeps_a_bracketed_link_and_its_budget_once_escaped() {
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        said(&mut m, id, &format!("Opened <{PR}>. Merge?"));
        let (input, urls) = m.brief_input(id);
        assert!(input.contains(&format!("&lt;{PR}&gt;")) && urls == vec![PR.to_string()], "{urls:?}");
        for _ in 0..4 {
            said(&mut m, id, &"&<".repeat(super::REPLY_MOST));
        }
        let (input, _) = m.brief_input(id);
        assert!(input.len() <= super::BRIEF_MOST + 200, "{}", input.len());
    }

    /// A brief reads at most three exchanges, the newest, and `BRIEF_MOST` bytes of them.
    #[test]
    fn a_brief_reads_the_last_three_exchanges_at_most() {
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        let turns = |input: &str| input.matches("<agent>").count() + input.matches("<user>").count();
        for n in 0..8 {
            said(&mut m, id, &format!("reply {n}"));
        }
        let (input, _) = m.brief_input(id);
        assert_eq!(turns(&input), super::BRIEF_TURNS);
        assert!(input.contains("reply 7") && !input.contains("reply 1"), "the newest kept: {input}");
        for n in 0..4 {
            said(&mut m, id, &format!("{} long {n}", "x".repeat(super::REPLY_MOST)));
        }
        let (input, _) = m.brief_input(id);
        assert!(input.contains("long 3") && input.len() <= super::BRIEF_MOST + 200, "{}", input.len());
        assert_eq!(turns(&input), 3, "three messages' ends fill it");
    }

    const SUGGESTS: &str = r#"{"status":"Fixes pushed","next":"Merge","reply":"Merge it once CI is green"}"#;
    const CHOOSES: &str =
        r#"{"status":"Dialog closes","choices":["Close it on focus","Both, focus first","Keep it"],"recommended":0}"#;

    /// Task `id`'s shown composer after a reply, briefed with `answer`.
    pub(in crate::model) fn briefed(m: &mut Model, id: u32, answer: &str) -> Vec<Effect> {
        said(m, id, "Should I merge #712, or wait for your review?");
        let effects = m.update(Action::Tick { now: 6 });
        let (_, item, _) = brief_asked(&effects).into_iter().find(|(t, _, _)| *t == id).unwrap();
        summarized(m, id, item, answer, &[], Origin::System);
        effects
    }

    fn alt(n: char) -> (String, crate::keys::Mods) {
        (n.to_string(), crate::keys::Mods { alt: true, ..Default::default() })
    }

    /// The brief's free reply is ghost text in the empty composer: ⇥ takes it, the user's alone,
    /// never sent, out of the state; typing, a sent message or a new reply makes it stale.
    #[test]
    fn a_suggested_reply_is_taken_by_the_users_tab_into_the_empty_composer_only() {
        use crate::summary::{Act, Suggestion};
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        let effects = briefed(&mut m, id, SUGGESTS);
        assert!(effects.iter().any(|e| matches!(e, Effect::SummarizeTask { suggest: true, .. })), "asked for one");
        assert_eq!(m.suggestion(id), Some(Suggestion::Reply("Merge it once CI is green")));
        let tab = Action::Brief { id, does: Act::Take(None) };
        assert_eq!(m.suggestion_key("tab", Default::default()), Some(tab.clone()));
        assert_eq!(m.suggestion_key("1", alt('1').1), None, "no choices");
        // A client's or the system's take fills nothing.
        for origin in [Origin::Socket, Origin::System] {
            m.update(tab.clone().sent_by(origin));
            assert_eq!(m.chat(&crate::talk::Subject::Task(id)).map(|c| c.draft.text()), Some(""));
        }
        let effects = m.update(tab.clone().sent_by(Origin::User));
        assert!(effects.iter().all(|e| !matches!(e, Effect::AgentSend { .. })), "never sent: {effects:?}");
        let chat = m.chat(&crate::talk::Subject::Task(id)).unwrap();
        assert_eq!((chat.draft.text(), chat.untrusted), ("Merge it once CI is green", true));
        assert!(!serde_json::to_string(&m).unwrap_or_default().contains("CI is green"), "never in the state");
        // Not empty now: no suggestion, ⇥ is the field's, a second take adds nothing.
        assert_eq!((m.suggestion(id), m.suggestion_key("tab", Default::default())), (None, None));
        m.update(tab.clone().sent_by(Origin::User));
        assert_eq!(m.chat(&crate::talk::Subject::Task(id)).map(|c| c.draft.text()), Some("Merge it once CI is green"));
        // Emptied again, it shows; a new reply's brief is not read yet: none.
        m.talk_edit(crate::edit::Edit::SelectAll);
        m.talk_edit(crate::edit::Edit::Cut);
        assert!(m.suggestion(id).is_some());
        // An image pasted alone is a draft too.
        let image = crate::tasks::Pasted::new("0123456789abcdef", "png");
        m.chat_mut(&crate::talk::Subject::Task(id)).map(|chat| chat.images.extend(image));
        assert_eq!(m.suggestion(id), None, "over an image");
        m.chat_mut(&crate::talk::Subject::Task(id)).map(|chat| chat.images.clear());
        said(&mut m, id, "Merged. Anything else?");
        assert_eq!(m.suggestion(id), None, "stale");
    }

    /// With choices, chips instead: ⌥1–3 takes that one; ⇥ is the field's.
    #[test]
    fn a_choice_is_taken_by_its_option_digit() {
        use crate::summary::{Act, Suggestion};
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        briefed(&mut m, id, CHOOSES);
        assert!(matches!(m.suggestion(id), Some(Suggestion::Choices(choices, Some(0))) if choices.len() == 3));
        assert_eq!(m.suggestion_key("tab", Default::default()), None);
        let (key, mods) = alt('4');
        assert_eq!(m.suggestion_key(&key, mods), None);
        assert_eq!(m.suggestion_key("2", Default::default()), None, "a bare digit is typed");
        let (key, mods) = alt('2');
        let take = m.suggestion_key(&key, mods);
        assert_eq!(take, Some(Action::Brief { id, does: Act::Take(Some(1)) }));
        m.update(Action::Brief { id, does: Act::Take(Some(7)) });
        assert_eq!(m.chat(&crate::talk::Subject::Task(id)).map(|c| c.draft.text()), Some(""));
        take.into_iter().for_each(|take| drop(m.update(take)));
        assert_eq!(m.chat(&crate::talk::Subject::Task(id)).map(|c| c.draft.text()), Some("Both, focus first"));
        // Another task's suggestion is not this composer's.
        let other = m.tasks.list[1].id;
        m.update(Action::Brief { id: other, does: Act::Take(Some(0)) });
        assert_eq!(m.chat(&crate::talk::Subject::Task(other)).map(|c| c.draft.text()), Some(""));
    }

    /// The user's answer queued (no room for a turn), nothing is suggested, by key or click; taken
    /// back out, it is again. Another task's message there is no answer.
    #[test]
    fn a_queued_answer_hides_the_suggestion() {
        use crate::summary::{Act, Suggestion};
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        let of = crate::talk::Subject::Task(id);
        briefed(&mut m, id, CHOOSES);
        let mine = m.queued("Both, focus first".into(), Vec::new());
        let theirs = crate::tasks::Queued { draft: Some(9), ..mine.clone() };
        let (key, mods) = alt('1');
        for (queue, shows) in [(vec![theirs.clone()], true), (vec![theirs, mine], false), (vec![], true)] {
            m.tasks.get_mut(id).unwrap().queued = queue;
            assert_eq!(matches!(m.suggestion(id), Some(Suggestion::Choices(..))), shows);
            assert_eq!(m.suggestion_key(&key, mods).is_some(), shows);
            if !shows {
                m.update(Action::Brief { id, does: Act::Take(Some(0)) });
                assert_eq!(m.chat(&of).map(|c| c.draft.text()), Some(""), "taken twice");
            }
        }
    }

    /// `suggested_reply` off: not asked for, dropped if it came, no take; on, with `task_summaries` off: none.
    #[test]
    fn no_suggestion_without_both_settings() {
        use crate::summary::Act;
        let mut m = crate::model::chat::tests::two_live();
        summarize(&mut m, r#"{"suggested_reply": false}"#);
        let id = m.tasks.list[0].id;
        let effects = briefed(&mut m, id, SUGGESTS);
        assert!(effects.iter().any(|e| matches!(e, Effect::SummarizeTask { suggest: false, .. })));
        assert_eq!(m.brief(id).map(|b| b.reply.clone()), Some(None), "dropped");
        summarize(&mut m, "{}");
        assert_eq!(m.suggestion(id), None);
        assert!(m.update(Action::Brief { id, does: Act::Take(None) }).is_empty());
        summarize(&mut m, r#"{"task_summaries": false}"#);
        assert_eq!(m.suggestion(id), None);
    }
}
