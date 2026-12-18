//! The transport over loopback, a made-up shell answering: every route, the change feed, the
//! WebSocket's pushes and messages.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ottospace_remote::client::Client;
use ottospace_remote::server::{Ask, Config, Reply, Server};
use serde_json::{Value, json};

/// What the made-up shell holds: a tasks list's version and a terminal's, and what it was sent.
#[derive(Default)]
struct Shell {
    tasks: u64,
    screen: u64,
    sent: Vec<Ask>,
    /// The device may only read: no `answer`, no `start`.
    read_only: bool,
}

fn answer(shell: &mut Shell, ask: Ask) -> Reply {
    shell.sent.push(ask.clone());
    match ask {
        Ask::Observe => Reply::Digest(vec![("tasks".into(), shell.tasks), ("terminal/5".into(), shell.screen)]),
        Ask::Machine if shell.read_only => Reply::Json(200, json!({ "grants": { "read": true } })),
        Ask::Machine => Reply::Json(200, json!({ "grants": { "read": true, "answer": true, "control": true } })),
        Ask::Tasks => Reply::Json(200, json!({ "tasks": [{ "id": 1, "version": shell.tasks }] })),
        Ask::Cards => Reply::Json(200, json!({ "cards": [] })),
        Ask::Prs => Reply::Json(200, json!({ "repos": [{ "name": "app", "read": false, "prs": [] }] })),
        Ask::Agents => Reply::Json(200, json!({ "agents": [{ "task": 1, "state": "working" }] })),
        Ask::Routines => Reply::Json(200, json!({ "on": true, "routines": [{ "name": "ci", "armed": "on" }] })),
        Ask::Conversation(1) => Reply::Json(200, json!({ "task": 1, "entries": [] })),
        Ask::ToolCalls { task: 1, group: 4 } => Reply::Json(200, json!({ "task": 1, "group": 4, "calls": [] })),
        Ask::Workspace(1) => Reply::Json(200, json!({ "task": 1, "panes": [] })),
        Ask::City(1) => Reply::Json(200, json!({ "task": 1, "ready": true, "boxes": [] })),
        Ask::Terminal(5) => Reply::Json(200, json!({ "pane": 5, "cols": 80, "rows": 24, "version": shell.screen })),
        Ask::Answer { ticket: 7, .. } => Reply::Json(200, json!({ "answered": true })),
        Ask::Answer { .. } => Reply::Json(409, json!({ "error": "stale" })),
        Ask::Input { pane: 5, .. } => Reply::Json(200, json!({ "typed": true })),
        Ask::Message { task: 1, .. } => Reply::Json(200, json!({ "sent": true })),
        Ask::Message { .. } => Reply::Json(404, json!({ "error": "not found" })),
        Ask::Stop(1) => Reply::Json(200, json!({ "stopped": true })),
        Ask::QueueSend(1) => Reply::Json(409, json!({ "error": "nothing to send now" })),
        Ask::Snooze { task: 1, minutes } => Reply::Json(200, json!({ "snoozed": true, "until": minutes * 60_000 })),
        Ask::NewTask { .. } => Reply::Json(200, json!({ "task": 2 })),
        // As the shell: the words beside its reply, a secret in them hidden by its gate.
        Ask::Say { text, .. } => match routed(&text) {
            Reply::Json(status, mut body) => {
                body["text"] = text.replace("s3cret", "[hidden]").into();
                Reply::Json(status, body)
            }
            reply => reply,
        },
        Ask::Status => Reply::Json(200, json!({ "needs_you": 1, "usage": null })),
        Ask::Brief(1) => Reply::Json(200, json!({ "task": 1, "needs": "Choose: merge or wait", "summary": null })),
        _ => Reply::Json(404, json!({ "error": "Not Found" })),
    }
}

fn start() -> (Server, Client, Arc<Mutex<Shell>>) {
    let (calls, asked) = channel::<ottospace_remote::server::Call>();
    let shell = Arc::new(Mutex::new(Shell::default()));
    let answering = shell.clone();
    thread::spawn(move || {
        for call in asked {
            let reply = answer(&mut answering.lock().unwrap(), call.ask);
            let _ = call.reply.send(reply);
        }
    });
    let addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let config = Config { addrs: vec![addr], token: "s3cret".into(), epoch: "e1".into(), transcribe: transcriber() };
    let server = Server::start(config, calls, |_| {}).expect("listens");
    let client = Client::new(&format!("http://{}/v1/s3cret", server.addrs()[0])).unwrap();
    (server, client, shell)
}

