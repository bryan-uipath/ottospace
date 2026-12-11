//! Whisper (whisper.cpp, on Metal) as a recogniser in place of Apple's (`whisper` flag): fed as
//! `ottospace_mac::speech::Recogniser` is, it answers with the same `Heard`. Whisper does not
//! stream: a worker decodes the sound since the last final line again each `STEP` (a volatile
//! line), and makes it final at a pause or at `LONGEST`. Its model is downloaded once, by the
//! user's own start, checked against its SHA-256 (`ottospace_core::speech::MODELS`).

use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use ottospace_core::speech::Model;
use ottospace_mac::speech::Heard;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::listen_meter;

/// Whisper's rate.
const RATE: usize = 16_000;
/// How much new sound waits for the next decode.
const STEP: usize = RATE;
/// A pause this long ends a line.
const PAUSE: usize = RATE * 6 / 10;
/// Sound kept for the next line when one is cut mid-speech.
const LONGEST: usize = RATE * 20;
/// Below this level (RMS) a stretch is silence.
const QUIET: f32 = 0.006;

type Sink = Box<dyn Fn(Heard) + Send + Sync>;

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
        let context = context(model)?;
        let shared: Shared = Arc::default();
        let worker = Worker {
            shared: shared.clone(),
            context,
            language: model.english().then_some("en"),
            rate,
            on: Box::new(on),
        };
        WORKERS.fetch_add(1, Ordering::SeqCst);
        let spawned = std::thread::Builder::new().name("whisper".into()).spawn(move || {
            worker.run();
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
/// Workers running: each holds the model.
static WORKERS: AtomicUsize = AtomicUsize::new(0);
/// The app quits: workers end, a decode under way stops.
static CLOSING: AtomicBool = AtomicBool::new(false);

/// At quit: every worker ended and the model freed. ggml's Metal device aborts at exit while a
/// model holds its memory (`GGML_ASSERT([rsets->data count] == 0)`): a crash on every quit.
pub(crate) fn quit() {
    CLOSING.store(true, Ordering::SeqCst);
    let until = Instant::now() + Duration::from_secs(3);
    while WORKERS.load(Ordering::SeqCst) > 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    if let Ok(mut loaded) = LOADED.lock() {
        loaded.take();
    }
}

fn context(model: Model) -> Result<Arc<WhisperContext>, String> {
    let mut loaded = LOADED.lock().map_err(|_| "the whisper model's lock is poisoned".to_string())?;
    if let Some((_, context)) = loaded.as_ref().filter(|(name, _)| *name == model.name) {
        return Ok(context.clone());
    }
    // whisper.cpp's own lines go nowhere: not the terminal, not the unified log.
    whisper_rs::install_logging_hooks();
    let path = path(model).ok_or("the whisper model has no folder: no OTTOSPACE_HOME")?;
    let context = WhisperContext::new_with_params(&path, WhisperContextParameters::default())
        .map_err(|why| format!("the whisper model did not load: {why}"))?;
    let context = Arc::new(context);
    *loaded = Some((model.name, context.clone()));
    Ok(context)
}

struct Worker {
    shared: Shared,
    context: Arc<WhisperContext>,
    language: Option<&'static str>,
    rate: f64,
    on: Sink,
}

impl Worker {
    fn run(self) {
        let mut state = match self.context.create_state() {
            Ok(state) => state,
            Err(why) => {
                (self.on)(Heard::Failed(format!("whisper: {why}")));
                (self.on)(Heard::Finished);
                return;
            }
        };
        let mut resampler = Resampler::new(self.rate);
        // The sound since the last final line, and where it starts in the stream (samples).
        let (mut line, mut line_at) = (Vec::<f32>::new(), 0usize);
        let mut decoded = 0;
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
            let paused = line.len() >= PAUSE && !loud(&line[line.len() - PAUSE..]);
            if !loud(&line) {
                // Silence alone: Whisper makes up words for it. Kept, a pause's worth, for the next word.
                let gone = line.len().saturating_sub(PAUSE);
                line.drain(..gone);
                line_at += gone;
                decoded = line.len();
            } else if ended || paused || line.len() >= LONGEST {
                let segments = decode(&mut state, self.language, &line);
                // Cut mid-speech: its last segment waits for the rest of its words.
                let keep_last = !ended && !paused && segments.len() > 1;
                let finals = if keep_last { &segments[..segments.len() - 1] } else { &segments[..] };
                for segment in finals {
                    let at = |ms: u64| ms + samples_ms(line_at);
                    let text = segment.text.clone();
                    (self.on)(Heard::Line {
                        text,
                        start_ms: at(segment.start_ms),
                        end_ms: at(segment.end_ms),
                        is_final: true,
                    });
                }
                let gone = match (keep_last, finals.last()) {
                    (true, Some(last)) => ms_samples(last.end_ms).min(line.len()),
                    _ => line.len(),
                };
                line.drain(..gone);
                line_at += gone;
                decoded = 0;
            } else {
                let text = decode(&mut state, self.language, &line)
                    .into_iter()
                    .map(|segment| segment.text)
                    .collect::<Vec<_>>()
                    .join(" ");
                if !text.is_empty() {
                    let start_ms = samples_ms(line_at);
                    let end_ms = samples_ms(line_at + line.len());
                    (self.on)(Heard::Line { text, start_ms, end_ms, is_final: false });
                }
                decoded = line.len();
            }
            if ended {
                (self.on)(Heard::Finished);
                return;
            }
        }
    }
}

struct Segment {
    text: String,
    /// From the decoded sound's start.
    start_ms: u64,
    end_ms: u64,
}

fn decode(state: &mut whisper_rs::WhisperState, language: Option<&str>, sound: &[f32]) -> Vec<Segment> {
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
    if state.full(params, sound).is_err() {
        return Vec::new();
    }
    state
        .as_iter()
        .filter(|segment| segment.no_speech_probability() < 0.6)
        .filter_map(|segment| {
            let text = said(&segment.to_str_lossy().ok()?)?;
            // Whisper's times are in 10 ms.
            let ms = |at: i64| u64::try_from(at).unwrap_or(0) * 10;
            Some(Segment { text, start_ms: ms(segment.start_timestamp()), end_ms: ms(segment.end_timestamp()) })
        })
        .collect()
}

/// A segment's words, or none for what Whisper says of no words: `[BLANK_AUDIO]`, `(music)`.
fn said(text: &str) -> Option<String> {
    let text = text.trim();
    let bracketed = |open, close| text.starts_with(open) && text.ends_with(close);
    let none = text.is_empty() || bracketed('[', ']') || bracketed('(', ')') || bracketed('*', '*');
    (!none).then(|| text.to_string())
}

/// Some stretch of 100 ms is louder than `QUIET`.
fn loud(sound: &[f32]) -> bool {
    sound.chunks(RATE / 10).any(|chunk| listen_meter::rms(chunk) >= QUIET)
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
    crate::config::get().home.as_ref().map(|home| home.join("models").join(model.file()))
}

/// The model is in: its file there, at its size (its checksum was checked when it came).
pub(crate) fn present(model: Model) -> bool {
    path(model).and_then(|path| path.metadata().ok()).is_some_and(|meta| meta.len() == model.bytes)
}

/// One download at a time: a second start waits, then finds it in.
static DOWNLOADING: Mutex<()> = Mutex::new(());

/// Downloads `model` from Hugging Face with `/usr/bin/curl` (`https:` only), checks its SHA-256,
/// and puts it in place. Never in a test run. Waits: off the main thread.
pub(crate) fn download(model: Model) -> Result<(), String> {
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        return Err("the whisper model is not here (a test run downloads none)".into());
    }
    let _one = DOWNLOADING.lock().map_err(|_| "a whisper download failed".to_string())?;
    if present(model) {
        return Ok(());
    }
    let path = path(model).ok_or("the whisper model has no folder")?;
    let folder = path.parent().ok_or("the whisper model has no folder")?;
    std::fs::create_dir_all(folder).map_err(|why| format!("{}: {why}", folder.display()))?;
    let part = path.with_extension("part");
    let status = std::process::Command::new("/usr/bin/curl")
        .args(["-q", "--fail", "--silent", "--show-error", "--location"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args(["--max-filesize", &model.bytes.to_string()])
        .arg("--output")
        .arg(&part)
        .arg(model.url())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .status()
        .map_err(|why| format!("curl did not start: {why}"))?;
    let checked = if status.success() { checksum(&part) } else { Err(format!("the download failed ({status})")) };
    match checked {
        Ok(sum) if sum == model.sha256 => {
            std::fs::rename(&part, &path).map_err(|why| format!("{}: {why}", path.display()))
        }
        Ok(_) => {
            let _ = std::fs::remove_file(&part);
            Err("the downloaded whisper model is not the one expected (its SHA-256 differs)".into())
        }
        Err(why) => {
            let _ = std::fs::remove_file(&part);
            Err(why)
        }
    }
}

fn checksum(path: &std::path::Path) -> Result<String, String> {
    use sha2::Digest;
    let mut file = std::fs::File::open(path).map_err(|why| format!("{}: {why}", path.display()))?;
    let mut sum = sha2::Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let n = file.read(&mut buffer).map_err(|why| format!("{}: {why}", path.display()))?;
        if n == 0 {
            break;
        }
        sum.update(&buffer[..n]);
    }
    Ok(sum.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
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

    /// Whisper hears a sentence `say` speaks at 48 kHz, fed in 10 ms buffers as they would come:
    /// volatile lines first, then finals. Run by hand: it
    /// downloads base.en (148 MB) into `OTTOSPACE_HOME/models`, which it needs, and never `~/.ottospace`.
    /// `OTTOSPACE_HOME=$TMPDIR/w cargo test -p ottospace --bin ottospace -- --ignored whisper_hears`
    #[test]
    #[ignore]
    fn whisper_hears_a_said_sentence() {
        let Some(home) = std::env::var_os("OTTOSPACE_HOME") else { return };
        let model = ottospace_core::speech::model("base.en").expect("base.en");
        download(model).expect("the model");
        let wav = PathBuf::from(home).join("said.wav");
        let said = "The quick brown fox jumps over the lazy dog. Then it takes a long nap in the sun.";
        let spoke = std::process::Command::new("/usr/bin/say")
            .args(["--data-format=LEF32@48000", "-o"])
            .arg(&wav)
            .arg(said)
            .status();
        assert!(spoke.is_ok_and(|status| status.success()));
        let bytes = std::fs::read(&wav).expect("the wav");
        let data = bytes.windows(4).position(|w| w == b"data").expect("a data chunk") + 8;
        let samples: Vec<f32> =
            bytes[data..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        let (send, heard) = std::sync::mpsc::channel();
        let ear =
            Recogniser::new(model, 48_000., move |line| drop(send.send((Instant::now(), line)))).expect("a recogniser");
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
        // Freed before exit, or ggml's Metal device aborts the process.
        quit();
        let _ = std::fs::remove_file(&wav);
        assert!(text.contains("quick brown fox") && text.contains("nap"), "{text}");
        assert!(volatile > 0, "no volatile line came before the first final");
    }

    #[test]
    fn times_go_between_samples_and_ms() {
        assert_eq!(samples_ms(RATE * 3 / 2), 1_500);
        assert_eq!(ms_samples(1_500), RATE * 3 / 2);
    }
}
