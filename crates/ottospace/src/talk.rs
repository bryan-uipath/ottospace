//! Shell half of the right drawer: a task's agent in a terminal of its own, beside the
//! workspace and in no tab. The core says which
//! conversation shows and who has the keyboard (`Model::talk`); this file starts the agent the
//! core asks for (`Effect::StartAgent`) and draws it. See `docs/ai/task-conversation.md`.

use std::cell::Cell;
use std::collections::HashMap;
use std::time::Instant;

use gpui::{
    AnyElement, AnyView, Bounds, Context, CursorStyle, Div, EmptyView, KeyDownEvent, MouseButton, MouseDownEvent,
    Pixels, ScrollWheelEvent, Stateful, Window, canvas, div, prelude::*, px, svg,
};
use ottospace_core::agents::{self, Command, Start};
use ottospace_core::model::call_rows::Go;
use ottospace_core::model::chat::CardId;
use ottospace_core::model::dispatch_rows::run_of;
use ottospace_core::model::pickers::{ADD_MENU, MORE_MENU};
use ottospace_core::model::repo_dots::Activity;
use ottospace_core::model::start_picks::StartPick;
use ottospace_core::row_menu::MenuOf;
use ottospace_core::runner::RunnerId;
use ottospace_core::talk::{self, Subject};
use ottospace_core::tasks::{Glyph, Group, Task, TaskId, TaskRow};
use ottospace_core::{Action, Axis, Kind, Mode, Origin, theme};

use crate::look::rgb;
use crate::overlays::Kept;
use crate::terminal::{self, Terminal};
use crate::{Tooltip, Workspace, collect, home, ui};

/// The conversation, tab, pane and list row the user is on, and whether the new-task box is open.
type Standing = (Option<talk::Talk>, usize, Option<ottospace_core::PaneId>, Option<usize>, bool);

/// A task's agent, running in a terminal of the drawer's or ended there.
pub struct Agent {
    pub terminal: Terminal,
    since: Instant,
    /// What the header names: the model, else the runner.
    pub model: String,
    /// The runner and id it was started with, if the id was chosen here, and where it runs: to
    /// see if its session was written.
    session: Option<(RunnerId, String)>,
    pub(crate) cwd: Option<String>,
    /// The core was told it ended.
    told: bool,
    /// Its task's pass, while its program runs (`pass`): none for a session's agent, nor once it moved.
    pass: Option<crate::pass::Live>,
}

/// What a drag of the drawer's left edge carries.
pub(crate) struct DraggedEdge;

/// What the drawer holds, as last drawn.
#[derive(Default)]
pub struct Drawer {
    pub agents: HashMap<Subject, Agent>,
    /// Where the conversation's terminal was last drawn.
    pub body: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    /// The card on show as sneak mode's labels were put on: a label answers it alone.
    pub labelled: Option<CardId>,
    /// Its width at the last render: the draft's collecting state takes the same.
    pub width: f32,
    /// A read of new sessions under way, for agents whose runner names its own (Codex).
    reading: Option<std::sync::mpsc::Receiver<Vec<agents::Started>>>,
    /// Reads of one session each under way, for resumes that wait on them (`SessionRead`).
    session_reads: Vec<(String, String, std::sync::mpsc::Receiver<Action>)>,
    /// The session a message the user clicked is from or to, being read, and where they were. A newer click replaces it.
    sought: Option<(Standing, std::sync::mpsc::Receiver<Option<Go>>)>,
    /// Native conversations' agents, and what the drawer keeps of each one's look (`conversation`).
    pub native: HashMap<Subject, crate::conversation::Native>,
    pub looks: HashMap<Subject, crate::conversation::Look>,
    pub thumbs: HashMap<String, crate::conversation::Thumb>,
    /// A message's images made small for the conversation page (`read_page_thumb`), by the same path.
    pub page_thumbs: HashMap<String, crate::conversation::Thumb>,
    /// The kinds of link the user opened (`web`, `file`): a test run opens nothing and reads these.
    pub opened: Vec<&'static str>,
    /// Agents stopped for a switch of view, until their process is gone (`Stopping`).
    pub stopping: Vec<(Subject, crate::conversation::Stopping)>,
    /// Conversations whose last start failed (nothing ran): Edit as new task offers their line.
    pub failed: std::collections::HashSet<Subject>,
    /// The watched session's file being followed (`Model::watch_target`).
    pub watch: Option<crate::conversation::Watch>,
    /// The sessions a code city on show follows by their files (`Model::city_follows`), by
    /// runner and id.
    pub follows: HashMap<(String, String), crate::conversation::Watch>,
    /// The end of each ended native agent's stderr, cleaned and its tokens hidden
    /// (`transcript::details`): drawn on the user's click only, never in the state or a log.
    pub details: HashMap<Subject, String>,
    /// What the conversation's page was sent and reported (`chat_page`).
    pub page: std::cell::RefCell<crate::chat_page::Sent>,
    /// The same for each other conversation pane on show, by pane (`chat_kept_sync`).
    pub kept: std::cell::RefCell<HashMap<ottospace_core::model::PaneId, crate::chat_page::Sent>>,
    /// The same for the new-task box's page (`chat_page::task_box`).
    pub task_box: std::cell::RefCell<crate::chat_page::Sent>,
    /// The native field's measured height for the next page layout.
    pub task_field_height: std::cell::Cell<u16>,
    /// ⌘N's key as bound, for the box's closed line.
    pub task_box_key: std::cell::RefCell<String>,
}

/// A new session's id: a random (version 4) UUID. `None`: no random bytes could be read.
pub(crate) fn new_uuid() -> Option<String> {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom").and_then(|mut source| source.read_exact(&mut b)).ok()?;
    (b[6], b[8]) = ((b[6] & 0x0f) | 0x40, (b[8] & 0x3f) | 0x80);
    let hex = |range: std::ops::Range<usize>| b[range].iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    Some(format!("{}-{}-{}-{}-{}", hex(0..4), hex(4..6), hex(6..8), hex(8..10), hex(10..16)))
}

/// Where a runner's program is found. A test run may name a folder of stand-ins for it
/// (`OTTOSPACE_AGENTS_DIR`): never outside one, so no test starts a real agent by mistake.
/// A test run that names no such folder starts no agent at all.
pub(crate) fn program(name: &str) -> Result<String, String> {
    if std::env::var_os("OTTOSPACE_E2E").is_none() {
        return Ok(name.to_string());
    }
    let dir =
        std::env::var_os("OTTOSPACE_AGENTS_DIR").ok_or("a test run starts no agent without OTTOSPACE_AGENTS_DIR")?;
    Ok(std::path::Path::new(&dir).join(name).to_string_lossy().into_owned())
}

/// What the login shell runs for an agent: its script, positional parameters and variables
/// (`agents::shell_run`). `command`: `agent_commands`' text for the runner. In a test run the
/// program is its stand-in, and a command's `PATH` is the stand-ins and the system's alone:
/// a stand-in missing never finds an agent the user installed.
pub(crate) fn shell_run(
    name: &str,
    args: &[String],
    command: Option<&str>,
) -> Result<(&'static str, Vec<String>, Option<(&'static str, String)>), String> {
    let program = program(name)?;
    let (script, argv) = agents::shell_run(&program, args, command);
    let stand_ins = std::path::Path::new(&program).parent().filter(|_| std::env::var_os("OTTOSPACE_E2E").is_some());
    let path = stand_ins.filter(|_| command.is_some()).map(|dir| ("PATH", format!("{}:/usr/bin:/bin", dir.display())));
    Ok((script, argv, path))
}

/// What a resume adds: a task's `run_args` (its server, or with none its guidance again, and its
/// saved agent's `instructions` again), nothing for a session that is no task's.
pub(crate) fn resumed(
    task: bool,
    instructions: Option<&str>,
    runner: ottospace_core::runner::RunnerId,
    server: Option<&agents::McpServer>,
) -> Vec<String> {
    if task { agents::run_args(runner, server, instructions) } else { Vec::new() }
}

/// ottospace's MCP server for the task's agent whose pass is `pass`: this program, its socket and
/// the pass's file, and the user's checkout of ottospace (`agents::mcp_args`). None: a path that is not text.
pub(crate) fn mcp_server(pass: &crate::pass::Live, dev_repo: Option<String>) -> Option<agents::McpServer> {
    let program = std::env::current_exe().ok()?.to_string_lossy().into_owned();
    // Whole: a relative one would be read from the agent's folder, not ottospace's. Always given,
    // a path that is not text as near as text goes: what the context dot says was sent.
    let whole = |path: &std::path::Path| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let socket = whole(&crate::control::path()).to_string_lossy().into_owned();
    let pass_file = whole(pass.file()).to_string_lossy().into_owned();
    Some(agents::McpServer { program, socket, pass_file, dev_repo })
}

/// How a conversation is named in the state reply: a task's id,
/// or `<runner>:<session id>`.
pub fn key(subject: &Subject) -> String {
    match subject {
        Subject::Task(id) => id.to_string(),
        Subject::Session { runner, id } => format!("{runner}:{id}"),
    }
}

/// The folder an agent is to start in is there. One that is gone (a worktree removed, still
/// listed) starts nothing: else the agent would run in another folder than the one shown.
fn folder_there(cwd: Option<&str>) -> Result<(), String> {
    match cwd.filter(|dir| !std::path::Path::new(dir).is_dir()) {
        Some(dir) => Err(format!("{dir} is gone: nothing was started")),
        None => Ok(()),
    }
}

impl Workspace {
    /// Starts a conversation's agent: the command comes from the core's fixed table, with a new
    /// session's id. Returns that id, if the runner takes one, or why nothing started.
    pub(crate) fn start_agent(
        &mut self,
        subject: &Subject,
        start: &Start,
        cwd: Option<&str>,
        brief: Option<&str>,
        command_text: Option<&str>,
    ) -> Result<Option<String>, String> {
        // A worker's task runs there (`workers` flag), never here.
        let machine = subject.task().and_then(|id| self.model.tasks.get(id)).and_then(|t| t.machine);
        if let Some(worker) = machine.filter(|_| self.model.features.on(ottospace_core::features::Feature::Workers)) {
            return self.start_remote(subject, worker, start, brief);
        }
        // The notes' path is in no error: the state gives it.
        let notes = subject.task().and_then(|id| self.model.tasks.get(id)).filter(|task| task.dir().is_none());
        let notes = notes.and_then(|task| task.notes.as_deref()).filter(|notes| cwd == Some(notes));
        folder_there(cwd)
            .map_err(|why| notes.map_or(why, |_| "its notes folder is gone: nothing was started".into()))?;
        let task = subject.task();
        // A call's member reads its task's.
        let brief = brief
            .zip(task)
            .and_then(|(dir, task)| collect::task_dir(self.model.tasks.host(task), dir))
            .map(|dir| dir.join("brief.md"));
        let brief = brief.as_ref().and_then(|path| path.to_str());
        // Drawn natively: the runner's structured mode, not its TUI.
        if self.model.talk_view(subject) == ottospace_core::transcript::View::Native {
            return self.start_native(subject, start, cwd, brief, command_text);
        }
        // The agent can ask for its task's brief over the socket, as in a task's own terminals; its
        // pass says the request is the agent's own. Its MCP server carries the same pass.
        let pass = task.map(|_| crate::pass::Live::mint()).transpose()?;
        let server = pass.as_ref().and_then(|pass| mcp_server(pass, self.model.bug_repo.clone()));
        let (command, session, model) = match start {
            Start::New(launch) => {
                let session = new_uuid().ok_or("no random bytes for a session id")?;
                let command = launch.command(&session, brief, server.as_ref());
                let command = command.ok_or("no command for this agent")?;
                let model = launch.model.clone().unwrap_or_else(|| launch.runner.name().to_string());
                (command, launch.runner.spec().chooses_session().then_some((launch.runner, session)), model)
            }
            Start::Resume { runner, session, model, effort, permission, .. } => {
                // Where the session started: the core checked its words, this checks where it leads.
                let own = task.and_then(|id| self.model.tasks.get(id)).and_then(|task| task.repo.as_deref());
                if let Some(dir) = cwd.filter(|dir| Some(*dir) != own) {
                    self.resumes_in(task, dir)?;
                }
                let mut added = resumed(
                    task.is_some(),
                    task.and_then(|id| self.model.task_instructions(id)).as_deref(),
                    *runner,
                    server.as_ref(),
                );
                added.extend(agents::permission_args(*runner, *permission));
                (
                    agents::resume(*runner, session, model.as_deref(), effort.as_deref(), added)
                        .ok_or("no command for this session")?,
                    None,
                    model.clone().unwrap_or_else(|| runner.name().to_string()),
                )
            }
        };
        let Command { program: name, args } = command;
        let mut vars: Vec<(&str, String)> = task.map(|id| ("OTTOSPACE_TASK", id.to_string())).into_iter().collect();
        vars.extend(pass.as_ref().map(|pass| (crate::pass::VAR, pass.file().to_string_lossy().into_owned())));
        vars.extend(self.run_vars(task, matches!(start, Start::New(_))));
        let (script, argv, path) = shell_run(name, &args, command_text)?;
        vars.extend(path);
        // No repository: the home folder, as the core says, not wherever ottospace was started.
        let home = std::env::var("HOME").ok().filter(|home| !home.is_empty());
        let cwd = cwd.or(home.as_deref());
        let terminal = Terminal::run(script, argv, &vars, cwd).map_err(|err| format!("{name}: {err}"))?;
        let (given, cwd) = (session.clone(), cwd.map(str::to_string));
        let session = session.map(|(_, id)| id);
        let agent = Agent { terminal, since: Instant::now(), model, told: false, session: given, cwd, pass };
        self.drawer.agents.insert(subject.clone(), agent);
        Ok(session)
    }