/// A made-up recogniser: a clip of silence is no words, one sample of 1 fails, one of 2 takes a
/// second (or until the listener stops), anything else says how many samples it heard.
fn transcriber() -> ottospace_remote::server::Transcribe {
    Arc::new(|samples: &[i16], stop: &std::sync::atomic::AtomicBool| match samples {
        [1] => Err("the speech model is not installed".into()),
        [2] => {
            let until = Instant::now() + Duration::from_secs(1);
            while Instant::now() < until && !stop.load(std::sync::atomic::Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(10));
            }
            Ok("slow".into())
        }
        _ if samples.iter().all(|s| *s == 0) => Ok("  ".into()),
        _ => Ok(format!("heard {} samples", samples.len())),
    })
}

#[test]
fn every_route_answers_with_the_shells_json_its_count_and_epoch() {
    let (_server, client, shell) = start();
    let (status, machine) = client.get("machine").unwrap();
    assert_eq!((status, machine["protocol"].as_str(), machine["epoch"].as_str()), (200, Some("dev-1"), Some("e1")));
    assert_eq!(machine["grants"]["answer"], true);
    for (path, key) in [
        ("tasks", "tasks"),
        ("cards", "cards"),
        ("prs", "repos"),
        ("agents", "agents"),
        ("routines", "routines"),
        ("tasks/1/conversation", "entries"),
        ("tasks/1/workspace", "panes"),
        ("tasks/1/city", "boxes"),
    ] {
        let (status, body) = client.get(path).unwrap();
        assert_eq!(status, 200, "{path}");
        assert!(body.get(key).is_some() && body["seq"].is_u64(), "{path}: {body}");
    }
    assert_eq!(client.get("terminals/5").unwrap().1["cols"], 80);
    assert_eq!(client.get("tasks/2/conversation").unwrap().0, 404);
    assert_eq!(client.get("tasks/2/city").unwrap().0, 404);
    // Writes: the shell gets what was posted.
    let (status, _) =
        client.post("cards/1/answer", &json!({ "ticket": 7, "run": 2, "answers": [[0], [1, 2]] })).unwrap();
    assert_eq!(status, 200);
    assert_eq!(client.post("cards/1/answer", &json!({ "ticket": 6, "run": 2, "answers": [[0]] })).unwrap().0, 409);
    assert_eq!(client.post("cards/1/answer", &json!({ "answers": "no" })).unwrap().0, 400);
    // An answer names the run of the agent that asked: without it, no answer.
    assert_eq!(client.post("cards/1/answer", &json!({ "ticket": 7, "answers": [[0]] })).unwrap().0, 400);
    assert_eq!(client.post("terminals/5/input", &json!({ "text": "ls\r" })).unwrap().0, 200);
    let sent = shell.lock().unwrap().sent.clone();
    assert!(sent.contains(&Ask::Answer { task: 1, ticket: 7, run: 2, answers: vec![vec![0], vec![1, 2]] }));
    assert!(sent.contains(&Ask::Input { pane: 5, text: "ls\r".into() }));
    // Another token is no path at all; another method is not allowed.
    let stranger = Client::new(&format!("http://{}/v1/guess", _server.addrs()[0])).unwrap();
    assert_eq!(stranger.get("tasks").unwrap().0, 404);
    assert_eq!(client.post("tasks", &json!({})).unwrap().0, 400);
    assert_eq!(client.get("tasks/1/message").unwrap().0, 405);
    assert_eq!(client.get("events").unwrap().0, 426);
}

#[test]
fn a_message_and_a_new_task_reach_the_shell() {
    let (_server, client, shell) = start();
    assert_eq!(
        client.post("tasks/1/message", &json!({ "text": "go on" })).unwrap(),
        (200, json!({ "sent": true, "seq": 0, "epoch": "e1" }))
    );
    assert_eq!(client.post("tasks/9/message", &json!({ "text": "go on" })).unwrap().0, 404);
    assert_eq!(client.post("tasks/1/message", &json!({ "words": "go on" })).unwrap().0, 400);
    assert_eq!(client.post("tasks", &json!({ "text": "fix it", "repo": "app" })).unwrap().1["task"], 2);
    assert_eq!(client.post("tasks", &json!({ "text": "fix it", "repo": 3 })).unwrap().0, 400);
    let sent = shell.lock().unwrap().sent.clone();
    assert!(sent.contains(&Ask::Message { task: 1, text: "go on".into() }));
    assert!(sent.contains(&Ask::NewTask { text: "fix it".into(), repo: Some("app".into()) }));
}

#[test]
fn a_stop_a_send_now_and_a_snooze_reach_the_shell() {
    let (_server, client, shell) = start();
    assert_eq!(client.post("tasks/1/stop", &json!({})).unwrap().1["stopped"], true);
    assert_eq!(client.post("tasks/9/stop", &json!({})).unwrap().0, 404);
    // The shell's refusal, as it says it.
    let (status, body) = client.post("tasks/1/queue/send", &json!({})).unwrap();
    assert_eq!((status, &body["error"]), (409, &json!("nothing to send now")));
    assert_eq!(client.post("tasks/1/snooze", &json!({ "minutes": 30 })).unwrap().1["until"], 1_800_000);
    for minutes in [json!(0), json!(10_081), json!("30"), json!(1.5)] {
        assert_eq!(client.post("tasks/1/snooze", &json!({ "minutes": minutes })).unwrap().0, 400, "{minutes}");
    }
    assert_eq!(client.post("tasks/1/snooze", &json!({})).unwrap().0, 400);
    let sent = shell.lock().unwrap().sent.clone();
    assert!(sent.contains(&Ask::Stop(1)) && sent.contains(&Ask::QueueSend(1)));
    assert!(sent.contains(&Ask::Snooze { task: 1, minutes: 30 }));
}

