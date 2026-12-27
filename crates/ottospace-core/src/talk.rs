//! The right drawer: one conversation at a time, beside the workspace and in no tab. Today a
//! conversation is a task's agent in a terminal the shell hosts; what the drawer shows of it
//! is the shell's to draw. See `docs/ai/task-conversation.md`.

use serde::Serialize;

use crate::activity::Pulse;
use crate::tasks::TaskId;

/// The drawer's width in points when nobody has dragged it, and the least and most it takes.
pub const WIDTH: f32 = 480.;
pub const MIN_WIDTH: f32 = 320.;
pub const MAX_WIDTH: f32 = 1600.;

/// Whose a conversation is: a task's, or a session's that no task owns, by runner and id.
/// Drawn as the task's id, or as `{"runner": "claude", "id": "<uuid>"}`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Subject {
    Task(TaskId),
    Session { runner: String, id: String },
}

impl Subject {
    /// The task it is the conversation of, if it is a task's.
    pub fn task(&self) -> Option<TaskId> {
        match self {
            Subject::Task(id) => Some(*id),
            Subject::Session { .. } => None,
        }
    }
}

/// The conversation the drawer is on.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Talk {
    /// Whose it is.
    pub task: Subject,
    /// False: collapsed into the rail. The agent goes on; ⌘⇧R or its rail item opens it again.
    pub open: bool,
    /// The keyboard is in it: keys go to the agent, as in an app pane they go to the app.
    pub keys: bool,
}

/// The agent chip at the tab row's end: the selected space's conversation while it is closed.
/// A click on it opens the conversation (`Action::SpaceClick` on its space; on Home, `TalkToggle`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Chip {
    pub task: Subject,
    /// Its space's place on the top row. None: Home's, off the row.
    pub space: Option<usize>,
    /// As its dial's centre; `needs_you` also while it waits and its task is under Needs you.
    pub state: Pulse,
    /// `Working · cargo test`, `Needs you · git push`, `Idle`, `Ended`, `Failed`. The part
    /// after the dot is the agent's: an untrusted label.
    pub line: String,
}

impl Chip {
    /// What a click on it sends: on Home, off the row, the drawer's own key.
    pub fn click(&self) -> crate::Action {
        self.space.map_or(crate::Action::TalkToggle, |index| crate::Action::SpaceClick { index })
    }
}

/// The most characters of a call's label in the chip's line.
pub const CHIP_LABEL: usize = 60;

/// A call's label as the chip and the city show it: cleaned, on one line, cut to `CHIP_LABEL`.
/// None when nothing is left.
pub(crate) fn call_line(label: &str) -> Option<String> {
    // Cut before it is cleaned, and after: a label may be long.
    let label: String = label.chars().take(4 * CHIP_LABEL).collect();
    let label = crate::transcript::clean(&label).replace('\n', " ");
    Some(label.trim().chars().take(CHIP_LABEL).collect::<String>()).filter(|label| !label.is_empty())
}

/// The chip's line: the state's word, then what it waits on, cleaned and cut.
pub fn chip_line(state: Pulse, label: Option<&str>) -> String {
    let word = match state {
        Pulse::Running => "Working",
        Pulse::NeedsYou => "Needs you",
        Pulse::Idle => "Idle",
        Pulse::Ended => "Ended",
        Pulse::Error => "Failed",
    };
    match label.and_then(call_line) {
        Some(label) if matches!(state, Pulse::Running | Pulse::NeedsYou) => format!("{word} · {label}"),
        _ => word.to_string(),
    }
}

/// How many sessions' reads are kept, the last first.
pub const KEPT: usize = 8;

/// A task's badge: the first letters of the title's first two words,
/// or the first two letters of a one-word title, in capitals. Whole graphemes: `éte` → `ÉT`.
/// A mark is no letter: a pasted quote bar, a list's dash or box (`▎ Use the` → `UT`). An emoji is.
pub fn monogram(title: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let words: Vec<Vec<&str>> = (title.split_whitespace())
        .map(|word| word.graphemes(true).filter(|g| is_letter(g)).take(2).collect::<Vec<_>>())
        .filter(|word| !word.is_empty())
        .take(2)
        .collect();
    let letters: Vec<&str> = match &words[..] {
        [] => Vec::new(),
        [one] => one.iter().take(2).copied().collect(),
        [one, two, ..] => vec![one[0], two[0]],
    };
    letters.concat().to_uppercase()
}

