//! Dictation's command card (`ottospace_core::dictation::Card`): words kept at a shell prompt go
//! to the translator, once the user said they may, and come back as one command to insert with ↵
//! (a red one on a second ↵) or drop with Esc. Never run: inserted at the prompt, as typed. The
//! translator is the dispatcher's `claude -p`, under the user's permission rules
//! (`ottospace_agents::translate`); in a test run, the stand-in `OTTOSPACE_TRANSLATE` names, or none.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use gpui::{Context, Div, Stateful, Window, div, prelude::*, rgb};
use ottospace_core::agents::OneShot;
use ottospace_core::dictation::{Card, Proposal, Risk, Stage};
use ottospace_core::model::PaneId;
use ottospace_core::{Action, Origin, theme};

use crate::{Mark, Workspace, config, mark};

/// The translator gets this long to answer.
const TIMEOUT: Duration = Duration::from_secs(30);
/// What is read of its answer.
const ANSWER_MAX: u64 = 16 * 1024;

/// Runs `command` with `input` on its stdin, its answer back within `TIMEOUT`, one deadline for
/// all of it. In a process group of its own: past the deadline the group goes, the shell, the
/// CLI and anything they started.
pub(crate) fn answer(mut command: Command, input: &str) -> Result<String, String> {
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
        let _ = stdout.map(|stdout| stdout.take(ANSWER_MAX).read_to_string(&mut out));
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
    by: Result<OneShot, String>,
    mode: Option<&str>,
) -> Result<String, String> {
    let by = by?;
    let input = ottospace_agents::translate::input(words, folder, shell);
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        let stand_in = std::env::var("OTTOSPACE_TRANSLATE").map_err(|_| "no translator in a test run")?;
        return answer(crate::task_names::stand_in_for(stand_in, &by), &input);
    }
    let argv = ottospace_agents::translate::claude(&by.model, mode).ok_or("the dispatcher's model is no model")?;
    // The pane's folder goes as a fact in the input.
    one_shot_answer(argv, &input, "ottospace-translate")
}

/// `argv` (a `claude -p`: the briefer's with no tools, the dispatcher's under the user's rules),
/// told `input`: its raw answer. Waits: off the main thread. Also the summarizer's (`task_names`).
pub(crate) fn one_shot_answer(argv: ottospace_agents::Argv, input: &str, name: &str) -> Result<String, String> {
    let (script, args, path) = crate::talk::shell_run(argv.program, &argv.args, None)?;
    // As an agent runs: the user's login shell finds `claude`; the arguments are positional. From
    // an empty folder of its own, new each call and removed after, never a pane's: no repository's
    // `.claude` (its hooks) or `CLAUDE.md` loads, and no call finds what an earlier one wrote.
    let empty = Fresh::new(name)?;
    let mut command = Command::new(crate::terminal::login_shell());
    command.args(["-lic", script, name]).args(&args).envs(path).current_dir(&empty.0);
    answer(command, input)
}

/// A private folder of one call (`<tmp>/<name>-<pid>-<n>`, 0700), removed when dropped.
struct Fresh(std::path::PathBuf);

impl Fresh {
    fn new(name: &str) -> Result<Self, String> {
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
fn badge(risk: Risk) -> (u32, &'static str) {
    match risk {
        Risk::Read => (theme::PICK, "reads"),
        Risk::Change => (theme::SNEAK, "changes"),
        Risk::Delete => (theme::ERROR, "deletes"),
    }
}

impl Workspace {
    /// Words kept at `pane`'s shell prompt: to the card, asking first if the user never said.
    pub(crate) fn dictate_card_open(
        &mut self,
        pane: PaneId,
        words: String,
        ask: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let words = ottospace_core::spoken::one_line(&words);
        cx.spawn_in(window, async move |this, cx| {
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(Action::DictateCard { pane, words, ask }, Origin::System, window, cx);
            });
        })
        .detach();
    }

    /// `Effect::Translate`: the words to the translator, off the main thread; its answer to the card.
    pub(crate) fn dictate_translate(
        &mut self,
        pane: PaneId,
        card: u64,
        words: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let terminal = self.terminals.get(&pane);
        let folder = terminal.and_then(|terminal| terminal.cwd()).unwrap_or_else(|| "~".into());
        let shell = std::env::var("SHELL").ok();
        let shell = shell.as_deref().and_then(|shell| shell.rsplit('/').next()).unwrap_or("sh").to_string();
        let (by, mode) = (self.model.dispatcher(true), self.model.dispatcher_mode().flag());
        cx.spawn_in(window, async move |this, cx| {
            let answer =
                cx.background_executor().spawn(async move { translate(&words, &folder, &shell, by, mode) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(Action::DictateTranslated { pane, card, answer }, Origin::System, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `Effect::SaveTranslate`: the user's answer kept as `dictation.translate`, the rest of
    /// `dictation` as it is.
    pub(crate) fn dictate_save_translate(&mut self, on: bool) {
        if let Err(why) = config::save_dictation_translate(on) {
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
            Stage::Ask => div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().text_color(rgb(theme::TEXT)).child("Turn spoken requests into commands?"))
                .child(muted(format!(
                    "Your words, this folder's path and your shell go to Claude Code ({}), under your own \
                     Claude Code settings: what they allow it may run, what they would ask about is \
                     refused. Its command runs only when you press ↵ at the prompt.",
                    self.model.dispatcher(true).map_or_else(|why| why, |by| by.model)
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
