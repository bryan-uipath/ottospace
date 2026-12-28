//! Whisper (whisper.cpp, on Metal) as a recogniser in place of Apple's (`whisper` flag): fed as
//! `ottospace_mac::speech::Recogniser` is, it answers with the same `Heard`. Whisper does not
//! stream: a worker decodes the sound since the last final line again each `STEP` (a volatile
//! line), and makes it final at a pause or at `LONGEST`. Its model is downloaded once, by the
//! user's own start, checked against its SHA-256 (`ottospace_core::speech::MODELS`). Parakeet's
//! recogniser (`parakeet.rs`) is this worker with its own decoder.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use ottospace_core::speech::Model;
use ottospace_mac::speech::Heard;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::{listen_meter, model_files};

/// Whisper's rate.
const RATE: usize = 16_000;
/// How much new sound waits for the next decode.
const STEP: usize = RATE;
/// A pause this long ends a line.
const PAUSE: usize = RATE * 6 / 10;
/// Sound kept for the next line when one is cut mid-speech.
const LONGEST: usize = RATE * 20;
/// Below this level (RMS) a stretch is silence: under the meter's `SOUND`, so quiet speech still counts.
const SILENCE: f32 = 0.006;
/// Speech fainter than `SILENCE` (a word said low, far from the mic): over this level, and this many
/// times its quietest 20 ms, which steady noise is not. Parakeet still hears it.
const FAINT: f32 = 0.0015;
const OVER_NOISE: f32 = 3.;

type Sink = Box<dyn Fn(Heard) + Send + Sync>;

/// What a worker decodes with: 16 kHz sound to its segments.
pub(crate) type Decode = Box<dyn FnMut(&[f32]) -> Result<Vec<Segment>, String> + Send>;

/// What the feeder hands the worker.
#[derive(Default)]
struct Input {
    /// At the feeder's rate, not yet taken.
    raw: Vec<f32>,
    ended: bool,
}

type Shared = Arc<(Mutex<Input>, Condvar)>;

/// One stream's Whisper. Dropped: its input ends, its last lines come, then `Finished`.
pub(crate) struct Recogniser {
    shared: Shared,
}

impl Recogniser {
    /// A recogniser of `rate` Hz mono samples with `model`, loaded once and kept (a dictation's
    /// start does not wait for it again). Waits on the load: off the main thread.
    pub(crate) fn new(model: Model, rate: f64, on: impl Fn(Heard) + Send + Sync + 'static) -> Result<Self, String> {
        let language = model.english().then_some("en");
        Self::with(
            || context(model),
            false,
            rate,
            on,
            move |context| {
                let mut state = context.create_state().map_err(|why| format!("whisper: {why}"))?;
                Ok(Box::new(move |sound: &[f32]| decode(&mut state, language, sound)))
            },
        )
    }

    /// A recogniser of what `load` loads (waited on here), decoding with what `decoder` makes of
    /// it on the worker's thread. `faint`: it hears faint speech and makes up no words for silence.
    pub(crate) fn with<T: Send + 'static>(
        load: impl FnOnce() -> Result<T, String>,
        faint: bool,
        rate: f64,
        on: impl Fn(Heard) + Send + Sync + 'static,
        decoder: impl FnOnce(T) -> Result<Decode, String> + Send + 'static,
    ) -> Result<Self, String> {
        // Counted from before the load: a quit meanwhile waits for it to let the model go.
        WORKERS.fetch_add(1, Ordering::SeqCst);
        let loaded = load().and_then(|loaded| match CLOSING.load(Ordering::SeqCst) {
            true => Err("ottospace is quitting".to_string()),
            false => Ok(loaded),
        });
        let loaded = match loaded {
            Ok(loaded) => loaded,
            Err(why) => {
                WORKERS.fetch_sub(1, Ordering::SeqCst);
                return Err(why);
            }
        };
        let shared: Shared = Arc::default();
        let worker = Worker { shared: shared.clone(), rate, faint, on: Box::new(on) };
        let spawned = std::thread::Builder::new().name("whisper".into()).spawn(move || {
            worker.run(decoder(loaded));
            WORKERS.fetch_sub(1, Ordering::SeqCst);
        });
        if let Err(why) = spawned {
            WORKERS.fetch_sub(1, Ordering::SeqCst);
            return Err(format!("the whisper thread did not start: {why}"));
        }
        Ok(Recogniser { shared })
    }

    pub(crate) fn feed(&self, samples: &[f32]) {
        let (input, wake) = &*self.shared;
        if let Ok(mut input) = input.lock() {
            input.raw.extend_from_slice(samples);
        }
        wake.notify_one();
    }

    /// All of `samples`, and its end at once: decoded whole, no guess of their first part before.
    pub(crate) fn finish(self, samples: &[f32]) {
        if let Ok(mut input) = self.shared.0.lock() {
            input.raw.extend_from_slice(samples);
            input.ended = true;
        }
    }
}

