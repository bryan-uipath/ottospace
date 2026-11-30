//! Dictation in the shell (`ottospace_core::dictation`): Right Option's changes and Esc become
//! actions; the mic's open and close are carried out. The decisions are the core's. In a test run
//! the words are a fixture (`OTTOSPACE_DICTATE_FIXTURE`, read only under `OTTOSPACE_E2E`),
//! replayed as heard; a test run never opens the mic. Outside one there is no mic yet: a start
//! ends at once, and the status bar says so.

use std::collections::VecDeque;
use std::time::Duration;

use gpui::{Context, Window};
use ottospace_core::dictation::{Ended, Press};
use ottospace_core::{Action, Effect, Origin};
use ottospace_mac::right_option::Change;
use serde::Deserialize;

use crate::Workspace;

/// What the shell says when a start finds no words to hear: a test run names no fixture.
const NO_FIXTURE: &str = "no microphone in a test run";
/// Outside a test run, until the mic comes in its own slice.
const NO_MIC: &str = "dictation hears nothing yet: the microphone comes next";

/// A fixture line, heard `after_ms` after the one before it (or the mic's open):
/// `{"after_ms":200,"settled":"fix the","volatile":"bug"}`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Said {
    #[serde(default)]
    after_ms: u64,
    #[serde(default)]
    settled: String,
    #[serde(default)]
    volatile: String,
}

/// The fixture being replayed for dictation `id`.
pub(crate) struct Feed {
    id: String,
    lines: VecDeque<Said>,
}

/// `OTTOSPACE_DICTATE_FIXTURE`, in a test run only.
fn fixture() -> Option<Result<VecDeque<Said>, String>> {
    let path =
        std::env::var("OTTOSPACE_DICTATE_FIXTURE").ok().filter(|_| std::env::var_os("OTTOSPACE_E2E").is_some())?;
    let read = std::fs::read_to_string(&path).map_err(|why| format!("the dictation fixture: {why}"));
    Some(read.and_then(|text| {
        let lines = text.lines().filter(|line| !line.trim().is_empty());
        lines.map(|line| serde_json::from_str(line).map_err(|why| format!("the dictation fixture: {why}"))).collect()
    }))
}

/// A dictation's id: its start time and a count, so two in one millisecond differ.
fn new_id(at: u64) -> String {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!("d{at}-{}", COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

impl Workspace {
    /// Right Option alone, down or up: the user's own key (heard only in ottospace's windows), or
    /// a test run's `option_key` standing for it.
    pub(crate) fn dictate_key(&mut self, down: bool, at: u64, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::DictateKey { down, id: new_id(at), at }, Origin::User, window, cx);
    }

    /// Right Option's presses, in the order they came: a chord (⌥B, ⌘⌥R) ends a held one,
    /// keeping nothing; its key has gone on as pressed.
    pub(crate) fn dictate_presses(&mut self, presses: Vec<Change>, window: &Window, cx: &mut Context<Self>) {
        for press in presses {
            match press {
                Change::Down { at } => self.dictate_key(true, at, window, cx),
                Change::Up { at } => self.dictate_key(false, at, window, cx),
                Change::Chord
                    if matches!(self.model.dictation.as_ref().map(|on| on.press), Some(Press::Held { .. })) =>
                {
                    self.dispatch(Action::DictateCancel, Origin::User, window, cx);
                }
                Change::Chord => {}
            }
        }
    }

    /// Esc while dictating, also while it closes: drops the words (true), and the key goes no further.
    pub(crate) fn dictate_escape(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.model.dictation.is_none() {
            return false;
        }
        self.dispatch(Action::DictateCancel, self.input, window, cx);
        true
    }

    /// ottospace's window lost the keyboard: one listening stops, its words kept.
    pub(crate) fn dictate_focus_lost(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(on) = self.model.dictation.as_ref().filter(|on| on.press != Press::Closing) else { return };
        let ended = Action::DictateEnded { id: on.id.clone(), why: Ended::FocusLost };
        self.dispatch(ended, Origin::System, window, cx);
    }

    /// Carries out the mic's open or close.
    pub(crate) fn dictate_effect(&mut self, effect: &Effect, window: &Window, cx: &mut Context<Self>) {
        match effect {
            Effect::MicOpen { id } => match fixture() {
                Some(Ok(lines)) => {
                    self.dictate_feed = Some(Feed { id: id.clone(), lines });
                    self.dictate_replay(id.clone(), window, cx);
                }
                failed => {
                    let why = match failed {
                        Some(Err(why)) => why,
                        _ if std::env::var_os("OTTOSPACE_E2E").is_some() => NO_FIXTURE.into(),
                        _ => NO_MIC.into(),
                    };
                    self.error = Some(why);
                    // Its `MicClose` brings the close.
                    self.dictate_later(Action::DictateEnded { id: id.clone(), why: Ended::Failed }, window, cx);
                }
            },
            // The last words come at once, then the close.
            Effect::MicClose { id } => {
                let feed = self.dictate_feed.take_if(|feed| feed.id == *id);
                for said in feed.into_iter().flat_map(|feed| feed.lines) {
                    let heard = Action::DictateHeard { id: id.clone(), settled: said.settled, volatile: said.volatile };
                    self.dictate_later(heard, window, cx);
                }
                self.dictate_later(Action::DictateClosed { id: id.clone() }, window, cx);
            }
            _ => {}
        }
    }

    /// `action` as the shell's, after the effects of this step: never inside a dispatch.
    fn dictate_later(&mut self, action: Action, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(action, Origin::System, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The fixture's lines of `id`, each at its time, while its feed is the one on.
    fn dictate_replay(&mut self, id: String, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let wait = this.update(cx, |this, _| {
                    let feed = this.dictate_feed.as_ref().filter(|feed| feed.id == id)?;
                    feed.lines.front().map(|said| said.after_ms)
                });
                let Ok(Some(ms)) = wait else { return };
                cx.background_executor().timer(Duration::from_millis(ms)).await;
                let heard = this.update_in(cx, |this, window, cx| {
                    let feed = this.dictate_feed.as_mut().filter(|feed| feed.id == id)?;
                    let said = feed.lines.pop_front()?;
                    let heard = Action::DictateHeard { id: id.clone(), settled: said.settled, volatile: said.volatile };
                    this.dispatch(heard, Origin::System, window, cx);
                    cx.notify();
                    Some(())
                });
                if !matches!(heard, Ok(Some(()))) {
                    return;
                }
            }
        })
        .detach();
    }
}
