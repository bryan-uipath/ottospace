//! `Server` against a real one, by hand: the program is named in the environment.
//! e.g. `OTTOSPACE_LSP_TYPESCRIPT=/path/to/tsc cargo test -p ottospace-lsp --test real -- --ignored typescript`

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use ottospace_lsp::client::{Event, address, hover_text};
use ottospace_lsp::known::{Known, RUST, TYPESCRIPT};
use ottospace_lsp::position::position;
use ottospace_lsp::server::Server;
use serde_json::{Value, json};

/// A project removed when the test ends.
struct Project(PathBuf);

impl Project {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().canonicalize().unwrap();
        let dir = dir.join(format!("ottospace-lsp-{}-{name}", std::process::id()));
        for (path, text) in files {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Self(dir)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Edits `file` to `text`, then hovers `word` until the answer has `want`: a server answers with
/// nothing while it still reads the project.
fn hovers(known: &Known, program: &str, project: &Project, file: &str, text: &str, word: &str, want: &str) {
    let program = std::env::var(program).unwrap_or_else(|_| panic!("name the server's program in {program}"));
    let mut command = Command::new(program);
    command.args(known.args).current_dir(&project.0);
    let server = Server::start(command, vec![project.0.clone()], known.options(), || {}).unwrap();
    let file = project.0.join(file);
    server.open(&file, known.language(&file).unwrap(), &std::fs::read_to_string(&file).unwrap());
    let until = Instant::now() + Duration::from_secs(60);
    let next = || server.events().recv_timeout(until.saturating_duration_since(Instant::now())).expect("in time");
    while !matches!(next(), Event::Ready) {}
    server.edit(&file, text);
    let at = position(text, text.find(word).unwrap(), server.encoding().unwrap());
    let place = json!({ "line": at.line, "character": at.character });
    loop {
        let params = json!({ "textDocument": { "uri": address(&file) }, "position": place });
        let asked = server.ask("textDocument/hover", params).unwrap();
        let hover: Value = loop {
            match next() {
                Event::Answer { id, result } if id == asked => break result.unwrap_or_default(),
                Event::Exited { stderr, .. } => panic!("it ended: {}", stderr.text()),
                _ => {}
            }
        };
        if hover_text(&hover).is_some_and(|text| text.starts_with("```") && text.contains(want)) {
            break;
        }
        assert!(Instant::now() < until, "last hover: {hover}");
        std::thread::sleep(Duration::from_millis(100));
    }
    server.stop();
    while !matches!(next(), Event::Exited { .. }) {}
}

#[test]
#[ignore = "needs a real TypeScript 7"]
fn typescript_hovers_text_that_is_not_saved() {
    let project = Project::new("ts", &[("tsconfig.json", "{}"), ("a.ts", "export {};\n")]);
    let text = "export {};\nconst é = '😀'; const count = [1].length;\n";
    hovers(&TYPESCRIPT, "OTTOSPACE_LSP_TYPESCRIPT", &project, "a.ts", text, "count", "const count: number");
}

#[test]
#[ignore = "needs a real rust-analyzer"]
fn rust_hovers_text_that_is_not_saved() {
    let manifest = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let project = Project::new("rs", &[("Cargo.toml", manifest), ("src/lib.rs", "")]);
    let text = "/* 😀 */ pub static COUNT: u32 = 1;\n";
    hovers(&RUST, "OTTOSPACE_LSP_RUST", &project, "src/lib.rs", text, "COUNT", "pub static COUNT: u32");
}
