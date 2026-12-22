//! An agent file's frontmatter as its bar picks it (`docs/ai/agents.md`): its `runner:`, `model:`
//! and `effort:` read, and one set or removed, the rest of the file byte for byte as it was.

use std::ops::Range;

/// What the bar over an agent's file picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Runner,
    Model,
    Effort,
}

impl Field {
    /// Its frontmatter key.
    pub fn key(self) -> &'static str {
        match self {
            Field::Runner => "runner",
            Field::Model => "model",
            Field::Effort => "effort",
        }
    }
}

/// The frontmatter block of `text`: its lines' bytes, between a first line `---` and the next line
/// that starts `---`, as the agents' reader finds it (`ottospace_routines::frontmatter`). None: none.
fn block(text: &str) -> Option<Range<usize>> {
    text.strip_prefix("---\n")?;
    let mut at = 4;
    for line in text[4..].split_inclusive('\n') {
        if line.starts_with("---") {
            return Some(4..at);
        }
        at += line.len();
    }
    None
}

/// The keys the bar writes.
const KEYS: [&str; 3] = ["runner", "model", "effort"];

/// Whether the bar may rewrite `text`: `\n` line ends, its frontmatter closed by `---` alone, and
/// each of its keys once on a line of its own as `key: value`, no list, comment or quoted key a
/// line reader would misread (`model: [a, b]`, `runner: codex # fast`, `"runner": claude`).
pub fn plain(text: &str) -> bool {
    if text.contains('\r') {
        return false;
    }
    let Some(front) = block(text) else { return !text.starts_with("---") };
    let closed = text[front.end..].lines().next() == Some("---");
    let mut seen = Vec::new();
    let keys_plain = text[front.clone()].lines().all(|line| {
        let Some((name, rest)) = line.split_once(':') else { return true };
        let named = name.trim().trim_matches(|c| c == '"' || c == '\'');
        let Some(key) = KEYS.iter().find(|key| **key == named) else { return true };
        let value = rest.trim();
        let ok = name == *key
            && !seen.contains(key)
            && !value.is_empty()
            && !value.starts_with(['[', '{', '|', '>', '&', '*', '!', '#'])
            && !value.contains(" #");
        seen.push(*key);
        ok
    });
    // A key's value on lines under it (a list) is no line of its own.
    let alone = KEYS.iter().all(|key| {
        entry(text, &front, key).is_none_or(|range| text[range].trim_end_matches('\n').lines().count() == 1)
    });
    closed && keys_plain && alone
}

/// The bytes of `key`'s entry in the block `front` of `text`: its line, and the lines under it
/// that go on its value (indented, or a list's `- `).
fn entry(text: &str, front: &Range<usize>, key: &str) -> Option<Range<usize>> {
    let mut at = front.start;
    let mut found: Option<Range<usize>> = None;
    for line in text[front.clone()].split_inclusive('\n') {
        let next = at + line.len();
        match &mut found {
            Some(range) if line.starts_with([' ', '\t']) || line.starts_with("- ") => range.end = next,
            Some(_) => break,
            None if line.split_once(':').is_some_and(|(name, _)| name == key) => found = Some(at..next),
            None => {}
        }
        at = next;
    }
    found
}

/// `key`'s value as written on its line: `codex` of `runner: codex`. None: not there, or a value
/// on lines of its own.
pub fn value(text: &str, key: &str) -> Option<String> {
    let front = block(text)?;
    let line = &text[entry(text, &front, key)?];
    let value = line.split_once(':')?.1.lines().next()?.trim();
    let value = value.trim_matches(|c| c == '"' || c == '\'');
    (!value.is_empty()).then(|| value.to_string())
}

/// `text` with `key` set to `value` (None: its entry removed), as one replacement: the range of
/// `text` it replaces, and what goes there. Nothing else changes; a file with no frontmatter gets
/// one. `value` is a name (`is_name`, an effort level), written as is.
pub fn set(text: &str, key: &str, value: Option<&str>) -> (Range<usize>, String) {
    let line = value.map(|value| format!("{key}: {value}\n"));
    let Some(front) = block(text) else {
        return match line {
            Some(line) => (0..0, format!("---\n{line}---\n")),
            None => (0..0, String::new()),
        };
    };
    match (entry(text, &front, key), line) {
        (Some(range), line) => (range, line.unwrap_or_default()),
        (None, Some(line)) => (front.end..front.end, line),
        (None, None) => (front.end..front.end, String::new()),
    }
}

