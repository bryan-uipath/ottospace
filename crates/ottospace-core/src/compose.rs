//! The new-task box: one line of text becomes a task. Tags: `#project`, `>repo`, `@agent`,
//! `%worker`, `/path`, `$skill`, `^reference`, `p1`..`p9`; the rest, and every path, is the title.
//! See "Tags" in `docs/reference.md`.

use std::collections::BTreeSet;

use crate::tasks::MAX_TAG;

/// What one line says. e.g. `fix zoom flicker #canvas >app @claude p1`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub title: String,
    /// From `#canvas`: the project the task serves. A task need not have one.
    pub project: Option<String>,
    /// From `>app`: the name of a listed repository, as typed.
    pub repo: Option<String>,
    /// From `@claude`: who works the task. From `read`: as spelled where it was read.
    pub agent: Option<String>,
    /// From `@claude@high`: its effort level. Set by `read`; `parse` keeps it in `agent`.
    pub effort: Option<String>,
    /// Every `@agent` of the line with its effort, each agent once, in the order typed: two or more call
    /// them (`calls` flag). As `agent` and `effort` otherwise.
    pub agents: Vec<(String, Option<String>)>,
    /// From `+shared` on a line that calls several agents: they reach each other's panes.
    pub shared: bool,
    /// From `%atlas`: the paired worker it runs on (`workers` flag), as typed.
    pub machine: Option<String>,
    /// From `/src/export`, `~/notes` or `./src`: paths the task is about, as typed, each once.
    /// Each stays in the title too: the agent reads it there.
    pub paths: Vec<String>,
    /// Where each of `paths` was found, in the same order. Set by `read`; empty from `parse`.
    pub resolved: Vec<String>,
    /// From `$code-review`: skills to load for the task, each once. From `read`: as spelled
    /// where they were read.
    pub skills: Vec<String>,
    /// From `^Tab\ 1`: what is open that the task points at, by the name typed (no backslash),
    /// each once.
    pub refs: Vec<String>,
    pub priority: Option<u8>,
    /// The lines after the title's, as typed: the rest of what the task's agent is asked.
    pub body: Option<String>,
}

/// A tag in a line: where its word is (bytes), and its mark. `p`: a priority.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub range: std::ops::Range<usize>,
    pub mark: char,
}

/// A path word that names a file or directory, and where it was found.
#[derive(Clone, Debug, PartialEq)]
pub struct PathFound {
    /// The word, without the backslash before a space: `/src/export`, `~/My Notes`.
    pub typed: String,
    /// The absolute path: `/code/app/src/export`.
    pub resolved: String,
}

/// The agents and skills a tag may name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Names {
    pub agents: Vec<String>,
    pub skills: Vec<SkillName>,
}

/// A skill read, with its folders' group: which runners load it (`skills::loads`).
#[derive(Clone, Debug, PartialEq)]
pub struct SkillName {
    pub name: String,
    pub runner: crate::skills::Group,
}

/// A test's skill: Claude's, the default runner's.
#[cfg(test)]
impl From<&str> for SkillName {
    fn from(name: &str) -> Self {
        SkillName { name: name.to_string(), runner: crate::skills::Group::Claude }
    }
}

impl Names {
    /// These names, with only the skills `runner` loads, each once.
    pub fn loaded(&self, runner: Option<crate::runner::RunnerId>) -> Names {
        let mut seen = std::collections::HashSet::new();
        let loaded = self.skills.iter().filter(|skill| crate::skills::loads(runner, skill.runner));
        let skills = loaded.filter(|skill| seen.insert(&skill.name)).cloned().collect();
        Names { agents: self.agents.clone(), skills }
    }

    /// The skill `typed` names, as spelled where it was read.
    pub fn skill(&self, typed: &str) -> Option<&String> {
        self.skills.iter().map(|skill| &skill.name).find(|name| name.eq_ignore_ascii_case(typed))
    }
}

/// What the shell last read for a line. The core reads no disk: a tag counts only if its name
/// is here (or, for `>repo`, in the Repos list).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    pub names: Names,
    /// The line's path words that name a file or directory.
    pub paths: Vec<PathFound>,
    /// Paths that finish the one being typed. A directory ends in `/`.
    pub entries: Vec<String>,
}

/// The words of a line, as typed. A space after a backslash does not end a word: `~/My\ Notes`
/// is one. No other use of a backslash is special.
fn words(line: &str) -> Vec<&str> {
    spaced(line).into_iter().map(|at| &line[at]).collect()
}

/// Where each word of a line is, in bytes.
pub(crate) fn spaced(line: &str) -> Vec<std::ops::Range<usize>> {
    let (mut words, mut start, mut escaped) = (Vec::new(), None, false);
    for (at, c) in line.char_indices() {
        // A line break ends a word even after a backslash: a word is on one line.
        let ends = (c.is_whitespace() && !escaped) || c == '\n';
        match (ends, start) {
            (true, Some(from)) => {
                words.push(from..at);
                start = None;
            }
            (false, None) => start = Some(at),
            _ => {}
        }
        escaped = c == '\\' && !escaped;
    }
    words.extend(start.map(|from| from..line.len()));
    words
}

/// A word without its backslashes: each stood before a character to keep it in the word.
/// `My\ Notes` → `My Notes`; `a\\b` → `a\b`. A backslash at the very end keeps nothing, and goes.
pub fn unescape(word: &str) -> String {
    let mut plain = String::with_capacity(word.len());
    let mut chars = word.chars();
    while let Some(c) = chars.next() {
        match (c, chars.clone().next()) {
            ('\\', Some(kept)) => {
                plain.push(kept);
                chars.next();
            }
            ('\\', None) => {}
            _ => plain.push(c),
        }
    }
    plain
}

/// A name written to go into a line as one word: a backslash before each character that would
/// end the word (a space, a narrow no-break space, any white space) and before each backslash.
/// `unescape` gives the name back, whatever it holds.
pub fn escape(name: &str) -> String {
    let mut word = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_whitespace() || c == '\\' {
            word.push('\\');
        }
        word.push(c);
    }
    word
}

/// True if a name can be in the line at all: the line holds no control character (a line
/// break, a tab), so a name with one cannot be written, escaped or not.
pub fn writable(name: &str) -> bool {
    !name.chars().any(char::is_control)
}

/// True if `name` typed after `mark` reads as that very name: a name a `#`, `>`, `@` or `$`
/// tag can have. `My Project`, `2048` or `app.` would not.
pub fn taggable(mark: char, name: &str) -> bool {
    let tag = format!("{mark}{name}");
    // And one the line can hold: a control character in a name would be dropped from it.
    writable(name) && words(&tag) == [tag.as_str()] && self::name(&tag, mark) == Some(name)
}

/// Punctuation that ends a clause, not a name: `#canvas,` names `canvas`.
pub(crate) fn clause_end(c: char) -> bool {
    c.is_ascii_punctuation() && !matches!(c, '-' | '_')
}

/// A tag's name: starts with a letter, so `#123` (an issue), `> 3` and `$5` stay in the title.
pub(crate) fn name(word: &str, mark: char) -> Option<&str> {
    let name = word.strip_prefix(mark)?.trim_end_matches(clause_end);
    name.chars().next().filter(|c| c.is_alphabetic()).map(|_| name)
}

