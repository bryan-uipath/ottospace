//! Vim's keys in an editable viewer (the `editor.vim` setting): its modes, a count
//! or `g` typed before a motion, `/` and `?` typed, and where each motion lands in a `Buffer`.
//! Pure: a key in, a `Command` out; the model moves the caret. `vim.rs` stays the read-only
//! viewer's. Design: `docs/ai/editor/plan.md`.

use std::ops::Range;

use serde::{Serialize, Serializer};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

use crate::buffer::{Buffer, Splice, moved_rows};
use crate::caret::Caret;
use crate::vim::MAX_COUNT;
use crate::vim_change::Small;
use crate::vim_object::Object;
use crate::vim_op::{Op, Over};
use crate::vim_places::{Place, Places, place};

/// Who has the keys: Normal's commands, typing, or a selection grown by motions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    /// `R`: what is typed takes the place of what is there.
    Replace,
    Visual,
    VisualLine,
    /// ⌃V: a block, a cursor on each of its lines (`Cursors::block`).
    VisualBlock,
}

impl Mode {
    pub fn visual(self) -> bool {
        matches!(self, Mode::Visual | Mode::VisualLine | Mode::VisualBlock)
    }

    /// What is typed is text: Insert and Replace.
    pub fn types(self) -> bool {
        matches!(self, Mode::Insert | Mode::Replace)
    }

    /// Its word in the pane's foot.
    pub fn word(self) -> &'static str {
        match self {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
            Mode::Replace => "REPLACE",
            Mode::Visual => "VISUAL",
            Mode::VisualLine => "V-LINE",
            Mode::VisualBlock => "V-BLOCK",
        }
    }
}

/// Where a motion goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// `h`, `l`: a character, within the line.
    Left,
    Right,
    /// `j`, `k`: a line, the column kept.
    Down,
    Up,
    /// `gj`, `gk`: a row, a wrapped line having several.
    RowDown,
    RowUp,
    /// `w`, `b`, `e`: the next word's start, the previous one's, a word's end.
    Word,
    Back,
    End,
    /// `W`, `B`, `E`: the same, a word ending at blanks alone.
    BigWord,
    BigBack,
    BigEnd,
    /// `ge`, `gE`: the end of the word before.
    BackEnd,
    BigBackEnd,
    /// `f`, `F`, `t`, `T` and a character: onto the `count`th on the line, or just short of it
    /// (`till`). `again`: `;` or `,`.
    Find {
        to: char,
        forward: bool,
        till: bool,
        again: bool,
    },
    /// `}`, `{`: the next empty line past this paragraph, or the one before it.
    Paragraph {
        forward: bool,
    },
    /// `0`, `^`, `$`: the line's start, its first non-blank, its last character.
    LineStart,
    FirstNonBlank,
    LineEnd,
    /// `g_`: the line's last non-blank.
    LastNonBlank,
    /// ↵, `+`: the next line's first non-blank; `-`: the previous one's; `_`: this one's (`3_`: two on).
    NextLine,
    PrevLine,
    ThisLine,
    /// `gg`, `G`: the first line or the last; with a count, that line.
    Top,
    Bottom,
    /// `%`: the bracket that pairs with the one at the caret, or the line's next; with a count,
    /// that far into the file (`50%`).
    Pair,
    /// `'a`, `` `a ``, `''`: a mark's line, or its very place. The view's, which gives it as `At`.
    Mark {
        name: char,
        lines: bool,
    },
    At {
        at: usize,
        lines: bool,
    },
    /// `H`, `M`, `L`: a line on show. The view's (`Viewer::seen`), which gives it as `12G`.
    Seen(Spot),
}

impl Motion {
    /// ⌃O comes back from it.
    pub(crate) fn jumps(self) -> bool {
        use Motion::{At, Bottom, Mark, Pair, Paragraph, Seen, Top};
        matches!(self, Top | Bottom | Pair | Paragraph { .. } | Seen(_) | Mark { .. } | At { .. })
    }
}

/// A place in the view: `H M L` go to it, `zt zz zb` put the caret's line there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Top,
    Middle,
    Bottom,
}

/// Where Insert mode starts: `i`, `a`, `I`, `A`, `o`, `O`, `gi`; `R`, Replace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enter {
    Before,
    After,
    LineFirst,
    LineEnd,
    Below,
    Above,
    /// Where it last ended.
    Last,
    /// `R`: where the caret is, over what is there.
    Over,
}

/// What one key did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// A digit, `g`, or a search being typed: it waits for more.
    Pending,
    /// Esc took back what was typed.
    Cleared,
    Move {
        motion: Motion,
        count: Option<u32>,
    },
    /// With a count, what is typed as many times.
    Insert {
        enter: Enter,
        count: Option<u32>,
    },
    /// `v`, `V`, ⌃V.
    Visual(Mode),
    /// `/text↵`, `?text↵`, `n`, `N`: the `count`th match of `text` on from the caret.
    /// `whole`: as a word alone (`*`'s).
    Search {
        text: String,
        whole: bool,
        forward: bool,
        count: Option<u32>,
    },
    /// `*`, `#`: the next place the word at the caret is, or the one before.
    Star {
        forward: bool,
        count: Option<u32>,
    },
    /// `zt`, `zz`, `zb`: the view scrolled, the caret's line there; with a count, that line.
    Place {
        spot: Spot,
        count: Option<u32>,
    },
    /// `d`, `c` or `y` over what follows it, or over Visual's selection.
    Operate {
        op: Op,
        over: Over,
        count: Option<u32>,
    },
    /// `p`, `P`: what was taken last, after the caret or before it.
    Put {
        before: bool,
        count: Option<u32>,
    },
    /// `K`: what the word at the caret is (`language`).
    Hover,
    /// `gd`: to where the word at the caret is defined (`language`).
    Definition,
    /// `gr`: where the word at the caret is used.
    References,
    /// `]d`, `[d`: to the next error or warning, or the one before.
    Problem {
        delta: i32,
    },
    /// `r` and its character, `~`, `J`, ⌃A, ⌃X.
    Small {
        small: Small,
        count: Option<u32>,
    },
    /// `.`: the last change again.
    Repeat {
        count: Option<u32>,
    },
    /// `u`, ⌃R.
    Undo {
        redo: bool,
        count: Option<u32>,
    },
    /// Visual's `iw`, `a(`: that selected.
    Select {
        object: Object,
        around: bool,
        count: Option<u32>,
    },
    /// Visual's `o`: its other end moves next.
    OtherEnd,
    /// `gv`: Visual's last selection again.
    Reselect,
    /// `ma`: the caret's place, by name.
    Mark(char),
    /// ⌃O, ⌃I: to where the caret jumped from, or on again.
    Jump {
        back: bool,
        count: Option<u32>,
    },
    /// `gm`: a comment on the caret's line, or Visual's.
    Comment,
    /// `gs`: the file's breadcrumbs, by keys.
    Crumbs,
    /// `]n`, `[n`: the caret to the next comment, or the one before.
    CommentStep {
        forward: bool,
        count: Option<u32>,
    },
    /// `za`: the thread here folded, or open again; `zM`, `zR`: every one.
    Fold(Option<bool>),
    /// None of vim's here: what was typed is dropped.
    Unbound,
}

impl Command {
    /// It changes the text, so `.` does it again.
    pub fn changes(&self) -> bool {
        match self {
            Command::Operate { op, .. } => *op != Op::Yank,
            Command::Insert { .. } | Command::Put { .. } | Command::Small { .. } => true,
            _ => false,
        }
    }

    /// Each of several cursors does it, not the main one alone.
    pub(crate) fn at_each(&self) -> bool {
        // To a mark, or where Insert was: one place.
        if let Command::Move { motion: Motion::Mark { .. }, .. } | Command::Insert { enter: Enter::Last, .. } = self {
            return false;
        }
        self.changes()
            || self.takes_visual()
            || matches!(
                self,
                Command::Move { .. }
                    | Command::Search { .. }
                    | Command::Star { .. }
                    | Command::Visual(_)
                    | Command::Select { .. }
                    | Command::OtherEnd
                    | Command::Repeat { .. }
            )
    }