impl Drop for Recogniser {
    fn drop(&mut self) {
        let (input, wake) = &*self.shared;
        if let Ok(mut input) = input.lock() {
            input.ended = true;
        }
        wake.notify_one();
    }
}

/// The loaded model: one at a time, kept until the app quits (`quit`).
static LOADED: Mutex<Option<(&'static str, Arc<WhisperContext>)>> = Mutex::new(None);
/// Starts and workers running: each holds the model, or may.
static WORKERS: AtomicUsize = AtomicUsize::new(0);
/// The app quits: workers end, a decode under way stops.
static CLOSING: AtomicBool = AtomicBool::new(false);

/// At quit: every worker ended and the model freed. ggml's Metal device aborts at exit while a
/// model holds its memory (`GGML_ASSERT([rsets->data count] == 0)`): a crash on every quit.
pub(crate) fn quit() {
    CLOSING.store(true, Ordering::SeqCst);
    // A cold load of the largest model takes seconds.
    let until = Instant::now() + Duration::from_secs(10);
    while WORKERS.load(Ordering::SeqCst) > 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    if let Ok(mut loaded) = LOADED.lock() {
        loaded.take();
    }
}

/// `model` is loaded: a start does not wait on it. Never waits: a load under way holds the lock.
pub(crate) fn loaded(model: Model) -> bool {
    LOADED.try_lock().is_ok_and(|loaded| loaded.as_ref().is_some_and(|(name, _)| *name == model.name))
}

/// Loads `model` and keeps it. Waits: off the main thread.
pub(crate) fn warm(model: Model) -> Result<(), String> {
    // Counted: a quit meanwhile waits for it, at most its deadline.
    WORKERS.fetch_add(1, Ordering::SeqCst);
    let warmed = context(model).map(drop);
    WORKERS.fetch_sub(1, Ordering::SeqCst);
    warmed
}

fn context(model: Model) -> Result<Arc<WhisperContext>, String> {
    let mut loaded = LOADED.lock().map_err(|_| "the whisper model's lock is poisoned".to_string())?;
    if let Some((_, context)) = loaded.as_ref().filter(|(name, _)| *name == model.name) {
        return Ok(context.clone());
    }
    // Quitting: no load after `quit` freed the model (ggml's Metal device aborts at exit while one holds it).
    if CLOSING.load(Ordering::SeqCst) {
        return Err("ottospace is quitting".into());
    }
    // whisper.cpp's own lines go nowhere: not the terminal, not the unified log.
    whisper_rs::install_logging_hooks();
    let path = path(model).ok_or("the whisper model has no folder: no OTTOSPACE_HOME")?;
    // A file that does not load is ours to drop: the next start downloads it again.
    let context = WhisperContext::new_with_params(&path, WhisperContextParameters::default()).map_err(|why| {
        let _ = std::fs::remove_file(&path);
        format!("the whisper model did not load ({why}): start again to download it again")
    })?;
    let context = Arc::new(context);
    *loaded = Some((model.name, context.clone()));
    Ok(context)
}

struct Worker {
    shared: Shared,
    rate: f64,
    faint: bool,
    on: Sink,
}

impl Worker {
    fn run(self, decoder: Result<Decode, String>) {
        let mut decode = match decoder {
            Ok(decode) => decode,
            Err(why) => {
                (self.on)(Heard::Failed(why));
                (self.on)(Heard::Finished);
                return;
            }
        };
        let mut resampler = Resampler::new(self.rate);
        // The sound since the last final line, and where it starts in the stream (samples).
        let (mut line, mut line_at) = (Vec::<f32>::new(), 0usize);
        let mut decoded = 0;
        // A volatile line is showing: one with no final after it is cleared, never left as heard.
        let mut guessed = false;
        loop {
            let (raw, ended) = {
                let (input, wake) = &*self.shared;
                let Ok(mut input) = input.lock() else { return };
                while !input.ended
                    && !CLOSING.load(Ordering::Relaxed)
                    && resampler.out_len(input.raw.len()) + line.len() < decoded + STEP
                {
                    input = match wake.wait_timeout(input, Duration::from_millis(500)) {
                        Ok((input, _)) => input,
                        Err(_) => return,
                    };
                }
                (std::mem::take(&mut input.raw), input.ended)
            };
            if CLOSING.load(Ordering::Relaxed) {
                return;
            }
            line.extend(resampler.take(&raw));
            let level = speech_level(&line, self.faint);
            let step = if level.is_none() {
                // Silence alone: Whisper makes up words for it. Kept, a pause's worth, for the next word.
                let gone = line.len().saturating_sub(PAUSE);
                line.drain(..gone);
                line_at += gone;
                decoded = line.len();
                Ok(())
            } else if let Some(cut) = pause_end(&line, level.unwrap_or(SILENCE)).filter(|_| !ended) {
                // A pause between the decodes ends its line there; the rest waits.
                self.finals(&mut decode, &line[..cut], line_at, false, &mut guessed).map(|_| {
                    line.drain(..cut);
                    line_at += cut;
                    decoded = 0;
                })
            } else if ended || line.len() >= LONGEST {
                // Cut mid-speech: its last segment waits for the rest of its words.
                self.finals(&mut decode, &line, line_at, !ended, &mut guessed).map(|gone| {
                    line.drain(..gone);
                    line_at += gone;
                    decoded = 0;
                })
            } else {
                decode(&line).map(|segments| {
                    let text = segments.into_iter().map(|segment| segment.text).collect::<Vec<_>>().join(" ");
                    if !text.is_empty() || guessed {
                        let (start_ms, end_ms) = (samples_ms(line_at), samples_ms(line_at + line.len()));
                        guessed = !text.is_empty();
                        (self.on)(Heard::Line { text, start_ms, end_ms, is_final: false });
                    }
                    decoded = line.len();
                })
            };
            if let Err(why) = step {
                if !CLOSING.load(Ordering::Relaxed) {
                    (self.on)(Heard::Failed(why));
                }
                (self.on)(Heard::Finished);
                return;
            }
            if ended {
                (self.on)(Heard::Finished);
                return;
            }
        }
    }

    /// `sound`'s segments as final lines, but its last with `keep_last` and others before it;
    /// how many samples they took. With none, a guess on show is cleared.
    fn finals(
        &self,
        decode: &mut Decode,
        sound: &[f32],
        at: usize,
        keep_last: bool,
        guessed: &mut bool,
    ) -> Result<usize, String> {
        let segments = decode(sound)?;
        let keep_last = keep_last && segments.len() > 1;
        let finals = if keep_last { &segments[..segments.len() - 1] } else { &segments[..] };
        let at = |ms: u64| ms + samples_ms(at);
        for segment in finals {
            let (start_ms, end_ms) = (at(segment.start_ms), at(segment.end_ms));
            (self.on)(Heard::Line { text: segment.text.clone(), start_ms, end_ms, is_final: true });
        }
        if finals.is_empty() && *guessed {
            let (start_ms, end_ms) = (at(0), at(0));
            (self.on)(Heard::Line { text: String::new(), start_ms, end_ms, is_final: false });
        }
        *guessed = false;
        Ok(match (keep_last, finals.last()) {
            (true, Some(last)) => ms_samples(last.end_ms).min(sound.len()),
            _ => sound.len(),
        })
    }
}

/// Where the first pause after speech ends: a run of `PAUSE` under `level` after a louder 100 ms.
fn pause_end(sound: &[f32], level: f32) -> Option<usize> {
    let (mut spoke, mut quiet) = (false, 0);
    for (n, chunk) in sound.chunks(RATE / 10).enumerate() {
        if listen_meter::rms(chunk) >= level {
            (spoke, quiet) = (true, 0);
        } else if spoke {
            quiet += chunk.len();
            if quiet >= PAUSE {
                return Some((n * (RATE / 10) + chunk.len()).min(sound.len()));
            }
        }
    }
    None
}

pub(crate) struct Segment {
    pub(crate) text: String,
    /// From the decoded sound's start.
    pub(crate) start_ms: u64,
    pub(crate) end_ms: u64,
}

fn decode(state: &mut whisper_rs::WhisperState, language: Option<&str>, sound: &[f32]) -> Result<Vec<Segment>, String> {
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(language);
    params.set_n_threads(4);
    params.set_no_context(true);
    params.set_suppress_blank(true);
    params.set_suppress_nst(true);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_special(false);
    params.set_print_timestamps(false);
    params.set_abort_callback_safe(|| CLOSING.load(Ordering::Relaxed));
    // Whisper wants a second at least.
    let mut padded;
    let sound = if sound.len() < RATE + RATE / 10 {
        padded = sound.to_vec();
        padded.resize(RATE + RATE / 10, 0.);
        &padded[..]
    } else {
        sound
    };
    state.full(params, sound).map_err(|why| format!("whisper: {why}"))?;
    Ok(state
        .as_iter()
        .filter(|segment| segment.no_speech_probability() < 0.6)
        .filter_map(|segment| {
            let text = said(&segment.to_str_lossy().ok()?)?;
            // Whisper's times are in 10 ms.
            let ms = |at: i64| u64::try_from(at).unwrap_or(0) * 10;
            Some(Segment { text, start_ms: ms(segment.start_timestamp()), end_ms: ms(segment.end_timestamp()) })
        })
        .collect())
}

/// A segment's words, or none for what Whisper says of no words: `[BLANK_AUDIO]`, `(music)`.
fn said(text: &str) -> Option<String> {
    let text = text.trim();
    let bracketed = |open, close| text.starts_with(open) && text.ends_with(close);
    let none = text.is_empty() || bracketed('[', ']') || bracketed('(', ')') || bracketed('*', '*');
    (!none).then(|| text.to_string())
}

/// Some stretch of 100 ms is louder than `SILENCE`.
fn loud(sound: &[f32]) -> bool {
    sound.chunks(RATE / 10).any(|chunk| listen_meter::rms(chunk) >= SILENCE)
}

/// The level under which `sound` pauses; none: no speech in it. Fainter than `SILENCE`, only with
/// `hears_faint` and standing out of its quietest 20 ms (short: a word filling the whole hold has one
/// between its sounds). All zeros is no sound yet, not a quiet room.
fn speech_level(sound: &[f32], hears_faint: bool) -> Option<f32> {
    if loud(sound) {
        return Some(SILENCE);
    }
    let loudest = sound.chunks_exact(RATE / 10).map(listen_meter::rms).fold(0., f32::max);
    let quietest =
        sound.chunks_exact(RATE / 50).map(listen_meter::rms).filter(|level| *level > 1e-5).fold(f32::MAX, f32::min);
    (hears_faint && loudest >= FAINT && loudest >= quietest * OVER_NOISE).then_some(loudest / OVER_NOISE)
}

fn samples_ms(samples: usize) -> u64 {
    (samples * 1_000 / RATE) as u64
}

fn ms_samples(ms: u64) -> usize {
    usize::try_from(ms).unwrap_or(usize::MAX).saturating_mul(RATE) / 1_000
}

/// Any rate to Whisper's 16 kHz: each output sample the mean of the input it spans (a box
/// filter: enough against aliasing for speech). 16 kHz in passes as it is.
struct Resampler {
    /// Input samples per output sample.
    ratio: f64,
    /// Input not yet spanned by an output sample.
    carry: Vec<f32>,
}

impl Resampler {
    fn new(rate: f64) -> Self {
        Resampler { ratio: (rate / RATE as f64).max(1e-3), carry: Vec::new() }
    }

    /// How many output samples `more` input would make.
    fn out_len(&self, more: usize) -> usize {
        ((self.carry.len() + more) as f64 / self.ratio) as usize
    }

    fn take(&mut self, raw: &[f32]) -> Vec<f32> {
        if self.ratio == 1. {
            return raw.to_vec();
        }
        self.carry.extend_from_slice(raw);
        let n = (self.carry.len() as f64 / self.ratio) as usize;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let (from, to) = ((i as f64 * self.ratio) as usize, (((i + 1) as f64 * self.ratio) as usize).max(1));
            let span = &self.carry[from.min(to - 1)..to.min(self.carry.len())];
            out.push(span.iter().sum::<f32>() / span.len().max(1) as f32);
        }
        let used = ((n as f64 * self.ratio) as usize).min(self.carry.len());
        self.carry.drain(..used);
        out
    }
}

