//! Compare Speech Engines in the shell (`ottospace_core::speech_compare`): one recording, kept in
//! memory alone, heard by each engine as dictation would hear it, one after another so each is timed
//! alone. In a test run no microphone opens: `OTTOSPACE_SPEECH_FIXTURE` says what each heard.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{Context, FontWeight, KeyDownEvent, SharedString, Window, div, prelude::*, px, relative};
use ottospace_core::features::{Feature, Features};
use ottospace_core::speech::{self, Engine};
use ottospace_core::speech_compare::{Act, Compare, Do, LONGEST_MS, Mic, Row, Stage};
use ottospace_core::{Action, Origin, theme};
use ottospace_mac::speech::Heard;

use crate::ear::{Ear, Recogniser};
use crate::look::rgb;
use crate::{Workspace, dictate_live, listen_meter, now_ms, ui};

/// The mic hears this long past the stop, as dictation's: a word's end is said as the key goes down.
const TAIL: Duration = Duration::from_millis(150);
/// How often the meter is drawn while it records.
const TICK: Duration = Duration::from_millis(60);
/// How long an engine may take over a clip.
const HEAR_WAIT: Duration = Duration::from_secs(60);

/// The clip on, or the last one.
pub(crate) struct Clip {
    id: String,
    stop: Arc<AtomicBool>,
    /// The last buffer's level (RMS), an `f32`'s bits.
    level: Arc<AtomicU32>,
    since: Instant,
    /// Mono samples and their rate, once in.
    sound: Option<(Arc<Vec<f32>>, f64)>,
}

/// `OTTOSPACE_SPEECH_FIXTURE`, in a test run only: `{"apple": {"text": "…", "ms": 210}}`.
fn fixture() -> Option<serde_json::Value> {
    std::env::var_os("OTTOSPACE_E2E")?;
    let text = std::env::var("OTTOSPACE_SPEECH_FIXTURE").unwrap_or_default();
    Some(serde_json::from_str(&text).unwrap_or_default())
}

fn key(engine: Engine) -> &'static str {
    match engine {
        Engine::Apple => "apple",
        Engine::Whisper => "whisper",
        Engine::Parakeet => "parakeet",
    }
}

/// `engine`'s recogniser, whatever the settings choose for dictation.
fn ear(engine: Engine) -> Result<Ear, String> {
    match engine {
        Engine::Apple => Ok(Ear::Apple),
        Engine::Whisper => speech::whisper_model(crate::config::live().speech.as_ref()).map(Ear::Whisper),
        Engine::Parakeet => Ok(Ear::Parakeet),
    }
}

/// Each engine as it stands now.
fn rows(features: &Features) -> Vec<Row> {
    let used = speech::engine(crate::config::live().speech.as_ref(), features);
    let fixture = fixture();
    [Engine::Apple, Engine::Whisper, Engine::Parakeet]
        .map(|engine| {
            let ear = ear(engine);
            let model = match &ear {
                Ok(Ear::Whisper(model)) => model.name.to_string(),
                Ok(Ear::Parakeet) => speech::PARAKEET_FOLDER.to_string(),
                _ => String::new(),
            };
            let stage = match (&ear, &fixture) {
                (Err(why), _) => Stage::Off(why.clone()),
                (Ok(ear), Some(said)) if said[key(engine)].is_null() => missing(*ear),
                (_, Some(_)) => Stage::Ready,
                (Ok(Ear::Whisper(_)), _) if !features.on(Feature::Whisper) => {
                    Stage::Off("Off: turn on Whisper in Features…, then open this again".into())
                }
                (Ok(Ear::Parakeet), _) if !ottospace_mac::parakeet::available() => {
                    Stage::Off("This build has no Parakeet".into())
                }
                (Ok(ear), _) => match ear.files() {
                    Some(files) if !files.present() => missing(*ear),
                    _ => Stage::Ready,
                },
            };
            Row { engine, model, used: engine == used, stage }
        })
        .into()
}

fn missing(ear: Ear) -> Stage {
    let bytes = ear.files().and_then(|model| model.files).map_or(0, |files| files.iter().map(|file| file.bytes).sum());
    Stage::Missing { megabytes: bytes / 1_000_000 }
}

