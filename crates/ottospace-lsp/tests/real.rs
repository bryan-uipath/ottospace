//! `Server` against a real one, by hand: the program is named in the environment.
//! e.g. `OTTOSPACE_LSP_TYPESCRIPT=/path/to/tsc cargo test -p ottospace-lsp --test real -- --ignored typescript`

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use ottospace_lsp::client::{
    Event, additions, address, completion_item, completions, definition, diagnostics, highlights, hover_text,
    references, renamed, renames, renames_only, renames_too, signature,
};
use ottospace_lsp::known::{Known, RUST, TYPESCRIPT};
use ottospace_lsp::position::{Position, position};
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

/// Edits `file` to `text`, then hovers `word` until the answer has `want`.
fn hovers(known: &Known, program: &str, project: &Project, file: &str, text: &str, word: &str, want: &str) {
    let has = |hover: &Value| hover_text(hover).is_some_and(|text| text.starts_with("```") && text.contains(want));
    asks(known, program, project, [file, text, word], "textDocument/hover", has);
}

/// Edits `file` to `text`, then asks `method` of `word` until the answer is `right`: a server answers with
/// nothing while it still reads the project.
fn asks(
    known: &Known,
    program: &str,
    project: &Project,
    [file, text, word]: [&str; 3],
    method: &str,
    right: impl Fn(&Value) -> bool,
) {
    asks_on(known, program, project, [file, text, word], method, |answer, _| right(answer));
}