    /// Whose a request's pass is: a task's agent that runs, or nobody's. The pass of a stopped
    /// one is gone with its entry (`stop_agent`), an ended terminal's with its `told`; a native
    /// one's process gone is enough, before its stdout ends.
    pub(crate) fn caller(&self, given: Option<&crate::pass::Pass>) -> ottospace_core::tasks::Caller {
        let terminals = self.drawer.agents.iter().filter(|(_, agent)| !agent.terminal.exited());
        let terminals = terminals.filter_map(|(subject, agent)| Some((agent.pass.as_ref()?.pass(), subject.task()?)));
        let native = self.drawer.native.iter().filter(|(_, native)| !native.reaped());
        let native = native.filter_map(|(subject, native)| Some((native.pass.as_ref()?.pass(), subject.task()?)));
        crate::pass::caller(given, terminals.chain(native))
    }

    /// Where a session may go on: `dir` in a listed checkout (`in_checkout`), or, for a routine's
    /// run, a talk about one, an agent's draft or a fix of the settings, the ottospace folder it started in; for a
    /// project's task, its folder in the notes (both resolved).
    pub(crate) fn resumes_in(&self, task: Option<TaskId>, dir: &str) -> Result<(), String> {
        // A run, or a routine's draft: both work in the routines folder; an agent's draft in the agents'.
        let task = task.and_then(|id| self.model.tasks.get(id));
        let home = match task {
            Some(task) if task.routine.is_some() || task.routine_draft => crate::config::routines_dir(),
            Some(task) if task.agent_draft.is_some() => crate::tags::agents_dir(),
            // A talk about a run (`RoutineDiscuss`), filed in the routines folder; a fix of the settings
            // (`SettingsDispatch`), in theirs.
            Some(task) => [crate::config::routines_dir(), crate::config::settings_dir()]
                .into_iter()
                .flatten()
                .find(|dir| task.folder.as_deref().map(std::path::Path::new) == Some(dir)),
            None => None,
        };
        // A talk about an app (`AppletDiscuss`), filed in the app's folder.
        let app = || {
            let folder = std::fs::canonicalize(task?.folder.as_deref()?).ok()?;
            let apps = std::fs::canonicalize(crate::config::applets_dir()?).ok()?;
            (folder.parent() == Some(&apps)).then_some(folder)
        };
        // A project's with no repository: the folder of the notes it started in.
        let notes = || {
            let folder = std::fs::canonicalize(task?.notes.as_deref()?).ok()?;
            let (notes, _) = crate::config::notes_dir()?;
            folder.starts_with(std::fs::canonicalize(notes).ok()?).then_some(folder)
        };
        // Or the folder `config.ts` gives for its project.
        let given = || {
            let folder = std::fs::canonicalize(task?.notes.as_deref()?).ok()?;
            let now = std::fs::canonicalize(self.model.project_home(task?.project.as_deref()?)?).ok()?;
            (now == folder).then_some(folder)
        };
        let home = home.and_then(|home| std::fs::canonicalize(home).ok()).or_else(app).or_else(notes).or_else(given);
        match (home, std::fs::canonicalize(dir).ok()) {
            (Some(home), Some(real)) if real == home => Ok(()),
            // One of a notes folder the settings no longer name: said with no path.
            _ => self.in_checkout(dir).map_err(|why| match task.and_then(|task| task.notes.as_deref()) {
                Some(notes) if notes == dir => "it started in a project's folder that is no longer listed".into(),
                _ => why,
            }),
        }
    }

    /// `dir`, its links resolved, is in a listed repository or worktree, also resolved.
    pub(crate) fn in_checkout(&self, dir: &str) -> Result<(), String> {
        let real = std::fs::canonicalize(dir).map_err(|err| format!("{dir}: {err}"))?;
        let roots = self.model.repo_names().filter_map(|(_, path)| std::fs::canonicalize(path).ok());
        roots
            .into_iter()
            .any(|root| real.starts_with(root))
            .then_some(())
            .ok_or(format!("{dir} is in no listed repository"))
    }

    /// Ends a conversation's agent: its terminal is hung up on, its native process killed. The
    /// core is told it ended only once its process is gone (`Stopping`), so neither a resume
    /// nor the other view starts on a session still held.
    pub(crate) fn stop_agent(&mut self, subject: &Subject) -> Vec<Action> {
        // Already ending for a switch: it says it ended once its process has, not before.
        if self.drawer.stopping.iter().any(|(of, _)| of == subject) {
            return Vec::new();
        }
        let missing = self.session_missing(subject);
        let terminal = self.drawer.agents.remove(subject).map(|agent| agent.terminal);
        let native = self.drawer.native.remove(subject);
        if terminal.is_some() || native.is_some() {
            let stopping = crate::conversation::Stopping::new(terminal, native);
            self.drawer.stopping.push((subject.clone(), stopping));
            return missing.into_iter().collect();
        }
        missing.into_iter().chain([Action::AgentExited { task: subject.clone() }]).collect()
    }

    /// Reads one session on a thread of its own, for a resume waiting on it. Sessions not read
    /// at all (`"sessions": false`): answered at once, with nothing known.
    pub(crate) fn read_session(&mut self, runner: &str, id: &str, past: bool) -> Option<Action> {
        let (runner, id) = (runner.to_string(), id.to_string());
        if crate::config::session_dirs().is_none() {
            return Some(Action::SessionRead { runner, id, found: None, past: Vec::new() });
        }
        // Looked for in its task's own folder only where a resume may go on: else found, then refused.
        let own = self.model.session_folder(&runner, &id);
        let own = own.filter(|(task, dir)| self.resumes_in(Some(*task), dir).is_ok());
        let own = own.map(|(_, dir)| std::path::PathBuf::from(dir));
        let (send, read) = std::sync::mpsc::channel();
        self.drawer.session_reads.push((runner.clone(), id.clone(), read));
        std::thread::spawn(move || {
            let (found, past) = crate::sessions::read_one(&runner, &id, own.as_deref(), crate::now_ms(), past);
            let _ = send.send(Action::SessionRead { runner, id, found, past });
            ottospace_mac::wake::post();
        });
        None
    }

    /// Reads, on a thread of its own, the session a message is from or to: `sync_sought` goes there.
    pub(crate) fn seek_session(&mut self, go: Go) {
        let (send, found) = std::sync::mpsc::channel();
        self.drawer.sought = Some((self.standing(), found));
        std::thread::spawn(move || {
            let of = match go {
                Go::Sender { name, msg } => crate::sessions::sender(&name, &msg),
                Go::Session { runner, id, .. } => Some((runner, id)),
                _ => None,
            };
            let _ = send.send(of.map(|(runner, id)| {
                let found = crate::sessions::read_one(&runner, &id, None, crate::now_ms(), false).0.map(Box::new);
                Go::Session { runner, id, found }
            }));
            ottospace_mac::wake::post();
        });
    }

    /// Where the user is: a session sought opens only if this is as it was at their click.
    fn standing(&self) -> Standing {
        let m = &self.model;
        (m.talk.clone(), m.active, m.focused, m.list, m.compose.is_some())
    }