#[test]
fn a_tasks_changes_and_a_files_diff_reach_the_shell_its_path_decoded() {
    let (_server, client, shell) = start();
    assert_eq!(client.get("tasks/1/changes").unwrap().0, 404, "the made-up shell has none");
    assert_eq!(client.get("tasks/1/changes/file?path=src%2Fa%20b.rs").unwrap().0, 404);
    assert_eq!(client.get("tasks/1/changes/file").unwrap().0, 400);
    let sent = shell.lock().unwrap().sent.clone();
    assert!(sent.contains(&Ask::TaskChanges(1)));
    assert!(sent.contains(&Ask::TaskChangesFile { task: 1, path: "src/a b.rs".into() }));
}

#[test]
fn a_spoken_clip_is_heard_on_the_mac_then_sent_or_filed() {
    use ottospace_remote::wav;
    let (_server, client, shell) = start();
    let clip = wav::file(&[5; 1600]);
    let voice = |path: &str, kind: &str, bytes: &[u8]| client.post_bytes(path, kind, bytes).unwrap();
    // To a task: its words go as a message.
    let (status, body) = voice("voice?task=1", "audio/wav", &clip);
    assert_eq!(
        (status, &body["text"], &body["task"], &body["created"]),
        (200, &json!("heard 1600 samples"), &json!(1), &json!(false))
    );
    // Without one: a new task of them.
    let (_, body) = voice("voice", "audio/x-wav; codecs=1", &clip);
    assert_eq!((&body["task"], &body["created"]), (&json!(2), &json!(true)));
    let sent = shell.lock().unwrap().sent.clone();
    assert!(sent.contains(&Ask::Message { task: 1, text: "heard 1600 samples".into() }));
    assert!(sent.contains(&Ask::NewTask { text: "heard 1600 samples".into(), repo: None }));
    // Refused once heard: the words come back with the error, so the device keeps them.
    let (status, body) = voice("voice?task=9", "audio/wav", &clip);
    assert_eq!((status, &body["text"]), (404, &json!("heard 1600 samples")));
    // Not WAV, the wrong format, too long, silent, or the recogniser missing: said, nothing sent.
    let before = shell.lock().unwrap().sent.len();
    assert_eq!(voice("voice", "application/json", &clip).0, 415);
    assert_eq!(voice("voice", "audio/wav", b"RIFF....WAVEjunk").0, 400);
    let mut stereo = clip.clone();
    stereo[22] = 2;
    assert_eq!(voice("voice", "audio/wav", &stereo).0, 422);
    assert_eq!(voice("voice", "audio/wav", &wav::file(&vec![5; wav::MAX_SECONDS * 16_000 + 1])).0, 413);
    assert_eq!(voice("voice", "audio/wav", &wav::file(&[0; 100])), (422, json!({ "error": "heard no words" })));
    let (status, body) = voice("voice", "audio/wav", &wav::file(&[1]));
    assert_eq!((status, body["error"].as_str()), (503, Some("the speech model is not installed")));
    let asked = shell.lock().unwrap().sent[before..].iter().filter(|ask| **ask != Ask::Observe).count();
    assert_eq!(asked, 0, "nothing reached the shell");
    // A minute's body is read whole; any other route keeps its small limit.
    let big = vec![b'x'; ottospace_remote::http::MAX_BODY + 1];
    assert_eq!(client.post_bytes("tasks/1/message", "application/json", &big).unwrap().0, 413);
}

/// A made-up router: the decision for each of the words the test says.
fn routed(text: &str) -> Reply {
    let decision = |decision: Value| Reply::Json(200, json!({ "decision": decision, "apply": true }));
    match text {
        "go on" | "heard 1600 samples" => decision(json!({ "do": "message", "task": 1, "text": "go on" })),
        "the pass is s3cret" => decision(json!({ "do": "message", "task": 1, "text": "the pass is [hidden]" })),
        "to nine" => decision(json!({ "do": "message", "task": 9, "text": "go on" })),
        // To a task not looked at: proposed, never applied.
        "tell the other one" => Reply::Json(
            200,
            json!({ "decision": { "do": "message", "task": 1, "text": "tell the other one" }, "apply": false }),
        ),
        "fix the login" => Reply::Json(
            200,
            json!({ "decision": { "do": "new_task", "title": "Fix the login", "text": "fix the login",
                "repo": "app", "agent": null, "priority": null }, "line": "Fix the login\nfix the login",
                "apply": true }),
        ),
        "deny" => Reply::Json(403, json!({ "error": "starting tasks is off", "decision": { "do": "new_task" } })),
        "fail" => Reply::Json(503, json!({ "error": "the agent CLI took too long" })),
        "summarize this" => Reply::Json(
            200,
            json!({ "decision": { "do": "reply", "task": 1, "text": "It waits on you." }, "apply": false,
                "show": { "action": "reply", "task": 1, "title": "Rebase it", "text": "It waits on you." } }),
        ),
        _ => decision(json!({ "do": "none", "why": "nothing asked" })),
    }
}

