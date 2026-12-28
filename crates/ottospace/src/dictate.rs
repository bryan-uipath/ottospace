//! Dictation in the shell (`ottospace_core::dictation`): Right Option's changes and Esc become
//! actions; the mic's open and close are carried out. The decisions are the core's. In a test run
//! the words are a fixture (`OTTOSPACE_DICTATE_FIXTURE`, read only under `OTTOSPACE_E2E`),
//! replayed as heard; a test run never opens the mic. Outside one, the mic and Apple's
//! recogniser (`dictate_live.rs`).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use std::collections::BTreeMap;

use gpui::{Context, Div, MouseButton, Stateful, Window, div, prelude::*, px};
use ottospace_core::chat_page;
use ottospace_core::dictation::{self, Ended, On, Press, Route, Runs, Target};
use ottospace_core::model::PaneId;
use ottospace_core::{Action, Effect, Origin, theme};
use ottospace_mac::right_option::Change;
use serde::Deserialize;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::dictate_live::{self, Closing, LiveMic};
use crate::dictate_media::Paused;
use crate::ear::Ear;
use crate::listen_meter::{self, Meter};
use crate::look::rgb;
use crate::{Mark, Workspace, mark, ui};

/// What the shell says when a start finds no words to hear: a test run names no fixture.
const NO_FIXTURE: &str = "no microphone in a test run";
/// Hands-free, no sound this long: it stops, the words kept.
const SILENCE: Duration = Duration::from_secs(8);
/// Stopped, the recogniser's last word this late: closed anyway, the words heard kept.
const CLOSE_WAIT: Duration = Duration::from_secs(3);
/// Stopped while the mic still opens, this long: closed anyway, saying so.
const OPEN_WAIT: Duration = Duration::from_secs(5);

/// The real mic of a dictation, from its open to the recogniser's last word.
pub(crate) enum Sound {
    /// Being opened, off the main thread; its flag set when it closes meanwhile (the key let go).
    Starting(String, Arc<AtomicBool>),
    Open(LiveMic),
    Closing(Closing),
}

/// Where dictation is drawn: a box, or a terminal's or editor's pane.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Spot {
    Compose,
    Reply,
    Pane(PaneId),
}

impl Spot {
    fn holds(self, target: &Target) -> bool {
        match (self, target) {
            (Spot::Compose, Target::Compose) | (Spot::Reply, Target::Reply(_)) => true,
            (Spot::Pane(pane), Target::Terminal(into) | Target::Editor(into)) => pane == *into,
            _ => false,
        }
    }
}

/// What the strip shows of the real mic: since when, its level, the last sound. Draw-only.
pub(crate) struct Ears {
    since: Instant,
    meter: Meter,
    sound: Instant,
}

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
    /// As the real mic's (`LiveMic`).
    _paused: Option<Paused>,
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

/// A control's tooltip.
fn tip(text: &'static str) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView {
    move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(text.into())))
}

