//! Reads factory files: each `*.yml` (or `.yaml`) of the user's folder and of each repository's own
//! `IN_REPO`, as the core's `factories::Factory` with what is wrong with it. Read-only, no link followed.

use std::path::{Path, PathBuf};

use ottospace_core::factories::{
    Agent, Answer, Factory, IN_REPO, Kind, Known, Limits, MAX_FACTORIES, MAX_STATIONS, Station, Worktree,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_norway::{Mapping, Value};

use crate::{duration, itself, plain};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    name: String,
    repo: Option<String>,
    #[serde(default)]
    limits: Limits,
    /// Each read apart, so one that does not read hides no other's problem.
    stations: Mapping,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoutineOf {
    routine: String,
    #[serde(default)]
    trust: Trust,
    prompt: Option<String>,
    output: Option<Value>,
    to: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QueueOf {
    #[serde(rename = "queue")]
    _order: Order,
    #[serde(default)]
    release: Release,
    to: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GateOf {
    #[serde(rename = "gate")]
    _gate: Gate,
    #[serde(default)]
    release: Release,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentOf {
    agent: Option<String>,
    model: Option<String>,
    prompt: Option<String>,
    output: Option<Value>,
    #[serde(default)]
    access: Access,
    worktree: String,
    machine: Option<String>,
    #[serde(default)]
    unasked: bool,
    timeout: Option<String>,
    attempts: Option<u32>,
    to: Option<String>,
    on: Option<Answers>,
    rounds: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answers {
    approve: String,
    changes: String,
}

/// Unsaid, `external`: the careful one.
#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Trust {
    Internal,
    #[default]
    External,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Release {
    #[default]
    Ask,
    Auto,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Access {
    Read,
    #[default]
    Write,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Order {
    Priority,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Gate {
    ReadyToLand,
}

/// The most `[` and `{` a file has, those of its prompts and outputs too.
const MAX_OPEN: usize = 300;
/// Stands for `*` while the YAML is read: private to us, no character of any script.
const STAR: char = '\u{E000}';

/// Every factory in `dir` (the user's), then in each of `repos`' own folders, each checked against `known`.
pub fn read(dir: &Path, repos: &[String], known: &Known) -> Vec<Factory> {
    let mut listed = read_in(dir, None, known);
    for repo in repos {
        // Only as itself: `.ottospace` and `factories` no links. The home folder may be a repository:
        // its files are the user's, listed once.
        let own = Path::new(repo).join(IN_REPO);
        if itself(&own, 2) && own.canonicalize().ok() != dir.canonicalize().ok() {
            listed.extend(read_in(&own, Some(repo), known));
        }
    }
    listed
}

fn read_in(dir: &Path, repo: Option<&str>, known: &Known) -> Vec<Factory> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let yaml = |path: &PathBuf| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("yml") || e == "yaml");
    let hidden = |path: &Path| path.file_name().is_none_or(|name| name.to_string_lossy().starts_with('.'));
    // Entries looked at are capped too: a folder is input.
    // A link is not listed: a click would open what it leads to, a clone's `ci.yml` your keys.
    let own = entries.flatten().take(8 * MAX_FACTORIES).filter(|e| e.file_type().is_ok_and(|kind| !kind.is_symlink()));
    let paths = own.map(|entry| entry.path());
    let mut files: Vec<PathBuf> = paths.filter(|path| yaml(path) && !hidden(path)).collect();
    files.sort();
    files.truncate(MAX_FACTORIES);
    let factory = |path: PathBuf| {
        let mut factory = match plain(&path) {
            Ok(text) => Factory { hash: crate::hash(&text), ..parse(&text, repo, known) },
            Err(why) => Factory { problems: vec![why], ..Factory::default() },
        };
        factory.file = path.to_string_lossy().into_owned();
        if let Some(repo) = repo {
            (factory.repo, factory.own) = (Some(repo.to_string()), true);
        }
        factory
    };
    files.into_iter().map(factory).collect()
}

/// One file's text; `own`: the repository whose own folder it is in.
fn parse(text: &str, own: Option<&str>, known: &Known) -> Factory {
    let mut problems = Vec::new();
    // Its time grows with the square of how deep `[` and `{` nest: 256 KB of them take minutes.
    if text.matches(['[', '{']).count() > MAX_OPEN {
        let why = format!("over {MAX_OPEN} [ and {{");
        return Factory { problems: vec![why], ..Factory::default() };
    }
    // A YAML alias (`*name`) repeats what it names: a few make gigabytes of a small file, which a clone can
    // bring. So the parser sees no `*`, and an alias is but a name; a prompt's come back after it.
    let file: File = match serde_norway::from_str(&text.replace('*', STAR.encode_utf8(&mut [0; 4]))) {
        Ok(file) => file,
        Err(why) => return Factory { problems: vec![starred(&why.to_string())], ..Factory::default() },
    };
    let file = File { name: starred(&file.name), repo: file.repo.as_deref().map(starred), ..file };
    if file.version != 1 {
        problems.push(format!("version: {}, only 1 is known", file.version));
    }
    match (&file.repo, own) {
        (Some(_), Some(_)) => problems.push("repo: leave it out, it is the repository the file is in".into()),
        (None, None) => problems.push("repo: missing, the full path of the repository to work in".into()),
        (Some(repo), None) if !Path::new(repo).has_root() => {
            problems.push(format!("repo: {repo:?} is not a full path"))
        }
        _ => {}
    }
    let limits = file.limits;
    let Limits { runs_at_once, runs_per_day, open_items } = limits;
    for (key, limit) in [("runs_at_once", runs_at_once), ("runs_per_day", runs_per_day), ("open_items", open_items)] {
        problems.extend((limit == Some(0)).then(|| format!("limits: {key} must be above 0")));
    }
    let (mut stations, mut unread) = (Vec::new(), false);
    for (id, value) in file.stations {
        let (id, value) = (stars(id), stars(value));
        // `on: 1` or `yes:` as a station's name reads as no text.
        // Nor is `new`: `worktree: new` could not name it.
        let Some(id) = id.as_str().filter(|id| ottospace_core::agents::is_name(id) && *id != "new") else {
            let why = "is not a name: letters, digits, - and _, not \"new\"";
            (unread, _) = (true, problems.push(format!("stations: {id:?} {why}")));
            continue;
        };
        match station(id, value) {
            Ok(station) => {
                // A file of more is not drawn: not searched once each.
                let lines = (stations.len() < MAX_STATIONS).then(|| lines_of(text, id)).flatten();
                stations.push(Station { lines, ..station })
            }
            Err(why) => (unread, _) = (true, problems.push(format!("{id}: {why}"))),
        }
    }
    let repo = own.map(str::to_string).or(file.repo);
    let mut factory = Factory { name: file.name, repo, limits, stations, ..Factory::default() };
    // With a station unread the graph has a hole: what it says of the others would be about that.
    if !unread {
        problems.extend(factory.check(known));
    }
    factory.problems = problems;
    factory
}

fn station(id: &str, value: Value) -> Result<Station, String> {
    fn of<T: DeserializeOwned>(value: Value) -> Result<T, String> {
        serde_norway::from_value(value).map_err(|why| why.to_string())
    }
    let kinds = ["routine", "queue", "agent", "gate"];
    let said: Vec<&str> = kinds.into_iter().filter(|kind| value.get(kind).is_some()).collect();
    let kind = match said[..] {
        [kind] => kind,
        // One with no saved agent: a model and what it is told.
        [] if value.get("model").is_some() => "agent",
        _ => return Err("needs exactly one of routine, queue, agent, gate; or a model and a prompt".into()),
    };
    if kind != "agent" && value.get("machine").is_some() {
        return Err("machine: only an agent's station runs on another".into());
    }
    if let Some(key) = blank(&value) {
        return Err(format!("{key}: left blank: say it, or leave it out"));
    }
    let auto = |release: Release| matches!(release, Release::Auto);
    let (mut prompt, mut output) = (None, None);
    let (kind, to) = match kind {
        "routine" => {
            let station: RoutineOf = of(value)?;
            (prompt, output) = (station.prompt, station.output);
            let external = matches!(station.trust, Trust::External);
            (Kind::Routine { name: station.routine, external }, vec![(None, station.to)])
        }
        "queue" => {
            let queue: QueueOf = of(value)?;
            (Kind::Queue { auto: auto(queue.release) }, vec![(None, queue.to)])
        }
        "gate" => (Kind::Gate { auto: auto(of::<GateOf>(value)?.release) }, Vec::new()),
        _ => {
            let mut station: AgentOf = of(value)?;
            (prompt, output) = (station.prompt.take(), station.output.take());
            if station.agent.is_none() && prompt.is_none() {
                return Err("needs a prompt: no agent's file says what to do".into());
            }
            agent(station)?
        }
    };
    let output = output.map(fields).transpose()?.unwrap_or_default();
    let prompt = prompt.map(|prompt| prompt.trim_end().to_string());
    Ok(Station { id: id.into(), kind, to, prompt, output, lines: None })
}

fn starred(text: &str) -> String {
    text.replace(STAR, "*")
}

/// The first key at or under `value` with nothing after it: read as if it were not there, unsaid.
fn blank(value: &Value) -> Option<String> {
    let none = |value: &Value| value.is_null() || value.as_str().is_some_and(|text| text.trim().is_empty());
    match value {
        Value::Mapping(all) => all.iter().find_map(|(key, value)| match none(value) {
            true => Some(key.as_str().unwrap_or("a key").to_string()),
            false => blank(value),
        }),
        Value::Sequence(all) => all.iter().find_map(blank),
        _ => None,
    }
}

/// `value` with each `*` back in its texts, and no tag (`!x`): none means anything here.
fn stars(value: Value) -> Value {
    match value {
        Value::String(text) => Value::String(starred(&text)),
        Value::Sequence(all) => Value::Sequence(all.into_iter().map(stars).collect()),
        Value::Mapping(all) => Value::Mapping(all.into_iter().map(|(key, value)| (stars(key), stars(value))).collect()),
        Value::Tagged(tagged) => stars(tagged.value),
        other => other,
    }
}

/// What a JSON Schema may say here: what a result can be held to, no word of it passed over.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Schema {
    #[serde(rename = "type")]
    kind: Type,
    #[serde(rename = "description")]
    _description: Option<String>,
    properties: Option<Mapping>,
    #[serde(default)]
    required: Vec<String>,
    #[serde(rename = "additionalProperties")]
    _additional_properties: Option<bool>,
    items: Option<Value>,
    #[serde(rename = "enum")]
    one_of: Option<Vec<Value>>,
    min_items: Option<u32>,
    max_items: Option<u32>,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Type {
    Object,
    Array,
    String,
    Number,
    Integer,
    Boolean,
}

/// The names of `output:`'s fields. A tool's result is an object, so a list is a field of one.
fn fields(output: Value) -> Result<Vec<String>, String> {
    let fields = schema(output, "output")?;
    if fields.is_empty() {
        return Err("output: needs type: object and its properties (a list goes in one of them)".into());
    }
    Ok(fields)
}

/// Checks the schema at `at` and all in it: its properties' names.
fn schema(value: Value, at: &str) -> Result<Vec<String>, String> {
    let read: Schema = serde_norway::from_value(value).map_err(|why| format!("{at}: {why}"))?;
    let wrong = |why: &str| Err(format!("{at}: {why}"));
    let list = read.items.is_some() || read.min_items.is_some() || read.max_items.is_some();
    if list && read.kind != Type::Array {
        return wrong("items, minItems and maxItems are an array's");
    }
    if (read.properties.is_some() || !read.required.is_empty()) && read.kind != Type::Object {
        return wrong("properties and required are an object's");
    }
    if read.min_items.zip(read.max_items).is_some_and(|(min, max)| min > max) {
        return wrong("minItems is over maxItems");
    }
    let fits = |value: &Value| match read.kind {
        Type::String => value.is_string(),
        Type::Boolean => value.is_bool(),
        Type::Number => value.is_number(),
        Type::Integer => value.is_i64() || value.is_u64(),
        Type::Object | Type::Array => false,
    };
    // `enum: [1]` of strings: every result would be refused.
    if read.one_of.is_some_and(|all| all.is_empty() || !all.iter().all(fits)) {
        return wrong("enum: needs values, each of its type (a string's in quotes: \"1\")");
    }
    if let Some(items) = read.items {
        schema(items, &format!("{at}.items"))?;
    }
    let mut names = Vec::new();
    for (name, value) in read.properties.into_iter().flatten() {
        let plain =
            |name: &&str| name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c));
        let Some(name) = name.as_str().filter(plain) else {
            return wrong(&format!("{name:?} is not a field's name: letters, digits, - and _"));
        };
        schema(value, &format!("{at}.{name}"))?;
        names.push(name.to_string());
    }
    let mut required = std::collections::BTreeSet::new();
    match read.required.iter().find(|name| !names.contains(name) || !required.insert(*name)) {
        Some(name) => wrong(&format!("required: {name:?} is no property, or there twice")),
        None => Ok(names),
    }
}

/// Station `id`'s first and last line in `text`, from 1: its key under `stations:` to the next as far in.
/// None for one written another way (`stations: { … }`, a quoted key): it is told by its name alone.
fn lines_of(text: &str, id: &str) -> Option<[u32; 2]> {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let said = |line: &&str| !line.trim_start().is_empty() && !line.trim_start().starts_with('#');
    let deep = |line: &str| line.len() - line.trim_start().len();
    let head = lines.iter().position(|line| line.split('#').next().is_some_and(|l| l.trim_end() == "stations:"))?;
    let within = lines[head + 1..].iter().take_while(|line| !said(line) || deep(line) > 0).count();
    let within = &lines[head + 1..head + 1 + within];
    let step = within.iter().find(|line| said(line)).map(|line| deep(line))?;
    // Deeper than a station's name, a `#` is of the station: a heading of its prompt.
    let said = |line: &&str| said(line) || line.trim_start().starts_with('#') && deep(line) > step;
    let key =
        |line: &str| line.trim_start().split_once(':').is_some_and(|(key, _)| key.trim_matches(['"', '\'']) == id);
    let first = within.iter().position(|line| said(line) && deep(line) == step && key(line))?;
    let after = within[first + 1..].iter().take_while(|line| !said(line) || deep(line) > step);
    // Not the blank lines or comments before the next.
    let long = after.enumerate().filter(|(_, line)| said(line)).last().map_or(0, |(n, _)| n + 1);
    let at = (head + 1 + first + 1) as u32;
    Some([at, at + long as u32])
}

/// Where a station leads, each by the answer that takes it there.
type To = Vec<(Option<Answer>, String)>;

fn agent(agent: AgentOf) -> Result<(Kind, To), String> {
    let to = match (agent.to, agent.on) {
        (Some(to), None) => vec![(None, to)],
        (None, Some(on)) => vec![(Some(Answer::Approve), on.approve), (Some(Answer::Changes), on.changes)],
        _ => return Err("needs exactly one of to, on".into()),
    };
    let timeout_ms = match agent.timeout {
        Some(text) => {
            let read = duration(&text).ok_or_else(|| format!("timeout: {text:?} is not a duration, e.g. 90m"))?;
            let ms = u64::try_from(read.as_millis()).ok().filter(|ms| *ms > 0);
            Some(ms.ok_or_else(|| format!("timeout: {text:?} is under a millisecond, or endless"))?)
        }
        None => None,
    };
    for (key, count) in [("attempts", agent.attempts), ("rounds", agent.rounds)] {
        if count == Some(0) {
            return Err(format!("{key} must be above 0"));
        }
    }
    let model = match &agent.model {
        Some(text) => Some(ottospace_core::agents::model(text).ok_or_else(|| {
            format!("model: {text:?} is none a runner has, e.g. claude/opus@high, codex/gpt-6.3-astra, claude")
        })?),
        None => None,
    };
    let worktree = if agent.worktree == "new" { Worktree::New } else { Worktree::Of(agent.worktree) };
    let kind = Kind::Agent(Agent {
        name: agent.agent,
        model,
        read: matches!(agent.access, Access::Read),
        worktree,
        machine: agent.machine,
        unasked: agent.unasked,
        timeout_ms,
        attempts: agent.attempts,
        rounds: agent.rounds,
    });
    Ok((kind, to))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{link, temp};
    use ottospace_core::runner::RunnerId;

    const APP: &str = "\
version: 1
name: app
repo: /code/app
limits:
  runs_at_once: 2
  runs_per_day: 12
  open_items: 30
stations:
  e2e:
    routine: nightly
    trust: internal
    to: backlog
  backlog:
    queue: priority # then oldest first
    release: ask
    to: fix
  fix:
    agent: fixer
    worktree: new
    unasked: true
    timeout: 90m
    attempts: 2
    to: review
  review:
    agent: reviewer
    access: read
    worktree: fix
    on: { approve: land, changes: fix }
    rounds: 2
  land:
    gate: ready-to-land
    release: ask
";

    fn known() -> Known {
        let agent = |name: &str| (name.to_string(), Some(RunnerId::Claude));
        let agents = vec![agent("fixer"), agent("reviewer")];
        Known { routines: vec![(None, "nightly".into())], agents, machines: vec!["atlas".into()] }
    }

    /// What is wrong with `APP`, `from` in it said as `to`.
    fn wrong(from: &str, to: &str) -> Vec<String> {
        assert!(from.is_empty() || APP.contains(from), "{from}");
        parse(&APP.replacen(from, to, 1), None, &known()).problems
    }

    #[test]
    fn a_station_knows_its_lines() {
        let lines = |text: &str| parse(text, None, &known()).stations.iter().map(|s| s.lines).collect::<Vec<_>>();
        let of = |a, b| Some([a, b]);
        assert_eq!(lines(APP), [of(9, 12), of(13, 16), of(17, 23), of(24, 29), of(30, 32)]);
        // A comment before the next is not this one's.
        let said = APP.replace("  backlog:\n    queue", "\n  # where it waits\n  backlog:\n    queue");
        assert_eq!(lines(&said)[..2], [of(9, 12), of(15, 18)]);
        assert_eq!(lines(&APP.replace("  fix:\n", "  \"fix\":\n"))[2], of(17, 23));
        assert_eq!(lines_of("stations: { a: { queue: priority } }", "a"), None);
    }

    #[test]
    fn an_alias_is_text_never_expanded() {
        // 100 of 100 of 100…: 10^16 values, were it expanded.
        let level = |n: usize| format!("  n{n}: &n{n} [{}]\n", vec![format!("*n{}", n - 1); 100].join(","));
        let bomb: String = (1..9).map(level).collect();
        let text = format!("version: 1\nname: app\nstations:\n  n0: &n0 x\n{bomb}");
        let problems = parse(&text, None, &known()).problems;
        assert!(problems.len() == 10, "a name each, no list: {problems:?}");
    }

    const EXPERT: &str = r##"    agent: fixer
    model: claude/claude-opus-5-6@high
    prompt: |
      # Look at every screen
      * **Spacing**: `[a]` and {b}, *not* &c

      ## Then
    output:
      type: object
      required: [findings]
      properties:
        findings:
          type: array
          maxItems: 20
          items: { type: object, properties: { file: { type: string }, severity: { enum: [p0, p1], type: string } } }
        note: { type: string }
"##;

    #[test]
    fn a_station_says_what_to_do_there_and_what_it_hands_on() {
        let app = parse(&APP.replacen("    agent: fixer\n", EXPERT, 1), None, &known());
        assert_eq!(app.problems, [""; 0]);
        let fix = &app.stations[2];
        let told = "# Look at every screen\n* **Spacing**: `[a]` and {b}, *not* &c\n\n## Then";
        assert_eq!((fix.prompt.as_deref(), fix.lines), (Some(told), Some([17, 38])));
        assert_eq!(fix.output, ["findings", "note"]);
        let Kind::Agent(agent) = &fix.kind else { panic!("{fix:?}") };
        let runs = agent.model.clone().unwrap();
        assert_eq!((runs.runner, runs.model.as_deref()), (Some(RunnerId::Claude), Some("claude-opus-5-6")));
        assert_eq!((agent.name.as_deref(), runs.effort.as_deref()), (Some("fixer"), Some("high")));
        // A heading that ends its prompt is its own line too.
        let last = APP.replace("    rounds: 2\n", "    rounds: 2\n    prompt: |\n      a\n      # b\n");
        assert_eq!(parse(&last, None, &known()).stations[3].lines, Some([24, 32]));

        let tagged = parse(
            &APP.replacen("    agent: fixer\n", "    agent: fixer\n    prompt: !md \"*a*\"\n", 1),
            None,
            &known(),
        );
        assert_eq!(tagged.stations[2].prompt.as_deref(), Some("*a*"));

        // No saved agent: a model and a prompt. A routine takes a prompt too.
        let own = APP.replacen("    agent: fixer\n", "    model: claude\n    prompt: Fix it.\n", 1);
        let own = own.replacen("    trust: internal\n", "    trust: internal\n    prompt: Main alone.\n", 1);
        let app = parse(&own, None, &known());
        assert_eq!(app.problems, [""; 0]);
        assert_eq!(app.stations[0].prompt.as_deref(), Some("Main alone."));
        assert!(matches!(&app.stations[2].kind, Kind::Agent(agent) if agent.name.is_none()));
    }

    #[test]
    fn a_prompt_model_or_output_that_would_say_nothing_is_refused() {
        let fix = |text: &str| {
            let said = wrong("    agent: fixer\n", text);
            assert_eq!(said.len(), 1, "{text}: {said:?}");
            said[0].clone()
        };
        assert!(fix("    model: claude\n").contains("needs a prompt"));
        assert!(fix("    prompt: Fix it.\n").contains("needs exactly one of"));
        assert!(fix("    agent: fixer\n    prompt:\n").contains("prompt: left blank"));
        assert!(fix("    agent: fixer\n    prompt: ' '\n").contains("prompt: left blank"));
        assert!(fix("    agent:\n    prompt: Fix it.\n").contains("agent: left blank"));
        // `claude/-x` would run Claude's default, `@` its default effort.
        for model in
            ["claude/-x", "gpt", "claude/claude-opus-5-6@", "claude/opus@typo@high", "'claude @high'", "claude | codex"]
        {
            assert!(
                fix(&format!("    agent: fixer\n    model: {model}\n")).contains("is none a runner has"),
                "{model}"
            );
        }
        let output = |said: &str| fix(&format!("    agent: fixer\n    output: {said}\n"));
        assert!(output("{ type: array }").contains("needs type: object"));
        assert!(output("{ type: object }").contains("needs type: object"));
        assert!(output("{ type: object, properties: { a: { type: text } } }").contains("output.a: "));
        assert!(output("{ type: object, properties: { a: { type: string, pattern: x } } }").contains("`pattern`"));
        assert!(output("{ type: object, properties: { a: { type: string, enum: } } }").contains("enum: left blank"));
        assert!(
            output("{ type: object, properties: { a: { type: string, enum: [1] } } }").contains("each of its type")
        );
        assert!(output("{ type: object, properties: { \"*\": { type: string } } }").contains("not a field's name"));
        assert!(output("{ type: object, required: [a, a], properties: { a: { type: string } } }").contains("twice"));
        assert!(output("{ type: object, required: [b], properties: { a: { type: string } } }").contains("\"b\""));
        assert!(
            output("{ type: object, properties: { a: { type: string, items: { type: string } } } }")
                .contains("array's")
        );
        assert!(
            wrong("    queue: priority", "    prompt: x\n    queue: priority")[0].contains("unknown field `prompt`")
        );
    }

    #[test]
    fn deep_nesting_is_refused_before_it_is_scanned() {
        let problems = parse(&"{a: ".repeat(60_000), None, &known()).problems;
        assert!(problems.len() == 1 && problems[0].starts_with("over 300 [ and {"), "{problems:?}");
    }

    #[test]
    fn a_factory_reads_whole() {
        let app = parse(APP, None, &known());
        assert_eq!(app.problems, [""; 0]);
        assert_eq!((app.name.as_str(), app.repo.as_deref(), app.own), ("app", Some("/code/app"), false));
        assert_eq!(app.limits, Limits { runs_at_once: Some(2), runs_per_day: Some(12), open_items: Some(30) });
        let ids: Vec<&str> = app.stations.iter().map(|station| station.id.as_str()).collect();
        assert_eq!(ids, ["e2e", "backlog", "fix", "review", "land"], "in the file's order");
        assert_eq!(app.stations[0].kind, Kind::Routine { name: "nightly".into(), external: false });
        let fixer = Agent {
            name: Some("fixer".into()),
            model: None,
            read: false,
            worktree: Worktree::New,
            machine: None,
            unasked: true,
            timeout_ms: Some(90 * 60_000),
            attempts: Some(2),
            rounds: None,
        };
        assert_eq!(app.stations[2].kind, Kind::Agent(fixer));
        let answers = [(Some(Answer::Approve), "land".into()), (Some(Answer::Changes), "fix".into())];
        assert_eq!(app.stations[3].to, answers);
    }

    #[test]
    fn what_is_left_out_is_the_careful_one() {
        let text = APP.replace("    trust: internal\n", "").replace("    release: ask\n", "");
        let app = parse(&text.replace("    unasked: true\n", ""), None, &known());
        assert_eq!(app.problems, [""; 0]);
        assert_eq!(app.stations[0].kind, Kind::Routine { name: "nightly".into(), external: true });
        assert_eq!(
            (&app.stations[1].kind, &app.stations[4].kind),
            (&Kind::Queue { auto: false }, &Kind::Gate { auto: false })
        );
        assert!(matches!(&app.stations[2].kind, Kind::Agent(agent) if !agent.unasked && !agent.read));
    }

    #[test]
    fn a_problem_names_its_station_and_all_are_said() {
        assert_eq!(wrong("version: 1", "version: 2"), ["version: 2, only 1 is known"]);
        assert_eq!(wrong("repo: /code/app\n", ""), ["repo: missing, the full path of the repository to work in"]);
        assert_eq!(wrong("/code/app", "code/app"), [r#"repo: "code/app" is not a full path"#]);
        assert_eq!(wrong("runs_at_once: 2", "runs_at_once: 0"), ["limits: runs_at_once must be above 0"]);
        assert_eq!(wrong("timeout: 90m", "timeout: soon"), [r#"fix: timeout: "soon" is not a duration, e.g. 90m"#]);
        assert!(wrong("timeout: 90m", "timeout: 500us")[0].contains("under a millisecond"));
        assert_eq!(wrong("attempts: 2", "attempts: 0"), ["fix: attempts must be above 0"]);
        assert_eq!(wrong("    to: review\n", ""), ["fix: needs exactly one of to, on"]);
        let kinds = "needs exactly one of routine, queue, agent, gate; or a model and a prompt";
        assert_eq!(
            wrong("    queue: priority", "    agent: fixer\n    queue: priority"),
            [format!("backlog: {kinds}")]
        );
        assert_eq!(wrong("    gate: ready-to-land\n", ""), [format!("land: {kinds}")]);
        assert_eq!(
            wrong("    gate: ready", "    machine: studio\n    gate: ready"),
            ["land: machine: only an agent's station runs on another"]
        );
        let there = parse(&APP.replace("worktree: ", "machine: atlas\n    worktree: "), None, &known());
        assert_eq!((there.problems.len(), there.stations[2].machine()), (0, Some("atlas")));
        let blank = wrong("    worktree: new", "    machine:\n    worktree: new");
        assert_eq!(blank, ["fix: machine: left blank: say it, or leave it out"]);
        let two = APP.replace("attempts: 2", "attempts: 0").replace("trust: internal", "trust: mine");
        let said = parse(&two, None, &known()).problems;
        assert!(said.len() == 2 && said[0].starts_with("e2e: ") && said[1].starts_with("fix: "), "{said:?}");
    }

    #[test]
    fn a_key_it_does_not_know_is_a_problem_never_ignored() {
        for (from, to, key) in [
            ("name: app", "name: app\ncolour: red", "colour"),
            ("  open_items", "  per_week: 1\n  open_items", "per_week"),
            ("    gate: ready", "    to: fix\n    gate: ready", "to"),
            ("on: { approve: land,", "on: { reject: fix, approve: land,", "reject"),
        ] {
            let said = wrong(from, to);
            assert!(said.len() == 1 && said[0].contains(&format!("unknown field `{key}`")), "{key}: {said:?}");
        }
        assert_eq!(wrong("  land:", "  a b:").len(), 1, "a station's name");
        assert_eq!(wrong("  land:", "  new:").len(), 1, "what worktree: says");
        assert!(wrong("  land:", "  fix:")[0].contains("duplicate"), "one name twice");
    }

    #[test]
    fn it_reads_the_users_and_each_repositorys_own_past_links() {
        let temp = temp("factories");
        let (dir, repo, linked) = (temp.0.join("factories"), temp.0.join("app"), temp.0.join("linked"));
        let own = repo.join(IN_REPO);
        for dir in [&dir, &own, &linked.join(".ottospace")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        link(&dir, linked.join(IN_REPO));
        std::fs::write(dir.join("app.yml"), APP).unwrap();
        std::fs::write(dir.join("torn.yaml"), "version: [").unwrap();
        std::fs::write(dir.join(".hidden.yml"), APP).unwrap();
        std::fs::write(dir.join("notes.md"), "no factory").unwrap();
        link(dir.join("app.yml"), dir.join("to.yml"));
        std::fs::write(own.join("theirs.yml"), APP.replace("repo: /code/app\n", "")).unwrap();
        std::fs::write(own.join("named.yml"), APP).unwrap();
        let text = |path: &Path| path.to_str().unwrap().to_string();
        let read = read(&dir, &[text(&repo), text(&linked)], &known());
        let rows: Vec<_> = read.iter().map(|f| (f.name.as_str(), f.own, f.problems.len())).collect();
        assert_eq!(
            rows,
            [("app", false, 0), ("", false, 1), ("app", true, 1), ("app", true, 0)],
            "a link is not listed"
        );
        assert_eq!(read[3].repo, Some(text(&repo)));
        assert_eq!(read[2].problems, ["repo: leave it out, it is the repository the file is in"]);
        assert_eq!(read[3].file, text(&own.join("theirs.yml")));
    }
}