#[test]
fn said_words_are_routed_then_sent_filed_or_kept() {
    use ottospace_remote::server::SayContext;
    use ottospace_remote::wav;
    let (_server, client, shell) = start();
    // A message to the task looked at.
    let (status, body) = client.post("say", &json!({ "text": "go on", "context": { "task": 1 } })).unwrap();
    assert_eq!(status, 200);
    assert_eq!(
        (&body["did"], &body["task"], &body["created"], &body["text"]),
        (&json!("message"), &json!(1), &json!(false), &json!("go on"))
    );
    assert_eq!(body["decision"]["do"], "message");
    // A new task, its line filed with its repository.
    let (_, body) = client.post("say", &json!({ "text": "fix the login" })).unwrap();
    assert_eq!((&body["did"], &body["task"], &body["created"]), (&json!("new_task"), &json!(2), &json!(true)));
    // Nothing asked: the words kept.
    let (status, body) = client.post("say", &json!({ "text": "hello there" })).unwrap();
    assert_eq!((status, &body["did"], &body["text"]), (200, &json!("none"), &json!("hello there")));
    let sent = shell.lock().unwrap().sent.clone();
    assert!(sent.contains(&Ask::Message { task: 1, text: "go on".into() }));
    assert!(sent.contains(&Ask::NewTask { text: "Fix the login\nfix the login".into(), repo: Some("app".into()) }));
    let context = SayContext { task: Some(1), ..SayContext::default() };
    assert!(sent.contains(&Ask::Say { text: "go on".into(), context, propose: false }));
    // A secret in the words: hidden in the reply, said whole to the task's agent.
    let (_, body) = client.post("say", &json!({ "text": "the pass is s3cret", "context": { "task": 1 } })).unwrap();
    assert!(!body.to_string().contains("s3cret"), "{body}");
    assert_eq!((&body["did"], &body["text"]), (&json!("message"), &json!("the pass is [hidden]")));
    assert!(shell.lock().unwrap().sent.contains(&Ask::Message { task: 1, text: "the pass is s3cret".into() }));
    // A reply: its words and what to show come back, nothing carried out.
    let (status, body) = client.post("say", &json!({ "text": "summarize this" })).unwrap();
    assert_eq!((status, &body["did"], &body["show"]["title"]), (200, &json!("reply"), &json!("Rebase it")));
    assert_eq!(
        client.post("say?propose=1", &json!({ "text": "summarize this" })).unwrap().1["show"]["action"],
        "reply"
    );
    // Proposed: the decision alone, nothing carried out.
    let before = shell.lock().unwrap().sent.len();
    let (status, body) = client.post("say?propose=1", &json!({ "text": "fix the login" })).unwrap();
    assert_eq!((status, &body["decision"]["do"], body.get("did")), (200, &json!("new_task"), None));
    let asked_since = |before: usize| -> Vec<Ask> {
        let sent = shell.lock().unwrap().sent[before..].to_vec();
        sent.into_iter().filter(|a| !matches!(a, Ask::Observe | Ask::Machine)).collect()
    };
    let after = asked_since(before);
    assert!(matches!(after.as_slice(), [Ask::Say { propose: true, .. }]), "{after:?}");
    // A message to a task not looked at: the decision, for the device to confirm; nothing sent.
    let before = shell.lock().unwrap().sent.len();
    let (status, body) = client.post("say", &json!({ "text": "tell the other one" })).unwrap();
    assert_eq!((status, &body["did"], &body["decision"]["task"]), (200, &json!("none"), &json!(1)));
    assert!(matches!(asked_since(before).as_slice(), [Ask::Say { .. }]));
    // Refused by the task, the grants, or the router: the words and decision come back.
    let (status, body) = client.post("say", &json!({ "text": "to nine" })).unwrap();
    assert_eq!((status, &body["text"], &body["decision"]["task"]), (404, &json!("to nine"), &json!(9)));
    let (status, body) = client.post("say", &json!({ "text": "deny" })).unwrap();
    assert_eq!((status, &body["text"], &body["decision"]["do"]), (403, &json!("deny"), &json!("new_task")));
    let (status, body) = client.post("say", &json!({ "text": "fail" })).unwrap();
    assert_eq!((status, &body["text"]), (503, &json!("fail")));
    // A clip: heard, its context in the query.
    let clip = wav::file(&[5; 1600]);
    let (status, body) = client.post_bytes("say?task=1&note=the+red+one", "audio/wav", &clip).unwrap();
    assert_eq!((status, &body["did"], &body["text"]), (200, &json!("message"), &json!("heard 1600 samples")));
    let context = SayContext { task: Some(1), note: Some("the red one".into()), ..SayContext::default() };
    assert!(shell.lock().unwrap().sent.contains(&Ask::Say {
        text: "heard 1600 samples".into(),
        context,
        propose: false
    }));
    // Bad bodies: nothing routed.
    let before = shell.lock().unwrap().sent.len();
    assert_eq!(client.post("say", &json!({ "text": "  " })).unwrap().0, 400);
    assert_eq!(client.post("say", &json!({ "text": "x", "context": { "task": "one" } })).unwrap().0, 400);
    assert_eq!(client.post("say", &json!({ "text": "x".repeat(4001) })).unwrap().0, 413);
    assert_eq!(client.post_bytes("say?task=x", "audio/wav", &clip).unwrap().0, 400);
    assert_eq!(client.post_bytes("say", "audio/wav", &wav::file(&[0; 100])).unwrap().0, 422);
    // A device that may neither message nor start: refused before its clip is heard, proposal or not.
    shell.lock().unwrap().read_only = true;
    assert_eq!(client.post("say", &json!({ "text": "go on" })).unwrap().0, 403);
    assert_eq!(client.post("say?propose=1", &json!({ "text": "go on" })).unwrap().0, 403);
    assert_eq!(client.post_bytes("say", "audio/wav", &wav::file(&[1])).unwrap().0, 403, "not heard: 503 if it were");
    assert_eq!(asked_since(before), vec![], "nothing reached the shell");
}

