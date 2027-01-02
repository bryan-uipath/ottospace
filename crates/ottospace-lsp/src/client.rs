//! Our side of the protocol, with no process: what to write for each thing we do, and what each
//! message read means. Before the server is ready nothing is written but its opening: files opened by
//! then follow at once when it is. A question waits for `Ready`: only then is a place's count known.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use ottospace_agents::Untrusted;
use serde_json::{Value, json};

use crate::position::{Encoding, Position, change, position};

/// How much of a server's words is kept.
const WORDS: usize = 1024;

/// What a server said that the caller acts on.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// It answered our opening and has the open files.
    Ready,
    /// The answer to the question `id` (`Client::ask`), or why there is none.
    Answer { id: u64, result: Result<Value, Untrusted> },
    /// It began long work, by its own words for it ("Indexing"), or with `None` ended the last of it.
    Working(Option<Untrusted>),
    /// What it found wrong in the files may have changed: another of them did.
    Again,
    /// It cannot be spoken to, e.g. what it wrote is no message, or it refused our opening. It is
    /// killed; only `Exited` follows.
    Broken(Untrusted),
    /// It ended. Always the last.
    Exited { code: Option<i32>, signal: Option<i32>, stderr: Untrusted },
}

/// How a server wants an edited file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sync {
    Never,
    Whole,
    Span,
}

/// What a ready server said of itself.
#[derive(Clone, Copy, Debug)]
struct Offers {
    encoding: Encoding,
    sync: Sync,
    /// It takes folders added and removed later.
    folders: bool,
}

/// An open file, as the server last had it.
struct Doc {
    language: String,
    version: i64,
    text: String,
}

/// What one message led to: `events` for the caller, `replies` for the server.
#[derive(Debug, Default)]
pub struct Read {
    pub events: Vec<Event>,
    pub replies: Vec<Value>,
}

/// The id of our opening; questions count up from it.
const OPENING: u64 = 0;

pub struct Client {
    settings: Value,
    folders: Vec<PathBuf>,
    /// Those the opening named.
    opened: Vec<PathBuf>,
    /// By address, so `didOpen`s go in one order.
    docs: BTreeMap<String, Doc>,
    /// None until ready.
    offers: Option<Offers>,
    last: u64,
    /// Questions with no answer yet: each has one.
    waiting: BTreeSet<u64>,
    /// The question `shutdown`, once stopping.
    stopping: Option<u64>,
    /// Long work under way: the server's token for it and its title.
    work: Vec<(Value, Untrusted)>,
}

/// No `params` when null: TypeScript's server refuses a `shutdown` that has them so, and runs on.
fn told(method: &str, params: Value) -> Value {
    let mut message = json!({ "jsonrpc": "2.0", "method": method });
    if !params.is_null() {
        message["params"] = params;
    }
    message
}

fn asked(id: u64, method: &str, params: Value) -> Value {
    let mut message = told(method, params);
    message["id"] = id.into();
    message
}

/// How much of a hover is kept.
const HOVER: usize = 16 << 10;

/// A `textDocument/hover` answer's text, in the form we asked for. None: it knows nothing there.
pub fn hover_text(answer: &Value) -> Option<String> {
    let mut text = answer["contents"]["value"].as_str()?.trim().to_string();
    text.truncate(text.floor_char_boundary(HOVER));
    (!text.is_empty()).then_some(text)
}

/// `path` as a `file:` address. Bytes not plain in one are escaped, e.g. a space is `%20`.
pub fn address(path: &Path) -> String {
    let mut address = String::from("file://");
    for &byte in path.as_os_str().as_encoded_bytes() {
        match byte {
            b'/' | b'-' | b'.' | b'_' | b'~' => address.push(byte.into()),
            _ if byte.is_ascii_alphanumeric() => address.push(byte.into()),
            _ => address.push_str(&format!("%{byte:02X}")),
        }
    }
    address
}

/// The file `address` names. None: another scheme's, or another machine's.
fn path(address: &str) -> Option<PathBuf> {
    let rest = address.strip_prefix("file://").filter(|rest| rest.starts_with('/'))?;
    let mut bytes = Vec::new();
    let mut parts = rest.split('%');
    bytes.extend(parts.next()?.bytes());
    for part in parts {
        // Not a sign, which `from_str_radix` takes.
        let code = part.get(..2).filter(|code| code.bytes().all(|b| b.is_ascii_hexdigit()))?;
        bytes.push(u8::from_str_radix(code, 16).ok()?);
        bytes.extend(part[2..].bytes());
    }
    Some(PathBuf::from(String::from_utf8(bytes).ok()?))
}

/// The first place a `textDocument/definition` answer names: one, or a list.
pub fn definition(answer: &Value) -> Option<(PathBuf, Position)> {
    let first = answer.get(0).unwrap_or(answer);
    Some((path(first["uri"].as_str()?)?, place(&first["range"]["start"])?))
}

/// The most other places a name is defined in that are kept.
const DEFINED: usize = 100;

/// Each place a `textDocument/definition` answer names once, but the one asked from: `at` of `file`. The first `DEFINED`.
pub fn definitions(answer: &Value, file: &Path, at: Position) -> Vec<(PathBuf, [Position; 2])> {
    let all = answer.as_array().map_or(std::slice::from_ref(answer), Vec::as_slice).iter();
    let on = |place: Position| (place.line, place.character);
    let mut seen = HashSet::new();
    all.filter_map(located)
        .filter(|(path, [from, to])| path != file || on(*from) > on(at) || on(at) > on(*to))
        .filter(|(path, [from, _])| seen.insert((path.clone(), on(*from))))
        .take(DEFINED)
        .collect()
}

fn located(of: &Value) -> Option<(PathBuf, [Position; 2])> {
    let range = &of["range"];
    Some((path(of["uri"].as_str()?)?, [place(&range["start"])?, place(&range["end"])?]))
}

/// The places a `textDocument/references` answer names, the name's end with each.
pub fn references(answer: &Value) -> Vec<(PathBuf, [Position; 2])> {
    answer.as_array().into_iter().flatten().filter_map(located).collect()
}

/// The most of a highlight's answer that is kept.
const USES: usize = 2_000;