/// A grapheme a badge may show: not a mark (ASCII punctuation, typographic punctuation such as
/// dashes and bullets, box drawing and block elements such as a quote bar `▎`), nor a space. A
/// mark with more after it is an emoji (`#️⃣`, `‼️`): a letter.
fn is_letter(grapheme: &str) -> bool {
    let mut chars = grapheme.chars();
    let Some(c) = chars.next() else { return false };
    if chars.next().is_some() {
        return true;
    }
    let mark =
        c.is_ascii_punctuation() || ('\u{2010}'..='\u{205E}').contains(&c) || ('\u{2500}'..='\u{259F}').contains(&c);
    !mark && !c.is_whitespace()
}

/// The monograms of the tasks, in order: each `monogram`, unless an earlier cell has it;
/// then the first letter and the first letter (not a space) where this title differs from the
/// earlier one's, else the first letter and the lowest number from 2 no cell has (short: it is read in a small disc).
pub fn monograms(titles: &[&str]) -> Vec<String> {
    // Each badge given, with the first cell that has it: a lookup, not a scan (hundreds of tasks).
    let mut given: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    // The next number of each first letter.
    let mut next: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut out: Vec<String> = Vec::with_capacity(titles.len());
    for (at, title) in titles.iter().enumerate() {
        let mut mono = monogram(title);
        if let Some(&earlier) = given.get(&mono) {
            // Letters read only as far as a free badge: a title may be a long pasted prompt.
            let mut mine = letters(title);
            let first = mine.next().unwrap_or_default();
            let theirs = letters(titles[earlier]).skip(1).map(Some).chain(std::iter::repeat(None));
            let parted = (mine.zip(theirs))
                .filter(|(m, t)| t.as_ref() != Some(m))
                .map(|(m, _)| format!("{first}{m}"))
                .find(|candidate| !given.contains_key(candidate));
            let numbered = || {
                let next = next.entry(first.clone()).or_insert(2);
                std::iter::repeat_with(|| {
                    *next += 1;
                    format!("{first}{}", *next - 1)
                })
                .find(|candidate| !given.contains_key(candidate))
            };
            mono = parted.or_else(numbered).unwrap_or_default();
        }
        given.entry(mono.clone()).or_insert(at);
        out.push(mono);
    }
    out
}

/// A title's letters, in capitals, read lazily.
fn letters(title: &str) -> impl Iterator<Item = String> + '_ {
    use unicode_segmentation::UnicodeSegmentation;
    title.graphemes(true).filter(|g| is_letter(g)).map(str::to_uppercase)
}

/// A width asked for (a drag of the drawer's edge), as one it may have.
pub fn width(asked: f32) -> f32 {
    crate::layout_file::bounded(asked, MIN_WIDTH, MAX_WIDTH, WIDTH)
}

/// What the drawer says of its agent apart from the title: the line at its foot, the folder in
/// its header only when it is not the default, and the facts of the title's hover.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct AgentLine {
    /// At the drawer's foot: the model in short, a mode that lets it act unasked and the folder
    /// it runs in, in short (`short_dir`): `haiku-5.5 · auto · ~/code/app`.
    pub foot: Option<String>,
    /// That mode asks for nothing at all (`bypassPermissions`): the foot is drawn as a warning.
    pub bypass: bool,
    /// Where it runs, in the header: only when not `default` (the task's repository, else home).
    pub folder: Option<String>,
    /// The title's hover, as (name, value): model, mode, running for, folder.
    pub facts: Vec<(&'static str, String)>,
}

/// Claude Code's permission modes that let the agent act without asking, by the word the foot
/// shows. `default`, `plan` and `dontAsk` ask or refuse: they are in the hover only.
const UNASKED: [(&str, &str); 3] = [("acceptEdits", "accept edits"), ("auto", "auto"), ("bypassPermissions", "bypass")];

/// Where an agent runs, as paths: `dir` its process's folder (or where it would start),
/// `default` its task's own (its repository, else home), `home` the home folder, `worktree` the
/// listed worktree `dir` is in, if any.
#[derive(Clone, Copy, Debug, Default)]
pub struct Place<'a> {
    pub dir: Option<&'a str>,
    pub default: Option<&'a str>,
    pub home: Option<&'a str>,
    pub worktree: Option<&'a str>,
}

/// The longest folder at the drawer's foot, in characters.
pub const DIR_CHARS: usize = 28;