#[test]
fn changes_waits_for_a_change_and_names_its_topics() {
    let (_server, client, shell) = start();
    let (_, first) = client.get("changes?since=0").unwrap();
    let seq = first["seq"].as_u64().unwrap();
    assert_eq!(first["changed"], json!(["tasks", "terminal/5"]));
    // Nothing since: the wait runs out.
    let started = Instant::now();
    let (_, none) = client.get(&format!("changes?since={seq}&wait=300")).unwrap();
    assert!(started.elapsed() >= Duration::from_millis(300));
    assert_eq!((none["changed"].clone(), none["resync"].clone()), (json!([]), json!(false)));
    // A change while it waits ends the wait.
    let changer = shell.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        changer.lock().unwrap().tasks += 1;
    });
    let started = Instant::now();
    let (_, moved) = client.get(&format!("changes?since={seq}&wait=5000")).unwrap();
    assert!(started.elapsed() < Duration::from_secs(4));
    assert_eq!((moved["changed"].clone(), moved["seq"].as_u64()), (json!(["tasks"]), Some(seq + 1)));
    // Another run's epoch, or a count past this one's: read everything again.
    assert_eq!(client.get(&format!("changes?since={seq}&epoch=e0")).unwrap().1["resync"], true);
    assert_eq!(client.get("changes?since=999").unwrap().1["resync"], true);
}

#[test]
fn the_socket_pushes_changes_with_a_terminals_screen_and_takes_input() {
    let (_server, client, shell) = start();
    let mut events = client.events("").unwrap();
    events.set_timeout(Some(Duration::from_secs(5))).unwrap();
    let hello = events.receive().unwrap();
    assert_eq!((hello["type"].as_str(), hello["epoch"].as_str()), (Some("hello"), Some("e1")));
    let seq = hello["seq"].as_u64().unwrap();
    shell.lock().unwrap().screen += 1;
    let changes = events.receive().unwrap();
    assert_eq!((changes["type"].as_str(), changes["changed"].clone()), (Some("changes"), json!(["terminal/5"])));
    assert_eq!(changes["seq"].as_u64(), Some(seq + 1));
    let screen = events.receive().unwrap();
    assert_eq!((screen["type"].as_str(), screen["pane"].as_u64()), (Some("terminal"), Some(5)));
    assert_eq!(screen["screen"]["version"], 1);
    // A device's messages, answered by id.
    events.send(&json!({ "op": "input", "id": 1, "pane": 5, "text": "q" })).unwrap();
    let reply = next_of(&mut events, "reply");
    assert_eq!((reply["id"].as_u64(), reply["status"].as_u64()), (Some(1), Some(200)));
    events.send(&json!({ "op": "answer", "id": "a", "task": 1, "ticket": 6, "run": 2, "answers": [[0]] })).unwrap();
    assert_eq!(next_of(&mut events, "reply")["status"], 409);
    events.send(&json!({ "op": "message", "id": 4, "task": 1, "text": "go on" })).unwrap();
    assert_eq!(next_of(&mut events, "reply")["body"], json!({ "sent": true }));
    events.send(&json!({ "op": "task", "id": 5, "text": "fix it" })).unwrap();
    assert_eq!(next_of(&mut events, "reply")["body"], json!({ "task": 2 }));
    events.send(&json!({ "op": "shell", "id": 3 })).unwrap();
    assert_eq!(next_of(&mut events, "reply")["status"], 400);
    assert!(shell.lock().unwrap().sent.contains(&Ask::Input { pane: 5, text: "q".into() }));
}