/// The places a `textDocument/documentHighlight` answer names, each within one line.
pub fn highlights(answer: &Value) -> Vec<[Position; 2]> {
    let ranges = answer.as_array().into_iter().flatten().take(USES);
    let ranges = ranges.filter_map(|at| Some([place(&at["range"]["start"])?, place(&at["range"]["end"])?]));
    ranges.filter(|[from, to]| from.line == to.line).collect()
}

/// The call a `textDocument/signatureHelp` answer is of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signature {
    /// Its words before the parameter the place is at, that one, and those after: none there, all are before.
    pub words: [String; 3],
    /// What is said of that parameter, or of the whole.
    pub about: String,
    /// How many others the name has.
    pub others: usize,
}

pub fn signature(answer: &Value) -> Option<Signature> {
    let all = answer["signatures"].as_array()?;
    let chosen = answer["activeSignature"].as_u64().and_then(|n| all.get(n as usize)).or(all.first())?;
    let label = chosen["label"].as_str()?;
    let at = chosen["activeParameter"].as_u64().or(answer["activeParameter"].as_u64()).map(|n| n as usize);
    let parameters = chosen["parameters"].as_array().map_or(&[][..], Vec::as_slice);
    // All of them together first, before what it returns: a type's own call may say the same. Then each after the one
    // before it: `a: A` is in `aa: A` too.
    let names: Vec<&str> = parameters.iter().filter_map(|parameter| parameter["label"].as_str()).collect();
    let mut from = label.find(&format!("({}):", names.join(", "))).unwrap_or(0);
    let mut ranges = parameters.iter().map(|parameter| {
        let name = parameter["label"].as_str()?;
        let start = from + label[from..].find(name)?;
        from = start + name.len();
        Some(start..from)
    });
    let part = at.and_then(|at| ranges.nth(at)).flatten();
    let said = |of: &Value| {
        let text = of["documentation"].as_str().or(of["documentation"]["value"].as_str());
        text.map(str::trim).filter(|text| !text.is_empty()).map(str::to_string)
    };
    let about = at.and_then(|at| parameters.get(at)).and_then(said).or_else(|| said(chosen)).unwrap_or_default();
    let part = part.unwrap_or(label.len()..label.len());
    let words = [&label[..part.start], &label[part.clone()], &label[part.end..]].map(str::to_string);
    Some(Signature { words, about, others: all.len() - 1 })
}

/// What a server finds wrong in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub at: [Position; 2],
    /// 1: an error. 2: a warning. 3 and 4: less.
    pub severity: u64,
    pub text: String,
}

/// The most of a diagnostic answer that is kept, and of each one's words.
const DIAGNOSTICS: usize = 2_000;
const DIAGNOSTIC: usize = 2 << 10;

/// What a `textDocument/diagnostic` answer finds, the errors first. None: it is no whole answer.
pub fn diagnostics(answer: &Value) -> Option<Vec<Diagnostic>> {
    let mut found: Vec<Diagnostic> = (answer["items"].as_array()?.iter())
        .filter_map(|of| {
            let mut text = of["message"].as_str()?.trim().to_string();
            text.truncate(text.floor_char_boundary(DIAGNOSTIC));
            let at = [place(&of["range"]["start"])?, place(&of["range"]["end"])?];
            Some(Diagnostic { at, severity: of["severity"].as_u64().unwrap_or(1), text })
        })
        .collect();
    found.sort_by_key(|of| of.severity);
    found.truncate(DIAGNOSTICS);
    Some(found)
}

/// What a server offers to finish a word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub label: String,
    pub kind: &'static str,
    pub detail: String,
    /// What is typed is matched with this.
    pub filter: String,
    pub text: String,
    /// What `text` takes the place of, if not the word up to the caret.
    pub over: Option<[Position; 2]>,
    /// It is imported too: its number in the answer (`completion_item`), to ask how.
    pub adds: Option<usize>,
    /// `text` is a snippet: its `$1` and the like are places to fill in.
    pub snippet: bool,
    /// What it changes elsewhere, before `over`: each range and the text for it.
    pub edits: Vec<([Position; 2], String)>,
}

/// The most of a completion's answer that is kept.
const OFFERS: usize = 10_000;

/// A `CompletionItemKind`, by its number less one.
const KINDS: &str = "text method function constructor field variable class interface module property unit value enum \
    keyword snippet color file reference folder member constant struct event operator type";

/// A `textDocument/completion` answer's, in the server's order. Left out: one with a control
/// character, or of several lines and no snippet, and one that changes the file at or after its word.
pub fn completions(answer: &Value) -> Vec<Completion> {
    let items = answer["items"].as_array().or(answer.as_array());
    let mut items: Vec<(usize, &Value)> = items.into_iter().flatten().enumerate().collect();
    let text = |item: &Value, name: &str| item[name].as_str().map(str::to_string);
    // TypeScript gives every member one `sortText`: a value's stay as it sent them, as declared (`filter` before `fill`).
    // Names in scope it sends in no order of its own (a type's parameters as properties too): by their label.
    let members = items.iter().all(|(_, item)| matches!(item["kind"].as_u64(), Some(2 | 5 | 10)));
    items.sort_by_cached_key(|(_, item)| {
        (text(item, "sortText").unwrap_or_default(), text(item, "label").filter(|_| !members))
    });
    let read = |(at, item): (usize, &Value)| {
        // TypeScript says an import only so until it is asked for the rest.
        let imports = !item["data"]["autoImport"].is_null();
        let label = text(item, "label")?;
        let edit = &item["textEdit"];
        let typed = text(edit, "newText").or_else(|| text(item, "insertText")).unwrap_or_else(|| label.clone());
        // Of two, the one that leaves what follows the caret.
        let range = edit.get("insert").unwrap_or(&edit["range"]);
        let over = place(&range["start"]).zip(place(&range["end"])).map(<[Position; 2]>::from);
        let snippet = item["insertTextFormat"] == 2;
        let plain = |text: &str| !text.is_empty() && !text.chars().any(char::is_control);
        // A snippet may be of several lines.
        let types = if snippet { plain(&typed.replace(['\r', '\n', '\t'], " ")) } else { plain(&typed) };
        // Known already, e.g. the import of a method's types. After its word they would be where the user is typing.
        let sent = item["additionalTextEdits"].as_array().map_or(0, Vec::len);
        let edits = additions(item);
        let before = |[_, to]: &[Position; 2]| over.is_some_and(|[from, _]| *to <= from);
        let known = edits.len() == sent && edits.iter().all(|(range, _)| before(range));
        if !known || !plain(&label) || !types {
            return None;
        }
        // TypeScript's own for a snippet may be its whole text.
        let filter = text(item, "filterText").filter(|filter| !snippet || plain(filter) && *filter != typed);
        let word = || if snippet { label.trim_end_matches('?').to_string() } else { label.clone() };
        let kind = item["kind"]
            .as_u64()
            .and_then(|kind| KINDS.split_whitespace().nth(usize::try_from(kind).ok()?.checked_sub(1)?));
        Some(Completion {
            kind: kind.unwrap_or_default(),
            // An import's: where from.
            detail: text(&item["labelDetails"], "description")
                .filter(|_| imports)
                .or_else(|| text(item, "detail"))
                .unwrap_or_default(),
            adds: imports.then_some(at),
            filter: filter.unwrap_or_else(word),
            over,
            snippet,
            edits,
            text: typed,
            label,
        })
    };
    // Sorted first: a large repository's imports, thousands, come after the names in scope.
    items.into_iter().take(OFFERS).filter_map(read).collect()
}

