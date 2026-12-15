//! `POST say`: what the user said (JSON words, or a WAV clip heard as `voice` hears one) with what
//! they looked at, routed by the shell (`Ask::Say`) to one decision, then carried out as the
//! device's own `POST tasks/<id>/message` or `POST tasks` would be. Nothing logs the words.

use std::time::Duration;

use serde_json::{Value, json};

use super::{Ask, Reply, Shared, heard, is_wav, new_task, said, stamped};
use crate::http;

/// The longest a device waits for the router: past it, the shell runs none for that call.
pub const ROUTE_TIMEOUT: Duration = Duration::from_secs(40);
/// The most characters of words.
const MAX_WORDS: usize = 4000;

/// What the user was looking at, all optional. With a clip: `?task=&pane=&repo=&note=`; with
/// JSON: `{"context": {...}}`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SayContext {
    pub task: Option<u32>,
    pub pane: Option<u32>,
    pub repo: Option<String>,
    pub note: Option<String>,
}

/// A clip's context, from the target's query.
fn from_query(target: &str) -> Option<SayContext> {
    let query = target.split_once('?').map_or("", |(_, q)| q);
    let mut context = SayContext::default();
    for (key, value) in query.split('&').filter_map(|kv| kv.split_once('=')) {
        let value = crate::route::decode(value)?;
        match key {
            "task" => context.task = Some(value.parse().ok()?),
            "pane" => context.pane = Some(value.parse().ok()?),
            "repo" => context.repo = Some(value),
            "note" => context.note = Some(value),
            _ => {}
        }
    }
    Some(context)
}

/// `{"text": "...", "context": {"task", "pane", "repo", "note"}}`, `context` and each of its own optional.
fn from_json(body: &Value) -> Option<(String, SayContext)> {
    let text = body.get("text")?.as_str()?.to_string();
    let empty = json!({});
    let context = match body.get("context") {
        None | Some(Value::Null) => &empty,
        Some(context) => context.is_object().then_some(context)?,
    };
    let number = |name: &str| match context.get(name) {
        None | Some(Value::Null) => Some(None),
        Some(n) => Some(Some(u32::try_from(n.as_u64()?).ok()?)),
    };
    let words = |name: &str| match context.get(name) {
        None | Some(Value::Null) => Some(None),
        Some(s) => Some(Some(s.as_str()?.to_string())),
    };
    let context =
        SayContext { task: number("task")?, pane: number("pane")?, repo: words("repo")?, note: words("note")? };
    Some((text, context))
}

/// `body` with the words beside it, so the device keeps them: as the shell's gate gave them back
/// (`echo`), a pass or the token in them hidden.
fn with_text(status: u16, mut body: Value, echo: &Value) -> Vec<u8> {
    body["text"] = echo.clone();
    http::response(status, &body.to_string())
}

