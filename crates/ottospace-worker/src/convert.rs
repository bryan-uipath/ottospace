//! A runner's `Event` as the link carries it: a `match` with no wildcard, so a new variant fails
//! to compile until it is carried or dropped here on purpose. Images and session ids stay here.

use ottospace_agents::attach::{self, Attach, Call};
use ottospace_agents::{Event, Ticket};
use ottospace_core::activity::Station;
use ottospace_core::ask::Question;
use ottospace_link::msg;

/// What the worker does with one event.
pub(crate) enum Carried {
    Ev(msg::Event),
    /// A permission request: the policy decides who answers.
    Ask {
        ticket: Ticket,
        tool: String,
        station: Station,
        label: String,
        detail: String,
        questions: Vec<msg::Question>,
    },
    Closed(Ticket),
    Attach(Call, Attach),
    Query(Call, msg::Query),
    Exited {
        code: Option<i32>,
        signal: Option<i32>,
    },
    /// Not an event of the job's: said to a main that asked, never replayed.
    Limits {
        windows: Vec<msg::Window>,
        whole: bool,
    },
    /// Not carried yet (side questions, the account's `Limit`), or for the local log alone (`Race`).
    Dropped,
}

pub(crate) fn name<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_else(|| "other".into())
}

fn question(q: &Question) -> msg::Question {
    msg::Question {
        header: q.header.text().into(),
        question: q.question.text().into(),
        options: q.options.iter().map(|c| (c.label.text().into(), c.description.text().into())).collect(),
        multi: q.multi,
    }
}

pub(crate) fn carry(event: Event) -> Carried {
    use msg::Event as E;
    Carried::Ev(match event {
        Event::Started { session: _, model, mode } => E::Started { model, mode },
        Event::TurnStarted => E::TurnStarted,
        Event::TextDelta { text } => E::TextDelta { text: text.text().into() },
        Event::Text { text } => E::Text { text: text.text().into() },
        Event::ToolStart { id, parent, tool, station, label, detail, diff: _, gist: _ } => {
            let mut detail = detail.text().to_string();
            // The main finds the piece by its file's name, and splits no Windows path.
            if tool == ottospace_core::evidence::TOOL {
                detail = detail.replace(std::path::MAIN_SEPARATOR, "/");
            }
            E::ToolStart { id, parent, tool, station: station.id().into(), label, detail }
        }
        Event::ToolEnd { id, failed, output } => E::ToolEnd { id, failed, output: output.text().into() },
        Event::Subtask { id, description } => E::Subtask { id, description: description.text().into() },
        Event::SubtaskEnded { id, status, summary } => {
            E::SubtaskEnded { id, status: name(&status), summary: summary.text().into() }
        }
        Event::Note { text } => E::Note { text: text.text().into() },
        // The link has no such event: a note, which a main of any version draws.
        Event::Peer { name, text, msg: _ } => {
            E::Note { text: format!("{}: {}", ottospace_core::chat_page::from_session(name.text()), text.text()) }
        }
        Event::DeniedBy { tool, by } => E::DeniedBy { tool, by: name(&by) },
        Event::ModelFallback { from, to } => E::ModelFallback { from, to },
        Event::Permission { ticket, tool, station, label, detail, len: _, cut: _, claim: _, questions } => {
            let questions = questions.iter().map(question).collect();
            return Carried::Ask { ticket, tool, station, label, detail: detail.text().into(), questions };
        }
        Event::AutoDenied { tool, label, reason, detail } => {
            E::AutoDenied { tool, label, reason: reason.into(), detail: detail.text().into() }
        }
        Event::PermissionClosed { ticket } => return Carried::Closed(ticket),
        Event::Usage { context, window, cost_micro_usd, output } => {
            E::Usage { context, window, cost_micro_usd, output }
        }
        Event::Compaction => E::Compaction,
        Event::TurnFinished { outcome } => E::TurnFinished {
            outcome: match outcome {
                ottospace_core::transcript::Outcome::Completed => "completed".into(),
                ottospace_core::transcript::Outcome::Interrupted => "interrupted".into(),
                ottospace_core::transcript::Outcome::Failed { kind } => format!("failed:{kind}"),
            },
        },
        Event::Windows { windows, whole } => {
            let window =
                |w: ottospace_core::limits::Window| msg::Window { mins: w.mins, used: w.used, resets: w.resets };
            return Carried::Limits { windows: windows.into_iter().map(window).collect(), whole };
        }
        Event::Attach { call, file } => return Carried::Attach(call, file),
        Event::Query { call, query } => {
            let query = match query {
                attach::Query::Machines => msg::Query::Machines,
                attach::Query::TaskNew { line, body, machine } => msg::Query::TaskNew { line, body, machine },
            };
            return Carried::Query(call, query);
        }
        Event::SideStarted { .. }
        | Event::SideAnswer { .. }
        | Event::SideFailed { .. }
        | Event::Limit { .. }
        // The link has no such event: a worker's sleeping agent waits for its user, as before.
        | Event::Wakes { .. }
        | Event::WakeOver { .. }
        | Event::Race(_) => {
            return Carried::Dropped;
        }
        Event::Error { kind, retrying } => E::Error { kind, retrying },
        Event::Unknown { kind } => E::Unknown { kind },
        Event::Exited { code, signal, stderr: _ } => return Carried::Exited { code, signal },
    })
}
