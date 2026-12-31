//! The file viewer's rules: what a file is shown as, what the shell read of it, where the view
//! is, and the path under a ⌘-click in a terminal. Pure: the shell reads and watches the file,
//! and never puts its text in the state. Design: `docs/ai/file-viewer.md`.

use crate::insets::Insets;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::model::PaneId;
use crate::vim::Keys;
use crate::vim_edit::Spot;

/// The most bytes the viewer reads of a file: past it, "too large".
pub const MAX_BYTES: u64 = 5 * 1024 * 1024;
/// The longest path a viewer opens.
pub const MAX_PATH: usize = 4096;
/// The most bytes of a picture read: whatever evidence takes, its viewer opens.
pub const MAX_IMAGE_BYTES: u64 = crate::evidence::MAX_BYTES;
/// The most pixels kept decoded of a picture, every frame of an animation together: 160 MB of
/// colour. A longer animation is decoded as it plays.
pub const MAX_PIXELS: u64 = 40_000_000;
/// The most pixels in a frame of an animation decoded as it plays (a 4K one is 8.3 million).
pub const MAX_FRAME_PIXELS: u64 = 10_000_000;
/// How near or far a picture may be zoomed: a pixel at most this many points, at least this share.
pub const MAX_ZOOM: f32 = 32.;
pub const MIN_ZOOM: f32 = 0.05;
/// A step of ⌘= or ⌘-.
pub const ZOOM_STEP: f32 = 1.25;
/// How far a zoomed picture may be moved from centred, in points, either way.
pub const MAX_PAN: f32 = 1_000_000.;

/// What a file is shown as, by its name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shows {
    /// Drawn by the conversation's markdown renderer.
    Markdown,
    /// Source code: lines with their numbers (colours come with the markdown pass).
    Code,
    /// Any other text: lines with their numbers.
    #[default]
    Text,
    /// A PNG, JPEG, GIF, WebP, BMP or TIFF, drawn as a picture; a GIF or WebP's frames play.
    Image,
}

const MARKDOWN: &[&str] = &["md", "markdown", "mdx", "mdown"];
const IMAGES: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff"];
const CODE: &[&str] = &[
    "rs", "ts", "mts", "cts", "tsx", "js", "jsx", "mjs", "cjs", "py", "rb", "go", "swift", "kt", "java", "c", "h",
    "cc", "cpp", "hpp", "m", "mm", "cs", "sh", "bash", "zsh", "fish", "json", "jsonl", "yaml", "yml", "toml", "sql",
    "diff", "patch", "html", "css", "scss", "xml", "svg", "lua", "php", "pl", "r", "scala", "zig", "nix", "proto",
    "graphql", "vue", "svelte",
];
const TEXT: &[&str] = &["txt", "text", "log", "csv", "tsv", "ini", "cfg", "conf", "env", "lock", "gitignore"];
/// Files known by their whole name.
const NAMED: &[&str] = &["Makefile", "Dockerfile", "LICENSE", "README", "CHANGELOG", "Gemfile", "Rakefile", "Procfile"];

/// A language with a grammar in the shell (`syntax.rs`): its index is its row in `GRAMMARS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Rust,
    TypeScript,
    Tsx,
    JavaScript,
    Json,
    Toml,
    Python,
    Bash,
    Go,
    C,
    Cpp,
    Java,
    CSharp,
    Ruby,
    Html,
    Css,
    Yaml,
    Sql,
    Swift,
    Kotlin,
    Php,
    /// PHP with no `<?php`, as a fence of it often is: only ever chosen for one.
    PhpOnly,
    Lua,
    Make,
    Xml,
    Markdown,
    /// Markdown's paragraphs and headings, inside its blocks: only ever injected.
    MarkdownInline,
}

/// A language's names: `name` (in the state) and `aliases` are what a fence's info string or an
/// injection calls it; `extensions` also name it; `files`, whole file names.
pub struct Grammar {
    pub lang: Lang,
    pub name: &'static str,
    extensions: &'static [&'static str],
    aliases: &'static [&'static str],
    files: &'static [&'static str],
}

const fn grammar(
    lang: Lang,
    name: &'static str,
    extensions: &'static [&'static str],
    aliases: &'static [&'static str],
    files: &'static [&'static str],
) -> Grammar {
    Grammar { lang, name, extensions, aliases, files }
}

/// Every `Lang`, in its order: the one table of extensions, file names and fence names.
pub const GRAMMARS: [Grammar; 27] = [
    grammar(Lang::Rust, "rust", &["rs"], &[], &[]),
    grammar(Lang::TypeScript, "typescript", &["ts", "mts", "cts"], &[], &[]),
    grammar(Lang::Tsx, "tsx", &["tsx"], &[], &[]),
    grammar(Lang::JavaScript, "javascript", &["js", "jsx", "mjs", "cjs"], &[], &[]),
    grammar(Lang::Json, "json", &["json"], &[], &[]),
    grammar(Lang::Toml, "toml", &["toml"], &[], &[]),
    grammar(Lang::Python, "python", &["py", "pyi"], &[], &[]),
    grammar(Lang::Bash, "bash", &["sh", "bash", "zsh"], &["shell"], &[]),
    grammar(Lang::Go, "go", &["go"], &["golang"], &[]),
    grammar(Lang::C, "c", &["c", "h"], &[], &[]),
    grammar(Lang::Cpp, "cpp", &["cpp", "cc", "cxx", "hpp", "hh", "hxx"], &["c++"], &[]),
    grammar(Lang::Java, "java", &["java"], &[], &[]),
    grammar(Lang::CSharp, "csharp", &["cs"], &["c#"], &[]),
    grammar(Lang::Ruby, "ruby", &["rb", "rake", "gemspec"], &[], &["Gemfile", "Rakefile"]),
    grammar(Lang::Html, "html", &["html", "htm"], &[], &[]),
    grammar(Lang::Css, "css", &["css"], &[], &[]),
    grammar(Lang::Yaml, "yaml", &["yaml", "yml"], &[], &[]),
    grammar(Lang::Sql, "sql", &["sql"], &[], &[]),
    grammar(Lang::Swift, "swift", &["swift"], &[], &[]),
    grammar(Lang::Kotlin, "kotlin", &["kt", "kts"], &[], &[]),
    grammar(Lang::Php, "php", &["php"], &[], &[]),
    grammar(Lang::PhpOnly, "php_only", &[], &[], &[]),
    grammar(Lang::Lua, "lua", &["lua"], &[], &[]),
    grammar(Lang::Make, "make", &["mk", "mak"], &["makefile"], &["Makefile", "makefile", "GNUmakefile"]),
    grammar(Lang::Xml, "xml", &["xml", "svg"], &[], &[]),
    grammar(Lang::Markdown, "markdown", &["md", "markdown", "mdown"], &[], &[]),
    grammar(Lang::MarkdownInline, "markdown_inline", &[], &[], &[]),
];

