//! A made-up language server. Its first argument is how it behaves; `fake/state` answers with the
//! files and folders as it has them.

use std::collections::BTreeMap;
use std::io::{Read, Write};

use ottospace_lsp::frame::{Frames, framed};
use ottospace_lsp::position::{Encoding, Position, byte};
use serde_json::{Value, json};

fn say(message: Value) {
    let mut out = std::io::stdout();
    out.write_all(&framed(&message.to_string())).and_then(|()| out.flush()).unwrap();
}

/// Closes a pipe and runs on, or leaves a process in a group of its own that holds stdout, and exits.
#[cfg(unix)]
fn lose(role: &str) -> ! {
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::os::unix::process::CommandExt;
    if role == "leaves" {
        // Ends by itself soon after the test.
        std::process::Command::new("/bin/sleep").arg("8").process_group(0).spawn().unwrap();
        std::process::exit(4);
    }
    // SAFETY: nothing here uses the descriptor again.
    drop(unsafe { OwnedFd::from_raw_fd(if role == "mute" { 1 } else { 0 }) });
    loop {
        std::thread::park();
    }
}

fn main() {
    let role = std::env::args().nth(1).unwrap_or_default();
    let encoding = if role == "utf8" { Encoding::Utf8 } else { Encoding::Utf16 };
    let (mut docs, mut folders) = (BTreeMap::<String, (i64, String)>::new(), Vec::<Value>::new());
    let (mut frames, mut buffer) = (Frames::default(), [0; 4096]);
    loop {
        while let Some(body) = frames.take().unwrap() {
            let message: Value = serde_json::from_slice(&body).unwrap();
            // As TypeScript's: no params is not the same as null.
            assert_ne!(message.get("params"), Some(&Value::Null), "{message}");
            let (id, params) = (&message["id"], &message["params"]);
            let of = &params["textDocument"];
            let uri = of["uri"].as_str().unwrap_or_default().to_string();
            let answer = |result: Value| say(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
            match message["method"].as_str().unwrap_or_default() {
                "initialize" => {
                    match role.as_str() {
                        "silent" => continue,
                        "late" => std::thread::sleep(std::time::Duration::from_millis(300)),
                        "crash" => {
                            eprintln!("out of cheese");
                            std::process::exit(3);
                        }
                        "wrong" => {
                            println!("Hello, I am a compiler.\r\n\r\n");
                            continue;
                        }
                        "refuse" => {
                            say(json!({ "id": id, "error": { "code": 1, "message": "no licence" } }));
                            continue;
                        }
                        _ => {}
                    }
                    folders = params["workspaceFolders"].as_array().unwrap().clone();
                    answer(json!({ "capabilities": {
                        "positionEncoding": if role == "utf8" { "utf-8" } else { "utf-16" },
                        "textDocumentSync": { "openClose": true, "change": if role == "whole" { 1 } else { 2 } },
                        "workspace": { "workspaceFolders": { "supported": true, "changeNotifications": "id" } },
                    } }));
                }
                // It asks too, and does no more until answered.
                "initialized" => match role.as_str() {
                    #[cfg(unix)]
                    "mute" | "deaf" | "leaves" => lose(&role),
                    _ => say(json!({ "id": "ask", "method": "client/registerCapability", "params": {} })),
                },
                "textDocument/didOpen" => {
                    docs.insert(uri, (of["version"].as_i64().unwrap(), of["text"].as_str().unwrap().into()));
                }
                "textDocument/didChange" => {
                    let doc = docs.get_mut(&uri).unwrap();
                    doc.0 = of["version"].as_i64().unwrap();
                    for change in params["contentChanges"].as_array().unwrap() {
                        let text = change["text"].as_str().unwrap();
                        let Some(range) = change.get("range") else {
                            doc.1 = text.into();
                            continue;
                        };
                        let place = |end: &str| {
                            let count = |of: &str| usize::try_from(range[end][of].as_u64().unwrap()).unwrap();
                            let at = Position { line: count("line"), character: count("character") };
                            byte(&doc.1, at, encoding)
                        };
                        let span = place("start")..place("end");
                        doc.1.replace_range(span, text);
                    }
                }
                "textDocument/didClose" => drop(docs.remove(&uri)),
                "workspace/didChangeWorkspaceFolders" => {
                    let event = &params["event"];
                    folders.retain(|folder| !event["removed"].as_array().unwrap().contains(folder));
                    folders.extend(event["added"].as_array().unwrap().iter().cloned());
                }
                "fake/state" => answer(json!({ "docs": docs, "folders": folders })),
                "shutdown" => answer(Value::Null),
                "exit" => return,
                _ => {}
            }
        }
        match std::io::stdin().read(&mut buffer).unwrap() {
            0 => return,
            n => frames.push(&buffer[..n]),
        }
    }
}
