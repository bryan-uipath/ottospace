//! The user's language servers, run as the model wants them (`ottospace_core::model::language`), and
//! what one says of the word at the caret, or offers to finish it, drawn beside it. Design: `docs/ai/language-support/plan.md`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::SystemTime;

use gpui::{
    AnyElement, Bounds, Context, Corner, Div, FontWeight, HighlightStyle, MouseDownEvent, Pixels, StyledText, Window,
    anchored, div, point, prelude::*, px,
};
use ottospace_core::changes::short_path;
use ottospace_core::complete::MAX_ROWS;
use ottospace_core::model::Origin;
use ottospace_core::model::completion::{Listed, Offer};
use ottospace_core::model::hint::Call;
use ottospace_core::model::language::{
    Doing, Edit, Hover, LONGEST, Place, Revision, Shows, Spot, Step, Use, Want, Wanted,
};
use ottospace_core::model::problems::{Fault, Level};
use ottospace_core::model::references::{MOST, Reference};
use ottospace_core::model::rename::{Changed, MOST as MOST_RENAMED};
use ottospace_core::settings::expand_home;
use ottospace_core::snippet;
use ottospace_core::transcript::clean;
use ottospace_core::{Action, Effect, PaneId, theme};
use ottospace_lsp::client::{
    Completion, Diagnostic, Event, Signature, additions, address, completion_item, completions, definition,
    definitions, diagnostics, highlights, hover_text, is_source, references, renamed, renames, renames_only,
    renames_too, signature,
};
use ottospace_lsp::known::TYPESCRIPT;
use ottospace_lsp::position::{Encoding, Position, position};
use ottospace_lsp::server::Server;
use serde_json::{Value, json};

use crate::Workspace;
use crate::commands::lit_text;
use crate::conversation::{Links, bare_code};
use crate::look::rgb;
use crate::markdown::{self, Block};

/// The hover's widest and tallest, in points.
const WIDEST: f32 = 560.;
const TALLEST: f32 = 320.;
/// A call's parameters' shortest: one line.
const HINT: f32 = 36.;
/// The least room under a line for the completion list, when the line's other side is a call's parameters'.
const UNDER: f32 = 160.;
/// The completion list's width, and its rows' height.
const LIST: f32 = 340.;
const ROW: f32 = 22.;
/// The most characters of an import's module.
const MODULE: usize = 26;

struct Running {
    server: Server,
    program: String,
    folders: Vec<PathBuf>,
    /// What it has open.
    files: BTreeMap<String, Revision>,
    /// The questions it is on: its number for each, where in the file, and the text it was asked of.
    asked: Vec<(u64, Question, Position, Option<Revision>)>,
    at: Doing,
    /// Why it cannot be spoken to, said once it has ended.
    broken: Option<String>,
}

/// A question held until its server is ready.
struct Question {
    ask: u64,
    about: About,
    repo: String,
    file: String,
    byte: usize,
    /// When it was asked.
    at: SystemTime,
}

enum About {
    Word(Want),
    /// What else this offer, taken, changes.
    Item(Value),
    /// It named this, everywhere.
    Rename(String),
    /// Where the name of that rename is defined, `first` its answer if nowhere better.
    Defined {
        to: String,
        first: Value,
    },
    /// The rename again, from there.
    Wider {
        first: Value,
    },
}

/// Question `was` stays beside a new one of `want`: one asked by itself takes only its own's place, a file's problems
/// the same file's, never the user's. An offer taken, and a rename, is always answered.
fn apart(was: &Question, want: Want, file: &str) -> bool {
    let own = |want: Want| matches!(want, Want::Uses | Want::Leads | Want::Problems | Want::Call).then_some(want);
    match was.about {
        About::Word(of) => own(of) != own(want) || want == Want::Problems && was.file != file,
        About::Item(_) | About::Rename(_) | About::Defined { .. } | About::Wider { .. } => true,
    }
}

pub(crate) struct Languages {
    running: HashMap<String, Running>,
    held: Vec<Question>,
    /// The answer the list on show is of, by its question: an offer taken is asked about as it came.
    offered: Option<(u64, Value)>,
    /// The hover's text parsed, by its question.
    blocks: Option<(u64, Vec<Block>)>,
    placed: (Sender<Step>, Receiver<Step>),
}

/// What is wrong is marked and said in one colour.
pub(crate) fn level_colour(level: Level) -> theme::Token {
    match level {
        Level::Error => theme::ERROR,
        Level::Warning => theme::WARNING,
        Level::Hint => theme::MUTED,
    }
}

/// The word's card goes over the line in the lower half of `area`; with a call's parameters on show, only where there is no
/// room under it, as those go over the line.
fn card_over(caret: Bounds<Pixels>, area: Bounds<Pixels>, called: bool) -> bool {
    match called {
        true => area.bottom() - caret.bottom() < px(UNDER),
        false => caret.center().y > area.center().y,
    }
}

/// `card` over or under `caret`, from `left` on.
fn hung(card: impl IntoElement, caret: Bounds<Pixels>, left: Pixels, over: bool) -> AnyElement {
    let (corner, at) = match over {
        true => (Corner::BottomLeft, point(left, caret.top() - px(4.))),
        false => (Corner::TopLeft, point(left, caret.bottom() + px(4.))),
    };
    let card = anchored().anchor(corner).position(at).snap_to_window_with_margin(px(8.)).child(card);
    gpui::deferred(card).with_priority(1).into_any_element()
}

fn problem_row(level: Level, text: &str) -> Div {
    let label = div().flex_none().text_color(rgb(level_colour(level))).child(format!("{level:?}"));
    div().flex().gap_2().child(label).child(div().min_w_0().child(clean(text)))
}

impl Default for Languages {
    fn default() -> Self {
        Self { running: HashMap::new(), held: Vec::new(), offered: None, blocks: None, placed: mpsc::channel() }
    }
}