/// Item `at` of a completion's answer, as the server is asked for the rest of it (`completionItem/resolve`).
pub fn completion_item(answer: &Value, at: usize) -> Option<&Value> {
    answer["items"].as_array().or(answer.as_array())?.get(at)
}

/// What a completion's item changes elsewhere in the file: each range, and the text for it.
pub fn additions(answer: &Value) -> Vec<([Position; 2], String)> {
    let edits = answer["additionalTextEdits"].as_array().into_iter().flatten();
    edits.filter_map(text_edit).collect()
}

/// The name a `textDocument/prepareRename` answer says may be changed; none: nothing there.
pub fn renames(answer: &Value) -> Option<&str> {
    answer["placeholder"].as_str()
}

/// Each file a `textDocument/rename` answer changes, and how. None: a file it names is not one on this Mac, or it does
/// more than change text.
pub fn renamed(answer: &Value) -> Option<Vec<(PathBuf, Vec<([Position; 2], String)>)>> {
    let edits = |edits: &Value| edits.as_array()?.iter().map(text_edit).collect::<Option<Vec<_>>>();
    if let Some(files) = answer["documentChanges"].as_array() {
        let file = |file: &Value| Some((path(file["textDocument"]["uri"].as_str()?)?, edits(&file["edits"])?));
        return files.iter().map(file).collect();
    }
    let files = answer["changes"].as_object().into_iter().flatten();
    files.map(|(uri, changes)| Some((path(uri)?, edits(changes)?))).collect()
}

/// A rename's `answer` that changes `file` alone. An import's name is so changed (`tide as swell`): one asked where it is
/// defined changes it everywhere.
pub fn renames_only(answer: &Value, file: &Path) -> bool {
    renamed(answer).is_some_and(|files| matches!(&files[..], [(only, _)] if only == file))
}

/// Code a person writes: no library's, nor declarations a build made.
pub fn is_source(file: &Path) -> bool {
    let name = file.to_string_lossy();
    !file.iter().any(|part| part == "node_modules")
        && ![".d.ts", ".d.mts", ".d.cts"].iter().any(|end| name.ends_with(end))
}

/// A rename's answer `wider` changes the name `at` this place of `file` too, and no less of the file than `first` does.
/// Not so where the file calls it something else (`tide as low`).
pub fn renames_too(wider: &Value, first: &Value, file: &Path, at: Position) -> bool {
    let of = |answer| {
        let files = renamed(answer).unwrap_or_default().into_iter();
        files.filter(|(path, _)| path == file).flat_map(|(_, edits)| edits).map(|(at, _)| at).collect::<Vec<_>>()
    };
    let (wide, order) = (of(wider), |at: Position| (at.line, at.character));
    wide.len() >= of(first).len() && wide.iter().any(|[from, to]| (order(*from)..=order(*to)).contains(&order(at)))
}

fn text_edit(edit: &Value) -> Option<([Position; 2], String)> {
    let range = &edit["range"];
    Some(([place(&range["start"])?, place(&range["end"])?], edit["newText"].as_str()?.to_string()))
}

/// A `Position` as a server writes it.
fn place(at: &Value) -> Option<Position> {
    let count = |name: &str| at[name].as_u64().and_then(|n| usize::try_from(n).ok());
    Some(Position { line: count("line")?, character: count("character")? })
}

fn folder(path: &Path) -> Value {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    json!({ "uri": address(path), "name": name })
}

impl Client {
    /// `settings`: the user's for the server, by section (`Known::settings`).
    pub fn new(folders: Vec<PathBuf>, settings: Value) -> Self {
        Self {
            settings,
            opened: folders.clone(),
            folders,
            docs: BTreeMap::new(),
            offers: None,
            last: OPENING,
            waiting: BTreeSet::new(),
            stopping: None,
            work: Vec::new(),
        }
    }

    /// The first message. `pid`: ours, for a server to end when we are gone. `options`: the server's
    /// own settings (`Known::options`).
    pub fn opening(&self, pid: u32, options: Value) -> Value {
        let folders: Vec<Value> = self.opened.iter().map(|path| folder(path)).collect();
        let params = json!({
            "processId": pid,
            "clientInfo": { "name": "ottospace" },
            "rootUri": self.opened.first().map(|path| address(path)),
            "workspaceFolders": folders,
            "initializationOptions": options,
            "capabilities": {
                "general": { "positionEncodings": ["utf-8", "utf-16"] },
                "window": { "workDoneProgress": true },
                "workspace": {
                    "workspaceFolders": true,
                    "configuration": true,
                    "diagnostics": { "refreshSupport": true },
                },
                "textDocument": {
                    "synchronization": {},
                    // Without it TypeScript's answers in plain text.
                    "hover": { "contentFormat": ["markdown", "plaintext"] },
                    "definition": {},
                    "references": {},
                    "rename": { "prepareSupport": true },
                    "documentHighlight": {},
                    "signatureHelp": { "signatureInformation": {
                        "documentationFormat": ["plaintext"],
                        "activeParameterSupport": true,
                    } },
                    "diagnostic": {},
                    // Without it TypeScript names no range for `aria-label`, whose word is `label` to us.
                    "completion": { "completionItem": {
                        "insertReplaceSupport": true,
                        "snippetSupport": true,
                        "labelDetailsSupport": true,
                        "resolveSupport": { "properties": ["additionalTextEdits"] },
                    } },
                },
            },
        });
        asked(OPENING, "initialize", params)
    }

