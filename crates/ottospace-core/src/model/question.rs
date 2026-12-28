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
const BE: [&str; 8] = ["is", "are", "was", "were", "isn't", "aren't", "wasn't", "weren't"];
const DOES: [&str; 6] = ["does", "did", "doesn't", "didn't", "has", "had"];
const MODALS: [&str; 6] = ["can", "could", "would", "will", "should", "shall"];
/// Who a question or a wish is about.
const SUBJECTS: [&str; 8] = ["i", "you", "we", "they", "he", "she", "it", "i'm"];
/// What a request says, after "and" or a comma.
const VERBS: [&str; 32] = [
    "fix", "make", "add", "change", "move", "remove", "delete", "update", "rename", "write", "create", "build",
    "start", "stop", "tell", "send", "file", "open", "close", "split", "put", "set", "turn", "use", "run", "bump",
    "revert", "clean", "try", "merge", "show", "let's",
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
pub(super) fn points_at_task(words: &str) -> bool {
    let words = spoken(words);
    (1..words.len()).any(|at| {
        let near = &words[at.saturating_sub(4)..at];
        ["one", "task"].contains(&words[at].as_str())
            && near.iter().any(|w| ["the", "that", "which"].contains(&w.as_str()))
            && !near.iter().any(|w| w == "new")
    })
}

fn spoken(words: &str) -> Vec<String> {
    lower_words(words).into_iter().filter(|w| !w.is_empty()).collect()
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
    let orders = words.contains(&"please")
        || wishes
        || pair(&["and", "then", "so", "but"], &VERBS)
        || said.split(',').skip(1).any(|part| spoken(part).first().is_some_and(|w| VERBS.contains(&w.as_str())));
    // A question that asks for work too may be either.
    let question = if orders { Unsure } else { Question };
    let wh = first.split('\'').next().unwrap_or_default();
    Some(if WH.contains(&wh) {
        let about = matches!((first, next), ("what" | "how", "about") | ("what", "if") | ("why", "not"));
        let why_not = first == "why" && ["don't", "dont", "can't", "cant"].contains(&next);
        // "What time does it", "how many are": the verb before whom it is about. Not "when I press".
        let verb = |w: &&str| BE.contains(w) || DOES.contains(w) || MODALS.contains(w) || ["do", "have"].contains(w);
        let turned = words.iter().skip(1).take(4).take_while(|w| !SUBJECTS.contains(w)).find(|w| verb(w));
        match turned {
            _ if about || why_not && SUBJECTS.contains(&at(2)) => Request,
            _ if first != wh => question,
            // "How could we make it faster?"
            Some(modal) if first == "how" && MODALS.contains(modal) => Unsure,
            Some(_) => question,
            // "Who broke main", "what happened".
            None if ["who", "what", "which", "whose"].contains(&first) && !next.is_empty() => {
                if SUBJECTS.contains(&next) { Unsure } else { question }
            }
            None if ["when", "where"].contains(&first) && (!asks || wishes) => Request,
            None => Unsure,
        }
    } else if BE.contains(&first) {
        // "Is there a way to …", "is it possible to …".
        if pair(&["there", "any", "a"], &["a", "any", "way"]) && words.contains(&"way") || at(2) == "possible" {
            Unsure
        } else {
            question
        }
    } else if DOES.contains(&first) {
        question
    } else if ["do", "have"].contains(&first) {
        match next {
            _ if tells || ["think", "want", "mind"].contains(&at(2)) => Unsure,
            "we" | "you" | "i" | "they" | "any" => question,
            // "Do the release notes", "have codex fix it".
            _ => {
                if asks {
                    Unsure
                } else {
                    Request
                }
            }
        }
    } else if MODALS.contains(&first) {
        match next {
            _ if tells => Unsure,
            "you" | "we" | "it" | "u" if first != "should" && first != "shall" => Request,
            _ => Unsure,
        }
    } else if tells && words.iter().any(|w| WH.contains(w) || ["if", "whether"].contains(w)) {
        Unsure
    } else if (first, next) == ("i", "wonder") && WH.contains(&at(2)) {
        Unsure
    } else if asks && !wishes {
        Unsure
    } else {
        Request
    })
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
        ] {
            assert_eq!(form(words), Form::Question, "{words}");
        }
        for words in [
            "can you fix the login?",
            "could you split the pane",
            "Could it be darker?",
            "can we make the search faster?",
            "would it be nicer in blue?",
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
            "",
        ] {
            assert_eq!(form(words), Form::Request, "{words}");
        }
        for words in [
            "why is the login broken? fix it",
            "what time does the backup run, and move it to 3am",
            "is the login broken, can you fix it?",
            "can the backup run twice?",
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
        for words in ["tell the one about the token cache to hurry", "the login task is stuck", "snooze that one"] {
            assert!(points_at_task(words), "{words}");
        }
        for words in ["split the pane right", "no one knows", "in the app, a new task", "fix the login"] {
            assert!(!points_at_task(words), "{words}");
        }
    }
}