    /// In a block it moves a corner, or makes it something else: not each line's cursor's.
    pub(crate) fn shapes_block(&self) -> bool {
        matches!(
            self,
            Command::Move { .. }
                | Command::Search { .. }
                | Command::Star { .. }
                | Command::Place { .. }
                | Command::Visual(_)
                | Command::Select { .. }
                | Command::OtherEnd
        )
    }

    /// It takes Visual's selection, and ends it.
    pub fn takes_visual(&self) -> bool {
        matches!(self, Command::Operate { .. } | Command::Put { .. } | Command::Small { .. })
    }

    /// `3.`: three in place of the count it had.
    pub fn recount(&mut self, to: Option<u32>) {
        if let (
            Command::Operate { count, .. }
            | Command::Put { count, .. }
            | Command::Small { count, .. }
            | Command::Insert { count, .. },
            Some(_),
        ) = (self, to)
        {
            *count = to;
        }
    }
}

/// A viewer's vim keys (`editor.vim`): its mode, what is typed of a command, the last search.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Vim {
    pub mode: Mode,
    count: Option<u32>,
    /// An operator typed, and the count before it: the next motion is what it takes.
    op: Option<(Op, Option<u32>)>,
    g: bool,
    /// `i` or `a` typed after an operator or in Visual: a text object's, whose name is next.
    object: Option<char>,
    /// `]` (true) or `[` typed: `n` is next.
    bracket: Option<bool>,
    /// `z` typed: `a`, `M` or `R` folds; `t`, `z` or `b` scrolls.
    z: bool,
    /// `f`, `F`, `t` or `T` typed: the next key is the character it goes to (`r`: that it puts; `m`, `'`,
    /// `` ` ``: a mark's name).
    find: Option<char>,
    /// The last of those and its character, for `;` and `,`.
    found: Option<(char, char)>,
    /// `/` (true) or `?` typed, and what follows it until ↵.
    typing: Option<(bool, String)>,
    /// The last search, whether of a whole word, and its way, for `n` and `N`.
    last: Option<(String, bool, bool)>,
    /// Visual's last selection, for `gv`.
    pub(crate) selected: Option<Selected>,
    /// The undo step an edit moved it from, and as it was there: back there, so is it.
    pub(crate) unmoved: Option<(u64, Selected)>,
    pub(crate) places: Places,
    /// Replace: what each character typed took the place of (at a line's end, nothing), and where the
    /// last of them ends: ⌫ there puts it back.
    pub(crate) replaced: (usize, Vec<String>),
    /// What an input method composes began over text (an accent, its letter): it takes no more.
    pub(crate) composes_over: bool,
}

/// A selection by the line and byte in it of each end (anchor, head), as vim's marks: an edit moves its
/// lines alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Selected {
    pub(crate) mode: Mode,
    pub(crate) ends: [Place; 2],
    pub(crate) goal: Option<usize>,
}

/// In the state: its `mode`, whether a search is being typed (never its words), and whether an
/// operator waits (`operating`).
impl Serialize for Vim {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = s.serialize_map(None)?;
        map.serialize_entry("mode", &self.mode)?;
        map.serialize_entry("operating", &self.operating())?;
        map.serialize_entry("searching", &self.typing.is_some())?;
        map.end()
    }
}

impl Vim {
    /// `up` or `down` by the rows shown, as `gj`: not after an operator, nor as what `f` looks for.
    pub fn press_row(&mut self, key: &str) -> Command {
        self.g |= self.pending().is_none_or(|typed| typed.parse::<u32>().is_ok()) && self.typing.is_none();
        self.press(key)
    }

    /// A key in Normal or Visual mode, named as the shell names it (`j`, `G`, `$`, `escape`).
    pub fn press(&mut self, key: &str) -> Command {
        // Alone after its operator, or with a count: no `g`, `f` or search is being typed.
        let free = !self.g && !self.z && self.find.is_none() && self.bracket.is_none() && self.typing.is_none();
        if let Some(by) = self.object.take() {
            let (op, count, around) = (self.op.take(), self.count.take(), by == 'a');
            // `das`: no such object yet, and never an `s`.
            let Some(object) = Object::of(key) else {
                return if key == "escape" { Command::Cleared } else { Command::Unbound };
            };
            return match op {
                Some((op, before)) => {
                    Command::Operate { op, over: Over::Object { object, around }, count: product(before, count) }
                }
                None => Command::Select { object, around, count },
            };
        }
        if free && matches!(key, "i" | "a") && (self.op.is_some() || self.mode.visual()) {
            self.object = key.chars().next();
            return Command::Pending;
        }
        // `gu`, `gU`, `g~`: over what follows, as `d`; `gugu` and `guu` the line.
        if let Some(case) = Op::case(key).filter(|_| self.g) {
            self.g = false;
            let count = self.count.take();
            return match self.op.take() {
                None if self.mode.visual() => {
                    Command::Operate { op: case, over: Over::Selection { lines: false }, count }
                }
                None => {
                    self.op = Some((case, count));
                    Command::Pending
                }
                Some((op, before)) if op == case => {
                    Command::Operate { op, over: Over::Lines, count: product(before, count) }
                }
                Some(_) => Command::Unbound,
            };
        }
        if self.op.is_none() && free {
            if let Some(command) = self.operates(key) {
                return command;
            }
        }
        let Some((op, before)) = self.op else { return self.keyed(key) };
        let times = |after| product(before, after);
        if free && Op::of(key).or(Op::case(key)) == Some(op) {
            self.op = None;
            return Command::Operate { op, over: Over::Lines, count: times(self.count.take()) };
        }
        let command = match self.keyed(key) {
            Command::Pending => return Command::Pending,
            Command::Move { motion, count } => Command::Operate { op, over: Over::Motion(motion), count: times(count) },
            Command::Search { text, whole, forward, count } => {
                Command::Operate { op, over: Over::Search { text, whole, forward }, count: times(count) }
            }
            Command::Cleared => Command::Cleared,
            _ if key == "escape" => Command::Cleared,
            _ => Command::Unbound,
        };
        self.op = None;
        command
    }

    /// `key` as an operator, or one with its motion in it (`x`, `D`); `p`, `u`.
    fn operates(&mut self, key: &str) -> Option<Command> {
        if key == "r" {
            self.find = Some('r');
            return Some(Command::Pending);
        }
        let count = self.count;
        let small = |small| Command::Small { small, count };
        if matches!(key, "ctrl-a" | "ctrl-x") {
            self.count = None;
            return Some(small(Small::Add { less: key == "ctrl-x" }));
        }
        let motion = |op, motion| Command::Operate { op, over: Over::Motion(motion), count };
        let command = if self.mode.visual() {
            let selection = |op, lines| Command::Operate { op, over: Over::Selection { lines }, count };
            match key {
                "d" | "x" => selection(Op::Delete, false),
                "D" | "X" => selection(Op::Delete, true),
                "c" | "s" => selection(Op::Change, false),
                "C" | "S" | "R" => selection(Op::Change, true),
                "y" => selection(Op::Yank, false),
                "Y" => selection(Op::Yank, true),
                ">" => selection(Op::Right, true),
                "<" => selection(Op::Left, true),
                "~" => selection(Op::Swap, false),
                "u" => selection(Op::Lower, false),
                "U" => selection(Op::Upper, false),
                "J" => small(Small::Join),
                "o" => Command::OtherEnd,
                "p" | "P" => Command::Put { before: key == "P", count },
                _ => return None,
            }
        } else {
            match key {
                "x" => motion(Op::Delete, Motion::Right),
                "X" => motion(Op::Delete, Motion::Left),
                "D" => motion(Op::Delete, Motion::LineEnd),
                "C" => motion(Op::Change, Motion::LineEnd),
                "s" => motion(Op::Change, Motion::Right),
                "S" => Command::Operate { op: Op::Change, over: Over::Lines, count },
                "Y" => Command::Operate { op: Op::Yank, over: Over::Lines, count },
                "p" | "P" => Command::Put { before: key == "P", count },
                "~" => small(Small::Toggle),
                "J" => small(Small::Join),
                "." => Command::Repeat { count },
                "u" => Command::Undo { redo: false, count },
                "ctrl-r" => Command::Undo { redo: true, count },
                _ => {
                    self.op = Some((Op::of(key)?, self.count.take()));
                    return Some(Command::Pending);
                }
            }
        };
        self.count = None;
        Some(command)
    }