impl Lang {
    pub fn grammar(self) -> &'static Grammar {
        &GRAMMARS[self as usize]
    }
}

/// The language of the file at `path`, by its whole name (`Makefile`) or its extension, any case.
pub fn lang_of(path: &str) -> Option<Lang> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = extension(path);
    let found = GRAMMARS
        .iter()
        .find(|g| g.files.contains(&name) || ext.as_deref().is_some_and(|ext| g.extensions.contains(&ext)));
    found.map(|g| g.lang)
}

/// The language a fence's info string (```` ```ts ````) or an injection names, any case: its
/// name, an alias or an extension. `None`: plain.
pub fn lang_named(name: &str) -> Option<Lang> {
    let name = name.to_ascii_lowercase();
    let name = name.as_str();
    let found = GRAMMARS.iter().find(|g| g.name == name || g.aliases.contains(&name) || g.extensions.contains(&name));
    found.map(|g| g.lang)
}

fn extension(path: &str) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() || name.starts_with('.')).then(|| ext.to_ascii_lowercase())
}

/// What `path` is shown as. A name it does not know is text: the shell says "binary" if it is not.
pub fn shows(path: &str) -> Shows {
    match extension(path) {
        Some(ext) if MARKDOWN.contains(&ext.as_str()) => Shows::Markdown,
        Some(ext) if IMAGES.contains(&ext.as_str()) => Shows::Image,
        Some(ext) if CODE.contains(&ext.as_str()) => Shows::Code,
        // Every name a grammar has is code, or the viewer would not ask for it.
        _ if lang_of(path).is_some() => Shows::Code,
        _ => Shows::Text,
    }
}

/// True if a ⌘-click on `path` opens it in the viewer: a name known as markdown, code or text.
/// Any other file opens as it did before (a chat's link: revealed in Finder).
pub fn opens_on_click(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let known = |list: &[&str]| extension(path).is_some_and(|ext| list.contains(&ext.as_str()));
    known(MARKDOWN) || known(CODE) || known(TEXT) || NAMED.contains(&name) || lang_of(path).is_some()
}

/// A path the viewer may be asked for: absolute, one line, not too long.
pub fn sound(path: &str) -> bool {
    path.starts_with('/') && path.len() <= MAX_PATH && !path.chars().any(char::is_control)
}

/// What the shell read of the file, never its text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Read {
    /// Not read yet.
    #[default]
    Reading,
    /// Read and drawn: its lines.
    Shown { lines: u32 },
    /// A picture decoded and drawn: its size in pixels, its frames (one unless it plays; at
    /// least this many of a long animation, decoded as it plays) and its file's bytes.
    Picture { width: u32, height: u32, frames: u32, bytes: u64 },
    /// A picture past `MAX_PIXELS`, or a long animation whose frames are past
    /// `MAX_FRAME_PIXELS`: not decoded.
    TooManyPixels { width: u32, height: u32, frames: u32 },
    /// A picture its decoder could not read: broken, or not what its name says.
    Broken,
    /// "File not found".
    Missing,
    /// Larger than `MAX_BYTES`.
    TooLarge { bytes: u64 },
    /// A folder, a device, a pipe: only a regular file is read.
    NotFile,
    /// Text with a NUL byte or not UTF-8, or an image its first bytes do not make one.
    Binary,
    /// The file is there but could not be read (its permissions).
    Unreadable,
    /// A diff view's change since the last commit (`review`): its rows (a hunk's start or a
    /// line), the row each hunk starts at and (`ends`) ends at, the lines added and removed, and whether it was cut
    /// (`review::MAX_ROWS`); `gone`, the file is removed; `folds`, its unchanged stretches
    /// (`review::Patch::stretches`); `moved`, the code in it that only moved, its names never in
    /// the state.
    Diff {
        rows: u32,
        hunks: Vec<u32>,
        #[serde(default, skip_serializing)]
        ends: Vec<u32>,
        added: u32,
        removed: u32,
        cut: bool,
        #[serde(default, skip_serializing)]
        gone: bool,
        #[serde(default, skip_serializing)]
        folds: Vec<[u32; 2]>,
        #[serde(skip)]
        moved: Vec<crate::moves::Moved>,
    },
    /// A diff view of a file with no change since the last commit, or none git could read.
    NoChange,
}

