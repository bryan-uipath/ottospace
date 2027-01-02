//! Compare Speech Engines: the user records once, and Apple's, Whisper's and Parakeet's recognisers
//! each hear the same sound, side by side. The sound stays in the shell's memory until it closes.

use crate::speech::Engine;

/// Why a client's request opens or drives none: it opens the microphone.
pub const USERS_ALONE: &str = "only the user compares speech engines";
/// Why what is behind it waits.
pub const OPEN: &str = "Compare Speech Engines is open";
/// Why it records nothing while dictation has the microphone.
pub const DICTATING: &str = "dictation is listening: stop it first";
/// The longest recording: past it the shell stops.
pub const LONGEST_MS: u64 = 30_000;

/// What happens in it (`Action::SpeechCompare`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// The user's command, with each engine as the shell found it.
    Open { rows: Vec<Row> },
    /// ↵: starts recording clip `id`, or stops.
    Talk { id: String },
    /// Clip `id` is in, or why not.
    Recorded { id: String, why: Option<String> },
    /// `engine` heard clip `id`: its words and how long it took in ms, or why not.
    Heard { id: String, engine: Engine, said: Result<(String, u64), String> },
    /// Download on `engine`'s row.
    Fetch { engine: Engine },
    /// Its model is in, or why not.
    Fetched { engine: Engine, why: Option<String> },
    /// Esc or ×.
    Close,
}

impl Act {
    /// Only the user's: the rest is the shell's news.
    pub fn users(&self) -> bool {
        matches!(self, Act::Open { .. } | Act::Talk { .. } | Act::Fetch { .. } | Act::Close)
    }
}

/// What the shell is to do (`Effect::SpeechCompare`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    Record {
        id: String,
    },
    Stop,
    /// `engines` hear clip `id`, one after another: each is timed alone.
    Hear {
        id: String,
        engines: Vec<Engine>,
    },
    Fetch {
        engine: Engine,
    },
    /// The microphone closed and the sound forgotten.
    End,
}

/// How one engine stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Not here, and why: its feature is off, or this build has none.
    Off(String),
    Missing {
        megabytes: u64,
    },
    Fetching {
        megabytes: u64,
    },
    Ready,
    Hearing,
    Heard {
        text: String,
        ms: u64,
    },
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub engine: Engine,
    /// Its model: `large-v3-turbo-q5_0`. Empty: the system's.
    pub model: String,
    /// Dictation uses it now.
    pub used: bool,
    pub stage: Stage,
}

impl Row {
    pub fn name(&self) -> &'static str {
        match self.engine {
            Engine::Apple => "Apple",
            Engine::Whisper => "Whisper",
            Engine::Parakeet => "Parakeet",
        }
    }

    fn hears(&self) -> bool {
        matches!(self.stage, Stage::Ready | Stage::Heard { .. } | Stage::Failed(_))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mic {
    #[default]
    Off,
    On,
    /// Stopped; its last sound is still to come.
    Closing,
}

/// The open comparison.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Compare {
    pub rows: Vec<Row>,
    pub mic: Mic,
    /// The last clip.
    id: String,
    /// It is in: an engine downloaded later hears it too.
    recorded: bool,
    /// What went wrong last: the microphone, or a download.
    pub why: Option<String>,
}