#[test]
fn a_stopped_server_closes_its_port() {
    let (server, client, _) = start();
    let addr = server.addrs()[0];
    assert_eq!(client.get("tasks").unwrap().0, 200);
    drop(server);
    assert!(std::net::TcpStream::connect(addr).is_err(), "closed once dropped");
    // Its port is free at once: a restart (a setting changed) binds it again.
    let config = Config { addrs: vec![addr], token: "s3cret".into(), epoch: "e2".into(), transcribe: transcriber() };
    assert!(Server::start(config, channel().0, |_| {}).is_ok());
}

fn next_of(events: &mut ottospace_remote::client::Events, kind: &str) -> Value {
    loop {
        let message = events.receive().unwrap();
        if message["type"] == kind {
            return message;
        }
    }
}

#[test]
fn status_is_a_read_stamped_like_the_rest() {
    let (_server, client, _) = start();
    assert_eq!(client.get("status").unwrap(), (200, json!({ "needs_you": 1, "usage": null, "seq": 0, "epoch": "e1" })));
    assert_eq!(client.post("status", &json!({})).unwrap().0, 405);
}

#[test]
fn a_tools_rows_calls_are_read_by_its_group() {
    let (_server, client, shell) = start();
    let (status, body) = client.get("tasks/1/conversation/tools/4").unwrap();
    assert_eq!((status, &body["group"], &body["epoch"]), (200, &json!(4), &json!("e1")));
    assert_eq!(client.get("tasks/1/conversation/tools/5").unwrap().0, 404);
    assert!(shell.lock().unwrap().sent.contains(&Ask::ToolCalls { task: 1, group: 4 }));
}

#[test]
fn a_tasks_brief_is_read_as_the_shell_holds_it() {
    let (_server, client, shell) = start();
    let (status, body) = client.get("tasks/1/brief").unwrap();
    assert_eq!((status, &body["needs"], &body["epoch"]), (200, &json!("Choose: merge or wait"), &json!("e1")));
    assert_eq!(client.get("tasks/9/brief").unwrap().0, 404);
    assert_eq!(client.post("tasks/1/brief", &json!({})).unwrap().0, 405);
    assert!(shell.lock().unwrap().sent.contains(&Ask::Brief(1)));
}

/// `request` as it is written, and the reply's status line.
fn raw(addr: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut status = String::new();
    BufReader::new(stream).read_line(&mut status).unwrap();
    status.trim_end().to_string()
}

#[test]
fn a_socket_needs_the_whole_upgrade() {
    let (server, _, _) = start();
    let addr = server.addrs()[0];
    let ask = |headers: &str| raw(addr, &format!("GET /v1/s3cret/events HTTP/1.1\r\nHost: h\r\n{headers}\r\n"));
    let key = "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n";
    let whole = format!("Upgrade: websocket\r\nConnection: keep-alive, Upgrade\r\n{key}Sec-WebSocket-Version: 13\r\n");
    assert!(ask(&whole).starts_with("HTTP/1.1 101"), "{}", ask(&whole));
    assert!(ask(&format!("Upgrade: websocket\r\n{key}Sec-WebSocket-Version: 13\r\n")).starts_with("HTTP/1.1 426"));
    assert!(ask(&format!("Connection: Upgrade\r\n{key}Sec-WebSocket-Version: 13\r\n")).starts_with("HTTP/1.1 426"));
    let upgrade = "Upgrade: websocket\r\nConnection: Upgrade\r\n";
    assert!(ask(&format!("{upgrade}{key}")).starts_with("HTTP/1.1 400"), "no version");
    assert!(ask(&format!("{upgrade}{key}Sec-WebSocket-Version: 8\r\n")).starts_with("HTTP/1.1 400"));
    assert!(ask(&format!("{upgrade}Sec-WebSocket-Version: 13\r\n")).starts_with("HTTP/1.1 400"), "no key");
}

