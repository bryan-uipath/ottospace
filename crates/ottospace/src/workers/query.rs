//! What a job's agent on a worker asks of this Mac (`docs/ai/remote-workers/plan.md` §14): the workers there are, and
//! an unstarted task to file, a machine suggested. As a local agent's, on narrower terms: a worker is untrusted.

use std::sync::mpsc::channel;

use gpui::{Context, Window};
use ottospace_core::tasks::{MAX_PROMPT, MAX_TITLE};
use ottospace_core::workers::WorkerId;
use ottospace_core::{Action, Origin};
use ottospace_link::msg::{JobId, Query, ToWorker};
use serde_json::{Value, json};

use crate::{Filing, Workspace, now_ms, repos};

/// `task_new` as a transcript names it (`station::tool_label`).
pub(super) const TASK_NEW: &str = "ottospace_task/task_new";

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
        let answer = |said: Result<String, String>| {
            let failed = said.is_err();
            let (Ok(said) | Err(said)) = said;
            vec![ToWorker::Queried { job: job.clone(), n, said, failed }]
        };
        let Some(by) = self.workers.jobs.task(worker, &job) else {
            return self.send_to(worker, answer(Err("no task here runs that job".into())));
        };
        let (line, body, suggest) = match query {
            Query::Machines => {
                let told = self.model.machines_told(worker, now_ms(), &self.status_usage);
                let said = told.map(|machines| json!({ "ok": true, "machines": machines }).to_string());
                return self.send_to(worker, answer(said.map_err(String::from)));
            }
            Query::TaskNew { line, body, machine } => (line, body, machine),
        };
        let fits = fits(&line, body.as_deref()).and_then(|()| self.model.files_there(by, self.filing_by(by)));
        if let Err(why) = fits {
            return self.send_to(worker, answer(Err(why)));
        }
        self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
        let (reply, filed) = channel();
        self.file_when_read(Filing::Line { open: false, body, by: Some(by), suggest }, line, reply);
        let filed = cx.background_executor().spawn(async move { filed.recv().unwrap_or_default() });
        cx.spawn_in(window, async move |this, cx| {
            let said = told(&filed.await);
            let failed = said.is_err();
            let (Ok(said) | Err(said)) = said;
            this.update(cx, |this, _| this.send_to(worker, vec![ToWorker::Queried { job, n, said, failed }]))
        })
        .detach();
    }
}

/// The socket's own limits on a `task_new`.
fn fits(line: &str, body: Option<&str>) -> Result<(), String> {
    let (line, body) = (line.chars().count(), body.map_or(0, |body| body.chars().count()));
    match () {
        _ if line > MAX_TITLE => Err(format!("the line is longer than {MAX_TITLE} characters")),
        _ if line + body >= MAX_PROMPT => Err(format!("the line and body are longer than {MAX_PROMPT} characters")),
        _ => Ok(()),
    }
}

/// What the agent there is told of the filing's reply: the task's id alone, or why none was filed.
fn told(reply: &str) -> Result<String, String> {
    let reply: Value = serde_json::from_str(reply).unwrap_or_default();
    match reply["task"]["id"].as_u64() {
        Some(id) => Ok(json!({ "ok": true, "task": { "id": id } }).to_string()),
        None => Err(reply["error"].as_str().unwrap_or("no task filed").into()),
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
        assert_eq!(told(&crate::control::error("atlas is offline")), Err("atlas is offline".into()));
        assert_eq!(told(""), Err("no task filed".into()));
    }
}