    /// An operator waits for what it is over.
    pub fn operating(&self) -> bool {
        self.op.is_some()
    }

    /// A key as a motion or a command of its own.
    fn keyed(&mut self, key: &str) -> Command {
        if let Some((forward, text)) = &mut self.typing {
            match key {
                "escape" => {
                    (self.typing, self.count) = (None, None);
                    return Command::Cleared;
                }
                "enter" => {
                    let (forward, text) = (*forward, std::mem::take(text));
                    self.typing = None;
                    // `/↵`: the last search again, this way.
                    let typed = Some((text, false)).filter(|(text, _)| !text.is_empty());
                    let Some((text, whole)) = typed.or_else(|| self.last.clone().map(|(text, whole, _)| (text, whole)))
                    else {
                        self.count = None;
                        return Command::Cleared;
                    };
                    self.last = Some((text.clone(), whole, forward));
                    return Command::Search { text, whole, forward, count: self.count.take() };
                }
                "backspace" if text.pop().is_none() => {
                    (self.typing, self.count) = (None, None);
                    return Command::Cleared;
                }
                "space" => text.push(' '),
                _ if key.chars().count() == 1 => text.push_str(key),
                _ => {}
            }
            return Command::Pending;
        }
        if let Some(by) = self.find.take() {
            let count = self.count.take();
            let mut chars = key.chars();
            let to = match (key, chars.next(), chars.next()) {
                ("escape", ..) => return Command::Cleared,
                ("space", ..) => ' ',
                ("tab", ..) => '\t',
                ("enter", ..) if by == 'r' => '\n',
                (_, Some(to), None) => to,
                _ => return Command::Unbound,
            };
            if by == 'r' {
                return Command::Small { small: Small::Replace(to), count };
            }
            if matches!(by, 'm' | '\'' | '`') {
                return match to {
                    'a'..='z' | '\'' | '`' if by == 'm' => Command::Mark(to),
                    'a'..='z' | '\'' | '`' => {
                        Command::Move { motion: Motion::Mark { name: to, lines: by == '\'' }, count: None }
                    }
                    _ => Command::Unbound,
                };
            }
            self.found = Some((by, to));
            return Command::Move { motion: find_by(by, to, false), count };
        }
        if let Some(forward) = self.bracket.take() {
            let count = self.count.take();
            return match key {
                "n" => Command::CommentStep { forward, count },
                "d" => {
                    Command::Problem { delta: count.unwrap_or(1).min(MAX_COUNT) as i32 * if forward { 1 } else { -1 } }
                }
                "escape" => Command::Cleared,
                _ => Command::Unbound,
            };
        }
        if std::mem::take(&mut self.z) {
            let count = self.count.take();
            return match key {
                "t" => Command::Place { spot: Spot::Top, count },
                "z" => Command::Place { spot: Spot::Middle, count },
                "b" => Command::Place { spot: Spot::Bottom, count },
                "a" => Command::Fold(None),
                "M" | "R" => Command::Fold(Some(key == "M")),
                "escape" => Command::Cleared,
                _ => Command::Unbound,
            };
        }
        let count = self.count;
        let digit = key.parse::<u32>().ok().filter(|_| key.len() == 1);
        match (digit, key) {
            // `0` alone is no count: the line's start.
            (Some(0), _) if count.is_none() => {}
            (Some(digit), _) if !self.g => {
                let typed = count.unwrap_or(0).saturating_mul(10).saturating_add(digit);
                self.count = Some(typed.min(MAX_COUNT));
                return Command::Pending;
            }
            (_, "escape") if self.count.is_some() || self.g => {
                (self.count, self.g) = (None, false);
                return Command::Cleared;
            }
            (_, "g") if !self.g => {
                self.g = true;
                return Command::Pending;
            }
            (_, "]" | "[") if !self.g => {
                self.bracket = Some(key == "]");
                return Command::Pending;
            }
            (_, "f" | "F" | "t" | "T" | "m" | "'" | "`") if !self.g => {
                self.find = key.chars().next();
                return Command::Pending;
            }
            (_, "z") if !self.g => {
                self.z = true;
                return Command::Pending;
            }
            (_, "/" | "?") if !self.g => {
                self.typing = Some((key == "/", String::new()));
                return Command::Pending;
            }
            _ => {}
        }
        let g = std::mem::take(&mut self.g);
        self.count = None;
        let motion = match key {
            "g" if g => Motion::Top,
            "j" | "down" if g => Motion::RowDown,
            "k" | "up" if g => Motion::RowUp,
            "e" if g => Motion::BackEnd,
            "E" if g => Motion::BigBackEnd,
            "_" if g => Motion::LastNonBlank,
            "m" if g => return Command::Comment,
            "s" if g => return Command::Crumbs,
            "d" if g => return Command::Definition,
            "r" if g => return Command::References,
            "h" if g => return Command::Hover,
            "v" if g => return Command::Reselect,
            "i" if g => return Command::Insert { enter: Enter::Last, count },
            _ if g => return Command::Unbound,
            "h" | "left" | "backspace" => Motion::Left,
            "l" | "right" | " " | "space" => Motion::Right,
            "j" | "down" => Motion::Down,
            "k" | "up" => Motion::Up,
            "w" => Motion::Word,
            "b" => Motion::Back,
            "e" => Motion::End,
            "W" => Motion::BigWord,
            "B" => Motion::BigBack,
            "E" => Motion::BigEnd,
            "}" | "{" => Motion::Paragraph { forward: key == "}" },
            // The last `f` again; `,` the other way.
            ";" | "," => {
                let Some((by, to)) = self.found else { return Command::Unbound };
                let turned = if by.is_lowercase() { by.to_ascii_uppercase() } else { by.to_ascii_lowercase() };
                find_by(if key == ";" { by } else { turned }, to, true)
            }
            "K" => return Command::Hover,
            "0" => Motion::LineStart,
            "^" => Motion::FirstNonBlank,
            "$" => Motion::LineEnd,
            "enter" | "+" => Motion::NextLine,
            "-" => Motion::PrevLine,
            "_" => Motion::ThisLine,
            "H" => Motion::Seen(Spot::Top),
            "M" => Motion::Seen(Spot::Middle),
            "L" => Motion::Seen(Spot::Bottom),
            "ctrl-o" | "ctrl-i" => return Command::Jump { back: key == "ctrl-o", count },
            "*" | "#" => return Command::Star { forward: key == "*", count },
            "G" => Motion::Bottom,
            "%" => Motion::Pair,
            "i" => return Command::Insert { enter: Enter::Before, count },
            "a" => return Command::Insert { enter: Enter::After, count },
            "I" => return Command::Insert { enter: Enter::LineFirst, count },
            "A" => return Command::Insert { enter: Enter::LineEnd, count },
            "o" => return Command::Insert { enter: Enter::Below, count },
            "O" => return Command::Insert { enter: Enter::Above, count },
            "R" => return Command::Insert { enter: Enter::Over, count },
            "v" => return Command::Visual(Mode::Visual),
            "V" => return Command::Visual(Mode::VisualLine),
            "ctrl-v" => return Command::Visual(Mode::VisualBlock),
            "n" | "N" => {
                let Some((text, whole, forward)) = self.last.clone() else { return Command::Unbound };
                return Command::Search { text, whole, forward: forward == (key == "n"), count };
            }
            _ => return Command::Unbound,
        };
        Command::Move { motion, count }
    }

    /// Drops what is typed of a command (another pane took the keys).
    pub fn clear(&mut self) {
        (self.count, self.g, self.bracket, self.z, self.typing) = (None, false, None, false, None);
        (self.find, self.op, self.object) = (None, None, None);
    }