    /// The end of the user's click on a message: its other end's conversation, unless they went on meanwhile.
    fn sync_sought(&mut self, window: &Window, cx: &mut Context<Self>) {
        use std::sync::mpsc::TryRecvError;
        let Some((_, found)) = &self.drawer.sought else { return };
        let go = match found.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
            Ok(go) => go,
        };
        let here = self.drawer.sought.take().is_some_and(|(at, _)| at == self.standing());
        match go {
            _ if !here => {}
            Some(go) => drop(self.dispatch(Action::CallGo { go }, Origin::User, window, cx)),
            None => self.error = Some("The session that sent this was not found".into()),
        }
        cx.notify();
    }

    /// An adopted session's agent is its task's now: its terminal goes on under the task.
    /// A pass was minted for its first subject only: it names no other.
    pub(crate) fn move_agent(&mut self, from: &Subject, to: &Subject) {
        if let Some(agent) = self.drawer.agents.remove(from) {
            self.drawer.agents.insert(to.clone(), Agent { pass: None, ..agent });
        }
        if let Some(mut native) = self.drawer.native.remove(from) {
            native.pass = None;
            self.drawer.native.insert(to.clone(), native);
        }
        if let Some(look) = self.drawer.looks.remove(from) {
            self.drawer.looks.insert(to.clone(), look);
        }
        // One ending for a switch ends under its new name: the core knows it by that one now.
        for (subject, _) in &mut self.drawer.stopping {
            if subject == from {
                *subject = to.clone();
            }
        }
    }

    /// The session id a task's gone agent was started with, if its runner's folders hold no file
    /// for it (Claude: `projects/<folder>/<id>.jsonl`): it was never written. `None` too when
    /// sessions are not read (`"sessions": false`): nothing is known.
    pub(crate) fn session_missing(&self, subject: &Subject) -> Option<Action> {
        let task = subject.task()?;
        // Its terminal's, or its native process's.
        let native = self.drawer.native.get(subject).map(|native| (&native.session, &native.cwd));
        let (session, cwd) = self.drawer.agents.get(subject).map(|agent| (&agent.session, &agent.cwd)).or(native)?;
        let ((runner, id), cwd) = (session.clone()?, cwd.as_ref()?);
        let dirs = crate::config::session_dirs()?;
        std::fs::canonicalize(cwd).ok()?;
        let written = ottospace_sessions::reader(runner, &dirs).and_then(|reader| reader.path_of(cwd.as_ref(), &id));
        written.is_none().then_some(Action::SessionMissing { task, id })
    }

    /// Fits the conversation's terminal to the drawer, redraws on its output, and tells the
    /// core of an agent whose program ended. Its last screen stays on show.
    pub(crate) fn sync_agents(&mut self, window: &Window, cx: &mut Context<Self>) {
        let shown = self.model.talk_lane();
        let shown = shown.as_ref();
        let (mut redraw, mut ended) = (false, Vec::new());
        for (subject, agent) in &mut self.drawer.agents {
            if shown == Some(subject) {
                agent.terminal.fit(self.drawer.body.get().size, self.cell);
            }
            redraw |= agent.terminal.take_shown();
            if agent.terminal.exited() && !agent.told {
                agent.told = true;
                agent.pass = None;
                ended.push(subject.clone());
            }
        }
        for task in ended {
            let news = self.session_missing(&task).into_iter().chain([Action::AgentExited { task }]);
            for action in news.collect::<Vec<_>>() {
                self.dispatch(action, Origin::System, window, cx);
            }
        }
        // Sessions read for a resume. A thread gone with no answer: nothing is known.
        let mut read = Vec::new();
        self.drawer.session_reads.retain(|(runner, id, answer)| match answer.try_recv() {
            Ok(action) => {
                read.push(action);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                read.push(Action::SessionRead {
                    runner: runner.clone(),
                    id: id.clone(),
                    found: None,
                    past: Vec::new(),
                });
                false
            }
        });
        for action in read {
            self.dispatch(action, Origin::System, window, cx);
        }
        self.sync_sought(window, cx);
        self.sync_native(window, cx);
        if redraw {
            cx.notify();
        }
    }

    /// A key while the conversation has the keyboard: to the agent, as a terminal pane's keys go
    /// to its program. Esc too: it is the agent's. ⌘ shortcuts fall through to their bindings.
    pub(crate) fn talk_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        // An agent runs with the user's rights: a client types nothing into it (⌃C, ⌃D included).
        if self.input != Origin::User {
            self.error = Some(agents::USERS_ALONE.into());
            return cx.stop_propagation();
        }
        if self.model.shown_draft_chat().is_some() {
            return self.chat_key(event, window, cx);
        }
        let Some(agent) = self.model.talk_lane().and_then(|shown| self.drawer.agents.get(&shown)) else { return };
        terminal::send_key(&agent.terminal, event, cx);
    }

    /// The card on show, if it is the one the labels were put on.
    fn labelled_card(&self) -> Option<CardId> {
        self.drawn_card().filter(|card| self.drawer.labelled.as_ref() == Some(card))
    }

    /// A label typed in sneak mode on one of the drawer's or the empty
    /// workspace's controls: what a click on it does. False: not one of theirs.
    pub(crate) fn activate_drawer(&mut self, kind: &str, name: &str, window: &Window, cx: &mut Context<Self>) -> bool {
        // A call's: the picked tab's; Snooze and Done, its task's.
        let place = self.model.talk.as_ref().map(|talk| talk.task.clone());
        let shown = place.as_ref().map(|place| self.model.lane(place));
        let place = place.as_ref().and_then(Subject::task);
        let task = shown.as_ref().and_then(Subject::task);
        // A chat row's label, as its click: opens or closes it. `name`: `<subject's key>:<row id>`.
        // The context dot's label, as its click: its list opens or shuts.
        if kind == "chat-context" {
            if let Some(subject) = shown.as_ref().filter(|subject| self::key(subject) == name) {
                self.toggle_context(subject, cx);
            }
            return true;
        }
        // A waiting row's button, as its click: `chat-draft:<key>:<draft>:send`, `chat-setting:…:set`, `chat-move:…:stay`, `chat-todo:…:add`, `chat-note:…:leave`.
        if matches!(kind, "chat-draft" | "chat-setting" | "chat-move" | "chat-todo" | "chat-note") {
            let mut parts = name.rsplitn(3, ':');
            let (act, id) = (parts.next(), parts.next().and_then(|id| id.parse().ok()));
            if let Some((act, id)) = act.and_then(ottospace_core::chat_page::RowAct::named).zip(id) {
                self.dispatch(act.action(id), self.input, window, cx);
            }
            return true;
        }
        // A group of calls' too: `chat-group:<key>:<its first row's id>`; a call's file, opened beside.
        if matches!(
            kind,
            "chat-row" | "chat-proof" | "chat-group" | "chat-activity" | "chat-file" | "chat-step" | "chat-acted"
        ) {
            let row = name.rsplit_once(':').and_then(|(key, id)| Some((key, id.parse::<u64>().ok()?)));
            if let (Some(subject), Some((key, id))) = (&shown, row)
                && key == self::key(subject)
            {
                match kind {
                    // A call's row that leads somewhere, as its click.
                    "chat-row" if self.call_go(subject, id, window, cx) => {}
                    "chat-row" | "chat-activity" => self.toggle_row(subject, id, cx),
                    "chat-file" => self.open_call_file(subject, id, window, cx),
                    "chat-step" | "chat-acted" => self.steps_show(subject, id, window, cx),
                    // Its piece beside, as its click.
                    "chat-proof" => {
                        if let Some(row) = self.proof_row(subject, id) {
                            self.dispatch(Action::EvidenceOpen { task: row.task, n: row.n }, self.input, window, cx);
                        }
                    }
                    _ => match (run_of(id), task) {
                        (Some(run), Some(task)) => {
                            self.dispatch(Action::RunFold { task, run }, self.input, window, cx);
                        }
                        _ => self.toggle_group(subject, id, cx),
                    },
                }
            }
            return true;
        }
        // A line of a block opens in the page alone, as its click.
        if kind == "chat-line" {
            self.web.chat_run(crate::web::ChatHost::Talk, &format!("window.chatLine({})", serde_json::json!(name)));
            return true;
        }
        if kind == "chat-picture" {
            let mut parts = name.rsplitn(3, ':');
            let (n, id) = (parts.next().and_then(|n| n.parse().ok()), parts.next().and_then(|id| id.parse().ok()));
            if let (Some(subject), Some(n), Some(id)) = (&shown, n, id)
                && parts.next() == Some(self::key(subject).as_str())
            {
                self.reply_picture(subject, id, n, false, window, cx);
            }
            return true;
        }
        // The page's Jump to latest, as its press: the page scrolls to the newest.
        if (kind, name) == ("talk", "chat-latest") && shown.as_ref().is_some_and(|s| self.chat_page_footed(s)) {
            self.web.chat_run(crate::web::ChatHost::Talk, "window.chatLatest()");
            return true;
        }
        // The summary row's, as their clicks.
        let brief = |does| task.map(|id| Action::Brief { id, does });
        let briefed = match (kind, name) {
            ("talk", "brief-toggle") => brief(ottospace_core::summary::Act::Toggle),
            ("talk", "handoff-toggle") => task.map(|id| Action::HandoffFold { id }),
            ("talk", "handoff-continue") => task.map(|id| Action::HandoffContinue { id, agent: None }),
            ("talk", "old-proof") => brief(ottospace_core::summary::Act::OldProof),
            ("talk", "brief-copy") => brief(ottospace_core::summary::Act::Copy),
            ("talk", "brief-refresh") => brief(ottospace_core::summary::Act::Refresh),
            ("talk", link) if let Some(n) = link.strip_prefix("suggest:") => {
                n.parse().ok().and_then(|n| brief(ottospace_core::summary::Act::Take(Some(n))))
            }
            // A piece of proof on the brief: beside, as its click.
            ("talk", link) if let Some(n) = link.strip_prefix("proof:") => {
                n.parse().ok().and_then(|n| brief(ottospace_core::summary::Act::Proof(n)))
            }
            ("talk", link) => link
                .strip_prefix("brief-link:")
                .and_then(|n| n.parse().ok())
                .and_then(|n| brief(ottospace_core::summary::Act::Open { n, browser: false })),
            _ => None,
        };
        if let Some(action) = briefed {
            self.dispatch(action, self.input, window, cx);
            return true;
        }
        let action = match (kind, name, task) {
            ("talk", "talk-start" | "chat-task-resume", _) => Action::TalkStart,
            ("talk", "talk-refile", _) => match shown.as_ref().and_then(|subject| self.refile_line(subject)) {
                Some(text) => Action::OpenCompose { text },
                None => return true,
            },
            ("talk", "talk-stop", _) => match shown {
                Some(id) => Action::TaskStop { id },
                None => return true,
            },
            ("talk", "talk-adopt", _) => match shown {
                Some(Subject::Session { runner, id }) => Action::SessionAdopt { runner, id },
                _ => return true,
            },
            ("talk", "talk-hide", _) => match shown {
                Some(Subject::Session { runner, id }) => Action::SessionHide { runner, id },
                _ => return true,
            },
            // A call's: its tabs, and its Stop.
            ("talk", _, _) if let Some(task) = name.strip_prefix("lane:").and_then(|id| id.parse().ok()) => {
                Action::TalkLane { task }
            }
            ("talk", "call-stop", _) => match shown.as_ref().and_then(|shown| self.model.call_stops(shown)) {
                Some(stop) => stop,
                None => return true,
            },
            ("talk", "talk-close", _) => Action::TalkToggle,
            ("talk", "dial" | "dial-marker", _) => Action::DialToggle,
            // The page header's pull request (`chat_page`): the native one's id names its checkout.
            ("talk", "talk-pr", _) => match shown.as_ref().and_then(|of| self.chat_checkout(&self.model.hosted(of))) {
                Some(path) => Action::PrOpen { path, browser: false },
                None => return true,
            },
            ("talk", "talk-wide", _) => Action::TalkWide,
            // The sub-agents' faces, their list and the way back: what a click on each does.
            ("talk", "talk-back", _) => Action::TalkBack,
            ("talk", "faces-more", _) => {
                let open = shown.as_ref().and_then(|shown| self.model.chat(shown));
                Action::TalkFaces { open: !open.is_some_and(|chat| chat.switcher) }
            }
            ("talk", name, _) if name.starts_with("face:") || name.starts_with("switch:") => {
                let chat = shown.as_ref().and_then(|shown| self.model.chat(shown));
                let at = name.split(':').nth(1).and_then(|at| at.parse::<usize>().ok());
                let level = chat.and_then(|chat| chat.drilled()).map(|face| face.id.clone());
                let face =
                    chat.zip(at).and_then(|(chat, at)| chat.transcript.faces(level.as_deref()).into_iter().nth(at));
                match face {
                    Some(face) => Action::TalkDrill { id: face.id },
                    None => return true,
                }
            }
            // The native conversation's buttons: the core says who may.
            ("talk", "chat-allow" | "chat-deny" | "chat-show-all", _) => {
                let Some(card) = self.labelled_card() else { return true };
                match name {
                    "chat-allow" => Action::TalkAnswer { card, allow: true },
                    "chat-deny" => Action::TalkAnswer { card, allow: false },
                    _ => Action::TalkExpand { card },
                }
            }
            ("talk", "chat-deny-note", _) => match self.labelled_card() {
                Some(card) => Action::TalkDenyNote { card },
                None => return true,
            },
            // The page's ↵ in a Deny's words: the Deny, with them; never a send of the composer.
            ("talk", "chat-deny-send", _) => {
                let denying = self.model.shown_chat().is_some_and(|chat| chat.deny);
                let Some(card) = self.labelled_card().filter(|_| denying) else { return true };
                Action::TalkAnswer { card, allow: false }
            }
            // A task decision's proof tile: its piece, beside.
            ("talk", _, _) if let Some(n) = name.strip_prefix("card-proof:").and_then(|n| n.parse().ok()) => {
                let Some(task) = self.labelled_card().and_then(|card| card.of.task()) else { return true };
                Action::EvidenceOpen { task, n }
            }
            // A row of the page's `@` list, as its press.
            ("talk", _, _) if let Some(index) = name.strip_prefix("mention:").and_then(|n| n.parse().ok()) => {
                Action::TalkMention { act: ottospace_core::model::mention::Mention::Take { index } }
            }
            // A question card's rows and buttons: `chat-ask:<question>:<row>`.
            ("talk", _, _) if name.starts_with("chat-ask") => {
                let Some(card) = self.labelled_card() else { return true };
                let row = name.strip_prefix("chat-ask:").and_then(|at| at.split_once(':'));
                let row = row.and_then(|(q, r)| {
                    Some(ottospace_core::ask::Act::Row { question: q.parse().ok()?, row: r.parse().ok()? })
                });
                let tab = name.strip_prefix("chat-ask-tab:").and_then(|tab| tab.parse().ok());
                let act = match name {
                    "chat-ask-send" => ottospace_core::ask::Act::Submit,
                    "chat-ask-decline" => ottospace_core::ask::Act::Decline,
                    _ if let Some(tab) = tab => ottospace_core::ask::Act::Show { tab },
                    _ => match row {
                        Some(act) => act,
                        None => return true,
                    },
                };
                Action::TalkAsk { card, act }
            }
            ("talk", "editor-text", _) => {
                self.editor_click(window, cx);
                return true;
            }
            ("talk", "editor-zen", _) => {
                self.editor_expand(window, cx);
                return true;
            }
            ("talk", "editor-done", _) => {
                self.editor_end(window, cx);
                return true;
            }
            ("talk", "chat-stop", _) => Action::TalkInterrupt,
            // The machine chip's label: as its click, the user's alone.
            ("talk", "talk-machine", _) => {
                let Some((task, (worker, _, picked))) = task.and_then(|t| Some((t, self.model.machine_chip(t)?)))
                else {
                    return true;
                };
                Action::TaskMachine { task, machine: (!picked).then_some(worker) }
            }
            ("talk", "talk-model", _) => {
                if let Some(subject) = self.model.talk_lane() {
                    self.open_row_menu(MenuOf::Model(subject), true, window, cx);
                }
                return true;
            }
            ("talk", "talk-effort", _) => {
                if let Some(subject) = self.model.talk_lane() {
                    self.open_row_menu(MenuOf::Effort(subject), true, window, cx);
                }
                return true;
            }
            ("talk", _, Some(id)) if let Some(pick) = StartPick::ALL.into_iter().find(|p| p.control() == name) => {
                self.open_row_menu(MenuOf::Start(id, pick), true, window, cx);
                return true;
            }
            ("talk", "talk-mode", _) => {
                if let Some(subject) = self.model.talk_lane() {
                    self.open_row_menu(MenuOf::Permission(subject), true, window, cx);
                }
                return true;
            }
            ("talk", "talk-done", _) if let Some(id) = place => {
                self.done(id, window, cx);
                return true;
            }
            ("talk", "talk-priority", _) if let Some(id) = place => {
                self.open_row_menu(MenuOf::HeadPriority(id), false, window, cx);
                return true;
            }
            ("talk", "talk-more", _) if let Some(id) = place => {
                self.open_row_menu(MenuOf::Task(id), false, window, cx);
                return true;
            }
            ("talk", "talk-cancel", _) if let Some(id) = place => Action::RowDismiss { id },
            ("talk", "talk-snooze", _) if let Some(id) = place => {
                self.snooze(id, window, cx);
                return true;
            }
            ("talk", "offer-restart", _) => Action::TalkRestart,
            ("talk", "offer-resume", _) => Action::TalkResume { on: true },
            ("talk", "offer-resume-cancel", _) => Action::TalkResume { on: false },
            ("talk", "offer-wake", _) => Action::TalkWake,
            ("talk", "btw-close", _) => Action::BtwClose,
            ("talk", "btw-input", _) => Action::BtwKeys { on: true },
            ("talk", _, _) if let Some(id) = name.strip_prefix("btw-use:").and_then(|id| id.parse().ok()) => {
                Action::BtwUse { id }
            }
            ("talk", "view-chat", _) => Action::TalkView { shows: ottospace_core::transcript::View::Native },
            ("talk", "view-terminal", _) => Action::TalkView { shows: ottospace_core::transcript::View::Terminal },
            ("talk", "", _) => Action::TalkKeys { on: true },
            ("home", "open_app", _) => {
                self.open_picker(Axis::Right, false, window, cx);
                return true;
            }
            ("home", "terminal", _) => Action::Split { axis: Axis::Right, kind: Kind::Terminal },
            // The box's "?" and its +.
            ("compose-sheet", _, _) => Action::ComposeSheet,
            ("compose-switch", _, _) => Action::ComposeHere,
            ("snapshot", n, _) => {
                let Ok(material) = n.parse() else { return true };
                Action::CaptureRemove { material }
            }
            ("compose-attach", _, _) => Action::ComposePicker { mark: Some(ADD_MENU) },
            // As its click: only the user points at a window.
            ("compose-comment", _, _) => {
                if self.input == Origin::User
                    && let Err(why) = self.comment_start(Origin::User, false, window, cx)
                {
                    self.broke(why);
                }
                return true;
            }
            // A tag's cap types its mark, as its click; `p1` has no label.
            ("compose", _, _) if let Some(mark) = name.strip_prefix("tag:").and_then(|key| key.chars().next()) => {
                Action::ComposeTag { mark }
            }
            // The ×s of what the line points at, as their clicks: a quick note's pill, a pasted image,
            // the folder its agent runs in.
            ("pill", _, _) => {
                let pills = self.model.quick_pills().unwrap_or_default();
                let named = pills.iter().map(|pill| pill.kind()).find(|kind| serde_json::json!(kind) == name);
                let Some(kind) = named else { return true };
                Action::QuickPill { kind }
            }
            ("compose-image", n, _) => {
                let image = n.parse::<usize>().ok().and_then(|n| self.model.compose_images().get(n));
                let Some(image) = image else { return true };
                Action::ImageRemove { id: image.id().into() }
            }
            ("compose-folder-clear", _, _) => Action::ComposeFolderClear,
            // The box's pickers: a list opens, as a click does.
            // "…": the pickers not drawn.
            ("picker", _, _) if name.starts_with(MORE_MENU) => {
                let drawn = |mark: &char| self.controls.bounds(&format!("picker:{mark}")).is_some();
                Action::ComposeMore { marks: self.model.compose_pickers().into_iter().filter(|m| !drawn(m)).collect() }
            }
            ("picker", _, _) => Action::ComposePicker { mark: name.chars().next() },
            // As its click: an open picker's list closes first, its row not taken.
            ("compose-start" | "compose-there" | "compose-now", _, _) => {
                if self.model.picker_menu().is_some() {
                    self.dispatch(Action::ComposePicker { mark: None }, self.input, window, cx);
                }
                match kind {
                    "compose-there" => Action::ComposeThere,
                    "compose-now" => Action::ComposeSubmit { open: true },
                    _ => Action::ComposeEnter,
                }
            }
            _ => return false,
        };
        self.dispatch(action, self.input, window, cx);
        true
    }

    /// A task's badge with its letters (`Model::badges`), its identity colour,
    /// its state's dot. `None`: no such task, or it is dismissed.
    pub(crate) fn task_badge(&self, id: TaskId, size: f32) -> Option<Div> {
        let task = self.model.tasks.live(id)?;
        let mono = self.mono(id)?;
        Some(badge(&mono, theme::identity(task.colour), task.group().map(theme::task), size))
    }

    /// A Repos row's task badge: where it works, as its rail row's (`task_glyph`), with no state's
    /// dot: the row's own dot says the state.
    pub(crate) fn task_badge_plain(&self, id: TaskId, size: f32) -> Option<Div> {
        let task = self.model.tasks.live(id)?;
        let (pr, glyph) = self.model.task_where(task);
        Some(badge_with(where_icon(glyph, pr.map(|pr| pr.look), size), rgb(theme::identity(task.colour)), None, size))
    }

    /// A task's badge on the top row, its state in its border (`Model::task_activity`, at least
    /// `least`): amber while it needs you; at work, the border breathes at `breath` (setting
    /// `breathing`), or with none (Reduce Motion) the badge has the working dot.
    pub(crate) fn activity_badge(
        &self,
        id: TaskId,
        size: f32,
        least: Activity,
        breath: Option<f32>,
        breathing: &Cell<bool>,
    ) -> Option<Div> {
        let task = self.model.tasks.live(id)?;
        let mut border = rgb(theme::identity(task.colour));
        let mut dot = None;
        match (self.model.task_activity(task).max(least), breath) {
            (Activity::NeedsYou, _) => border = rgb(theme::task(Group::NeedsYou)),
            (Activity::Working, Some(breath)) => {
                border.a = breath;
                breathing.set(true);
            }
            (Activity::Working, None) => dot = Some(theme::task(Group::Running)),
            (Activity::Idle, _) => {}
        }
        // Where it works, as its rail row's badge (`task_glyph`).
        let (pr, glyph) = self.model.task_where(task);
        Some(badge_with(where_icon(glyph, pr.map(|pr| pr.look), size), border, dot.map(rgb), size))
    }

    /// A task's letters (`Model::badges`).
    fn mono(&self, id: TaskId) -> Option<String> {
        self.mono_of(&Subject::Task(id))
    }

    /// A conversation's letters (`Model::badges`), a session's too when it has some.
    pub(crate) fn mono_of(&self, subject: &Subject) -> Option<String> {
        let badges = self.badges.borrow();
        badges.iter().find(|(of, _)| of == subject).map(|(_, mono)| mono.clone())
    }

    /// A task row's badge: its identity square and state's dot, with where it works in place of
    /// its letters (`TaskRow::glyph`): its pull request's icon in its look's colour, a branch, a folder.
    /// The dot breathes at work (on the sweep's frames) and while a background task runs (on its own).
    pub(crate) fn task_glyph(&self, task: &Task, row: &TaskRow, size: f32) -> Div {
        let icon = where_icon(row.glyph, row.pr.map(|pr| pr.look), size);
        // Snoozed for a time it has no dot: no frame for it.
        let group = task.group();
        let calm = crate::dial::calm() || group.is_none();
        let (breath, next) = match row.waits {
            true => self.breath.breath(calm),
            false => self.sweep.now(calm || !row.shimmer).map(|(phase, next)| (crate::ui::breath(phase), next)),
        }
        .unzip();
        let state = group.map(|group| {
            let mut dot = rgb(theme::task(group));
            dot.a = breath.unwrap_or(1.);
            // Opaque: the badge's border does not show through.
            rgb(theme::BACKGROUND).blend(dot)
        });
        badge_with(icon, rgb(theme::identity(task.colour)), state, size).children(next)
    }
}