    /// How the server counts characters: for the places in a question and its answer.
    pub fn encoding(&self) -> Option<Encoding> {
        self.offers.map(|offers| offers.encoding)
    }

    /// What it offers, while it may be told things: ready, and not asked to end.
    fn speaking(&self) -> Option<Offers> {
        self.offers.filter(|_| self.stopping.is_none())
    }

    /// `path` is open with `text`: from now on the server reads ours, not the disk's.
    pub fn open(&mut self, path: &Path, language: &str, text: &str) -> Vec<Value> {
        let address = address(path);
        if self.docs.contains_key(&address) {
            return self.edit(path, text);
        }
        let doc = Doc { language: language.into(), version: 1, text: text.into() };
        let message = did_open(&address, &doc);
        self.docs.insert(address, doc);
        self.speaking().map(|_| message).into_iter().collect()
    }

    /// The open file `path` now reads `text`.
    pub fn edit(&mut self, path: &Path, text: &str) -> Vec<Value> {
        let address = address(path);
        let speaking = self.speaking();
        let Some(doc) = self.docs.get_mut(&address).filter(|doc| doc.text != text) else { return Vec::new() };
        let was = std::mem::replace(&mut doc.text, text.into());
        // Not ready: it opens with this text.
        let Some(offers) = speaking else { return Vec::new() };
        doc.version += 1;
        let changed = match offers.sync {
            Sync::Never => return Vec::new(),
            Sync::Whole => json!({ "text": text }),
            Sync::Span => {
                let (span, text) = change(&was, text);
                let place = |byte| {
                    let at = position(&was, byte, offers.encoding);
                    json!({ "line": at.line, "character": at.character })
                };
                json!({ "range": { "start": place(span.start), "end": place(span.end) }, "text": text })
            }
        };
        let of = json!({ "uri": address, "version": doc.version });
        vec![told("textDocument/didChange", json!({ "textDocument": of, "contentChanges": [changed] }))]
    }

    /// `path` is no longer open: the server reads the disk's again.
    pub fn close(&mut self, path: &Path) -> Vec<Value> {
        let address = address(path);
        if self.docs.remove(&address).is_none() || self.speaking().is_none() {
            return Vec::new();
        }
        vec![told("textDocument/didClose", json!({ "textDocument": { "uri": address } }))]
    }

    /// The folders are now these, e.g. one more worktree of the repository. A server that cannot
    /// take them later finds a file's project by itself, or not at all.
    pub fn set_folders(&mut self, folders: Vec<PathBuf>) -> Vec<Value> {
        let was = std::mem::replace(&mut self.folders, folders);
        // Not ready: `ready` sends what the opening did not say.
        if self.speaking().is_none_or(|offers| !offers.folders) {
            return Vec::new();
        }
        folders_changed(&was, &self.folders).into_iter().collect()
    }

    /// Asks; the answer comes as `Event::Answer` with the id given. None before it is ready and once
    /// it is asked to end: nothing is asked.
    pub fn ask(&mut self, method: &str, params: Value) -> Option<(u64, Vec<Value>)> {
        self.speaking()?;
        self.last += 1;
        self.waiting.insert(self.last);
        Some((self.last, vec![asked(self.last, method, params)]))
    }

    /// Asks it to end. One not ready has nothing to put away: `None`, end it.
    pub fn stop(&mut self) -> Option<Vec<Value>> {
        self.offers?;
        let Some((id, question)) = self.ask("shutdown", Value::Null) else { return Some(Vec::new()) };
        self.stopping = Some(id);
        Some(question)
    }

    /// Takes one message in.
    pub fn read(&mut self, message: &Value) -> Read {
        let id = message.get("id").filter(|id| !id.is_null());
        let params = &message["params"];
        match (message["method"].as_str(), id) {
            (Some(method), Some(id)) => {
                let again = (method == "workspace/diagnostic/refresh").then_some(Event::Again);
                Read { replies: vec![self.reply(id, method, params)], events: again.into_iter().collect() }
            }
            (Some("$/progress"), None) => Read { events: self.progress(params), ..Read::default() },
            (Some(_), None) => Read::default(),
            (None, id) => match id.and_then(Value::as_u64) {
                Some(OPENING) if self.offers.is_none() => self.ready(message),
                Some(id) if !self.waiting.remove(&id) => Read::default(),
                Some(id) if self.stopping == Some(id) => {
                    Read { replies: vec![told("exit", Value::Null)], ..Read::default() }
                }
                Some(id) => {
                    let event = Event::Answer { id, result: outcome(message) };
                    Read { events: vec![event], ..Read::default() }
                }
                None => Read::default(),
            },
        }
    }

    /// It answered the opening: what it offers, then all that waited for it.
    fn ready(&mut self, message: &Value) -> Read {
        let broken = |why| Read { events: vec![Event::Broken(why)], ..Read::default() };
        let offers = match outcome(message) {
            Ok(result) if result["capabilities"].is_object() => Offers::of(&result["capabilities"]),
            Ok(_) => return broken(Untrusted::new("it does not say what it can do", WORDS)),
            Err(why) => return broken(why),
        };
        self.offers = Some(offers);
        let mut replies = vec![told("initialized", json!({}))];
        if offers.folders {
            replies.extend(folders_changed(&self.opened, &self.folders));
        }
        replies.extend(self.docs.iter().map(|(address, doc)| did_open(address, doc)));
        Read { events: vec![Event::Ready], replies }
    }

