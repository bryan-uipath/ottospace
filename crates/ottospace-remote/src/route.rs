//! The route table: a closed set. The token is the path's second segment (`/v1/<token>/tasks`):
//! a device's client sends no headers of its own. A wrong token is a path not in the table.

/// The longest a `changes` request waits for a change, ms.
pub const MAX_WAIT_MS: u64 = 25_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// `GET machine`: the protocol, this run's epoch, the device's grants.
    Machine,
    /// `GET tasks`: the inbox.
    Tasks,
    /// `GET cards`: the question cards waiting, in ⌘J's order.
    Cards,
    /// `GET prs`: each listed repository's pull requests, as the app last read them.
    Prs,
    /// `GET agents`: each live agent session, what it does now.
    Agents,
    /// `GET routines`: the Routines section's rows. Read-only.
    Routines,
    /// `GET tasks/<id>/conversation`.
    Conversation(u32),
    /// One `tools` row's calls, by its `group`.
    ToolCalls { task: u32, group: u64 },
    /// `GET tasks/<id>/workspace`: its panes and their tabs, a terminal's screen in each.
    Workspace(u32),
    /// `GET tasks/<id>/city`: its checkout's code city as boxes.
    City(u32),
    /// `GET terminals/<pane>`: one terminal's screen.
    Terminal(u32),
    /// `GET tasks/<id>/changes`: the files its checkout changed from its base.
    TaskChanges(u32),
    /// `GET tasks/<id>/changes/file?path=<percent-encoded>`: one changed file's diff.
    TaskChangesFile { task: u32, path: String },
    /// `GET changes?since=<seq>&wait=<ms>&epoch=<epoch>`: the topics changed after `since`, once
    /// one has (or `wait` passed).
    Changes { since: u64, wait_ms: u64, epoch: Option<String> },
    /// `GET events?since=<seq>&epoch=<epoch>`: a WebSocket of the same changes, a terminal's screen
    /// with its own; those after `since` (a snapshot's `seq`) first.
    Events { since: Option<u64>, epoch: Option<String> },
    /// `POST cards/<task>/answer` `{"ticket": 7, "answers": [[0], [1, 2]]}`.
    Answer { task: u32 },
    /// `POST terminals/<pane>/input` `{"text": "ls\r"}`.
    Input { pane: u32 },
    /// `POST tasks/<id>/message` `{"text": "rebase it"}`: to its agent, as its composer sends.
    Message { task: u32 },
    /// `POST tasks/<id>/stop`: its running turn stopped, as Esc in its conversation.
    Stop { task: u32 },
    /// `POST tasks/<id>/queue/send`: its queued messages now, as its Send now.
    QueueSend { task: u32 },
    /// `POST tasks/<id>/snooze` `{"minutes": 30}`: off the inbox until then.
    Snooze { task: u32 },
    /// `POST tasks` `{"text": "fix the login", "repo": "app"}`: a new task, as the new-task box files it.
    NewTask,
    /// `GET status`: the status bar's counts, the cards waiting and the Mac's load.
    Status,
    /// `GET tasks/<id>/brief`: its summarized name, needs line and brief.
    Brief(u32),
    /// `POST voice?task=<id>`: a spoken clip (WAV), its words then a message to task `id`, or
    /// without one a new task. A `task` that is not one id is 400: never a new task by mistake.
    Voice { task: Option<u32> },
    /// `POST say[?propose=1]`: words (JSON) or a clip (WAV) with context, routed on the Mac to a
    /// message, a new task or nothing (`server::say`). `propose`: the decision alone, applied by none.
    Say { propose: bool },
    /// `GET /v1/<token>/`: the phone's page (`page/index.html`); its requests are relative to it.
    Page,
    /// `GET app.js`: the page's script.
    Script,
}