/// A badge: `mono` in a rounded square bordered in an identity colour, and a state's dot at
/// its corner. A task's look in the drawer; the top row, its row and Repos draw where it works (`where_icon`).
pub(crate) fn badge(mono: &str, colour: theme::Token, state: Option<theme::Token>, size: f32) -> Div {
    badge_in(mono, rgb(colour), state, size)
}

/// `badge`, its border any colour: a working one's breathes.
fn badge_in(mono: &str, border: gpui::Rgba, state: Option<theme::Token>, size: f32) -> Div {
    let text = div().text_size(px((size * 0.4).max(9.))).text_color(rgb(theme::TEXT)).child(mono.to_string());
    badge_with(text.into_any_element(), border, state.map(rgb), size)
}

/// Where a task works, in its badge's square: its pull request's icon in its look's colour, a
/// branch, a routine's clock, a folder (`Model::task_where`).
fn where_icon(glyph: Glyph, look: Option<ottospace_core::prs::Look>, size: f32) -> AnyElement {
    use ottospace_core::prs::Look;
    let (path, colour) = match (glyph, look) {
        (Glyph::Pr, Some(Look::Failing)) => ("icons/pull-request.svg", theme::ERROR),
        (Glyph::Pr, Some(Look::Pending)) => ("icons/pull-request.svg", theme::WARNING),
        (Glyph::Pr, Some(Look::Draft) | None) => ("icons/pull-request.svg", theme::MUTED),
        (Glyph::Pr, Some(Look::Ready | Look::Open)) => ("icons/pull-request.svg", theme::DONE),
        (Glyph::Branch, _) => ("icons/repos.svg", theme::TEXT),
        (Glyph::Routine, _) => ("icons/routines.svg", theme::TEXT),
        (Glyph::Folder, _) => ("icons/folder.svg", theme::MUTED),
    };
    svg().path(path).size(px(size * 0.6)).text_color(rgb(colour)).into_any_element()
}