/// `file`'s checkout, and the repository it is a worktree of, only if that names it back
/// (`common_dir`): any folder may hold a `.git` file that says so.
fn place(file: &str) -> Option<Place> {
    let dir = Path::new(file).parent()?;
    let (checkout, _) = crate::repos::checkout_of(dir)?;
    let common = ottospace_sessions::git::common_dir(&checkout).filter(|common| common.ends_with(".git"));
    let repo = common.as_deref().and_then(Path::parent).unwrap_or(&checkout);
    let text = |path: &Path| path.to_string_lossy().into_owned();
    Some(Place { repo: text(repo), checkout: text(&checkout) })
}

/// The place a definition's answer names.
fn spot(answer: &serde_json::Value, utf16: bool) -> Option<Spot> {
    let (file, at) = definition(answer)?;
    spot_in(file, at, utf16)
}

fn spot_in(file: PathBuf, at: Position, utf16: bool) -> Option<Spot> {
    // As a viewer's: one through a link is of the same file.
    let file = file.canonicalize().unwrap_or(file);
    Some(spot_of(file.to_str()?, at, utf16))
}

fn spot_of(file: &str, at: Position, utf16: bool) -> Spot {
    let [line, column] = [at.line, at.character].map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    Spot { file: file.to_string(), line, column, utf16 }
}

/// Each place `found` once, those of `own` first, to one past the most listed: more are not read.
fn first_references(found: Vec<(PathBuf, [Position; 2])>, own: &str) -> Vec<(PathBuf, [Position; 2])> {
    let mut seen = HashSet::new();
    let (mut first, rest): (Vec<_>, Vec<_>) = found
        .into_iter()
        .filter(|(path, [from, _])| seen.insert((path.clone(), from.line, from.character)))
        .partition(|(path, _)| path == Path::new(own));
    first.extend(rest);
    first.truncate(MOST + 1);
    first
}

/// Each place `found` with its line: in the `open` files' text, else as its file is on disk.
fn read_references(found: Vec<(PathBuf, [Position; 2])>, open: HashMap<String, String>, utf16: bool) -> Vec<Reference> {
    let mut real: HashMap<PathBuf, String> = HashMap::new();
    // One file's text at a time: a server names a file's together.
    let mut last = (String::new(), String::new());
    let mut read = |(path, [from, to]): (PathBuf, [Position; 2])| {
        // As a viewer's: one through a link is of the same file.
        let file = real.entry(path).or_insert_with_key(|path| crate::viewer::real_path(&path.to_string_lossy()));
        let text = open.get(file).unwrap_or_else(|| {
            if last.0 != *file {
                last = (file.clone(), crate::viewer::text_of(file).unwrap_or_default());
            }
            &last.1
        });
        // Not a minified one: each use would hold a copy of it.
        let line = text.lines().nth(from.line).filter(|line| line.len() <= LONGEST).unwrap_or_default().to_string();
        let ends = if to.line == from.line { u32::try_from(to.character).unwrap_or(u32::MAX) } else { u32::MAX };
        Reference { at: spot_of(file, from, utf16), ends, line }
    };
    found.into_iter().map(&mut read).collect()
}

/// Each file a rename's `answer` changes, with its text unless it is one of those `open`. None if one may not be
/// written, or one changed on disk since it was `asked`: the answer may be of its text before.
fn read_changed(
    answer: &Value,
    open: &HashSet<String>,
    utf16: bool,
    asked: SystemTime,
) -> Result<Vec<Changed>, String> {
    let files = renamed(answer).ok_or("it asks for more than changes of text")?;
    if files.len() > MOST_RENAMED {
        return Err(format!("it changes {} files, more than the {MOST_RENAMED} one rename may", files.len()));
    }
    let read = |(path, edits): (PathBuf, _)| {
        let file = crate::viewer::real_path(&path.to_string_lossy());
        if let Some(why) = crate::editing::not_to_write(Path::new(&file)) {
            return Err(format!("it changes {}, which {why}", file.rsplit('/').next().unwrap_or(&file)));
        }
        let text = (!open.contains(&file)).then(|| crate::editing::text_and_stamp(Path::new(&file))).flatten();
        // After it is read: what was read is from before, then.
        if crate::editing::changed_since(Path::new(&file), asked) {
            return Err(format!("{} changed meanwhile: try again", file.rsplit('/').next().unwrap_or(&file)));
        }
        Ok(Changed { edits: edits_of(&file, edits, utf16), file, text })
    };
    files.into_iter().map(read).collect()
}

fn edits_of(file: &str, edits: Vec<([Position; 2], String)>, utf16: bool) -> Vec<Edit> {
    let place = |at| spot_of(file, at, utf16);
    edits.into_iter().map(|([from, to], text)| Edit { from: place(from), to: place(to), text }).collect()
}

/// What a completion's answer offers in `file`, asked at `asked`.
fn offers(answer: &serde_json::Value, file: &str, asked: Position, utf16: bool) -> Vec<Offer> {
    let offer = |c: Completion| {
        let (text, stops) = if c.snippet { snippet::parse(&c.text) } else { (c.text, Vec::new()) };
        // What a snippet types after its name, e.g. a method's `(to: string): void {`: more than a word.
        let line = text.lines().next().filter(|_| c.snippet).unwrap_or_default();
        let after = line.split_once(&c.filter).map_or("", |(_, after)| after);
        Offer {
            from: c.over.map(|[from, _]| spot_of(file, from, utf16)),
            adds: c.adds,
            past: (c.over.filter(|[_, to]| to.line == asked.line))
                .and_then(|[_, to]| u32::try_from(to.character.saturating_sub(asked.character)).ok())
                .unwrap_or(0),
            label: c.label,
            kind: c.kind,
            detail: if c.detail.is_empty() { after.trim().to_string() } else { c.detail },
            filter: c.filter,
            text,
            stops,
            edits: edits_of(file, c.edits, utf16),
        }
    };
    completions(answer).into_iter().map(offer).collect()
}