/// `method` on `target`, if `token` is its token. `Err`: 404 (no such path, or another token) or
/// 405 (the path's other method).
pub fn route(method: &str, target: &str, token: &str) -> Result<Route, u16> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut parts = path.strip_prefix('/').unwrap_or(path).split('/');
    let (Some("v1"), Some(given)) = (parts.next(), parts.next()) else { return Err(404) };
    if token.is_empty() || !same(given.as_bytes(), token.as_bytes()) {
        return Err(404);
    }
    let rest: Vec<&str> = parts.collect();
    let id = |s: &str| s.parse::<u32>().map_err(|_| 404u16);
    let param =
        |name: &str| query.split('&').filter_map(|kv| kv.split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| v);
    let number = |name: &str| param(name).map(|v| v.parse::<u64>().map_err(|_| 400u16)).transpose();
    let (route, post) = match rest.as_slice() {
        [""] => (Route::Page, false),
        ["app.js"] => (Route::Script, false),
        ["machine"] => (Route::Machine, false),
        ["tasks"] if method == "POST" => (Route::NewTask, true),
        ["tasks"] => (Route::Tasks, false),
        ["cards"] => (Route::Cards, false),
        ["prs"] => (Route::Prs, false),
        ["agents"] => (Route::Agents, false),
        ["routines"] => (Route::Routines, false),
        ["tasks", task, "conversation"] => (Route::Conversation(id(task)?), false),
        ["tasks", task, "conversation", "tools", group] => {
            (Route::ToolCalls { task: id(task)?, group: group.parse().map_err(|_| 404u16)? }, false)
        }
        ["tasks", task, "workspace"] => (Route::Workspace(id(task)?), false),
        ["tasks", task, "city"] => (Route::City(id(task)?), false),
        ["terminals", pane] => (Route::Terminal(id(pane)?), false),
        ["tasks", task, "brief"] => (Route::Brief(id(task)?), false),
        ["tasks", task, "changes"] => (Route::TaskChanges(id(task)?), false),
        ["tasks", task, "changes", "file"] => {
            let task = id(task)?;
            let path = decode(param("path").ok_or(400u16)?).ok_or(400u16)?;
            (Route::TaskChangesFile { task, path }, false)
        }
        ["changes"] => {
            let (since, wait) = (number("since")?.unwrap_or(0), number("wait")?.unwrap_or(0));
            let epoch = param("epoch").map(String::from);
            (Route::Changes { since, wait_ms: wait.min(MAX_WAIT_MS), epoch }, false)
        }
        ["events"] => (Route::Events { since: number("since")?, epoch: param("epoch").map(String::from) }, false),
        ["status"] => (Route::Status, false),
        ["cards", task, "answer"] => (Route::Answer { task: id(task)? }, true),
        ["terminals", pane, "input"] => (Route::Input { pane: id(pane)? }, true),
        ["tasks", task, "message"] => (Route::Message { task: id(task)? }, true),
        ["tasks", task, "stop"] => (Route::Stop { task: id(task)? }, true),
        ["tasks", task, "queue", "send"] => (Route::QueueSend { task: id(task)? }, true),
        ["tasks", task, "snooze"] => (Route::Snooze { task: id(task)? }, true),
        ["voice"] => {
            // Every `task` key, `=` or not: `?task`, `?task=x` and `?task=1&task=2` are no task.
            let tasks: Vec<&str> =
                query.split('&').filter(|kv| kv.split('=').next() == Some("task")).map(|kv| &kv[4..]).collect();
            let task = match tasks.as_slice() {
                [] => None,
                [one] => Some(one.strip_prefix('=').and_then(|id| id.parse::<u32>().ok()).ok_or(400u16)?),
                _ => return Err(400),
            };
            (Route::Voice { task }, true)
        }
        ["say"] => (Route::Say { propose: param("propose") == Some("1") }, true),
        _ => return Err(404),
    };
    match (method, post) {
        ("GET", false) | ("POST", true) => Ok(route),
        _ => Err(405),
    }
}

/// `%xx` decoded, as UTF-8; `+` a space, as a form encoder writes one (a `+` is `%2B`). `None`: a
/// broken escape, or not UTF-8.
pub(crate) fn decode(text: &str) -> Option<String> {
    let (raw, mut bytes, mut at) = (text.as_bytes(), Vec::new(), 0);
    while at < raw.len() {
        if raw[at] == b'%' {
            // Two hex digits: `from_str_radix` alone would take `%+A`.
            let hex = raw.get(at + 1..at + 3).filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))?;
            bytes.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            at += 3;
        } else {
            bytes.push(if raw[at] == b'+' { b' ' } else { raw[at] });
            at += 1;
        }
    }
    String::from_utf8(bytes).ok()
}