/// What `ear` hears in `sound`, and the ms it took once its model was loaded. Waits: off the main thread.
fn hear(ear: Ear, sound: &[f32], rate: f64) -> Result<(String, u64), String> {
    dictate_live::model_in(&AtomicBool::new(false), ear)?;
    ear.warm()?;
    let (send, heard) = std::sync::mpsc::channel();
    let recogniser = Recogniser::new(ear, rate, true, move |said| drop(send.send(said)), |_| {})?;
    let began = Instant::now();
    sound.chunks((rate / 10.) as usize).for_each(|buffer| recogniser.feed(buffer));
    drop(recogniser);
    let mut lines: Vec<String> = Vec::new();
    loop {
        match heard.recv_timeout(HEAR_WAIT.saturating_sub(began.elapsed())) {
            Ok(Heard::Line { text, is_final: true, .. }) => lines.push(text.trim().into()),
            Ok(Heard::Line { .. }) => {}
            Ok(Heard::Failed(why)) => return Err(why),
            Ok(Heard::Finished) => return Ok((lines.join(" "), began.elapsed().as_millis() as u64)),
            Err(_) => return Err("it did not answer".into()),
        }
    }
}

/// Records until `stop`, or `LONGEST_MS`. Waits: off the main thread.
fn record(stop: &AtomicBool, level: &Arc<AtomicU32>) -> Result<(Vec<f32>, f64), String> {
    let (sound, lost) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
    let (into, loud, gone) = (sound.clone(), level.clone(), lost.clone());
    let mic = ottospace_mac::mic::Mic::open(
        move |samples, _| {
            loud.store(listen_meter::rms(samples).to_bits(), Ordering::Relaxed);
            if let Ok(mut sound) = into.lock() {
                sound.extend_from_slice(samples);
            }
        },
        |_, _| {},
        move || gone.store(true, Ordering::Relaxed),
    )
    .map_err(|why| why.to_string())?;
    let until = Instant::now() + Duration::from_millis(LONGEST_MS);
    while !stop.load(Ordering::Relaxed) && !lost.load(Ordering::Relaxed) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(TAIL);
    let rate = mic.rate;
    drop(mic);
    let sound = sound.lock().map(|mut sound| std::mem::take(&mut *sound)).unwrap_or_default();
    match (lost.load(Ordering::Relaxed), sound.is_empty()) {
        (true, _) => Err("the microphone changed: record again".into()),
        (_, true) => Err("the microphone gave no sound".into()),
        _ => Ok((sound, rate)),
    }
}

impl Workspace {
    /// Developer ▸ Compare Speech Engines.
    pub(crate) fn speech_compare_open(&mut self, window: &Window, cx: &mut Context<Self>) {
        let rows = rows(&self.model.features);
        self.dispatch(Action::SpeechCompare(Act::Open { rows }), self.input, window, cx);
    }

