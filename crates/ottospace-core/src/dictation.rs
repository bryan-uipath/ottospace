//! Dictation: the user's words into the box that had the keyboard (`docs/ai/dictation.md`).
//! Right Option held alone talks and its release inserts; a tap goes hands-free. Pure: the
//! gesture, the target, the words heard. The words are never in the state.

use serde::Serialize;

use crate::model::PaneId;
use crate::spoken;
use crate::talk::Subject;

/// A client neither opens the user's microphone nor ends what they are saying.
pub const USERS_ALONE: &str = "only the user dictates";
/// What was heard, and that the mic closed, is ottospace's to say.
pub const SHELLS_ALONE: &str = "only ottospace says what it heard";
/// The key went down with no box to take the words.
pub const NO_TARGET: &str = "focus a terminal, the new-task box or a reply to dictate";

/// Shorter is a tap (hands-free); longer is held, and its release inserts.
pub const HOLD_MS: u64 = 300;

/// Where the words go: fixed when the key goes down, not where the keyboard moves after.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// The new-task box.
    Compose,
    /// The reply box of the conversation on show.
    Reply(Subject),
    /// A terminal pane: its words pasted when kept, never with a ↵.
    Terminal(PaneId),
}

/// What runs in a terminal, as far as dictation tells: what the words become.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runs {
    /// The shell itself, in front: a command line.
    Shell,
    /// Anything else (`claude`, `codex`, an editor): prose.
    Program,
}

/// The kept `words` as typed into a terminal running `runs`: a shell's line with its spoken
/// symbols (`spoken::as_typed`), else prose. One line either way.
pub fn typed_for(words: &str, runs: Runs) -> String {
    match runs {
        Runs::Shell => spoken::as_typed(words),
        Runs::Program => spoken::one_line(words),
    }
}

/// Where the gesture has got to. In the state: `held`, `hands_free` or `closing`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// The key is down since `since` (ms): its release decides.
    Held { since: u64 },
    /// Tapped: listening until a second tap, ✓, or silence.
    HandsFree,
    /// Stopped: the mic is closing, its last words still to come (`DictateClosed`).
    Closing,
}

impl Serialize for Press {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match self {
            Press::Held { .. } => "held",
            Press::HandsFree => "hands_free",
            Press::Closing => "closing",
        })
    }
}

/// Why the shell ended it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Hands-free, and nothing said for a while: the words are kept.
    Silence,
    /// ottospace's window lost the keyboard: the words are kept.
    FocusLost,
    /// The mic or the recogniser could not go on: the shell, which knows why, says so; the words
    /// are kept.
    Failed,
}

/// A dictation on. In the state: its target, gesture and start, never its words.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct On {
    #[serde(skip)]
    pub id: String,
    pub target: Target,
    pub press: Press,
    #[serde(rename = "started_ms")]
    pub started: u64,
    /// Its words go in when it closes: false once Esc, or its box closing, dropped them.
    #[serde(skip)]
    pub keep: bool,
    /// Words the recogniser will not change again.
    #[serde(skip)]
    settled: String,
    /// Its guess at the words after them, replaced with each result.
    #[serde(skip)]
    volatile: String,
}

impl On {
    pub fn new(id: String, target: Target, press: Press, started: u64) -> Self {
        On { id, target, press, started, keep: true, settled: String::new(), volatile: String::new() }
    }

    /// A result: `settled` words join those before; `volatile` replaces the last guess.
    pub fn heard(&mut self, settled: &str, volatile: &str) {
        self.settled = joined(self.settled.chars().last(), settled, &self.settled);
        self.volatile = volatile.trim().to_string();
    }

    /// The settled words, then the guess, as one line. E.g. "fix the" + "bug" → "fix the bug".
    pub fn words(&self) -> String {
        joined(self.settled.chars().last(), &self.volatile, &self.settled)
    }

    /// The settled words alone, drawn plain (the guess is drawn dim).
    pub fn settled(&self) -> &str {
        &self.settled
    }

    /// The guess alone.
    pub fn volatile(&self) -> &str {
        &self.volatile
    }
}

/// `before` with `words` after it, a space between unless `before` ends in one (`last`) or is
/// empty. E.g. ("ask", "it now") → "ask it now"; ("ask ", "it") → "ask it".
pub fn joined(last: Option<char>, words: &str, before: &str) -> String {
    let words = words.trim();
    match last {
        _ if words.is_empty() => before.to_string(),
        Some(c) if !c.is_whitespace() => format!("{before} {words}"),
        _ => format!("{before}{words}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shell_takes_a_command_line_and_a_program_takes_prose() {
        let said = "Git status, dash s.";
        assert_eq!(typed_for(said, Runs::Shell), "git status -s");
        assert_eq!(typed_for("Fix the\nlogin bug.", Runs::Program), "Fix the login bug.");
    }

    #[test]
    fn settled_words_join_and_the_guess_is_replaced() {
        let mut on = On::new("d".into(), Target::Compose, Press::HandsFree, 0);
        on.heard("", "fix");
        on.heard("", "fix the");
        assert_eq!(on.words(), "fix the");
        on.heard("Fix the", "bug");
        on.heard("bug.", "");
        assert_eq!((on.settled(), on.volatile()), ("Fix the bug.", ""));
        on.heard("", " Then ");
        assert_eq!(on.words(), "Fix the bug. Then");
    }

    #[test]
    fn joined_puts_one_space_between() {
        assert_eq!(joined(None, " ask it ", ""), "ask it");
        assert_eq!(joined(Some('k'), "it", "ask"), "ask it");
        assert_eq!(joined(Some(' '), "it", "ask "), "ask it");
        assert_eq!(joined(Some('k'), "  ", "ask"), "ask");
    }
}
