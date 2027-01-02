//! What is typed in place, where it will stand: a workspace's, a tab's or a task's name, a comment, a web
//! address. One at a time has the keyboard (`Mode::Inline`); ↵ keeps it (`Model::inline_submit`).

use serde::Serialize;

use crate::model::{Effect, Mode, Model, PaneId};
use crate::workbook::WorkbookId;

/// The longest name a workbook, a tab or a task may be given, in characters.
pub const MAX_NAME: usize = 40;

/// Why a socket client's request is refused while a name is typed.
pub const INPUT_ON: &str = "a name is being typed";

/// A name, or a line, that has the keyboard.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InlineInput {
    /// A workbook's name is being typed, in a text field as any other (in JSON: its text). ↵ keeps it.
    Workbook { workbook: WorkbookId, text: crate::edit::Field },
    /// An open tab's name is being typed in the tab itself (`tab`: its id). The user's alone.
    Tab { tab: u32, text: crate::edit::Field },
    /// A task's name is being typed in its row (Rename on its menu). The user's alone.
    Task { task: crate::tasks::TaskId, text: crate::edit::Field },
    /// A new worktree's branch is being typed in the rows of the repository at `repo`, as a
    /// workbook's name is. The user's alone.
    Worktree { repo: String, text: crate::edit::Field },
    /// A new project's (or area's) name is being typed in the Projects section; or `set`: a key of the
    /// project at that path, in its row. The user's alone. Its text and path are never in the state, as a
    /// project's title.
    Project {
        area: bool,
        #[serde(skip)]
        set: Option<(String, crate::note_front::Key)>,
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// A new to-do is being typed in the Projects section. The user's alone; its words are never in the state.
    Todo {
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// A web pane's address is being typed in its header (`model::web`). The user's alone. Its
    /// text is never in the state: an address may carry a token.
    Address {
        pane: PaneId,
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// A file's name is being typed in explorer `pane`: a new one's, or another for one. The user's alone;
    /// it and the file are never in the state.
    File {
        pane: PaneId,
        #[serde(skip)]
        of: crate::explorer::Naming,
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// A comment on viewer `pane`'s selection is being typed (`model::diff_comments`), `comment`'s
    /// if it writes one again. Its words are never in the state.
    Comment {
        pane: PaneId,
        comment: Option<u32>,
        /// It answers `comment`'s thread.
        reply: bool,
        /// Who will see it.
        to: crate::model::threads::Audience,
        /// The pull request picked, where that is one's; none: the one its lines are for.
        #[serde(skip)]
        pr: Option<u32>,
        /// Its field is the bigger one (⌃G).
        tall: bool,
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// A change to the app in pane `pane` is being typed in Design's line (`model::design`). The user's
    /// alone; its words are never in the state.
    Design {
        pane: PaneId,
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// A work packet for queue `station` is being typed in its card, on the city in `pane` (`factory_log`).
    /// The user's alone; its words are never in the state.
    Packet {
        pane: PaneId,
        #[serde(skip)]
        station: String,
        /// Why this packet goes back from its gate, `station`, instead.
        #[serde(skip)]
        back: Option<u64>,
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// The user's own note for `routine`'s next run is being typed on its board, in viewer `pane`
    /// (`routine_board`). Theirs alone; its words are never in the state.
    Board {
        pane: PaneId,
        #[serde(skip)]
        routine: String,
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// A new name for what viewer `pane`'s caret is on is being typed in the card beside it (`model::rename`). The
    /// user's alone; it is code, so never in the state.
    Rename {
        pane: PaneId,
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// The line an action of a section of `config.ts` asks for is being typed in its list, for the row `key` or the section
    /// (`model::own_sections`). The user's alone; its words are never in the state.
    Own {
        #[serde(skip)]
        of: crate::model::own_sections::Of,
        #[serde(skip)]
        key: Option<String>,
        #[serde(skip)]
        offer: crate::model::own_sections::Offer,
        #[serde(skip)]
        text: crate::edit::Field,
        /// Lines that failed while this one was typed: each is next after it.
        #[serde(skip)]
        left: Vec<String>,
    },
    /// A new app's, routine's or agent's name is being typed, over its box (`Model::compose_name`). The user's alone; its words are never
    /// in the state.
    Name {
        #[serde(skip)]
        text: crate::edit::Field,
    },
}

impl InlineInput {
    /// Whose field it is, as `Model::open_field` says it.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            InlineInput::Workbook { .. } => "workbook",
            InlineInput::Tab { .. } => "tab",
            InlineInput::Task { .. } => "task",
            InlineInput::Worktree { .. } => "worktree",
            InlineInput::Project { .. } | InlineInput::Todo { .. } => "project",
            InlineInput::Address { .. } => "address",
            InlineInput::File { .. } => "file",
            InlineInput::Comment { .. } => "comment",
            InlineInput::Design { .. } => "design",
            InlineInput::Name { .. } => "name",
            InlineInput::Packet { .. } => "packet",
            InlineInput::Board { .. } => "board",
            InlineInput::Rename { .. } => "rename",
            InlineInput::Own { .. } => "own",
        }
    }

    /// The text being typed.
    pub fn text(&self) -> &crate::edit::Field {
        match self {
            InlineInput::Workbook { text, .. }
            | InlineInput::Tab { text, .. }
            | InlineInput::Task { text, .. }
            | InlineInput::Worktree { text, .. }
            | InlineInput::Project { text, .. }
            | InlineInput::Address { text, .. }
            | InlineInput::File { text, .. }
            | InlineInput::Comment { text, .. }
            | InlineInput::Design { text, .. }
            | InlineInput::Packet { text, .. }
            | InlineInput::Board { text, .. }
            | InlineInput::Rename { text, .. }
            | InlineInput::Own { text, .. }
            | InlineInput::Todo { text }
            | InlineInput::Name { text } => text,
        }
    }

    pub(crate) fn text_mut(&mut self) -> &mut crate::edit::Field {
        match self {
            InlineInput::Workbook { text, .. }
            | InlineInput::Tab { text, .. }
            | InlineInput::Task { text, .. }
            | InlineInput::Worktree { text, .. }
            | InlineInput::Project { text, .. }
            | InlineInput::Address { text, .. }
            | InlineInput::File { text, .. }
            | InlineInput::Comment { text, .. }
            | InlineInput::Design { text, .. }
            | InlineInput::Packet { text, .. }
            | InlineInput::Board { text, .. }
            | InlineInput::Rename { text, .. }
            | InlineInput::Own { text, .. }
            | InlineInput::Todo { text }
            | InlineInput::Name { text } => text,
        }
    }
}

/// A name as it is kept: one line, trimmed, at most `MAX_NAME` characters.
pub(crate) fn clean(name: &str) -> String {
    let line: String = name.chars().filter(|c| !c.is_control()).collect();
    line.trim().chars().take(MAX_NAME).collect::<String>().trim_end().to_string()
}

/// `name` cleaned (`unnamed` if nothing is left), or `name 2`, `name 3`: the first not `taken`.
pub(crate) fn unique_name(name: &str, unnamed: &str, taken: impl Fn(&str) -> bool) -> String {
    let name = Some(clean(name)).filter(|name| !name.is_empty()).unwrap_or_else(|| unnamed.into());
    // The number fits too: a name of `MAX_NAME` characters gives up its last two for " 2".
    let numbered = (2..).map(|n: u32| {
        let number = format!(" {n}");
        let kept: String = name.chars().take(MAX_NAME.saturating_sub(number.len())).collect();
        format!("{}{number}", kept.trim_end())
    });
    std::iter::once(name.clone()).chain(numbered).find(|name| !taken(name)).unwrap_or(name)
}

impl Model {
    /// A name may take the keyboard from where nothing else is typed, or from another name.
    pub(crate) fn inline_may_start(&self) -> bool {
        matches!(self.mode(), Mode::Normal | Mode::List | Mode::Inline | Mode::Code) && !self.keys
    }

    /// ↵: keeps the typed name.
    pub(crate) fn inline_submit(&mut self, effects: &mut Vec<Effect>) {
        // A comment's words only come back from the editor: the next ↵ keeps them.
        if self.edits_comment() {
            return self.editor_done(effects);
        }
        match &self.inline_input {
            Some(InlineInput::Workbook { workbook, text }) => {
                let (workbook, text) = (*workbook, text.text().to_string());
                self.workbook_rename(workbook, &text);
                self.inline_input = None;
            }
            Some(InlineInput::Tab { tab, text }) => {
                let (tab, text) = (*tab, text.text().to_string());
                self.tab_rename(tab, &text);
                self.inline_input = None;
            }
            Some(InlineInput::Task { task, text }) => {
                let (task, text) = (*task, text.text().to_string());
                self.task_rename(task, &text);
                self.inline_input = None;
            }
            Some(InlineInput::Worktree { repo, text }) => {
                let (repo, branch) = (repo.clone(), text.text().trim().to_string());
                self.worktree_submit(repo, branch, effects);
            }
            Some(InlineInput::Project { set: Some((path, key)), text, .. }) => {
                let (path, key, typed) = (path.clone(), *key, text.text().to_string());
                self.project_key_submit(&path, key, &typed, effects);
            }
            Some(InlineInput::Project { area, text, .. }) => {
                let (area, title) = (*area, text.text().to_string());
                self.project_submit(area, &title, effects);
            }
            Some(InlineInput::Todo { text }) => {
                let typed = text.text().to_string();
                self.todo_submit(&typed, effects);
            }
            Some(InlineInput::Address { pane, text }) => {
                let (pane, typed) = (*pane, text.text().to_string());
                self.web_address_submit(pane, &typed, effects);
            }
            Some(InlineInput::Comment { pane, comment, reply, to, pr, text, .. }) => {
                let (pane, comment, reply, to, words) = (*pane, *comment, *reply, (*to, *pr), text.text().to_string());
                self.comment_keep(pane, comment, reply, to, &words);
                // A read while it was written: found again.
                self.comments_anchor_all(effects);
            }
            Some(InlineInput::Design { .. }) => self.design_submit(effects),
            Some(InlineInput::Name { .. }) => self.name_typed(),
            Some(InlineInput::Packet { .. }) => self.packet_submit(effects),
            Some(InlineInput::Board { .. }) => self.board_submit(effects),
            Some(InlineInput::Rename { .. }) => self.rename_submit(effects),
            Some(InlineInput::File { .. }) => self.explorer_named(effects),
            Some(InlineInput::Own { .. }) => self.own_typed(effects),
            _ => {}
        }
    }
}
