//! Dictation's command card (`ottospace_core::dictation::Card`): words kept at a shell prompt go
//! to the translator, once the user said they may, and come back as one command to insert with ↵
//! (a red one on a second ↵) or drop with Esc. Never run: inserted at the prompt, as typed. The
//! translator is the dispatcher's: `claude -p` under the user's permission rules (`ottospace_agents::translate`),
//! or Codex in a sandbox (`remote::say::thread_job`); in a test run, the stand-in `OTTOSPACE_TRANSLATE` names, or none.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use gpui::{Context, Div, Stateful, Window, div, prelude::*};
use ottospace_core::agents::OneShot;
use ottospace_core::dictation::{Card, Proposal, Risk, Stage};
use ottospace_core::model::PaneId;
use ottospace_core::runner::RunnerId;
use ottospace_core::{Action, Origin, theme};

use crate::look::rgb;
use crate::remote::say::{thread_job, threaded};
use crate::{Mark, Workspace, config, mark};

/// The translator gets this long to answer.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(30);
/// What is read of its answer.
const ANSWER_MAX: u64 = 16 * 1024;
/// What is read of a dispatcher job's events: its tools' output too.
const STREAM_MAX: u64 = 8 * 1024 * 1024;

/// Runs `command` with `input` on its stdin, its answer back within `TIMEOUT`, one deadline for
/// all of it. In a process group of its own: past the deadline the group goes, the shell, the
/// CLI and anything they started.
pub(crate) fn answer(command: Command, input: &str) -> Result<String, String> {
    answer_up_to(command, input, ANSWER_MAX)
}

/// `answer`, reading up to `max` bytes.
fn answer_up_to(mut command: Command, input: &str, max: u64) -> Result<String, String> {
    use std::os::unix::process::CommandExt;
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).process_group(0);
    let mut child = command.spawn().map_err(|why| format!("the agent CLI did not start: {why}"))?;
    let group = child.id() as libc::pid_t;
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    let input = input.to_string();
    // Written and read on their own threads: a full pipe never holds the deadline up.
    std::thread::spawn(move || stdin.map(|mut stdin| stdin.write_all(input.as_bytes())));
    let (send, read) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = String::new();
        let _ = stdout.map(|stdout| stdout.take(max).read_to_string(&mut out));
        let _ = send.send(out);
    });
    let started = Instant::now();
    let gone = || {
        // SAFETY: a signal to the group this child leads.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    };
    let out = match read.recv_timeout(TIMEOUT) {
        Ok(out) => out,
        Err(_) => {
            gone();
            let _ = child.wait();
            return Err("the agent CLI took too long".into());
        }
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(out),
            Ok(Some(_)) => return Err("the agent CLI failed".into()),
            Ok(None) if started.elapsed() > TIMEOUT => {
                gone();
                let _ = child.wait();
                return Err("the agent CLI took too long".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(why) => return Err(format!("the agent CLI: {why}")),
        }
    }
}

/// `words` said in `folder` at `shell`'s prompt, to the translator: its raw answer. Waits: off the
/// main thread.
fn translate(
    words: &str,
    folder: &str,
    shell: &str,
    by: &OneShot,
    mode: Option<&str>,
) -> Result<(String, Option<Job>), String> {
    let input = ottospace_agents::translate::input(words, folder, shell);
    if threaded(by) {
        // As sent too: a pass whole only once `input` took a bracket out of it.
        let keep = [words, input.as_str()].iter().all(|text| crate::pass::hide(text) == *text);
        let system = ottospace_agents::translate::SYSTEM;
        return thread_job(by, system, &input, "ottospace-translate", "OTTOSPACE_TRANSLATE", keep);
    }
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        let stand_in = std::env::var("OTTOSPACE_TRANSLATE").map_err(|_| "no translator in a test run")?;
        return stand_in_answer(crate::task_names::stand_in_for(stand_in, by), &input);
    }
    let argv = ottospace_agents::translate::claude(&by.model, mode).ok_or("the dispatcher's model is no model")?;
    // The pane's folder goes as a fact in the input.
    dispatcher_answer(argv, &input, "ottospace-translate")
}