pub(super) fn say(propose: bool, request: &http::Request, shared: &Shared) -> Vec<u8> {
    // A device that may neither message nor start hears no clip and runs no router.
    match shared.ask(Ask::Machine) {
        Some(Reply::Json(200, machine))
            if machine["grants"]["answer"] == true || machine["grants"]["start"] == true => {}
        Some(Reply::Json(200, _)) => return said(403, "this device may not say"),
        _ => return http::error(503),
    }
    let (text, context) = if is_wav(request) {
        let Some(context) = from_query(&request.target) else { return said(400, "a context value is malformed") };
        match heard(request, shared) {
            Ok(text) => (text, context),
            Err(refused) => return refused,
        }
    } else {
        match serde_json::from_slice(&request.body).ok().as_ref().and_then(from_json) {
            Some((text, context)) => (text.trim().to_string(), context),
            None => return said(400, "send {\"text\", \"context\"} as JSON, or a clip as audio/wav"),
        }
    };
    if text.is_empty() {
        return said(400, "no text");
    }
    if text.chars().count() > MAX_WORDS {
        return said(413, "the words are too long");
    }
    let seq = shared.seq();
    let routed = shared.ask_for(Ask::Say { text: text.clone(), context, propose }, ROUTE_TIMEOUT);
    let (decision, line, apply, echo, show) = match routed {
        Some(Reply::Json(200, body)) => (
            body["decision"].clone(),
            body["line"].as_str().map(str::to_string),
            body["apply"] == true,
            body["text"].clone(),
            body["show"].clone(),
        ),
        // The shell's own reply, its words already beside it.
        Some(Reply::Json(status, body)) => return http::response(status, &body.to_string()),
        // No gate saw the words: none are given back.
        _ => return said(503, "the router did not answer"),
    };
    let done = |did: &str, task: Value, created: bool| {
        let body =
            json!({ "text": echo, "did": did, "task": task, "created": created, "decision": decision, "show": show });
        stamped(200, body, seq, &shared.epoch)
    };
    if propose {
        return stamped(200, json!({ "text": echo, "decision": decision, "show": show }), seq, &shared.epoch);
    }
    // Carried out as the device's own request would be: the same checks, again. One the Mac does
    // not carry out (a message to a task not looked at) is the device's to confirm.
    let ask = match decision["do"].as_str().filter(|_| apply) {
        // The words as said, not as the gate gave them back: a message is the user's own.
        Some("message") => {
            let task = decision["task"].as_u64().and_then(|t| u32::try_from(t).ok());
            task.map(|task| Ask::Message { task, text: text.clone() })
        }
        Some("new_task") => line.and_then(|line| new_task(&json!({ "text": line, "repo": decision["repo"] }))),
        Some("snooze") => {
            let task = decision["task"].as_u64().and_then(|t| u32::try_from(t).ok());
            let minutes = decision["minutes"].as_u64().and_then(|m| u32::try_from(m).ok());
            task.zip(minutes).map(|(task, minutes)| Ask::Snooze { task, minutes })
        }
        _ => None,
    };
    // A reply's words and a question's choices are the device's to show; anything else not
    // carried out is `none`.
    let kept = match decision["do"].as_str() {
        Some(kept @ ("reply" | "ask")) => kept,
        _ => "none",
    };
    let Some(ask) = ask else { return done(kept, Value::Null, false) };
    let did = match ask {
        Ask::NewTask { .. } => "new_task",
        Ask::Snooze { .. } => "snooze",
        _ => "message",
    };
    let created = did == "new_task";
    match shared.ask(ask) {
        Some(Reply::Json(200, body)) => {
            let task = if created { body["task"].clone() } else { decision["task"].clone() };
            done(did, task, created)
        }
        Some(Reply::Json(status, mut body)) => {
            (body["decision"], body["show"]) = (decision, show);
            with_text(status, body, &echo)
        }
        _ => with_text(503, json!({ "error": http::reason(503), "decision": decision, "show": show }), &echo),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clips_context_is_its_query_decoded() {
        let context = from_query("/v1/t/say?task=3&pane=5&repo=my%20app&note=on+the+left%2C+red&propose=1").unwrap();
        let want = SayContext {
            task: Some(3),
            pane: Some(5),
            repo: Some("my app".into()),
            note: Some("on the left, red".into()),
        };
        assert_eq!(context, want);
        assert_eq!(from_query("/v1/t/say"), Some(SayContext::default()));
        assert_eq!(from_query("/v1/t/say?task=x"), None);
        assert_eq!(from_query("/v1/t/say?note=%e2%8"), None);
        assert_eq!(from_query("/v1/t/say?note=%ff"), None, "not UTF-8");
        assert_eq!(from_query("/v1/t/say?note=%+A"), None, "a broken escape");
    }

    #[test]
    fn a_json_says_its_text_and_context() {
        let body = json!({ "text": "go on", "context": { "task": 1, "repo": "app", "pane": null } });
        let want = SayContext { task: Some(1), repo: Some("app".into()), ..SayContext::default() };
        assert_eq!(from_json(&body), Some(("go on".into(), want)));
        assert_eq!(from_json(&json!({ "text": "hi" })), Some(("hi".into(), SayContext::default())));
        for bad in [
            json!({}),
            json!({ "text": 3 }),
            json!({ "text": "x", "context": "task 1" }),
            json!({ "text": "x", "context": { "task": "1" } }),
            json!({ "text": "x", "context": { "task": -1 } }),
            json!({ "text": "x", "context": { "note": 5 } }),
        ] {
            assert_eq!(from_json(&bad), None, "{bad}");
        }
    }
}