#[test]
fn a_frame_against_the_protocol_closes_the_socket_saying_so() {
    use ottospace_remote::ws;
    let (server, _, _) = start();
    let mut stream = TcpStream::connect(server.addrs()[0]).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let head = "GET /v1/s3cret/events HTTP/1.1\r\nHost: h\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";
    stream.write_all(head.as_bytes()).unwrap();
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line.trim_end().is_empty() {
            break;
        }
    }
    // 5 bytes said in two: not the fewest.
    stream.write_all(&[0x81, 0x80 | 126, 0, 5, 0, 0, 0, 0, b'h', b'e', b'l', b'l', b'o']).unwrap();
    // Its close names 1002, after the hello and whatever came first.
    let close = loop {
        let (opcode, payload) = raw_frame(&mut reader);
        if opcode == ws::CLOSE {
            break payload;
        }
    };
    assert_eq!(close, ws::PROTOCOL_ERROR.to_be_bytes());
}

/// One unmasked frame from the Mac: its opcode and payload.
fn raw_frame(from: &mut impl Read) -> (u8, Vec<u8>) {
    let mut head = [0u8; 2];
    from.read_exact(&mut head).unwrap();
    let len = match head[1] & 0x7f {
        126 => {
            let mut n = [0u8; 2];
            from.read_exact(&mut n).unwrap();
            usize::from(u16::from_be_bytes(n))
        }
        127 => {
            let mut n = [0u8; 8];
            from.read_exact(&mut n).unwrap();
            u64::from_be_bytes(n) as usize
        }
        n => usize::from(n),
    };
    let mut payload = vec![0u8; len];
    from.read_exact(&mut payload).unwrap();
    (head[0] & 0x0f, payload)
}

#[test]
fn a_socket_opened_after_a_snapshot_sends_what_changed_since_it() {
    let (_server, client, shell) = start();
    // Observed once (a long poll), then a snapshot at that count; a change lands before the socket.
    client.get("changes?since=0").unwrap();
    let seq = client.get("tasks").unwrap().1["seq"].as_u64().unwrap();
    shell.lock().unwrap().tasks += 1;
    let mut events = client.events(&format!("since={seq}&epoch=e1")).unwrap();
    events.set_timeout(Some(Duration::from_secs(5))).unwrap();
    assert_eq!(events.receive().unwrap()["type"], "hello");
    let changes = events.receive().unwrap();
    assert_eq!((changes["type"].as_str(), changes["changed"].clone()), (Some("changes"), json!(["tasks"])));
    assert_eq!(changes["resync"], false);
    // Another run's epoch, or a count ahead: read everything again.
    for query in ["since=0&epoch=e0".to_string(), format!("since={}", seq + 99)] {
        let mut events = client.events(&query).unwrap();
        events.set_timeout(Some(Duration::from_secs(5))).unwrap();
        assert_eq!(events.receive().unwrap()["type"], "hello");
        assert_eq!(events.receive().unwrap()["resync"], true, "{query}");
    }
}

#[test]
fn one_clip_is_heard_at_a_time_the_next_refused_at_once() {
    use ottospace_remote::wav;
    let (_server, client, _) = start();
    let slow = client.clone();
    let first = thread::spawn(move || slow.post_bytes("voice?task=1", "audio/wav", &wav::file(&[2])).unwrap());
    thread::sleep(Duration::from_millis(300));
    let started = Instant::now();
    let (status, body) = client.post_bytes("voice?task=1", "audio/wav", &wav::file(&[5; 100])).unwrap();
    assert_eq!(status, 503, "{body}");
    assert!(started.elapsed() < Duration::from_millis(500), "at once, not after the first");
    assert_eq!(first.join().unwrap().1["text"], "slow");
    // Heard, the next is.
    assert_eq!(client.post_bytes("voice?task=1", "audio/wav", &wav::file(&[5; 100])).unwrap().0, 200);
}

#[test]
fn a_stopped_listener_answers_no_wait_and_no_clip_it_took() {
    use ottospace_remote::wav;
    let (server, client, _) = start();
    let seq = client.get("changes?since=0").unwrap().1["seq"].as_u64().unwrap();
    let (waits, clip) = (client.clone(), client.clone());
    let polled = thread::spawn(move || waits.get(&format!("changes?since={seq}&wait=20000")));
    let heard = thread::spawn(move || clip.post_bytes("voice?task=1", "audio/wav", &wav::file(&[2])));
    thread::sleep(Duration::from_millis(300));
    let stopped = Instant::now();
    drop(server);
    // Closed, not answered 200.
    assert!(polled.join().unwrap().is_err_or_not(200));
    assert!(heard.join().unwrap().is_err_or_not(200));
    assert!(stopped.elapsed() < Duration::from_secs(2));
}

trait NotOk {
    fn is_err_or_not(&self, status: u16) -> bool;
}

impl NotOk for std::io::Result<(u16, Value)> {
    fn is_err_or_not(&self, status: u16) -> bool {
        self.as_ref().map_or(true, |(got, _)| *got != status)
    }
}

