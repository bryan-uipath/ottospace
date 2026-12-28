//! Whether the user's words ask a question, ask for work, or may be either. English, by its first
//! words and its `?`: a request in a question's form ("can you fix the login?") is a request. What is
//! not plainly either is `Unsure`: held for a yes (`Model::say_decided`), never started or refused.

use super::remote_say::lower_words;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Request,
    Unsure,
    Question,
}

const FILLERS: [&str; 16] = [
    "hey", "hi", "ok", "okay", "so", "um", "uh", "well", "and", "but", "also", "actually", "now", "oh", "quick",
    "question",
];
const WH: [&str; 8] = ["what", "when", "where", "who", "whose", "which", "why", "how"];
const BE: [&str; 4] = ["is", "are", "was", "were"];
const DOES: [&str; 4] = ["does", "did", "has", "had"];
const MODALS: [&str; 6] = ["can", "could", "would", "will", "should", "shall"];
/// Who a question or a wish is about.
const SUBJECTS: [&str; 7] = ["i", "you", "we", "they", "he", "she", "it"];
/// What a request says, after "and" or a comma.
const VERBS: [&str; 35] = [
    "fix",
    "make",
    "add",
    "change",
    "move",
    "remove",
    "delete",
    "update",
    "rename",
    "write",
    "create",
    "build",
    "start",
    "stop",
    "tell",
    "send",
    "file",
    "open",
    "close",
    "split",
    "put",
    "set",
    "turn",
    "use",
    "run",
    "bump",
    "revert",
    "clean",
    "try",
    "merge",
    "show",
    "let's",
    "look",
    "investigate",
    "check",
];

/// What `words` are, a sentence at a time: one of each kind may be either.
pub(super) fn form(words: &str) -> Form {
    let forms: Vec<Form> = sentences(words).into_iter().filter_map(|(said, asks)| one(said, asks)).collect();
    match forms.first() {
        Some(first) if forms.iter().all(|form| form == first) => *first,
        Some(_) => Form::Unsure,
        None => Form::Request,
    }
}

/// The words speak of a task by what it is about: "the one about the token cache", "the login task".
/// Not of a part of the app: "the task card".
pub(super) fn points_at_task(words: &str) -> bool {
    const AFTER: [&str; 26] = [
        "about", "that", "which", "who", "where", "with", "for", "from", "on", "in", "to", "and", "is", "was", "has",
        "should", "needs", "can", "must", "stuck", "stopped", "waiting", "called", "named", "doing", "again",
    ];
    let words = spoken(words);
    (1..words.len()).any(|at| {
        let near = &words[at.saturating_sub(4)..at];
        ["one", "task"].contains(&words[at].as_str())
            && words.get(at + 1).is_none_or(|next| AFTER.contains(&next.as_str()))
            && near.iter().any(|w| ["the", "that", "which"].contains(&w.as_str()))
            && !near.iter().any(|w| w == "new")
    })
}

fn spoken(words: &str) -> Vec<String> {
    let bare = |w: String| w.trim_matches('\'').to_string();
    lower_words(words).into_iter().map(bare).filter(|w| !w.is_empty()).collect()
}

/// `words` a sentence each, and whether it ends in `?`. The dot of `service.toml` ends none.
fn sentences(words: &str) -> Vec<(&str, bool)> {
    let (mut all, mut from) = (Vec::new(), 0);
    for (at, c) in words.char_indices() {
        let next = at + c.len_utf8();
        let ends = c == '\n' || ".?!".contains(c) && words[next..].chars().next().is_none_or(char::is_whitespace);
        if ends {
            all.push((&words[from..at], c == '?'));
            from = next;
        }
    }
    all.push((&words[from..], false));
    all
}

/// One sentence's form; none: nothing said ("ok", "thanks").
fn one(said: &str, asks: bool) -> Option<Form> {
    use Form::{Question, Request, Unsure};
    let all = spoken(said);
    let words: Vec<&str> = all.iter().map(String::as_str).skip_while(|w| FILLERS.contains(w)).collect();
    let first = *words.first().filter(|w| !["thanks", "thank"].contains(w))?;
    let at = |n: usize| words.get(n).copied().unwrap_or_default();
    let next = at(1);
    let pair = |a: &[&str], b: &[&str]| words.windows(2).any(|w| a.contains(&w[0]) && b.contains(&w[1]));
    // "can you", "could it": a wish, wherever it stands.
    let wishes = pair(&["can", "could", "would"], &["you", "we"]);
    let tells =
        pair(&["tell", "show", "remind"], &["me", "us"]) || words.contains(&"explain") || words.contains(&"know");
    // "Look into it", said on: not "how do I run it".
    let done_to = |w: &[&str]| {
        VERBS.contains(&w[1]) && ["it", "that", "this", "them", "into"].contains(&w[2]) && !leads(w[0]) && w[0] != "to"
    };
    let orders = words.contains(&"please")
        || wishes
        || pair(&["and", "then", "so", "but"], &VERBS)
        || words.windows(3).any(done_to);
    // What is said after a comma may be an order in any words: "when a build is red, play a sound".
    let only_fillers = |part: &&str| spoken(part).iter().all(|w| FILLERS.contains(&w.as_str()));
    let goes_on = said.split(',').skip_while(only_fillers).skip(1).any(|part| !spoken(part).is_empty());
    let question = if orders || goes_on { Unsure } else { Question };
    let wh = first.split('\'').next().unwrap_or_default();
    Some(if WH.contains(&wh) {
        let about = matches!((first, next), ("what" | "how", "about") | ("what", "if") | ("why", "not"));
        // "Why don't we", not "why can't it".
        let why_not = first == "why" && ["don't", "dont"].contains(&next) && ["we", "you"].contains(&at(2));
        // "What time does it", "how many are": the verb before whom it is about.
        let turned = words.iter().skip(1).take(4).take_while(|w| !of(w)).find(|w| verb(w));
        match turned {
            _ if about || why_not => Request,
            _ if first != wh => question,
            // "When is it out", not "when a build is red" or "why CI is red".
            _ if ["when", "where", "why"].contains(&first) => match verb(next) {
                true => question,
                false if first == "why" || asks && !wishes => Unsure,
                false => Request,
            },
            // "How could we make it faster?"
            Some(modal) if first == "how" && MODALS.contains(modal) => Unsure,
            Some(_) => question,
            // "Who broke main", "what happened"; not "what I'd like".
            None if first != "how" && !next.is_empty() && !of(next) => question,
            None => Unsure,
        }
    } else if BE.contains(&base(first)) {
        // "Is there a way to …", "is it possible to …", "are you able to …".
        let may = words.contains(&"way") || at(2) == "possible" || ["able", "free"].contains(&at(2));
        if may { Unsure } else { question }
    } else if DOES.contains(&base(first)) {
        question
    } else if ["do", "have"].contains(&base(first)) {
        let time = ["time", "minute", "moment", "chance"].iter().any(|w| words.contains(w));
        match next {
            _ if tells || time || ["think", "want", "mind"].contains(&at(2)) => Unsure,
            next if of(next) => question,
            // "Do the release notes", "do any remaining fixes", "have codex fix it".
            _ if asks => Unsure,
            _ => Request,
        }
    } else if MODALS.contains(&first) {
        match (first, next) {
            _ if tells => Unsure,
            ("can" | "could" | "would" | "will", "you" | "we" | "u") | ("could", "it") => Request,
            _ => Unsure,
        }
    } else if tells && words.iter().any(|w| WH.contains(w) || ["if", "whether"].contains(w))
        || (first, next) == ("i", "wonder") && WH.contains(&at(2))
        || asks && !wishes
    {
        Unsure
    } else {
        Request
    })
}