    /// ↵ or Space records and stops; Esc closes.
    pub(crate) fn speech_compare_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.platform {
            return;
        }
        cx.stop_propagation();
        let act = match event.keystroke.key.as_str() {
            "escape" => Act::Close,
            // Held, it would record and stop over and over.
            "enter" | "space" if !event.is_held => Act::Talk { id: now_ms().to_string() },
            _ => return,
        };
        self.dispatch(Action::SpeechCompare(act), self.input, window, cx);
    }

    /// Carries out `Effect::SpeechCompare`.
    pub(crate) fn speech_compare_effect(&mut self, todo: &Do, window: &Window, cx: &mut Context<Self>) {
        match todo.clone() {
            Do::Record { id } => self.speech_record(id, window, cx),
            Do::Stop => {
                if let Some(clip) = &self.speech_clip {
                    clip.stop.store(true, Ordering::Relaxed);
                }
            }
            Do::End => {
                if let Some(clip) = self.speech_clip.take() {
                    clip.stop.store(true, Ordering::Relaxed);
                }
            }
            Do::Hear { id, engines } => {
                let sound = self.speech_clip.as_ref().filter(|clip| clip.id == id).and_then(|clip| clip.sound.clone());
                cx.spawn_in(window, async move |this, cx| {
                    for engine in engines {
                        let sound = sound.clone();
                        let heard = cx.background_executor().spawn(async move {
                            if let Some(said) = fixture() {
                                let said = &said[key(engine)];
                                return Ok((
                                    said["text"].as_str().unwrap_or_default().into(),
                                    said["ms"].as_u64().unwrap_or(0),
                                ));
                            }
                            let (sound, rate) = sound.ok_or("the recording is gone")?;
                            hear(ear(engine)?, &sound, rate)
                        });
                        let heard = Act::Heard { id: id.clone(), engine, said: heard.await };
                        if this
                            .update_in(cx, |this, window, cx| this.speech_news(heard, window, cx))
                            .is_ok_and(|open| !open)
                        {
                            return;
                        }
                    }
                })
                .detach();
            }
            Do::Fetch { engine } => cx
                .spawn_in(window, async move |this, cx| {
                    let fetched = cx.background_executor().spawn(async move {
                        let files = ear(engine)?.files().ok_or("it has no model to download")?;
                        crate::model_files::download(&files)
                    });
                    let fetched = Act::Fetched { engine, why: fetched.await.err() };
                    let _ = this.update_in(cx, |this, window, cx| this.speech_news(fetched, window, cx));
                })
                .detach(),
        }
    }

    /// The shell's news to the comparison. False: it closed meanwhile.
    fn speech_news(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.dispatch(Action::SpeechCompare(act), Origin::System, window, cx);
        cx.notify();
        self.model.speech_compare.is_some()
    }

    fn speech_record(&mut self, id: String, window: &Window, cx: &mut Context<Self>) {
        let (stop, level) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
        let clip =
            Clip { id: id.clone(), stop: stop.clone(), level: level.clone(), since: Instant::now(), sound: None };
        self.speech_clip = Some(clip);
        let ended = Arc::new(AtomicBool::new(false));
        let over = ended.clone();
        // The meter, only while it records.
        cx.spawn(async move |this, cx| {
            while !over.load(Ordering::Relaxed) && this.update(cx, |_, cx| cx.notify()).is_ok() {
                cx.background_executor().timer(TICK).await;
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let recorded = cx.background_executor().spawn(async move {
                if fixture().is_some() {
                    while !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    return Ok((Vec::new(), 48_000.));
                }
                record(&stop, &level)
            });
            let recorded = recorded.await;
            ended.store(true, Ordering::Relaxed);
            let _ = this.update_in(cx, |this, window, cx| {
                // Closed, or another clip on: this sound is forgotten.
                let Some(clip) = this.speech_clip.as_mut().filter(|clip| clip.id == id) else { return };
                let why = match recorded {
                    Ok((sound, rate)) => {
                        clip.sound = Some((Arc::new(sound), rate));
                        None
                    }
                    Err(why) => Some(why),
                };
                this.speech_news(Act::Recorded { id, why }, window, cx);
            });
        })
        .detach();
    }

    pub(crate) fn render_speech_compare(&self, compare: &Compare, cx: &mut Context<Self>) -> impl IntoElement {
        let send = |act: fn() -> Act| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window: &mut Window, cx: &mut Context<Self>| {
                drop(this.dispatch(Action::SpeechCompare(act()), this.input, window, cx))
            })
        };
        let quiet = |text: String| div().text_size(px(theme::TEXT_XS)).text_color(rgb(theme::MUTED)).child(text);
        let rows = compare.rows.iter().enumerate().map(|(at, row)| {
            let body = match &row.stage {
                Stage::Off(why) | Stage::Failed(why) => quiet(why.clone()),
                Stage::Missing { megabytes } => {
                    let id = format!("speech:get:{}", key(row.engine));
                    let engine = row.engine;
                    let get = ui::dialog::action(
                        SharedString::from(id.clone()),
                        ui::Button::Secondary(format!("Download {megabytes} MB").into()),
                        &[],
                        ui::State::Rest,
                    )
                    .child(self.controls.mark(id))
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
                        drop(this.dispatch(Action::SpeechCompare(Act::Fetch { engine }), this.input, window, cx))
                    }));
                    div().flex().child(get)
                }
                Stage::Fetching { megabytes } => quiet(format!("Downloading {megabytes} MB…")),
                Stage::Ready => quiet("Ready".into()),
                Stage::Hearing => quiet("Hearing…".into()),
                Stage::Heard { text, .. } if text.is_empty() => quiet("Heard no words".into()),
                // A word another engine did not hear stands out.
                Stage::Heard { .. } => div().flex().flex_wrap().gap_x(px(theme::SPACE_1)).children(
                    compare.words(at).into_iter().map(|(word, odd)| {
                        let word = div().child(word.to_string());
                        if odd { word.text_color(rgb(theme::WARNING)).font_weight(FontWeight::MEDIUM) } else { word }
                    }),
                ),
            };
            let mut about = Vec::new();
            if let Stage::Heard { ms, .. } = row.stage {
                about.push(format!("{:.2} s", ms as f64 / 1_000.));
            }
            about.extend((!row.model.is_empty()).then(|| row.model.clone()));
            about.extend(row.used.then(|| "dictation uses it".to_string()));
            let value = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(theme::SPACE_0_5))
                .child(body)
                .children((!about.is_empty()).then(|| quiet(about.join(" · "))));
            ui::dialog::row(row.name(), value)
        });
        let on = compare.mic == Mic::On;
        let meter = self.speech_clip.as_ref().filter(|_| on).map(|clip| {
            // -50 dBFS is empty, -10 full.
            let level = f32::from_bits(clip.level.load(Ordering::Relaxed)).max(1e-6);
            let full = ((20. * level.log10() + 50.) / 40.).clamp(0., 1.);
            let track = div().flex_1().h(px(3.)).rounded_full().bg(rgb(theme::WELL));
            let bar = div().h_full().rounded_full().bg(rgb(theme::accent(self.model.mode()))).w(relative(full));
            div()
                .flex()
                .items_center()
                .gap(px(theme::SPACE_2))
                .child(track.child(bar))
                .child(quiet(format!("{} s", clip.since.elapsed().as_secs())))
        });
        let status = match compare.mic {
            Mic::On => Some("Listening: say something".into()),
            Mic::Closing => Some("Stopping…".into()),
            Mic::Off => compare.why.clone(),
        };
        let label = match (compare.mic, compare.hearing()) {
            (Mic::Off, true) => "Hearing…",
            (Mic::Off, false) => "Record",
            _ => "Stop",
        };
        let talk = ui::dialog::action("speech:talk", ui::Button::Primary(label.into()), &["↵"], ui::State::Rest)
            .child(self.controls.mark("speech:talk".to_string()))
            .on_click(send(|| Act::Talk { id: now_ms().to_string() }));
        let close = ui::dialog::close("speech:close", ui::State::Rest)
            .child(self.controls.mark("speech:close".to_string()))
            .on_click(send(|| Act::Close));
        let panel = ui::dialog::frame(
            ui::dialog::FORM,
            "Compare speech engines",
            Some("Say something once: each hears the same recording. It is kept until you close this.".into()),
            close,
            Some(div().children(rows).children(meter)),
            ui::dialog::actions(None, status.map(Into::into), vec![talk.into_any_element()]),
        );
        crate::dialog::backdrop("speech-backdrop", ui::dialog::DIM, Action::SpeechCompare(Act::Close), cx)
            .flex()
            .items_center()
            .justify_center()
            .child(panel)
    }

    /// For a test run's state: where each engine is, never the words.
    pub(crate) fn speech_compare_json(&self) -> serde_json::Value {
        let Some(compare) = &self.model.speech_compare else { return serde_json::Value::Null };
        let stage = |row: &Row| match &row.stage {
            Stage::Off(_) => "off",
            Stage::Missing { .. } => "missing",
            Stage::Fetching { .. } => "fetching",
            Stage::Ready => "ready",
            Stage::Hearing => "hearing",
            Stage::Heard { .. } => "heard",
            Stage::Failed(_) => "failed",
        };
        let rows: serde_json::Map<_, _> =
            compare.rows.iter().map(|row| (key(row.engine).to_string(), stage(row).into())).collect();
        serde_json::json!({ "on": compare.mic == Mic::On, "engines": rows })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whisper and Parakeet hear a sentence `say` speaks (not Apple's: it runs in ottospace's own
    /// binary, `speech-helper`). Run by hand: it downloads each model not yet in
    /// `OTTOSPACE_HOME/models`, never `~/.ottospace`.
    /// `OTTOSPACE_HOME=$TMPDIR/c cargo test -p ottospace --bin ottospace -- --ignored --nocapture both_models_hear`
    #[test]
    #[ignore]
    fn both_models_hear_one_recording() {
        let home = std::env::var_os("OTTOSPACE_HOME").filter(|home| !home.is_empty()).expect("OTTOSPACE_HOME");
        let said = "List all the files in this folder, then open the quarterly report.";
        let sound = crate::whisper::tests::spoken(std::path::Path::new(&home), "Samantha", said);
        for engine in [Engine::Whisper, Engine::Parakeet] {
            let ear = ear(engine).expect("a model");
            if let Some(files) = ear.files() {
                crate::model_files::download(&files).expect("the model");
            }
            let (text, ms) = hear(ear, &sound, 48_000.).expect("it hears");
            eprintln!("{:<9} {ms:>5} ms  {text}", key(engine));
            assert!(text.to_lowercase().contains("quarterly report"), "{text}");
        }
        // Freed before exit, or ggml's Metal device aborts the process.
        crate::whisper::quit();
    }
}
