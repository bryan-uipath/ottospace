//! The user's language servers, run as the model wants them (`ottospace_core::model::language`), and
//! what one says of the word at the caret, drawn beside it. Design: `docs/ai/language-support/plan.md`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};

use gpui::{AnyElement, Context, Corner, MouseDownEvent, Window, anchored, div, point, prelude::*, px};
use ottospace_core::model::Origin;
use ottospace_core::model::language::{Place, Shows, Step, Wanted};
use ottospace_core::settings::expand_home;
use ottospace_core::transcript::clean;
use ottospace_core::{Action, Effect, PaneId, theme};
use ottospace_lsp::client::{Event, address, hover_text};
use ottospace_lsp::known::TYPESCRIPT;
use ottospace_lsp::position::position;
use ottospace_lsp::server::Server;
use serde_json::json;

use crate::Workspace;
use crate::conversation::{Links, bare_code};
use crate::look::rgb;
use crate::markdown::{self, Block};

/// The hover's widest and tallest, in points.
const WIDEST: f32 = 560.;
const TALLEST: f32 = 320.;

struct Running {
    server: Server,
    program: String,
    folders: Vec<PathBuf>,
    /// What it has open, each with its text's version.
    files: BTreeMap<String, u64>,
    /// The question it is on: its number for it, and the model's.
    asked: Option<(u64, u64)>,
    /// Why it cannot be spoken to, said once it has ended.
    broken: Option<String>,
}

/// A question held until its server is ready.
struct Question {
    ask: u64,
    repo: String,
    file: String,
    byte: usize,
}

pub(crate) struct Languages {
    running: HashMap<String, Running>,
    held: Option<Question>,
    /// The hover's text parsed, by its question.
    blocks: Option<(u64, Rc<Vec<Block>>)>,
    placed: (Sender<Step>, Receiver<Step>),
}

impl Default for Languages {
    fn default() -> Self {
        Self { running: HashMap::new(), held: None, blocks: None, placed: mpsc::channel() }
    }
}

/// `file`'s checkout, and the repository it is a worktree of. A `.git` file says whose it is, and any
/// folder may hold one: believed only when that repository names this checkout back.
fn place(file: &str) -> Option<Place> {
    let dir = Path::new(file).parent()?;
    let (checkout, _) = crate::repos::checkout_of(dir)?;
    let named_back = || {
        let back = std::fs::read_to_string(crate::repos::git_dir(&checkout)?.join("gitdir")).ok()?;
        (Path::new(back.trim()).canonicalize().ok()? == checkout.join(".git").canonicalize().ok()?).then_some(())
    };
    let repo = crate::repos::repository_of(dir).filter(|repo| *repo == checkout || named_back().is_some());
    let text = |path: &Path| path.to_string_lossy().into_owned();
    Some(Place { repo: text(repo.as_ref().unwrap_or(&checkout)), checkout: text(&checkout) })
}

impl Running {
    fn start(wanted: &Wanted) -> Result<Self, String> {
        let folders: Vec<PathBuf> = wanted.folders.iter().map(PathBuf::from).collect();
        let program = expand_home(&wanted.program, &crate::config::user_home());
        let mut command = Command::new(&program);
        command.args(TYPESCRIPT.args).current_dir(folders.first().map_or(Path::new(&wanted.repo), PathBuf::as_path));
        let server = Server::start(command, folders.clone(), TYPESCRIPT.options(), ottospace_mac::wake::post)
            .map_err(|error| format!("{program}: {error}"))?;
        let (program, files) = (wanted.program.clone(), BTreeMap::new());
        Ok(Self { server, program, folders, files, asked: None, broken: None })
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
        for (file, version) in &wanted.files {
            let had = self.files.get(file);
            let Some(text) = model.language_text(file).filter(|_| had != Some(version)) else { continue };
            let path = Path::new(file);
            match had {
                Some(_) => self.server.edit(path, text),
                None => self.server.open(path, TYPESCRIPT.language(path).unwrap_or("typescript"), text),
            }
            self.files.insert(file.clone(), *version);
        }
    }