/// A viewer pane's state, by pane. Its path is the pane's `Kind::File`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Viewer {
    pub shows: Shows,
    pub read: Read,
    /// The first line on show, from 0: a line of the file for code and text, a row of text's
    /// height for markdown.
    pub top: u32,
    /// The last place `top` may be, as the shell laid the file out; `None` until it has.
    pub most: Option<u32>,
    /// Lines on show.
    pub page: u32,
    /// What is typed of a move (`10`, `g`), shown in the status bar.
    pub pending: Keys,
    /// The pane that opened it to be reused (`OpenFile`'s `reuse`): its next file goes here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opener: Option<PaneId>,
    /// The lines it was opened at, drawn marked: within the file once read. Until the pane is
    /// asked for another place or file, or Esc.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marked: Option<Lines>,
    /// A picture's zoom, in points a pixel; `None`: fitted to the pane.
    pub zoom: Option<f32>,
    /// How far a zoomed picture is moved, in points, from centred.
    pub pan: [f32; 2],
    /// An animation plays (`true`) or stands on its first frame; `None`: as Reduce Motion says.
    pub playing: Option<bool>,
    /// Shows the file's change since the last commit, not the file (`review`): `top` is a row.
    pub diff: bool,
    /// The change picked in the city it opens at, by its place among them; else the first.
    #[serde(skip)]
    pub start_hunk: Option<u32>,
    /// It opens at its last change: `[c` came from the file after.
    #[serde(skip)]
    pub start_last: bool,
    /// The first row of the change `]c` or `[c` went to, drawn marked: until a move, or a read without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<u32>,
    /// `]c` (`true`) or `[c` past the last change that way: again, it goes on to the next file.
    #[serde(skip)]
    pub past: Option<bool>,
    /// A diff's page is the file as it was, else as it is; the other side's lines lie under it (`gb`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub before: bool,
    /// The parts of its file by its rows: as it is, and (a diff's) as it was. Never in the state.
    #[serde(skip)]
    pub outline: std::sync::Arc<[crate::outline::Outline; 2]>,
    /// The page the user turned to: else a removed file's is what it was.
    #[serde(skip)]
    pub side: Option<bool>,
    /// A diff from a review list's base (`review::Base`), not from the last commit. Never in the
    /// state: its branch's name.
    #[serde(skip)]
    pub base: Option<crate::review::Base>,
    /// A diff of a machine's worktree as last looked at (`model::looks`): its commit is another at each look.
    #[serde(skip)]
    pub(crate) there: bool,
    /// A diff its review list opened: the file's record there (`review::File::seen`), whose change it
    /// shows. `again`: asked to be read again for another, not read yet.
    #[serde(skip)]
    pub(crate) record: Option<String>,
    #[serde(skip)]
    pub(crate) again: bool,
    /// `]` or `[` typed, waiting for `c` (next or previous hunk): `true` for `]`.
    #[serde(skip)]
    pub bracket: Option<bool>,
    /// Rows picked to comment on (`V`): where it started and where its cursor is, from 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<[u32; 2]>,
    /// `d` typed over a selection, waiting for `c` (delete its comment).
    #[serde(skip)]
    pub delete: bool,
    /// A routine's viewer: its file and its notes, a tab each (Tab switches).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub routine: Option<RoutineTabs>,
    /// The editor's caret and selection in the file's text, or a diff's rows (only read:
    /// `types`): in the state `cursor` and `selection`, bytes.
    #[serde(flatten)]
    pub caret: Option<crate::caret::Caret>,
    /// Its cursors beside that one.
    #[serde(skip_serializing_if = "crate::cursors::Cursors::is_empty")]
    pub cursors: crate::cursors::Cursors,
    /// Vim's keys in it (`editor.vim`, with a caret): its mode, in the state `vim.mode`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vim: Option<crate::vim_edit::Vim>,
    /// Its file's real path, as the shell found it, links followed: every pane on one
    /// file shares its text (`Model::buffers`).
    #[serde(skip)]
    pub(crate) file: Option<String>,
    /// Its file's text differs from the file as last read or saved: its title has a dot.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dirty: bool,
    /// The file and its unsaved text disagree: the foot asks Keep mine or Take theirs. The file's,
    /// on each pane of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflict: Option<crate::caret::Conflict>,
    /// What opens between its lines, as the shell measured them: `top`, `most` and `page` count
    /// their rows too.
    #[serde(skip_serializing_if = "Insets::is_empty")]
    pub insets: Insets,
    /// Its lines too long for it, as the shell measured them; `insets` counts their rows. In the state: how
    /// many rows they take past their first.
    #[serde(skip_serializing_if = "crate::wraps::Wraps::is_empty")]
    pub wraps: crate::wraps::Wraps,
    /// Which of a diff's unchanged stretches are folded, by place. A comment's rows show all the same.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub folded: BTreeSet<usize>,
    /// Which of a diff's moved blocks are folded, by place: at first those that left from there.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub moved_folded: BTreeSet<usize>,
    /// The half of a move it opens at (`go` from the other): its line, and whether it left there.
    #[serde(skip)]
    pub(crate) start_move: Option<(u32, bool)>,
    /// The comment `]n` came from another file for, gone to once read.
    #[serde(skip)]
    pub(crate) landing: Option<Landing>,
    /// The row that stays where it is as they fold or open, if not `here`.
    #[serde(skip)]
    pub(crate) hold: Option<u32>,
    /// The thread in focus (`model::threads`), and the caret's place then: moved, it is no more.
    #[serde(serialize_with = "thread", skip_serializing_if = "Option::is_none")]
    pub(crate) thread: Option<(u32, usize)>,
    /// `z` typed where vim's keys are not: `a`, `M` or `R` folds.
    #[serde(skip)]
    pub(crate) fold: bool,
    /// The row a diff's caret is on, kept while its rows are read again.
    #[serde(skip)]
    pub(crate) on: Option<u32>,
    /// The row a jump takes a diff's caret to (`settle_diff_carets`).
    #[serde(skip)]
    pub(crate) goes: Option<u32>,
    /// A diff's `select` as the last step left it.
    #[serde(skip)]
    pub(crate) picked: Option<[u32; 2]>,
    /// The comment just kept here: once its inset is laid out, the view moves to show its words.
    #[serde(skip)]
    pub(crate) reveal: Option<u32>,
    /// How far down it was, 0 to 1, as Edit or Preview turned it, gone to once laid out; and where that
    /// put its caret: moved since, it stays.
    #[serde(skip)]
    pub(crate) turned: Option<(f32, usize)>,
}

fn thread<S: serde::Serializer>(thread: &Option<(u32, usize)>, s: S) -> Result<S::Ok, S::Error> {
    thread.map(|(id, _)| id).serialize(s)
}

/// A tab of a routine's viewer: its file, the notes its runs keep (`$OTTO_MEMORY`), or those left
/// for its next run (`routine_board`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutineTab {
    File,
    Memory,
    Board,
}

impl RoutineTab {
    pub const ALL: [RoutineTab; 3] = [RoutineTab::File, RoutineTab::Memory, RoutineTab::Board];

    /// As its control names it.
    pub fn name(self) -> &'static str {
        match self {
            RoutineTab::File => "file",
            RoutineTab::Memory => "memory",
            RoutineTab::Board => "board",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RoutineTab::File => "File",
            RoutineTab::Memory => "Memory",
            RoutineTab::Board => "Board",
        }
    }

    pub fn named(name: &str) -> Option<RoutineTab> {
        Self::ALL.into_iter().find(|tab| tab.name() == name)
    }

    /// Tab's next one, round.
    pub(crate) fn next(self) -> RoutineTab {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }
}

/// A routine's viewer's tabs, and the one on show.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RoutineTabs {
    pub name: String,
    pub file: String,
    pub notes: String,
    pub tab: RoutineTab,
}

impl RoutineTabs {
    /// The path its tab on show reads: the board, of no file, keeps the routine's.
    pub fn path(&self) -> &str {
        if self.tab == RoutineTab::Memory { &self.notes } else { &self.file }
    }
}

