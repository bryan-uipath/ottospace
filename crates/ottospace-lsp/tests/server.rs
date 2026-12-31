//! `Server` against a made-up one (`tests/fakes/fake.rs`): it has our text whatever it counts in,
//! and one that is late, silent, wrong or gone is said, never waited on.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use ottospace_lsp::client::Event;
use ottospace_lsp::server::Server;
use serde_json::{Value, json};

fn start(role: &str) -> Server {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ottospace-lsp-fake"));
    command.arg(role);
    Server::start(command, vec!["/w/one".into()], [Value::Null, Value::Null], || {}).unwrap()
}

fn next(server: &Server) -> Event {
    server.events().recv_timeout(Duration::from_secs(20)).expect("an event")
}

/// Started, and ready.
fn ready(role: &str) -> Server {
    let server = start(role);
    assert_eq!(next(&server), Event::Ready);
    server
}

/// The files and folders as the server has them.
fn state(server: &Server) -> Value {
    let asked = server.ask("fake/state", Value::Null).expect("ready");
    match next(server) {
        Event::Answer { id, result } if id == asked => result.unwrap(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_server_has_our_text_whatever_it_counts_in() {
    for role in ["utf8", "utf16", "whole"] {
        let server = ready(role);
        let file = Path::new("/w/one/a.ts");
        server.open(file, "typescript", "const é = '😀';\r\nlet x;\n");
        for text in ["const é = '😀😁';\r\nlet x;\n", "const è = '😁';\r\n\r\nlet xy;\n", "", "a\n"] {
            // The question is answered in turn, so the edit before it is in.
            server.edit(file, text);
            assert_eq!(state(&server)["docs"]["file:///w/one/a.ts"][1], text, "{role}");
        }
        server.close(file);
        assert_eq!(state(&server)["docs"], json!({}), "{role}");
    }
}

#[test]
fn a_late_server_gets_what_was_done_meanwhile() {
    let server = start("late");
    server.open(Path::new("/w/one/a.ts"), "typescript", "a");
    server.edit(Path::new("/w/one/a.ts"), "ab");
    server.set_folders(vec!["/w/two".into()]);
    assert_eq!(next(&server), Event::Ready);
    let state = state(&server);
    assert_eq!(state["docs"], json!({ "file:///w/one/a.ts": [1, "ab"] }));
    assert_eq!(state["folders"], json!([{ "uri": "file:///w/two", "name": "two" }]));
}

#[test]
fn a_second_worktree_joins_the_running_server() {
    let server = ready("utf8");
    server.set_folders(vec!["/w/one".into(), "/w/two".into()]);
    assert_eq!(state(&server)["folders"].as_array().map(Vec::len), Some(2));
}

#[test]
fn a_server_asked_to_stop_ends_by_itself() {
    let server = ready("utf8");
    server.stop();
    assert!(matches!(next(&server), Event::Exited { code: Some(0), .. }));
}

#[test]
fn one_that_never_answers_is_killed_when_stopped() {
    let server = start("silent");
    assert_eq!(server.ask("fake/state", Value::Null), None);
    assert!(server.events().recv_timeout(Duration::from_millis(200)).is_err());
    server.stop();
    assert!(matches!(next(&server), Event::Exited { code: None, .. }));
}

#[test]
fn one_that_crashes_says_its_last_words() {
    let server = start("crash");
    let Event::Exited { code, stderr, .. } = next(&server) else { panic!("no exit") };
    assert_eq!((code, stderr.text().trim()), (Some(3), "out of cheese"));
    // Nothing to write to: no panic, no wait.
    server.open(Path::new("/w/one/a.ts"), "typescript", "a");
    server.stop();
}

#[test]
fn one_that_speaks_no_protocol_or_refuses_is_broken_then_gone() {
    for (role, why) in [("wrong", "a header with no length"), ("refuse", "no licence")] {
        let server = start(role);
        assert!(matches!(next(&server), Event::Broken(said) if said.text() == why), "{role}");
        assert!(matches!(next(&server), Event::Exited { .. }), "{role}");
    }
}

#[test]
#[cfg(unix)]
fn one_that_closes_a_pipe_and_runs_on_is_broken_then_gone() {
    for role in ["mute", "deaf"] {
        let server = ready(role);
        // More than a pipe holds, so one that reads no more is found out.
        server.open(Path::new("/w/one/a.ts"), "typescript", &"a".repeat(1 << 20));
        assert!(matches!(next(&server), Event::Broken(_)), "{role}");
        assert!(matches!(next(&server), Event::Exited { code: None, .. }), "{role}");
    }
}

#[test]
#[cfg(unix)]
fn a_process_it_left_holding_its_stdout_does_not_hold_back_the_end() {
    let server = ready("leaves");
    assert!(matches!(next(&server), Event::Exited { code: Some(4), .. }));
}