    /// Asks `question`; false while it is not ready.
    fn ask(&mut self, question: &Question, text: &str) -> bool {
        let Some(encoding) = self.server.encoding() else { return false };
        let at = position(text, question.byte, encoding);
        let params = json!({
            "textDocument": { "uri": address(Path::new(&question.file)) },
            "position": { "line": at.line, "character": at.character },
        });
        self.asked = self.server.ask("textDocument/hover", params).map(|id| (id, question.ask));
        self.asked.is_some()
    }
}

impl Workspace {
    pub(crate) fn language_effect(&mut self, effect: &Effect) {
        match effect {
            Effect::LanguagePlace { file } => {
                let (file, tx) = (file.clone(), self.languages.placed.0.clone());
                std::thread::spawn(move || {
                    let place = place(&file);
                    let _ = tx.send(Step::Placed { file, place });
                    ottospace_mac::wake::post();
                });
            }
            Effect::LanguageAsk { ask, repo, file, byte } => {
                let (repo, file) = (repo.clone(), file.clone());
                self.languages.held = Some(Question { ask: *ask, repo, file, byte: *byte });
            }
            _ => {}
        }
    }

    /// The servers as the model wants them, and what they said since.
    pub(crate) fn sync_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut steps: Vec<Step> = self.languages.placed.1.try_iter().collect();
        let wanted = self.model.language_wanted();
        let languages = &mut self.languages;
        // Dropped, one is killed with what it started.
        languages.running.retain(|repo, running| {
            running.broken.is_some() || wanted.iter().any(|w| w.repo == *repo && w.program == running.program)
        });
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
        if let Some(question) = languages.held.take() {
            let running = languages.running.get_mut(&question.repo);
            // No server or no text: the hover it was for is gone, or its server's end is said.
            let waits = running.zip(self.model.language_text(&question.file));
            if waits.is_some_and(|(running, text)| !running.ask(&question, text)) {
                languages.held = Some(question);
            }
        }
        let mut ended = Vec::new();
        for (repo, running) in &mut languages.running {
            while let Ok(event) = running.server.events().try_recv() {
                match event {
                    Event::Answer { id, result } => {
                        let Some((_, ask)) = running.asked.take_if(|(asked, _)| *asked == id) else { continue };
                        let said = result.map(|said| hover_text(&said)).map_err(|why| why.text().to_string());
                        steps.push(Step::Answer { ask, said });
                    }
                    Event::Broken(why) => running.broken = Some(why.text().to_string()),
                    Event::Exited { code, stderr, .. } => {
                        let last = stderr.text().trim().lines().last().unwrap_or_default().to_string();
                        let how = code.map_or("it was killed".to_string(), |code| format!("it exited with {code}"));
                        let why = running.broken.take().unwrap_or(if last.is_empty() { how } else { last });
                        ended.push(repo.clone());
                        steps.push(Step::Ended { repo: repo.clone(), why });
                    }
                    // Its long work is said with Rust's: TypeScript's reads as it answers.
                    Event::Ready | Event::Working(_) => {}
                }
            }
        }
        ended.iter().for_each(|repo| drop(self.languages.running.remove(repo)));
        for step in steps {
            if let Step::Answer { ask, said: Ok(Some(text)) } = &step {
                self.languages.blocks = Some((*ask, Rc::new(markdown::parse_with(text, None, markdown::CHAT))));
            }
            self.dispatch(Action::Language(step), Origin::System, window, cx);
            cx.notify();
        }
    }

    /// The hover of viewer `id`, beside its caret: under it, or over it in the view's lower half.
    pub(crate) fn language_card(&self, id: PaneId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let hover = self.model.language_hover().filter(|hover| hover.pane == id)?;
        let view = self.viewers.get(&id)?;
        let (caret, area) = (view.caret_bounds()?, view.list_bounds());
        let words = |text: String| div().text_color(rgb(theme::MUTED)).child(text);
        let body = match &hover.shows {
            Shows::Unread => words("No language server reads this file.".into()),
            Shows::Setup => words("Name TypeScript 7's `tsc` in settings: editor.language_servers.typescript.".into()),
            Shows::NoRepo => words("This file is in no repository: a server starts only in one you turned on.".into()),
            Shows::Placing | Shows::Waiting => words("Asking TypeScript…".into()),
            Shows::Nothing => words("Nothing is known here.".into()),
            Shows::Failed(why) => words(format!("TypeScript's server: {}", clean(why))),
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
                    self.word("language-on".into(), ("Turn on ↵", "Start it here from now on"), act(Step::TurnOn), cx);
                let not =
                    self.word("language-not".into(), ("Not now esc", "Ask again next time"), act(Step::Close), cx);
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
                let of = Links::File { pane: id, dir: view.dir() };
                let at = format!("language:{id}");
                let drawn = blocks.iter().enumerate().map(|(n, block)| match bare_code(block) {
                    Some(code) => code.into_any_element(),
                    None => self.block(&of, &at, n, block, &[], 0., cx),
                });
                div().flex().flex_col().gap_2().children(drawn.collect::<Vec<_>>())
            }
        };
        let over = caret.center().y > area.center().y;
        let (corner, at) = match over {
            true => (Corner::BottomLeft, caret.origin - point(px(0.), px(4.))),
            false => (Corner::TopLeft, point(caret.left(), caret.bottom() + px(4.))),
        };
        let room = if over { at.y - area.top() } else { area.bottom() - at.y };
        let close = cx.listener(|this: &mut Self, _: &MouseDownEvent, window, cx| {
            this.dispatch(Action::Language(Step::Close), this.input, window, cx);
            cx.notify();
        });
        let card = crate::dialog::panel(theme::BORDER_STRONG)
            .id("language-hover")
            .relative()
            .max_w(px(WIDEST).min(area.size.width - px(16.)))
            .max_h(room.min(px(TALLEST)).max(px(60.)))
            .overflow_y_scroll()
            .p_2()
            .text_sm()
            .occlude()
            .on_mouse_down_out(close)
            .child(body)
            .child(self.controls.mark("language-hover".to_string()));
        let card = anchored().anchor(corner).position(at).snap_to_window_with_margin(px(8.)).child(card);
        Some(gpui::deferred(card).with_priority(1).into_any_element())
    }

    /// A test run's: what the hover shows, and the repositories whose server runs.
    pub(crate) fn language_json(&self) -> Option<serde_json::Value> {
        std::env::var_os("OTTOSPACE_E2E")?;
        let shows = self.model.language_hover().map(|hover| match &hover.shows {
            Shows::Text(text) => json!({ "text": text }),
            Shows::Failed(why) => json!({ "failed": why }),
            Shows::Trust { repo } => json!({ "trust": repo }),
            shows => json!(format!("{shows:?}").to_lowercase()),
        });
        let mut servers: Vec<&String> = self.languages.running.keys().collect();
        servers.sort();
        Some(json!({ "hover": shows, "servers": servers }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_only_says_it_is_a_worktree_is_its_own() {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!("ottospace-place-{}", std::process::id()));
        struct Gone(PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let root = Gone(root);
        let (app, tree, liar) = (root.0.join("app"), root.0.join("tree"), root.0.join("liar"));
        let git = app.join(".git/worktrees/tree");
        for dir in [&git, &tree, &liar] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(git.join("gitdir"), format!("{}\n", tree.join(".git").display())).unwrap();
        for dir in [&tree, &liar] {
            std::fs::write(dir.join(".git"), format!("gitdir: {}\n", git.display())).unwrap();
        }
        let placed = |dir: &Path| place(&dir.join("a.ts").to_string_lossy()).map(|place| (place.repo, place.checkout));
        let text = |path: &Path| path.to_string_lossy().into_owned();
        assert_eq!(placed(&app), Some((text(&app), text(&app))));
        assert_eq!(placed(&tree), Some((text(&app), text(&tree))));
        assert_eq!(placed(&liar), Some((text(&liar), text(&liar))));
    }
}