/// A word without its case and punctuation: `Files.` is `files`.
fn plain(word: &str) -> String {
    word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

impl Compare {
    pub fn new(rows: Vec<Row>) -> Compare {
        Compare { rows, ..Compare::default() }
    }

    /// An engine is still hearing.
    pub fn hearing(&self) -> bool {
        self.rows.iter().any(|row| row.stage == Stage::Hearing)
    }

    /// The words row `at` heard, each with whether another engine did not hear it, or not as often.
    pub fn words(&self, at: usize) -> Vec<(&str, bool)> {
        let plain = |text: &str| text.split_whitespace().map(plain).collect::<Vec<_>>();
        let heard = |row: &Row| match &row.stage {
            Stage::Heard { text, .. } => Some(plain(text)),
            _ => None,
        };
        let all: Vec<_> = self.rows.iter().filter_map(heard).collect();
        let Some(Stage::Heard { text, .. }) = self.rows.get(at).map(|row| &row.stage) else { return Vec::new() };
        let mine = plain(text);
        let times = |words: &[String], word: &str| words.iter().filter(|w| *w == word).count();
        let odd = |at: usize| {
            let (word, nth) = (&mine[at], times(&mine[..=at], &mine[at]));
            !word.is_empty() && all.iter().any(|heard| times(heard, word) < nth)
        };
        text.split_whitespace().enumerate().map(|(at, word)| (word, odd(at))).collect()
    }

    fn row(&mut self, engine: Engine) -> Option<&mut Row> {
        self.rows.iter_mut().find(|row| row.engine == engine)
    }

    /// The clip in and no engine hearing (each is timed alone): those ready hear it.
    fn hear(&mut self) -> Option<Do> {
        if !self.recorded || self.hearing() {
            return None;
        }
        let ready = self.rows.iter_mut().filter(|row| row.stage == Stage::Ready);
        let engines: Vec<_> = ready
            .map(|row| {
                row.stage = Stage::Hearing;
                row.engine
            })
            .collect();
        (!engines.is_empty()).then(|| Do::Hear { id: self.id.clone(), engines })
    }

    /// Stops recording, if it does.
    pub fn stop(&mut self) -> Option<Do> {
        let on = self.mic == Mic::On;
        on.then(|| self.mic = Mic::Closing).map(|()| Do::Stop)
    }

    /// Carries out `act` while open (`Open` and `Close` are the model's).
    pub fn act(&mut self, act: Act) -> Option<Do> {
        match act {
            Act::Talk { .. } if self.mic != Mic::Off => self.stop(),
            Act::Talk { id } if !self.hearing() => {
                (self.id, self.mic, self.recorded, self.why) = (id.clone(), Mic::On, false, None);
                self.rows.iter_mut().filter(|row| row.hears()).for_each(|row| row.stage = Stage::Ready);
                Some(Do::Record { id })
            }
            Act::Recorded { id, why } if id == self.id && self.mic != Mic::Off => {
                (self.mic, self.recorded, self.why) = (Mic::Off, why.is_none(), why);
                self.hear()
            }
            Act::Heard { id, engine, said } if id == self.id => {
                let row = self.row(engine).filter(|row| row.stage == Stage::Hearing)?;
                row.stage = match said {
                    Ok((text, ms)) => Stage::Heard { text, ms },
                    Err(why) => Stage::Failed(why),
                };
                // One downloaded meanwhile is next.
                self.hear()
            }
            Act::Fetch { engine } => {
                let row = self.row(engine)?;
                let Stage::Missing { megabytes } = row.stage else { return None };
                row.stage = Stage::Fetching { megabytes };
                Some(Do::Fetch { engine })
            }
            Act::Fetched { engine, why } => {
                let row = self.row(engine)?;
                let Stage::Fetching { megabytes } = row.stage else { return None };
                match why {
                    None => row.stage = Stage::Ready,
                    Some(why) => {
                        row.stage = Stage::Missing { megabytes };
                        self.why = Some(why);
                    }
                }
                self.hear()
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Effect, Model, Origin};

    fn row(engine: Engine, stage: Stage) -> Row {
        Row { engine, model: String::new(), used: false, stage }
    }

    fn open() -> Model {
        let mut m = Model::default();
        let rows = vec![
            row(Engine::Apple, Stage::Ready),
            row(Engine::Whisper, Stage::Missing { megabytes: 574 }),
            row(Engine::Parakeet, Stage::Ready),
        ];
        user(&mut m, Act::Open { rows });
        m
    }

    fn user(m: &mut Model, act: Act) -> Vec<Effect> {
        m.update(Action::SpeechCompare(act).sent_by(Origin::User))
    }

    fn system(m: &mut Model, act: Act) -> Vec<Effect> {
        m.update(Action::SpeechCompare(act).sent_by(Origin::System))
    }

    fn talk(id: &str) -> Act {
        Act::Talk { id: id.into() }
    }

    fn does(d: Do) -> Vec<Effect> {
        vec![Effect::SpeechCompare(d)]
    }

    fn heard(engine: Engine, text: &str) -> Act {
        Act::Heard { id: "a".into(), engine, said: Ok((text.into(), 200)) }
    }

    #[test]
    fn one_recording_is_heard_by_each_engine_that_can_and_their_differences_marked() {
        let mut m = open();
        assert_eq!(user(&mut m, talk("a")), does(Do::Record { id: "a".into() }));
        assert_eq!(user(&mut m, talk("b")), does(Do::Stop));
        let engines = vec![Engine::Apple, Engine::Parakeet];
        let recorded = Act::Recorded { id: "a".into(), why: None };
        assert_eq!(system(&mut m, recorded), does(Do::Hear { id: "a".into(), engines }));
        // Not again until each has answered.
        assert_eq!(user(&mut m, talk("c")), []);
        system(&mut m, heard(Engine::Apple, "List all the vials."));
        system(&mut m, heard(Engine::Parakeet, "list all the files"));
        let compare = m.speech_compare.as_ref().unwrap();
        assert_eq!(compare.words(0), [("List", false), ("all", false), ("the", false), ("vials.", true)]);
        assert_eq!(compare.words(2)[3], ("files", true));
        // A word said twice, heard once by the other.
        let mut twice = compare.clone();
        twice.rows[0].stage = Stage::Heard { text: "yes yes".into(), ms: 1 };
        twice.rows[2].stage = Stage::Heard { text: "Yes.".into(), ms: 1 };
        assert_eq!(twice.words(0), [("yes", false), ("yes", true)]);
        // One downloaded now hears the same clip, alone.
        assert_eq!(user(&mut m, Act::Fetch { engine: Engine::Whisper }), does(Do::Fetch { engine: Engine::Whisper }));
        let fetched = Act::Fetched { engine: Engine::Whisper, why: None };
        assert_eq!(system(&mut m, fetched), does(Do::Hear { id: "a".into(), engines: vec![Engine::Whisper] }));
        assert_eq!(user(&mut m, Act::Close), does(Do::End));
        assert!(m.speech_compare.is_none());
    }

    /// A download that ends while another engine hears waits for it: each is timed alone.
    #[test]
    fn an_engine_downloaded_meanwhile_hears_next() {
        let mut m = open();
        user(&mut m, Act::Fetch { engine: Engine::Whisper });
        user(&mut m, talk("a"));
        user(&mut m, talk("b"));
        system(&mut m, Act::Recorded { id: "a".into(), why: None });
        assert_eq!(system(&mut m, Act::Fetched { engine: Engine::Whisper, why: None }), []);
        assert_eq!(system(&mut m, heard(Engine::Apple, "x")), []);
        let next = Do::Hear { id: "a".into(), engines: vec![Engine::Whisper] };
        assert_eq!(system(&mut m, heard(Engine::Parakeet, "x")), does(next));
    }

    /// What the shell heard lands whatever else has the keyboard, and the conversation gives it up.
    #[test]
    fn its_news_lands_under_the_quit_question() {
        let mut m = Model::default();
        let terminal = crate::model::Kind::Terminal;
        m.update(Action::Split { axis: crate::layout::Axis::Right, kind: terminal }.sent_by(Origin::User));
        let pane = m.focused.expect("a terminal");
        m.talk = Some(crate::talk::Talk { task: crate::talk::Subject::Task(1), open: true, keys: true });
        m.speech_compare_act(Act::Open { rows: vec![row(Engine::Apple, Stage::Ready)] }, &mut Vec::new());
        assert!(m.talk.as_ref().is_some_and(|talk| !talk.keys));
        user(&mut m, talk("a"));
        let running = crate::model::Running { pane, program: Some("sleep".into()), background: false };
        m.update(Action::QuitAsked { running: vec![running] }.sent_by(Origin::User));
        assert!(m.confirm.is_some());
        let hears = system(&mut m, Act::Recorded { id: "a".into(), why: None });
        assert_eq!(hears, does(Do::Hear { id: "a".into(), engines: vec![Engine::Apple] }));
        system(&mut m, heard(Engine::Apple, "x"));
        assert!(!m.speech_compare.as_ref().unwrap().hearing());
    }

    #[test]
    fn a_failure_says_why_and_may_be_tried_again() {
        let mut m = open();
        user(&mut m, Act::Fetch { engine: Engine::Whisper });
        system(&mut m, Act::Fetched { engine: Engine::Whisper, why: Some("no network".into()) });
        let compare = m.speech_compare.as_ref().unwrap();
        assert_eq!(
            (compare.why.as_deref(), &compare.rows[1].stage),
            (Some("no network"), &Stage::Missing { megabytes: 574 })
        );
        user(&mut m, talk("a"));
        assert_eq!(system(&mut m, Act::Recorded { id: "a".into(), why: Some("no microphone".into()) }), []);
        assert_eq!(m.speech_compare.as_ref().unwrap().why.as_deref(), Some("no microphone"));
        assert_eq!(user(&mut m, talk("b")), does(Do::Record { id: "b".into() }));
        // A late answer of the clip before is no answer of this one.
        system(&mut m, heard(Engine::Apple, "old"));
        assert_eq!(m.speech_compare.as_ref().unwrap().rows[0].stage, Stage::Ready);
    }

    /// The microphone is the user's: no client opens it, one at a time has it, and the Curtain ends it.
    #[test]
    fn the_microphone_is_the_users_alone_and_one_at_a_time() {
        let mut m = open();
        for act in [talk("a"), Act::Close] {
            assert_eq!(m.refusal(&Action::SpeechCompare(act), Origin::Socket), Some(USERS_ALONE));
        }
        assert_eq!(m.refusal(&Action::SpeechCompare(heard(Engine::Apple, "x")), Origin::Socket), Some(USERS_ALONE));
        user(&mut m, talk("a"));
        let said = m.update(Action::SayToggle { id: "d".into(), at: 1 }.sent_by(Origin::User));
        assert!(said.contains(&Effect::SpeechCompare(Do::Stop)), "{said:?}");
        system(&mut m, Act::Recorded { id: "a".into(), why: None });
        for engine in [Engine::Apple, Engine::Parakeet] {
            system(&mut m, heard(engine, "x"));
        }
        assert_eq!(user(&mut m, talk("b")), [Effect::Notice { text: DICTATING.into() }]);
        let drawn = m.update(Action::CurtainDraw { now: 1, seed: 1 }.sent_by(Origin::User));
        assert!(m.speech_compare.is_none() && drawn.contains(&Effect::SpeechCompare(Do::End)), "{drawn:?}");
    }
}