/// `badge_in`, anything in its square: a task row's icon (`task_glyph`).
fn badge_with(content: AnyElement, border: gpui::Rgba, state: Option<gpui::Rgba>, size: f32) -> Div {
    let dot = (size * 0.36).max(7.);
    let square = div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(size / 4.))
        .border_2()
        .border_color(border)
        .bg(rgb(theme::SELECTED))
        .child(content);
    // The dot is the square's sibling: a border is painted over its own children.
    div().relative().flex_none().size(px(size)).child(square).children(state.map(|state| {
        // Where it was inside the square: insets start inside a border, 2 points of it.
        let at = px(2. - dot / 2.);
        div()
            .absolute()
            .top(at)
            .right(at)
            .size(px(dot))
            .rounded_full()
            .bg(state)
            .border_1()
            .border_color(rgb(theme::BACKGROUND))
    }))
}

impl Workspace {
    /// A small button of the drawer's header, named for sneak mode and tests.
    pub(crate) fn talk_button(&self, name: &'static str, label: &str, tip: &'static str) -> Stateful<Div> {
        self.marked("talk", name, ui::Button::Ghost(ui::Face::Label(label.to_string().into())), tip)
    }

    /// An action of the header's controls row: the secondary button, one style for all.
    pub(crate) fn talk_action(&self, name: &'static str, label: &str, tip: &'static str) -> Stateful<Div> {
        self.marked("talk", name, ui::Button::Secondary(label.to_string().into()), tip)
    }