/// True if a word starts as a path does: `/`, `~/`, `./` or `../`. A `/` inside a word
/// (`and/or`, `11/14`, `https://`) starts none.
pub fn path_shaped(word: &str) -> bool {
    ["/", "~/", "./", "../"].iter().any(|start| word.starts_with(start))
}

/// True if the path starts in the task's repository: `./src`, `../app`.
pub fn relative(path: &str) -> bool {
    path.starts_with("./") || path.starts_with("../")
}

/// What a word may be as a path, most likely first: the word itself if it is `path_shaped` (and
/// not `/` alone), then the word without the punctuation that ends a clause (`/src/export,`). A
/// last part that is `.` or `..` is never cut. `word` is without its backslashes.
pub fn path_candidates(word: &str) -> Vec<&str> {
    let shaped = |path: &str| path_shaped(path) && path != "/";
    if !shaped(word) {
        return Vec::new();
    }
    let cut = word.trim_end_matches([',', '.', ';', ':', '!', '?', ')']);
    let dots = matches!(word.rsplit('/').next(), Some("." | ".."));
    if cut == word || dots || !shaped(cut) { vec![word] } else { vec![word, cut] }
}

/// The words of a line that may be paths, for the shell to look up: for each, what it may be,
/// most likely first. The first that exists is the path.
pub fn path_words(line: &str) -> Vec<Vec<String>> {
    // A path is shaped as typed: `\~/x` is a word that starts with a backslash.
    let shaped = |word: &&&str| path_shaped(word);
    let candidates = |word: &&str| path_candidates(&unescape(word)).into_iter().map(str::to_string).collect();
    words(line).iter().filter(shaped).map(candidates).filter(|list: &Vec<String>| !list.is_empty()).collect()
}

/// What a reference's word may name, most likely first: the word after `^` without its
/// backslashes (a name may end in a dot: `notes v1.`), then without the punctuation that ends
/// a clause. Any first character: a tab may be called `2`.
fn references(word: &str) -> Vec<String> {
    let Some(name) = word.strip_prefix('^').map(unescape).filter(|name| !name.is_empty()) else { return Vec::new() };
    let cut = name.trim_end_matches([',', '.', ';', ':', '!', '?']).to_string();
    if cut == name || cut.is_empty() { vec![name] } else { vec![name, cut] }
}

/// What a word is: the mark of its tag and what it names (`p`: a priority, named by its digit).
/// `None`: a word of the title. `known(mark, name)`: true if a `>repo`, `@agent`, `%worker`,
/// `$skill`, `/path` or `^reference` names something that exists; any other stays in the title.
fn tag(word: &str, known: &impl Fn(char, &str) -> bool) -> Option<(char, String)> {
    let named = |mark| name(word, mark).filter(|name| known(mark, name)).map(|name| (mark, name.to_string()));
    // `p1,` is a priority: the comma ends the clause.
    let bare = word.trim_end_matches(clause_end);
    let digit = bare.strip_prefix(['p', 'P']).filter(|_| bare.len() == 2);
    let priority = digit.filter(|n| n.parse::<u8>().is_ok_and(|n| (1..=9).contains(&n)));
    let plain = unescape(word);
    let shaped = path_shaped(word);
    let path = || {
        path_candidates(&plain).into_iter().find(|path| shaped && known('/', path)).map(|path| ('/', path.to_string()))
    };
    let pointed = || references(word).into_iter().find(|name| known('^', name)).map(|name| ('^', name));
    let project = name(word, '#').map(|project| ('#', project.to_string()));
    // `%PATH%` is a Windows variable, never a worker.
    let worker = || named('%').filter(|_| !word.trim_end_matches(|c| clause_end(c) && c != '%').ends_with('%'));
    let tag = project.or_else(|| named('>')).or_else(|| named('@')).or_else(worker);
    let tag = tag.or_else(|| named('$')).or_else(path);
    tag.or_else(pointed).or_else(|| priority.map(|digit| ('p', digit.to_string())))
}

/// `title` with no word a line reads as a tag, for a line opened with it: `%atlas` becomes `atlas`, `p1` `"p1"`.
pub(crate) fn untagged(title: &str) -> String {
    let word = |mut word: &str| {
        loop {
            match tag(word, &|_, _| true) {
                Some(('p', _)) => return format!("\"{word}\""),
                Some((mark, _)) if mark != '/' => word = &word[mark.len_utf8()..],
                _ => return word.to_string(),
            }
        }
    };
    title.split_whitespace().map(word).collect::<Vec<_>>().join(" ")
}

/// `word` may be a tag, whatever is known: any mark, a path, a priority, `+shared`.
pub(crate) fn may_tag(word: &str) -> bool {
    tag(word, &|_, _| true).is_some() || word.eq_ignore_ascii_case(SHARED)
}

/// The word that lets a call's agents see each other's panes.
const SHARED: &str = "+shared";

/// Where `+shared` counts in `line`: before its first word that is no tag, once, in a line that tags two
/// agents or more (`known('=', name)`: an agent of that whole name). Anywhere else (in a sentence, quoted, pasted after the first word) it is text.
fn shared_at(line: &str, known: &impl Fn(char, &str) -> bool) -> Option<std::ops::Range<usize>> {
    let at = spaced(line).into_iter().find(|at| matches!(tag(&line[at.clone()], known), None | Some(('/', _))))?;
    if !line[at.clone()].eq_ignore_ascii_case(SHARED) || !known('+', &SHARED[1..]) {
        return None;
    }
    let head = body_from(line, Some(&at), known).unwrap_or(line.len());
    let tags = words(&line[..head]).into_iter().filter_map(|word| tag(word, known)).filter(|tag| tag.0 == '@');
    // As the call counts them (`read`): `bob@high` is bob, a saved agent named `ana@high` is not ana.
    let whole = |name: &str| if known('=', name) { name } else { crate::agents::split(name).0 }.to_lowercase();
    let agents: BTreeSet<String> = tags.map(|(_, name)| whole(&name)).collect();
    (agents.len() > 1).then_some(at)
}

/// `line` without the `+shared` that counts in it, whatever its tags name: an agent saved later counts then.
pub(crate) fn unshared(mut line: String) -> String {
    while let Some(at) = shared_at(&line, &|_, _| true) {
        let end = at.end + usize::from(line[at.end..].starts_with(' '));
        line.replace_range(at.start..end, "");
    }
    line
}

/// Reads a line, or several: the first with words is the title, the rest its body. `known(mark, name)`: see `tag`. Of two `#project`, `>repo`, `@agent`, `%worker` or
/// priorities the last one counts; every `/path`, `$skill` and `^reference` is kept. A path also
/// stays in the title: what the agent reads keeps every word of it.
pub fn parse(line: &str, known: impl Fn(char, &str) -> bool) -> Draft {
    let mut draft = Draft::default();
    let mut title: Vec<&str> = Vec::new();
    let once = |list: &mut Vec<String>, item: String| {
        if !list.contains(&item) {
            list.push(item);
        }
    };
    // Tags count up to the title's line; the lines after it are the body, read as text.
    let shared = shared_at(line, &known);
    let rest = body_from(line, shared.as_ref(), &known);
    draft.shared = shared.is_some();
    for at in spaced(&line[..rest.unwrap_or(line.len())]).into_iter().filter(|at| Some(at) != shared.as_ref()) {
        let word = &line[at];
        match tag(word, &known) {
            Some(('#', project)) => draft.project = Some(project),
            Some(('>', repo)) => draft.repo = Some(repo),
            Some(('@', agent)) => {
                draft.agents.push((agent.clone(), None));
                draft.agent = Some(agent);
            }
            Some(('%', machine)) => draft.machine = Some(machine),
            Some(('$', skill)) => once(&mut draft.skills, skill),
            Some(('/', path)) => {
                once(&mut draft.paths, path);
                title.push(word);
            }
            Some(('^', name)) => once(&mut draft.refs, name),
            Some((_, digit)) => draft.priority = digit.parse().ok(),
            None => title.push(word),
        }
    }
    draft.title = title.join(" ");
    draft.body = rest.and_then(|at| body(&line[at..]));
    draft
}