/// As `asks`; `right` may ask the same server more.
fn asks_on(
    known: &Known,
    program: &str,
    project: &Project,
    [file, text, word]: [&str; 3],
    method: &str,
    right: impl Fn(&Value, &dyn Fn(&str, Value) -> Value) -> bool,
) {
    let program = std::env::var(program).unwrap_or_else(|_| panic!("name the server's program in {program}"));
    let mut command = Command::new(program);
    command.args(known.args).current_dir(&project.0);
    let server = Server::start(command, vec![project.0.clone()], [known.options(), known.settings()], || {}).unwrap();
    let file = project.0.join(file);
    server.open(&file, known.language(&file).unwrap(), &std::fs::read_to_string(&file).unwrap());
    let until = Instant::now() + Duration::from_secs(60);
    let next = || server.events().recv_timeout(until.saturating_duration_since(Instant::now())).expect("in time");
    while !matches!(next(), Event::Ready) {}
    server.edit(&file, text);
    let at = position(text, text.find(word).unwrap(), server.encoding().unwrap());
    let place = json!({ "line": at.line, "character": at.character });
    let ask = |method: &str, params: Value| -> Value {
        let asked = server.ask(method, params).unwrap();
        loop {
            match next() {
                Event::Answer { id, result } if id == asked => break result.unwrap_or_default(),
                Event::Exited { stderr, .. } => panic!("it ended: {}", stderr.text()),
                _ => {}
            }
        }
    };
    loop {
        let mut params = json!({ "textDocument": { "uri": address(&file) }, "position": place });
        if method == "textDocument/references" {
            params["context"] = json!({ "includeDeclaration": true });
        }
        let answer = ask(method, params);
        if right(&answer, &ask) {
            break;
        }
        assert!(Instant::now() < until, "last answer: {answer}");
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
#[ignore = "needs a real TypeScript 7"]
fn typescript_says_where_a_word_is_defined() {
    let files = [("tsconfig.json", "{}"), ("a.ts", ""), ("b c.ts", "// é\nexport const tide = 1;\n")];
    let project = Project::new("ts-definition", &files);
    let there = project.0.join("b c.ts");
    let right = |answer: &Value| {
        definition(answer).is_some_and(|(path, at)| (path == there) && (at.line, at.character) == (1, 13))
    };
    let text = "import * as b from './b c';\nb.tide;\n";
    asks(&TYPESCRIPT, "OTTOSPACE_LSP_TYPESCRIPT", &project, ["a.ts", text, "tide;"], "textDocument/definition", right);
}

#[test]
#[ignore = "needs a real TypeScript 7"]
fn typescript_says_where_else_a_word_is_used() {
    let project = Project::new("ts-uses", &[("tsconfig.json", "{}"), ("a.ts", "")]);
    // The inner one is another.
    let text = "const tide = 1;\n{ const tide = 2; }\ntide;\n";
    let right = |answer: &Value| {
        let found = highlights(answer);
        let found: Vec<_> = found.iter().map(|[from, to]| (from.line, from.character, to.character)).collect();
        found == [(0, 6, 10), (2, 0, 4)]
    };
    let method = "textDocument/documentHighlight";
    asks(&TYPESCRIPT, "OTTOSPACE_LSP_TYPESCRIPT", &project, ["a.ts", text, "tide"], method, right);
}

#[test]
#[ignore = "needs a real TypeScript 7"]
fn typescript_says_where_its_project_uses_a_word() {
    // One of a file that is not open.
    let other = "import { tide } from \"./a\";\nexport const ebb = tide;\n";
    let project = Project::new("ts-references", &[("tsconfig.json", "{}"), ("a.ts", ""), ("b.ts", other)]);
    let text = "export const tide = 1;\n{ const tide = 2; }\ntide;\n";
    let right = |answer: &Value| {
        let mut found: Vec<_> = (references(answer).into_iter())
            .map(|(path, [from, _])| (path.file_name().unwrap().to_owned(), from.line, from.character))
            .collect();
        found.sort();
        let all = [("a.ts", 0, 13), ("a.ts", 2, 0), ("b.ts", 0, 9), ("b.ts", 1, 19)];
        found == all.map(|(name, line, column)| (name.into(), line, column))
    };
    let method = "textDocument/references";
    asks(&TYPESCRIPT, "OTTOSPACE_LSP_TYPESCRIPT", &project, ["a.ts", text, "tide"], method, right);
}

#[test]
#[ignore = "needs a real TypeScript 7"]
fn typescript_renames_a_word_in_every_file_that_uses_it() {
    let other = "import { tide } from \"./a\";\nexport const ebb = { tide };\n";
    let project = Project::new("ts-rename", &[("tsconfig.json", "{}"), ("a.ts", ""), ("b.ts", other)]);
    let text = "export const tide = 1;\n{ const tide = 2; }\ntide;\nparseInt(\"1\");\n";
    let uri = address(&project.0.join("a.ts"));
    let right = |answer: &Value, ask: &dyn Fn(&str, Value) -> Value| {
        if renames(answer) != Some("tide") {
            return false;
        }
        let at = |line, column| json!({ "textDocument": { "uri": uri }, "position": { "line": line, "character": column }, "newName": "swell" });
        assert_eq!(renames(&ask("textDocument/prepareRename", at(3, 1))), None, "the library's");
        let wide = ask("textDocument/rename", at(0, 14));
        let changed = renamed(&wide).unwrap();
        let mut found: Vec<_> = (changed.iter())
            .flat_map(|(path, edits)| edits.iter().map(move |edit| (path, edit)))
            .map(|(path, ([from, _], text))| {
                (path.file_name().unwrap().to_str().unwrap(), from.line, from.character, text.as_str())
            })
            .collect();
        found.sort();
        // Of the import, its own file alone: so the app asks again where it is defined, which has that place too.
        let b = project.0.join("b.ts");
        let import = json!({ "line": 0, "character": 9 });
        let of = json!({ "textDocument": { "uri": address(&b) }, "position": import, "newName": "swell" });
        let first = ask("textDocument/rename", of.clone());
        assert!(renames_only(&first, &b), "{first}");
        let (source, from) = definition(&ask("textDocument/definition", of)).unwrap();
        assert!(source.ends_with("a.ts") && (from.line, from.character) == (0, 13), "{source:?} {from:?}");
        assert!(renames_too(&wide, &first, &b, Position { line: 0, character: 9 }));
        let own = [("a.ts", 0, 13, "swell"), ("a.ts", 2, 0, "swell")];
        found == [&own[..], &[("b.ts", 0, 9, "swell"), ("b.ts", 1, 21, "tide: swell")]].concat()
    };
    let method = "textDocument/prepareRename";
    asks_on(&TYPESCRIPT, "OTTOSPACE_LSP_TYPESCRIPT", &project, ["a.ts", text, "tide"], method, right);
}

#[test]
#[ignore = "needs a real TypeScript 7"]
fn typescript_says_which_parameter_is_typed() {
    let project = Project::new("ts-call", &[("tsconfig.json", "{}"), ("a.ts", "")]);
    let text =
        "/** Sails.\n * @param to The port. */\nfunction sail(from: string, to: string): void {}\nsail(\"a\", \n";
    let uri = address(&project.0.join("a.ts"));
    let right = |_: &Value, ask: &dyn Fn(&str, Value) -> Value| {
        let at =
            |line, column| json!({ "textDocument": { "uri": uri }, "position": { "line": line, "character": column } });
        let Some(call) = signature(&ask("textDocument/signatureHelp", at(3, 10))) else { return false };
        assert_eq!(call.words, ["sail(from: string, ", "to: string", "): void"]);
        assert_eq!((call.about.as_str(), call.others), ("The port.", 0));
        signature(&ask("textDocument/signatureHelp", at(3, 2))).is_none()
    };
    asks_on(&TYPESCRIPT, "OTTOSPACE_LSP_TYPESCRIPT", &project, ["a.ts", text, "sail"], "textDocument/hover", right);
}

#[test]
#[ignore = "needs a real TypeScript 7"]
fn typescript_says_what_is_wrong() {
    let project = Project::new("ts-wrong", &[("tsconfig.json", "{}"), ("a.ts", "")]);
    let text = "const é = 1; const tide: string = 1;\nfunction ebb() { const gone = 2; }\nexport { tide, é, ebb };\n";
    let right = |answer: &Value| {
        let found = diagnostics(answer).unwrap_or_default();
        let found: Vec<_> = found.iter().map(|of| (of.severity, of.at[0].line, of.text.as_str())).collect();
        found
            == [
                (1, 0, "Type 'number' is not assignable to type 'string'."),
                (4, 1, "'gone' is declared but its value is never read."),
            ]
    };
    asks(&TYPESCRIPT, "OTTOSPACE_LSP_TYPESCRIPT", &project, ["a.ts", text, "tide"], "textDocument/diagnostic", right);
}

#[test]
#[ignore = "needs a real TypeScript 7"]
fn typescript_finishes_a_word() {
    let files = [
        ("tsconfig.json", r#"{"compilerOptions": {"strict": true}}"#),
        ("a.ts", ""),
        ("c.tsx", ""),
        ("b.ts", "export const tideAway = 1;\n"),
    ];
    let project = Project::new("ts-completion", &files);
    let right = |answer: &Value| {
        let offered = completions(answer);
        let of = |label: &str| offered.iter().find(|offer| offer.label == label);
        let at = |label: &str| offered.iter().position(|offer| offer.label == label);
        // One that may be missing takes the `.` before it. As declared.
        at("tide") < at("ebb")
            && of("tide")
                .is_some_and(|offer| offer.text == "?.tide" && offer.over.is_some_and(|[from, _]| from.character == 1))
            && of("tideAway").is_none()
    };
    let text = "o.;\ndeclare const o: { tide: number; ebb: number } | undefined;\nexport {};\n";
    asks(&TYPESCRIPT, "OTTOSPACE_LSP_TYPESCRIPT", &project, ["a.ts", text, ";"], "textDocument/completion", right);
    let right = |answer: &Value, ask: &dyn Fn(&str, Value) -> Value| {
        let offered = completions(answer);
        let at = |label: &str| offered.iter().position(|offer| offer.label == label);
        let Some(away) = at("tideAway") else { return false };
        assert!(at("tide").is_some_and(|tide| tide < away) && offered[away].detail == "./b");
        let item = completion_item(answer, offered[away].adds.unwrap()).unwrap();
        // Its import, on a line of its own.
        let said = ask("completionItem/resolve", item.clone());
        let [([from, to], text)] = &additions(&said)[..] else { panic!("{said}") };
        assert!(from == to && from.line < 2 && text.trim() == "import { tideAway } from \"./b\";", "{said}");
        true
    };
    let text = "export {};\nconst tide = 1;\nti;\n";
    asks_on(&TYPESCRIPT, "OTTOSPACE_LSP_TYPESCRIPT", &project, ["a.ts", text, "i;"], "textDocument/completion", right);
    // From before a word of ours, and past the caret.
    let over = |label: &'static str, want: [usize; 2]| {
        move |answer: &Value| {
            let offered = completions(answer);
            let found = offered.iter().find(|offer| offer.text.starts_with(label)).and_then(|offer| offer.over);
            found.is_some_and(|over| over.map(|at| at.character) == want)
        }
    };
    let text = "const x = <div aria-la />;\ndeclare namespace JSX { interface IntrinsicElements { div: { 'aria-label'?: 1 } } }\n";
    let right = over("aria-label", [15, 22]);
    asks(&TYPESCRIPT, "OTTOSPACE_LSP_TYPESCRIPT", &project, ["c.tsx", text, " />"], "textDocument/completion", right);
    let text = "const t: 'primary' | 'other' = 'primary';\nexport {};\n";
    let right = over("other", [32, 39]);
    asks(
        &TYPESCRIPT,
        "OTTOSPACE_LSP_TYPESCRIPT",
        &project,
        ["a.ts", text, "imary';"],
        "textDocument/completion",
        right,
    );
}

#[test]
#[ignore = "needs a real TypeScript 7"]
fn typescript_offers_snippets() {
    let files = [("tsconfig.json", r#"{"compilerOptions": {"strict": true}}"#), ("a.ts", ""), ("c.tsx", "")];
    let project = Project::new("ts-snippets", &files);
    let types = |label: &'static str, want: &'static str| {
        move |answer: &Value| completions(answer).iter().any(|c| c.snippet && c.label == label && c.text == want)
    };
    let (program, method) = ("OTTOSPACE_LSP_TYPESCRIPT", "textDocument/completion");
    let text = "declare const k: 'a' | 'b';\nswitch (k) {\n  ca;\n}\nexport {};\n";
    let right = types("case \"a\": ...", "case \"a\":$1\ncase \"b\":$2");
    asks(&TYPESCRIPT, program, &project, ["a.ts", text, ";\n}"], method, right);
    let text = "const x = <a ti />;\ndeclare namespace JSX { interface IntrinsicElements { a: { title?: string } } }\n";
    asks(&TYPESCRIPT, program, &project, ["c.tsx", text, " />"], method, types("title?", "title=\"$1\""));
}

#[test]
#[ignore = "needs a real TypeScript 7.1"]
fn typescript_7_1_offers_methods_with_their_body() {
    let ship = "export interface Cargo { kg: number }\nexport interface Ship { load(c: Cargo): Cargo }\n";
    let project = Project::new("ts-methods", &[("tsconfig.json", "{}"), ("a.ts", ""), ("ship.ts", ship)]);
    let (program, method) = ("OTTOSPACE_LSP_TYPESCRIPT", "textDocument/completion");
    // Its type imported, before the word.
    let right = |answer: &Value| {
        let load = completions(answer).into_iter().find(|c| c.label == "load");
        load.is_some_and(|c| c.snippet && c.text == "load(c: Cargo): Cargo {\n    $0\n}" && c.edits.len() == 1)
    };
    let text = "import { Ship } from './ship';\nclass Tug implements Ship {\n  lo\n}\n";
    asks(&TYPESCRIPT, program, &project, ["a.ts", text, "\n}"], method, right);
    let right = |answer: &Value| {
        completions(answer).iter().any(|c| c.snippet && c.filter == "load" && c.text == "load(c) {\n    $0\n},")
    };
    let text = "import { Ship } from './ship';\nexport const s: Ship = {\n  lo\n};\n";
    asks(&TYPESCRIPT, program, &project, ["a.ts", text, "\n}"], method, right);
}

#[test]
#[ignore = "needs a real rust-analyzer"]
fn rust_hovers_text_that_is_not_saved() {
    let manifest = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let project = Project::new("rs", &[("Cargo.toml", manifest), ("src/lib.rs", "")]);
    let text = "/* 😀 */ pub static COUNT: u32 = 1;\n";
    hovers(&RUST, "OTTOSPACE_LSP_RUST", &project, "src/lib.rs", text, "COUNT", "pub static COUNT: u32");
}