/// `isn't` is asked as `is` is, `can't` as `can`.
fn base(word: &str) -> &str {
    match word {
        "can't" | "cant" => "can",
        "won't" | "wont" => "will",
        "dont" => "do",
        "didnt" => "did",
        word => word.strip_suffix("n't").unwrap_or(word),
    }
}

/// `is`, `does`, `can't`: before whom it is about, it asks.
fn verb(word: &str) -> bool {
    let word = base(word);
    BE.contains(&word) || DOES.contains(&word) || MODALS.contains(&word) || ["do", "have"].contains(&word)
}

/// `we`, `I'd`: whom it is about.
fn of(word: &str) -> bool {
    SUBJECTS.contains(&word.split('\'').next().unwrap_or_default())
}

fn leads(word: &str) -> bool {
    of(word) || verb(word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_told_from_a_request_in_its_form() {
        for words in [
            "what time does the database backup run",
            "how long does the image proxy keep a picture?",
            "why did my computer restart",
            "How does the login work?",
            "who broke main",
            "what happened to the release",
            "what's next?",
            "ok, so which tasks are stuck?",
            "is the backup still running?",
            "did the tests pass",
            "do we have a staging endpoint?",
            "have you seen the token cache?",
            "how many tasks are open? which is the oldest?",
            "where is service.toml?",
            "Why can't I log in?",
            "why can't it connect",
            "why didn't the backup run",
            "how do I run it",
            "when is the release",
        ] {
            assert_eq!(form(words), Form::Question, "{words}");
        }
        for words in [
            "can you fix the login?",
            "could you split the pane",
            "Could it be darker?",
            "can we make the search faster?",
            "what about a dark favicon?",
            "why don't we drop the old flag?",
            "how about a shorter title",
            "add a dark favicon to the site",
            "do the release notes",
            "have codex fix the login",
            "when I press esc, close the card",
            "find out why the login fails",
            "look into what the backup does",
            "The login is broken. Can you fix it?",
            "split the pane right",
            "open slack",
            "fix service.toml",
            "I wonder if we should drop it",
            "tell the one about the token cache to use the v2 key format",
            "don't start it yet",
            "when the build is green merge it",
            "when the window is narrow the sidebar should hide",
            "when a build is red, play a sound",
            "do any remaining lint fixes",
            "where the other tests are",
            "",
        ] {
            assert_eq!(form(words), Form::Request, "{words}");
        }
        for words in [
            "why is the login broken? fix it",
            "what time does the backup run, and move it to 3am",
            "is the login broken, can you fix it?",
            "can the backup run twice?",
            "Will it delete my files?",
            "would it be nicer in blue?",
            "why is CI red, investigate",
            "why is the login slow look into it",
            "what I'd like is a diff view",
            "what I really want is a button",
            "are you able to fix the login",
            "do you have time to update the readme",
            "have you got time to fix the flaky test",
            "should I rebase or merge?",
            "is there a way to undo this?",
            "is it possible to split the pane?",
            "how can we make it faster?",
            "the login is broken?",
            "tell me what time the backup runs",
            "can you tell me why it fails?",
            "do you think we need a cache?",
            "what I want is a button",
            "how to run the tests",
            "I wonder why it fails",
        ] {
            assert_eq!(form(words), Form::Unsure, "{words}");
        }
    }

    #[test]
    fn a_task_is_spoken_of_by_what_it_is_about() {
        for words in [
            "tell the one about the token cache to hurry",
            "the login task is stuck",
            "snooze that one",
            "the one stuck on a certificate",
        ] {
            assert!(points_at_task(words), "{words}");
        }
        for words in [
            "split the pane right",
            "no one knows",
            "in the app, a new task",
            "fix the login",
            "make the task card title bigger",
        ] {
            assert!(!points_at_task(words), "{words}");
        }
    }
}