/// A dispatcher call that ran a tool: its session and the folder it ran in, kept so the session
/// reopens as a done task's conversation (`Action::DispatcherJob`).
pub(crate) struct Job {
    runner: RunnerId,
    pub(crate) session: String,
    pub(crate) folder: std::path::PathBuf,
}

impl Job {
    /// A new job's session and folder, `<home>/dispatcher/<session>` (0700). `None`: no home (a
    /// test run that named none) or no random bytes.
    pub(crate) fn new(runner: RunnerId) -> Option<Self> {
        use std::os::unix::fs::DirBuilderExt;
        let home = config::get().home.as_deref()?;
        let session = crate::talk::new_uuid()?;
        let folder = home.join("dispatcher").join(&session);
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder).ok()?;
        Some(Job { runner, session, folder })
    }

    /// Not kept: its folder removed, and the transcript Claude Code wrote of it
    /// (`<config>/projects/<slug>/<session>.jsonl`, its folder too once empty). Codex deletes its own (`Kept::end`).
    pub(crate) fn dropped(self) {
        let config = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".claude")));
        // As Claude Code names it: from the folder's real path (`/tmp` is `/private/tmp`).
        let real = std::fs::canonicalize(&self.folder).unwrap_or_else(|_| self.folder.clone());
        let _ = std::fs::remove_dir_all(&self.folder);
        // A test run starts no Claude: nothing of the user's is touched.
        let claudes = self.runner.spec().asked.is_none() && std::env::var_os("OTTOSPACE_E2E").is_none();
        let Some(config) = config.filter(|_| claudes) else { return };
        let project = config.join("projects").join(ottospace_sessions::claude::slug(&real));
        let _ = std::fs::remove_file(project.join(format!("{}.jsonl", self.session)));
        let _ = std::fs::remove_dir(project);
    }

    /// Filed as a done task titled `title`: what the user said.
    pub(crate) fn filed(self, title: &str) -> Action {
        let folder = self.folder.to_string_lossy().into_owned();
        Action::DispatcherJob { runner: self.runner, title: title.to_string(), session: self.session, folder }
    }
}

/// The dispatcher's `argv` told `input`: its answer, and its job when it ran a tool (the folder
/// kept; else removed). With no folder to keep it in, `one_shot_answer`'s, no job.
pub(crate) fn dispatcher_answer(
    argv: ottospace_agents::Argv,
    input: &str,
    name: &str,
) -> Result<(String, Option<Job>), String> {
    let Some(job) = Job::new(RunnerId::Claude) else {
        return one_shot_answer(argv, input, name).map(|answer| (answer, None));
    };
    let argv = ottospace_agents::translate::kept(argv, &job.session);
    let streamed = in_folder(&argv, name, &job.folder)
        .and_then(|command| answer_up_to(command, input, STREAM_MAX))
        .and_then(|out| ottospace_agents::translate::streamed(&out));
    match streamed {
        Ok((answer, true)) => Ok((answer, Some(job))),
        other => {
            job.dropped();
            other.map(|(answer, _)| (answer, None))
        }
    }
}

/// A test run's stand-in answer: a dispatcher job's when it streams one that ran a tool, else as
/// it is.
pub(crate) fn stand_in_answer(command: Command, input: &str) -> Result<(String, Option<Job>), String> {
    let out = answer_up_to(command, input, STREAM_MAX)?;
    Ok(match ottospace_agents::translate::streamed(&out) {
        Ok((answer, true)) => (answer, Job::new(RunnerId::Claude)),
        Ok((answer, false)) => (answer, None),
        Err(_) => (out, None),
    })
}

/// `argv` (a `claude -p`: the briefer's with no tools, the dispatcher's under the user's rules),
/// told `input`: its raw answer. Waits: off the main thread. Also the summarizer's (`task_names`).
pub(crate) fn one_shot_answer(argv: ottospace_agents::Argv, input: &str, name: &str) -> Result<String, String> {
    // From an empty folder of its own, new each call and removed after: no call finds what an
    // earlier one wrote.
    let empty = Fresh::new(name)?;
    answer(in_folder(&argv, name, &empty.0)?, input)
}

