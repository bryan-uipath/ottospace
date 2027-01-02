//! F2: a name changed everywhere its project uses it. Its server says whether it may be, then it is typed in the card
//! beside it, then the server says each place. A file open here changes as typed text does, and is saved if it was; the
//! shell writes the others (`Effect::SaveClosed`), each only if it is as it was read. All is checked first: one place that is not the name
//! changes nothing.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;

use super::completion::names;
use super::language::{Edit, Hover, Shows, Want};
use super::{Effect, Mode, Model};
use crate::buffer::Buffer;
use crate::caret::{Saved, Stamp};
use crate::edit::{self, Field};
use crate::inline_input::InlineInput;
use crate::paths::inside;
use crate::transcript::clean;

/// The most files one changes.
pub const MOST: usize = 1_000;
/// The longest name, in characters.
const LONGEST: usize = 200;

/// A file the answer changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    pub file: String,
    pub edits: Vec<Edit>,
    /// Its text and stamp as the shell read them: none for one open here, or not to be read.
    pub text: Option<(Arc<str>, Stamp)>,
}

/// A file no viewer has open, to write.
#[derive(Clone, Debug, PartialEq)]
pub struct Write {
    pub file: String,
    pub text: Arc<str>,
    pub save: u64,
    pub expect: Stamp,
}

/// A rename asked for, until it is answered: the user may go on meanwhile.
#[derive(Debug)]
pub(super) struct Renaming {
    ask: u64,
    file: String,
    from: String,
    to: String,
    /// The files open as it was asked, their version and text: one typed in since may mean another thing by the name.
    open: HashMap<String, (u64, String)>,
}

/// Why `name` names nothing in TypeScript: its server takes any text. `was`: a private name stays one.
fn refused(name: &str, was: &str) -> Option<&'static str> {
    const WORDS: &[&str] = &[
        "await",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "debugger",
        "default",
        "delete",
        "do",
        "else",
        "enum",
        "export",
        "extends",
        "false",
        "finally",
        "for",
        "function",
        "if",
        "implements",
        "import",
        "in",
        "instanceof",
        "interface",
        "let",
        "new",
        "null",
        "package",
        "private",
        "protected",
        "public",
        "return",
        "static",
        "super",
        "switch",
        "this",
        "throw",
        "true",
        "try",
        "typeof",
        "var",
        "void",
        "while",
        "with",
        "yield",
    ];
    let bare = if was.starts_with('#') { name.strip_prefix('#').unwrap_or_default() } else { name };
    let starts = |c: char| c.is_alphabetic() || matches!(c, '_' | '$');
    let is = bare.starts_with(starts) && bare.chars().all(|c| starts(c) || c.is_ascii_digit());
    match (is, WORDS.contains(&bare)) {
        (false, _) => Some("Not a name: letters, digits, _ and $, no digit first."),
        (_, true) => Some("TypeScript keeps this word for itself."),
        _ => None,
    }
}

/// `edits` of `buffer` in order, if each is of all of a word that is `name`, quoted or not, and none is over another.
fn checked(buffer: &Buffer, edits: Vec<Edit>, name: &str) -> Option<Vec<(Range<usize>, String)>> {
    let read = |edit: Edit| (edit.from.byte(buffer)..edit.to.byte(buffer), edit.text);
    let mut edits: Vec<_> = edits.into_iter().map(read).collect();
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    edits.dedup();
    let is = |range: &Range<usize>| {
        let text = buffer.text();
        let whole = || !text[..range.start].ends_with(names) && !text[range.end..].starts_with(names);
        text.get(range.clone()).is_some_and(|word| word.trim_matches(['"', '\'']) == name) && whole()
    };
    (edits.iter().all(|(range, _)| is(range)) && edits.windows(2).all(|two| two[0].0.end <= two[1].0.start))
        .then_some(edits)
}

fn places(n: usize, of: &str) -> String {
    format!("{n} {of}{}", if n == 1 { "" } else { "s" })
}

/// A file's name alone, as said.
fn named(file: &str) -> String {
    clean(file.rsplit('/').next().unwrap_or(file))
}