impl Running {
    fn start(wanted: &Wanted) -> Result<Self, String> {
        let folders: Vec<PathBuf> = wanted.folders.iter().map(PathBuf::from).collect();
        let program = expand_home(&wanted.program, &crate::config::user_home());
        // One by its name alone, or relative, could be the checkout's own.
        if !Path::new(&program).is_absolute() {
            return Err(format!("{program} is no full path: name one in editor.language_servers"));
        }
        let mut command = Command::new(&program);
        command.args(TYPESCRIPT.args).current_dir(folders.first().map_or(Path::new(&wanted.repo), PathBuf::as_path));
        let server = Server::start(
            command,
            folders.clone(),
            [TYPESCRIPT.options(), TYPESCRIPT.settings()],
            ottospace_mac::wake::post,
        )
        .map_err(|error| format!("{program}: {error}"))?;
        let (program, files) = (wanted.program.clone(), BTreeMap::new());
        Ok(Self { server, program, folders, files, asked: Vec::new(), at: Doing::Starting, broken: None })
    }

    /// The files open, their text and their checkouts, as the model has them.
    fn follow(&mut self, wanted: &Wanted, model: &ottospace_core::Model) {
        let gone: Vec<String> = self.files.keys().filter(|file| !wanted.files.contains_key(*file)).cloned().collect();
        for file in gone {
            self.server.close(Path::new(&file));
            self.files.remove(&file);
        }
        // Before its files: one of a folder it does not have is of no project.
        let folders: Vec<PathBuf> = wanted.folders.iter().map(PathBuf::from).collect();
        if !folders.is_empty() && folders != self.folders {
            self.server.set_folders(folders.clone());
            self.folders = folders;
        }
        for (file, revision) in &wanted.files {
            if self.files.get(file) == Some(revision) {
                continue;
            }
            let Some(text) = model.language_text(file) else { continue };
            // One open already is edited.
            let path = Path::new(file);
            self.server.open(path, TYPESCRIPT.language(path).unwrap_or("typescript"), text);
            self.files.insert(file.clone(), *revision);
        }
    }

    /// Asks `question`; back while it is not ready.
    fn ask(&mut self, question: Question, text: &str) -> Option<Question> {
        let Some(encoding) = self.server.encoding() else { return Some(question) };
        let at = position(text, question.byte, encoding);
        let mut params = json!({
            "textDocument": { "uri": address(Path::new(&question.file)) },
            "position": { "line": at.line, "character": at.character },
        });
        let (method, params) = match &question.about {
            About::Word(Want::Hover) => ("textDocument/hover", params),
            About::Word(Want::Definition | Want::Leads) => ("textDocument/definition", params),
            About::Word(Want::References) => {
                params["context"] = json!({ "includeDeclaration": true });
                ("textDocument/references", params)
            }
            About::Word(Want::Rename) => ("textDocument/prepareRename", params),
            About::Rename(to) => {
                params["newName"] = json!(to);
                ("textDocument/rename", params)
            }
            About::Word(Want::Completion) => ("textDocument/completion", params),
            About::Word(Want::Call) => ("textDocument/signatureHelp", params),
            About::Word(Want::Uses) => ("textDocument/documentHighlight", params),
            About::Word(Want::Problems) => {
                ("textDocument/diagnostic", json!({ "textDocument": params["textDocument"] }))
            }
            About::Item(item) => ("completionItem/resolve", item.clone()),
            // Asked by `wider`, once the rename is answered: never held.
            About::Defined { .. } | About::Wider { .. } => return None,
        };
        let Some(id) = self.server.ask(method, params) else { return Some(question) };
        if let About::Word(want) = question.about {
            self.asked.retain(|(_, asked, ..)| apart(asked, want, &question.file));
        }
        let revision = self.files.get(&question.file).copied();
        self.asked.push((id, question, at, revision));
        None
    }

    /// A rename's answer `said`, or none yet: one of its own file alone is asked again where the name is defined, and that
    /// taken if it changes the word too (`renames_too`).
    fn wider(
        &mut self,
        mut question: Question,
        at: Position,
        said: Result<Value, String>,
    ) -> Option<Result<Value, String>> {
        let place = |file: &Path, at: Position| json!({ "textDocument": { "uri": address(file) }, "position": { "line": at.line, "character": at.character } });
        let file = PathBuf::from(&question.file);
        let (method, params, about, first) = match (question.about, said) {
            (About::Rename(to), Ok(first)) if renames_only(&first, &file) => {
                let about = About::Defined { to, first: first.clone() };
                ("textDocument/definition", place(&file, at), about, first)
            }
            (About::Defined { to, first }, said) => {
                let found = said.ok().and_then(|said| definition(&said));
                let Some((source, from)) = found.filter(|(source, _)| is_source(source)) else {
                    return Some(Ok(first));
                };
                let mut params = place(&source, from);
                params["newName"] = json!(to);
                ("textDocument/rename", params, About::Wider { first: first.clone() }, first)
            }
            (About::Wider { first }, said) => {
                return Some(Ok(said.ok().filter(|said| renames_too(said, &first, &file, at)).unwrap_or(first)));
            }
            (_, said) => return Some(said),
        };
        let Some(id) = self.server.ask(method, params) else { return Some(Ok(first)) };
        question.about = about;
        self.asked.push((id, question, at, None));
        None
    }
}