/// A dictation's id: its start time and a count, so two in one millisecond differ.
fn new_id(at: u64) -> String {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!("d{at}-{}", COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

impl Workspace {
    /// Right Option alone, down or up: the user's own key (heard only in ottospace's windows), or
    /// a test run's `option_key` standing for it.
    pub(crate) fn dictate_key(&mut self, down: bool, at: u64, shift: bool, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::DictateKey { down, id: new_id(at), at, shift }, Origin::User, window, cx);
    }

    /// ⌘⌘: Ask listens, or stops and asks (`Action::SayToggle`). The user's own key.
    pub(crate) fn dictate_say(&mut self, at: u64, window: &Window, cx: &mut Context<Self>) {
        let state = |this: &Self| this.model.dictation.as_ref().map(|on| (on.id.clone(), on.press));
        let (was, unseen) = (state(self), !self.ask_seen());
        self.dispatch(Action::SayToggle { id: new_id(at), at, unseen }, Origin::User, window, cx);
        // What the press did, for a card that never came up.
        let did = match (was, state(self)) {
            (None, Some(_)) => "opened",
            (was, now) if was != now => "stopped",
            _ => "nothing",
        };
        crate::event_log::event("say_pressed", serde_json::json!({ "did": did, "unseen": unseen }));
    }

    /// Right Option's presses, in the order they came: a chord (⌥B, ⌘⌥R) ends a held one,
    /// keeping nothing; its key has gone on as pressed.
    pub(crate) fn dictate_presses(&mut self, presses: Vec<Change>, window: &Window, cx: &mut Context<Self>) {
        // The overview has the keys: no terminal under it is dictated into.
        if self.model.zoom.is_some() {
            return;
        }
        for press in presses {
            match press {
                Change::Down { at, shift } => self.dictate_key(true, at, shift, window, cx),
                Change::Up { at } => self.dictate_key(false, at, false, window, cx),
                Change::Chord
                    if matches!(self.model.dictation.as_ref().map(|on| on.press), Some(Press::Held { .. })) =>
                {
                    let end = self.model.dictate_chord(crate::now_ms());
                    self.dispatch(end, Origin::User, window, cx);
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
        // Ended while it closed (a client's Esc is refused): nothing waits for the recogniser's last word.
        if self.model.dictation.is_none() {
            self.dictate_sound.take_if(|sound| matches!(sound, Sound::Closing(_)));
            self.dictate_ears = None;
        }
        true
    }

    /// ↵ while hands-free (true): keeps the words, as ✓ does; while they close, nothing. Held, ↵ is
    /// a chord's key and goes on.
    pub(crate) fn dictate_enter(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        match self.model.dictation.as_ref().map(|on| on.press) {
            Some(Press::HandsFree) => self.dictate_toggle(window, cx),
            Some(Press::Closing) => {}
            _ => return false,
        }
        true
    }

    /// ottospace's window lost the keyboard: one listening stops, its words kept. Not Ask's: ⌘⌘
    /// listens over any app.
    pub(crate) fn dictate_focus_lost(&mut self, window: &Window, cx: &mut Context<Self>) {
        let listening = |on: &&On| on.press != Press::Closing && on.target != Target::Ask;
        let Some(on) = self.model.dictation.as_ref().filter(listening) else { return };
        let ended = Action::DictateEnded { id: on.id.clone(), why: Ended::FocusLost };
        self.dispatch(ended, Origin::System, window, cx);
    }

    /// Carries out the mic's open or close.
    pub(crate) fn dictate_effect(&mut self, effect: &Effect, window: &Window, cx: &mut Context<Self>) {
        match effect {
            Effect::MicOpen { id } => match fixture() {
                Some(Ok(lines)) => {
                    self.dictate_feed = Some(Feed { id: id.clone(), lines, _paused: Paused::start() });
                    self.dictate_replay(id.clone(), window, cx);
                }
                None if std::env::var_os("OTTOSPACE_E2E").is_none() => self.dictate_open(id.clone(), window, cx),
                failed => {
                    self.error = Some(failed.and_then(Result::err).unwrap_or_else(|| NO_FIXTURE.into()));
                    // Its `MicClose` brings the close.
                    self.dictate_later(Action::DictateEnded { id: id.clone(), why: Ended::Failed }, window, cx);
                }
            },
            Effect::DictateType { pane, words, as_said } => self.dictate_type(*pane, words, *as_said, window, cx),
            Effect::MicClose { id } => {
                // A fixture's last words come at once, then the close.
                if let Some(feed) = self.dictate_feed.take_if(|feed| feed.id == *id) {
                    for said in feed.lines {
                        let (settled, volatile) = (said.settled, said.volatile);
                        self.dictate_later(Action::DictateHeard { id: id.clone(), settled, volatile }, window, cx);
                    }
                }
                // Nothing kept (a cancel): closed at once, not after a model's load.
                let dropped = self.model.dictation.as_ref().is_some_and(|on| on.id == *id && !on.keep);
                // Still opening: nothing heard from now is kept, and its end closes it (`dictate_opened`).
                if let Some(Sound::Starting(starting, stop)) = &self.dictate_sound
                    && starting == id
                {
                    stop.store(true, Ordering::Relaxed);
                    if !dropped {
                        self.dictate_open_late(id.clone(), window, cx);
                        return;
                    }
                }
                match self.dictate_sound.take() {
                    Some(Sound::Open(live)) if live.id == *id && dropped => {
                        drop(live.close(false, cx));
                        self.dictate_ears = None;
                        self.dictate_later(Action::DictateClosed { id: id.clone() }, window, cx);
                    }
                    Some(Sound::Starting(starting, _)) if starting == *id => {
                        self.dictate_later(Action::DictateClosed { id: id.clone() }, window, cx);
                    }
                    // The recogniser's last words, then the close (`dictate_take`).
                    Some(Sound::Open(live)) if live.id == *id => self.dictate_closing(live, window, cx),
                    other => {
                        self.dictate_sound = other;
                        self.dictate_later(Action::DictateClosed { id: id.clone() }, window, cx);
                    }
                }
            }
            _ => {}
        }
    }

    /// Kept words into terminal `pane`: a shell's command line, or prose to a program
    /// (`dictation::typed_for`). Only as a bracketed paste: without brackets a program may take
    /// letters as keys (Vim in Normal mode), so the words stay out and the status bar says so.
    fn dictate_type(&mut self, pane: PaneId, words: &str, as_said: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminals.get(&pane) else { return };
        // Its own shell in front: not an editor or a program the pane was started as.
        let runs = if terminal.at_shell() { Runs::Shell } else { Runs::Program };
        let config = crate::config::live();
        let dictation = config.dictation.as_ref();
        let translate = dictation.and_then(|dictation| dictation.translate);
        match dictation::route(words, runs, as_said, translate) {
            Route::Type => self.dictate_paste(pane, &dictation::typed_for(words, runs, as_said)),
            Route::Card => {
                let yes = dictation.and_then(|dictation| dictation.translate_for());
                self.dictate_card_open(pane, words.to_string(), yes, window, cx)
            }
        }
    }

    /// `text` into `pane` as a bracketed paste, never a ↵; a program that asked for none gets
    /// nothing, and the status bar says so.
    pub(crate) fn dictate_paste(&mut self, pane: PaneId, text: &str) {
        let Some(terminal) = self.terminals.get(&pane) else { return };
        // Checked once: brackets whatever the program says meanwhile.
        if terminal.bracketed() {
            terminal.write(ottospace_core::clip::paste_bytes(text, true));
        } else {
            self.error = Some("not typed: the program in this terminal takes no paste".into());
        }
    }

    /// Opens the mic for dictation `id`, off the main thread (the permission's question waits).
    fn dictate_open(&mut self, id: String, window: &Window, cx: &mut Context<Self>) {
        let stop = Arc::new(AtomicBool::new(false));
        self.dictate_sound = Some(Sound::Starting(id.clone(), stop.clone()));
        let ear = Ear::chosen(&self.model.features);
        // At once, also over a terminal: the first words are said as the key goes down. A chord
        // (Meta's ⌥B) cancels it, keeping nothing heard.
        cx.spawn_in(window, async move |this, cx| {
            let opening = id.clone();
            let opened = match ear {
                Ok(ear) => cx.background_executor().spawn(async move { LiveMic::open(opening, stop, ear) }).await,
                Err(why) => Err(why),
            };
            let _ = this.update_in(cx, |this, window, cx| this.dictate_opened(id, opened, window, cx));
        })
        .detach();
    }

    /// The mic for `id` opened, or why not. Kept only while its dictation still listens.
    fn dictate_opened(&mut self, id: String, opened: Result<LiveMic, String>, window: &Window, cx: &mut Context<Self>) {
        // Let go of already: closed, nothing waits for it.
        if !matches!(&self.dictate_sound, Some(Sound::Starting(starting, _)) if *starting == id) {
            if let Ok(live) = opened {
                drop(live.close(false, cx));
            }
            return;
        }
        let on = self.model.dictation.as_ref().filter(|on| on.id == id);
        let listening = on.is_some_and(|on| on.press != Press::Closing);
        self.dictate_sound = None;
        match opened {
            // The clock and the silence count from here: not the permission's question.
            Ok(live) if listening => {
                let now = Instant::now();
                self.dictate_ears = Some(Ears { since: now, meter: Meter::new(now), sound: now });
                self.dictate_sound = Some(Sound::Open(live));
            }
            // Closed while it opened: what it heard before, then the close.
            Ok(live) => self.dictate_closing(live, window, cx),
            Err(why) => {
                let failed = why != dictate_live::STOPPED;
                if failed {
                    self.error = Some(why);
                }
                self.dictate_ears = None;
                // Let go while it opened is no failure: nothing heard, and the close says so.
                if listening || failed {
                    let ended = Action::DictateEnded { id: id.clone(), why: Ended::Failed };
                    self.dispatch(ended, Origin::System, window, cx);
                }
                if !listening {
                    self.dispatch(Action::DictateClosed { id }, Origin::System, window, cx);
                }
            }
        }
        cx.notify();
    }

    /// Stopped while the mic opens: still opening after `OPEN_WAIT` (macOS's permission question),
    /// closed, nothing heard. Its open, if it ever ends, finds it let go of (`dictate_opened`).
    fn dictate_open_late(&mut self, id: String, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(OPEN_WAIT).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.dictate_sound.take_if(|sound| matches!(sound, Sound::Starting(s, _) if *s == id)).is_some() {
                    this.dispatch(Action::DictateClosed { id }, Origin::System, window, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Closes `live`; its words wait for the recogniser's last: at most `CLOSE_WAIT` after it is
    /// made (a cold model's load, at most `LOAD_WAIT`), and as long again as what it heard meanwhile.
    fn dictate_closing(&mut self, live: LiveMic, window: &Window, cx: &mut Context<Self>) {
        let closing = live.close(true, cx);
        let id = closing.id.clone();
        let making = closing.making.clone();
        self.dictate_sound = Some(Sound::Closing(closing));
        cx.spawn_in(window, async move |this, cx| {
            let until = Instant::now() + dictate_live::LOAD_WAIT;
            while making.on.load(Ordering::Relaxed) && Instant::now() < until {
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
            // A backlog fed after the close is decoded whole: its time too.
            cx.background_executor().timer(CLOSE_WAIT + making.backlog()).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Still waiting on that one: closed now, the words heard so far kept.
                if let Some(Sound::Closing(closing)) =
                    this.dictate_sound.take_if(|sound| matches!(sound, Sound::Closing(c) if c.id == id))
                {
                    this.dictate_ears = None;
                    for (settled, volatile) in closing.take().said {
                        let heard = Action::DictateHeard { id: id.clone(), settled, volatile };
                        this.dispatch(heard, Origin::System, window, cx);
                    }
                    this.dispatch(Action::DictateClosed { id }, Origin::System, window, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// What the mic and recogniser gave since the last look, on the loop's wake: the words to the
    /// core, the level to the strip, the end. Hands-free, `SILENCE` with no sound stops it.
    pub(crate) fn dictate_take(&mut self, window: &Window, cx: &mut Context<Self>) {
        // The box's page stopped, its red ring with it: the mic closes; what was said is kept.
        let unseen = self.model.dictation.as_ref().filter(|on| on.press != Press::Closing);
        if let Some(on) = unseen.filter(|on| on.target == Target::Compose && self.box_page_off()) {
            let ended = Action::DictateEnded { id: on.id.clone(), why: Ended::FocusLost };
            self.dispatch(ended, Origin::System, window, cx);
        }
        let (id, mut taken) = match &self.dictate_sound {
            Some(Sound::Open(live)) => (live.id.clone(), live.take()),
            Some(Sound::Closing(closing)) => (closing.id.clone(), closing.take()),
            _ => return,
        };
        let news = taken.level.is_some() || !taken.said.is_empty() || taken.failed.is_some() || taken.finished;
        let now = Instant::now();
        if let Some(ears) = &mut self.dictate_ears {
            if let Some(level) = taken.level {
                ears.meter.level(level, now);
                if level >= listen_meter::SOUND {
                    ears.sound = now;
                }
            }
            if !taken.said.is_empty() {
                ears.sound = now;
            }
        }
        for (settled, volatile) in taken.said {
            self.dispatch(Action::DictateHeard { id: id.clone(), settled, volatile }, Origin::System, window, cx);
        }
        let open = matches!(self.dictate_sound, Some(Sound::Open(_)));
        let quiet = self.dictate_ears.as_ref().is_some_and(|ears| now.saturating_duration_since(ears.sound) >= SILENCE);
        let hands_free = self.model.dictation.as_ref().is_some_and(|on| on.id == id && on.press == Press::HandsFree);
        // Failed while it closes (the helper died, a model that did not load): half an ask is not sent.
        if !open && let Some(why) = taken.failed.take() {
            self.error = Some(why);
            let failed = Action::DictateEnded { id: id.clone(), why: Ended::Failed };
            self.dispatch(failed, Origin::System, window, cx);
        }
        if taken.finished && !open {
            self.dictate_sound = None;
            self.dictate_ears = None;
            self.dispatch(Action::DictateClosed { id }, Origin::System, window, cx);
        } else if open && (taken.failed.is_some() || taken.finished) {
            self.error = Some(taken.failed.unwrap_or_else(|| "the recogniser stopped".into()));
            // Its one `Finished` came already: closed here, so the core's `MicClose` closes at once.
            if taken.finished
                && let Some(Sound::Open(live)) = self.dictate_sound.take()
            {
                drop(live.close(false, cx));
            }
            self.dispatch(Action::DictateEnded { id, why: Ended::Failed }, Origin::System, window, cx);
        } else if open && quiet && hands_free {
            self.dispatch(Action::DictateEnded { id, why: Ended::Silence }, Origin::System, window, cx);
        }
        if news {
            cx.notify();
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

    /// The dictation into `spot`, if on.
    fn dictating(&self, spot: Spot) -> Option<&On> {
        self.model.dictation.as_ref().filter(|on| spot.holds(&on.target))
    }

    /// The words heard into `spot`'s field, for its page to draw at the caret; none once dropped.
    pub(crate) fn dictate_said(&self, spot: Spot) -> Option<chat_page::Said> {
        let on = self.dictating(spot).filter(|on| on.keep)?;
        Some(chat_page::Said { settled: on.settled().into(), guess: on.volatile().into() })
    }

    /// The mic's state for `spot`: `Some(true)` while dictating into it, `Some(false)` while a press
    /// would start it there; `None`: no mic.
    pub(crate) fn dictate_mic_state(&self, spot: Spot) -> Option<bool> {
        let on = self.dictating(spot).is_some();
        let starts =
            self.model.dictation.is_none() && self.model.dictate_target().is_some_and(|target| spot.holds(&target));
        (on || starts).then_some(on)
    }

    /// The mic, ✓ and their sneak labels: start or keep.
    pub(crate) fn dictate_toggle(&mut self, window: &Window, cx: &mut Context<Self>) {
        let at = crate::now_ms();
        self.dispatch(Action::DictateToggle { id: new_id(at), at }, self.input, window, cx);
    }

    /// A sneak label on the mic, esc or ✓, as its click.
    pub(crate) fn click_dictate(&mut self, kind: &str, window: &Window, cx: &mut Context<Self>) -> bool {
        match kind {
            "dictate-mic" | "dictate-keep" => self.dictate_toggle(window, cx),
            "dictate-cancel" => drop(self.dispatch(Action::DictateCancel, self.input, window, cx)),
            _ => return false,
        }
        true
    }

    /// The box's or pane's red ring while its mic is open: over its border, so nothing moves.
    pub(crate) fn dictate_ring(&self, spot: Spot) -> Option<Div> {
        self.dictating(spot).filter(|on| on.press != Press::Closing).map(|_| {
            // The reply's field has no border or padding of its own: room round its text.
            let edge = px(match spot {
                Spot::Reply => -4.,
                Spot::Compose => -1.,
                Spot::Pane(_) => 0.,
            });
            let line = div().absolute().inset_0().rounded(px(crate::dialog::INNER_RADIUS)).border_2();
            // Noted outside its line: the ring's whole box.
            let ring = div().absolute().top(edge).left(edge).right(edge).bottom(edge);
            ring.child(line.border_color(rgb(theme::RECORDING))).child(mark(&self.marks, Mark::DictateRing))
        })
    }

    /// The real mic's time and level: the meter is what says it hears you. Bars, never moving on
    /// their own.
    pub(crate) fn dictate_ears_view(&self) -> Option<Div> {
        let (time, level) = self.dictate_meter()?;
        let time = div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(time);
        Some(div().flex_none().flex().items_center().gap_2().child(time).child(crate::listen::bars(level)))
    }

    /// The real mic's time (`0:03`) and level (0 to 1), as its meter shows them.
    pub(crate) fn dictate_meter(&self) -> Option<(String, f32)> {
        let ears = self.dictate_ears.as_ref()?;
        let now = Instant::now();
        let secs = now.saturating_duration_since(ears.since).as_secs();
        Some((format!("{}:{:02}", secs / 60, secs % 60), ears.meter.shown(now)))
    }

    /// ● Listening (Finishing), the meter, and the words heard, unsure ones dim and italic, the
    /// latest in view: the strip's and Ask's panel's.
    /// A cold model loading for `on`: the meter moves, the words come once it is in.
    pub(crate) fn dictate_loading(&self, on: &On) -> Option<&'static str> {
        match &self.dictate_sound {
            Some(Sound::Open(live)) if live.id == on.id => live.making.loading(),
            Some(Sound::Closing(closing)) if closing.id == on.id => closing.making.loading(),
            _ => None,
        }
    }

    /// The mic of `on` is not open yet.
    fn dictate_opening(&self, on: &On) -> bool {
        matches!(&self.dictate_sound, Some(Sound::Starting(id, _)) if *id == on.id)
    }

    pub(crate) fn dictate_listening_row(&self, on: &On, in_field: bool) -> Div {
        let closing = on.press == Press::Closing;
        let dot = div().flex_none().size(px(8.)).rounded_full().bg(rgb(theme::RECORDING));
        let label = div().flex_none().text_xs().text_color(rgb(theme::RECORDING));
        let state = on.press.says(self.dictate_opening(on));
        let label = label.child(match self.dictate_loading(on) {
            Some(model) => format!("{state} · loading {model}"),
            None => state.to_string(),
        });
        let ears = self.dictate_ears_view().filter(|_| !closing);
        let words = (!in_field).then(|| {
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .justify_end()
                .gap_1()
                .whitespace_nowrap()
                .text_sm()
                .child(div().flex_none().text_color(rgb(theme::TEXT)).child(on.settled().to_string()))
                .child(div().flex_none().italic().text_color(rgb(theme::MUTED)).child(on.volatile().to_string()))
        });
        let row = div().flex_1().min_w_0().flex().items_center().gap_2();
        row.child(dot).child(label).children(ears).children(words)
    }

    /// The live strip, in the box's bottom row: ● Listening, the words heard (unsure ones dim and
    /// italic, the latest in view), esc and ✓. Drawn, never put in the field, until kept.
    /// `in_field`: the page draws the words in its field, so the strip has none.
    pub(crate) fn dictate_strip(&self, spot: Spot, in_field: bool, cx: &mut Context<Self>) -> Option<Div> {
        let on = self.dictating(spot)?;
        let closing = on.press == Press::Closing;
        let press = |id: &'static str, kind: ui::Button, tip: &'static str| {
            ui::button(id, kind, ui::State::Rest).child(self.controls.mark(id)).tooltip(self::tip(tip)).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.click_dictate(id, window, cx);
                    cx.stop_propagation();
                }),
            )
        };
        let cancel = (!closing)
            .then(|| press("dictate-cancel", ui::Button::Ghost(ui::Face::Label("esc".into())), "Drop the words · esc"));
        let keep =
            (!closing).then(|| press("dictate-keep", ui::Button::Secondary("✓".into()), "Keep the words · Right ⌥"));
        let strip = div().relative().flex_1().min_w_0().h_full().flex().items_center().gap_2().px_2();
        Some(
            strip
                .child(mark(&self.marks, Mark::DictateStrip))
                .child(self.dictate_listening_row(on, in_field))
                .children(cancel)
                .children(keep),
        )
    }

    /// The chip floating over a terminal's or editor's foot while dictating into it: the strip, the
    /// words in neither until kept (what a shell is sent cannot be taken back).
    pub(crate) fn dictate_chip(&self, pane: PaneId, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let strip = self.dictate_strip(Spot::Pane(pane), false, cx)?;
        let chip = div().id("dictate-chip").absolute().left_3().right_3().bottom_3().h(px(36.)).flex().rounded_md();
        Some(chip.occlude().bg(rgb(theme::RAISED)).border_1().border_color(rgb(theme::BORDER_STRONG)).child(strip))
    }

    /// The status bar's `● Listening · new task`, while the mic is open: seen with the box out of sight.
    pub(crate) fn dictate_status(&self) -> Option<Div> {
        let line = div().relative().flex_none().text_color(rgb(theme::RECORDING));
        Some(line.child(mark(&self.marks, Mark::StatusDictation)).child(self.dictate_status_text()?))
    }

    /// The status bar's line as text, for its width too.
    pub(crate) fn dictate_status_text(&self) -> Option<String> {
        let on = self.model.dictation.as_ref().filter(|on| on.press != Press::Closing)?;
        let into = match on.target {
            Target::Compose => "new task",
            Target::Reply(_) => "reply",
            Target::Terminal(_) => "terminal",
            Target::Editor(_) => "editor",
            Target::Ask => "Ask",
        };
        Some(format!("● {} · {into}", on.press.says(self.dictate_opening(on))))
    }

    /// Where dictation's parts were drawn, by name: the mic, the strip, its esc and ✓, the ring,
    /// the status bar's line. Never the words. Null outside a test run.
    pub(crate) fn dictate_rects(&self) -> Option<BTreeMap<&'static str, [f32; 4]>> {
        std::env::var_os("OTTOSPACE_E2E")?;
        let marks = self.marks.borrow();
        let marked = [
            ("ring", Mark::DictateRing),
            ("strip", Mark::DictateStrip),
            ("status", Mark::StatusDictation),
            ("card", Mark::DictateCard),
        ];
        let marked = marked.into_iter().filter_map(|(name, at)| Some((name, crate::rect(*marks.get(&at)?))));
        let controls = [("mic", "dictate-mic"), ("cancel", "dictate-cancel"), ("keep", "dictate-keep")];
        let controls =
            controls.into_iter().filter_map(|(name, id)| Some((name, crate::rect(self.controls.bounds(id)?))));
        Some(marked.chain(controls).collect())
    }
}