/// A change of a picture's zoom.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum ZoomStep {
    /// ⌘=: nearer by `ZOOM_STEP`.
    In,
    /// ⌘-: farther.
    Out,
    /// ⌘0: fitted to the pane again, centred.
    Fit,
    /// A pinch: nearer by `factor` (under 1: farther).
    By { factor: f32 },
}

/// The zoom after `step`, from `zoom` (`None`: fitted, at `fit` points a pixel). Kept within
/// `MIN_ZOOM` and `MAX_ZOOM` (or where it is, past them); `None`: fitted. A step that is not a
/// number, or from no size (a fit of 0), changes nothing.
pub fn zoomed(zoom: Option<f32>, fit: f32, step: ZoomStep) -> Option<f32> {
    let now = zoom.unwrap_or(fit);
    let factor = match step {
        ZoomStep::Fit => return None,
        ZoomStep::In => ZOOM_STEP,
        ZoomStep::Out => ZOOM_STEP.recip(),
        ZoomStep::By { factor } => factor,
    };
    let next = now * factor;
    if !(next.is_finite() && now.is_finite() && now > 0. && factor > 0.) {
        return zoom;
    }
    // A step never goes the other way: a picture fitted under `MIN_ZOOM` stays where it is going out.
    Some(next.clamp(MIN_ZOOM.min(now), MAX_ZOOM.max(now)))
}

/// Fold `n` turned.
pub(crate) fn turn(folded: &mut BTreeSet<usize>, n: usize) {
    if !folded.remove(&n) {
        folded.insert(n);
    }
}

/// A comment to go to: again as its rows change or its viewer's text comes, until the user's next act
/// or the next read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Landing {
    pub comment: u32,
    /// Asked for by the act now done: that one does not end it.
    pub asked: bool,
    /// Its rows, and whether the text was there, when last gone to.
    pub at: Option<([u32; 2], bool)>,
}

impl Viewer {
    /// A view of `path`, to type into: a markdown file's source, which Preview draws.
    pub fn new(path: &str, top: u32, opener: Option<PaneId>) -> Self {
        let shows = match shows(path) {
            Shows::Markdown => Shows::Code,
            other => other,
        };
        Viewer { shows, top, opener, ..Viewer::default() }
    }

    /// A diff view of `path`'s change (`review`), since the last commit or from `base`.
    pub fn diff(path: &str, opener: Option<PaneId>, base: Option<crate::review::Base>) -> Self {
        Viewer { diff: true, base, ..Viewer::new(path, 0, opener) }
    }

    /// The page of a review's brief: drawn markdown, of no file.
    pub fn brief(opener: Option<PaneId>, base: crate::review::Base) -> Self {
        Viewer { shows: Shows::Markdown, opener, base: Some(base), ..Viewer::default() }
    }

    /// Whether it shows a review's brief: its pane's path is no file's.
    pub fn is_brief(&self) -> bool {
        self.base.as_ref().is_some_and(crate::review::Base::is_brief)
    }

    /// Whether a review list may have opened it as a page: `]f` goes on to the next.
    pub fn is_page(&self) -> bool {
        self.diff || self.is_brief()
    }

    /// The rows it can scroll through: a file's lines, a diff's rows.
    pub fn rows(&self) -> u32 {
        match &self.read {
            Read::Shown { lines } => *lines,
            Read::Diff { rows, .. } => *rows,
            _ => 0,
        }
    }

    /// A diff's unchanged stretches, first and last row.
    pub fn stretches(&self) -> &[[u32; 2]] {
        match &self.read {
            Read::Diff { folds, .. } => folds,
            _ => &[],
        }
    }

    /// A diff's code that only moved, by its rows.
    pub fn moved(&self) -> &[crate::moves::Moved] {
        match &self.read {
            Read::Diff { moved, .. } => moved,
            _ => &[],
        }
    }

    /// The moved block row `at` is in; else, at a change `]c` went to, the next one of that change.
    pub(crate) fn moved_at(&self, at: u32) -> Option<usize> {
        let hunks: &[u32] = if let Read::Diff { hunks, .. } = &self.read { hunks } else { &[] };
        let next = hunks.iter().copied().find(|hunk| *hunk > at).unwrap_or(u32::MAX);
        let end = if self.change_shown().is_some() { next } else { at + 1 };
        self.moved().iter().position(|half| at <= half.rows[1] && half.rows[0] < end)
    }

    /// `moved_at`, else the first one on show from there.
    pub(crate) fn moved_near(&self, at: u32) -> Option<usize> {
        let below = self.insets.row(self.top.saturating_add(self.page));
        self.moved_at(at).or_else(|| self.moved().iter().position(|half| (at..below).contains(&half.rows[0])))
    }

    /// It folds any of them.
    pub fn folds_any(&self) -> bool {
        !(self.folded.is_empty() && self.moved_folded.is_empty())
    }

    /// The rows it folds into one each: unchanged stretches and moved blocks, in order.
    pub(crate) fn folds_asked(&self) -> Vec<[u32; 2]> {
        let stretches = self.folded.iter().filter_map(|n| self.stretches().get(*n).copied());
        let moved = self.moved_folded.iter().filter_map(|n| self.moved().get(*n).map(|half| half.rows));
        let mut all: Vec<_> = stretches.chain(moved).collect();
        all.sort_unstable();
        all
    }

    /// Its moved blocks as they are at first: those that left from there folded.
    pub(crate) fn moved_at_first(&self) -> BTreeSet<usize> {
        self.moved().iter().enumerate().filter(|(_, half)| half.away).map(|(n, _)| n).collect()
    }

    /// Its diff is between a clicked strip's commits, at its change; `false`: they are no commits.
    pub(crate) fn pin(&mut self, hunk: crate::model::city::Hunk) -> bool {
        let sound = crate::review::commit_id(&hunk.head) && crate::review::commit_id(&hunk.base);
        let Some(base) = self.base.as_mut().filter(|_| sound) else { return false };
        (base.base, base.head, self.start_hunk) = (hunk.base, Some(hunk.head), Some(hunk.row));
        true
    }

    /// `read` taken. Its stretches by place, as many as before; else all folded still, or none. Its moved
    /// blocks too, else as at first. Gives what it read before, and whether a diff's rows became a file's
    /// or back.
    pub(crate) fn take_read(&mut self, read: Read) -> (Read, bool) {
        let fresh = matches!(self.read, Read::Diff { .. }) != matches!(read, Read::Diff { .. });
        let (all, stretches, blocks) = (self.only_changes(), self.stretches().len(), self.moved().len());
        let was = std::mem::replace(&mut self.read, read);
        if fresh || self.stretches().len() != stretches {
            self.folded = (0..self.stretches().len()).filter(|_| all && !fresh).collect();
        }
        if fresh || self.moved().len() != blocks {
            self.moved_folded = self.moved_at_first();
        }
        (was, fresh)
    }

