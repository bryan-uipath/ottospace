//! What a job's agent on a worker asks of this Mac (`docs/ai/remote-workers/plan.md` §14): the workers there are,
//! an unstarted task to file, a machine suggested, and a note on its own machine to keep. As a local agent's, on narrower terms: a worker is untrusted.

use std::path::Path;
use std::sync::mpsc::channel;

use gpui::{Context, Window};
use ottospace_core::memory;
use ottospace_core::tasks::{MAX_PROMPT, MAX_TITLE, TaskId};
use ottospace_core::workers::WorkerId;
use ottospace_core::{Action, Origin};
use ottospace_link::msg::{JobId, Query, ToWorker};
use serde_json::{Value, json};

use crate::{Filing, Workspace, now_ms, repos};

impl Workspace {
    /// Answers query `n` of the job `from`: a task's once it is filed.
    pub(super) fn worker_asks(
        &mut self,
        from: (WorkerId, JobId),
        n: u64,
        query: Query,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (worker, job) = from;
        let by = self.workers.jobs.task(worker, &job);
        let answer = move |said: Result<String, String>| {
            let failed = said.is_err();
            let (Ok(said) | Err(said)) = said;
            vec![ToWorker::Queried { job, n, said, failed }]
        };
        let Some(by) = by else {
            return self.send_to(worker, answer(Err("no task here runs that job".into())));
        };
        let (line, body, suggest) = match query {
            Query::Machines => {
                let told = self.model.machines_told(worker, now_ms(), &self.status_usage);
                let said = told.map(|machines| json!({ "ok": true, "machines": machines }).to_string());
                return self.send_to(worker, answer(said.map_err(String::from)));
            }
            Query::Note { key, note } => {
                let said = self.note_there((by, worker), &key, note.as_deref(), window, cx);
                return self.send_to(worker, answer(said));
            }
            Query::TaskNew { line, body, machine } => (line, body, machine),
        };
        let may = fits(&line, body.as_deref())
            .and_then(|()| self.model.line_there(&line, suggest.as_deref()))
            .and_then(|()| self.model.files_there(by, self.filing_by(by)));
        if let Err(why) = may {
            return self.send_to(worker, answer(Err(why)));
        }
        self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
        let (reply, filed) = channel();
        self.file_when_read(Filing::Line { open: false, body, by: Some(by), suggest }, line, reply);
        let asked_on = self.conn_of(worker);
        let filed = cx.background_executor().spawn(async move { filed.recv().unwrap_or_default() });
        cx.spawn_in(window, async move |this, cx| {
            let back = answer(told(&filed.await));
            this.update(cx, |this, _| {
                // Another connection's worker did not ask, and an older one would not know the message.
                if this.conn_of(worker) == asked_on {
                    this.send_to(worker, back);
                }
            })
        })
        .detach();
    }

    /// Saves the note of task `by`'s agent on `worker` in that machine's file, as `agent_memory` does a local one's.
    fn note_there(
        &mut self,
        (by, worker): (TaskId, WorkerId),
        key: &str,
        note: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let save = self.model.memory_there(by, worker, key, note)?;
        let text = crate::memory_write(Path::new(&save.path), &save.agent, &save.op).map_err(|why| unsaved(&why))?;
        let said = json!({ "ok": true, "memory": { "machine": save.agent } }).to_string();
        // An agent's act, checked above: a worker itself may send none (`Origin::Worker`).
        self.dispatch(Action::AgentMemory { id: by, text, machine: true }, Origin::Socket, window, cx);
        Ok(said)
    }
}

/// Why a note was not written, as the agent there is told: the notes' own rules; of this Mac's disk, nothing.
fn unsaved(why: &str) -> String {
    match memory::told_there(why) {
        true => why.into(),
        false => "not saved: the user's machine could not write it".into(),
    }
}

/// Whether a `task_new`'s texts are short enough, the socket's too.
pub(crate) fn fits(line: &str, body: Option<&str>) -> Result<(), String> {
    let (line, body) = (line.chars().count(), body.map_or(0, |body| body.chars().count()));
    match () {
        _ if line > MAX_TITLE => Err(format!("the line is longer than {MAX_TITLE} characters")),
        _ if line + body >= MAX_PROMPT => Err(format!("the line and body are longer than {MAX_PROMPT} characters")),
        _ => Ok(()),
    }
}

/// What the agent there is told of the filing's reply: the task's id alone. Why none was filed may name
/// what is on this Mac: not said (`line_there` said what may be).
fn told(reply: &str) -> Result<String, String> {
    let reply: Value = serde_json::from_str(reply).unwrap_or_default();
    match reply["task"]["id"].as_u64() {
        Some(id) => Ok(json!({ "ok": true, "task": { "id": id } }).to_string()),
        None => Err("no task filed: it cannot be taken now. See `machines`, or name none".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_held_to_the_sockets_limits() {
        assert_eq!(fits("fix it >app", Some("made up")), Ok(()));
        assert!(fits(&"é".repeat(MAX_TITLE + 1), None).is_err());
        assert!(fits("x", Some(&"é".repeat(MAX_PROMPT))).is_err());
    }

    /// A path found here, or a title, says nothing there.
    #[test]
    fn the_worker_hears_the_tasks_id_alone() {
        let reply = json!({ "ok": true, "task": { "id": 7, "title": "made up", "paths": ["/Users/me/x"] } });
        assert_eq!(told(&reply.to_string()), Ok(r#"{"ok":true,"task":{"id":7}}"#.into()));
        let why = told(&crate::control::error("atlas has no secret")).unwrap_err();
        assert!(why.contains("no task filed") && !why.contains("secret"), "{why}");
        assert_eq!(told(""), Err(why));
        assert!(unsaved("no note with that key").contains("no note"));
        assert!(!unsaved("/Users/me/x: Permission denied").contains("/Users"));
    }
}