    /// A button of `kind`, its control `<of>:<name>`, its tip on hover.
    fn marked(&self, of: &str, name: &'static str, kind: ui::Button, tip: &'static str) -> Stateful<Div> {
        self.bare(of, name, kind).tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.into()))))
    }

    /// `talk_action` with no tip: its caller gives one (one tooltip an element).
    pub(crate) fn talk_action_bare(&self, name: &'static str, label: &str) -> Stateful<Div> {
        self.bare("talk", name, ui::Button::Secondary(label.to_string().into()))
    }

    /// `marked` with no tip.
    fn bare(&self, of: &str, name: &'static str, kind: ui::Button) -> Stateful<Div> {
        ui::button(name, kind, ui::State::Rest)
            .child(self.controls.mark(format!("{of}:{name}")))
            // The press must not reach the drawer, which takes the keyboard on a press.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }

    /// Resume session (or Start agent) for the conversation shown, while `TalkStart` would do
    /// something: the one way to start or go on with an agent once it is not running.
    pub(crate) fn start_button(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        // In a terminal's view the conversation takes no key.
        let native = |of: &Subject| self.model.talk_view(of) == ottospace_core::transcript::View::Native;
        let id = self.model.talk_lane().filter(native).and_then(|of| of.task());
        let keyed = id.is_some_and(|id| self.model.key_starts(id));
        let (label, tip) = start_words(self.model.talk_resumes()?, keyed);
        let button = self.talk_button("talk-start", label, tip).text_color(rgb(theme::PRIMARY));
        Some(button.on_click(
            cx.listener(|this, _, window, cx| drop(this.dispatch(Action::TalkStart, this.input, window, cx))),
        ))
    }

    /// What the drawer says of `subject`'s agent (`talk::agent_line`): the model the CLI
    /// reported, else the one it was started with; its mode; how long it has run; where.
    pub(crate) fn agent_line(&self, subject: &Subject) -> talk::AgentLine {
        self.agent_line_in(subject, self.agent_dir(subject))
    }

    /// `agent_line` as the socket's state gives it: no folder of the user's notes, or of a project's, its agent works in for want
    /// of another (`Task::notes`).
    fn agent_line_told(&self, subject: &Subject) -> talk::AgentLine {
        let task = subject.task().and_then(|id| self.model.tasks.get(id));
        // As it started, and as it would: the settings may name another folder since.
        let kept = task.and_then(|task| task.notes.clone()).map(std::path::PathBuf::from);
        let given = task.and_then(|task| self.model.project_home(task.project.as_deref()?)).map(Into::into);
        let notes = kept.into_iter().chain(crate::config::notes_dir().map(|(dir, _)| dir)).chain(given);
        let notes: Vec<_> = notes.filter(|_| task.is_none_or(|task| task.dir().is_none())).collect();
        let hidden = |dir: &String| notes.iter().any(|notes| std::path::Path::new(dir).starts_with(notes));
        self.agent_line_in(subject, self.agent_dir(subject).filter(|dir| !hidden(dir)))
    }

    fn agent_line_in(&self, subject: &Subject, dir: Option<String>) -> talk::AgentLine {
        let native = self.drawer.native.get(subject).map(|native| (native.model.clone(), native.since));
        let agent = self.drawer.agents.get(subject).map(|agent| (agent.model.clone(), agent.since)).or(native);
        let transcript = self.model.chat(subject).map(|chat| &chat.transcript);
        let model = transcript.and_then(|t| t.model.clone()).or_else(|| agent.as_ref().map(|(model, _)| model.clone()));
        let mode = transcript.and_then(|t| t.mode.clone());
        let secs = agent.filter(|_| self.model.agent_runs(subject)).map(|(_, since)| since.elapsed().as_secs());
        let home = std::env::var("HOME").ok().filter(|home| !home.is_empty());
        // Its task's own: its repository, else home.
        let default = self.repo_of(subject).or_else(|| home.clone());
        let worktree = dir.as_deref().and_then(|dir| self.model.worktree_at(dir));
        let place = talk::Place { dir: dir.as_deref(), default: default.as_deref(), home: home.as_deref(), worktree };
        talk::agent_line(model.as_deref(), mode.as_deref(), secs, place)
    }

    /// The folder `subject`'s agent runs in: its process's; not running, where the core would
    /// start it (a session gone on with: where it started), else the task's, else the home folder.
    pub(crate) fn agent_dir(&self, subject: &Subject) -> Option<String> {
        let ran = self.drawer.native.get(subject).and_then(|native| native.cwd.clone());
        let ran = ran.or_else(|| self.drawer.agents.get(subject).and_then(|agent| agent.cwd.clone()));
        let task = subject.task().and_then(|id| self.model.tasks.get(id));
        // A session no task has: where it started, as read.
        let started = match subject {
            Subject::Session { runner, id } => self.model.session_dir(runner, id),
            Subject::Task(_) => None,
        };
        let dir = task.and_then(|task| task.dir().cloned()).or(started).or_else(|| self.repo_of(subject));
        let home = || std::env::var("HOME").ok().filter(|home| !home.is_empty());
        // Nothing would start, its agent moved into another worktree: it works there now.
        let moved = subject.task().and_then(|id| self.model.task_moved(id)).map(String::from);
        ran.or_else(|| self.model.agent_dir(subject)).or(moved).or(dir).or_else(home)
    }

    /// An agent's suggestion of a worker for a task not started (`Model::machine_chip`): the
    /// user's click runs it there, again here; ↵ then starts it where the chip says. Under the
    /// page's composer too: never hidden with the native foot.
    fn machine_chip(&self, subject: &Subject, cx: &mut Context<Self>) -> Option<Div> {
        let task = subject.task()?;
        let (worker, name, picked) = self.model.machine_chip(task)?;
        let (text, tip) = match picked {
            true => (format!("Runs on {name} · run here instead"), "It starts on that worker: click to run it here"),
            false => (format!("Suggested: run on {name}"), "Its agent suggested this worker: click to run it there"),
        };
        let machine = (!picked).then_some(worker);
        let button = div()
            .id("talk-machine")
            .flex_none()
            .px_1()
            .rounded_sm()
            .text_color(rgb(if picked { theme::TEXT } else { theme::MUTED }))
            .when(picked, |d| d.bg(rgb(theme::BORDER_STRONG)))
            .hover(|s| s.bg(rgb(theme::BORDER_STRONG)))
            .child(text)
            .child(self.controls.mark("talk:talk-machine"))
            // The press must not reach the drawer, which takes the keyboard on a press.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                drop(this.dispatch(Action::TaskMachine { task, machine }, this.input, window, cx))
            }))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.into()))));
        Some(div().flex_none().px_3().pb_1().w_full().text_xs().flex().child(button))
    }

    /// The drawer's foot: the agent's model and a mode that lets it act unasked. Muted; a mode
    /// that asks for nothing in the warning colour. Where it runs is the header's (`talk_where`).
    pub(crate) fn agent_foot(&self, subject: &Subject, cx: &mut Context<Self>) -> Option<Div> {
        // Not started: what its start uses, each chip opening its menu.
        if let Some(id) = subject.task()
            && let Some(chips) = self.start_chip_row(id, cx)
        {
            return Some(chips.children(self.effort_button(subject, cx)));
        }
        let line = self.agent_line(subject);
        let color = if line.bypass { theme::WARNING } else { theme::MUTED };
        let dir = self.agent_dir(subject);
        let home = std::env::var("HOME").ok().filter(|home| !home.is_empty());
        let worktree = dir.as_deref().and_then(|dir| self.model.worktree_at(dir));
        let short = dir.as_deref().map(|dir| talk::short_dir(dir, home.as_deref(), worktree));
        let text = line.foot?;
        let rest = match short.filter(|short| text.ends_with(short.as_str())) {
            Some(short) => text[..text.len() - short.len()].trim_end_matches(" · ").to_string(),
            None => text,
        };
        let foot = div().id("talk-foot").flex_none().px_3().pb_1().w_full().text_xs().text_color(rgb(color));
        // The model opens a menu of its runner's others while one can be switched to (`talk_models`).
        let model = line.facts.iter().find(|(name, _)| *name == "Model").map(|(_, model)| model.clone());
        let switch = self.model.talk_switch(subject);
        let on = model.clone();
        let Some(model) = model.filter(|model| switch && rest.starts_with(model.as_str())) else {
            // No other model to switch to: the effort and mode chips, if any, after the line.
            let (effort, mode) = (self.effort_button(subject, cx), self.mode_button(subject, cx));
            if effort.is_some() || mode.is_some() {
                let rest = if mode.is_some() { on.unwrap_or_default() } else { rest };
                let line = div().min_w_0().truncate().child(rest);
                return Some(
                    div().child(foot.flex().items_center().gap_1().child(line).children(effort).children(mode)),
                );
            }
            return (!rest.is_empty()).then(|| div().child(foot.truncate().child(rest)));
        };
        // The mode is its chip's to say, where it has one.
        let mode = self.mode_button(subject, cx);
        let after = if mode.is_some() { String::new() } else { rest[model.len()..].to_string() };
        let open = self.model.row_menu().is_some_and(|(menu, _)| matches!(menu.row, MenuOf::Model(_)));
        let of = subject.clone();
        let button =
            div()
                .id("talk-model")
                // Short of room it is cut, never the mode after it.
                .min_w_0()
                .truncate()
                .ml(px(-4.))
                .px_1()
                .rounded_sm()
                .when(open, |d| d.bg(rgb(theme::BORDER_STRONG)))
                .hover(|s| s.bg(rgb(theme::BORDER_STRONG)))
                .child(format!("{} ▾", self.model.model_chip(subject, &model)))
                .child(self.controls.mark("talk:talk-model"))
                // The press must not reach the drawer, which takes the keyboard on a press.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_row_menu(MenuOf::Model(of.clone()), false, window, cx)
                }))
                .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("Change model: from the next turn".into()))));
        let row = foot.flex().items_center().child(button);
        let row = row.children(self.effort_button(subject, cx)).children(mode).child(div().flex_none().child(after));
        Some(div().child(row))
    }

    /// The effort chip beside the model's (`effort_chip`): it opens the levels its model takes.
    fn effort_button(&self, subject: &Subject, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let level = self.model.effort_chip(subject)?;
        let now = self.model.effort_now(subject);
        let tip = if now { "Change effort: it goes on at it now" } else { "Change effort: from its next start" };
        Some(self.foot_chip("talk-effort", level, tip, MenuOf::Effort(subject.clone()), cx))
    }

    /// The permission mode's chip (`mode_chip`): it opens the modes.
    fn mode_button(&self, subject: &Subject, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let mode = self.model.mode_chip(subject)?;
        Some(self.foot_chip("talk-mode", mode, "Change permission mode", MenuOf::Permission(subject.clone()), cx))
    }

    /// A chip beside the model's that opens `of`'s menu: `high ▾`.
    fn foot_chip(
        &self,
        id: &'static str,
        label: String,
        tip: &'static str,
        of: MenuOf,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let open = self.model.row_menu().is_some_and(|(menu, _)| menu.row == of);
        div()
            .id(id)
            .flex_none()
            .px_1()
            .rounded_sm()
            .when(open, |d| d.bg(rgb(theme::BORDER_STRONG)))
            .hover(|s| s.bg(rgb(theme::BORDER_STRONG)))
            .child(format!("{label} ▾"))
            .child(self.controls.mark(format!("talk:{id}")))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| this.open_row_menu(of.clone(), false, window, cx)))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.into()))))
    }

    /// The chips of a task not started (`Model::start_picks`).
    fn start_chip_row(&self, id: TaskId, cx: &mut Context<Self>) -> Option<Div> {
        let picks = self.model.start_picks(id);
        let open = self.model.row_menu_of();
        let chips = picks.iter().map(|(pick, label)| {
            let (pick, of) = (*pick, MenuOf::Start(id, *pick));
            div()
                .id(pick.control())
                .min_w_0()
                .px_1()
                .rounded_sm()
                .border_1()
                .border_color(rgb(theme::BORDER_STRONG))
                .cursor_pointer()
                .when(open == Some(&of), |d| d.bg(rgb(theme::BORDER_STRONG)))
                .hover(|s| s.bg(rgb(theme::BORDER_STRONG)))
                .child(div().truncate().child(format!("{label} ▾")))
                .child(self.controls.mark(format!("talk:{}", pick.control())))
                // The press must not reach the drawer, which takes the keyboard on a press.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| this.open_row_menu(of.clone(), false, window, cx)))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(pick.tip().into()))))
        });
        let row = div().flex_none().px_3().pb_1().w_full().flex().gap_2().text_xs().text_color(rgb(theme::MUTED));
        (!picks.is_empty()).then(|| row.children(chips))
    }

    /// The listed checkout `subject`'s agent works in: a task's (`task_worktree`, also one it moved
    /// into), else its folder's. Its pull request is the header's.
    pub(crate) fn chat_checkout(&self, subject: &Subject) -> Option<String> {
        let task = subject.task().and_then(|id| self.model.task_worktree(id)).map(String::from);
        task.or_else(|| self.model.checkout_at(&self.agent_dir(subject)?).map(String::from))
    }

    /// The top row's header shows `subject`'s checkout (`header_where`): it is the
    /// header's task (`header_task`).
    pub(crate) fn header_says_where(&self, subject: &Subject) -> bool {
        subject.task().is_some_and(|id| self.header_task() == Some(id)) && self.header_checkout().is_some()
    }

    /// Under the title: where the agent runs, repository › worktree › folder (`Model::where_at`),
    /// quiet; the folder gives way first, each part whole on hover. Then its checkout's pull request.
    /// Repository › worktree and the pull request go while the header says them (`header_says_where`).
    fn talk_where(&self, subject: &Subject, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let dir = self.agent_dir(subject)?;
        let said = self.header_says_where(subject);
        let checkout = self.chat_checkout(subject).filter(|_| !said);
        // Its open pull request, else its merged one.
        let pr = checkout
            .and_then(|c| self.pr_marker("talk-pr", &c, true, cx).or_else(|| self.merged_marker("talk-pr", &c, cx)));
        let home = std::env::var("HOME").ok().filter(|home| !home.is_empty());
        let place = self.model.where_at(&dir, home.as_deref());
        let tip: gpui::SharedString = place.full.clone().into();
        let sep = || div().flex_none().text_color(rgb(theme::BORDER_STRONG)).child("›");
        let names = [place.repo, place.worktree].into_iter().flatten().filter(|_| !said);
        let names = names.map(|name| div().flex_none().child(name));
        let mut parts: Vec<AnyElement> = Vec::new();
        for part in names
            .map(IntoElement::into_any_element)
            .chain(place.path.map(|path| div().flex_1().min_w_0().truncate().child(path).into_any_element()))
        {
            if !parts.is_empty() {
                parts.push(sep().into_any_element());
            }
            parts.push(part);
        }
        let watch = self.watch_chip(subject);
        if parts.is_empty() && pr.is_none() && watch.is_none() {
            return None;
        }
        let row = div().id("talk-where").h(px(18.)).flex().items_center().gap_1().min_w_0().text_xs();
        let pr = pr.map(|(marker, _)| marker.flex_none());
        // The place gives way to the pull request: a long branch never pushes it out of sight.
        let place = div().min_w_0().overflow_hidden().flex().items_center().gap_1().children(parts);
        let row = row.text_color(rgb(theme::MUTED)).child(place).children(pr).children(watch);
        Some(row.tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone())))))
    }

    /// The conversation's header: state, title, Chat | Terminal, then what can be done.
    pub(crate) fn talk_header(&self, subject: &Subject, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let shown = match subject {
            Subject::Task(id) => Some(self.model.tasks.get(*id)?),
            Subject::Session { .. } => None,
        };
        // A session's dot is lit while it is at work, as on its row.
        let (title, color) = match (shown, subject) {
            (Some(task), _) => (task.title.clone(), theme::task(task.group().unwrap_or(Group::Captured))),
            (None, Subject::Session { runner, id }) => {
                let at_work = self.model.talk_working(subject);
                let color = if at_work { theme::task(Group::Running) } else { theme::BORDER_STRONG };
                (self.model.session_title(runner, id), color)
            }
            (None, Subject::Task(_)) => return None,
        };
        // A sub-agent's view: its own header, the way back first.
        if let Some(face) = self.model.chat(subject).and_then(|chat| chat.drilled()).cloned() {
            return Some(self.drilled_header(subject, &title, &face, cx));
        }
        // On every tab of a call the header is its task's, but the tab's own Stop and view.
        // Its name, as its row says it; the prompt under it when they differ, but not over a call's tabs.
        let place = &self.model.hosted(subject);
        let title = place.task().and_then(|id| self.model.tasks.get(id)).map_or(title, |task| task.title.clone());
        let (name, prompt) = self.head_name(place, &title);
        let prompt = prompt.filter(|_| self.model.lanes(place).is_empty());
        let line = self.agent_line(place);
        let facts: gpui::SharedString =
            line.facts.iter().map(|(name, value)| format!("{name}: {value}")).collect::<Vec<_>>().join("\n").into();
        // A session's: Adopt makes it a task, its conversation and all.
        let adopt = match subject {
            // Only a listed session can be adopted: not with the Tasks section closed, nor hidden.
            // Not History's look: it resumes nothing.
            Subject::Session { runner, id }
                if self.model.session_listed(runner, id) && !self.model.history_inspects(subject) =>
            {
                let (runner, id) = (runner.clone(), id.clone());
                Some(self.talk_action("talk-adopt", "Track", "Track as a task").on_click(cx.listener(
                    move |this, _, window, cx| {
                        let adopt = Action::SessionAdopt { runner: runner.clone(), id: id.clone() };
                        this.dispatch(adopt, this.input, window, cx);
                    },
                )))
            }
            _ => None,
        };
        // A session's Hide, as its row's: done with it here, the drawer folds.
        let hide = match subject {
            Subject::Session { runner, id } if self.model.session_listed(runner, id) => {
                let (runner, id) = (runner.clone(), id.clone());
                Some(self.talk_action("talk-hide", "Hide", "Until it asks again").on_click(cx.listener(
                    move |this, _, window, cx| {
                        let hide = Action::SessionHide { runner: runner.clone(), id: id.clone() };
                        this.dispatch(hide, this.input, window, cx);
                    },
                )))
            }
            _ => None,
        };
        // Stop beside Done while a native turn runs: the turn alone (esc).
        // The open conversation's turn: not another's under a fading seal (`render_seal`).
        let turn = self.model.turn_stops(subject);
        let stop = match () {
            _ if turn => {
                Some(self.talk_action("chat-stop", "Stop", "Stop this turn; the session goes on · esc").on_click(
                    cx.listener(|this, _, window, cx| {
                        drop(this.dispatch(Action::TalkInterrupt, this.input, window, cx))
                    }),
                ))
            }
            _ if let Some(stop) = self.model.call_stops(subject) => {
                Some(self.talk_action("call-stop", "Stop", "Stop every agent in the call").on_click(
                    cx.listener(move |this, _, window, cx| drop(this.dispatch(stop.clone(), this.input, window, cx))),
                ))
            }
            _ => None,
        };
        // Its priority, Snooze, the turn's Stop while one runs, then Done.
        let mut finish = self.finish_buttons(place, cx);
        let done = finish.pop_if(|_| self.model.finish(place).is_some_and(|b| b.done));
        // One line, the rest on hover with the facts.
        let tip: gpui::SharedString = match facts.is_empty() {
            true => title.clone().into(),
            false => format!("{title}\n{facts}").into(),
        };
        // The lights' row has the picture; without it, the badge leads the title.
        // Not over the editor: it takes the conversation's place.
        let covered = self.model.editor_shown();
        let lights = (!covered).then(|| self.talk_lights(place, cx)).flatten();
        let badge = match place.task().and_then(|id| self.task_badge(id, 18.)) {
            Some(badge) => badge,
            None => home::dot(color),
        };
        let title_row = div()
            .h(px(28.))
            .flex()
            .items_center()
            .gap_2()
            .when(lights.is_none(), |row| row.child(badge))
            .children(self.dial_marker(place, cx))
            // Its number, as its ghost cursor says it.
            .children(place.task().map(|id| {
                div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(ottospace_core::tasks::number(id))
            }))
            .child(
                div()
                    .id("talk-title")
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .truncate()
                    .child(name)
                    .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone())))),
            )
            .children(self.drawer_arrows(subject, cx));
        let prompt = prompt.map(|prompt| {
            let line = div().flex_1().min_w_0().truncate().child(prompt);
            div()
                .id("talk-prompt")
                .h(px(18.))
                .flex()
                .items_center()
                .min_w_0()
                .text_xs()
                .text_color(rgb(theme::MUTED))
                .child(line)
        });
        // Chat · Terminal at the left, the actions at the right; narrow, they wrap: Done is never cut.
        let controls = div()
            .min_h(px(32.))
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap_2()
            .children(self.view_switch(subject, cx))
            .child(div().flex_1())
            .children(adopt)
            .children(hide)
            .children(finish)
            .children(stop)
            .children(done);
        let header = div()
            .flex_none()
            .pl_3()
            .pr_1()
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .relative()
            .child(title_row)
            .children(prompt)
            .children(self.talk_where(place, cx))
            .children(lights)
            .child(controls)
            .children((!covered).then(|| self.context_bar(place)).flatten());
        Some(header.id("drawer-head"))
    }

    /// A call's tabs under the native header, as the page's (`drawHead`): each agent, what it does.
    fn lane_tabs(&self, subject: &Subject, cx: &mut Context<Self>) -> Option<Div> {
        use ottospace_core::chat_page::HeadState;
        let host = &self.model.hosted(subject);
        let lanes = self.model.lanes(host);
        if lanes.is_empty() {
            return None;
        }
        // The tab's sub-agents, while the lights are open; a sub-agent's view has its own.
        let own = !self.model.dial_collapsed(host) && self.model.chat(subject).is_some_and(|c| c.drilled().is_none());
        let faces = own.then(|| self.faces_row(subject, None, cx)).flatten();
        let tab = |lane: ottospace_core::board::Lane| {
            let who = rgb(lane.colour);
            let need = lane.state == HeadState::Need;
            let line = div().text_xs().truncate().child(lane.line);
            let task = lane.task;
            div()
                .id(("lane", task as usize))
                .flex_1()
                .min_w_0()
                .px_3()
                .py_1()
                .border_b_2()
                .border_color(if lane.on { who.into() } else { gpui::Hsla::from(rgb(theme::BORDER)) })
                .when(lane.on, |d| d.bg(rgb(theme::RAISED)))
                .cursor_pointer()
                .child(div().text_sm().truncate().text_color(who).child(lane.name))
                .child(line.text_color(rgb(if need { theme::SNEAK } else { theme::MUTED })))
                .child(self.controls.mark(format!("talk:lane:{task}")))
                .on_click(cx.listener(move |this, _, window, cx| {
                    drop(this.dispatch(Action::TalkLane { task }, this.input, window, cx))
                }))
        };
        let tabs = div().flex().children(lanes.into_iter().map(tab));
        Some(div().child(tabs).children(faces.map(|faces| faces.px_3().py_1())))
    }

    /// The header's title, one line: a task's name as its row says it (`Task::shown_name`), and
    /// its prompt (`title`) to go under it when the name is not the prompt; else `title` alone.
    pub(crate) fn head_name(&self, subject: &Subject, title: &str) -> (String, Option<String>) {
        let one_line = |text: &str| text.replace('\n', " ");
        let task = subject.task().and_then(|id| self.model.tasks.get(id));
        match task.map(|task| task.shown_name(self.model.briefing().names)) {
            Some(name) if name != title => (one_line(name), Some(one_line(title))),
            _ => (one_line(title), None),
        }
    }

    /// The header over a sub-agent's own calls (canvas J7): Back, named for where it goes (the
    /// parent sub-agent, else the conversation), then › its type; its task; its face and what it
    /// does now; its own sub-agents' faces. Chat · Terminal, no actions: a runner stops whole turns.
    fn drilled_header(
        &self,
        subject: &Subject,
        title: &str,
        face: &ottospace_core::transcript::Face,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let transcript = self.model.chat(subject).map(|chat| &chat.transcript);
        let parent = face.parent.as_deref().and_then(|of| transcript?.face(of)).map(|parent| parent.kind.clone());
        let back = self
            .talk_action("talk-back", &format!("‹ {}", parent.as_deref().unwrap_or(title)), "Back up one level · esc")
            .max_w(px(200.))
            .overflow_hidden()
            .on_click(Self::in_drawer(Action::TalkBack, cx));
        let muted = |text: String| div().flex_none().text_color(rgb(theme::MUTED)).child(text);
        let kind = div().id("talk-title").flex_1().min_w_0().text_sm().truncate().child(face.kind.clone());
        let title_row = div()
            .h(px(28.))
            .flex()
            .items_center()
            .gap_2()
            .child(back)
            .child(muted("›".into()))
            .child(kind)
            .children(self.drawer_arrows(subject, cx));
        let task = div().flex_1().min_w_0().truncate().child(format!("Task: {}", face.about));
        let task = div().h(px(18.)).flex().items_center().text_xs().text_color(rgb(theme::MUTED)).child(task);
        let status = transcript.and_then(|t| t.sub_status(&face.id)).unwrap_or_default();
        let status = div().flex_1().min_w_0().truncate().text_xs().text_color(rgb(theme::TEXT)).child(status);
        let picture = crate::dial::face_mark(face, 42.).id("talk-picture");
        let row = div().py_1().flex().items_center().gap_2().child(picture).child(status);
        let faces = self.faces_row(subject, Some(&face.id), cx);
        let controls = div().h(px(32.)).flex().items_center().gap_2().children(self.view_switch(subject, cx));
        div()
            .flex_none()
            .pl_3()
            .pr_1()
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .child(title_row)
            .child(task)
            .child(row)
            .children(faces.map(|faces| div().pb_1().child(faces)))
            .child(controls)
            .id("drawer-head")
    }

    /// The conversation: the agent's terminal as it is drawn in a pane. Stage 1 of the one seam
    /// (`docs/ai/task-conversation.md`): later stages draw the session natively here.
    /// A task whose start failed, never run: its line, else its title, to read and file again.
    fn refile_line(&self, subject: &Subject) -> Option<String> {
        let failed = self.drawer.failed.contains(subject) && self.model.talk_resumes() == Some(false);
        self.model.refiled(subject.task().filter(|_| failed)?)
    }

    fn talk_body(&self, subject: &Subject, cx: &mut Context<Self>) -> AnyElement {
        let at = self.drawer.body.clone();
        let record = canvas(move |bounds, _, _| at.set(bounds), |_, _, _, _| {}).absolute().size_full();
        // Whatever else it shows, what waits for the user is docked under it; `chat_body` docks its own.
        let dock = self.asks_dock(subject, cx);
        let docked =
            |body: Div| div().flex_1().min_h_0().flex().flex_col().child(body).children(dock).into_any_element();
        let muted = |text: String| div().p_3().text_sm().text_color(rgb(theme::MUTED)).child(text);
        // An ask kept in this task (`ask_bar::Dispatch`): what the dispatcher did, no agent, native or not.
        if let Some(preamble) = subject.task().filter(|_| !self.drawer.agents.contains_key(subject)) {
            if let Some(view) = self.ask_preamble_view(preamble, cx) {
                return docked(div().relative().flex_1().min_h_0().child(record).child(view));
            }
        }
        // Drawn natively, or watched read-only: the transcript.
        if self.is_native(subject) {
            return div()
                .relative()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_col()
                .child(record)
                .child(self.chat_body(subject, cx))
                .into_any_element();
        }
        if self.drawer.stopping.iter().any(|(of, _)| of == subject) {
            let wait = muted(
                if self.model.is_switching(subject) {
                    "Ending the other view's process before this one starts…"
                } else {
                    "Stopping…"
                }
                .into(),
            );
            return docked(div().relative().flex_1().min_h_0().child(record).child(wait));
        }
        let Some(agent) = self.drawer.agents.get(subject) else {
            // A done task's look with nothing read (its file gone): its Resume.
            if self.model.looked_task(subject).is_some() {
                let banner = self.watch_banner(subject, cx);
                return docked(div().relative().flex_1().min_h_0().child(record).child(banner));
            }
            // The note, if there is one, is the line under the header (`render_talk`): once.
            // Nothing either while its session is read for a resume.
            let none = self.model.talk_note().is_none() && !self.model.talk_live(subject);
            // A task with a session (a conversation shown again at start, say) is gone on with by the user only.
            let line = self.refile_line(subject);
            let again = line.clone().map(|text| {
                let tip = "Put this task's line in the new-task box, to pick where it works";
                self.talk_button("talk-refile", "Edit as new task", tip).on_click(cx.listener(
                    move |this, _, window, cx| {
                        drop(this.dispatch(Action::OpenCompose { text: text.clone() }, this.input, window, cx))
                    },
                ))
            });
            let why = none.then(|| {
                // Buttons above the line: a long one never pushes them out of reach.
                muted("Not running.".into())
                    .child(div().pt_1().flex().children(self.start_button(cx)).children(again))
                    .children(line.map(|line| div().pt_2().text_color(rgb(theme::TEXT)).child(line)))
            });
            return docked(div().relative().flex_1().min_h_0().child(record).children(why));
        };
        let (screen, cell) = (agent.terminal.screen(), self.cell);
        let keys = self.model.mode() == Mode::Talk;
        let grid =
            canvas(|_, _, _| {}, move |bounds, _, window, _| terminal::paint(&screen, bounds, cell, keys, &[], window))
                .size_full();
        let ended = agent.terminal.exited().then(|| {
            div()
                .px_3()
                .py_1()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(rgb(theme::MUTED))
                .border_t_1()
                .border_color(rgb(theme::BORDER))
                .child("The agent ended.")
                .children(self.start_button(cx))
        });
        let terminal = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(div().relative().flex_1().min_h_0().m_1().child(record).child(grid).on_scroll_wheel(cx.listener({
                let subject = subject.clone();
                move |this, e: &ScrollWheelEvent, _, cx| {
                    let height = this.cell.height;
                    if let Some(agent) = this.drawer.agents.get_mut(&subject) {
                        // No cell here: a program that reads the mouse hears the wheel at the top left.
                        let mods = crate::mods(e.modifiers);
                        let dy = crate::terminal::wheel_dy(e.delta.pixel_delta(height), mods.shift);
                        agent.terminal.wheel(dy, height.into(), Default::default(), mods);
                        cx.notify();
                    }
                }
            })))
            .children(ended);
        docked(terminal)
    }

    /// `subject`'s conversation pane lets the city behind its tab show (`city_behind`).
    pub(crate) fn talk_clear(&self, subject: &Subject) -> bool {
        self.talk_through(subject) > 0.
    }

    /// How much of the city behind shows through `subject`'s conversation pane: 0 opaque, or not in a pane.
    pub(crate) fn talk_through(&self, subject: &Subject) -> f32 {
        self.model.talk_pane(subject).map_or(0., |pane| 1. - self.model.pane_opacity(pane))
    }

    /// The drawer on a task's conversation, `width` points wide. A press in it gives it the
    /// keyboard. No width: drawn in its pane, which gives the keyboard itself.
    pub(crate) fn render_talk(&self, width: Option<f32>, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Folded, still drawn while it slides back (`overlays::Kept`).
        let ghost = self.slides.ghost == Some(Kept::Talk);
        let talk = self.model.talk.as_ref().filter(|talk| talk.open || ghost)?;
        // The page draws it (`chat_page_heads`), or its cover while it loads (`chat_cover`).
        // A call's picked tab.
        let shown = &self.model.lane(&talk.task);
        let header = match self.chat_page_heads(shown) {
            true => None,
            false => Some(div().flex_none().child(self.talk_header(shown, cx)?).children(self.lane_tabs(shown, cx))),
        };
        let editor = self.model.editor_shown();
        // Not the editor: a fold drops it, the conversation would show in its place.
        if !editor {
            self.slides.kept.set(Some(Kept::Talk));
        }
        // The btw column, left of the conversation: the drawer widened for it (`btw::WIDTH`).
        let btw = self.btw_column(cx);
        let whole = width.unwrap_or_default();
        let width = width.map(|width| if btw.is_some() { (width - crate::btw::WIDTH).max(0.) } else { width });
        // The user's editor takes the conversation's place while it has its draft.
        let body = match editor {
            true => self.editor_body(cx),
            false => self.talk_body(shown, cx),
        };
        // The watch banner over the transcript says it already: one line, not two.
        let watched = !editor
            && self.is_native(shown)
            && self.model.chat(shown).is_some_and(|chat| chat.transcript.watched && !chat.transcript.live);
        // In its pane under 1, the city behind its tab shows through (`city_behind`).
        let clear = width.is_none() && self.talk_clear(&talk.task);
        let drawer = div().id("talk").relative().h_full().flex().flex_col();
        let drawer = drawer.when(!clear, |d| d.bg(rgb(theme::BACKGROUND)));
        let drawer = match width {
            Some(width) => drawer.flex_none().w(px(width)).border_l_1().border_color(rgb(theme::BORDER)),
            None => drawer.w_full(),
        };
        let drawer = drawer
            .child(self.controls.mark("talk"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    if width.is_none() {
                        return;
                    }
                    this.dispatch(Action::Leave, this.input, window, cx);
                    this.dispatch(Action::TalkKeys { on: true }, this.input, window, cx);
                    // A press in the conversation takes the keyboard from the btw's input.
                    if this.model.btw_typing() {
                        this.dispatch(Action::BtwKeys { on: false }, this.input, window, cx);
                    }
                }),
            )
            .children(header)
            .children(
                self.model
                    .talk_note()
                    .filter(|_| !watched)
                    .map(|note| (note, if self.model.talk_comes() { theme::MUTED } else { theme::ERROR }))
                    .map(|(note, colour)| div().px_3().py_1().text_xs().text_color(rgb(colour)).child(note)),
            )
            .child(body)
            // The page's composer has the model and mode as chips (`chat_page`).
            .children(self.agent_foot(shown, cx).filter(|_| !self.is_native(shown)))
            .children(self.machine_chip(&talk.task, cx));
        let Some(btw) = btw else { return Some(drawer.into_any_element()) };
        // In its pane: the btw column, then the conversation in the rest.
        if width.is_none() {
            let drawer = div().flex_1().min_w_0().h_full().child(drawer);
            return Some(div().size_full().flex().child(btw).child(drawer).into_any_element());
        }
        let row = div().flex_none().w(px(whole)).h_full().flex().bg(rgb(theme::BACKGROUND)).border_l_1();
        Some(row.border_color(rgb(theme::BORDER)).child(btw).child(drawer).into_any_element())
    }

    /// The drawer, if it shows: the conversation. Its left edge drags to set its width.
    pub(crate) fn render_drawer(&self, width: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        // The new-task box open: the drawer is drawn again once it leaves. With tabs in panes it is
        // drawn in its pane.
        let in_pane = self.model.talk.as_ref().is_some_and(|talk| self.model.talk_pane(&talk.task).is_some());
        if self.model.compose.is_some() || in_pane {
            return None;
        }
        let drawer = self.render_talk(Some(width), cx)?;
        let edge = div().id("drawer-edge").absolute().top_0().bottom_0().left(px(-3.)).w(px(6.));
        let edge = edge.cursor(CursorStyle::ResizeLeftRight).on_drag(DraggedEdge, |_, _, _, cx| cx.new(|_| EmptyView));
        // Pulled out, its edge is not dragged: the width it goes back to stays as it was.
        let edge = (!self.model.talk_pulled()).then_some(edge);
        Some(div().relative().flex_none().h_full().flex().child(drawer).children(edge).into_any_element())
    }

    /// The drawer's edge dragged to `x` in the window: its width is what lies right of it.
    pub(crate) fn drawer_edge_moved(&mut self, x: f32, window: &mut Window, cx: &mut Context<Self>) {
        let width = f32::from(window.viewport_size().width) - x;
        // The conversation's width: the btw column is added to it as drawn.
        let width = if self.btw_drawn() { width - crate::btw::WIDTH } else { width };
        self.dispatch(Action::TalkResize { width }, self.input, window, cx);
    }

    /// About once a second while an agent's session is not known (`Model::seeking`): reads, on a
    /// thread of its own, the sessions their runners wrote in those folders, and tells the core
    /// (`AgentSessions`), which links each agent to its own.
    pub(crate) fn seek_sessions(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(found) = self.drawer.reading.as_ref().and_then(|read| read.try_recv().ok()) {
            self.drawer.reading = None;
            let home = std::env::var("HOME").ok().filter(|home| !home.is_empty());
            let news = Action::AgentSessions { found, home, now: crate::now_ms() };
            self.dispatch(news, Origin::System, window, cx);
        }
        let seeking = self.model.seeking();
        // Read only where sessions are read: not with `"sessions": false`, nor in a test run
        // whose settings name no folder.
        let Some(session_dirs) = crate::config::session_dirs() else { return };
        // Each runner sought, with its reader: one whose folder is not read finds nothing.
        let mut readers: Vec<(RunnerId, Box<dyn ottospace_sessions::SessionReader>)> = Vec::new();
        for (runner, _) in &seeking {
            if !readers.iter().any(|(seen, _)| seen == runner)
                && let Some(reader) = ottospace_sessions::reader(*runner, &session_dirs)
            {
                readers.push((*runner, reader));
            }
        }
        if readers.is_empty() || self.drawer.reading.is_some() {
            return;
        }
        let home = std::env::var("HOME").ok().filter(|home| !home.is_empty());
        let dirs: Vec<(RunnerId, String)> =
            seeking.into_iter().filter_map(|(runner, cwd)| Some((runner, cwd.or_else(|| home.clone())?))).collect();
        let (send, read) = std::sync::mpsc::channel();
        self.drawer.reading = Some(read);
        std::thread::spawn(move || {
            let mut found = Vec::new();
            for (runner, reader) in readers {
                let dirs: Vec<&String> = dirs.iter().filter(|(of, _)| *of == runner).map(|(_, dir)| dir).collect();
                // A folder as the core names it: the runner writes where it ran with links resolved.
                let named = |cwd: &std::path::Path| {
                    dirs.iter()
                        .find(|dir| std::fs::canonicalize(dir).is_ok_and(|real| real == cwd))
                        .map(|dir| dir.to_string())
                };
                let roots: Vec<std::path::PathBuf> =
                    dirs.iter().filter_map(|dir| std::fs::canonicalize(dir).ok()).collect();
                let sessions = reader.sessions(&roots).unwrap_or_default();
                found.extend(sessions.into_iter().filter_map(|session| {
                    let (cwd, started) = (named(&session.cwd)?, session.started?);
                    Some(agents::Started { runner, id: session.id, cwd, started })
                }));
            }
            let _ = send.send(found);
            ottospace_mac::wake::post();
        });
    }

    /// ⌘V while the conversation has the keyboard: the clipboard's text to the agent, bracketed
    /// if it asked for that. False: the conversation does not have the keyboard.
    pub(crate) fn talk_paste(&mut self, text: Option<String>) -> bool {
        let shown = self.model.talk_lane().filter(|_| self.model.mode() == Mode::Talk);
        let Some(agent) = shown.and_then(|task| self.drawer.agents.get(&task)) else { return false };
        if let Some(text) = text.filter(|_| self.input == Origin::User) {
            agent.terminal.paste(&text);
        }
        true
    }

    /// What the state reply says of the drawer: where it is drawn, and each agent's terminal.
    pub(crate) fn talk_snapshot(&self) -> serde_json::Value {
        let agents: serde_json::Map<String, serde_json::Value> = self
            .drawer
            .agents
            .iter()
            .map(|(subject, agent)| {
                let (cols, rows) = agent.terminal.grid_size();
                let terminal = serde_json::json!({
                    "model": agent.model, "ended": agent.terminal.exited(),
                    "cols": cols, "rows": rows, "lines": agent.terminal.lines(),
                });
                (key(subject), terminal)
            })
            .collect();
        let shown = self.model.talk.as_ref().is_some_and(|talk| talk.open);
        let at = self.drawer.body.get().origin;
        let origin = [f32::from(at.x), f32::from(at.y)];
        let mut page = crate::chat_page::snapshot(self.chat_page_on(), &self.drawer.page.borrow(), origin);
        // A key may answer the shown conversation's card: a test waits for it.
        let talk = self.model.talk.as_ref().filter(|_| std::env::var_os("OTTOSPACE_E2E").is_some());
        page["card_drawn"] = serde_json::json!(talk.map(|_| self.drawn_card().is_some()));
        serde_json::json!({
            "body": shown.then(|| crate::rect(self.drawer.body.get())),
            "width": self.drawer.width,
            // Folded into its rail: nothing in its place (`Model::drawer_collapsed`).
            "collapsed": self.model.drawer_collapsed(),
            // With tabs in panes: the transcript over the panes from the left rail (`transcript_left`).
            "transcript_left": self.model.transcript_left(),
            "agents": agents,
            "native": self.chats_snapshot(),
            // The transcript as a page (the web build): on, loaded, its rows' counts. No word.
            "page": page,
            // The other conversation panes' pages, each with its pane. No word.
            "kept_pages": self.chat_kept_snapshot(),
            // The new-task box's page (`chat_page::task_box`), and whether it shows.
            "task_box_page": self.box_page_snapshot(),
            // The shown conversation's foot, header folder and title hover (`talk::agent_line`).
            "line": self.model.talk.as_ref().map(|talk| self.agent_line_told(&self.model.lane(&talk.task))),
            "note": self.model.talk_note(),
            // The drawer's rail (`drawer_rail`): its items, in order.
            "rail": self.rail_json(),
            // The open conversation's Later and Done, and the offer under its reply (`finish`).
            "finish": self.model.talk.as_ref().filter(|talk| talk.open).map(|talk| self.finish_snapshot(&talk.task)),
        })
    }
}