    /// Its unchanged stretch or moved block at row `at`, folded or open again; `false`: none there.
    pub(crate) fn fold_at(&mut self, at: u32) -> bool {
        let holds = |&[first, last]: &[u32; 2]| first <= at && at <= last;
        if let Some(n) = self.stretches().iter().position(holds) {
            turn(&mut self.folded, n);
        } else if let Some(n) = self.moved().iter().position(|half| holds(&half.rows)) {
            turn(&mut self.moved_folded, n);
        } else {
            return false;
        }
        true
    }

    /// Every unchanged stretch of its diff is folded.
    pub fn only_changes(&self) -> bool {
        !self.stretches().is_empty() && self.folded.len() == self.stretches().len()
    }

    /// A diff's changes, first and last row.
    pub fn changes(&self) -> Vec<[u32; 2]> {
        let Read::Diff { hunks, ends, .. } = &self.read else { return Vec::new() };
        hunks.iter().zip(ends).map(|(first, last)| [*first, *last]).collect()
    }

    /// A diff's rows on show.
    pub(crate) fn rows_shown(&self) -> Vec<u32> {
        use crate::insets::Shown;
        let row = |at| match self.insets.at(at) {
            Shown::Line(row) => row..row + 1,
            // Moved code folded: its one row says all of it.
            Shown::Fold { first, last } => first..last + 1,
            Shown::Wrap { .. } | Shown::Inset { .. } => 0..0,
        };
        (self.top..self.top.saturating_add(self.page)).flat_map(row).collect()
    }

    /// Its lines can be picked to comment on: a diff's rows, or a file's lines not drawn as markdown.
    pub fn selectable(&self) -> bool {
        self.shows != Shows::Markdown && matches!(self.read, Read::Diff { .. } | Read::Shown { .. })
    }

    /// The selection's first and last row.
    pub fn selected(&self) -> Option<[u32; 2]> {
        self.select.map(|[a, b]| [a.min(b), a.max(b)])
    }

    /// A new view of `path` at `at`.
    pub fn at(path: &str, at: Option<Lines>, opener: Option<PaneId>) -> Self {
        let mut view = Viewer::new(path, 0, opener);
        view.mark(at);
        view
    }

    /// The change `]c` went to, while its first row is on show.
    pub(crate) fn change_shown(&self) -> Option<u32> {
        let on = |at: &u32| (self.top..=self.top.saturating_add(self.page)).contains(&self.insets.shown(*at));
        self.change.filter(on)
    }

    /// The rows `c` comments on with none selected: the change gone to, or the row gone to when the page
    /// does not hold it; else a diff's caret's.
    pub(crate) fn change_rows(&self) -> Option<[u32; 2]> {
        let Some(at) = self.change_shown() else {
            return self.on.filter(|_| self.diff && self.caret.is_some()).map(|row| [row, row]);
        };
        let change = self.changes().into_iter().find(|[first, last]| (*first..=*last).contains(&at))?;
        Some(if change[1] - change[0] < self.page { change } else { [at, at] })
    }

    /// Drawn markdown: its source's text, if read before, is kept with no caret in it.
    pub(crate) fn drawn(&self) -> bool {
        self.shows == Shows::Markdown
    }

    /// The text at its caret can be typed in: a diff's is only read.
    pub fn types(&self) -> bool {
        self.caret.is_some() && !self.diff
    }

    /// Vim waits for the rest of a command, or a search is typed.
    pub(crate) fn vim_waits(&self) -> bool {
        self.vim.as_ref().is_some_and(|vim| vim.pending().is_some() || vim.search().is_some())
    }

    /// The row a diff's caret is on, while on show.
    pub(crate) fn caret_shown(&self) -> Option<u32> {
        let on_show = |row: &u32| {
            self.page == 0 || (self.top..=self.top.saturating_add(self.page)).contains(&self.insets.shown(*row))
        };
        self.on.filter(|_| self.diff && self.caret.is_some()).filter(on_show)
    }

    /// The row a diff's keys start from: the change gone to, else its caret's on show, else the first.
    pub(crate) fn here(&self) -> u32 {
        self.change_shown().or(self.caret_shown()).unwrap_or(self.insets.row(self.top))
    }

    /// `at` marked and put in view, `CONTEXT` lines below the top, fewer when the lines would not
    /// fit the page laid out; past the end once read, the last line. `None`: no mark, the view stays.
    pub fn mark(&mut self, at: Option<Lines>) {
        let Some(at) = at else { return };
        let at = match self.read {
            Read::Shown { lines } => at.within(lines),
            _ => Some(at),
        };
        if let Some(at) = at {
            let [first, last] = [at.first, at.last].map(|line| self.insets.shown(line.saturating_sub(1)));
            let room = if self.page == 0 { CONTEXT } else { self.page.saturating_sub(last - first + 1) };
            self.top = first.saturating_sub(CONTEXT.min(room));
            self.top = self.most.map_or(self.top, |most| self.top.min(most));
        }
        self.marked = at;
    }

    /// `follow`, and on the text's `last` line the view's end: the room under it shows, so the
    /// last line rests clear of the bottom edge. `clear`: as `follow`'s (a key's
    /// move: `Model::viewer_clear`; a page: none, it lands where it lands).
    pub(crate) fn follow_to_end(&mut self, row: u32, last: u32, clear: [u32; 2]) -> Option<u32> {
        self.follow_shown(self.insets.shown(row), row == last, clear)
    }

    /// Where the caret at byte `head` of `buffer` shows: its line's row, or the one of a wrapped line.
    pub fn caret_row(&self, buffer: &crate::buffer::Buffer, head: usize) -> u32 {
        let line = buffer.line_of(head);
        self.insets.shown(line as u32).saturating_add(self.wraps.row(line, head - buffer.line_start(line)))
    }

    /// `insets` opening between its lines, those wrapped and folded as they are.
    pub fn opened(&self, insets: Vec<crate::insets::Inset>) -> Insets {
        Insets::new(insets, self.rows()).folding(self.insets.folds().to_vec()).wrapping(self.wraps.rows())
    }

