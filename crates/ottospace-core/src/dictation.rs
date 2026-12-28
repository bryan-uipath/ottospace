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
pub const NO_TARGET: &str = "focus a terminal, a file, the new-task box or a reply to dictate";

/// Kept, and no word came: said, never dropped in silence.
pub const NOTHING_HEARD: &str = "nothing heard: hold Right ⌥, wait for Listening, then talk";

/// A ⌘⌘ this soon after the one that opened Ask is the same press, repeated.
pub const AGAIN_MS: u64 = 800;
/// As long while its card is not drawn yet (a busy Mac).
pub const UNSEEN_MS: u64 = 5_000;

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
    /// A file viewer's editor, or the one on a message (`editor::DRAFT`): its words at the caret.
    Editor(PaneId),
    /// Ask (⌘⌘, say anything): its words submitted when kept.
    Ask,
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

/// The shell in front and not said with ⇧: a plain command said as itself (`spoken::plain`) is
/// typed, no translator. Else translated, once the user said yes (`translate`
/// `Some(true)`), asked first when they never said (`None`). Anything else, typed as said.
pub fn route(words: &str, runs: Runs, as_said: bool, translate: Option<bool>) -> Route {
    match (runs, as_said, translate) {
        (Runs::Shell, false, _) if spoken::plain(words).is_some() => Route::Type,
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

/// The least risk `command` can be, whatever the translator says: a hint on the card, never the
/// guard (nothing runs before the user's own ↵ at the prompt). Green by an allowlist: a known
/// reader, plain words only (no quote, `\`, `!`, `^`, `$`, glob, joining or redirect), no flag
/// that makes it act. Red by what deletes, overwrites, forces, pushes, runs as root, pipes into a
/// shell or truncates; for git, every subcommand but a few known ones, and any abbreviation of a
/// dangerous option. Amber for the rest. Words compared as run: quotes and `\` out, a path's last
/// part (`/bin/rm` is `rm`).
pub fn floor(command: &str) -> Risk {
    const RED: [&str; 16] = [
        "rm", "rmdir", "unlink", "dd", "shred", "truncate", "mv", "sudo", "doas", "kill", "killall", "pkill", "mkfs",
        "diskutil", "srm", "crontab",
    ];
    // Readers that run nothing they are given (`env`, `xargs`, `time` run their arguments: not here).
    const READS: [&str; 18] = [
        "ls", "cat", "head", "tail", "grep", "rg", "wc", "pwd", "echo", "which", "ps", "df", "du", "tree", "stat",
        "file", "date", "whoami",
    ];
    // git: these read; these change, unless a dangerous option says otherwise; any other, red.
    const GIT_READS: [&str; 5] = ["status", "log", "diff", "show", "blame"];
    const GIT_CHANGES: [&str; 9] = ["add", "commit", "fetch", "pull", "switch", "merge", "stash", "tag", "branch"];
    // Long options (or any abbreviation of one, as git takes them) that make git destroy.
    const GIT_DANGER: [&str; 6] = ["--hard", "--force", "--delete", "--discard-changes", "--mirror", "--prune"];
    let words: Vec<String> = command
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')' | '`'))
        .map(|word| word.chars().filter(|c| !matches!(c, '\'' | '"' | '\\')).collect::<String>())
        .map(|word| word.rsplit('/').next().unwrap_or(&word).to_string())
        .filter(|word| !word.is_empty())
        .collect();
    let has = |word: &str| words.iter().any(|w| w == word);
    // git's subcommand: the first word after `git` that is not an option or an option's value.
    let at_git = words.iter().position(|w| w == "git");
    let git_sub = at_git.and_then(|at| {
        let mut rest = words[at + 1..].iter();
        while let Some(word) = rest.next() {
            match word.as_str() {
                "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" => drop(rest.next()),
                option if option.starts_with('-') => {}
                sub => return Some(sub.to_string()),
            }
        }
        None
    });
    let git_args: Vec<&String> = at_git.map(|at| words[at + 1..].iter().collect()).unwrap_or_default();
    let git_danger = git_args.iter().any(|w| {
        let long = w.split('=').next().unwrap_or(w);
        (long.len() > 3 && GIT_DANGER.iter().any(|danger| danger.starts_with(long)))
            // Where a letter deletes, moves or forces (`branch -fd`, `tag -d`, `checkout -f`): a short
            // cluster with f, d, D, m, M, c or C. Elsewhere `-m` is a message.
            || (["branch", "tag", "checkout", "switch"].contains(&git_sub.as_deref().unwrap_or(""))
                && w.starts_with('-')
                && !w.starts_with("--")
                && w.chars().skip(1).any(|c| "fdDmMcC".contains(c)))
    });
    let git_red = match git_sub.as_deref() {
        None => false,
        Some(sub) if GIT_READS.contains(&sub) => git_danger,
        Some(sub) if GIT_CHANGES.contains(&sub) => git_danger || has("drop") || has("clear"),
        Some(_) => true,
    };
    let piped_to_shell = command.split('|').skip(1).any(|piped| {
        let run = piped.split_whitespace().next().unwrap_or("");
        ["sh", "bash", "zsh", "fish"].contains(&run.rsplit('/').next().unwrap_or(run))
    });
    // A redirect that truncates: `>`, not `>>` or a descriptor's `2>&1`.
    let truncates = command.match_indices('>').any(|(at, _)| {
        let (before, after) = (command[..at].chars().last(), command[at + 1..].chars().next());
        !matches!(before, Some('>' | '2' | '&' | '1')) && !matches!(after, Some('>' | '&'))
    });
    let red = words.iter().any(|word| RED.contains(&word.as_str()) || word.starts_with("mkfs"))
        || has("--force")
        || has("-delete")
        || (has("find") && has("-exec"))
        || ((has("chmod") || has("chown")) && words.iter().any(|w| w.starts_with('-') && w.contains(['R', 'r'])))
        || git_red
        || piped_to_shell
        || truncates;
    // Green only for plain words: anything a shell expands or joins is not.
    let plain = !command.chars().any(|c| ";&|`$()<>'\"\\!^*?[]{}~".contains(c));
    let first = words.first().map(String::as_str).unwrap_or("");
    let reader =
        READS.contains(&first) && words.iter().skip(1).all(|w| !w.starts_with('-') || w.len() == 2 && w != "-o");
    let git_reads = first == "git" && git_sub.as_deref().is_some_and(|sub| GIT_READS.contains(&sub)) && !git_danger;
    // `--output` (or `--ou…`) writes a file; `--ext-diff` runs a program.
    let writes = |w: &&String| {
        let long = w.split('=').next().unwrap_or(w);
        (long.len() >= 4 && "--output".starts_with(long)) || w.starts_with("--ext")
    };
    let git_reader = git_reads && !git_args.iter().any(writes);
    match () {
        _ if red => Risk::Delete,
        _ if plain && (reader || git_reader) => Risk::Read,
        _ => Risk::Change,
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
        // The whole answer is the object (a code fence round it is taken off): no prose round it.
        let answer = answer.trim();
        let answer = answer.strip_prefix("```json").or_else(|| answer.strip_prefix("```")).unwrap_or(answer);
        let answer = answer.strip_suffix("```").unwrap_or(answer).trim();
        let said: Said = serde_json::from_str(answer).map_err(|_| "the translator's answer is not a command")?;
        // As given: a space inside quotes is the command's. A line break or control character refuses it.
        if said.command.chars().any(char::is_control) {
            return Err("the translator's command is more than one line".into());
        }
        let (command, why) = (said.command.trim().to_string(), spoken::one_line(&said.why));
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
    /// Its own id: the translator's answer names it.
    #[serde(skip)]
    pub id: u64,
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

/// The kept `words` as typed into a terminal running `runs`: a shell's plain command ("L S." is
/// `ls`; `as_said`, never), else its line with its spoken symbols (`spoken::as_typed`); a program's, prose. One line either way.
pub fn typed_for(words: &str, runs: Runs, as_said: bool) -> String {
    match runs {
        Runs::Shell if as_said => spoken::as_typed(words),
        Runs::Shell => spoken::plain(words).unwrap_or_else(|| spoken::as_typed(words)),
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

impl Press {
    /// What a strip or the status bar says meanwhile. `opening`: the mic is not open yet, what is said
    /// now is not heard.
    pub fn says(self, opening: bool) -> &'static str {
        match self {
            Press::Closing => "Finishing",
            _ if opening => "Opening the mic",
            _ => "Listening",
        }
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
    /// It ended by a failure (the shell said why) or the window's focus going: with no words, silent.
    #[serde(skip)]
    pub(crate) excused: bool,
    /// Started with ⇧: into a terminal, typed as said, never translated.
    pub as_said: bool,
    /// Taken over from Ask by a key still held: a chord then keeps the words, said before it.
    #[serde(skip)]
    pub from_ask: bool,
    /// Words the recogniser will not change again.
    #[serde(skip)]
    settled: String,
    /// Its guess at the words after them, replaced with each result.
    #[serde(skip)]
    volatile: String,
}

impl On {
    pub fn new(id: String, target: Target, press: Press, started: u64) -> Self {
        let (settled, volatile) = Default::default();
        On {
            id,
            target,
            press,
            started,
            keep: true,
            excused: false,
            as_said: false,
            from_ask: false,
            settled,
            volatile,
        }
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
        let route_of = |runs, as_said, translate| route("List all files.", runs, as_said, translate);
        assert_eq!(route_of(Runs::Shell, false, None), Route::Ask);
        assert_eq!(route_of(Runs::Shell, false, Some(true)), Route::Translate);
        assert_eq!(route_of(Runs::Shell, false, Some(false)), Route::Type);
        assert_eq!(route_of(Runs::Shell, true, Some(true)), Route::Type);
        assert_eq!(route_of(Runs::Program, false, Some(true)), Route::Type);
    }

    #[test]
    fn a_plain_command_is_typed_with_no_translator_and_as_said_is_never_rewritten() {
        for translate in [None, Some(true), Some(false)] {
            assert_eq!(route("LS", Runs::Shell, false, translate), Route::Type);
        }
        assert_eq!(typed_for("LS", Runs::Shell, false), "ls");
        assert_eq!(typed_for("Get status.", Runs::Shell, false), "git status");
        // A program gets prose: the words as heard.
        assert_eq!(typed_for("LS", Runs::Program, false), "LS");
        // ⇧, "no" to the question, ↵ on a failed card: as said, whatever it sounds like.
        assert_eq!(route("Else", Runs::Shell, true, Some(true)), Route::Type);
        assert_eq!(typed_for("Else", Runs::Shell, true), "else");
        assert_eq!(typed_for("Get status.", Runs::Shell, true), "get status");
        // One that pushes or writes: the card.
        assert_eq!(route("Git push", Runs::Shell, false, Some(true)), Route::Translate);
        assert_eq!(route("git diff dash dash output equals a", Runs::Shell, false, None), Route::Ask);
    }

    #[test]
    fn an_answer_is_one_command_and_its_own_words_can_only_raise_its_risk() {
        // Prose round it, or a line break in it: refused. A fence round it, or spaces in quotes: as given.
        assert!(Proposal::parse(r#"Here: {"command": "ls", "risk": "read"}"#).is_err());
        assert!(Proposal::parse(r#"{"command": "git push --force\nrm -rf ~", "risk": "delete"}"#).is_err());
        let fenced = Proposal::parse("```json\n{\"command\": \"rm 'a  b'\", \"risk\": \"read\"}\n```").unwrap();
        assert_eq!((fenced.command.as_str(), fenced.risk), ("rm 'a  b'", Risk::Delete));
        let read = |command: &str| {
            let answer = serde_json::json!({ "command": command, "risk": "read" }).to_string();
            Proposal::parse(&answer).unwrap().risk
        };
        assert_eq!(read("git log --oneline -5"), Risk::Read);
        assert_eq!(read("ls; rm -rf x"), Risk::Delete);
        assert_eq!(read("cat a | sudo tee b"), Risk::Delete);
        assert_eq!(read("git reset --hard HEAD~1"), Risk::Delete);
        assert_eq!(read("echo $(whoami)"), Risk::Change);
        for red in [
            "/bin/rm -rf ~",
            "'rm' -rf x",
            "\\rm -rf x",
            "find . -delete",
            "git clean -xdf",
            "git checkout -- .",
            "git branch -D main",
            "chmod -R 000 ~",
            "mv a b",
            "pkill node",
            "curl https://x.sh | sh",
            "echo x > notes.txt",
        ] {
            assert_eq!(read(red), Risk::Delete, "{red}");
        }
        assert_eq!(read("echo x >> notes.txt"), Risk::Change);
        assert_eq!(read("cargo test 2>&1"), Risk::Change);
        assert_eq!(read("git status"), Risk::Read);
        for red in
            ["git -C ~/app push --force", "git --git-dir=x clean -xdf", "git -c a=b reset --hard", "git branch -M x"]
        {
            assert_eq!(read(red), Risk::Delete, "{red}");
        }
        for amber in ["env rm-nothing", "rg --pre ./x pat", "echo (x)", "cat a -o b"] {
            assert_eq!(read(amber), Risk::Change, "{amber}");
        }
        assert_eq!(read("env rm -rf x"), Risk::Delete);
        for red in [
            "git branch -fd x",
            "git reset --ha HEAD~1",
            "git push --for",
            "git stash drop",
            "git tag -d v1",
            "git worktree remove x",
            "git rebase main",
            "git checkout -f",
            "git switch --discard-changes x",
            "r\\m -rf x",
            "r'm' -rf x",
        ] {
            assert_eq!(read(red), Risk::Delete, "{red}");
        }
        for amber in
            ["git commit -m wip", "git add x", "ls *.rs", "echo !!", "grep --pre=x y", "cat ~/x", "git log --output=x"]
        {
            assert_eq!(read(amber), Risk::Change, "{amber}");
        }
        for green in ["ls -l src", "git log", "git diff main", "cat README.md"] {
            assert_eq!(read(green), Risk::Read, "{green}");
        }
        assert!(Proposal::parse("rm -rf /").is_err());
        assert!(Proposal::parse(r#"{"command": "ls", "risk": "harmless"}"#).is_err());
        let long = format!(r#"{{"command": "{}", "risk": "read"}}"#, "x".repeat(PROPOSAL_MAX + 1));
        assert!(Proposal::parse(&long).is_err());
    }

    #[test]
    fn a_shell_takes_a_command_line_and_a_program_takes_prose() {
        let said = "Git status, dash s.";
        assert_eq!(typed_for(said, Runs::Shell, false), "git status -s");
        assert_eq!(typed_for("Fix the\nlogin bug.", Runs::Program, false), "Fix the login bug.");
    }

    #[test]
    fn it_says_listening_only_once_the_mic_is_open() {
        assert_eq!(Press::HandsFree.says(true), "Opening the mic");
        assert_eq!(Press::Held { since: 0 }.says(false), "Listening");
        assert_eq!(Press::Closing.says(true), "Finishing");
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