impl Model {
    /// The answer to a `Want::Rename`: the name that may be changed, to type over.
    pub(super) fn rename_starts(&mut self, ask: u64, said: Result<String, String>) {
        let starts = self.mode() == Mode::Normal && self.inline_may_start();
        let editor = self.keyboard_editor();
        let asked =
            |hover: &&mut Hover| (hover.ask, hover.want) == (ask, Want::Rename) && hover.shows == Shows::Waiting;
        let Some(hover) = self.language.hover.as_mut().filter(asked) else { return };
        let name = match said {
            // Where it is read by that, a name cannot always go unquoted.
            Ok(name) if name.starts_with(['"', '\'']) => {
                return hover.shows = Shows::Past("A quoted name is not renamed.");
            }
            Ok(name) => name,
            Err(why) => return hover.shows = Shows::Failed(why),
        };
        if !starts || editor != Some(hover.pane) {
            return;
        }
        hover.shows = Shows::Naming { was: name.clone(), wrong: None };
        let mut text = Field::new(&name, LONGEST);
        text.apply(edit::Edit::SelectAll);
        self.inline_input = Some(InlineInput::Rename { pane: hover.pane, text });
    }

    /// ↵ on the name: asked for everywhere. Not a name: it says so, and stays.
    pub(crate) fn rename_submit(&mut self, effects: &mut Vec<Effect>) {
        let Some(InlineInput::Rename { text, .. }) = &self.inline_input else { return };
        let to = text.text().trim().to_string();
        let Some(Hover { shows: Shows::Naming { was, wrong }, file, .. }) = self.language.hover.as_mut() else {
            return;
        };
        if to.is_empty() || to == *was {
            self.inline_input = None;
            return;
        }
        *wrong = refused(&to, was);
        if wrong.is_some() {
            return;
        }
        let (from, file) = (was.clone(), file.clone());
        self.inline_input = None;
        let Some(repo) = self.language.on(&file).map(|place| place.repo.clone()) else { return };
        self.language.asks += 1;
        let ask = self.language.asks;
        let Some(hover) = self.language.hover.as_mut() else { return };
        (hover.shows, hover.ask) = (Shows::Waiting, ask);
        let byte = hover.byte();
        effects.push(Effect::LanguageRename { ask, repo, file: file.clone(), byte, to: to.clone() });
        let text = |buffer: &Buffer| (buffer.version(), buffer.text().to_string());
        let open = self.buffers.iter().map(|(file, doc)| (file.clone(), text(&doc.buffer))).collect();
        self.language.renaming.push(Renaming { ask, file, from, to, open });
    }

    /// The name typed again: what was wrong with the last is not said of it.
    pub(super) fn rename_typed(&mut self) {
        if let Some(Hover { shows: Shows::Naming { wrong, .. }, .. }) = self.language.hover.as_mut() {
            *wrong = None;
        }
    }

    /// The answer to `Effect::LanguageRename`.
    pub(super) fn renamed(&mut self, ask: u64, said: Result<Vec<Changed>, String>, effects: &mut Vec<Effect>) {
        let Some(at) = self.language.renaming.iter().position(|renaming| renaming.ask == ask) else { return };
        let renaming = self.language.renaming.remove(at);
        let said = said.map_err(|why| format!("TypeScript's server: {}", clean(&why)));
        let done = said.and_then(|changed| self.rename_all(&renaming, changed, effects));
        let here = self.language.hover.as_ref().filter(|hover| hover.ask == ask).map(|hover| hover.pane);
        let at = here.and_then(|pane| self.hover_at(pane));
        let card = self.language.hover.as_mut().filter(|hover| hover.ask == ask).zip(at);
        match (done, card) {
            // Its own file's text is another now.
            (Ok(text), Some((hover, at))) => (hover.shows, hover.at) = (Shows::Said(Ok(text)), at),
            (Ok(_), None) => {}
            (Err(why), Some((hover, _))) => hover.shows = Shows::Said(Err(format!("Nothing was renamed. {why}"))),
            (Err(why), None) => {
                let Renaming { from, .. } = renaming;
                effects.push(Effect::Failed { text: format!("{} was not renamed. {why}", clean(&from)) });
            }
        }
    }