#[test]
fn the_client_bounds_a_replys_head_and_body_before_it_makes_room() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for (n, stream) in listener.incoming().enumerate() {
            let Ok(mut stream) = stream else { return };
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let reply = match n {
                0 => "HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551615\r\n\r\n".to_string(),
                _ => format!("HTTP/1.1 200 OK\r\nX: {}\r\n\r\n", "a".repeat(32 << 10)),
            };
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    let client = Client::new(&format!("http://{addr}/v1/t")).unwrap();
    assert!(client.get("tasks").is_err(), "a body of 2^64 bytes");
    assert!(client.get("tasks").is_err(), "a head of 32 KB");
}

#[test]
fn a_rebind_keeps_the_addresses_kept_and_says_which_new_one_failed() {
    let (mut server, client, _) = start();
    let kept = server.addrs()[0];
    let asked: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let mut events = client.events("").unwrap();
    events.set_timeout(Some(Duration::from_secs(5))).unwrap();
    let epoch = events.receive().unwrap()["epoch"].clone();
    // A port already taken: that one fails, the one kept is left alone (its socket too).
    let taken = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let _holder = TcpListener::bind(taken);
    let failed = server.rebind(&[asked, taken]);
    assert_eq!(failed.iter().map(|(addr, _)| *addr).collect::<Vec<_>>(), [taken]);
    assert_eq!(server.addrs(), [kept]);
    assert_eq!(client.get("machine").unwrap().1["epoch"], epoch);
    events.send(&json!({ "op": "input", "id": 1, "pane": 5, "text": "q" })).unwrap();
    assert_eq!(next_of(&mut events, "reply")["status"], 200, "the socket stays");
    // Gone from the list: closed.
    let other: SocketAddr = "[::1]:0".parse().unwrap();
    assert!(server.rebind(&[other]).is_empty());
    assert!(TcpStream::connect(kept).is_err());
    assert_eq!(server.addrs().len(), 1);
}

#[test]
fn an_address_dropped_closes_what_it_took_the_kept_ones_stay() {
    let (calls, asked) = channel::<ottospace_remote::server::Call>();
    let shell = Arc::new(Mutex::new(Shell::default()));
    let answering = shell.clone();
    thread::spawn(move || {
        for call in asked {
            let _ = call.reply.send(answer(&mut answering.lock().unwrap(), call.ask));
        }
    });
    let (v4, v6): (SocketAddr, SocketAddr) = ("127.0.0.1:0".parse().unwrap(), "[::1]:0".parse().unwrap());
    let config = Config { addrs: vec![v4, v6], token: "s3cret".into(), epoch: "e1".into(), transcribe: transcriber() };
    let mut server = Server::start(config, calls, |_| {}).expect("listens");
    let socket = |addr: SocketAddr| {
        let client = Client::new(&format!("http://{addr}/v1/s3cret")).unwrap();
        let mut events = client.events("").unwrap();
        events.set_timeout(Some(Duration::from_secs(5))).unwrap();
        assert_eq!(events.receive().unwrap()["type"], "hello");
        events
    };
    let (mut kept, mut dropped) = (socket(server.addrs()[0]), socket(server.addrs()[1]));
    assert!(server.rebind(&[v4]).is_empty());
    // Closed, not timed out: a timeout would say it stayed open.
    let closed = dropped.receive().map_err(|e| e.kind());
    assert!(
        matches!(closed, Err(kind) if !matches!(kind, std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)),
        "{closed:?}"
    );
    kept.send(&json!({ "op": "input", "id": 1, "pane": 5, "text": "q" })).unwrap();
    assert_eq!(next_of(&mut kept, "reply")["status"], 200, "the kept address's socket stays");
}

/// The whole reply to `GET <path>`, headers and body.
fn fetched(addr: SocketAddr, path: &str) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: h\r\n\r\n").as_bytes()).unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

#[test]
fn the_phones_page_and_its_script_are_served_with_its_token_alone() {
    let (server, _, shell) = start();
    let addr = server.addrs()[0];
    let page = fetched(addr, "/v1/s3cret/");
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
    assert!(page.contains("Content-Type: text/html; charset=utf-8\r\n"), "{page}");
    // No Referer leaks the token; nothing from elsewhere runs; no frame holds it.
    assert!(page.contains("Referrer-Policy: no-referrer\r\n"), "{page}");
    assert!(page.contains("script-src 'self'") && page.contains("frame-ancestors 'none'"), "{page}");
    assert!(page.contains("<script src=\"app.js\"></script>"), "{page}");
    let script = fetched(addr, "/v1/s3cret/app.js");
    assert!(script.starts_with("HTTP/1.1 200") && script.contains("Content-Type: text/javascript"), "{script}");
    assert!(fetched(addr, "/v1/nope/").starts_with("HTTP/1.1 404"));
    assert!(fetched(addr, "/v1/nope/app.js").starts_with("HTTP/1.1 404"));
    // Static: the shell was asked nothing.
    assert!(shell.lock().unwrap().sent.is_empty());
}