    /// What is typed so far, for the status bar: `12`, `g`, `3g`, `]`, `2f`, `2d3`.
    pub fn pending(&self) -> Option<String> {
        let count = self.count.map(|n| n.to_string()).unwrap_or_default();
        let bracket = self.bracket.map_or("", |forward| if forward { "]" } else { "[" });
        let find = self.find.or(self.object).map(String::from).unwrap_or_default();
        let op = self.op.map(|(op, n)| format!("{}{}", n.map_or(String::new(), |n| n.to_string()), op.key()));
        let shown = format!(
            "{}{count}{}{bracket}{find}",
            op.unwrap_or_default(),
            if self.g {
                "g"
            } else if self.z {
                "z"
            } else {
                ""
            }
        );
        (!shown.is_empty() && self.typing.is_none()).then_some(shown)
    }

    /// `*` or `#` looked for `text`: `n` goes on with it.
    pub fn looked(&mut self, text: String, whole: bool, forward: bool) {
        self.last = Some((text, whole, forward));
    }

    /// `caret`'s selection is Visual's last, in the mode it is or was in.
    pub(crate) fn selects(&mut self, buffer: &Buffer, caret: &Caret) {
        let mode = Some(self.mode).filter(|mode| mode.visual()).or(self.selected.map(|last| last.mode));
        let ends = [caret.anchor, caret.head].map(|at| place(buffer, at));
        self.selected = Some(Selected { mode: mode.unwrap_or(Mode::Visual), ends, goal: caret.goal });
    }

    /// Its text's lines moved, from one undo step to another (`steps`): the last selection's with them.
    pub(crate) fn lines_moved(&mut self, splices: &[Splice], [from, to]: [u64; 2]) {
        self.places.moved(splices);
        let Some(was) = self.selected else { return };
        if let Some((_, back)) = self.unmoved.filter(|(step, _)| *step == to && from != to) {
            self.selected = Some(back);
            return;
        }
        let ends = was.ends.map(|[line, _]| line as u32);
        let turned = ends[0] > ends[1];
        let [first, last] = if turned { [ends[1], ends[0]] } else { ends };
        let mut now = moved_rows(splices, [first, last]).0.unwrap_or_else(|line| [line, line]);
        if turned {
            now.reverse();
        }
        let [a, b] = was.ends;
        self.selected = Some(Selected { ends: [[now[0] as usize, a[1]], [now[1] as usize, b[1]]], ..was });
        if from != to && self.selected != Some(was) {
            self.unmoved = Some((from, was));
        }
    }

    /// The search being typed, `/` or `?` first, for the pane's foot.
    pub fn search(&self) -> Option<String> {
        self.typing.as_ref().map(|(forward, text)| format!("{}{text}", if *forward { '/' } else { '?' }))
    }
}

/// `2d3w`: six words.
fn product(before: Option<u32>, after: Option<u32>) -> Option<u32> {
    match (before, after) {
        (Some(a), Some(b)) => Some(a.saturating_mul(b).min(MAX_COUNT)),
        _ => before.or(after),
    }
}

/// `by` (`f`, `F`, `t`, `T`) to `to`.
fn find_by(by: char, to: char, again: bool) -> Motion {
    Motion::Find { to, forward: by.is_lowercase(), till: matches!(by, 't' | 'T'), again }
}

/// The last line vim goes to: not the empty one after a final line break.
pub fn last_line(buffer: &Buffer) -> usize {
    let lines = buffer.lines();
    if lines > 1 && buffer.text().ends_with('\n') { lines - 2 } else { lines - 1 }
}

/// Where Normal mode's caret may be: on a character, never past a line's last (an empty line's
/// start is its own).
pub fn normal_at(buffer: &Buffer, at: usize) -> usize {
    let line = buffer.line_of(at);
    let start = buffer.line_start(line);
    let last = buffer.line(line).grapheme_indices(true).next_back().map_or(0, |(i, _)| i);
    buffer.snap(at.min(start + last))
}

/// An exclusive selection (a drag's, ⇧→'s) as Visual's: its later end, past the last character
/// selected, steps back onto it.
pub fn inclusive(buffer: &Buffer, caret: &Caret) -> Caret {
    let before = |at: usize| buffer.text()[..at].grapheme_indices(true).next_back().map_or(0, |(i, _)| i);
    let mut now = caret.clone();
    match now.head > now.anchor {
        true => now.head = before(now.head),
        false => now.anchor = before(now.anchor),
    }
    now
}

/// The grapheme after the one at `at`, or the text's end.
pub fn next(buffer: &Buffer, at: usize) -> usize {
    let text = buffer.text();
    text.get(at..).and_then(|rest| rest.graphemes(true).next()).map_or(text.len(), |g| at + g.len())
}

/// Where `a` types with the caret at `at`: after its character, never past its line's end.
pub(crate) fn appends_at(buffer: &Buffer, at: usize) -> usize {
    next(buffer, at).min(crate::vim_op::line_end(buffer, buffer.line_of(at))).max(at)
}

/// The selection Visual mode shows between its `anchor` and `head`: each end's character in it,
/// or (`VisualLine`) every line it touches whole, its break too.
pub fn selected(buffer: &Buffer, anchor: usize, head: usize, mode: Mode) -> Range<usize> {
    let (from, to) = (anchor.min(head), anchor.max(head));
    match mode {
        // Never a line's break: on an empty line, nothing.
        Mode::VisualBlock => {
            let line = buffer.line_of(to);
            from..next(buffer, to).min(buffer.line_start(line) + buffer.line(line).len()).max(from)
        }
        Mode::VisualLine => buffer.line_start(buffer.line_of(from))..buffer.line_start(buffer.line_of(to) + 1),
        _ => from..next(buffer, to),
    }
}

/// How many bytes of `text` are the spaces and tabs it starts with.
pub fn blanks(text: &str) -> usize {
    text.len() - text.trim_start_matches([' ', '\t']).len()
}

/// Line `line`'s first character that is no space or tab; on a blank line, its last.
pub fn first_non_blank(buffer: &Buffer, line: usize) -> usize {
    normal_at(buffer, buffer.line_start(line) + blanks(buffer.line(line)))
}