    /// Each file changed, and what is said of it; or none, and why.
    fn rename_all(
        &mut self,
        of: &Renaming,
        changed: Vec<Changed>,
        effects: &mut Vec<Effect>,
    ) -> Result<String, String> {
        let Some(checkout) = self.language.on(&of.file).map(|place| place.checkout.clone()) else {
            return Err("Its file was closed.".into());
        };
        if changed.is_empty() {
            return Err("The server named no place to change.".into());
        }
        // One file named twice, e.g. by a link too, is changed once.
        let mut files: BTreeMap<String, (Vec<Edit>, _)> = BTreeMap::new();
        for Changed { file, edits, text } in changed {
            files.entry(file).or_insert_with(|| (Vec::new(), text)).0.extend(edits);
        }
        let mut all = Vec::new();
        for (file, (edits, text)) in files {
            if !inside(&checkout, &file) || file.split('/').any(|part| part == "node_modules") {
                return Err(format!("{} is not this checkout's own.", named(&file)));
            }
            let doc = self.buffers.get(&file);
            if doc.is_some_and(|doc| doc.conflict.is_some()) {
                return Err(format!("{} changed on disk: answer for it first.", named(&file)));
            }
            // Written over where it is: one that failed midway would be cut short.
            if self.program_holds(&file) {
                return Err(format!("A program waits for {}: finish there first.", named(&file)));
            }
            let was = of.open.get(&file).map(|(version, text)| (*version, text.as_str()));
            if doc.map(|doc| (doc.buffer.version(), doc.buffer.text())) != was {
                return Err(format!("{} changed meanwhile: try again.", named(&file)));
            }
            let read = text.filter(|_| doc.is_none());
            let closed = read.as_ref().map(|(text, _)| Buffer::new(text));
            let Some(buffer) = doc.map(|doc| &doc.buffer).or(closed.as_ref()) else {
                return Err(format!("{} could not be read.", named(&file)));
            };
            let Some(edits) = checked(buffer, edits, &of.from) else {
                return Err(format!("{} changed meanwhile: try again.", named(&file)));
            };
            all.push((file, edits, read));
        }
        let (files, count) = (all.len(), all.iter().map(|(_, edits, _)| edits.len()).sum());
        let (mut unsaved, mut writes) = (Vec::new(), Vec::new());
        for (file, edits, read) in all {
            let Some((text, stamp)) = read else {
                let saves = self.buffers.get(&file).is_some_and(super::editing::Doc::settled);
                let by = self.file_viewers(&file).first().copied().unwrap_or_default();
                self.text_added(&file, edits, by, None, effects);
                match saves {
                    true => {
                        self.language.writes.insert(self.saves + 1);
                        self.save_text(file, false, effects);
                    }
                    false => unsaved.push(named(&file)),
                }
                continue;
            };
            let mut text = text.to_string();
            edits.into_iter().rev().for_each(|(range, name)| text.replace_range(range, &name));
            self.saves += 1;
            self.language.writes.insert(self.saves);
            writes.push(Write { file, text: text.into(), save: self.saves, expect: stamp });
        }
        if !writes.is_empty() {
            effects.push(Effect::SaveClosed { writes });
        }
        let kept = match &unsaved[..] {
            [] => String::new(),
            files => format!(" Not saved, as before: {}.", files.join(", ")),
        };
        let (count, files) = (places(count, "place"), places(files, "file"));
        Ok(format!("Renamed to {} in {count} of {files}.{kept}", clean(&of.to)))
    }

    /// The shell's write `save` of `file`. False: it is none of a rename's.
    pub(super) fn rename_written(&mut self, file: &str, save: u64, saved: &Saved, effects: &mut Vec<Effect>) -> bool {
        if !self.language.writes.remove(&save) {
            return false;
        }
        let why = match saved {
            Saved::Written { .. } => return true,
            Saved::Changed { .. } | Saved::Displaced { .. } => "it changed meanwhile".to_string(),
            Saved::Failed { why } => clean(why),
        };
        // The card says all were.
        self.language.hover.take_if(|hover| matches!(hover.shows, Shows::Said(_)));
        let said = match self.buffers.contains_key(file) {
            true => format!("Renamed, but {} is not saved: {why}", named(file)),
            false => format!("Renamed, but not in {}: {why}", named(file)),
        };
        effects.push(Effect::Failed { text: said });
        true
    }

    /// `file`'s server ended: it answers no more.
    pub(super) fn rename_ended(&mut self, repo: &str, effects: &mut Vec<Effect>) {
        let language = &self.language;
        let of = |file: &str| language.on(file).is_none_or(|place| place.repo == repo);
        let gone = language.renaming.iter().filter(|renaming| of(&renaming.file)).map(|renaming| renaming.ask);
        for ask in gone.collect::<Vec<_>>() {
            self.renamed(ask, Err("it ended".into()), effects);
        }
    }

    /// The card goes with its field, and the field with its card.
    pub(super) fn settle_rename(&mut self) {
        let typed = match &self.inline_input {
            Some(InlineInput::Rename { pane, .. }) => Some(*pane),
            _ => None,
        };
        let naming = |hover: &Hover| matches!(hover.shows, Shows::Naming { .. });
        let card = self.language.hover.as_ref().filter(|hover| naming(hover)).map(|hover| hover.pane);
        if card != typed {
            self.language.hover.take_if(|hover| naming(hover));
            self.inline_input.take_if(|input| matches!(input, InlineInput::Rename { .. }));
        }
    }
}