impl Workspace {
    pub(crate) fn language_effect(&mut self, effect: &Effect) {
        let at = SystemTime::now();
        match effect {
            Effect::LanguagePlace { file } => {
                let (file, tx) = (file.clone(), self.languages.placed.0.clone());
                std::thread::spawn(move || {
                    let place = place(&file);
                    let _ = tx.send(Step::Placed { file, place });
                    ottospace_mac::wake::post();
                });
            }
            Effect::LanguageRead { read, file, row } => {
                let line = row.and_then(|(pane, row)| self.diff_line(pane, row));
                let (read, file, tx) = (*read, file.clone(), self.languages.placed.0.clone());
                std::thread::spawn(move || {
                    let text = crate::viewer::text_of(&file);
                    let _ = tx.send(Step::Read { read, file, text, line });
                    ottospace_mac::wake::post();
                });
            }
            Effect::LanguageAsk { ask, want, repo, file, byte } => {
                let (repo, file) = (repo.clone(), file.clone());
                self.languages.held.retain(|held| apart(held, *want, &file));
                self.languages.held.push(Question {
                    ask: *ask,
                    about: About::Word(*want),
                    repo,
                    file,
                    byte: *byte,
                    at,
                });
            }
            Effect::LanguageAdds { ask, item, repo, file } => {
                let offered = self.languages.offered.as_ref().filter(|(of, _)| of == ask);
                if let Some(item) = offered.and_then(|(_, answer)| completion_item(answer, *item)) {
                    let (about, repo, file) = (About::Item(item.clone()), repo.clone(), file.clone());
                    self.languages.held.push(Question { ask: *ask, about, repo, file, byte: 0, at });
                }
            }
            Effect::LanguageRename { ask, repo, file, byte, to } => {
                let (about, repo, file) = (About::Rename(to.clone()), repo.clone(), file.clone());
                self.languages.held.push(Question { ask: *ask, about, repo, file, byte: *byte, at });
            }
            _ => {}
        }
    }