    /// `insets` in place of its own: what is at the top stays there.
    pub(crate) fn reopen(&mut self, insets: Insets) {
        let (more, less) = (insets.rows() + self.insets.less(), self.insets.rows() + insets.less());
        self.most = self.most.map(|most| most.saturating_add(more).saturating_sub(less));
        self.top = self.insets.moved(self.top, &insets);
        self.top = self.most.map_or(self.top, |most| self.top.min(most));
        self.insets = insets;
    }

    /// `wraps` in place of its own. Within a wrapped line, the text at the top stays there, not the row's
    /// number.
    pub(crate) fn rewrap(&mut self, wraps: Vec<crate::wraps::Wrap>) {
        let within = match self.insets.at(self.top) {
            crate::insets::Shown::Wrap { line, slice } => Some((line, self.wraps.start(line as usize, slice + 1))),
            _ => None,
        };
        self.wraps = crate::wraps::Wraps::new(wraps);
        self.reopen(self.insets.clone().wrapping(self.wraps.rows()));
        if let Some((line, from)) = within {
            let top = self.insets.shown(line).saturating_add(self.wraps.row(line as usize, from));
            self.top = self.most.map_or(top, |most| top.min(most));
        }
    }

    /// `H`, `M` or `L`: the line there, `count` lines in from the edge (`3H`), clear of the edges as
    /// the caret keeps.
    pub(crate) fn seen(&self, spot: Spot, count: Option<u32>, last: u32, [above, below]: [u32; 2]) -> u32 {
        let end = self.insets.shown(last).saturating_add(self.wraps.more(last as usize)).max(self.top);
        let bottom = self.top.saturating_add(self.page.max(1) - 1).min(end);
        let first = if self.top > 0 { (self.top + above).min(end) } else { 0 };
        let rows = [first, if bottom < end { bottom.saturating_sub(below).max(first) } else { end }];
        let line = |at: u32, down: bool| self.insets.line_near(at, rows, last, down).unwrap_or(self.insets.row(at));
        let (top, by) = (line(rows[0], true), count.unwrap_or(1).max(1) - 1);
        let foot = line(rows[1], false).max(top);
        match spot {
            Spot::Top => line(self.top, true).saturating_add(by).clamp(top, foot),
            // In a wrapped line's rows: that line.
            Spot::Middle => line((self.top + bottom) / 2, false),
            Spot::Bottom => line(bottom, false).saturating_sub(by).clamp(top, foot),
        }
    }

    /// `zt`, `zz` or `zb`: scrolled so row `row` shows there, clear of the edges.
    pub(crate) fn place(&mut self, row: u32, spot: Spot, clear: [u32; 2]) -> Option<u32> {
        let (page, most) = (self.page.max(1), self.most?);
        let [above, below] = clear.map(|rows| rows.min((page - 1) / 2));
        let top = match spot {
            Spot::Top => row.saturating_sub(above),
            Spot::Middle => row.saturating_sub((page - 1) / 2),
            Spot::Bottom => row.saturating_add(1 + below).saturating_sub(page),
        };
        let top = top.min(most);
        (top != std::mem::replace(&mut self.top, top)).then_some(top)
    }

    /// `follow_to_end`, of the caret.
    pub(crate) fn follow_caret(&mut self, buffer: &crate::buffer::Buffer, clear: [u32; 2]) -> Option<u32> {
        // Its rows are measured again at once, and it is followed then (`viewer_wraps`).
        if self.wraps.stale() || self.cursors.aside {
            return None;
        }
        let head = self.caret.as_ref()?.head;
        self.follow_shown(self.caret_row(buffer, head), buffer.line_of(head) + 1 == buffer.lines(), clear)
    }

    /// `follow` to row `shown`; `last`: of the text's last line.
    fn follow_shown(&mut self, shown: u32, last: bool, clear: [u32; 2]) -> Option<u32> {
        let moved = self.follow_row(shown, clear);
        match self.most {
            Some(most) if last && most > self.top && most <= shown => {
                self.top = most;
                Some(most)
            }
            _ => moved,
        }
    }

    /// Rows on show clear of the foot.
    pub(crate) fn clear(&self) -> u32 {
        self.page.saturating_sub(FOOT_ROWS).max(1)
    }

    /// At the change that starts at `row`: marked, and led to (`lead`). What was selected is left.
    pub(crate) fn change_at(&mut self, row: u32) -> Option<u32> {
        (self.change, self.past, self.goes) = (Some(row), None, Some(row));
        (self.select, self.thread) = (None, None);
        self.lead(row)
    }

    /// `row` put `CONTEXT` rows under the top, as far as the view goes. `Some`: its new top.
    pub(crate) fn lead(&mut self, row: u32) -> Option<u32> {
        let top = self.insets.shown(row).saturating_sub(CONTEXT);
        let top = self.most.map_or(top, |most| top.min(most));
        (std::mem::replace(&mut self.top, top) != top).then_some(top)
    }

    /// Vim's Replace has the keys.
    pub(crate) fn replaces(&self) -> bool {
        self.vim.as_ref().is_some_and(|vim| vim.mode == crate::vim_edit::Mode::Replace)
    }

    /// Drops what is typed of a command.
    pub(crate) fn drop_typed(&mut self) {
        (self.pending, self.bracket, self.delete, self.fold) = (Default::default(), None, false, false);
        self.vim.as_mut().map(crate::vim_edit::Vim::clear);
    }

    /// The file's `row` put on show, the view moving as little as it can, `clear` rows in from its
    /// top and its bottom edge. `Some`: its new top.
    pub(crate) fn follow(&mut self, row: u32, clear: [u32; 2]) -> Option<u32> {
        self.follow_row(self.insets.shown(row), clear)
    }

    /// `follow`, of a row on show.
    fn follow_row(&mut self, row: u32, clear: [u32; 2]) -> Option<u32> {
        let page = self.page.max(1);
        let [above, below] = clear.map(|rows| rows.min((page - 1) / 2));
        let top = if row < self.top.saturating_add(above) {
            row.saturating_sub(above)
        } else if row.saturating_add(below) >= self.top.saturating_add(page) {
            row.saturating_add(1 + below) - page
        } else {
            self.top
        };
        let top = self.most.map_or(top, |most| top.min(most));
        (top != self.top).then(|| {
            self.top = top;
            top
        })
    }
}

/// Rows at a view's end that the comment foot covers.
pub const FOOT_ROWS: u32 = 3;

/// Lines shown above a marked range when the view goes to it.
pub const CONTEXT: u32 = 3;

/// Lines of a file, from 1, both ends in: `12` is `12-12`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lines {
    pub first: u32,
    pub last: u32,
}

