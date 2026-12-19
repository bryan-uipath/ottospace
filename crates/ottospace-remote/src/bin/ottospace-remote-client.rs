//! The command-line test client: what a headset's app does, from a terminal. The address is the
//! one `ottospace remote` prints, token included; it is never printed back.
//!
//! ```text
//! ottospace-remote-client <url>                         every read route, then the socket for 3 s
//! ottospace-remote-client <url> get <path>              one route, e.g. `tasks/3/workspace`
//! ottospace-remote-client <url> answer <task> <ticket> <run> '[[0],[1]]'
//! ottospace-remote-client <url> input <pane> 'ls\r'     `\r`, `\n`, `\t`, `\e`, `\xNN` as bytes
//! ottospace-remote-client <url> message <task> 'go on'  to the task's agent
//! ottospace-remote-client <url> stop <task>             its running turn
//! ottospace-remote-client <url> send-now <task>         its queued messages
//! ottospace-remote-client <url> snooze <task> <minutes>
//! ottospace-remote-client <url> task 'fix it' [repo]     a new task
//! ottospace-remote-client <url> voice <clip.wav> [task]  its words to the task, or a new task
//! ottospace-remote-client <url> events [seconds]        the socket's messages, one a line
//! ```

use std::process::ExitCode;
use std::time::{Duration, Instant};

use ottospace_remote::client::Client;
use serde_json::{Value, json};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(url) = args.first() else {
        eprintln!(
            "usage: ottospace-remote-client <http://host:port/v1/token> [all|get|answer|input|message|stop|send-now|snooze|task|voice|events] ..."
        );
        return ExitCode::from(2);
    };
    let client = match Client::new(url) {
        Ok(client) => client,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(2);
        }
    };
    let rest: Vec<&str> = args[1..].iter().map(String::as_str).collect();
    let done = match rest.as_slice() {
        [] | ["all"] => all(&client),
        ["get", path] => show(&client, path),
        ["answer", task, ticket, run, answers] => answer(&client, task, ticket, run, answers),
        ["input", pane, text] => {
            print_reply(client.post(&format!("terminals/{pane}/input"), &json!({ "text": unescape(text) })))
        }
        ["message", task, text] => print_reply(client.post(&format!("tasks/{task}/message"), &json!({ "text": text }))),
        ["stop", task] => print_reply(client.post(&format!("tasks/{task}/stop"), &json!({}))),
        ["send-now", task] => print_reply(client.post(&format!("tasks/{task}/queue/send"), &json!({}))),
        ["snooze", task, minutes] => print_reply(
            client.post(&format!("tasks/{task}/snooze"), &json!({ "minutes": minutes.parse::<u64>().unwrap_or(0) })),
        ),
        ["task", text] => print_reply(client.post("tasks", &json!({ "text": text }))),
        ["task", text, repo] => print_reply(client.post("tasks", &json!({ "text": text, "repo": repo }))),
        ["voice", file] => voice(&client, file, None),
        ["voice", file, task] => voice(&client, file, Some(task)),
        ["events"] => events(&client, 10),
        ["events", secs] => events(&client, secs.parse().unwrap_or(10)),
        _ => Err("unknown command: see the file's head for usage".into()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

type Done = Result<(), String>;

fn print_reply(reply: std::io::Result<(u16, Value)>) -> Done {
    let (status, body) = reply.map_err(|e| e.to_string())?;
    println!("{status} {}", serde_json::to_string_pretty(&body).unwrap_or_default());
    if status == 200 { Ok(()) } else { Err(format!("status {status}")) }
}

fn show(client: &Client, path: &str) -> Done {
    println!("GET {path}");
    print_reply(client.get(path))
}

/// Every read: the machine, the inbox, the cards, the status, the agents, the routines, each task's conversation, brief and workspace, each
/// terminal there, the changes since 0; then the socket's messages for 3 s.
fn all(client: &Client) -> Done {
    show(client, "machine")?;
    let (_, tasks) = client.get("tasks").map_err(|e| e.to_string())?;
    show(client, "tasks")?;
    show(client, "cards")?;
    show(client, "status")?;
    show(client, "prs")?;
    show(client, "agents")?;
    show(client, "routines")?;
    let ids: Vec<u64> = tasks["tasks"].as_array().into_iter().flatten().filter_map(|t| t["id"].as_u64()).collect();
    for id in ids {
        show(client, &format!("tasks/{id}/conversation"))?;
        show(client, &format!("tasks/{id}/brief"))?;
        let (_, workspace) = client.get(&format!("tasks/{id}/workspace")).map_err(|e| e.to_string())?;
        show(client, &format!("tasks/{id}/workspace"))?;
        let tabs = workspace["panes"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|p| p["tabs"].as_array().into_iter().flatten());
        for tab in tabs.filter(|t| t["kind"] == "terminal") {
            show(client, &format!("terminals/{}", tab["id"]))?;
        }
    }
    show(client, "changes?since=0")?;
    events(client, 3)
}

fn answer(client: &Client, task: &str, ticket: &str, run: &str, answers: &str) -> Done {
    let ticket: u64 = ticket.parse().map_err(|_| "the ticket is a number")?;
    let run: u64 = run.parse().map_err(|_| "the run is a number")?;
    let answers: Value = serde_json::from_str(answers).map_err(|_| "the answers are JSON: [[0],[1,2]]")?;
    let body = json!({ "ticket": ticket, "run": run, "answers": answers });
    print_reply(client.post(&format!("cards/{task}/answer"), &body))
}

/// A WAV clip's words to task `task`, or a new task; how long the Mac took is printed after.
fn voice(client: &Client, file: &str, task: Option<&str>) -> Done {
    let clip = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let path = task.map_or("voice".to_string(), |task| format!("voice?task={task}"));
    let started = Instant::now();
    let reply = client.post_bytes(&path, "audio/wav", &clip);
    let done = print_reply(reply);
    println!("in {} ms", started.elapsed().as_millis());
    done
}

fn events(client: &Client, secs: u64) -> Done {
    let mut events = client.events("").map_err(|e| e.to_string())?;
    let end = Instant::now() + Duration::from_secs(secs);
    println!("events for {secs}s");
    while let Some(left) = end.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) {
        events.set_timeout(Some(left)).map_err(|e| e.to_string())?;
        match events.receive() {
            Ok(message) => println!("{message}"),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => break,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

/// `ls\r` with its escapes as bytes: `\r`, `\n`, `\t`, `\e` (Escape), `\xNN` (ASCII: `\x03` is
/// ⌃C), `\\`. The text goes as a JSON string, so a byte past 0x7f cannot: it is dropped.
fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('e') => out.push('\u{1b}'),
            Some('x') => {
                let hex: String = chars.by_ref().take(2).collect();
                out.extend(u8::from_str_radix(&hex, 16).ok().filter(u8::is_ascii).map(char::from));
            }
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}