/// Where `motion` takes the caret at `at`, repeated `count` times (or naming a line, `5G`): its
/// byte, and the column `j` and `k` keep (`goal`; `usize::MAX`: each line's end, after `$`).
pub fn moved(
    buffer: &Buffer,
    at: usize,
    goal: Option<usize>,
    motion: Motion,
    count: Option<u32>,
) -> (usize, Option<usize>) {
    let times = count.unwrap_or(1).max(1) as usize;
    let (line, last) = (buffer.line_of(at), last_line(buffer));
    let start = buffer.line_start(line);
    let column = buffer.text()[start..at.max(start)].graphemes(true).count();
    let repeat = |step: fn(&str, usize, Kinds) -> usize, kinds: Kinds| {
        let mut p = at;
        for _ in 0..times {
            let to = step(buffer.text(), p, kinds);
            if to == p {
                break;
            }
            p = to;
        }
        p
    };
    let to = match motion {
        Motion::Left => {
            let before = buffer.text()[start..at].grapheme_indices(true).rev().nth(times - 1);
            before.map_or(start, |(i, _)| start + i)
        }
        Motion::Right => {
            let after = buffer.text()[at..start + buffer.line(line).len()].grapheme_indices(true).nth(times);
            after.map_or(start + buffer.line(line).len(), |(i, _)| at + i)
        }
        // The view's (`Wraps::stepped`, `Viewer::seen`).
        Motion::RowDown | Motion::RowUp | Motion::Seen(_) | Motion::Mark { .. } => return (at, goal),
        Motion::At { at, lines: true } => first_non_blank(buffer, buffer.line_of(at)),
        Motion::At { at, .. } => at,
        Motion::Down | Motion::Up => {
            let want = goal.unwrap_or(column);
            let to =
                if motion == Motion::Down { (line + times).min(last.max(line)) } else { line.saturating_sub(times) };
            let text = buffer.line(to);
            let at = text.grapheme_indices(true).nth(want).map_or(text.len(), |(i, _)| i);
            return (normal_at(buffer, buffer.line_start(to) + at), Some(want));
        }
        Motion::Word => repeat(word_start, kind),
        Motion::Back => repeat(word_back, kind),
        Motion::End => repeat(word_end, kind),
        Motion::BigWord => repeat(word_start, big_kind),
        Motion::BigBack => repeat(word_back, big_kind),
        Motion::BigEnd => repeat(word_end, big_kind),
        Motion::BackEnd => repeat(word_back_end, kind),
        Motion::BigBackEnd => repeat(word_back_end, big_kind),
        Motion::Find { to, forward, till, again } => {
            // Next to it already, `;` after a `t` goes on to the one after, as in vim.
            let skip = again && till && times == 1;
            match found(buffer, at, to, forward, till, times, skip) {
                Some(to) => to,
                None => return (at, goal),
            }
        }
        Motion::Paragraph { forward } => match paragraph(buffer, line, last, forward, times) {
            // Down from the last paragraph: the text's end.
            _ if forward && line > last => return (at, goal),
            Some(to) if forward && to == last => buffer.line_start(to) + buffer.line(to).len(),
            Some(to) => buffer.line_start(to),
            None => return (at, goal),
        },
        Motion::LineStart => start,
        Motion::FirstNonBlank => first_non_blank(buffer, line),
        Motion::LineEnd => {
            let to = (line + times - 1).min(last.max(line));
            return (normal_at(buffer, buffer.line_start(to) + buffer.line(to).len()), Some(usize::MAX));
        }
        Motion::LastNonBlank | Motion::ThisLine if line >= last && times > 1 => return (at, goal),
        Motion::LastNonBlank => {
            let to = (line + times - 1).min(last.max(line));
            let text = buffer.line(to).grapheme_indices(true).rev().find(|(_, g)| kind(g) != 0);
            buffer.line_start(to) + text.map_or(0, |(i, _)| i)
        }
        // No line that way: it stays, as vim.
        Motion::NextLine if line >= last => return (at, goal),
        Motion::PrevLine if line == 0 => return (at, goal),
        Motion::NextLine => first_non_blank(buffer, (line + times).min(last)),
        Motion::PrevLine => first_non_blank(buffer, line.saturating_sub(times)),
        Motion::ThisLine => first_non_blank(buffer, (line + times - 1).min(last.max(line))),
        Motion::Top | Motion::Bottom => {
            let named = count.map(|n| (n as usize).saturating_sub(1));
            let to = named.unwrap_or(if motion == Motion::Top { 0 } else { last }).min(last);
            first_non_blank(buffer, to)
        }
        // `50%`: a line by its share of the file, as vim rounds it; past 100, none.
        Motion::Pair if let Some(share) = count => match share {
            1..=100 => first_non_blank(buffer, ((share as usize * (last + 1)).div_ceil(100)) - 1),
            _ => at,
        },
        Motion::Pair => pair(buffer, at).unwrap_or(at),
    };
    // A motion from a line of the text stops at its last line's end, not on the empty line after
    // a final break (`w` at the last word); one from that empty line (`o` made it) stays there.
    let to = if line <= last { to.min(buffer.line_start(last) + buffer.line(last).len()) } else { to };
    (normal_at(buffer, to), None)
}

/// The bracket that pairs with the first of `()[]{}` from `at` to its line's end, by nesting
/// alone (one in a string counts). `None`: no bracket there, or no pair.
pub(crate) fn pair(buffer: &Buffer, at: usize) -> Option<usize> {
    const PAIRS: [(u8, u8); 3] = [(b'(', b')'), (b'[', b']'), (b'{', b'}')];
    let text = buffer.text().as_bytes();
    let line = buffer.line_of(at);
    let end = buffer.line_start(line) + buffer.line(line).len();
    let of = |c: u8| PAIRS.into_iter().find(|(open, close)| c == *open || c == *close);
    let from = (at..end).find(|i| of(text[*i]).is_some())?;
    let (open, close) = of(text[from])?;
    let (this, other) = if text[from] == open { (open, close) } else { (close, open) };
    let mut deep = 0usize;
    let mut closes = |i: &usize| {
        match text[*i] {
            c if c == this => deep += 1,
            c if c == other => deep -= 1,
            _ => {}
        }
        deep == 0
    };
    if this == open { (from..text.len()).find(&mut closes) } else { (0..=from).rev().find(&mut closes) }
}

/// The `times`th `to` on `at`'s line after it, or before it; `till`, the character short of it.
/// `skip`: the character next to `at` is not looked at.
pub(crate) fn found(
    buffer: &Buffer,
    at: usize,
    to: char,
    forward: bool,
    till: bool,
    times: usize,
    skip: bool,
) -> Option<usize> {
    let line = buffer.line_of(at);
    let start = buffer.line_start(line);
    // Read only as far as the hit: a line may be megabytes. `é` typed as two is an `e`, as in vim.
    let hit = |chars: &mut dyn Iterator<Item = (usize, &str)>| {
        let (mut short, mut left) = (at, times);
        for (n, (i, g)) in chars.enumerate() {
            if g.starts_with(to) && (n > 0 || !skip) {
                left -= 1;
                if left == 0 {
                    return Some(if till { short } else { i });
                }
            }
            short = i;
        }
        None
    };
    if forward {
        let rest = &buffer.text()[at..start + buffer.line(line).len()];
        return hit(&mut rest.grapheme_indices(true).skip(1).map(|(i, g)| (at + i, g)));
    }
    hit(&mut buffer.text()[start..at].grapheme_indices(true).rev().map(|(i, g)| (start + i, g)))
}

/// The line `times` paragraphs on from `line`: an empty one past a line that is not, or the text's
/// first or last. `None`: fewer are left (vim then stays).
pub(crate) fn paragraph(buffer: &Buffer, line: usize, last: usize, forward: bool, times: usize) -> Option<usize> {
    let mut at = line.min(last);
    for left in (0..times).rev() {
        let mut text = !buffer.line(at).is_empty();
        loop {
            let next = if forward { Some(at + 1).filter(|to| *to <= last) } else { at.checked_sub(1) };
            let Some(next) = next else {
                if left > 0 {
                    return None;
                }
                break;
            };
            at = next;
            let row = buffer.line(at);
            text |= !row.is_empty();
            // A form feed starts a page, and a paragraph.
            if text && (row.is_empty() || row.starts_with('\u{c}')) {
                break;
            }
        }
    }
    Some(at)
}

/// How a word motion tells characters apart.
type Kinds = fn(&str) -> u8;

/// `W`'s: blank or not.
pub(crate) fn big_kind(g: &str) -> u8 {
    kind(g).min(1)
}

/// A character's kind for word motions, by its first `char`: 0 blank, 1 punctuation, 2 a word's
/// (letters, digits, `_`).
pub(crate) fn kind(g: &str) -> u8 {
    match g.chars().next().unwrap_or(' ') {
        // A form feed is no blank to vim.
        c if c.is_whitespace() && !matches!(c, '\u{b}' | '\u{c}') => 0,
        c if c.is_alphanumeric() || c == '_' => 2,
        _ => 1,
    }
}

/// The kind of the character at `at`, for `W` if `big`.
pub(crate) fn kind_at(buffer: &Buffer, at: usize, big: bool) -> u8 {
    let g = buffer.text().get(at..).and_then(|rest| rest.graphemes(true).next()).unwrap_or(" ");
    if big { big_kind(g) } else { kind(g) }
}

/// True if a line with nothing on it starts at `i` (`\n` or `\r\n` there, a break or the text's
/// start before it).
fn empty_line(text: &str, i: usize) -> bool {
    (text[i..].starts_with('\n') || text[i..].starts_with("\r\n")) && (i == 0 || text.as_bytes()[i - 1] == b'\n')
}

/// The next word's start after `at` (`W`'s if `big`), or an empty line's. `None`: none left.
pub(crate) fn next_word(buffer: &Buffer, at: usize, big: bool) -> Option<usize> {
    let to = word_start(buffer.text(), at, if big { big_kind } else { kind });
    Some(to).filter(|to| *to < buffer.text().len())
}