/// `argv` as an agent runs, from `folder`, never a pane's: the user's login shell finds `claude`,
/// the arguments positional; no repository's `.claude` (its hooks) or `CLAUDE.md` loads.
pub(crate) fn in_folder(
    argv: &ottospace_agents::Argv,
    name: &str,
    folder: &std::path::Path,
) -> Result<Command, String> {
    let (script, args, path) = crate::talk::shell_run(argv.program, &argv.args, None)?;
    let mut command = Command::new(crate::terminal::login_shell());
    command.args(["-lic", script, name]).args(&args).envs(path).current_dir(folder);
    Ok(command)
}

/// A private folder of one call (`<tmp>/<name>-<pid>-<n>`, 0700), removed when dropped.
pub(crate) struct Fresh(pub(crate) std::path::PathBuf);

impl Fresh {
    pub(crate) fn new(name: &str) -> Result<Self, String> {
        use std::os::unix::fs::DirBuilderExt;
        static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{name}-{}-{n}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|why| format!("{name}'s folder: {why}"))?;
        Ok(Fresh(dir))
    }
}

impl Drop for Fresh {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The badge's colour and word.
fn badge(risk: Risk) -> (theme::Token, &'static str) {
    match risk {
        Risk::Read => (theme::DONE, "reads"),
        Risk::Change => (theme::WARNING, "changes"),
        Risk::Delete => (theme::ERROR, "deletes"),
    }
}

impl Workspace {
    /// Words kept at `pane`'s shell prompt: to the card, asking first if the user never said `yes` to its runner.
    pub(crate) fn dictate_card_open(
        &mut self,
        pane: PaneId,
        words: String,
        yes: Option<RunnerId>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let words = ottospace_core::spoken::one_line(&words);
        cx.spawn_in(window, async move |this, cx| {
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(Action::DictateCard { pane, words, yes }, Origin::System, window, cx);
            });
        })
        .detach();
    }

    /// `Effect::Translate`: the words to the translator `by`, off the main thread; its answer to the card.
    pub(crate) fn dictate_translate(
        &mut self,
        pane: PaneId,
        card: u64,
        words: String,
        by: OneShot,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let terminal = self.terminals.get(&pane);
        let folder = terminal.and_then(|terminal| terminal.cwd()).unwrap_or_else(|| "~".into());
        let shell = std::env::var("SHELL").ok();
        let shell = shell.as_deref().and_then(|shell| shell.rsplit('/').next()).unwrap_or("sh").to_string();
        let mode = self.model.dispatcher_mode().flag();
        cx.spawn_in(window, async move |this, cx| {
            let said = words.clone();
            let answer =
                cx.background_executor().spawn(async move { translate(&words, &folder, &shell, &by, mode) }).await;
            let (answer, job) = match answer {
                Ok((answer, job)) => (Ok(answer), job),
                Err(why) => (Err(why), None),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                // Words holding a pass are kept nowhere: neither title nor session.
                match job {
                    Some(job) if crate::pass::hide(&said) != said => job.dropped(),
                    Some(job) => drop(this.dispatch(job.filed(&said), Origin::System, window, cx)),
                    None => {}
                }
                this.dispatch(Action::DictateTranslated { pane, card, answer }, Origin::System, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `Effect::SaveTranslate`: the user's answer about `runner` kept as `dictation.translate`, the rest of
    /// `dictation` as it is.
    pub(crate) fn dictate_save_translate(&mut self, on: bool, runner: RunnerId) {
        if let Err(why) = config::save_dictation_translate(on, runner) {
            self.broke(format!("{}{why}", Self::NOT_WRITTEN));
        }
    }

    /// A key for the card's terminal while it has the keyboard (no overlay, no dictation on):
    /// ↵ and Esc are the card's (true: they go no further); any other key drops it and goes on.
    pub(crate) fn dictate_card_key(&mut self, key: &str, plain: bool, window: &Window, cx: &mut Context<Self>) -> bool {
        let card = self.model.dictate_card.as_ref().map(|card| card.pane);
        if card.is_none() || card != self.model.keyboard_terminal() || self.model.dictation.is_some() {
            return false;
        }
        match key {
            "enter" | "escape" if plain => {
                self.dispatch(Action::DictateCardKey { enter: key == "enter" }, self.input, window, cx);
                true
            }
            _ => {
                self.dispatch(Action::DictateCardDrop, self.input, window, cx);
                false
            }
        }
    }

    /// `Effect::TypeCommand`: into `pane` only while its shell is still in front (a program
    /// started meanwhile would take it as its input).
    pub(crate) fn dictate_type_command(&mut self, pane: PaneId, text: &str) {
        let at_prompt =
            self.terminals.get(&pane).is_some_and(|terminal| terminal.is_shell && terminal.front_pid().is_none());
        match at_prompt {
            true => self.dictate_paste(pane, text),
            false => self.error = Some("not typed: the shell is no longer at its prompt".into()),
        }
    }

    /// The card floating over `pane`'s foot: what was heard, the command and why, its badge, the
    /// keys. Its words and command are drawn, never in the state.
    pub(crate) fn dictate_card_view(&self, pane: PaneId) -> Option<Stateful<Div>> {
        let card: &Card = self.model.dictate_card.as_ref().filter(|card| card.pane == pane)?;
        let muted = |text: String| div().text_xs().text_color(rgb(theme::MUTED)).child(text);
        let keys = |text: &'static str| div().text_xs().text_color(rgb(theme::MUTED)).child(text);
        let heard = muted(format!("“{}”", card.words));
        let body = match &card.stage {
            Stage::Ask(_) => div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().text_color(rgb(theme::TEXT)).child("Turn spoken requests into commands?"))
                .child(muted(self.model.dispatcher(true).map_or_else(
                    |why| why,
                    |by| {
                        let who = by.runner.spec().display;
                        let held = match threaded(&by) {
                            true => "It may run commands that read your files, in a sandbox: no network, nothing \
                                     written outside a folder of its own, what would need your approval refused."
                                .to_string(),
                            false => format!(
                                "It runs under your own {who} settings: what they allow it may run, what they \
                                 would ask about is refused."
                            ),
                        };
                        format!(
                            "Your words, this folder's path and your shell go to {who} ({}). {held} Its command \
                             runs only when you press ↵ at the prompt.",
                            by.model
                        )
                    },
                )))
                .child(keys("↵ yes · esc type as said")),
            Stage::Translating => div().flex().flex_col().gap_1().child(heard).child(keys("Translating… · esc")),
            Stage::Proposed(proposal) | Stage::Confirm(proposal) => {
                let Proposal { command, why, risk } = proposal;
                let (colour, word) = badge(*risk);
                let pill = div().flex_none().px_1p5().rounded_sm().text_xs().text_color(rgb(colour)).child(word);
                let pill = pill.border_1().border_color(rgb(colour));
                let line = div().flex().items_center().gap_2().child(pill).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(crate::terminal::font_family())
                        .text_sm()
                        .child(command.clone()),
                );
                let hint = match (&card.stage, risk) {
                    (Stage::Confirm(_), _) => "↵ again to insert it · esc drop",
                    (_, Risk::Delete) => "↵ insert (asks again) · esc drop",
                    _ => "↵ insert · esc drop",
                };
                div().flex().flex_col().gap_1().child(heard).child(line).child(muted(why.clone())).child(keys(hint))
            }
            Stage::Failed(why) => div()
                .flex()
                .flex_col()
                .gap_1()
                .child(heard)
                .child(div().text_xs().text_color(rgb(theme::ERROR)).child(why.clone()))
                .child(keys("↵ type as said · esc drop")),
        };
        let float = div().id("dictate-card").absolute().left_3().right_3().bottom_3().p_3().rounded_md();
        let float = float.occlude().bg(rgb(theme::RAISED)).border_1().border_color(rgb(theme::BORDER_STRONG));
        Some(float.child(mark(&self.marks, Mark::DictateCard)).child(body))
    }
}