/// `dir` at or below `root`: what follows `root` (`""`, `/src`).
pub(crate) fn below<'a>(dir: &'a str, root: &str) -> Option<&'a str> {
    let rest = dir.strip_prefix(root.trim_end_matches('/')).filter(|_| !root.is_empty())?;
    Some(rest).filter(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// `dir` with the home folder as `~`: `~/code/app`.
pub fn tilde(dir: &str, home: Option<&str>) -> String {
    home.and_then(|home| below(dir, home)).map_or_else(|| dir.to_string(), |rest| format!("~{rest}"))
}

/// A folder for the drawer's foot. In a listed worktree: from the worktree's folder name on
/// (`fix-login`, `fix-login/crates`). Else with the home folder as `~`. Longer than
/// `DIR_CHARS`: its middle is `…`, e.g. `~/code/a-long…/crates/core`.
pub fn short_dir(dir: &str, home: Option<&str>, worktree: Option<&str>) -> String {
    let name = |root: &'_ str| root.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string();
    let inside = worktree.and_then(|root| Some(format!("{}{}", name(root), below(dir, root)?)));
    cut_middle(&inside.filter(|text| !text.is_empty()).unwrap_or_else(|| tilde(dir, home)), DIR_CHARS)
}

/// `text` within `max` letters (graphemes): a longer one has `…` in its middle, its end kept.
pub(crate) fn cut_middle(text: &str, max: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let letters: Vec<&str> = text.graphemes(true).collect();
    if letters.len() <= max {
        return text.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let head = (max - 1) / 2;
    let tail = letters.len() - (max - 1 - head);
    format!("{}…{}", letters[..head].concat(), letters[tail..].concat())
}

/// Where a conversation happens, for the drawer's foot: its repository's name, the worktree
/// (its branch, else its folder's name) when not the repository's own checkout, and the folder:
/// below the checkout when deeper, the whole (`~`) only at a repository's own root or outside any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Where {
    pub repo: Option<String>,
    pub worktree: Option<String>,
    pub path: Option<String>,
    /// Each part whole, one a line: the hover.
    pub full: String,
}

/// A checkout listed in Repos, as `where_of` reads it: its name and folder.
#[derive(Clone, Copy, Debug)]
pub struct Checkout<'a> {
    pub name: &'a str,
    pub path: &'a str,
}

/// `dir` as `Where` says, in `repo` (and its `worktree`, if `dir` is in one), else in none.
/// e.g. `app · ~/code/app`, `app · fix-login · crates/core`, `~/notes`.
pub fn where_of(dir: &str, home: Option<&str>, repo: Option<Checkout>, worktree: Option<Checkout>) -> Where {
    let root = worktree.or(repo).map(|checkout| checkout.path);
    let deeper =
        root.and_then(|root| below(dir, root)).map(|rest| rest.trim_start_matches('/')).filter(|r| !r.is_empty());
    let path = match (repo, worktree) {
        (None, _) => Some(tilde(dir, home)),
        (Some(_), None) => Some(deeper.map_or_else(|| tilde(dir, home), str::to_string)),
        (Some(_), Some(_)) => deeper.map(str::to_string),
    };
    // Cut in its middle as the drawer's folder is, its last folder kept; whole on hover.
    let path = path.map(|path| cut_middle(&path, DIR_CHARS));
    let mut full = Vec::new();
    full.extend(repo.map(|repo| format!("Repository: {} ({})", repo.name, tilde(repo.path, home))));
    full.extend(worktree.map(|tree| format!("Worktree: {} ({})", tree.name, tilde(tree.path, home))));
    full.push(format!("Folder: {}", tilde(dir, home)));
    let (repo, worktree) = (repo.map(|r| r.name.to_string()), worktree.map(|w| w.name.to_string()));
    Where { repo, worktree, path, full: full.join("\n") }
}

/// The word for a mode that lets the agent act unasked (`auto`, `accept edits`, `bypass`); `None`
/// for one that asks or refuses.
pub fn unasked(mode: &str) -> Option<&'static str> {
    UNASKED.iter().find(|(name, _)| *name == mode).map(|(_, word)| *word)
}