/// `w`: the next word's start, or an empty line's; none left, the text's end.
fn word_start(text: &str, at: usize, kind: Kinds) -> usize {
    let mut chars = text[at..].grapheme_indices(true).map(|(i, g)| (at + i, g)).peekable();
    let Some((_, first)) = chars.next() else { return at };
    let k = kind(first);
    if k != 0 {
        while chars.next_if(|(_, g)| kind(g) == k).is_some() {}
    }
    // Over blanks to the next word; a line with nothing on it is one.
    for (i, g) in chars {
        match g {
            _ if kind(g) != 0 => return i,
            "\n" | "\r\n" if empty_line(text, i) => return i,
            _ => {}
        }
    }
    text.len()
}

/// `b`: the start of the word before `at`, or of an empty line; none, the text's start.
fn word_back(text: &str, at: usize, kind: Kinds) -> usize {
    let mut chars = text[..at].grapheme_indices(true).rev().peekable();
    while let Some(&(i, g)) = chars.peek() {
        if kind(g) != 0 {
            break;
        }
        if empty_line(text, i) {
            return i;
        }
        chars.next();
    }
    let Some(&(mut start, g)) = chars.peek() else { return 0 };
    let k = kind(g);
    while let Some((i, _)) = chars.next_if(|(_, g)| kind(g) == k) {
        start = i;
    }
    start
}

/// `ge`: the last character of the word before the one `at` is in, or an empty line; none, the
/// text's start.
fn word_back_end(text: &str, at: usize, kind: Kinds) -> usize {
    let here = text[at..].graphemes(true).next().map_or(0, kind);
    let mut chars = text[..at].grapheme_indices(true).rev().peekable();
    if here != 0 {
        while chars.next_if(|(_, g)| kind(g) == here).is_some() {}
    }
    chars.find(|&(i, g)| kind(g) != 0 || empty_line(text, i)).map_or(0, |(i, _)| i)
}

/// The word `*` looks for from `at`: the one there or next on its line, else what is not blank
/// (`false`: found inside other words too).
pub fn word_here(buffer: &Buffer, at: usize) -> Option<(std::ops::Range<usize>, bool)> {
    let line = buffer.line_of(at);
    let (start, text) = (buffer.line_start(line), buffer.line(line));
    let here = |least: u8| {
        let mut on = text[at - start..].grapheme_indices(true);
        on.find(|(_, g)| kind(g) >= least).map(|(i, g)| (at - start + i, kind(g)))
    };
    let (from, of) = here(2).or_else(|| here(1))?;
    let before = text[..from].grapheme_indices(true).rev().take_while(|(_, g)| kind(g) == of).last();
    // Not a word: on to a blank, as vim.
    let after = text[from..].grapheme_indices(true).find(|(_, g)| kind(g) < of);
    let to = after.map_or(text.len(), |(i, _)| from + i);
    Some((start + before.map_or(from, |(i, _)| i)..start + to, of == 2))
}

/// `e`: the last character of the word after `at` (or the one `at` is in, if not at its end);
/// none left, the text's end.
pub(crate) fn word_end(text: &str, at: usize, kind: Kinds) -> usize {
    let graphemes = text[at..].grapheme_indices(true).map(|(i, g)| (at + i, g));
    let mut chars = graphemes.skip(1).skip_while(|(_, g)| kind(g) == 0);
    let Some((mut end, g)) = chars.next() else { return text.len() };
    let k = kind(g);
    for (i, g) in chars {
        if kind(g) != k {
            break;
        }
        end = i;
    }
    end
}

/// True if a caret can stand at `at`: between characters as shown. By what is next to it, not its whole line.
fn stands(text: &str, at: usize) -> bool {
    GraphemeCursor::new(at, text.len(), true).is_boundary(text, 0).unwrap_or(false)
}

/// True if `at` is no part of a longer word. By whole characters: an accent typed after its letter is the
/// word's too.
fn stands_alone(text: &str, at: Range<usize>) -> bool {
    let word = |g: Option<&str>| g.is_some_and(|g| kind(g) == 2);
    stands(text, at.start)
        && stands(text, at.end)
        && !word(text[..at.start].graphemes(true).next_back())
        && !word(text[at.end..].graphemes(true).next())
}

/// Every place of `word` in `text`, those over one another too: of whole characters; `whole`: no part of
/// a longer word.
pub(crate) fn places(text: &str, word: &str, whole: bool) -> Vec<usize> {
    let step = word.chars().next().map_or(1, char::len_utf8);
    let next = |from: usize| text[from..].find(word).map(|i| from + i);
    let all = std::iter::successors(next(0).filter(|_| !word.is_empty()), |at| next(at + step));
    let alone = |at: &usize| {
        let at = *at..*at + word.len();
        if whole { stands_alone(text, at) } else { stands(text, at.start) && stands(text, at.end) }
    };
    all.filter(alone).collect()
}