    /// Our answer to its question. It waits on one, so there is always one.
    fn reply(&self, id: &Value, method: &str, params: &Value) -> Value {
        let result = match method {
            // For each thing asked; null: not set.
            "workspace/configuration" => {
                let set = |item: &Value| item["section"].as_str().map_or(&Value::Null, |name| &self.settings[name]);
                params["items"].as_array().into_iter().flatten().map(set).cloned().collect()
            }
            "workspace/workspaceFolders" => self.folders.iter().map(|path| folder(path)).collect(),
            "client/registerCapability"
            | "client/unregisterCapability"
            | "window/workDoneProgress/create"
            | "workspace/diagnostic/refresh" => Value::Null,
            // An edit of the user's files among them: refused.
            _ => {
                let error = json!({ "code": -32601, "message": "not supported" });
                return json!({ "jsonrpc": "2.0", "id": id, "error": error });
            }
        };
        json!({ "jsonrpc": "2.0", "id": id, "result": result })
    }

    /// Long work begun or ended. Said only when what is shown changes: the first still under way.
    fn progress(&mut self, params: &Value) -> Vec<Event> {
        let was = self.work.first().map(|(_, title)| title.clone());
        let (token, value) = (&params["token"], &params["value"]);
        match value["kind"].as_str() {
            Some("begin") => {
                let title = Untrusted::new(value["title"].as_str().unwrap_or_default(), WORDS);
                self.work.push((token.clone(), title));
            }
            Some("end") => self.work.retain(|(of, _)| of != token),
            _ => {}
        }
        let now = self.work.first().map(|(_, title)| title.clone());
        if was == now { Vec::new() } else { vec![Event::Working(now)] }
    }
}

impl Offers {
    fn of(said: &Value) -> Self {
        let sync = &said["textDocumentSync"];
        let folders = &said["workspace"]["workspaceFolders"];
        Self {
            encoding: if said["positionEncoding"] == "utf-8" { Encoding::Utf8 } else { Encoding::Utf16 },
            // A number, or that number in an object.
            sync: match sync.as_u64().or(sync["change"].as_u64()) {
                Some(1) => Sync::Whole,
                Some(2) => Sync::Span,
                _ => Sync::Never,
            },
            // `true`, or the id it would register under.
            folders: folders["supported"] == true
                && (folders["changeNotifications"] == true || folders["changeNotifications"].is_string()),
        }
    }
}

fn did_open(address: &str, doc: &Doc) -> Value {
    let Doc { language, version, text } = doc;
    let of = json!({ "uri": address, "languageId": language, "version": version, "text": text });
    told("textDocument/didOpen", json!({ "textDocument": of }))
}

/// None when nothing changed.
fn folders_changed(was: &[PathBuf], now: &[PathBuf]) -> Option<Value> {
    let not_in = |these: &[PathBuf], those: &[PathBuf]| -> Vec<Value> {
        these.iter().filter(|path| !those.contains(path)).map(|path| folder(path)).collect()
    };
    let (added, removed) = (not_in(now, was), not_in(was, now));
    if added.is_empty() && removed.is_empty() {
        return None;
    }
    let event = json!({ "added": added, "removed": removed });
    Some(told("workspace/didChangeWorkspaceFolders", json!({ "event": event })))
}