impl Lines {
    /// `None` for line 0, which no file has. Written backwards (`14-12`), the same lines.
    pub fn new(first: u32, last: u32) -> Option<Lines> {
        let (first, last) = (first.min(last), first.max(last));
        (first > 0).then_some(Lines { first, last })
    }

    /// Cut to a file of `lines`: past its end, its last line. `None`: an empty file.
    pub fn within(self, lines: u32) -> Option<Lines> {
        Lines::new(self.first.min(lines), self.last.min(lines))
    }

    /// `12` or `12-14`; a number past `u32` is past any file's end. `None`: anything else, or line 0.
    pub fn parse(text: &str) -> Option<Lines> {
        let (first, last) = text.split_once('-').unwrap_or((text, text));
        let number = |part: &str| digits(part).then(|| part.parse().unwrap_or(u32::MAX));
        Lines::new(number(first)?, number(last)?)
    }
}

fn digits(part: &str) -> bool {
    !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
}

/// `path` without a line written after it, and those lines: `a.rs:12` (`:12:3`, its column
/// dropped), `a.rs:12-14`. Line 0 is dropped and names none.
pub(crate) fn split_lines(path: &str) -> (&str, Option<Lines>) {
    let (mut path, mut lines) = (path, None);
    for _ in 0..2 {
        let Some((before, tail)) = path.rsplit_once(':') else { break };
        let (first, last) = tail.split_once('-').unwrap_or((tail, tail));
        if !(digits(first) && digits(last)) {
            break;
        }
        // Of two, the first is the line: `:12:3` is line 12.
        (path, lines) = (before, Lines::parse(tail));
    }
    (path, lines)
}