/// As `parse`, with every name taken as known: no tag of `line` that could count is missed.
pub(crate) fn parse_any(line: &str) -> Draft {
    parse(line, |_, name| name.chars().count() <= MAX_TAG)
}

/// A task's body as kept: its indentation kept, only blank lines around it go; none if blank.
pub(crate) fn body(text: &str) -> Option<String> {
    let body = text.trim_start_matches(['\n', '\r']).trim_end();
    (!body.trim().is_empty()).then(|| body.to_string())
}

/// Where the body of `line` starts: after the first line that has a word other than a tag (the
/// title's). None: no line after it. e.g. `#web\nfix it\nslowly` → the byte of `slowly`.
pub fn body_start(line: &str, known: impl Fn(char, &str) -> bool) -> Option<usize> {
    body_from(line, shared_at(line, &known).as_ref(), &known)
}

/// As `body_start`; `shared`: where its `+shared` is (`shared_at`), a tag too.
fn body_from(
    line: &str,
    shared: Option<&std::ops::Range<usize>>,
    known: &impl Fn(char, &str) -> bool,
) -> Option<usize> {
    let titled = |at: &std::ops::Range<usize>| {
        Some(at) != shared && matches!(tag(&line[at.clone()], known), None | Some(('/', _)))
    };
    let first = spaced(line).into_iter().find(titled)?;
    line[first.start..].find('\n').map(|end| first.start + end + 1)
}

/// A title longer than `most` characters cut with …, and asked whole first in the body.
pub(crate) fn cut_title(draft: &mut Draft, most: usize) {
    if draft.title.chars().count() > most {
        let whole = std::mem::take(&mut draft.title);
        draft.title = whole.chars().take(most - 1).chain(['…']).collect();
        draft.body = Some(match draft.body.take() {
            Some(body) => format!("{whole}\n{body}"),
            None => whole,
        });
    }
}

/// Where the tags of a line are, by the rules `parse` reads it with: what the box draws as
/// understood.
pub fn spans(line: &str, known: impl Fn(char, &str) -> bool) -> Vec<Span> {
    let shared = shared_at(line, &known);
    let span = |range: std::ops::Range<usize>| match shared.as_ref() == Some(&range) {
        true => Some(Span { range, mark: '+' }),
        false => tag(&line[range.clone()], &known).map(|(mark, _)| Span { range, mark }),
    };
    // None in the body: it is read as text.
    let head = body_from(line, shared.as_ref(), &known).unwrap_or(line.len());
    spaced(line).into_iter().filter(|word| word.start < head).filter_map(span).collect()
}

/// A part of the line a task was filed from, as its first message shows it: its words, or a tag
/// the task took (a pill: `$xreview`, `@opus`, `#web`, `>app`, `p1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Tag { mark: char, word: String },
}

/// `line` as text and the tags `task` took from it, each in its place: what the user typed, its
/// tags understood. A path stays text: it is in the title too.
pub fn parts(line: &str, task: &crate::tasks::Task) -> Vec<Part> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let took = |mark: char, name: &str| match mark {
        // A `>word` the task kept as text is in its title: `echo hi >out` took no repository.
        '>' => {
            task.repo.is_some()
                && !task.title.split_whitespace().any(|word| word.strip_prefix('>').is_some_and(|w| same(w, name)))
        }
        // A saved agent's own name may hold an `@`: `ana@high`.
        '@' => {
            let called = task.board.iter().flat_map(|call| call.members.iter().map(|member| member.name.as_str()));
            let mut agents = task.agent.as_deref().into_iter().chain(called);
            // An alias was filed as the model it stood for: `@opus` took `claude-opus-5-6`.
            let bare = crate::agents::split(name).0;
            let alias = |agent: &str| crate::agents::family(crate::agents::typed(agent)?.1);
            agents.any(|agent| same(agent, name) || same(agent, bare) || alias(agent).is_some_and(|a| same(&a, bare)))
        }
        '$' => task.skills.iter().any(|skill| same(skill, name)),
        '^' => !task.refs.is_empty(),
        '+' => task.board.as_ref().is_some_and(|call| call.shared),
        '=' => task.board.iter().flat_map(|call| &call.members).any(|member| same(&member.name, name)),
        _ => false,
    };
    let (mut parts, mut at) = (Vec::new(), 0);
    for span in spans(line, took).into_iter().filter(|span| span.mark != '/') {
        if span.range.start > at {
            parts.push(Part::Text(line[at..span.range.start].to_string()));
        }
        parts.push(Part::Tag { mark: span.mark, word: line[span.range.clone()].to_string() });
        at = span.range.end;
    }
    if at < line.len() {
        parts.push(Part::Text(line[at..].to_string()));
    }
    parts
}

/// The name in `names` that `typed` spells, whatever the case of the letters.
pub fn spelled<'a>(names: &'a [String], typed: &str) -> Option<&'a String> {
    names.iter().find(|name| name.eq_ignore_ascii_case(typed))
}

/// The agent `typed` names: one that was read, as spelled there, else a runner's model typed
/// outright (`claude-opus-9`), as typed: a new model needs no list. An effort level after it
/// stays: `claude@high`.
pub fn agent(names: &Names, typed: &str) -> Option<String> {
    // A saved agent's own name first: `ana@high.md` is `@ana@high`.
    if let Some(name) = spelled(&names.agents, typed) {
        return Some(name.clone());
    }
    let (name, effort) = crate::agents::split(typed);
    let model = || crate::agents::typed(name).map(|_| name.to_string());
    let agent = spelled(&names.agents, name).cloned().or_else(model)?;
    Some(effort.map_or_else(|| agent.clone(), |level| format!("{agent}@{level}")))
}

/// Whether a tag names something, given what is known: `listed(mark, name)` says if a repository
/// (`>`) or a paired worker (`%`) of that name is listed, or the line may say `+shared` (`+`), `pointed(name)` if something open has
/// that name. A name longer than a task may keep (`MAX_TAG`) is no tag: it stays in the title, so
/// nothing typed goes missing.
fn knows<'a>(
    listed: impl Fn(char, &str) -> bool + 'a,
    pointed: impl Fn(&str) -> bool + 'a,
    known: &'a Known,
) -> impl Fn(char, &str) -> bool + 'a {
    move |mark, name| {
        name.chars().count() <= MAX_TAG
            && match mark {
                '>' | '%' | '+' => listed(mark, name),
                '@' => agent(&known.names, name).is_some(),
                '=' => spelled(&known.names.agents, name).is_some(),
                '$' => known.names.skill(name).is_some(),
                '^' => pointed(name),
                _ => known.paths.iter().any(|path| path.typed == name),
            }
    }
}