/// Where the `count`th match of `text` is from `at` on (`forward`) or back, wrapping past the
/// text's end: a match's first byte, on a boundary. `whole`: no part of a longer word.
pub fn find(buffer: &Buffer, at: usize, text: &str, whole: bool, forward: bool, count: Option<u32>) -> Option<usize> {
    let hay = buffer.text();
    if text.is_empty() {
        return None;
    }
    let alone = |i: &usize| !whole || stands_alone(hay, *i..*i + text.len());
    let first = |from: usize| hay[from..].match_indices(text).map(|(i, _)| from + i).find(alone);
    let last = |end: usize| hay[..end].rmatch_indices(text).map(|(i, _)| i).find(alone);
    let one = |at: usize| -> Option<usize> {
        let found = if forward {
            first(next(buffer, at)).or_else(|| first(0))
        } else {
            // A match that starts before `at`, though it may end past it.
            let mut end = (at + text.len()).saturating_sub(1).min(hay.len());
            while !hay.is_char_boundary(end) {
                end -= 1;
            }
            last(end).or_else(|| last(hay.len()))
        };
        found
    };
    // Past one round of the text, a count goes round again: only what is left of a round is taken.
    let (count, mut at, mut first) = (count.unwrap_or(1).max(1), at, None);
    let mut n = 0;
    while n < count {
        at = one(at)?;
        n += 1;
        match first {
            None => first = Some(at),
            Some(first) if first == at => n = count - (count - n) % (n - 1),
            _ => {}
        }
    }
    // Snapped once: `snap` reads its line from the start, too slow for each of `99999n`'s.
    Some(buffer.snap(at))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "fn main() {\n    let x_1 = foo(2);\n\n    x_1\n}\n";

    fn press(vim: &mut Vim, keys: &[&str]) -> Vec<Command> {
        keys.iter().map(|key| vim.press(key)).collect()
    }

    fn go(b: &Buffer, at: usize, motion: Motion, count: Option<u32>) -> usize {
        moved(b, at, None, motion, count).0
    }

    #[test]
    fn counts_and_g_make_motions_and_letters_enter_modes() {
        let mut vim = Vim::default();
        let typed = press(&mut vim, &["1", "2", "g", "g"]);
        assert_eq!(typed[3], Command::Move { motion: Motion::Top, count: Some(12) });
        assert_eq!(press(&mut vim, &["3"]), [Command::Pending]);
        assert_eq!(vim.pending().as_deref(), Some("3"));
        assert_eq!(vim.press("j"), Command::Move { motion: Motion::Down, count: Some(3) });
        assert_eq!(vim.press("0"), Command::Move { motion: Motion::LineStart, count: None }, "0 alone: no count");
        assert_eq!(press(&mut vim, &["5", "G"])[1], Command::Move { motion: Motion::Bottom, count: Some(5) });
        assert_eq!(vim.press("o"), Command::Insert { enter: Enter::Below, count: None });
        assert_eq!(vim.press("V"), Command::Visual(Mode::VisualLine));
        // Esc drops a count; `g` then another key drops both.
        assert_eq!(press(&mut vim, &["4", "escape"]), [Command::Pending, Command::Cleared]);
        assert_eq!(press(&mut vim, &["g", "x"]), [Command::Pending, Command::Unbound]);
        assert_eq!((vim.pending(), vim.press("q")), (None, Command::Unbound));
        assert_eq!(vim.press("n"), Command::Unbound, "no search yet");
    }

    #[test]
    fn gm_and_bracket_n_are_the_comments_and_another_key_drops_them() {
        let mut vim = Vim::default();
        assert_eq!(press(&mut vim, &["g", "m"]), [Command::Pending, Command::Comment]);
        assert_eq!(vim.press("]"), Command::Pending);
        assert_eq!(vim.pending().as_deref(), Some("]"));
        assert_eq!(vim.press("n"), Command::CommentStep { forward: true, count: None });
        assert_eq!(press(&mut vim, &["[", "n"])[1], Command::CommentStep { forward: false, count: None });
        assert_eq!(press(&mut vim, &["]", "escape"]), [Command::Pending, Command::Cleared]);
        assert_eq!(press(&mut vim, &["]", "j"]), [Command::Pending, Command::Unbound]);
        assert_eq!(vim.press("j"), Command::Move { motion: Motion::Down, count: None });
    }

    #[test]
    fn percent_goes_to_the_other_bracket_or_that_far_into_the_file() {
        let b = Buffer::new("é if (a[(1)] == b) {\n    x(\n}\n");
        let at = |s: &str| b.text().find(s).unwrap();
        // From the line's next bracket, nested ones skipped, and back.
        assert_eq!(go(&b, 0, Motion::Pair, None), at(") {"));
        assert_eq!(go(&b, at(") {"), Motion::Pair, None), at("(a"));
        assert_eq!(
            (go(&b, at("[("), Motion::Pair, None), go(&b, at("] =="), Motion::Pair, None)),
            (at("] =="), at("[("))
        );
        assert_eq!((go(&b, at("{"), Motion::Pair, None), go(&b, at("}"), Motion::Pair, None)), (at("}"), at("{")));
        // No pair, or no bracket on the line: it stays.
        assert_eq!(go(&b, at("x("), Motion::Pair, None), at("x("));
        let none = Buffer::new("ab\n(c)\n");
        assert_eq!(go(&none, 0, Motion::Pair, None), 0);
        let ten = Buffer::new(&"x\n".repeat(10));
        assert_eq!([1, 50, 100, 101].map(|n| go(&ten, 4, Motion::Pair, Some(n))), [0, 8, 18, 4]);
    }

    #[test]
    fn f_and_t_go_to_a_character_on_the_line_and_semicolon_goes_on() {
        let b = Buffer::new("a(b, é, c)\n,x\n");
        let mut vim = Vim::default();
        let mut at = 0;
        let type_ = |vim: &mut Vim, at: &mut usize, keys: &[&str]| {
            for key in keys {
                if let Command::Move { motion, count } = vim.press(key) {
                    *at = go(&b, *at, motion, count);
                }
            }
            b.text()[*at..].chars().take(2).collect::<String>()
        };
        assert_eq!(vim.press(";"), Command::Unbound, "none yet");
        assert_eq!(type_(&mut vim, &mut at, &["f", ","]), ", ");
        assert_eq!(type_(&mut vim, &mut at, &[";"]), ", ");
        assert_eq!(at, b.text().find(", c").unwrap());
        assert_eq!(type_(&mut vim, &mut at, &[";"]), ", ", "never onto the next line");
        assert_eq!((type_(&mut vim, &mut at, &[","]), at), (", ".into(), 3));
        // `t` stops short of it; `;` goes on from there, `2;` counts the one it is next to.
        assert_eq!(type_(&mut vim, &mut at, &["0", "t", ","]), "b,");
        assert_eq!(type_(&mut vim, &mut at, &[";"]), "é,");
        assert_eq!(type_(&mut vim, &mut at, &["0", "t", ",", "2", ";"]), "é,");
        assert_eq!(type_(&mut vim, &mut at, &["$", "T", ","]), " c");
        assert_eq!(type_(&mut vim, &mut at, &[";"]), " é");
        assert_eq!(type_(&mut vim, &mut at, &["$", "2", "F", "space"]), " é");
        assert_eq!(type_(&mut vim, &mut at, &["0", "f", "é"]), "é,");
        // A digit or a command's letter is its character; too many, or Esc: nowhere.
        assert_eq!(press(&mut vim, &["f", "2"])[1], Command::Move { motion: find_by('f', '2', false), count: None });
        assert_eq!(press(&mut vim, &["3", "f"]), [Command::Pending, Command::Pending]);
        assert_eq!((vim.pending().as_deref(), vim.press("escape")), (Some("3f"), Command::Cleared));
        // Nowhere to go: it stays, and so does `$`'s column.
        assert_eq!(moved(&b, 0, Some(usize::MAX), find_by('f', ',', false), Some(3)), (0, Some(usize::MAX)));
        let two = Buffer::new("xe\u{301}y e");
        assert_eq!(go(&two, 0, find_by('f', 'e', false), None), 1, "an accent of its own");
    }

    #[test]
    fn braces_step_by_paragraph_and_big_words_end_at_blanks() {
        let b = Buffer::new("a\nb\n\n\nc\n  \nd\n\ne f\n");
        let line = |at: usize, forward: bool, count| b.line_of(go(&b, at, Motion::Paragraph { forward }, count));
        let start = |line: usize| b.line_start(line);
        // A run of empty lines is one gap; a line of blanks is none.
        assert_eq!([line(0, true, None), line(start(2), true, None), line(start(3), true, None)], [2, 7, 7]);
        assert_eq!([line(start(8), false, None), line(start(7), false, None), line(start(3), false, None)], [7, 3, 0]);
        assert_eq!((line(0, true, Some(2)), line(0, true, Some(9))), (7, 0), "past the last: it stays");
        assert_eq!(go(&b, start(8), Motion::Paragraph { forward: true }, None), b.text().find('f').unwrap());
        assert_eq!(go(&b, b.text().len(), Motion::Paragraph { forward: true }, None), b.text().len(), "`⌘↓`'s row");
        let b = Buffer::new("foo.bar(x) é-é\n\nend");
        let at = |s: &str| b.text().find(s).unwrap();
        assert_eq!(go(&b, 0, Motion::BigWord, None), at("é-é"));
        assert_eq!(go(&b, 0, Motion::BigWord, Some(2)), at("\nend"), "an empty line is one");
        assert_eq!(go(&b, 0, Motion::BigEnd, None), at(") "));
        assert_eq!(go(&b, at("é-é"), Motion::BigBack, None), 0);
    }

    #[test]
    fn a_search_is_typed_then_n_and_n_repeat_it_both_ways() {
        let mut vim = Vim::default();
        press(&mut vim, &["2", "/", "f", "o"]);
        assert_eq!(vim.search().as_deref(), Some("/fo"));
        assert_eq!(vim.pending(), None, "the foot shows it, not the status bar");
        assert_eq!(
            vim.press("enter"),
            Command::Search { text: "fo".into(), whole: false, forward: true, count: Some(2) }
        );
        assert_eq!(vim.press("N"), Command::Search { text: "fo".into(), whole: false, forward: false, count: None });
        press(&mut vim, &["?", "x", "backspace", "backspace"]);
        assert_eq!(vim.search(), None, "⌫ past `?` ends it");
        // `?↵`: the last again, backwards; Esc takes a search back.
        assert_eq!(
            press(&mut vim, &["?", "enter"])[1],
            Command::Search { text: "fo".into(), whole: false, forward: false, count: None }
        );
        assert_eq!(press(&mut vim, &["/", "a", "escape"])[2], Command::Cleared);
        assert_eq!(vim.press("n"), Command::Search { text: "fo".into(), whole: false, forward: false, count: None });
        let json = serde_json::to_value(&vim).unwrap();
        assert_eq!(json, serde_json::json!({"mode": "normal", "operating": false, "searching": false}));
    }

    #[test]
    fn line_motions_stay_on_characters_and_keep_the_column() {
        let b = Buffer::new(TEXT);
        let line1 = TEXT.find("    let").unwrap();
        // `l` stops on the line's last character, `h` on its first.
        assert_eq!(go(&b, 0, Motion::Right, Some(99)), 10);
        assert_eq!(go(&b, 5, Motion::Left, Some(99)), 0);
        assert_eq!(go(&b, line1 + 8, Motion::LineStart, None), line1);
        assert_eq!(go(&b, line1, Motion::FirstNonBlank, None), line1 + 4);
        assert_eq!(go(&b, line1, Motion::LineEnd, None), line1 + "    let x_1 = foo(2);".len() - 1);
        // `j` onto the empty line: its start; on, the column back. Never the empty row after the end.
        let (on_empty, goal) = moved(&b, line1 + 8, None, Motion::Down, None);
        assert_eq!(on_empty, TEXT.find("\n\n").unwrap() + 1);
        let (back, _) = moved(&b, on_empty, goal, Motion::Down, None);
        assert_eq!(back, TEXT.find("    x_1").unwrap() + 6, "x_1's end: the line is shorter");
        assert_eq!(go(&b, 0, Motion::Down, Some(99)), TEXT.rfind('}').unwrap());
        // `$` keeps each line's end through `j`.
        let (end, goal) = moved(&b, 0, None, Motion::LineEnd, None);
        assert_eq!((end, moved(&b, end, goal, Motion::Down, None).0), (10, line1 + 20));
        // `gg`, `G`: a line's first non-blank; a count names it.
        assert_eq!(go(&b, 0, Motion::Bottom, None), TEXT.rfind('}').unwrap());
        assert_eq!(go(&b, 0, Motion::Bottom, Some(2)), line1 + 4);
        assert_eq!(go(&b, 30, Motion::Top, None), 0);
        assert_eq!(go(&b, 0, Motion::Top, Some(999)), TEXT.rfind('}').unwrap());
        assert_eq!(go(&b, 0, Motion::NextLine, None), line1 + 4);
    }

    #[test]
    fn word_motions_take_words_punctuation_and_empty_lines_as_vim_does() {
        let b = Buffer::new(TEXT);
        let at = |s: &str| TEXT.find(s).unwrap();
        // fn ▸ main ▸ () ▸ { ▸ let (over the break) ▸ x_1 ▸ = ▸ foo ▸ ( ▸ 2 ▸ ); ▸ empty line ▸ x_1
        let mut stops = vec![0];
        for _ in 0..12 {
            stops.push(go(&b, *stops.last().unwrap(), Motion::Word, None));
        }
        let want =
            [0, 3, 7, 10, at("let"), at("x_1"), at("= "), at("foo"), at("(2"), at("2)"), at(");"), at("\n\n") + 1];
        assert_eq!(stops[..12], want);
        assert_eq!(stops[12], at("    x_1") + 4);
        // `b` back over the same stops; `e` to words' ends.
        assert_eq!(go(&b, at("    x_1") + 4, Motion::Back, None), at("\n\n") + 1);
        assert_eq!(go(&b, at("\n\n") + 1, Motion::Back, None), at(");"));
        assert_eq!(go(&b, at("let"), Motion::Back, Some(2)), 7);
        assert_eq!(go(&b, 0, Motion::End, None), 1);
        assert_eq!(go(&b, 1, Motion::End, None), 6);
        assert_eq!(go(&b, 0, Motion::End, Some(3)), 8, "`()`, punctuation, one word");
        // Past the last word: the last character.
        assert_eq!(go(&b, at("}"), Motion::Word, None), at("}"));
        assert_eq!(go(&b, 0, Motion::Back, None), 0);
    }

    #[test]
    fn visual_takes_both_ends_and_a_line_takes_whole_lines() {
        let b = Buffer::new("ab\ncd\n");
        assert_eq!(selected(&b, 1, 0, Mode::Visual), 0..2);
        assert_eq!(selected(&b, 1, 4, Mode::Visual), 1..5);
        assert_eq!(selected(&b, 4, 1, Mode::VisualLine), 0..6);
        assert_eq!(normal_at(&b, 2), 1, "never on a line's break");
        let e = Buffer::new("e\u{301}x\n\n");
        assert_eq!((normal_at(&e, 4), next(&e, 0)), (3, 3), "a cluster is one character");
        assert_eq!(normal_at(&e, 5), 5, "an empty line's start is its own");
    }

    #[test]
    fn words_step_whole_graphemes_and_stop_on_empty_crlf_lines() {
        let b = Buffer::new("e\u{301}clair test");
        assert_eq!(go(&b, 0, Motion::Word, None), "e\u{301}clair ".len());
        let crlf = Buffer::new("one\r\n\r\ntwo\r\n");
        assert_eq!(go(&crlf, 7, Motion::Back, None), 5, "the empty line between");
        let blank = Buffer::new("a\n   \nb\n");
        assert_eq!(go(&blank, 0, Motion::Word, None), 6, "a blank line is not a word");
    }

    #[test]
    fn a_huge_search_count_and_overlaps_stay_quick_and_go_back() {
        let long = Buffer::new(&"x".repeat(100_000));
        assert!(find(&long, 0, "x", false, true, Some(99_999)).is_some());
        let b = Buffer::new("banana");
        assert_eq!(find(&b, 1, "ana", false, true, None), Some(3));
        assert_eq!(find(&b, 3, "ana", false, false, None), Some(1));
    }

    #[test]
    fn the_empty_line_after_the_last_break_is_kept_once_the_caret_is_on_it() {
        let b = Buffer::new("abc\n");
        assert_eq!(go(&b, 4, Motion::LineStart, None), 4);
        assert_eq!(go(&b, 0, Motion::Word, None), 2);
    }

    #[test]
    fn search_wraps_and_counts() {
        let b = Buffer::new("one x two x three x\n");
        assert_eq!(find(&b, 0, "x", false, true, None), Some(4));
        assert_eq!(find(&b, 4, "x", false, true, Some(2)), Some(18));
        assert_eq!(find(&b, 18, "x", false, true, None), Some(4), "past the end: from the top");
        assert_eq!(find(&b, 4, "x", false, false, None), Some(18), "before the start: from the end");
        assert_eq!(find(&b, 0, "zz", false, true, None), None);
        assert_eq!(find(&b, 0, "", false, true, None), None);
    }

    /// `ge` and `gE`: the end of the word before, an empty line one too; `-`, `_` and `g_`.
    #[test]
    fn ge_goes_back_to_a_words_end_and_minus_to_the_line_above() {
        let b = Buffer::new("  ab.c d  \n\n e f\n");
        let ge = |at, count| go(&b, at, Motion::BackEnd, count);
        assert_eq!([ge(15, None), ge(13, None), ge(11, None), ge(7, None), ge(5, None)], [13, 11, 7, 5, 4]);
        assert_eq!([ge(4, None), ge(3, None), ge(0, None), ge(15, Some(3))], [3, 0, 0, 7]);
        assert_eq!(go(&b, 7, Motion::BigBackEnd, None), 5);
        assert_eq!([go(&b, 15, Motion::PrevLine, None), go(&b, 15, Motion::PrevLine, Some(2))], [11, 2]);
        assert_eq!([go(&b, 5, Motion::PrevLine, None), go(&b, 15, Motion::NextLine, None)], [5, 15], "none that way");
        assert_eq!(go(&b, 13, Motion::LastNonBlank, Some(2)), 13);
        assert_eq!([go(&b, 5, Motion::ThisLine, None), go(&b, 5, Motion::ThisLine, Some(3))], [2, 13]);
        assert_eq!([go(&b, 2, Motion::LastNonBlank, None), go(&b, 2, Motion::LastNonBlank, Some(3))], [7, 15]);
    }

    #[test]
    fn a_whole_word_is_no_part_of_a_longer_one() {
        let b = Buffer::new("aéa é aé é_ é");
        assert_eq!(find(&b, 0, "é", true, true, None), Some(5));
        assert_eq!(find(&b, 5, "é", true, true, None), Some(16));
        assert_eq!(find(&b, 5, "é", true, false, None), Some(16));
        assert_eq!(find(&b, 0, "a", true, true, None), None);
        // `é` as two: the same word as it, and no end of `caf`.
        let b = Buffer::new("e x e\u{301}x xe\u{301} x");
        assert_eq!(find(&b, 2, "x", true, true, None), Some(14));
        let b = Buffer::new("aéa é aé é_ é");
        assert_eq!(word_here(&b, 3), Some((0..4, true)));
        assert_eq!(word_here(&b, 4), Some((5..7, true)));
        assert_eq!(word_here(&Buffer::new("a => "), 1), Some((2..4, false)));
        assert_eq!(word_here(&Buffer::new("a  "), 1), None);
    }
}