/// The drawer's agent line. `model`: the one the CLI reported, else the one it was started
/// with (an id or a runner's name); `mode` as the CLI reported it; `secs` how long it has run,
/// while it runs; `place` where it runs (or would).
pub fn agent_line(model: Option<&str>, mode: Option<&str>, secs: Option<u64>, place: Place) -> AgentLine {
    let model = model.and_then(crate::sessions::short_model);
    let unasked = mode.and_then(unasked);
    let short = place.dir.map(|dir| short_dir(dir, place.home, place.worktree));
    let foot = [model.as_deref(), unasked, short.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let elapsed = secs.map(|s| if s < 3600 { format!("{}:{:02}", s / 60, s % 60) } else { format!("{}h", s / 3600) });
    let folder = place.dir.map(|dir| tilde(dir, place.home));
    let facts = [("Model", model.clone()), ("Mode", mode.map(str::to_string)), ("Running", elapsed)];
    let facts = facts.into_iter().chain([("Folder", folder.clone())]);
    AgentLine {
        foot: Some(foot).filter(|foot| !foot.is_empty()),
        bypass: mode == Some("bypassPermissions"),
        folder: folder.filter(|_| place.dir != place.default),
        facts: facts.filter_map(|(name, value)| Some((name, value?))).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drawer_says_its_model_at_its_foot_and_the_rest_on_hover() {
        let home = Some("/Users/me");
        let app = Place { dir: Some("/Users/me/code/app"), default: Some("/Users/me/code/app"), home, worktree: None };
        // The model in short, then the folder; a mode that asks is the hover's alone; the task's
        // own folder is not in the header.
        let line = agent_line(Some("claude-haiku-5-5"), Some("default"), Some(20), app);
        let foot = (line.foot.as_deref(), line.bypass, line.folder.as_deref());
        assert_eq!(foot, (Some("haiku-5.5 · ~/code/app"), false, None));
        let facts = [("Model", "haiku-5.5"), ("Mode", "default"), ("Running", "0:20"), ("Folder", "~/code/app")];
        assert_eq!(line.facts, facts.map(|(n, v)| (n, v.to_string())));
        // A mode that acts unasked stays in sight; bypass as a warning. Another folder: the header's too.
        let notes = Place { dir: Some("/Users/me/notes"), ..app };
        let line = agent_line(Some("claude-opus-5-5"), Some("auto"), None, notes);
        assert_eq!(
            (line.foot.as_deref(), line.folder.as_deref()),
            (Some("opus-5.5 · auto · ~/notes"), Some("~/notes"))
        );
        // Not started yet, no model known: where it would run is said all the same.
        assert_eq!(agent_line(None, None, None, app).foot.as_deref(), Some("~/code/app"));
        let foot = |mode| agent_line(Some("claude"), Some(mode), None, Place::default());
        assert_eq!(foot("acceptEdits").foot.as_deref(), Some("claude · accept edits"));
        assert_eq!(
            (foot("bypassPermissions").foot.as_deref(), foot("bypassPermissions").bypass),
            (Some("claude · bypass"), true)
        );
        assert_eq!((foot("plan").foot.as_deref(), foot("dontAsk").foot.as_deref()), (Some("claude"), Some("claude")));
        // Ended, nothing known but what it was started with: still said. An hour on: in hours.
        let line = agent_line(None, None, Some(7300), Place::default());
        assert_eq!((line.foot, line.facts), (None, vec![("Running", "2h".to_string())]));
        assert_eq!(agent_line(Some("not a model"), None, None, Place::default()).foot, None);
    }

    #[test]
    fn a_folder_is_said_from_home_or_its_worktree_and_cut_in_the_middle() {
        let home = Some("/Users/me");
        // Under home: `~`. Home itself. Outside it, or with no home known: as it is.
        assert_eq!(short_dir("/Users/me/code/app", home, None), "~/code/app");
        assert_eq!(short_dir("/Users/me", home, None), "~");
        assert_eq!(short_dir("/Users/meg/app", home, None), "/Users/meg/app");
        assert_eq!(short_dir("/srv/app", None, None), "/srv/app");
        assert_eq!(short_dir("/srv/app", Some(""), Some("")), "/srv/app");
        // A worktree: its folder's name, and what is below it. A worktree it is not in: no matter.
        let worktree = Some("/Users/me/.ottospace/worktrees/app/fix-login");
        assert_eq!(short_dir("/Users/me/.ottospace/worktrees/app/fix-login", home, worktree), "fix-login");
        assert_eq!(
            short_dir("/Users/me/.ottospace/worktrees/app/fix-login/crates", home, worktree),
            "fix-login/crates"
        );
        assert_eq!(short_dir("/Users/me/code/app", home, worktree), "~/code/app");
        // Long: the middle is cut, start and end stay, `DIR_CHARS` in all. Whole letters only.
        let long = short_dir("/Users/me/code/a-very-long-repository-name/crates/core", home, None);
        assert_eq!(long, "~/code/a-very…me/crates/core");
        assert_eq!(long.chars().count(), DIR_CHARS);
        let accents = format!("/srv/{}", "e\u{301}".repeat(40));
        let cut = short_dir(&accents, None, None);
        assert!(cut.starts_with("/srv/e\u{301}") && cut.ends_with("e\u{301}") && cut.contains('…'), "{cut}");
    }

    #[test]
    fn a_monogram_takes_whole_letters_of_the_first_two_words() {
        let cases = [
            ("fix the login loop", "FT"),
            ("refactor", "RE"),
            ("  spaced   out ", "SO"),
            ("été à Paris", "ÉÀ"),
            ("👩‍💻 ship it", "👩‍💻S"),
            ("e\u{301}clair", "E\u{301}C"),
            ("x", "X"),
            ("", ""),
        ];
        for (title, want) in cases {
            assert_eq!(monogram(title), want, "{title:?}");
        }
    }

    #[test]
    fn monograms_that_collide_take_the_first_letter_that_differs() {
        let titles = ["fix the login", "fix the logout", "fix tests", "fix the login", "refactor"];
        // `FT` three times: the later ones take the first letter where their titles part.
        assert_eq!(monograms(&titles), ["FT", "FO", "FE", "F2", "RE"]);
        assert_eq!(monograms(&["été", "étage"]), ["ÉT", "ÉA"]);
        assert_eq!(monograms(&[]), Vec::<String>::new());
        // A pasted quote bar, a list's marks, a bullet, a quote's `>`: no letters of the badge.
        let marked = ["▎ Use the Read tool", "- [ ] fix the login", "• tidy up", "> quoted note", "▎"];
        assert_eq!(marked.map(monogram), ["UT", "FT", "TU", "QN", ""]);
        // An emoji whose first scalar is a mark is an emoji: kept.
        assert_eq!(
            ["#\u{fe0f}\u{20e3} ship", "\u{203c}\u{fe0f} now"].map(monogram),
            ["#\u{fe0f}\u{20e3}S", "\u{203c}\u{fe0f}N"]
        );
        // A number already taken as a badge: the next.
        assert_eq!(monograms(&["a2", "a", "a", "a"]), ["A2", "A", "A3", "A4"]);
        // The four hundredth task's is short, too.
        let mut many: Vec<String> = (0..400).map(|i| format!("{} {i}", char::from(b'g' + (i % 20) as u8))).collect();
        many.extend(["fix it", "fix it"].map(String::from));
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(monograms(&many)[400..], ["FI", "F2"]);
    }

    #[test]
    fn a_width_is_kept_within_bounds() {
        let asked = [0., 400., 5000., f32::NAN, f32::INFINITY, -1.];
        assert_eq!(asked.map(width), [MIN_WIDTH, 400., MAX_WIDTH, WIDTH, WIDTH, MIN_WIDTH]);
    }

    /// Where a conversation happens, the owner's three things when they differ: repository,
    /// worktree, folder; one short line when they are one place.
    #[test]
    fn a_conversation_says_its_repository_worktree_and_folder_once_each() {
        let home = Some("/Users/me");
        let app = Checkout { name: "app", path: "/Users/me/code/app" };
        let fix = Checkout { name: "fix-login", path: "/tmp/wt/app-fix" };
        let short = |w: Where| (w.repo, w.worktree, w.path);
        let s = |text: &str| Some(text.to_string());
        // One place: the repository's name and its folder, once.
        assert_eq!(short(where_of("/Users/me/code/app", home, Some(app), None)), (s("app"), None, s("~/code/app")));
        // Deeper in it: only what is below.
        assert_eq!(
            short(where_of("/Users/me/code/app/crates/core", home, Some(app), None)),
            (s("app"), None, s("crates/core"))
        );
        // A worktree elsewhere (a temp folder): its name; the folder only when deeper than its root.
        assert_eq!(short(where_of("/tmp/wt/app-fix", home, Some(app), Some(fix))), (s("app"), s("fix-login"), None));
        let deep = where_of("/tmp/wt/app-fix/src", home, Some(app), Some(fix));
        assert_eq!(short(deep.clone()), (s("app"), s("fix-login"), s("src")));
        assert_eq!(
            deep.full,
            "Repository: app (~/code/app)\nWorktree: fix-login (/tmp/wt/app-fix)\nFolder: /tmp/wt/app-fix/src"
        );
        // In no listed repository: its path alone.
        assert_eq!(short(where_of("/Users/me/notes", home, None, None)), (None, None, s("~/notes")));
    }
}