/// The start button's label and tip: Resume a session (`resumes`), or Start the agent; `keyed`: ⌘↵ does.
pub(crate) fn start_words(resumes: bool, keyed: bool) -> (&'static str, &'static str) {
    match (resumes, keyed) {
        (true, _) => ("Resume session", "Go on with this session here: nothing is sent again"),
        (false, true) => ("Start agent", "Start this task's agent: its task is sent once · ⌘↵"),
        (false, false) => ("Start agent", "Start this task's agent: its task is sent once"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The owner's `ja`, an alias for an assignment, before the program: zsh and sh run it with
    /// each argument whole and never read, as the login shell does (`agents::shell_run`).
    #[test]
    fn a_runners_command_is_read_by_the_shell_and_its_arguments_are_not() {
        let args = ["--resume".to_string(), "a b; echo no".to_string(), "$HOME".to_string()];
        let show = "/bin/sh -c 'printf \"%s|\" \"$MARK\" \"$@\"' -";
        let run = |shell: &str, before: &str, command: &str| {
            let (script, argv) = agents::shell_run("claude", &args, Some(command));
            let out = std::process::Command::new(shell)
                .args(["-c", &format!("{before}{script}"), "ottospace-agent"])
                .args(argv)
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let want = "set|--resume|a b; echo no|$HOME|";
        assert_eq!(run("/bin/zsh", "alias ja='MARK=set'\n", &format!("ja {show}")), want);
        assert_eq!(run("/bin/sh", "", &format!("MARK=set {show}")), want);
    }

    #[test]
    fn an_agent_starts_only_in_a_folder_that_is_there() {
        let gone = crate::scratch::Scratch::dir(&format!("ottospace-gone-{}", std::process::id()));
        let path = AsRef::<std::path::Path>::as_ref(&gone).to_string_lossy().into_owned();
        // No folder of its own (the home folder), or one that is there: it starts.
        assert_eq!((folder_there(None), folder_there(Some(&path))), (Ok(()), Ok(())));
        // Gone (a worktree removed, still listed): nothing starts in another folder in its place.
        let missing = format!("{path}/removed");
        assert_eq!(folder_there(Some(&missing)), Err(format!("{missing} is gone: nothing was started")));
    }

    #[test]
    fn a_new_session_id_is_a_version_4_uuid() {
        let (one, two) = (new_uuid().expect("an id"), new_uuid().expect("an id"));
        assert!(one != two && agents::is_uuid(&one) && agents::is_uuid(&two));
        assert_eq!(&one[14..15], "4");
        assert!(matches!(one.as_bytes()[19], b'8' | b'9' | b'a' | b'b'), "{one}");
    }
}
