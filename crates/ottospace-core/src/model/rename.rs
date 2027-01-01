//! F2: a name changed everywhere its project uses it. Its server says whether it may be, then it is typed in the card
//! beside it, then the server says each place. A file open here changes as typed text does, and is saved if it was; the
//! shell writes the others, each only if it is as it was read. All is checked first: one place that is not the name
//! changes nothing.

use std::ops::Range;
use std::sync::Arc;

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

/// A rename asked for, until it is answered: the user may go on meanwhile.
#[derive(Debug)]
pub(super) struct Renaming {
    ask: u64,
    file: String,
    from: String,
    to: String,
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
    let is = bare.starts_with(starts) && bare.chars().all(|c| starts(c) || c.is_numeric());
    match (is, WORDS.contains(&bare)) {
        (false, _) => Some("Not a name: letters, digits, _ and $, no digit first."),
        (_, true) => Some("TypeScript keeps this word for itself."),
        _ => None,
    }
}

/// `edits` of `buffer` in order, if each is of `name`, quoted or not, and none is over another.
fn checked(buffer: &Buffer, edits: &[Edit], name: &str) -> Option<Vec<(Range<usize>, String)>> {
    let read = |edit: &Edit| (edit.from.byte(buffer)..edit.to.byte(buffer), edit.text.clone());
    let mut edits: Vec<_> = edits.iter().map(read).collect();
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    edits.dedup();
    let is = |range: &Range<usize>| {
        let text = buffer.text().get(range.clone());
        text.is_some_and(|text| text.trim_matches(['"', '\'']) == name)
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
        self.language.renaming = Some(Renaming { ask, file, from, to });
    }

    /// The name typed again: what was wrong with the last is not said of it.
    pub(super) fn rename_typed(&mut self) {
        if let Some(Hover { shows: Shows::Naming { wrong, .. }, .. }) = self.language.hover.as_mut() {
            *wrong = None;
        }
    }

    /// The answer to `Effect::LanguageRename`.
    pub(super) fn renamed(&mut self, ask: u64, said: Result<Vec<Changed>, String>, effects: &mut Vec<Effect>) {
        let Some(renaming) = self.language.renaming.take_if(|renaming| renaming.ask == ask) else { return };
        let said = said.map_err(|why| format!("TypeScript's server: {}", clean(&why)));
        let done = said.and_then(|changed| self.rename_all(&renaming, changed, effects));
        let here = self.language.hover.as_ref().filter(|hover| hover.ask == ask).map(|hover| hover.pane);
        let at = here.and_then(|pane| self.hover_at(pane));
        let card = self.language.hover.as_mut().filter(|hover| hover.ask == ask).zip(at);
        match (done, card) {
            // Its own file's text is another now.
            (Ok(Some(text)), Some((hover, at))) => (hover.shows, hover.at) = (Shows::Said(text), at),
            (Ok(_), _) => drop(self.language.hover.take_if(|hover| hover.ask == ask)),
            (Err(why), Some((hover, _))) => hover.shows = Shows::Said(format!("Nothing was renamed. {why}")),
            (Err(why), None) => {
                let Renaming { from, .. } = renaming;
                effects.push(Effect::Failed { text: format!("{} was not renamed. {why}", clean(&from)) });
            }
        }
    }

    /// Each file changed, or none, and why. What is said of it: nothing, if it is all on show.
    fn rename_all(
        &mut self,
        of: &Renaming,
        changed: Vec<Changed>,
        effects: &mut Vec<Effect>,
    ) -> Result<Option<String>, String> {
        let Some(checkout) = self.language.on(&of.file).map(|place| place.checkout.clone()) else {
            return Err("Its file was closed.".into());
        };
        if changed.is_empty() {
            return Err("The server named no place to change.".into());
        }
        let mut all = Vec::new();
        for Changed { file, edits, text } in changed {
            if !inside(&checkout, &file) || file.split('/').any(|part| part == "node_modules") {
                return Err(format!("{} is not this checkout's own.", named(&file)));
            }
            let doc = self.buffers.get(&file);
            if doc.is_some_and(|doc| doc.conflict.is_some()) {
                return Err(format!("{} changed on disk: answer for it first.", named(&file)));
            }
            let read = text.filter(|_| doc.is_none());
            let closed = read.as_ref().map(|(text, _)| Buffer::new(text));
            let Some(buffer) = doc.map(|doc| &doc.buffer).or(closed.as_ref()) else {
                return Err(format!("{} could not be read.", named(&file)));
            };
            let Some(edits) = checked(buffer, &edits, &of.from) else {
                return Err(format!("{} changed meanwhile: try again.", named(&file)));
            };
            all.push((file, edits, read));
        }
        let (files, count) = (all.len(), all.iter().map(|(_, edits, _)| edits.len()).sum());
        let mut unsaved = Vec::new();
        for (file, edits, read) in all {
            let Some((text, stamp)) = read else {
                let saves = self.buffers.get(&file).is_some_and(super::editing::Doc::settled);
                let by = self.file_viewers(&file).first().copied().unwrap_or_default();
                self.text_added(&file, edits, by, None, effects);
                match saves {
                    true => self.save_text(file, false, effects),
                    false => unsaved.push(named(&file)),
                }
                continue;
            };
            let mut text = text.to_string();
            edits.into_iter().rev().for_each(|(range, name)| text.replace_range(range, &name));
            self.saves += 1;
            self.language.writes.insert(self.saves, file.clone());
            effects.push(Effect::SaveFile {
                file,
                text: text.into(),
                save: self.saves,
                expect: stamp,
                in_place: false,
            });
        }
        if files == 1 && unsaved.is_empty() {
            return Ok(None);
        }
        let kept = match &unsaved[..] {
            [] => String::new(),
            files => format!(" Not saved, as before: {}.", files.join(", ")),
        };
        let (count, files) = (places(count, "place"), places(files, "file"));
        Ok(Some(format!("Renamed to {} in {count} of {files}.{kept}", clean(&of.to))))
    }

    /// The shell's write `save` of a file no viewer has open. False: it is none of a rename's.
    pub(super) fn rename_written(&mut self, save: u64, saved: &Saved, effects: &mut Vec<Effect>) -> bool {
        let Some(file) = self.language.writes.remove(&save) else { return false };
        let why = match saved {
            Saved::Written { .. } => return true,
            Saved::Changed { .. } => "it changed meanwhile".to_string(),
            // That other write is put back.
            Saved::Displaced { theirs, stamp } => {
                self.saves += 1;
                let (save, text, file) = (self.saves, theirs.clone(), file.clone());
                effects.push(Effect::SaveFile { file, text, save, expect: *stamp, in_place: false });
                "it changed meanwhile".to_string()
            }
            Saved::Failed { why } => clean(why),
        };
        effects.push(Effect::Failed { text: format!("The name was not changed in {}: {why}", named(&file)) });
        true
    }

    /// `file`'s server ended: it answers no more.
    pub(super) fn rename_ended(&mut self, repo: &str, effects: &mut Vec<Effect>) {
        let language = &self.language;
        let of = |file: &str| language.on(file).is_none_or(|place| place.repo == repo);
        if let Some(ask) = language.renaming.as_ref().filter(|renaming| of(&renaming.file)).map(|renaming| renaming.ask)
        {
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