/// `text` with each of `sets` made in turn (`set`).
pub fn apply(text: &str, sets: &[(Field, Option<String>)]) -> String {
    let mut text = text.to_string();
    for (field, value) in sets {
        let (range, with) = set(&text, field.key(), value.as_deref());
        text.replace_range(range, &with);
    }
    text
}

/// The one change that turns `old` into `new`: the range of `old` it replaces, and what goes there.
pub fn change(old: &str, new: &str) -> (Range<usize>, String) {
    let head = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    let head = (0..=head).rev().find(|at| old.is_char_boundary(*at) && new.is_char_boundary(*at)).unwrap_or(0);
    let room = old.len().min(new.len()) - head;
    let tail = old.bytes().rev().zip(new.bytes().rev()).take(room).take_while(|(a, b)| a == b).count();
    let tail = (0..=tail).rev().find(|n| old.is_char_boundary(old.len() - n)).unwrap_or(0);
    (head..old.len() - tail, new[head..new.len() - tail].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frontmatter_key_is_read_set_and_removed_and_the_rest_kept() {
        let text = "---\nrunner: claude\nmodel:\n  - claude/opus@high\n  - codex\ncolor: red\n---\n\nBe Bob.\n";
        assert_eq!(value(text, "runner").as_deref(), Some("claude"));
        assert_eq!(value(text, "model"), None, "a list is no one value");
        assert_eq!(value(text, "effort"), None);
        // A list's lines go with its key; the others stay as they were.
        let set_model = apply(text, &[(Field::Model, Some("gpt-6-astra".into()))]);
        assert_eq!(set_model, "---\nrunner: claude\nmodel: gpt-6-astra\ncolor: red\n---\n\nBe Bob.\n");
        let added = apply(&set_model, &[(Field::Effort, Some("high".into()))]);
        assert_eq!(added, "---\nrunner: claude\nmodel: gpt-6-astra\ncolor: red\neffort: high\n---\n\nBe Bob.\n");
        let removed = apply(&added, &[(Field::Model, None), (Field::Effort, None)]);
        assert_eq!(removed, "---\nrunner: claude\ncolor: red\n---\n\nBe Bob.\n");
        // No frontmatter: one made; removing from none changes nothing.
        assert_eq!(apply("Be Ana.\n", &[(Field::Runner, Some("codex".into()))]), "---\nrunner: codex\n---\nBe Ana.\n");
        assert_eq!(apply("Be Ana.\n", &[(Field::Effort, None)]), "Be Ana.\n");
        // A key's name must match whole: `runner_x:` is not `runner:`; a quoted value reads bare.
        assert_eq!(value("---\nrunner_x: codex\nrunner: 'codex'\n---\n", "runner").as_deref(), Some("codex"));
        // An unclosed block is none: the file is the body.
        assert_eq!(value("---\nrunner: codex\n", "runner"), None);
    }

    #[test]
    fn only_plain_frontmatter_is_rewritten() {
        assert!(plain("---\nrunner: claude\nmodel: opus\ncolor: red\n---\n\nBe Bob.\n"));
        assert!(plain("Be Ana.\n"), "none: one is made");
        for text in [
            // What the agents' reader reads otherwise than a line reader would, and CRLF.
            "---\nmodel: [claude/opus@high, codex]\n---\n",
            "---\nrunner: claude\nmodel:\n  - claude/opus@high\n---\n",
            "---\nrunner: codex # fast\n---\n",
            "---\n\"runner\": claude\n---\n",
            "---\nrunner : claude\n---\n",
            "---\nrunner: claude\nrunner: codex\n---\n",
            "---\r\nrunner: claude\r\n---\r\nBody\r\n",
            // Not closed by `---` alone, or not opened by it: the reader's block is another.
            "---\nrunner: claude\n----\n",
            "--- \nrunner: claude\n---\n",
            "---\nrunner: claude\n",
        ] {
            assert!(!plain(text), "{text:?}");
        }
    }

    #[test]
    fn the_change_between_two_texts_is_one_replacement() {
        let (old, new) = ("---\nrunner: claude\n---\nBé.\n", "---\nrunner: codex\n---\nBé.\n");
        let (range, with) = change(old, new);
        let mut made = old.to_string();
        made.replace_range(range.clone(), &with);
        assert_eq!(made, new);
        assert!(range.len() < 8, "{range:?}");
        assert_eq!(change("é", "é"), (2..2, String::new()));
        assert_eq!(change("aé", "aè"), (1..3, "è".into()));
    }
}