/// Reads a line against what is known (see `knows`). Agents and skills come back as they are
/// spelled where they were read, each skill once; each path with where it was found.
pub fn read(line: &str, listed: impl Fn(char, &str) -> bool, pointed: impl Fn(&str) -> bool, known: &Known) -> Draft {
    let found = |typed: &str| known.paths.iter().find(|path| path.typed == typed);
    let mut draft = parse(line, knows(listed, pointed, known));
    let tagged: Vec<(String, Option<String>)> = (draft.agents.iter())
        .filter_map(|(typed, _)| agent(&known.names, typed))
        .map(|tagged| match spelled(&known.names.agents, &tagged) {
            // A saved agent's own `@` stays in its name (`ana@high.md`).
            Some(_) => (tagged, None),
            None => {
                let (agent, effort) = crate::agents::split(&tagged);
                (agent.to_string(), effort.map(str::to_string))
            }
        })
        .collect();
    (draft.agent, draft.effort) = tagged.last().cloned().map_or((None, None), |(agent, level)| (Some(agent), level));
    let mut agents: Vec<(String, Option<String>)> = Vec::new();
    for (agent, effort) in tagged {
        if !agents.iter().any(|(seen, _)| seen.eq_ignore_ascii_case(&agent)) {
            agents.push((agent, effort));
        }
    }
    draft.agents = agents;
    let mut skills: Vec<String> = Vec::new();
    for skill in draft.skills.iter().filter_map(|typed| known.names.skill(typed)) {
        if !skills.contains(skill) {
            skills.push(skill.clone());
        }
    }
    draft.skills = skills;
    draft.resolved = draft.paths.iter().filter_map(|typed| found(typed)).map(|path| path.resolved.clone()).collect();
    draft
}

/// As `spans`, against what is known.
pub fn read_spans(
    line: &str,
    listed: impl Fn(char, &str) -> bool,
    pointed: impl Fn(&str) -> bool,
    known: &Known,
) -> Vec<Span> {
    spans(line, knows(listed, pointed, known))
}

/// As `body_start`, against what is known.
pub fn read_body_start(
    line: &str,
    listed: impl Fn(char, &str) -> bool,
    pointed: impl Fn(&str) -> bool,
    known: &Known,
) -> Option<usize> {
    body_start(line, knows(listed, pointed, known))
}

/// The first of `agent` and `skills` that names nothing known, for a caller that gives them
/// outright (the socket's `task_add`): such a task is refused, as `task_new` leaves the word in the title.
pub fn unknown<'a>(names: &Names, agent: Option<&'a str>, skills: &'a [String]) -> Option<&'a str> {
    let agent = agent.filter(|typed| self::agent(names, typed).is_none());
    agent.or_else(|| skills.iter().map(String::as_str).find(|skill| names.skill(skill).is_none()))
}

/// The tag being typed at the end of the line, as (mark, what is typed of the name).
/// `fix >ap` → `('>', "ap")`. A path is all of its word, without its backslashes:
/// `see ~/My\ No` → `('/', "~/My No")`; a bare `~` is one, the home folder's. `None` after a
/// space, when the last word is ordinary, or when a name does not start with a letter:
/// `costs $5` is no skill.
pub fn completing(line: &str) -> Option<(char, String)> {
    let word = typing(line)?;
    if path_shaped(word) || word == "~" {
        return Some(('/', unescape(word)));
    }
    // A reference is any name: a tab may be called `2`, and a space in it has a backslash.
    if let Some(typed) = word.strip_prefix('^') {
        return Some(('^', unescape(typed)));
    }
    let mark = word.chars().next().filter(|c| matches!(c, '#' | '>' | '@' | '%' | '$'))?;
    let typed = &word[1..];
    typed.chars().next().is_none_or(char::is_alphabetic).then(|| (mark, typed.to_string()))
}

/// The word being typed, as typed: the last one, if no space follows it.
fn typing(line: &str) -> Option<&str> {
    let word = words(line).pop()?;
    line.ends_with(word).then_some(word)
}

/// The folder a path being typed lists: up to its last `/`. `~/no` → `~/`; `~` → `~/`.
pub fn path_folder(typed: &str) -> String {
    match typed {
        "~" => "~/".into(),
        _ => typed[..typed.rfind('/').map_or(0, |at| at + 1)].to_string(),
    }
}

/// The entries of a folder (`listed`: each the folder, a name, and `/` after a directory's)
/// that finish `typed`, best first, at most `MAX_ROWS`, each with the characters of it that
/// match; and how many more match. Directories, then files; within each, a name that starts
/// with the last part typed, then one that holds it, whatever the case; then by name. A hidden
/// name only once that part starts with `.`. A name the line cannot hold, or one that hides or
/// turns text around (`capture::shows`), is never offered.
pub fn path_rows(typed: &str, listed: &[String]) -> (Vec<(String, Vec<usize>)>, usize) {
    let folder = path_folder(typed);
    let part = if typed == "~" { Vec::new() } else { lower(&typed[folder.len()..]) };
    let skip = folder.chars().count();
    let mut found: Vec<(bool, bool, Vec<char>, &String, usize)> = Vec::new();
    for entry in listed {
        let Some(name) = entry.strip_prefix(folder.as_str()) else { continue };
        let name = name.strip_suffix('/').unwrap_or(name);
        let shows = writable(entry) && entry.chars().all(crate::capture::shows);
        let hidden = name.starts_with('.') && part.first() != Some(&'.');
        if name.is_empty() || name.contains('/') || !shows || hidden {
            continue;
        }
        let low = lower(name);
        if let Some(at) = (0..low.len()).find(|at| low[*at..].starts_with(&part)) {
            found.push((!entry.ends_with('/'), at > 0, low, entry, at));
        }
    }
    found.sort_by(|a, b| (a.0, a.1, &a.2, a.3).cmp(&(b.0, b.1, &b.2, b.3)));
    found.dedup_by(|a, b| a.3 == b.3);
    let more = found.len().saturating_sub(crate::complete::MAX_ROWS);
    let rows = found.into_iter().take(crate::complete::MAX_ROWS);
    (rows.map(|(.., entry, at)| (entry.clone(), (skip + at..skip + at + part.len()).collect())).collect(), more)
}

