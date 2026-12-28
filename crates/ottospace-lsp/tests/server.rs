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
    Server::start(command, vec!["/w/one".into()], Value::Null).unwrap()
}

fn next(server: &Server) -> Event {
    server.events().recv_timeout(Duration::from_secs(20)).expect("an event")
}

/// The files and folders as the server has them.
fn state(server: &Server) -> Value {
    let asked = server.ask("fake/state", Value::Null);
    loop {
        match next(server) {
            Event::Answer { id, result } if id == asked => return result.unwrap(),
            Event::Ready => {}
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn the_server_has_our_text_whatever_it_counts_in() {
    for role in ["utf8", "utf16", "whole"] {
        let server = start(role);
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
    let state = state(&server);
    assert_eq!(state["docs"], json!({ "file:///w/one/a.ts": [1, "ab"] }));
    assert_eq!(state["folders"], json!([{ "uri": "file:///w/two", "name": "two" }]));
}

#[test]
fn a_second_worktree_joins_the_running_server() {
    let server = start("utf8");
    assert_eq!(next(&server), Event::Ready);
    server.set_folders(vec!["/w/one".into(), "/w/two".into()]);
    assert_eq!(state(&server)["folders"].as_array().map(Vec::len), Some(2));
}

#[test]
fn long_work_is_said_and_then_its_end() {
    let server = start("utf8");
    assert_eq!(next(&server), Event::Ready);
    server.ask("fake/work", Value::Null);
    assert!(matches!(next(&server), Event::Working(Some(title)) if title.text() == "Reading"));
    assert_eq!(next(&server), Event::Working(None));
}

#[test]
fn a_server_asked_to_stop_ends_by_itself() {
    let server = start("utf8");
    assert_eq!(next(&server), Event::Ready);
    server.stop();
    assert!(matches!(next(&server), Event::Exited { code: Some(0), .. }));
}

#[test]
fn one_that_never_answers_is_killed_when_stopped() {
    let server = start("silent");
    server.ask("fake/state", Value::Null);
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