/// The path-like word at `col` of a terminal's `line`, as written, and the lines after it:
/// `src/main.rs:12:3` gives `src/main.rs` and line 12; quotes, brackets and a trailing `.` or `,`
/// are not of it. `None`: no word there, or one that names no file (`http://…`).
pub fn path_at(line: &str, col: usize) -> Option<(String, Option<Lines>)> {
    let chars: Vec<char> = line.chars().collect();
    let part = |c: char| !c.is_whitespace() && !matches!(c, '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '<' | '>' | '|');
    if !chars.get(col).is_some_and(|c| part(*c)) {
        return None;
    }
    let start = (0..col).rev().take_while(|at| part(chars[*at])).last().unwrap_or(col);
    let end = (col..chars.len()).take_while(|at| part(chars[*at])).last().map_or(col, |at| at + 1);
    let word: String = chars[start..end].iter().collect();
    let word = word.trim_end_matches(['.', ',', ';', ':']);
    if word.contains("://") {
        return None;
    }
    let (path, lines) = split_lines(word);
    (!path.is_empty() && !path.contains(':')).then(|| (path.to_string(), lines))
}

/// `typed` as an absolute path: as is, from `home` for `~/…`, else from `cwd`. `.` and `..`
/// are left for the disk to resolve. `None`: relative with no folder to start from.
pub fn absolute(typed: &str, cwd: Option<&str>, home: Option<&str>) -> Option<String> {
    let joined = match typed {
        _ if typed.starts_with('/') => typed.to_string(),
        "~" => home?.to_string(),
        _ if typed.starts_with("~/") => format!("{}/{}", home?.trim_end_matches('/'), &typed[2..]),
        _ => format!("{}/{typed}", cwd.filter(|dir| dir.starts_with('/'))?.trim_end_matches('/')),
    };
    sound(&joined).then_some(joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_shown_by_its_name() {
        assert_eq!(shows("/a/README.md"), Shows::Markdown);
        assert_eq!(shows("/a/Notes.MARKDOWN"), Shows::Markdown);
        assert_eq!(shows("/a/src/main.rs"), Shows::Code);
        assert_eq!(shows("/a/shot.PNG"), Shows::Image);
        assert_eq!(
            (shows("/a/LICENSE"), shows("/a/notes.txt"), shows("/a/.md")),
            (Shows::Text, Shows::Text, Shows::Markdown)
        );
        assert_eq!(shows("/a.b/file"), Shows::Text, "a dot in a folder is no extension");
    }

    #[test]
    fn a_click_opens_text_in_the_viewer_and_anything_else_as_before() {
        assert!(opens_on_click("/a/README.md") && opens_on_click("/a/x.rs") && opens_on_click("/a/Makefile"));
        assert!(opens_on_click("/a/build.log"));
        // Every name a grammar has: `.kts`, `GNUmakefile`.
        assert!(opens_on_click("/a/build.gradle.kts") && opens_on_click("/a/GNUmakefile"));
        assert!(!opens_on_click("/a/shot.png") && !opens_on_click("/a/doc.pdf") && !opens_on_click("/a/bin"));
    }

    #[test]
    fn a_language_by_its_file_name_or_a_fence() {
        for (at, grammar) in GRAMMARS.iter().enumerate() {
            assert_eq!(grammar.lang as usize, at, "{} out of order", grammar.name);
        }
        let of = |paths: [&str; 6]| paths.map(lang_of);
        assert_eq!(
            of(["/a/main.RS", "/a/x.mts", "/a/Makefile", "/a/Gemfile", "/a/x.hpp", "/a/.github/ci.yml"]),
            [Lang::Rust, Lang::TypeScript, Lang::Make, Lang::Ruby, Lang::Cpp, Lang::Yaml].map(Some)
        );
        assert_eq!((lang_of("/a/Dockerfile"), lang_of("/a/notes.txt"), lang_of("/a/x")), (None, None, None));
        let named = |names: [&str; 12]| names.map(lang_named);
        assert_eq!(
            named(["js", "JavaScript", "ts", "typescript", "sh", "zsh", "shell", "py", "yml", "c++", "cs", "golang"]),
            [
                Lang::JavaScript,
                Lang::JavaScript,
                Lang::TypeScript,
                Lang::TypeScript,
                Lang::Bash,
                Lang::Bash,
                Lang::Bash,
                Lang::Python,
                Lang::Yaml,
                Lang::Cpp,
                Lang::CSharp,
                Lang::Go
            ]
            .map(Some)
        );
        assert_eq!(
            [lang_named("cpp"), lang_named("csharp"), lang_named("rb"), lang_named("bash"), lang_named("rust")],
            [Lang::Cpp, Lang::CSharp, Lang::Ruby, Lang::Bash, Lang::Rust].map(Some)
        );
        assert_eq!((lang_named("brainfuck"), lang_named("")), (None, None));
        // Every file a grammar names is code, never text: else its grammar is never asked for.
        assert_eq!(
            (shows("/a/Makefile"), shows("/a/x.pyi"), shows("/a/x.kts")),
            (Shows::Code, Shows::Code, Shows::Code)
        );
        assert_eq!(shows("/a/README.md"), Shows::Markdown, "a markdown file has a Preview");
    }

    #[test]
    fn only_an_absolute_one_line_path_is_sound() {
        assert!(sound("/a/b.md"));
        assert!(!sound("a/b.md") && !sound("/a\nb") && !sound(&format!("/{}", "a".repeat(MAX_PATH))));
    }

    #[test]
    fn the_path_under_a_click() {
        let path = |line: &str, col| path_at(line, col).map(|(path, _)| path);
        let line = "error: src/main.rs:12:3: expected `;`";
        assert_eq!(path_at(line, 9), Some(("src/main.rs".into(), Lines::new(12, 12))));
        assert_eq!(path(line, 20).as_deref(), Some("src/main.rs"), "on its line number too");
        assert_eq!(path_at(line, 6), None, "a space");
        assert_eq!(path_at("see a.rs:12-14.", 5), Some(("a.rs".into(), Lines::new(12, 14))));
        assert_eq!(path_at("a.rs:0", 0), Some(("a.rs".into(), None)), "line 0 is none");
        assert_eq!(path("see (docs/a.md).", 7).as_deref(), Some("docs/a.md"));
        assert_eq!(path("open 'My.md', now", 7).as_deref(), Some("My.md"));
        assert_eq!(path_at("https://example.com/a.md", 3), None);
        assert_eq!(path("~/notes/today.md", 0).as_deref(), Some("~/notes/today.md"));
        assert_eq!(path_at("a:b", 0), None);
        assert_eq!(path_at("x", 9), None, "past the end");
    }

    #[test]
    fn lines_are_from_one_both_ends_in() {
        assert_eq!(Lines::parse("12"), Some(Lines { first: 12, last: 12 }));
        assert_eq!(Lines::parse("14-12"), Some(Lines { first: 12, last: 14 }), "backwards, the same lines");
        assert_eq!(
            Lines::parse("99999999999"),
            Lines::new(u32::MAX, u32::MAX),
            "past any end: the last line, once read"
        );
        for bad in ["0", "0-3", "", "-", "12-", "a", "1-2-3"] {
            assert_eq!(Lines::parse(bad), None, "{bad}");
        }
        let at = Lines { first: 40, last: 60 };
        assert_eq!((at.within(50), at.within(10), at.within(0)), (Lines::new(40, 50), Lines::new(10, 10), None));
        assert_eq!(split_lines("/a.rs:3:9"), ("/a.rs", Lines::new(3, 3)));
        assert_eq!(split_lines("/a.rs:x"), ("/a.rs:x", None));
    }

    #[test]
    fn a_view_opened_at_lines_marks_them_with_some_above() {
        let view = Viewer::at("/a/x.rs", Lines::new(40, 42), None);
        assert_eq!((view.top, view.marked, view.shows), (36, Lines::new(40, 42), Shows::Code));
        assert_eq!(Viewer::at("/a/x.rs", Lines::new(2, 2), None).top, 0, "near the top: from the top");
        // Markdown opens as its source.
        assert_eq!(Viewer::at("/a/x.md", None, None).shows, Shows::Code);
        // Read: past the end is the last line, an empty file has none.
        let mut view = Viewer { read: Read::Shown { lines: 10 }, most: Some(4), ..Viewer::default() };
        view.mark(Lines::new(30, 30));
        assert_eq!((view.marked, view.top), (Lines::new(10, 10), 4));
        // Laid out: only as many lines above as leave the range in view.
        let mut view = Viewer { read: Read::Shown { lines: 100 }, page: 10, ..Viewer::default() };
        view.mark(Lines::new(40, 47));
        assert_eq!(view.top, 37, "40 to 47 in rows 38 to 47");
        view.mark(Lines::new(40, 60));
        assert_eq!(view.top, 39, "taller than the page: its first line at the top");
        view.read = Read::Shown { lines: 0 };
        view.mark(Lines::new(3, 3));
        assert_eq!((view.marked, view.top), (None, 39));
    }

    #[test]
    fn a_typed_path_is_made_absolute() {
        assert_eq!(absolute("src/a.rs", Some("/w/app/"), None).as_deref(), Some("/w/app/src/a.rs"));
        assert_eq!(absolute("/etc/hosts", None, None).as_deref(), Some("/etc/hosts"));
        assert_eq!(absolute("~/n.md", None, Some("/Users/me")).as_deref(), Some("/Users/me/n.md"));
        assert_eq!((absolute("a.rs", None, None), absolute("a.rs", Some("rel"), None)), (None, None));
        assert_eq!(absolute("~/n.md", Some("/w"), None), None);
    }

    #[test]
    fn a_picture_zooms_in_steps_from_its_fit_within_bounds() {
        assert_eq!(shows("/a/scan.TIFF"), Shows::Image);
        assert_eq!(shows("/a/icon.bmp"), Shows::Image);
        // From fitted at 0.5 points a pixel: nearer by a step, farther, fitted again.
        assert_eq!(zoomed(None, 0.5, ZoomStep::In), Some(0.625));
        assert_eq!(zoomed(Some(1.), 0.5, ZoomStep::Out), Some(0.8));
        assert_eq!(zoomed(Some(4.), 0.5, ZoomStep::Fit), None);
        assert_eq!(zoomed(Some(30.), 0.5, ZoomStep::By { factor: 10. }), Some(MAX_ZOOM));
        assert_eq!(zoomed(None, 0.06, ZoomStep::By { factor: 0.1 }), Some(MIN_ZOOM));
        assert_eq!(zoomed(None, 0., ZoomStep::By { factor: 1.1 }), None, "no size: still fitted");
        // Fitted at 4%: farther stays at 4%, never nearer (review).
        assert_eq!(zoomed(None, 0.04, ZoomStep::Out), Some(0.04));
        // A pinch that is no number, or none, changes nothing.
        for factor in [f32::NAN, f32::INFINITY, 0., -2.] {
            assert_eq!(zoomed(Some(2.), 0.5, ZoomStep::By { factor }), Some(2.), "{factor}");
        }
        assert_eq!(zoomed(None, f32::NAN, ZoomStep::In), None);
    }
}
