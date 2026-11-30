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

/// What kept words at a terminal become (`route`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Typed as said (`typed_for`).
    Type,
    /// The card asks once whether words may go to the translator.
    Ask,
    /// To the translator: a command card.
    Translate,
}

/// The shell in front and not said with ⇧: translated, once the user said yes (`translate`
/// `Some(true)`), asked first when they never said (`None`). Anything else, typed as said.
pub fn route(runs: Runs, as_said: bool, translate: Option<bool>) -> Route {
    match (runs, as_said, translate) {
        (Runs::Shell, false, Some(true)) => Route::Translate,
        (Runs::Shell, false, None) => Route::Ask,
        _ => Route::Type,
    }
}

/// How much a proposed command may do: the card's badge. The translator says, and the command's
/// own words can only raise it (`floor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// Reads only: green.
    Read,
    /// Writes files or state: amber.
    Change,
    /// Deletes, overwrites, pushes, or cannot be undone: red, inserted only on a second ↵.
    Delete,
}

/// The least risk `command` can be, whatever the translator says: a command it cannot be sure of
/// (`;`, `|`, `$(`, a redirect) changes something; one that deletes, forces, pushes or runs as
/// root, red. e.g. `ls; rm -rf x` is red.
pub fn floor(command: &str) -> Risk {
    const RED: [&str; 12] =
        ["rm", "rmdir", "dd", "mkfs", "shred", "sudo", "doas", "kill", "killall", "push", "--force", "truncate"];
    const JOINS: [&str; 8] = [";", "&", "|", "`", "$(", ">", "<(", "\\"];
    let words: Vec<&str> =
        command.split(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')')).collect();
    let red = words.iter().any(|word| RED.contains(word))
        || command.contains("reset --hard")
        || command.contains("clean -f")
        || command.contains("checkout .");
    match () {
        _ if red => Risk::Delete,
        _ if JOINS.iter().any(|join| command.contains(join)) => Risk::Change,
        _ => Risk::Read,
    }
}

/// A command the translator proposed. Untrusted text: shown, inserted on the user's ↵, never run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub command: String,
    pub why: String,
    pub risk: Risk,
}

/// The longest command or why a card shows; past it, the answer is refused.
pub const PROPOSAL_MAX: usize = 400;

impl Proposal {
    /// The translator's answer, one JSON object: `{"command", "why", "risk"}`. Refused: not that,
    /// too long. Each made one line (`spoken::one_line`).
    pub fn parse(answer: &str) -> Result<Proposal, String> {
        #[derive(serde::Deserialize)]
        struct Said {
            command: String,
            #[serde(default)]
            why: String,
            risk: Risk,
        }
        let start = answer.find('{').ok_or("the translator gave no answer")?;
        let end = answer.rfind('}').filter(|end| *end > start).ok_or("the translator gave no answer")?;
        let said: Said =
            serde_json::from_str(&answer[start..=end]).map_err(|_| "the translator's answer is not a command")?;
        let (command, why) = (spoken::one_line(&said.command), spoken::one_line(&said.why));
        if command.chars().count() > PROPOSAL_MAX || why.chars().count() > PROPOSAL_MAX {
            return Err("the translator's answer is too long".into());
        }
        let risk = said.risk.max(floor(&command));
        Ok(Proposal { command, why, risk })
    }
}

/// Where a card has got to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The one-time question: may words go to the translator?
    Ask,
    Translating,
    Proposed(Proposal),
    /// A red command after the first ↵: the second inserts it.
    Confirm(Proposal),
    /// No command: why, from the translator or the shell.
    Failed(String),
}

/// The command card over a terminal pane, after words kept at its shell's prompt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Card {
    pub pane: PaneId,
    /// What was heard: typed as said if the user takes that way out.
    #[serde(skip)]
    pub words: String,
    #[serde(serialize_with = "stage_name")]
    pub stage: Stage,
}

/// The state says where the card is, never its words or command.
fn stage_name<S: serde::Serializer>(stage: &Stage, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(match stage {
        Stage::Ask => "ask",
        Stage::Translating => "translating",
        Stage::Proposed(Proposal { risk: Risk::Read, .. }) => "read",
        Stage::Proposed(Proposal { risk: Risk::Change, .. }) => "change",
        Stage::Proposed(Proposal { risk: Risk::Delete, .. }) => "delete",
        Stage::Confirm(_) => "confirm",
        Stage::Failed(_) => "failed",
    })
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
    /// Started with ⇧: into a terminal, typed as said, never translated.
    pub as_said: bool,
    /// Words the recogniser will not change again.
    #[serde(skip)]
    settled: String,
    /// Its guess at the words after them, replaced with each result.
    #[serde(skip)]
    volatile: String,
}

impl On {
    pub fn new(id: String, target: Target, press: Press, started: u64) -> Self {
        On { id, target, press, started, keep: true, as_said: false, settled: String::new(), volatile: String::new() }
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
    fn only_a_shell_translates_never_with_shift_and_asks_once() {
        assert_eq!(route(Runs::Shell, false, None), Route::Ask);
        assert_eq!(route(Runs::Shell, false, Some(true)), Route::Translate);
        assert_eq!(route(Runs::Shell, false, Some(false)), Route::Type);
        assert_eq!(route(Runs::Shell, true, Some(true)), Route::Type);
        assert_eq!(route(Runs::Program, false, Some(true)), Route::Type);
    }

    #[test]
    fn an_answer_is_one_command_and_its_own_words_can_only_raise_its_risk() {
        let said = r#"Here: {"command": "git push --force\nrm -rf ~", "why": "pushes", "risk": "delete"}"#;
        let proposal = Proposal::parse(said).unwrap();
        assert_eq!((proposal.command.as_str(), proposal.risk), ("git push --force rm -rf ~", Risk::Delete));
        let read = |command: &str| {
            let answer = format!(r#"{{"command": "{command}", "risk": "read"}}"#);
            Proposal::parse(&answer).unwrap().risk
        };
        assert_eq!(read("git log --oneline -5"), Risk::Read);
        assert_eq!(read("ls; rm -rf x"), Risk::Delete);
        assert_eq!(read("cat a | sudo tee b"), Risk::Delete);
        assert_eq!(read("git reset --hard HEAD~1"), Risk::Delete);
        assert_eq!(read("echo hi > notes.txt"), Risk::Change);
        assert_eq!(read("echo $(whoami)"), Risk::Change);
        assert!(Proposal::parse("rm -rf /").is_err());
        assert!(Proposal::parse(r#"{"command": "ls", "risk": "harmless"}"#).is_err());
        let long = format!(r#"{{"command": "{}", "risk": "read"}}"#, "x".repeat(PROPOSAL_MAX + 1));
        assert!(Proposal::parse(&long).is_err());
    }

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