/// Where `model` is kept: `<home>/models/ggml-<name>.bin`. None with no folder (a test run that names none).
pub(crate) fn path(model: Model) -> Option<PathBuf> {
    model_files::folder().map(|folder| folder.join(model.file()))
}

/// `model`'s one file, to download.
pub(crate) fn files(model: Model) -> model_files::Model {
    let file = |path| model_files::File { url: model.url(), path, bytes: model.bytes, sha256: model.sha256 };
    model_files::Model { name: "Whisper", files: path(model).map(|path| vec![file(path)]) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_rate_is_brought_to_16_khz_and_16_khz_passes_as_it_is() {
        let mut same = Resampler::new(16_000.);
        assert_eq!(same.take(&[0.1, 0.2]), [0.1, 0.2]);
        // 48 kHz: three in, one out, their mean; the rest waits for the next feed.
        let mut thirds = Resampler::new(48_000.);
        assert_eq!(thirds.out_len(7), 2);
        assert_eq!(thirds.take(&[0.25, 0.25, 0.25, 0.5, 0.5, 0.5, 0.75]), [0.25, 0.5]);
        assert_eq!(thirds.take(&[0.75, 0.75]), [0.75]);
        // 44.1 kHz: a second in is a second out, give or take a sample.
        let mut odd = Resampler::new(44_100.);
        let out: usize = (0..10).map(|_| odd.take(&[0.; 4_410]).len()).sum();
        assert!((15_999..=16_000).contains(&out), "{out}");
    }

    #[test]
    fn what_whisper_says_of_no_words_is_no_line() {
        assert_eq!(said(" Hello there. "), Some("Hello there.".into()));
        for none in ["", "  ", "[BLANK_AUDIO]", "(music)", "*laughs*"] {
            assert_eq!(said(none), None, "{none:?}");
        }
    }

    #[test]
    fn silence_is_not_loud_and_a_word_is() {
        let mut sound = vec![0.001; RATE];
        assert!(!loud(&sound));
        sound[RATE / 2..RATE / 2 + 1_600].fill(0.1);
        assert!(loud(&sound));
    }

    #[test]
    fn a_word_said_low_is_speech_and_steady_noise_is_not() {
        let tone = |level: f32, ms: usize| vec![level; RATE * ms / 1_000];
        // The room, a word at 0.004, a pause, the room: speech, and its pause ends the line.
        let word = [tone(0.0005, 300), tone(0.004, 500), tone(0.0005, 700)].concat();
        let level = speech_level(&word, true).expect("speech");
        assert_eq!(pause_end(&word, level), Some(RATE * 14 / 10));
        assert_eq!(speech_level(&word, false), None, "a transcript's, as before");
        // The word fills the hold: 30 ms between its sounds is enough.
        let filled = [tone(0.004, 210), tone(0.001, 30), tone(0.003, 200)].concat();
        assert!(speech_level(&filled, true).is_some());
        // Steady noise, also after a stretch of zeros (a mic warming up), and nothing at all.
        let warming = [tone(0., 100), tone(0.004, 900)].concat();
        for none in [tone(0.004, 1_000), warming, tone(0., 1_000), vec![]] {
            assert_eq!(speech_level(&none, true), None);
        }
    }

    /// Whisper hears a sentence `say` speaks at 48 kHz, fed in 10 ms buffers as they would come:
    /// volatile lines first, then finals. Run by hand: it
    /// downloads base.en (148 MB) into `OTTOSPACE_HOME/models`, which it needs, and never `~/.ottospace`.
    /// `OTTOSPACE_HOME=$TMPDIR/w cargo test -p ottospace --bin ottospace -- --ignored whisper_hears`
    #[test]
    #[ignore]
    fn whisper_hears_a_said_sentence() {
        let model = ottospace_core::speech::model("base.en").expect("base.en");
        hears_a_said_sentence(|| files(model), |rate, on| Recogniser::new(model, rate, on));
        // Freed before exit, or ggml's Metal device aborts the process.
        quit();
    }

    /// A recogniser `make` makes, once `model` is in `OTTOSPACE_HOME/models`, hears a sentence.
    /// The home is checked first: the settings are read only from it, never `~/.ottospace`.
    pub(crate) fn hears_a_said_sentence(
        model: impl FnOnce() -> model_files::Model,
        make: impl FnOnce(f64, Box<dyn Fn(Heard) + Send + Sync>) -> Result<Recogniser, String>,
    ) {
        let home = std::env::var_os("OTTOSPACE_HOME").filter(|home| !home.is_empty());
        let home = home.expect("OTTOSPACE_HOME: a folder of the test's own, where the model goes");
        model_files::download(&model()).expect("the model");
        let said = "The quick brown fox jumps over the lazy dog. Then it takes a long nap in the sun.";
        let samples = spoken(&PathBuf::from(home), "Samantha", said);
        let (send, heard) = std::sync::mpsc::channel();
        let ear = make(48_000., Box::new(move |line| drop(send.send((Instant::now(), line))))).expect("a recogniser");
        let began = std::time::Instant::now();
        for buffer in samples.chunks(480) {
            ear.feed(buffer);
            std::thread::sleep(Duration::from_millis(10));
        }
        // A second of silence after: a pause ends its line.
        ear.feed(&vec![0.; 48_000]);
        drop(ear);
        let (mut finals, mut volatile) = (Vec::new(), 0);
        for (at, line) in heard.iter() {
            match line {
                Heard::Line { text, is_final, .. } => {
                    eprintln!(
                        "{:>5} ms {} {text}",
                        at.duration_since(began).as_millis(),
                        if is_final { "final   " } else { "volatile" }
                    );
                    if is_final {
                        finals.push(text)
                    } else if finals.is_empty() {
                        volatile += 1
                    }
                }
                Heard::Finished => break,
                _ => {}
            }
        }
        let text = finals.join(" ").to_lowercase();
        assert!(text.contains("quick brown fox") && text.contains("nap"), "{text}");
        assert!(volatile > 0, "no volatile line came before the first final");
    }

    /// `said` as macOS's `say` speaks it in `voice`, 48 kHz mono.
    pub(crate) fn spoken(home: &std::path::Path, voice: &str, said: &str) -> Vec<f32> {
        // Its own: two tests speak at once.
        let wav = home.join(format!("said-{}-{:?}.wav", std::process::id(), std::thread::current().id()));
        let mut say = std::process::Command::new("/usr/bin/say");
        let spoke = say.args(["-v", voice, "--data-format=LEF32@48000", "-o"]).arg(&wav).arg(said).status();
        assert!(spoke.is_ok_and(|status| status.success()));
        let bytes = std::fs::read(&wav).expect("the wav");
        let _ = std::fs::remove_file(&wav);
        let data = bytes.windows(4).position(|w| w == b"data").expect("a data chunk") + 8;
        bytes[data..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
    }

    #[test]
    fn a_pause_after_speech_ends_its_line_where_it_ends() {
        let tenth = RATE / 10;
        let (speech, quiet) = (vec![0.1; tenth], vec![0.; tenth]);
        let of = |parts: &[&Vec<f32>]| parts.iter().flat_map(|part| part.iter().copied()).collect::<Vec<f32>>();
        // 1.1 s of speech, 0.7 s of silence, speech again: the line ends 0.6 s into the silence,
        // whenever the decode comes.
        let mut sound = of(&[&speech; 11]);
        sound.extend(of(&[&quiet; 7]));
        sound.extend(of(&[&speech; 3]));
        assert_eq!(pause_end(&sound, SILENCE), Some(tenth * 17));
        // Silence before any word, or a pause too short, is none.
        let short = of(&[&quiet, &quiet, &quiet, &quiet, &quiet, &quiet, &quiet, &speech, &quiet, &speech]);
        assert_eq!(pause_end(&short, SILENCE), None);
    }

    #[test]
    fn times_go_between_samples_and_ms() {
        assert_eq!(samples_ms(RATE * 3 / 2), 1_500);
        assert_eq!(ms_samples(1_500), RATE * 3 / 2);
    }
}
