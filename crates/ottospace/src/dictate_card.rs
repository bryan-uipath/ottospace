//! Dictation's command card (`ottospace_core::dictation::Card`): words kept at a shell prompt go
//! to the translator, once the user said they may, and come back as one command to insert with ↵
//! (a red one on a second ↵) or drop with Esc. Never run: inserted at the prompt, as typed. The
//! translator is `claude -p` with no tools (`ottospace_agents::translate`); in a test run, the
//! stand-in `OTTOSPACE_TRANSLATE` names, or none.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use gpui::{Context, Div, Stateful, Window, div, prelude::*, rgb};
use ottospace_core::dictation::{Card, Proposal, Risk, Stage};
use ottospace_core::model::PaneId;
use ottospace_core::{Action, Origin, theme};

use crate::{Mark, Workspace, config, mark};

/// The translator gets this long to answer.
const TIMEOUT: Duration = Duration::from_secs(30);
/// What is read of its answer.
const ANSWER_MAX: u64 = 16 * 1024;

/// Runs `command` with `input` on its stdin, its answer back within `TIMEOUT`.
fn answer(mut command: Command, input: &str) -> Result<String, String> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|why| format!("the translator did not start: {why}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes());
    }
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err("the translator failed".into()),
            Ok(None) if started.elapsed() > TIMEOUT => {
                let _ = child.kill();
                return Err("the translator took too long".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(why) => return Err(format!("the translator: {why}")),
        }
    }
    let mut out = String::new();
    child.stdout.take().map(|stdout| stdout.take(ANSWER_MAX).read_to_string(&mut out));
    Ok(out)
}

/// `words` said in `folder` at `shell`'s prompt, to the translator: its raw answer. Waits: off the
/// main thread.
fn translate(words: &str, folder: &str, shell: &str) -> Result<String, String> {
    let input = ottospace_agents::translate::input(words, folder, shell);
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        let stand_in = std::env::var("OTTOSPACE_TRANSLATE").map_err(|_| "no translator in a test run")?;
        return answer(Command::new(stand_in), &input);
    }
    let settings = config::live().dictation.clone().unwrap_or_default();
    let argv = ottospace_agents::translate::claude(settings.model()).ok_or("dictation.translate_model is no model")?;
    let (script, args, path) = crate::talk::shell_run(argv.program, &argv.args, None)?;
    // As an agent runs: the user's login shell finds `claude`; the arguments are positional.
    let mut command = Command::new(crate::terminal::login_shell());
    command.args(["-lic", script, "ottospace-translate"]).args(&args).envs(path);
    if std::path::Path::new(folder).is_dir() {
        command.current_dir(folder);
    }
    answer(command, &input)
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
    pub(crate) fn dictate_translate(&mut self, pane: PaneId, words: String, window: &Window, cx: &mut Context<Self>) {
        let terminal = self.terminals.get(&pane);
        let folder = terminal.and_then(|terminal| terminal.cwd()).unwrap_or_else(|| "~".into());
        let shell = std::env::var("SHELL").ok();
        let shell = shell.as_deref().and_then(|shell| shell.rsplit('/').next()).unwrap_or("sh").to_string();
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx.background_executor().spawn(async move { translate(&words, &folder, &shell) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(Action::DictateTranslated { pane, answer }, Origin::System, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `Effect::SaveTranslate`: the user's answer kept as `dictation.translate`, the rest of
    /// `dictation` as it is.
    pub(crate) fn dictate_save_translate(&mut self, on: bool) {
        let now = config::live().dictation.clone().unwrap_or_default();
        let mut keys = serde_json::Map::new();
        keys.insert("translate".into(), on.into());
        if let Some(runner) = now.translate_runner {
            keys.insert("translate_runner".into(), runner.into());
        }
        if let Some(model) = now.translate_model {
            keys.insert("translate_model".into(), model.into());
        }
        if let Err(why) = config::save_value("dictation", &serde_json::Value::Object(keys)) {
            self.broke(format!("{}{why}", Self::NOT_WRITTEN));
        }
    }

    /// The card over the focused terminal takes ↵ and Esc (true): nothing reaches the shell.
    pub(crate) fn dictate_card_key(&mut self, enter: bool, window: &Window, cx: &mut Context<Self>) -> bool {
        let here = self.model.dictate_card.as_ref().is_some_and(|card| self.model.focused == Some(card.pane));
        if here {
            self.dispatch(Action::DictateCardKey { enter }, self.input, window, cx);
        }
        here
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
                    "Your words, this folder's path and your shell go to Claude Code ({}), with no tools. \
                     Nothing runs until you press ↵ at the prompt.",
                    config::live().dictation.clone().unwrap_or_default().model()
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