/// An answer's result, or its error's words.
fn outcome(message: &Value) -> Result<Value, Untrusted> {
    match message.get("error") {
        Some(error) => Err(Untrusted::new(error["message"].as_str().unwrap_or("no reason given"), WORDS)),
        None => Ok(message["result"].clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> Client {
        Client::new(vec!["/w/a b".into()], json!({ "js/ts": { "on": true } }))
    }

    /// Ready, with a server that said `capabilities`; what it was then sent.
    fn ready(client: &mut Client, capabilities: Value) -> Vec<Value> {
        let read = client.read(&json!({ "id": 0, "result": { "capabilities": capabilities } }));
        assert_eq!(read.events, [Event::Ready]);
        read.replies
    }

    fn methods(sent: &[Value]) -> Vec<&str> {
        sent.iter().filter_map(|message| message["method"].as_str()).collect()
    }

    #[test]
    fn a_calls_parameter_is_found_in_its_words() {
        let parameters = json!([{ "label": "aa: A" }, { "label": "a: A", "documentation": { "value": " The one. " } }]);
        let call = json!({ "label": "f(aa: A, a: A): A", "documentation": "All.", "parameters": parameters });
        let of = |at: Value| {
            let all = json!([{ "label": "f()" }, call.clone()]);
            signature(&json!({ "signatures": all, "activeSignature": 1, "activeParameter": at })).unwrap()
        };
        let second = of(json!(1));
        assert_eq!(second.words, ["f(aa: A, ", "a: A", "): A"]);
        assert_eq!((second.about.as_str(), second.others), ("The one.", 1));
        for none in [json!(2), Value::Null] {
            let whole = of(none);
            assert_eq!(
                (whole.words, whole.about.as_str()),
                (["f(aa: A, a: A): A".into(), "".into(), "".into()], "All.")
            );
        }
        let own = json!({ "label": "f<T extends (x: A) => B>(x: A): B", "parameters": [{ "label": "x: A" }], "activeParameter": 0 });
        let own = signature(&json!({ "signatures": [own] })).unwrap();
        assert_eq!(own.words, ["f<T extends (x: A) => B>(", "x: A", "): B"]);
        assert_eq!(signature(&Value::Null), None);
        assert_eq!(signature(&json!({ "signatures": [] })), None);
    }

    #[test]
    fn a_renames_changes_are_read_whole_or_not_at_all() {
        let at = |line, from, to| json!({ "start": {"line": line, "character": from}, "end": {"line": line, "character": to} });
        let edit = |line| json!({ "range": at(line, 1, 5), "newText": "swell" });
        let of = |line| ([Position { line, character: 1 }, Position { line, character: 5 }], "swell".to_string());
        let files = vec![(PathBuf::from("/a b.ts"), vec![of(3), of(0)])];
        let plain = json!({ "changes": { "file:///a%20b.ts": [edit(3), edit(0)] } });
        assert_eq!(renamed(&plain), Some(files.clone()));
        let document =
            json!({ "textDocument": { "uri": "file:///a%20b.ts", "version": 1 }, "edits": [edit(3), edit(0)] });
        assert_eq!(renamed(&json!({ "documentChanges": [document.clone()] })), Some(files));
        let moves = json!({ "kind": "rename", "oldUri": "file:///a.ts", "newUri": "file:///b.ts" });
        assert_eq!(renamed(&json!({ "documentChanges": [document, moves] })), None);
        assert_eq!(renamed(&json!({ "changes": { "untitled:a": [edit(0)] } })), None);
        assert_eq!(renamed(&json!({ "changes": { "file:///a.ts": [{ "newText": "x" }] } })), None);
        assert_eq!(renamed(&Value::Null), Some(Vec::new()));
        assert_eq!(renames(&json!({ "range": at(0, 1, 5), "placeholder": "tide" })), Some("tide"));
        assert_eq!(renames(&Value::Null), None);
    }

    #[test]
    fn a_rename_from_the_definition_is_taken_if_it_has_the_word_asked_of() {
        let edit = |line: usize| {
            let at = |character: usize| json!({ "line": line, "character": character });
            json!({ "range": { "start": at(2), "end": at(6) }, "newText": "swell" })
        };
        let (b, at) = (Path::new("/b.ts"), |line, character| Position { line, character });
        let first = json!({ "changes": { "file:///b.ts": [edit(0), edit(1)] } });
        let wider = json!({ "changes": { "file:///a.ts": [edit(0)], "file:///b.ts": [edit(0), edit(1)] } });
        assert!(renames_only(&first, b) && !renames_only(&wider, b) && !renames_only(&Value::Null, b));
        assert!(renames_too(&wider, &first, b, at(1, 2)));
        assert!(!renames_too(&wider, &first, b, at(2, 2)), "not the word asked of");
        let less = json!({ "changes": { "file:///a.ts": [edit(0)], "file:///b.ts": [edit(0)] } });
        assert!(!renames_too(&less, &first, b, at(0, 2)) && !renames_too(&Value::Null, &first, b, at(0, 2)));
        let source = |file: &str| is_source(Path::new(file));
        assert!(source("/app/src/a.ts") && source("/app/src/d.ts"));
        assert!(!source("/app/node_modules/x/a.ts") && !source("/app/dist/a.d.ts"));
    }

    #[test]
    fn what_is_done_before_it_is_ready_follows_once_as_it_then_is() {
        let mut client = client();
        let (one, two) = (Path::new("/w/a b/1.ts"), Path::new("/w/a b/2.ts"));
        assert!(client.open(one, "typescript", "a").is_empty());
        assert!(client.open(two, "typescript", "b").is_empty());
        assert!(client.edit(one, "ab").is_empty());
        assert!(client.close(two).is_empty());
        assert!(client.set_folders(vec!["/w/a b".into(), "/w/c".into()]).is_empty());
        assert!(client.ask("textDocument/hover", json!({})).is_none(), "its places are not known yet");
        let folders = json!({ "supported": true, "changeNotifications": true });
        let sent = ready(&mut client, json!({ "workspace": { "workspaceFolders": folders } }));
        assert_eq!(methods(&sent), ["initialized", "workspace/didChangeWorkspaceFolders", "textDocument/didOpen"]);
        assert_eq!(sent[1]["params"]["event"]["added"], json!([{ "uri": "file:///w/c", "name": "c" }]));
        assert_eq!(sent[2]["params"]["textDocument"]["text"], "ab");
        assert_eq!(sent[2]["params"]["textDocument"]["uri"], "file:///w/a%20b/1.ts");
    }

    #[test]
    fn what_is_wrong_is_read_the_worst_first_and_again_when_it_says_so() {
        let at =
            |line: u64| json!({ "start": { "line": line, "character": 1 }, "end": { "line": line, "character": 2 } });
        let items = json!([
            { "range": at(3), "severity": 4, "message": "unused" },
            { "range": at(1), "message": " bad " },
            { "message": "nowhere" },
            { "range": at(2), "severity": 2, "message": "é".repeat(DIAGNOSTIC) },
        ]);
        let found = diagnostics(&json!({ "kind": "full", "items": items })).unwrap();
        let read: Vec<_> = found.iter().map(|of| (of.severity, of.at[0].line, of.text.len())).collect();
        assert_eq!(read, [(1, 1, 3), (2, 2, DIAGNOSTIC), (4, 3, 6)]);
        assert_eq!(diagnostics(&json!({ "kind": "unchanged", "resultId": "1" })), None);
        let read = client().read(&json!({ "id": "r1", "method": "workspace/diagnostic/refresh" }));
        assert_eq!((read.events, read.replies[0]["result"].clone()), (vec![Event::Again], Value::Null));
        assert!(read.replies[0].get("error").is_none());
    }

    #[test]
    fn an_opening_answered_with_nothing_is_broken() {
        for answer in [json!({ "id": 0 }), json!({ "id": 0, "result": null }), json!({ "id": 0, "result": {} })] {
            let read = client().read(&answer);
            assert!(matches!(read.events[..], [Event::Broken(_)]) && read.replies.is_empty(), "{answer}");
        }
    }

    #[test]
    fn one_asked_to_end_is_told_nothing_more() {
        let mut client = client();
        ready(&mut client, json!({ "textDocumentSync": 2 }));
        let file = Path::new("/w/x");
        client.open(file, "rust", "a");
        let stop = client.stop().unwrap();
        assert_eq!(methods(&stop), ["shutdown"]);
        assert_eq!(client.stop(), Some(vec![]));
        assert!(client.edit(file, "b").is_empty() && client.close(file).is_empty());
        assert!(client.open(file, "rust", "c").is_empty() && client.ask("x", Value::Null).is_none());
        assert_eq!(methods(&client.read(&json!({ "id": stop[0]["id"], "result": null })).replies), ["exit"]);
    }

    #[test]
    fn an_edit_is_sent_as_the_server_asks() {
        let edit = |sync: Value| {
            let mut client = client();
            ready(&mut client, json!({ "textDocumentSync": sync }));
            client.open(Path::new("/w/x"), "rust", "é = 1");
            let sent = client.edit(Path::new("/w/x"), "é = 21");
            assert!(client.edit(Path::new("/w/x"), "é = 21").is_empty(), "the same text says nothing");
            sent.first().map(|sent| sent["params"]["contentChanges"][0].clone())
        };
        let at = json!({ "line": 0, "character": 4 });
        assert_eq!(edit(json!(2)), Some(json!({ "range": { "start": at, "end": at }, "text": "2" })));
        assert_eq!(edit(json!({ "openClose": true, "change": 1 })), Some(json!({ "text": "é = 21" })));
        assert_eq!(edit(json!(0)), None);
        assert_eq!(edit(Value::Null), None);
    }

    #[test]
    fn a_servers_question_always_has_an_answer() {
        let mut client = client();
        let mut reply = |method: &str, params: Value| {
            let read = client.read(&json!({ "id": "q", "method": method, "params": params }));
            assert_eq!(read.replies[0]["id"], "q");
            read.replies[0].clone()
        };
        assert_eq!(
            reply("workspace/configuration", json!({ "items": [{}, { "section": "js/ts" }, { "section": "editor" }] }))
                ["result"],
            json!([null, { "on": true }, null])
        );
        assert_eq!(reply("window/workDoneProgress/create", json!({}))["result"], Value::Null);
        assert_eq!(reply("workspace/applyEdit", json!({}))["error"]["code"], -32601);
    }

    #[test]
    fn long_work_is_said_when_what_is_shown_changes() {
        let mut client = client();
        let mut said = |token: u64, value: Value| {
            let params = json!({ "token": token, "value": value });
            client.read(&json!({ "method": "$/progress", "params": params })).events
        };
        let working = |title: &str| vec![Event::Working(Some(Untrusted::new(title, WORDS)))];
        assert_eq!(said(1, json!({ "kind": "begin", "title": "Loading" })), working("Loading"));
        assert_eq!(said(2, json!({ "kind": "begin", "title": "Indexing" })), []);
        assert_eq!(said(1, json!({ "kind": "report", "percentage": 5 })), []);
        assert_eq!(said(1, json!({ "kind": "end" })), working("Indexing"));
        assert_eq!(said(2, json!({ "kind": "end" })), [Event::Working(None)]);
    }

    #[test]
    fn a_words_uses_are_those_within_a_line() {
        let at = |[line, from, last, to]: [u32; 4]| {
            let (start, end) = (json!({ "line": line, "character": from }), json!({ "line": last, "character": to }));
            json!({ "range": { "start": start, "end": end }, "kind": 2 })
        };
        let answer = json!([at([1, 2, 1, 6]), at([1, 2, 3, 6]), { "range": null }, at([4, 0, 4, 4])]);
        let found: Vec<_> =
            highlights(&answer).iter().map(|[from, to]| (from.line, from.character, to.character)).collect();
        assert_eq!(found, [(1, 2, 6), (4, 0, 4)]);
        assert!(highlights(&Value::Null).is_empty());
    }

    #[test]
    fn references_are_those_in_files() {
        let range =
            |line: u32| json!({ "start": { "line": line, "character": 2 }, "end": { "line": line, "character": 5 } });
        let answer = json!([
            { "uri": "file:///a%20b.ts", "range": range(1) },
            { "uri": "untitled:c.ts", "range": range(2) },
            { "uri": "file:///d.ts" },
            { "uri": "file:///e.ts", "range": range(3) },
        ]);
        let found =
            references(&answer).into_iter().map(|(path, [from, to])| (path, from.line, from.character, to.character));
        assert_eq!(found.collect::<Vec<_>>(), [("/a b.ts".into(), 1, 2, 5), ("/e.ts".into(), 3, 2, 5)]);
        assert!(references(&Value::Null).is_empty());
    }

    #[test]
    fn a_names_other_definitions_are_each_named_once() {
        let at = |line, [from, to]: [usize; 2]| {
            let place = |character| json!({ "line": line, "character": character });
            json!({ "uri": "file:///a.ts", "range": { "start": place(from), "end": place(to) } })
        };
        let found = |answer: Value, file: &str, line, character| {
            let found = definitions(&answer, Path::new(file), Position { line, character });
            found.into_iter().map(|(_, [from, _])| from.line).collect::<Vec<_>>()
        };
        let all = json!([at(1, [6, 10]), at(4, [5, 9]), at(4, [5, 9])]);
        assert_eq!(found(all.clone(), "/b.ts", 1, 7), [1, 4]);
        assert_eq!(found(all.clone(), "/a.ts", 1, 7), [4], "asked at one");
        assert_eq!(found(all, "/a.ts", 1, 11), [1, 4]);
        assert_eq!(found(at(1, [6, 10]), "/b.ts", 0, 0), [1], "one, in no list");
        let many = Value::Array((0..DEFINED + 9).map(|line| at(line, [0, 4])).collect());
        assert_eq!(found(many, "/b.ts", 0, 0).len(), DEFINED);
        assert!(found(at(1, [6, 10]), "/a.ts", 1, 6).is_empty() && found(Value::Null, "/a.ts", 0, 0).is_empty());
    }

    #[test]
    fn a_definition_is_the_first_place_named() {
        let at = |uri: &str, line| json!({ "uri": uri, "range": { "start": { "line": line, "character": 2 } } });
        let found = |answer: Value| definition(&answer).map(|(path, at)| (path, at.line, at.character));
        let file = PathBuf::from("/a b/é.ts");
        let one = at(&address(&file), 3);
        assert_eq!(found(one.clone()), Some((file.clone(), 3, 2)));
        assert_eq!(found(json!([one, at("file:///c.ts", 1)])), Some((file, 3, 2)));
        for none in [
            json!([]),
            Value::Null,
            at("untitled:a", 1),
            at("file://host/a", 1),
            at("file:///%é", 1),
            at("file:///%+A", 1),
        ] {
            assert_eq!(found(none.clone()), None, "{none}");
        }
    }

    #[test]
    fn what_is_not_plain_is_not_offered_and_an_import_names_its_item() {
        let place = |line: u32, character: u32| json!({ "line": line, "character": character });
        let edit = json!({ "newText": "?.a", "range": { "start": { "line": 1, "character": 1 }, "end": { "line": 1, "character": 3 } } });
        let (word, whole) = (json!({ "start": place(0, 0), "end": place(0, 1) }), json!({}));
        let two = json!({ "newText": "tide", "insert": word, "replace": whole });
        let items = json!([
            { "label": "tide", "kind": 6, "sortText": "15", "textEdit": two },
            { "label": "a", "kind": 5, "sortText": "11", "filterText": ".a", "insertText": "no", "textEdit": edit },
            { "label": "imported", "kind": 6, "sortText": "16", "detail": "const", "labelDetails": { "description": "./b" }, "data": { "autoImport": {} } },
            { "label": "used", "additionalTextEdits": [{}] },
            { "label": "two", "insertText": "a\nb" },
            { "label": "\u{1b}[2J" },
            { "kind": 99 },
        ]);
        let read = |answer: Value| -> Vec<_> {
            completions(&answer).into_iter().map(|c| (c.label, c.kind, c.filter, c.text, c.over)).collect()
        };
        let row = |label: &str, kind, filter: &str, text: &str, over| {
            (label.to_string(), kind, filter.to_string(), text.to_string(), over)
        };
        let at = |line, from, to| Some([from, to].map(|character| Position { line, character }));
        let offered = [
            row("a", "field", ".a", "?.a", at(1, 1, 3)),
            row("tide", "variable", "tide", "tide", at(0, 0, 1)),
            row("imported", "variable", "imported", "imported", None),
        ];
        assert_eq!(read(items.clone()), offered);
        assert_eq!(read(json!({ "isIncomplete": false, "items": items })), offered);
        assert_eq!(read(Value::Null), []);
        // By its number in the answer, which is in another order.
        let adds: Vec<_> = completions(&items).into_iter().map(|c| (c.adds, c.detail)).collect();
        assert_eq!(adds, [(None, String::new()), (None, String::new()), (Some(2), "./b".into())]);
        assert_eq!(completion_item(&items, 2).map(|item| &item["label"]), Some(&json!("imported")));
        let edit = json!({ "newText": "import b\n", "range": { "start": place(0, 0), "end": place(0, 0) } });
        let top = [Position { line: 0, character: 0 }; 2];
        assert_eq!(additions(&json!({ "additionalTextEdits": [edit, {}] })), [(top, "import b\n".to_string())]);
        assert_eq!(additions(&Value::Null), []);
    }

    #[test]
    fn a_snippet_is_offered_by_its_name_with_what_it_changes_before_it() {
        let place = |line: u32, character: u32| json!({ "line": line, "character": character });
        let range = |line, from, to| json!({ "start": place(line, from), "end": place(line, to) });
        let snippet = |label: &str, filter: &str, text: &str, edits: Value| {
            json!({
                "label": label, "filterText": filter, "insertTextFormat": 2, "additionalTextEdits": edits,
                "textEdit": { "newText": text, "insert": range(2, 2, 4), "replace": range(2, 2, 4) },
            })
        };
        let import = json!([{ "newText": "Cargo, ", "range": range(0, 9, 9) }]);
        let items = json!([
            snippet("load", "load", "load(c: Cargo) {\n\t$0\n}", import),
            // TypeScript 7.0's filter is its text; 7.1's an object method's.
            snippet("title?", "title=\"$1\"", "title=\"$1\"", json!([])),
            snippet("sail", "sail() {\n},", "sail() {\n},", json!([])),
            snippet("after", "after", "after", json!([{ "newText": "x", "range": range(2, 4, 4) }])),
            snippet("odd", "odd", "odd", json!([{}])),
            snippet("bell", "bell", "\u{7}", json!([])),
        ]);
        let read: Vec<_> =
            completions(&items).into_iter().map(|c| (c.label, c.filter, c.snippet, c.edits.len())).collect();
        let row = |label: &str, filter: &str, edits| (label.to_string(), filter.to_string(), true, edits);
        assert_eq!(read, [row("load", "load", 1), row("sail", "sail", 0), row("title?", "title", 0)]);
    }

    #[test]
    fn members_stay_as_sent_and_other_names_go_by_their_label() {
        let item = |label: &str, kind: u32, sort: &str| json!({ "label": label, "kind": kind, "sortText": sort });
        let labels = |items: Value| completions(&items).into_iter().map(|offer| offer.label).collect::<Vec<_>>();
        let members =
            json!([item("status", 10, "11"), item("filter", 2, "11"), item("at", 5, "10"), item("fill", 2, "11")]);
        assert_eq!(labels(members), ["at", "status", "filter", "fill"]);
        let names = json!([item("tide", 6, "11"), item("boat", 3, "15"), item("sail", 3, "11")]);
        assert_eq!(labels(names), ["sail", "tide", "boat"]);
        let scope = json!([item("Zed", 10, "11"), item("Bee", 10, "11"), item("Apple", 8, "11")]);
        assert_eq!(labels(scope), ["Apple", "Bee", "Zed"], "a type's parameters among the names in scope");
        // One sent with no `sortText` is as one with an empty one.
        assert_eq!(labels(json!([{ "label": "tide", "kind": 6 }, item("sail", 3, "")])), ["sail", "tide"]);
    }

    #[test]
    fn a_hovers_text_is_read_and_cut() {
        let text = |value: &str| hover_text(&json!({ "contents": { "kind": "markdown", "value": value } }));
        assert_eq!(text("**a**\n").as_deref(), Some("**a**"));
        assert_eq!(text("\n"), None);
        assert_eq!(hover_text(&Value::Null), None);
        assert_eq!(text(&"é".repeat(HOVER)).map(|text| text.len()), Some(HOVER));
    }

    #[test]
    fn answers_nobody_asked_for_are_dropped_and_an_error_is_one() {
        let mut client = client();
        ready(&mut client, json!({}));
        assert!(client.read(&json!({ "id": 7, "result": 1 })).events.is_empty());
        assert!(client.read(&json!({ "id": 0, "result": {} })).events.is_empty(), "a second opening");
        let (id, _) = client.ask("x", Value::Null).unwrap();
        let answer = json!({ "id": id, "error": { "code": 1, "message": "no" } });
        assert_eq!(client.read(&answer).events, [Event::Answer { id, result: Err(Untrusted::new("no", WORDS)) }]);
        assert!(client.read(&answer).events.is_empty(), "answered twice");
    }
}