/// Equal, in a time that does not depend on where they differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_route_by_its_path_and_method() {
        let r = |method, path: &str| route(method, path, "tok");
        assert_eq!(r("GET", "/v1/tok/machine"), Ok(Route::Machine));
        assert_eq!(r("GET", "/v1/tok/tasks"), Ok(Route::Tasks));
        assert_eq!(r("GET", "/v1/tok/cards"), Ok(Route::Cards));
        assert_eq!(r("GET", "/v1/tok/prs"), Ok(Route::Prs));
        assert_eq!(r("GET", "/v1/tok/agents"), Ok(Route::Agents));
        assert_eq!(r("GET", "/v1/tok/routines"), Ok(Route::Routines));
        assert_eq!(r("POST", "/v1/tok/routines"), Err(405));
        assert_eq!(r("GET", "/v1/tok/tasks/3/conversation"), Ok(Route::Conversation(3)));
        assert_eq!(r("GET", "/v1/tok/tasks/3/workspace"), Ok(Route::Workspace(3)));
        assert_eq!(r("GET", "/v1/tok/tasks/3/conversation/tools/41"), Ok(Route::ToolCalls { task: 3, group: 41 }));
        assert_eq!(r("GET", "/v1/tok/tasks/3/conversation/tools/x"), Err(404));
        assert_eq!(r("POST", "/v1/tok/tasks/3/conversation/tools/41"), Err(405));
        assert_eq!(r("GET", "/v1/tok/terminals/5"), Ok(Route::Terminal(5)));
        assert_eq!(r("GET", "/v1/tok/tasks/3/city"), Ok(Route::City(3)));
        assert_eq!(r("GET", "/v1/tok/changes"), Ok(Route::Changes { since: 0, wait_ms: 0, epoch: None }));
        assert_eq!(
            r("GET", "/v1/tok/changes?since=12&wait=99999&epoch=e1"),
            Ok(Route::Changes { since: 12, wait_ms: MAX_WAIT_MS, epoch: Some("e1".into()) })
        );
        assert_eq!(r("GET", "/v1/tok/events"), Ok(Route::Events { since: None, epoch: None }));
        assert_eq!(
            r("GET", "/v1/tok/events?since=4&epoch=e1"),
            Ok(Route::Events { since: Some(4), epoch: Some("e1".into()) })
        );
        assert_eq!(r("GET", "/v1/tok/status"), Ok(Route::Status));
        assert_eq!(r("POST", "/v1/tok/status"), Err(405));
        assert_eq!(r("GET", "/v1/tok/tasks/3/changes"), Ok(Route::TaskChanges(3)));
        assert_eq!(
            r("GET", "/v1/tok/tasks/3/changes/file?path=src%2Fa%20b+c%2B%C3%A9.rs"),
            Ok(Route::TaskChangesFile { task: 3, path: "src/a b c+\u{e9}.rs".into() })
        );
        // Decoded as given: the shell finds only a listed path (`../x` there is 404).
        assert_eq!(
            r("GET", "/v1/tok/tasks/3/changes/file?path=..%2Fx"),
            Ok(Route::TaskChangesFile { task: 3, path: "../x".into() })
        );
        assert_eq!(r("POST", "/v1/tok/cards/3/answer"), Ok(Route::Answer { task: 3 }));
        assert_eq!(r("POST", "/v1/tok/terminals/5/input"), Ok(Route::Input { pane: 5 }));
        assert_eq!(r("POST", "/v1/tok/tasks/3/message"), Ok(Route::Message { task: 3 }));
        assert_eq!(r("POST", "/v1/tok/tasks/3/stop"), Ok(Route::Stop { task: 3 }));
        assert_eq!(r("POST", "/v1/tok/tasks/3/queue/send"), Ok(Route::QueueSend { task: 3 }));
        assert_eq!(r("POST", "/v1/tok/tasks/3/snooze"), Ok(Route::Snooze { task: 3 }));
        assert_eq!(r("GET", "/v1/tok/tasks/3/stop"), Err(405));
        assert_eq!(r("POST", "/v1/tok/tasks"), Ok(Route::NewTask));
        assert_eq!(r("POST", "/v1/tok/voice"), Ok(Route::Voice { task: None }));
        assert_eq!(r("POST", "/v1/tok/voice?task=4"), Ok(Route::Voice { task: Some(4) }));
        assert_eq!(r("POST", "/v1/tok/say"), Ok(Route::Say { propose: false }));
        assert_eq!(r("POST", "/v1/tok/say?task=3&propose=1"), Ok(Route::Say { propose: true }));
        assert_eq!(r("GET", "/v1/tok/tasks/3/brief"), Ok(Route::Brief(3)));
        assert_eq!(r("GET", "/v1/tok/"), Ok(Route::Page));
        assert_eq!(r("GET", "/v1/tok/?x=1"), Ok(Route::Page));
        assert_eq!(r("GET", "/v1/tok/app.js"), Ok(Route::Script));
    }

    #[test]
    fn another_token_or_path_is_not_found_and_another_method_not_allowed() {
        assert_eq!(route("GET", "/v1/nope/tasks", "tok"), Err(404));
        assert_eq!(route("GET", "/v1/to/tasks", "tok"), Err(404));
        assert_eq!(route("GET", "/v1//tasks", ""), Err(404));
        assert_eq!(route("GET", "/v1/tok/settings", "tok"), Err(404));
        assert_eq!(route("GET", "/v1/tok/tasks/x/conversation", "tok"), Err(404));
        assert_eq!(route("GET", "/v1/tok/tasks/x/city", "tok"), Err(404));
        assert_eq!(route("POST", "/v1/tok/tasks/3/city", "tok"), Err(405));
        assert_eq!(route("GET", "/v2/tok/tasks", "tok"), Err(404));
        assert_eq!(route("PUT", "/v1/tok/tasks", "tok"), Err(405));
        assert_eq!(route("GET", "/v1/tok/tasks/3/message", "tok"), Err(405));
        assert_eq!(route("GET", "/v1/tok/voice", "tok"), Err(405));
        assert_eq!(route("GET", "/v1/tok/say", "tok"), Err(405));
        // A `task` that is not exactly one id: never a new task.
        for bad in ["task=x", "task", "task=", "task=1&task=2", "a=1&task", "task=-1"] {
            assert_eq!(route("POST", &format!("/v1/tok/voice?{bad}"), "tok"), Err(400), "{bad}");
        }
        assert_eq!(route("POST", "/v1/tok/voice?tasks=1", "tok"), Ok(Route::Voice { task: None }));
        assert_eq!(route("GET", "/v1/tok/events?since=x", "tok"), Err(400));
        assert_eq!(route("GET", "/v1/tok/cards/3/answer", "tok"), Err(405));
        assert_eq!(route("GET", "/v1/tok/changes?since=x", "tok"), Err(400));
        assert_eq!(route("POST", "/v1/tok/prs", "tok"), Err(405));
        assert_eq!(route("GET", "/v1/nope/prs", "tok"), Err(404));
        assert_eq!(route("POST", "/v1/tok/tasks/3/brief", "tok"), Err(405));
        assert_eq!(route("GET", "/v1/tok/tasks/x/brief", "tok"), Err(404));
        assert_eq!(route("POST", "/v1/tok/agents", "tok"), Err(405));
        assert_eq!(route("GET", "/v1/tok/agents/1", "tok"), Err(404));
        // A file's path: given, its escapes whole, UTF-8.
        for bad in ["", "?path=a%2", "?path=a%zz", "?path=a%+A", "?path=%ff", "?other=a"] {
            assert_eq!(route("GET", &format!("/v1/tok/tasks/3/changes/file{bad}"), "tok"), Err(400), "{bad}");
        }
        assert_eq!(route("GET", "/v1/tok/tasks/x/changes/file?path=a", "tok"), Err(404));
        assert_eq!(route("POST", "/v1/tok/tasks/3/changes", "tok"), Err(405));
        // The page: with its token alone, its slash too (its requests are relative to it).
        assert_eq!(route("GET", "/v1/nope/", "tok"), Err(404));
        assert_eq!(route("GET", "/v1/nope/app.js", "tok"), Err(404));
        assert_eq!(route("GET", "/v1/tok", "tok"), Err(404));
        assert_eq!(route("POST", "/v1/tok/", "tok"), Err(405));
        assert_eq!(route("POST", "/v1/tok/app.js", "tok"), Err(405));
    }
}