/// A text's characters, each lowered to one: an index stays that of the text.
pub(crate) fn lower(text: &str) -> Vec<char> {
    text.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

/// The line with the word being typed replaced by `name`, and a space to go on typing. No space
/// after a directory (`/src/`): the path goes on. A space in a path gets a backslash, so the
/// path stays one word: `~/Library/Application\ Support/`.
pub fn complete(line: &str, name: &str) -> String {
    let (word, name) = completion(line, name);
    format!("{}{name}{}", &line[..word.start], &line[word.end..])
}

/// As `complete`, for a caller that edits in place: the bytes of the word being typed at the
/// end of `line`, and what replaces them.
pub fn completion(line: &str, name: &str) -> (std::ops::Range<usize>, String) {
    let (Some(word), Some((mark, _))) = (typing(line), completing(line)) else {
        return (line.len()..line.len(), String::new());
    };
    let name = match mark {
        '/' if name.ends_with('/') => escape(name),
        '/' => format!("{} ", escape(name)),
        '^' => format!("^{} ", escape(name)),
        _ => format!("{mark}{name} "),
    };
    (line.len() - word.len()..line.len(), name)
}

/// Where the word under byte `cursor` ends: the cursor itself between two words or at the end
/// of one.
pub fn word_end(line: &str, cursor: usize) -> usize {
    // The backslashes right before the cursor, an odd number of them: the next character is kept.
    let mut escaped = line[..cursor].chars().rev().take_while(|c| *c == '\\').count() % 2 == 1;
    let rest = line[cursor..].char_indices().find(|(_, c)| {
        // A line break ends a word even after a backslash: a word is on one line.
        let ends = (c.is_whitespace() && !escaped) || *c == '\n';
        escaped = *c == '\\' && !escaped;
        ends
    });
    rest.map_or(line.len(), |(at, _)| cursor + at)
}

/// As `completion`, for a cursor anywhere in `line`: the whole word under the cursor is
/// replaced, so `fix >a|pp` becomes `fix >app `, not `fix >app pp`. No second space where one
/// follows the word already.
pub fn completion_at(line: &str, cursor: usize, name: &str) -> (std::ops::Range<usize>, String) {
    let (word, mut name) = completion(&line[..cursor], name);
    if word.is_empty() {
        return (word, name);
    }
    let end = word_end(line, cursor);
    if end < line.len() && name.ends_with(' ') {
        name.pop();
    }
    (word.start..end, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One repository, two agents, two skills, two paths.
    fn known(mark: char, name: &str) -> bool {
        match mark {
            '>' => name.eq_ignore_ascii_case("app"),
            '@' => ["claude", "codex"].contains(&name),
            '$' => ["code-review", "deploy"].contains(&name),
            '/' => ["/src/export", "~/notes"].contains(&name),
            _ => false,
        }
    }

    #[test]
    fn an_untagged_title_reads_back_whole() {
        let title = untagged("fix %atlas on >app, P1 as #12 ^2 costs $5 @bob ^@ana");
        assert_eq!(title, "fix atlas on app, \"P1\" as #12 2 costs $5 bob ana");
        let read = parse(&title, |_, _| true);
        assert_eq!((read.title, read.priority, read.refs.len()), (title, None, 0));
    }

    #[test]
    fn a_line_is_a_title_with_optional_tags() {
        let draft = parse("fix zoom flicker #canvas >app @claude p1", known);
        assert_eq!(draft.title, "fix zoom flicker");
        assert_eq!(
            (draft.project.as_deref(), draft.repo.as_deref(), draft.agent.as_deref(), draft.priority),
            (Some("canvas"), Some("app"), Some("claude"), Some(1))
        );
        // Tags may come anywhere; the last of a kind counts; punctuation after a name is dropped.
        let draft = parse("#a P2 look at   #b-2, the logs in >App.", known);
        assert_eq!(
            (draft.title.as_str(), draft.project.as_deref(), draft.priority),
            ("look at the logs in", Some("b-2"), Some(2))
        );
        assert_eq!(draft.repo.as_deref(), Some("App"));
        assert_eq!(parse("  ", known).title, "");
        // A comma after a priority ends the clause, as after a name.
        let draft = parse("fix p1, now", known);
        assert_eq!((draft.title.as_str(), draft.priority), ("fix now", Some(1)));
    }

    #[test]
    fn several_lines_are_a_title_and_a_body() {
        // The first line with words is the title; the rest, indentation kept, the body. Tags count up
        // to the title's line; in the body they are text (`#include`, "the p1 outage").
        let draft = parse("#canvas\nfix the zoom >app\n\n  it flickers\n  @codex p2 #include\n", known);
        assert_eq!(draft.title, "fix the zoom");
        assert_eq!(draft.body.as_deref(), Some("  it flickers\n  @codex p2 #include"));
        let tags = (draft.project.as_deref(), draft.repo.as_deref(), draft.agent.as_deref(), draft.priority);
        assert_eq!(tags, (Some("canvas"), Some("app"), None, None));
        assert_eq!(spans("fix\n#web", known), []);
        // A backslash at a line's end keeps no line break in a word.
        assert_eq!(words("run \\\n@claude"), ["run", "\\", "@claude"]);
        // One line: no body; blank lines after it: none either.
        assert_eq!(parse("fix it", known).body, None);
        assert_eq!(parse("fix it\n \n", known).body, None);
    }

    #[test]
    fn a_task_has_one_agent_and_any_number_of_paths_and_skills() {
        let draft = parse("review the export PR >app @claude @codex $code-review /src/export $deploy ~/notes.", known);
        assert_eq!(
            (draft.title.as_str(), draft.agent.as_deref()),
            ("review the export PR /src/export ~/notes.", Some("codex"))
        );
        assert_eq!(
            (draft.skills, draft.paths),
            (vec!["code-review".to_string(), "deploy".into()], vec!["/src/export".to_string(), "~/notes".into()])
        );
        // Named twice, kept once.
        let draft = parse("$deploy /src/export, then $deploy /src/export", known);
        assert_eq!(
            (draft.title.as_str(), draft.skills.len(), draft.paths.len()),
            ("/src/export, then /src/export", 1, 1)
        );
    }

    #[test]
    fn words_that_only_look_like_tags_stay_in_the_title() {
        let line = "see #123 and p10 or p0, mail a@b.c, # alone, @ too, use > 3 workers, >3 costs $5 or $ 5, a->b";
        let draft = parse(line, known);
        assert_eq!(draft.title, line);
        assert_eq!((draft.project, draft.repo, draft.agent, draft.priority), (None, None, None, None));
        // A person, a repository, a skill or a path nobody knows: the word stays where it was typed.
        let draft = parse("ask @ana about >app today, not >web or $HOME, see /review and / and ~", known);
        assert_eq!(draft.title, "ask @ana about today, not >web or $HOME, see /review and / and ~");
        assert_eq!(
            (draft.repo.as_deref(), draft.agent, draft.skills.len(), draft.paths.len()),
            (Some("app"), None, 0, 0)
        );
        // `@app` named a repository once. It does not now.
        assert_eq!(parse("fix @app", known), Draft { title: "fix @app".into(), ..Draft::default() });
    }

    #[test]
    fn path_words_are_those_the_shell_looks_up() {
        // The word as typed first: a name may end in a dot. Then without the clause's punctuation.
        assert_eq!(
            path_words("see /src/export, ~/notes and a/b or / or ~x"),
            [vec!["/src/export,", "/src/export"], vec!["~/notes"]]
        );
        assert_eq!(path_candidates("/src/v1."), ["/src/v1.", "/src/v1"]);
        // A `.` or `..` at the end is a place, not punctuation.
        assert_eq!((path_candidates("/src/.."), path_candidates("~/.")), (vec!["/src/.."], vec!["~/."]));
        assert_eq!(path_candidates("/."), ["/."], "cut, it would be no path");
        // The file that is there wins over the shorter name.
        let draft = parse("read /notes/v1. and /notes/v2.", |_, name| ["/notes/v1.", "/notes/v2"].contains(&name));
        assert_eq!(
            (draft.title.as_str(), draft.paths),
            ("read /notes/v1. and /notes/v2.", vec!["/notes/v1.".to_string(), "/notes/v2".into()])
        );
    }

    #[test]
    fn a_backslash_keeps_a_space_in_a_word() {
        assert_eq!(words(r"see ~/My\ Notes/a\ b.md  now"), ["see", r"~/My\ Notes/a\ b.md", "now"]);
        assert_eq!(words(r"a\\ b \x\ "), [r"a\\", "b", r"\x\ "], "a backslash before a backslash keeps no space");
        assert_eq!(path_words(r"see ~/My\ Notes, then"), [vec!["~/My Notes,", "~/My Notes"]]);
        // The path is kept without the backslash; a word that is no tag stays as typed.
        let draft = parse(r"file ~/My\ Notes under Big\ Ideas", |_, name| name == "~/My Notes");
        assert_eq!(
            (draft.title.as_str(), draft.paths),
            (r"file ~/My\ Notes under Big\ Ideas", vec!["~/My Notes".to_string()])
        );
        // Tab writes the backslash, and the next word typed is the path going on.
        assert_eq!(completing(r"see ~/Library/App"), Some(('/', "~/Library/App".into())));
        let line = complete("see ~/Library/App", "~/Library/Application Support/");
        assert_eq!(line, r"see ~/Library/Application\ Support/");
        assert_eq!(completing(&(line.clone() + "Co")), Some(('/', "~/Library/Application Support/Co".into())));
        assert_eq!(
            complete(&(line + "Co"), "~/Library/Application Support/Code/"),
            r"see ~/Library/Application\ Support/Code/"
        );
        assert_eq!(completing(r"see ~/My\ Notes "), None);
    }

    #[test]
    fn a_line_is_read_against_what_is_known() {
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        let found = |typed: &str, resolved: &str| PathFound { typed: typed.into(), resolved: resolved.into() };
        let long = format!("/{}", "x".repeat(MAX_TAG));
        let known = Known {
            names: Names { agents: names(&["claude", "codex"]), skills: vec!["code-review".into(), "deploy".into()] },
            paths: vec![found("/src/export", "/code/app/src/export"), found(&long, &long)],
            entries: Vec::new(),
        };
        let line =
            format!("ship >app @claude-opus-9 @Codex $Deploy $deploy $DEPLOY /src/export {long} >web @ana $nope");
        let draft = read(&line, |_, name| name == "app", |_| false, &known);
        // Spelled as they were read, each skill once; the path with where it was found.
        assert_eq!(
            (draft.repo.as_deref(), draft.agent.as_deref(), draft.skills),
            (Some("app"), Some("codex"), names(&["deploy"]))
        );
        assert_eq!((draft.paths, draft.resolved), (names(&["/src/export"]), names(&["/code/app/src/export"])));
        // A path too long to keep is no tag: it stays in the title with the names nobody knows.
        assert_eq!(draft.title, format!("ship /src/export {long} >web @ana $nope"));
        // Names given outright: the first that is not known.
        let skills = names(&["Deploy", "nope"]);
        assert_eq!(unknown(&known.names, Some("CLAUDE"), &skills), Some("nope"));
        assert_eq!(unknown(&known.names, Some("ana"), &skills), Some("ana"));
        assert_eq!(unknown(&known.names, None, &skills[..1]), None);
        // A runner's model typed outright is an agent, listed or not, as typed; `@claude-` is none.
        let draft = read("try @codex @codex-gpt-7 on @claude- @Codex-x", |_, _| false, |_| false, &known);
        assert_eq!((draft.agent.as_deref(), draft.title.as_str()), (Some("codex-gpt-7"), "try on @claude- @Codex-x"));
        let alone = read("@claude-opus-9", |_, _| false, |_| false, &Known::default());
        assert_eq!(alone.agent.as_deref(), Some("claude-opus-9"));
        assert_eq!(unknown(&known.names, Some("claude-opus-9"), &[]), None);
    }

    #[test]
    fn the_word_being_typed_is_completed() {
        let typed = |mark: char, name: &str| Some((mark, name.to_string()));
        assert_eq!(completing("fix >ap"), typed('>', "ap"));
        assert_eq!(
            (completing("fix #"), completing("ask @cl"), completing("with $de")),
            (typed('#', ""), typed('@', "cl"), typed('$', "de"))
        );
        assert_eq!(
            (completing("see /src/ex"), completing("see ~/no")),
            (Some(('/', "/src/ex".into())), Some(('/', "~/no".into())))
        );
        // A name starts with a letter: an amount of money is no skill, an issue number no project.
        assert_eq!((completing("costs $5"), completing("see #12"), completing("use >3")), (None, None, None));
        assert_eq!((completing("fix >app "), completing("fix"), completing("")), (None, None, None));
        // Only a name a tag can have is offered: typed after its mark, these would not read back.
        assert!(
            taggable('#', "flow-app")
                && !taggable('#', "My Project")
                && !taggable('>', "2048")
                && !taggable('$', "app.")
        );
        assert_eq!(complete("fix >ap", "apollo"), "fix >apollo ");
        assert_eq!(complete("with $de", "deploy"), "with $deploy ");
        assert_eq!(complete("fix it", "apollo"), "fix it");
        // A path replaces its whole word. A directory takes no space: the path goes on.
        assert_eq!(complete("see /src/ex", "/src/export/"), "see /src/export/");
        assert_eq!(complete("see ~/no", "~/notes.md"), "see ~/notes.md ");
        // In place, the word under the cursor goes whole, with the spaces it keeps.
        assert_eq!(completion_at("fix >app", 6, "app"), (4..8, ">app ".to_string()));
        assert_eq!(completion_at("fix >app now", 6, "apollo"), (4..8, ">apollo".to_string()));
        assert_eq!(completion_at(r"see ~/My\ Notes now", 8, "~/My Notes/"), (4..15, r"~/My\ Notes/".to_string()));
        assert_eq!(completion_at("fix it", 6, "app"), (6..6, String::new()));
    }

    #[test]
    fn only_a_word_that_starts_as_a_path_opens_a_path() {
        let path = |typed: &str| Some(('/', typed.to_string()));
        // Home, the root, and the task's repository.
        for typed in ["~", "~/", "~/no", "/", "/us", "./", "./src/ex", "../", "../app/"] {
            assert_eq!(completing(&format!("plan {typed}")), path(typed), "{typed}");
        }
        // A `/` in the middle of prose is none: `and/or`, a date, a URL, a fraction, `a/b`.
        for prose in ["and/or", "11/14", "https://x.io/a", "1/2", "a/b", "~notes", ".x", "..", ".", "~~/"] {
            assert_eq!(completing(&format!("plan {prose}")), None, "{prose}");
            assert!(path_candidates(prose).is_empty(), "{prose}");
        }
        assert_eq!(path_words("see ./src, ../app/x and/or 11/14 ~"), [vec!["./src,", "./src"], vec!["../app/x"]]);
        // A path the shell found stays in the title as typed: the agent reads it there.
        let draft = parse("help me plan my next week ~/notes folder", |mark, name| mark == '/' && name == "~/notes");
        assert_eq!(
            (draft.title.as_str(), draft.paths),
            ("help me plan my next week ~/notes folder", vec!["~/notes".into()])
        );
        // A bare `~` finishes to a folder in the home folder.
        assert_eq!(complete("plan ~", "~/notes/"), "plan ~/notes/");
        assert_eq!(
            (path_folder("~"), path_folder("~/no"), path_folder("./src/ex"), path_folder("/")),
            ("~/".to_string(), "~/".to_string(), "./src/".to_string(), "/".to_string())
        );
    }

    #[test]
    fn a_folder_lists_directories_then_files_the_best_match_first() {
        let listed: Vec<String> = [
            "~/notes.md",
            "~/Notes/",
            "~/old notes/",
            "~/node/",
            "~/.notes/",
            "~/Documents/",
            "~/annotate.txt",
            "~/x/y",
        ]
        .map(|entry| entry.to_string())
        .to_vec();
        let names = |typed: &str| path_rows(typed, &listed).0.into_iter().map(|(name, _)| name).collect::<Vec<_>>();
        // Directories first; a name that starts with what is typed, then one that holds it; any case.
        assert_eq!(names("~/no"), ["~/node/", "~/Notes/", "~/old notes/", "~/notes.md", "~/annotate.txt"]);
        assert_eq!(names("~/NOTES"), ["~/Notes/", "~/old notes/", "~/notes.md"]);
        // A hidden one once a `.` is typed; nothing typed lists every one that shows, and `~` its folder.
        assert_eq!(names("~/.n"), ["~/.notes/"]);
        assert_eq!(
            names("~/"),
            ["~/Documents/", "~/node/", "~/Notes/", "~/old notes/", "~/annotate.txt", "~/notes.md"]
        );
        assert_eq!(names("~"), names("~/"));
        assert_eq!(names("~/zzz"), Vec::<String>::new());
        // The letters that match, counted in the whole row.
        let (rows, _) = path_rows("~/ot", &listed);
        assert_eq!(rows.iter().find(|(name, _)| name == "~/Notes/").map(|(_, at)| at.clone()), Some(vec![3, 4]));
        // At most `MAX_ROWS`, and how many more.
        let many: Vec<String> = (0..30).map(|n| format!("/big/f{n:02}/")).collect();
        let (rows, more) = path_rows("/big/f", &many);
        assert_eq!(
            (rows.len(), more, rows[0].0.as_str()),
            (crate::complete::MAX_ROWS, 30 - crate::complete::MAX_ROWS, "/big/f00/")
        );
    }

    /// A draft as a line that reads as it: the tags, then the title, which holds the paths.
    /// Tabs between them: a space after a word that ends in a backslash would join it to the next.
    fn rebuild(draft: &Draft) -> String {
        let tag = |mark: char, name: &Option<String>| name.as_ref().map(|name| format!("{mark}{name}"));
        let skills = draft.skills.iter().map(|skill| format!("${skill}"));
        let priority = draft.priority.map(|n| format!("p{n}"));
        let title = Some(draft.title.clone()).filter(|title| !title.is_empty());
        let one = [tag('#', &draft.project), tag('>', &draft.repo), tag('%', &draft.machine)];
        let one = one.into_iter().flatten().chain(draft.agents.iter().map(|(name, _)| format!("@{name}")));
        let line = one.chain(skills).chain(priority).chain(title).collect::<Vec<_>>().join("\t");
        // The body on the lines after.
        draft.body.as_ref().map_or(line.clone(), |body| format!("{line}\n{body}"))
    }

    /// What must hold of any line, with names of any kind known. `Err`: what does not.
    fn sound(line: &str, names: &[String], known: &dyn Fn(char, &str) -> bool) -> Result<(), String> {
        let check = |holds: bool, why: String| if holds { Ok(()) } else { Err(format!("{line:?}: {why}")) };
        let typed = words(line);
        let draft = parse(line, known);
        // A tag found is a word of the line, from its start: nothing is read out of the middle of one.
        let one = [('#', &draft.project), ('>', &draft.repo), ('@', &draft.agent), ('%', &draft.machine)];
        let one = one.into_iter().filter_map(|(mark, name)| Some(format!("{mark}{}", name.as_ref()?)));
        for tag in one.chain(draft.skills.iter().map(|skill| format!("${skill}"))) {
            check(typed.iter().any(|word| word.starts_with(&tag)), format!("the tag {tag:?} is no word of the line"))?;
        }
        // A path is its word without the backslashes: a word may be typed with more of them
        // than `escape` would write (`/a\@b`), and names the same path.
        for path in &draft.paths {
            let from = |word: &&str| path_shaped(word) && unescape(word).starts_with(path);
            check(typed.iter().any(from), format!("the path {path:?} is no word of the line"))?;
            // And it stays in the title, or the body after it: nothing typed goes missing from what the agent reads.
            let titled = |word: &str| path_shaped(word) && unescape(word).starts_with(path);
            let read = words(&draft.title).into_iter().chain(draft.body.as_deref().map(words).unwrap_or_default());
            check(read.into_iter().any(titled), format!("the path {path:?} left the title"))?;
        }
        let priority = |word: &&str| draft.priority.is_some_and(|n| word.to_lowercase().starts_with(&format!("p{n}")));
        check(draft.priority.is_none() || typed.iter().any(priority), "the priority is no word of the line".into())?;
        // The title is the other words, in their order.
        let mut left = typed.iter();
        let kept = words(&draft.title).len() == draft.title.split(' ').count() || draft.title.is_empty();
        let in_order = draft.title.split(' ').all(|word| word.is_empty() || left.any(|typed| *typed == word));
        check(!kept || in_order, format!("the title {:?} is not words of the line, in order", draft.title))?;
        // Written out again, the draft reads as itself.
        let (again, anew) = (rebuild(&draft), parse(&rebuild(&draft), known));
        check(anew == draft, format!("{draft:?} written as {again:?} reads as {anew:?}"))?;
        // `read` finds no tag `parse` would not, and never panics on what it is told is known.
        let lists = Known {
            names: Names { agents: names.to_vec(), skills: names.iter().map(|name| name.as_str().into()).collect() },
            paths: names.iter().map(|name| PathFound { typed: name.clone(), resolved: format!("/r{name}") }).collect(),
            entries: Vec::new(),
        };
        let drafted = read(line, |mark, name| known(mark, name), |name| known('^', name), &lists);
        check(drafted.resolved.len() == drafted.paths.len(), "a path was read and not found".into())?;
        check(drafted.skills.len() <= draft_all(line).skills.len(), "a skill came from nowhere".into())?;
        let _ = path_words(line);
        // Every name offered for the word being typed finishes it as that tag, wherever the cursor is
        // in the title's lines (the box offers none in the body, `Model::menu_key`).
        let head = body_start(line, known).unwrap_or(line.len());
        for cursor in (0..=line.len()).filter(|at| line.is_char_boundary(*at) && *at < head) {
            let Some((mark, start)) = completing(&line[..cursor]) else { continue };
            // A path the shell lists is its folder and a name.
            let folder = path_folder(&start);
            let listed: Vec<String> = names.iter().map(|name| format!("{folder}{name}")).collect();
            let offered: Vec<String> = match mark {
                '/' => path_rows(&start, &listed).0.into_iter().map(|(name, _)| name).collect(),
                _ => {
                    let fits =
                        |name: &&String| taggable(mark, name) && crate::complete::matching(&start, name).is_some();
                    names.iter().filter(fits).cloned().collect()
                }
            };
            for name in &offered {
                let (word, text) = completion_at(line, cursor, name);
                let done = format!("{}{text}{}", &line[..word.start], &line[word.end..]);
                // Up to the finished word: of two `@agent` the last counts, and one may follow.
                let draft = draft_all(&done[..word.start + text.len()]);
                let found = match mark {
                    '#' => draft.project.as_ref() == Some(name),
                    '>' => draft.repo.as_ref() == Some(name),
                    '@' => draft.agent.as_ref() == Some(name),
                    '%' => draft.machine.as_ref() == Some(name),
                    '$' => draft.skills.contains(name),
                    _ => draft.paths.contains(name),
                };
                check(found, format!("at {cursor}, {name:?} completes to {done:?}, which reads as {draft:?}"))?;
            }
            if cursor == line.len() {
                check(
                    completion_at(line, cursor, "x") == completion(line, "x"),
                    "the end of the line is not the end".into(),
                )?;
            }
        }
        Ok(())
    }

    #[test]
    fn a_percent_tag_names_a_paired_worker_and_the_last_counts() {
        let workers = |mark: char, name: &str| mark == '%' && ["atlas", "mini"].contains(&name);
        let draft = parse("build %atlas the .exe at 50% %mini, %5 %nope", workers);
        assert_eq!((draft.machine.as_deref(), draft.title.as_str()), (Some("mini"), "build the .exe at 50% %5 %nope"));
        assert_eq!(completing("run on %at"), Some(('%', "at".into())));
        assert_eq!(completing("at 50%"), None);
    }

    /// The line with every name known.
    fn draft_all(line: &str) -> Draft {
        parse(line, |_, _| true)
    }

    /// Found by the test below, when `escape` put a backslash before a space and nothing else: a
    /// path whose name holds a backslash was offered and then read as another path. `escape`
    /// now writes any name the line can hold; one with a tab or a line break it cannot, and
    /// that one is not offered.
    #[test]
    fn a_path_with_a_backslash_is_written_and_one_with_a_tab_is_not_offered() {
        let offered = |typed: &str, entries: &[&str]| {
            let entries: Vec<String> = entries.iter().map(|entry| entry.to_string()).collect();
            path_rows(typed, &entries).0.into_iter().map(|(name, _)| name).collect::<Vec<_>>()
        };
        assert_eq!(offered("~/", &["~/a\\ b", "~/a\tb"]), ["~/a\\ b"]);
        assert_eq!(offered("/src/", &["/src/a\tb", "/src/a\nb", "/src/My Dir/"]), ["/src/My Dir/"]);
        // Nor is one that hides or turns its text around: it would draw as another name.
        assert_eq!(offered("~/", &["~/evil\u{202e}gpj.exe", "~/a\u{200b}b", "~/ok"]), ["~/ok"]);
        assert_eq!(draft_all(&complete("see /", "/src/My Dir/")).paths, ["/src/My Dir/"]);
        assert_eq!(draft_all(&complete("see ~/", "~/a\\ b")).paths, ["~/a\\ b"]);
    }

    /// Any name the line can hold is written as one word, and reads back as itself: a space of
    /// any kind (macOS names a screenshot `…9.41.05\u{202f}AM.png`), a backslash, a quote.
    #[test]
    fn a_name_escaped_reads_back_as_itself() {
        use crate::fuzz::{HOSTILE, Rng};
        let fixed =
            ["/a b", "/Screenshot 2026-11-12 at 9.41.05\u{202f}AM.png", r"/a\b", r"/a\ b\\", "/a\u{a0}b\u{3000}c", "/"];
        let mut rng = Rng::new(7);
        let random = (0..4000).map(|_| {
            let parts = (0..1 + rng.below(4)).map(|_| HOSTILE[rng.below(HOSTILE.len())]).collect::<String>();
            format!("/x{parts}")
        });
        for path in fixed.iter().map(|path| path.to_string()).chain(random).filter(|path| writable(path)) {
            assert_eq!(unescape(&escape(&path)), path, "{path:?}");
            let line = format!("see {} now", escape(&path));
            assert_eq!(words(&line).len(), 3, "{line:?} is three words");
            // Read as a path it is exactly the name, or the name less the punctuation a clause ends in.
            let draft = parse(&line, |mark, name| mark == '/' && name == path);
            let shaped = !path_candidates(&path).is_empty();
            assert_eq!(draft.paths, if shaped { vec![path.clone()] } else { vec![] }, "{line:?}");
        }
    }

    /// Random lines of hostile pieces, tags and words. A failure prints the least pieces that
    /// still fail, as one line.
    #[test]
    fn any_line_reads_the_same_again_and_completes_to_its_tag() {
        use crate::fuzz::{self, HOSTILE, Rng};
        const WORDS: [&str; 20] = [
            "fix",
            "zoom",
            "#canvas",
            ">app",
            "@claude",
            "%atlas",
            "50%",
            "$deploy",
            "/src/export",
            "~/My\\ Notes/",
            "p1",
            "P9,",
            "p0",
            "#",
            ">ap",
            "@Claude",
            "@claude-opus-5-5",
            "@codex-",
            "/",
            "$5",
        ];
        const NAMES: [&str; 13] = [
            "codex-gpt-6-astra",
            "app",
            "apollo",
            "Claude",
            "code-review",
            "My Project",
            "2048",
            "app.",
            "a,b",
            "été",
            "/src/My Dir/",
            "~/notes.md",
            "",
        ];
        let one = |seed: u64| {
            let mut rng = Rng::new(seed);
            let piece = |rng: &mut Rng| match rng.below(4) {
                0 => rng.pick(HOSTILE).to_string(),
                1 => rng.pick(&[" ", " ", "  ", "\t", ""]).to_string(),
                _ => rng.pick(&WORDS).to_string(),
            };
            let pieces: Vec<String> = (0..rng.below(12)).map(|_| piece(&mut rng)).collect();
            let hostile = |rng: &mut Rng| rng.pick(HOSTILE).to_string() + rng.pick(HOSTILE);
            let names: Vec<String> =
                NAMES.iter().map(|name| name.to_string()).chain((0..3).map(|_| hostile(&mut rng))).collect();
            // Every name known, none, or the names of even length.
            let which = seed % 3;
            let known = move |_: char, name: &str| which == 0 || (which == 2 && name.chars().count().is_multiple_of(2));
            let check =
                |pieces: &[String]| fuzz::caught(|| sound(&pieces.concat(), &names, &known)).unwrap_or_else(Err);
            check(&pieces).is_err().then(|| {
                let least = fuzz::shrink(pieces, |pieces| check(pieces).is_err());
                format!("seed {seed}, names {names:?}: {}", check(&least).err().unwrap_or_default())
            })
        };
        if let Some(report) = fuzz::each_seed(0, 20_000, one) {
            panic!("{report}");
        }
    }

    /// The owner's line: every tag the task took is a pill in its place, the rest text; a tag it
    /// did not take (no such skill), and a path, stay text.
    #[test]
    fn a_lines_tags_are_pills_in_place() {
        let mut tasks = crate::tasks::Tasks::default();
        let id = tasks.add("this pr pls".into(), 1, crate::tasks::State::Captured);
        tasks.tag(id, Some("web".into()), Some("/code/app".into()));
        let assign = crate::tasks::Assign {
            agent: Some("opus".into()),
            effort: None,
            paths: vec!["/src".into()],
            resolved: vec![],
            skills: vec!["xreview".into()],
        };
        tasks.assign(id, assign);
        let task = tasks.get(id).cloned().unwrap();
        let tag = |mark, word: &str| Part::Tag { mark, word: word.into() };
        let text = |text: &str| Part::Text(text.into());
        let line = "$xreview this pr pls @opus #web >app p1 $nope /src";
        assert_eq!(
            parts(line, &task),
            [
                tag('$', "$xreview"),
                text(" this pr pls "),
                tag('@', "@opus"),
                text(" "),
                tag('#', "#web"),
                text(" "),
                tag('>', ">app"),
                text(" "),
                tag('p', "p1"),
                text(" $nope /src"),
            ]
        );
        assert_eq!(parts("plain words", &task), [text("plain words")]);
    }
}