    /// The servers as the model wants them, and what they said since.
    pub(crate) fn sync_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut steps: Vec<Step> = self.languages.placed.1.try_iter().collect();
        let now = crate::now_ms();
        if self.model.language_rests(now) {
            steps.push(Step::Rest { now });
        }
        let wanted = self.model.language_wanted();
        let languages = &mut self.languages;
        // Megabytes, in a large repository.
        languages.offered.take_if(|(ask, _)| self.model.language_hover().is_none_or(|hover| hover.ask != *ask));
        // Dropped, one is killed with what it started.
        languages
            .running
            .retain(|repo, running| wanted.iter().any(|w| w.repo == *repo && w.program == running.program));
        for wanted in &wanted {
            if !languages.running.contains_key(&wanted.repo) {
                match Running::start(wanted) {
                    Ok(running) => drop(languages.running.insert(wanted.repo.clone(), running)),
                    Err(why) => {
                        steps.push(Step::Ended { repo: wanted.repo.clone(), why });
                        continue;
                    }
                }
            }
            if let Some(running) = languages.running.get_mut(&wanted.repo) {
                running.follow(wanted, &self.model);
            }
        }
        for mut question in std::mem::take(&mut languages.held) {
            // Its word may have been typed on while it was held.
            let on_show = self.model.language_hover().filter(|hover| hover.ask == question.ask);
            question.byte = on_show.map_or(question.byte, Hover::byte);
            let running = languages.running.get_mut(&question.repo);
            // No server or no text: the hover it was for is gone, or its server's end is said.
            let waits = running.zip(self.model.language_text(&question.file));
            languages.held.extend(waits.and_then(|(running, text)| running.ask(question, text)));
        }
        let mut ended = Vec::new();
        for (repo, running) in &mut languages.running {
            while let Ok(event) = running.server.events().try_recv() {
                match event {
                    Event::Answer { id, result } => {
                        let Some(asked) = running.asked.iter().position(|(asked, ..)| *asked == id) else { continue };
                        let (_, question, at, revision) = running.asked.swap_remove(asked);
                        let result = result.map_err(|why| why.text().to_string());
                        let (ask, since) = (question.ask, question.at);
                        let utf16 = running.server.encoding() == Some(Encoding::Utf16);
                        let want = match question.about {
                            About::Word(want) => want,
                            About::Rename(_) | About::Defined { .. } | About::Wider { .. } => {
                                let Some(result) = running.wider(question, at, result) else { continue };
                                let open = self.model.texts_open().map(str::to_string).collect();
                                let tx = languages.placed.0.clone();
                                std::thread::spawn(move || {
                                    let said = result.and_then(|said| read_changed(&said, &open, utf16, since));
                                    let _ = tx.send(Step::Renamed { ask, said });
                                    ottospace_mac::wake::post();
                                });
                                continue;
                            }
                            // Of another text by now, or once an import before it is in: asked again.
                            About::Item(_)
                                if revision != self.model.revision_now(&question.file)
                                    || steps.iter().any(|step| matches!(step, Step::Added { .. })) =>
                            {
                                let text = self.model.language_text(&question.file);
                                languages.held.extend(text.and_then(|text| running.ask(question, text)));
                                continue;
                            }
                            About::Item(_) => {
                                let said = result.map(|said| edits_of(&question.file, additions(&said), utf16));
                                steps.extend(revision.map(|revision| Step::Added { ask, revision, said }));
                                continue;
                            }
                        };
                        // Defined in several places: listed, as its uses are.
                        let several = result.as_ref().ok().filter(|_| want == Want::Definition);
                        let several = several.map(|said| definitions(said, Path::new(&question.file), at));
                        let several = several.filter(|places| places.len() > 1);
                        steps.push(match want {
                            Want::Hover => Step::Answer { ask, said: result.map(|said| hover_text(&said)) },
                            Want::Definition if several.is_none() => {
                                let (file, at) = (Path::new(&question.file), at);
                                // Asked where it is defined too: the other place.
                                let said = result.map(|said| {
                                    let other = definitions(&said, file, at).pop();
                                    let other = other.and_then(|(path, [from, _])| spot_in(path, from, utf16));
                                    other.or_else(|| spot(&said, utf16))
                                });
                                Step::Found { ask, said }
                            }
                            Want::Leads => {
                                let places = result.map(|said| definitions(&said, Path::new(&question.file), at).len());
                                Step::Leads { ask, places: places.unwrap_or_default() }
                            }
                            Want::Call => {
                                let call = |of: Signature| {
                                    let [before, part, after] = of.words.map(|words| clean(&words));
                                    Call { before, part, after, about: clean(&of.about), others: of.others }
                                };
                                Step::Called { ask, said: result.map(|said| signature(&said).map(call)) }
                            }
                            Want::Rename => {
                                let said = result.and_then(|said| {
                                    renames(&said).map(str::to_string).ok_or("no name is here".into())
                                });
                                Step::Renames { ask, said }
                            }
                            Want::References | Want::Definition => {
                                let found = match result {
                                    Ok(_) if several.is_some() => several.unwrap_or_default(),
                                    Ok(said) => first_references(references(&said), &question.file),
                                    Err(why) => {
                                        steps.push(Step::Referred { ask, said: Err(why) });
                                        continue;
                                    }
                                };
                                // An open one's text may be unsaved: the server read that.
                                let named: HashSet<_> = found.iter().map(|(path, _)| path.to_string_lossy()).collect();
                                let open = running.files.keys().filter(|file| named.contains(file.as_str()));
                                let open = open.filter_map(|file| {
                                    Some((file.clone(), self.model.language_text(file)?.to_string()))
                                });
                                let (open, tx) = (open.collect(), languages.placed.0.clone());
                                std::thread::spawn(move || {
                                    let said = Ok(read_references(found, open, utf16));
                                    let _ = tx.send(Step::Referred { ask, said });
                                    ottospace_mac::wake::post();
                                });
                                continue;
                            }
                            Want::Uses => {
                                let used = |[from, to]: [Position; 2]| Use {
                                    line: from.line,
                                    columns: [from.character, to.character],
                                };
                                let uses = result.map(|said| highlights(&said)).unwrap_or_default();
                                Step::Used { ask, uses: uses.into_iter().map(used).collect(), utf16 }
                            }
                            Want::Problems => {
                                let fault = |of: Diagnostic| Fault {
                                    from: [of.at[0].line, of.at[0].character],
                                    to: [of.at[1].line, of.at[1].character],
                                    level: match of.severity {
                                        1 => Level::Error,
                                        2 => Level::Warning,
                                        _ => Level::Hint,
                                    },
                                    text: of.text,
                                };
                                let faults =
                                    result.and_then(|said| diagnostics(&said).ok_or("not a whole answer".into()));
                                Step::Faults {
                                    ask,
                                    faults: faults.map(|all| all.into_iter().map(fault).collect()),
                                    utf16,
                                }
                            }
                            Want::Completion => {
                                let said = result.map(|said| {
                                    let offers = offers(&said, &question.file, at, utf16);
                                    // Not a late one's, of another server.
                                    if self.model.language_hover().is_some_and(|hover| hover.ask == ask) {
                                        languages.offered = Some((ask, said));
                                    }
                                    offers
                                });
                                Step::Offered { ask, said }
                            }
                        });
                    }
                    Event::Again => steps.push(Step::Again { repo: repo.clone() }),
                    Event::Broken(why) => running.broken = Some(why.text().to_string()),
                    Event::Exited { code, stderr, .. } => {
                        let last = stderr.text().trim().lines().last().unwrap_or_default().to_string();
                        let how = code.map_or("it was killed".to_string(), |code| format!("it exited with {code}"));
                        let why = running.broken.take().unwrap_or(if last.is_empty() { how } else { last });
                        ended.push(repo.clone());
                        steps.push(Step::Ended { repo: repo.clone(), why });
                    }
                    // Work may begin, and end, before it is ready.
                    Event::Ready if running.at != Doing::Starting => {}
                    Event::Ready => running.at = Doing::Ready,
                    Event::Working(None) if running.server.encoding().is_none() => running.at = Doing::Starting,
                    Event::Working(None) => running.at = Doing::Ready,
                    // On one line: the status bar measures it.
                    Event::Working(Some(what)) => {
                        running.at =
                            Doing::Working(clean(&what.text().split_whitespace().collect::<Vec<_>>().join(" ")))
                    }
                }
            }
            // Compared, not told once: the model may have dropped it and wanted it again since.
            if self.model.language_at(repo).is_some_and(|at| *at != running.at) {
                steps.push(Step::At { repo: repo.clone(), at: running.at.clone() });
            }
        }
        ended.iter().for_each(|repo| drop(self.languages.running.remove(repo)));
        for step in steps {
            // Not a late one's: the hover on show may have its answer.
            if let Step::Answer { ask, said: Ok(Some(text)) } = &step
                && self.model.language_hover().is_some_and(|hover| hover.ask == *ask)
            {
                self.languages.blocks = Some((*ask, markdown::parse_with(text, None, markdown::CHAT)));
            }
            self.dispatch(Action::Language(step), Origin::System, window, cx);
            cx.notify();
        }
    }

    /// The rows of the completion list on show, as many as `room` has around the highlighted one: ↑ ↓ bring the rest.
    fn completion_rows(&self, list: &Listed, room: f32, cx: &mut Context<Self>) -> Div {
        // One is the note's.
        let most = MAX_ROWS.min((room / ROW) as usize - 1).max(1);
        let from = list.selected.saturating_sub(most - 1);
        let rows = list.rows.iter().enumerate().skip(from).take(most).map(|(at, row)| {
            let take = cx.listener(move |this: &mut Self, _: &MouseDownEvent, window, cx| {
                this.dispatch(Action::Language(Step::Take { row: at }), this.input, window, cx);
                cx.stop_propagation();
                cx.notify();
            });
            let detail = clean(&row.offer.detail);
            let said = match row.offer.adds {
                Some(_) => short_path(&detail, MODULE),
                None => [row.offer.kind, &detail].join(" ").trim().to_string(),
            };
            div()
                .id(("completion", at))
                .h(px(ROW))
                .px_1()
                .flex()
                .items_center()
                .gap_2()
                .rounded_sm()
                .cursor_pointer()
                .when(at == list.selected, |d| d.bg(rgb(theme::SELECTED)))
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .on_mouse_down(gpui::MouseButton::Left, take)
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .font_family(crate::terminal::font_family())
                        .child(lit_text(&row.offer.label, &row.matched, None).w_full()),
                )
                .child(crate::cut_text(said).flex_none().max_w(px(LIST / 2.)).text_color(rgb(theme::MUTED)))
        });
        let more = list.rows.len().saturating_sub(most);
        let note = (more > 0).then(|| {
            div()
                .h(px(ROW))
                .px_1()
                .flex()
                .items_center()
                .text_color(rgb(theme::MUTED))
                .child(format!("{more} more: ↑ ↓"))
        });
        div().w(px(LIST)).p_1().text_xs().flex().flex_col().children(rows.collect::<Vec<_>>()).children(note)
    }

    /// The hover of viewer `id`, or its completion list, beside its caret: under it, or over it in the view's lower half.
    /// The parameters of the call typed in viewer `id`, across its line from the hover and the list.
    pub(crate) fn language_hint(&self, id: PaneId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (call, from) = self.model.language_call(id)?;
        let view = self.viewers.get(&id)?;
        let (caret, area) = (view.caret_at.get()?, view.handle().bounds());
        let [above, below] = [caret.top() - area.top(), area.bottom() - caret.bottom()].map(|room| room - px(4.));
        // No room over the first line: under it, unless the list is there. Then it is over the pane's header.
        let listed = self.model.language_shown().is_some();
        let over = if listed { !card_over(caret, area, true) } else { above >= px(HINT) };
        // It stays where it came while the arguments are typed.
        let head = self.model.viewer(id)?.caret.as_ref()?.head;
        let typed = self.model.viewer_buffer(id)?.text().get(from..head).filter(|typed| !typed.contains('\n'));
        let left = (caret.left() - px(typed.map_or(0., |typed| view.width_of(typed, cx)) + 9.)).max(area.left());
        let text = format!("{}{}{}", call.before, call.part, call.after);
        let part = call.before.len()..call.before.len() + call.part.len();
        let lit = HighlightStyle {
            color: Some(rgb(theme::PRIMARY).into()),
            font_weight: Some(FontWeight::BOLD),
            ..Default::default()
        };
        let label = StyledText::new(text).with_highlights((!part.is_empty()).then_some((part, lit)));
        let others = (call.others > 0)
            .then(|| format!("{} more way{} to call it", call.others, if call.others == 1 { "" } else { "s" }));
        let about = Some(call.about.clone()).filter(|about| !about.is_empty());
        let muted = |text: String| div().text_color(rgb(theme::MUTED)).child(text);
        let card = crate::dialog::panel(theme::BORDER_STRONG)
            .id("language-hint")
            .relative()
            .max_w(px(WIDEST).min(area.size.width - px(16.)))
            .max_h(if over { above } else { below }.min(px(TALLEST)).max(px(HINT)))
            .overflow_y_scroll()
            .p_2()
            .text_sm()
            .occlude()
            .child(div().font_family(crate::terminal::font_family()).child(label))
            .children(about.map(muted))
            .children(others.map(muted))
            .child(crate::mark(&self.marks, crate::Mark::LanguageHint));
        Some(hung(card, caret, left, over))
    }

    pub(crate) fn language_card(&self, id: PaneId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let hover = self.model.language_hover().filter(|hover| hover.pane == id)?;
        let list = self.model.completions();
        // One that came by itself, with nothing to offer.
        if hover.quiet && list.is_none() {
            return None;
        }
        let view = self.viewers.get(&id)?;
        let (caret, area) = (view.caret_at.get()?, view.handle().bounds());
        let over = card_over(caret, area, self.model.language_call(id).is_some());
        let room = if over { caret.top() - area.top() } else { area.bottom() - caret.bottom() } - px(4.);
        let tallest = room.min(px(TALLEST)).max(px(60.));
        let words = |text: String| div().text_color(rgb(theme::MUTED)).child(text);
        let body = match &hover.shows {
            Shows::Unread => words("No language server reads this file.".into()),
            Shows::Past(why) => words((*why).into()),
            Shows::Setup => words("Name TypeScript 7's `tsc` in settings: editor.language_servers.typescript.".into()),
            Shows::NoRepo => words("This file is in no repository: a server starts only in one you turned on.".into()),
            Shows::Placing | Shows::Waiting => words("Asking TypeScript…".into()),
            Shows::Nothing if hover.want == Want::Definition => words("No definition found.".into()),
            Shows::Nothing if hover.want == Want::Call => words("The caret is in no call.".into()),
            Shows::Nothing if hover.want == Want::References => words("Nothing uses this.".into()),
            Shows::Nothing if hover.want == Want::Completion => words("Nothing finishes this.".into()),
            Shows::Nothing => words("Nothing is known here.".into()),
            Shows::Offers(_) => self.completion_rows(list.as_ref()?, f32::from(tallest) - 10., cx),
            Shows::Failed(why) => words(format!("TypeScript's server: {}", clean(why))),
            Shows::Said(Ok(text)) => words(text.clone()),
            Shows::Said(Err(why)) => problem_row(Level::Error, why),
            Shows::Naming { wrong, .. } => {
                // A field takes its colour as it is drawn, which the card does outside its pane: black if none is said.
                let field = div().flex().w(px(LIST)).text_color(rgb(theme::TEXT));
                let field = field.font_family(crate::terminal::font_family());
                let wrong = wrong.map(|why| div().text_xs().text_color(rgb(theme::ERROR)).child(why));
                div().flex().flex_col().gap_1().child(field.child(self.render_field("name", cx))).children(wrong)
            }
            Shows::Trust { repo } => {
                let name = Path::new(repo).file_name().unwrap_or_default().to_string_lossy();
                let does = "It runs on this Mac as you, and reads the repository's code and settings.";
                let act = |step: Step| {
                    move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                        this.dispatch(Action::Language(step.clone()), this.input, window, cx);
                        cx.notify();
                    }
                };
                let on =
                    self.word("language:on".into(), ("Turn on ↵", "Start it here from now on"), act(Step::TurnOn), cx);
                let not =
                    self.word("language:not".into(), ("Not now esc", "Ask again next time"), act(Step::Close), cx);
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(format!("Turn on TypeScript's language server in {name}?"))
                    .child(words(does.into()))
                    .child(div().flex().gap_2().child(on.text_color(rgb(theme::PRIMARY))).child(not))
            }
            Shows::Text(_) => {
                let (_, blocks) = self.languages.blocks.as_ref().filter(|(ask, _)| *ask == hover.ask)?;
                let of = Links::File { pane: id, dir: crate::viewer::name_and_dir(&hover.file).1 };
                let at = format!("language:{id}");
                let drawn = blocks.iter().enumerate().map(|(n, block)| match bare_code(block) {
                    Some(code) => code.into_any_element(),
                    None => self.block(&of, &at, n, block, &[], 0., cx),
                });
                div().flex().flex_col().gap_2().children(drawn.collect::<Vec<_>>())
            }
        };
        let problems = self.model.hover_problems();
        // With nothing more to say of the word, they are all there is.
        let body = (problems.is_empty() || !matches!(hover.shows, Shows::Nothing)).then_some(body);
        let problems: Vec<Div> =
            problems.into_iter().map(|problem| problem_row(problem.level, &problem.text)).collect();
        let body = div().flex().flex_col().gap_2().children(problems).children(body);
        // The list's names hang under their word's start (9: their inset): it does not move as that is typed on.
        let inset = list.as_ref().map_or(0., |list| view.width_of(list.typed, cx) + 9.);
        let left = (caret.left() - px(inset)).max(area.left());
        let close = cx.listener(|this: &mut Self, _: &MouseDownEvent, window, cx| {
            this.dispatch(Action::Language(Step::Close), this.input, window, cx);
            cx.notify();
        });
        let card = crate::dialog::panel(theme::BORDER_STRONG)
            .id("language-hover")
            .relative()
            .max_w(px(WIDEST).min(area.size.width - px(16.)))
            .max_h(tallest)
            .overflow_y_scroll()
            .when(list.is_none(), |d| d.p_2())
            .text_sm()
            .occlude()
            .on_mouse_down_out(close)
            .child(body)
            .child(crate::mark(&self.marks, crate::Mark::LanguageHover));
        Some(hung(card, caret, left, over))
    }

    /// A test run's: what the hover shows, the uses lit, a snippet's stops and what is wrong (each its row and the bytes in it), and the repositories
    /// whose server runs.
    pub(crate) fn language_json(&self) -> Option<serde_json::Value> {
        std::env::var_os("OTTOSPACE_E2E")?;
        let shows = self.model.language_shown().map(|hover| match &hover.shows {
            Shows::Text(text) | Shows::Said(Ok(text) | Err(text)) => json!({ "text": text }),
            Shows::Naming { was, wrong } => json!({ "naming": { "was": was, "wrong": wrong } }),
            Shows::Failed(why) => json!({ "failed": why }),
            Shows::Trust { repo } => json!({ "trust": repo }),
            Shows::Offers(_) => {
                let list = self.model.completions();
                let labels = |list: &Listed| list.rows.iter().map(|row| row.offer.label.clone()).collect::<Vec<_>>();
                json!({ "offers": list.as_ref().map(labels) })
            }
            shows => json!(format!("{shows:?}").to_lowercase()),
        });
        let mut servers: Vec<&String> = self.languages.running.keys().collect();
        servers.sort();
        let rect = shows.as_ref().and_then(|_| self.marks.borrow().get(&crate::Mark::LanguageHover).copied());
        // The viewer's rows, each with its line in the file.
        let rows = |id: PaneId| {
            let diff = self.model.viewer(id).is_some_and(|view| view.diff);
            let rows = self.model.viewer_buffer(id).map_or(0, |buffer| buffer.lines());
            let line = move |row: usize| if diff { self.diff_line(id, row as u32) } else { Some(row as u32) };
            (0..rows).map(move |row| (id, row, line(row)))
        };
        let shown = self.model.keyboard_viewer();
        let stops: Vec<[usize; 3]> = (self.model.keyboard_editor().into_iter())
            .flat_map(|id| {
                let lines = self.model.viewer_buffer(id).map_or(0, |buffer| buffer.lines());
                (0..lines).flat_map(move |line| {
                    self.model.language_stops(id, line).into_iter().map(move |at| [line, at.start, at.end])
                })
            })
            .collect();
        let wrong: Vec<&str> = self.model.hover_problems().into_iter().map(|problem| problem.text.as_str()).collect();
        let problems: Vec<serde_json::Value> = (shown.into_iter().flat_map(rows))
            .flat_map(|(id, row, line)| {
                let on = self.model.language_problems(id, row, line).into_iter();
                on.map(move |(at, level)| json!([row, at.start, at.end, format!("{level:?}").to_lowercase()]))
            })
            .collect();
        let uses: Vec<[usize; 3]> = (shown.into_iter().flat_map(rows))
            .flat_map(|(id, row, line)| {
                self.model.language_uses(id, row, line).iter().map(move |at| [row, at.start, at.end])
            })
            .collect();
        let leads = shown.into_iter().flat_map(rows).find_map(|(id, row, _)| {
            self.model.language_leads(id, row).map(|(at, places)| json!([row, at.start, at.end, places]))
        });
        let call = shown.and_then(|id| self.model.language_call(id)).map(|(call, _)| {
            let rect = self.marks.borrow().get(&crate::Mark::LanguageHint).copied();
            json!({ "words": [call.before, call.part, call.after], "about": call.about, "rect": rect.map(crate::rect) })
        });
        let list = self.model.palette.as_ref().and_then(|palette| {
            let (rows, _) = palette.references.as_ref()?.matches(palette.query.text());
            let rows: Vec<_> = rows.iter().map(|row| json!([row.place, row.text, row.lit])).collect();
            Some(json!({ "rows": rows }))
        });
        Some(
            json!({ "call": call, "references": list, "uses": uses, "leads": leads, "stops": stops, "problems": problems, "wrong": wrong, "hover": shows, "rect": rect.map(crate::rect), "servers": servers }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_own_uses_are_read_before_the_most_is_reached() {
        let on = |path: &str, line| (PathBuf::from(path), [Position { line, character: 0 }; 2]);
        let mut found: Vec<_> = (0..MOST + 9).map(|line| on("/b.ts", line)).collect();
        found.extend([on("/a.ts", 7), on("/a.ts", 7)]);
        let first = first_references(found, "/a.ts");
        assert_eq!((first.len(), &first[0], &first[1]), (MOST + 1, &on("/a.ts", 7), &on("/b.ts", 0)));
    }

    #[test]
    fn a_rename_reads_no_file_it_may_not_write_open_or_not() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = crate::scratch::Scratch::dir(&format!("ottospace-rename-{}", std::process::id()));
        let root = scratch.canonicalize().unwrap();
        let (dir, file) = (root.join("src"), root.join("src/a.ts"));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(&file, "tide;\n").unwrap();
        let at = |character| json!({ "line": 0, "character": character });
        let edit = json!({ "range": { "start": at(0), "end": at(4) }, "newText": "swell" });
        let answer = json!({ "changes": { address(&file): [edit] } });
        let open = HashSet::from([file.to_string_lossy().into_owned()]);
        let none = HashSet::new();
        let said = || [&none, &open].map(|open| read_changed(&answer, open, true, SystemTime::now()));
        let mode = |path: &Path, mode| std::fs::set_permissions(path, PermissionsExt::from_mode(mode)).unwrap();
        let [closed, opened] = said().map(|said| said.unwrap().remove(0).text.is_some());
        assert!(closed && !opened);
        for open in [&none, &open] {
            let late = read_changed(&answer, open, true, SystemTime::UNIX_EPOCH);
            assert_eq!(late, Err("a.ts changed meanwhile: try again".into()));
        }
        let unread = "could not be read";
        for (path, shut, back, why) in [
            (&file, 0o444, 0o644, "may not be written"),
            (&dir, 0o555, 0o755, "may not be written"),
            (&dir, 0o000, 0o755, unread),
        ] {
            mode(path, shut);
            let refused = said();
            mode(path, back);
            assert!(refused.iter().all(|said| said == &Err(format!("it changes a.ts, which {why}"))), "{refused:?}");
        }
        std::fs::hard_link(&file, root.join("outside.ts")).unwrap();
        assert!(said().iter().all(|said| said == &Err("it changes a.ts, which has a second name on disk".into())));
    }

    #[test]
    fn a_use_has_its_line_but_not_one_minified() {
        let scratch = crate::scratch::Scratch::dir(&format!("ottospace-uses-{}", std::process::id()));
        let root = scratch.canonicalize().unwrap();
        let [a, b] = ["a.ts", "b.ts"].map(|name| root.join(name));
        std::fs::write(&a, "saved;\n").unwrap();
        std::fs::write(&b, format!("tide;\n{}\n", "tide;".repeat(LONGEST))).unwrap();
        let at = |line, character| Position { line, character };
        let on = |path: &Path, line| (path.to_path_buf(), [at(line, 0), at(line, 4)]);
        let open = HashMap::from([(a.to_string_lossy().into_owned(), "typed;\n".to_string())]);
        let found = read_references(vec![on(&b, 0), on(&a, 0), on(&b, 1), on(&root.join("gone.ts"), 0)], open, true);
        assert_eq!(found.iter().map(|of| of.line.as_str()).collect::<Vec<_>>(), ["tide;", "typed;", "", ""]);
        assert!(found[1].at.file.ends_with("a.ts") && found[0].ends == 4);
    }

    #[test]
    fn a_folder_that_only_says_it_is_a_worktree_is_its_own() {
        let scratch = crate::scratch::Scratch::dir(&format!("ottospace-place-{}", std::process::id()));
        let root = scratch.canonicalize().unwrap();
        let [app, tree, near, liar, link] = ["app", "tree", "near", "liar", "link"].map(|name| root.join(name));
        for dir in [&app.join(".git/worktrees/tree"), &app.join(".git/worktrees/near"), &tree, &near, &liar, &link] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let write = |path: PathBuf, text: String| std::fs::write(path, text).unwrap();
        // `near`: git's `worktree.useRelativePaths`.
        for (name, back) in [("tree", tree.join(".git")), ("near", "../../../../near/.git".into())] {
            let admin = app.join(".git/worktrees").join(name);
            write(admin.join("commondir"), "../..\n".into());
            write(admin.join("gitdir"), format!("{}\n", back.display()));
        }
        let pointer = format!("gitdir: {}\n", app.join(".git/worktrees/tree").display());
        write(tree.join(".git"), pointer.clone());
        write(liar.join(".git"), pointer);
        write(near.join(".git"), "gitdir: ../app/.git/worktrees/near\n".into());
        std::os::unix::fs::symlink(tree.join(".git"), link.join(".git")).unwrap();
        let placed = |dir: &Path| place(&dir.join("a.ts").to_string_lossy()).map(|place| (place.repo, place.checkout));
        let text = |path: &Path| path.to_string_lossy().into_owned();
        assert_eq!(placed(&app), Some((text(&app), text(&app))));
        for dir in [&tree, &near] {
            assert_eq!(placed(dir), Some((text(&app), text(dir))));
        }
        for dir in [&liar, &link] {
            assert_eq!(placed(dir), Some((text(dir), text(dir))));
        }
    }
}
