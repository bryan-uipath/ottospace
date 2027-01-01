//! Reads routine files: ottobot's skill format (`docs/ai/routines.md`), a Markdown file whose
//! frontmatter has a `trigger:`. Gives the core's `routines::Routine`, with the cron fires either
//! side of a time the caller passes and the file's hash. Read-only; never follows a link. Also reads skills (`skills`), saved agents (`agents`) and factories (`factories`).

use std::path::Path;
use std::time::Duration;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use ottospace_core::model_pick::{By, Rule};
use ottospace_core::projects::md_stem;
use ottospace_core::routines::{Broken, IN_REPO, MAX_ROUTINES, Routine, Trigger, repo_folder};
use serde::Deserialize;

pub mod agents;
pub mod applets;
pub mod factories;
pub mod skills;

/// The largest routine file read; a larger one is broken.
pub const MAX_FILE_BYTES: u64 = 256 * 1024;
/// How deep folders are looked into, and the most entries looked at: a folder is input.
const MAX_DEPTH: usize = 4;
const MAX_ENTRIES: usize = 8 * MAX_ROUTINES;
/// ottobot's checks of an event trigger when the file names none: a script every 5m, a watch
/// (an agent) every 3h.
const EVENT_EVERY: Duration = Duration::from_secs(5 * 60);
const WATCH_EVERY: Duration = Duration::from_secs(3 * 3600);

/// The frontmatter keys read. Others (`runner`, `timeout`, `ledger_ttl`, …) are ottobot's, kept in
/// the file and ignored here until a run needs them.
#[derive(Deserialize)]
struct Front {
    name: Option<String>,
    model: Option<Model>,
    model_pick: Option<String>,
    model_low: Option<Model>,
    model_cutoff: Option<i64>,
    agent: Option<String>,
    effort: Option<String>,
    permission_mode: Option<String>,
    trigger: Spec,
}

/// ottobot's `model:`: one candidate or a list of them.
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Model {
    One(String),
    Many(Vec<String>),
}

impl Model {
    /// As one line: a list's candidates joined by ` | `.
    pub(crate) fn text(self) -> String {
        match self {
            Model::One(one) => one,
            Model::Many(many) => many.join(" | "),
        }
    }
}

/// `model_pick`, `model_low` and `model_cutoff`, a routine's or a saved agent's.
pub(crate) fn rule(by: Option<&str>, low: Option<Model>, cutoff: Option<i64>) -> Result<Rule, String> {
    let take = match by {
        None => Default::default(),
        Some(by) => By::named(by.trim()).ok_or_else(|| format!("model_pick {by:?}: not most_left, random or first"))?,
    };
    let percent = |cutoff: i64| u8::try_from(cutoff).ok().filter(|cutoff| *cutoff <= 100);
    let wrong = |cutoff| format!("model_cutoff {cutoff}: not a percent left, 0 to 100, e.g. 20");
    let cutoff = cutoff.map(|cutoff| percent(cutoff).ok_or_else(|| wrong(cutoff))).transpose()?;
    Ok(Rule { take, low: low.map(Model::text), cutoff })
}

#[derive(Deserialize)]
struct Spec {
    cron: Option<String>,
    event: Option<String>,
    watch: Option<String>,
    check_every: Option<String>,
}

/// Whether `dir` and the folders over it, `levels` in all, are folders themselves, no links: what is read as a
/// repository's is in it.
pub fn itself(dir: &Path, levels: usize) -> bool {
    dir.ancestors().take(levels).all(|at| at.symlink_metadata().is_ok_and(|meta| meta.is_dir()))
}

/// Every routine of the user's: the global ones in `dir`, each listed repository's (`repos`,
/// paths) in `dir/<repo_folder>`, then each one's own `IN_REPO`: the user's files first, so a
/// name a repository brings never takes one of theirs. See `read_in`.
pub fn read(dir: &Path, repos: &[String], now: u64) -> (Vec<Routine>, Vec<Broken>) {
    let (mut listed, mut broken) = read_in(dir, None, false, now);
    for repo in repos {
        let folder = dir.join(repo_folder(repo));
        // Two listed repositories of one dashed name (`/a/my.app`, `/a/my-app`): read for neither.
        let shared: Vec<&String> = repos.iter().filter(|other| repo_folder(other) == repo_folder(repo)).collect();
        if shared.len() > 1 && itself(&folder, 1) {
            let names: Vec<&str> = shared.iter().map(|r| r.as_str()).collect();
            let why = format!("its folder is named for each of {}: rename one", names.join(", "));
            broken.push(Broken { file: folder.to_string_lossy().into_owned(), why, repo: Some(repo.clone()) });
        } else if itself(&folder, 1) {
            let (more, bad) = read_in(&folder, Some(repo), false, now);
            (listed.extend(more), broken.extend(bad));
        }
    }
    for repo in repos {
        // Its own folder only as itself: `.ottospace` and `routines` no links.
        let own = Path::new(repo).join(IN_REPO);
        if itself(&own, 2) {
            let (more, bad) = read_in(&own, Some(repo), true, now);
            (listed.extend(more), broken.extend(bad));
        }
    }
    (listed, broken)
}

/// Every routine file in `dir` and its folders (past hidden names, `node_modules`, `target`, links,
/// and in the global folder a top folder named `-…`: a repository's, `repo_folder`), each by its
/// full path, of `repo` (`own`: from its own folder), with each cron's next fire after `now` (ms
/// since 1970). A `.md` file with no `trigger:` in its frontmatter is no routine: a README is
/// skipped, not broken.
fn read_in(dir: &Path, repo: Option<&str>, own: bool, now: u64) -> (Vec<Routine>, Vec<Broken>) {
    let (mut listed, mut broken) = (Vec::new(), Vec::new());
    let mut files = Vec::new();
    walk(dir, 0, repo.is_none(), &mut files, &mut 0);
    files.sort();
    let repo = repo.map(str::to_string);
    for path in files {
        let file = path.to_string_lossy().into_owned();
        let text = match plain(&path) {
            Ok(text) => text,
            Err(why) => {
                broken.push(Broken { file, why, repo: repo.clone() });
                continue;
            }
        };
        match parse(&file, &text, now) {
            Some(Ok(routine)) => listed.push(Routine { repo: repo.clone(), own, ..routine }),
            Some(Err(why)) => broken.push(Broken { file, why, repo: repo.clone() }),
            None => {}
        }
    }
    (listed, broken)
}

/// One file's text as a routine. None: no frontmatter with a `trigger:`, so no routine.
pub(crate) fn parse(file: &str, text: &str, now: u64) -> Option<Result<Routine, String>> {
    let (front, body) = frontmatter(text)?;
    // A top-level `trigger` key, block or flow style (`{trigger: {cron: ..}}`). YAML that does not
    // read is a routine only if it seems to mean one, so a note's odd frontmatter is no error.
    let keyed = match serde_norway::from_str::<serde_norway::Value>(front) {
        Ok(value) => value.get("trigger").is_some(),
        Err(_) => front.contains("trigger"),
    };
    keyed.then(|| routine(file, front, body, now).map(|routine| Routine { hash: hash(text), ..routine }))
}

fn routine(file: &str, front: &str, body: &str, now: u64) -> Result<Routine, String> {
    let front: Front = serde_norway::from_str(front).map_err(|e| format!("frontmatter: {e}"))?;
    let Spec { cron, event, watch, check_every } = front.trigger;
    let every = |default: Duration| match &check_every {
        Some(text) => duration(text).ok_or_else(|| format!("check_every {text:?}: not a duration, e.g. 30m")),
        None => Ok(default),
    };
    let ms = |every: Duration| every.as_millis() as u64;
    let (trigger, (last_due, next_fire)) = match (cron, event, watch) {
        (Some(pattern), None, None) => {
            let fires = fires(&pattern, now)?;
            (Trigger::Cron { pattern }, fires)
        }
        (None, Some(_), None) => (Trigger::Event { watch: false, every_ms: ms(every(EVENT_EVERY)?) }, (None, None)),
        (None, None, Some(_)) => (Trigger::Event { watch: true, every_ms: ms(every(WATCH_EVERY)?) }, (None, None)),
        _ => return Err("trigger needs exactly one of cron, event, watch".into()),
    };
    let stem = Path::new(file).file_name().and_then(|f| f.to_str()).unwrap_or(file);
    let name = front.name.filter(|name| !name.trim().is_empty());
    let name = name.unwrap_or_else(|| md_stem(stem).unwrap_or(stem).to_string());
    let model = front.model.map(Model::text);
    let pick = rule(front.model_pick.as_deref(), front.model_low, front.model_cutoff)?;
    let agent = front.agent.map(|agent| agent.trim().to_string()).filter(|agent| !agent.is_empty());
    let effort = front.effort.map(|effort| effort.trim().to_string()).filter(|effort| !effort.is_empty());
    if let Some(effort) = effort.as_deref().filter(|effort| !ottospace_core::agents::is_effort(effort)) {
        return Err(format!("effort {effort:?}: not a level, e.g. high"));
    }
    let (permission, body) = (front.permission_mode, body.trim().to_string());
    let (file, hash) = (file.into(), String::new());
    Ok(Routine {
        name,
        file,
        repo: None,
        own: false,
        trigger,
        last_due,
        next_fire,
        model,
        pick,
        agent,
        effort,
        permission,
        body,
        hash,
    })
}

/// The last time at or before `now` (ms) that `pattern` matched, and the first after it, in local
/// time. Read as ottobot's croner 2 reads it: 5 or 6 fields (seconds first), no year, `0/10` as
/// `0-59/10`.
pub(crate) fn fires(pattern: &str, now: u64) -> Result<(Option<u64>, Option<u64>), String> {
    use croner::parser::{CronParser, Seconds, Year};
    let parser = CronParser::builder().seconds(Seconds::Optional).year(Year::Disallowed).sloppy_ranges(true);
    let cron = parser.build().parse(pattern).map_err(|e| format!("cron {pattern:?}: {e}"))?;
    let Ok(at) = Timestamp::from_millisecond(now as i64) else { return Ok((None, None)) };
    let at = at.to_zoned_datetime(TimeZone::system());
    let ms = |at: jiff::ZonedDateTime| at.timestamp().as_millisecond().max(0) as u64;
    let last = cron.find_previous_occurrence(&at, true).ok().map(ms);
    Ok((last, cron.find_next_occurrence(&at, false).ok().map(ms)))
}

/// A file's SHA-256, hex: what arming records. A run may edit its own file, so no weaker hash.
pub fn hash(text: &str) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// ottobot's durations (humantime's): `30m`, `2h`, `1h 30m`, `90s`, `7d`. None: not one, or not
/// above zero.
fn duration(text: &str) -> Option<Duration> {
    let span: SignedDuration = text.trim().parse().ok()?;
    Duration::try_from(span).ok().filter(|span| !span.is_zero())
}

/// The frontmatter between a first line `---` and the next line `---`, and what follows it.
pub(crate) fn frontmatter(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"))?;
    let end = rest.find("\n---")?;
    let after = rest[end + 4..].trim_start_matches('-');
    Some((&rest[..end], after.trim_start_matches(['\r', '\n'])))
}

/// The `.md` files under `dir`, at most `MAX_ENTRIES` entries looked at in all. Notes that are no
/// routine count only to that, not to `MAX_ROUTINES` (the core's cap).
fn walk(dir: &Path, depth: usize, global: bool, files: &mut Vec<std::path::PathBuf>, seen: &mut usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        *seen += 1;
        if *seen > MAX_ENTRIES {
            return;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else { continue };
        let repos = global && depth == 0 && kind.is_dir() && name.starts_with('-');
        if name.starts_with('.') || kind.is_symlink() || repos {
            continue;
        }
        if kind.is_dir() && depth < MAX_DEPTH && name != "node_modules" && name != "target" {
            walk(&entry.path(), depth + 1, global, files, seen);
        } else if kind.is_file() && md_stem(&name).is_some() {
            files.push(entry.path());
        }
    }
}

/// A file's text, if it is small and UTF-8 (`opened`), checked and capped as opened.
pub(crate) fn plain(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let (opened, len) = opened(path)?;
    let big = || format!("larger than {} KB", MAX_FILE_BYTES / 1024);
    if len > MAX_FILE_BYTES {
        return Err(big());
    }
    let mut text = String::new();
    opened.take(MAX_FILE_BYTES + 1).read_to_string(&mut text).map_err(|e| e.to_string())?;
    if text.len() as u64 > MAX_FILE_BYTES { Err(big()) } else { Ok(text) }
}

/// A plain file and its length. Opened once, never through a link nor blocking on a pipe (as the
/// shell's `collect::read_plain`).
pub(crate) fn opened(path: &Path) -> Result<(std::fs::File, u64), String> {
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;
    #[cfg(windows)]
    use std::os::windows::fs::OpenOptionsExt;
    #[cfg(unix)]
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK;
    // `FILE_FLAG_OPEN_REPARSE_POINT`: a link is opened as itself, so it is not a plain file.
    // A pipe is never at a path there.
    #[cfg(windows)]
    let flags = 0x0020_0000;
    let opened = std::fs::OpenOptions::new().read(true).custom_flags(flags).open(path).map_err(|e| e.to_string())?;
    let meta = opened.metadata().map_err(|e| e.to_string())?;
    if meta.is_file() { Ok((opened, meta.len())) } else { Err("not a plain file".into()) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A folder of its own under the temp dir, removed on drop.
    pub(crate) struct Temp(pub(crate) std::path::PathBuf);

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(crate) fn temp(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("ottospace-routines-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    /// A link at `at` to `target`: a file's or a folder's on Windows, as `target` is now.
    pub(crate) fn link(target: impl AsRef<Path>, at: impl AsRef<Path>) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, at).unwrap();
        #[cfg(windows)]
        match target.as_ref().is_dir() {
            true => std::os::windows::fs::symlink_dir(target, at).unwrap(),
            false => std::os::windows::fs::symlink_file(target, at).unwrap(),
        }
    }

    const CI: &str = "---\nname: ci-superfan\ndescription: CI.\nmodel: investigate\ntrigger:\n  cron: \"30 7 * * *\"\ntimeout: 60m\n---\n\nBody.\n";

    #[test]
    fn ottobots_files_read_unchanged() {
        let ci = parse("ci-superfan.md", CI, 0).unwrap().unwrap();
        assert_eq!(ci.name, "ci-superfan");
        assert_eq!(ci.trigger, Trigger::Cron { pattern: "30 7 * * *".into() });
        assert_eq!((ci.model.as_deref(), ci.permission.as_deref()), (Some("investigate"), None));
        assert!(ci.next_fire.is_some());
        assert_eq!(ci.body, "Body.");
        let event = "---\nmodel: [claude/opus@high, codex/gpt-6-astra]\npermission_mode: bypassPermissions\ntrigger:\n  event: \"New \\\"errors\\\" in logs\"\n  check_every: 30m\n  cooldown: 30m\n---\nBody";
        let event = parse("logs/watcher.md", event, 0).unwrap().unwrap();
        let flow = parse("f.md", "---\n{trigger: {watch: CI failed}}\n---\n", 0).unwrap().unwrap();
        assert_eq!(flow.trigger, Trigger::Event { watch: true, every_ms: 3 * 3_600_000 });
        assert_eq!(event.name, "watcher");
        assert_eq!(event.trigger, Trigger::Event { watch: false, every_ms: 30 * 60_000 });
        assert_eq!(duration("1h 30m"), Some(Duration::from_secs(5400)));
        assert_eq!((duration("0s"), duration("-5m")), (None, None));
        assert_eq!(event.model.as_deref(), Some("claude/opus@high | codex/gpt-6-astra"));
        assert!(event.bypasses());
        let watch = parse("w.md", "---\ntrigger:\n  watch: anything odd?\n---\n", 0).unwrap().unwrap();
        assert_eq!(watch.trigger, Trigger::Event { watch: true, every_ms: 3 * 3_600_000 });
        // `agent:` names a saved agent its run starts.
        let bob = parse("b.md", "---\nagent: bob\nmodel: codex\ntrigger:\n  watch: x\n---\n", 0).unwrap().unwrap();
        assert_eq!((bob.agent.as_deref(), bob.agent().as_deref()), (Some("bob"), Some("bob")));
        assert_eq!(ci.agent, None);
        // Which of its models runs: by usage unless it says; what is wrong is said.
        let pick = |keys: &str| {
            let text = format!("---\nmodel: [claude, codex]\n{keys}trigger:\n  watch: x\n---\n");
            parse("p.md", &text, 0).unwrap().map(|routine| routine.pick)
        };
        assert_eq!(pick(""), Ok(Rule::default()));
        let low = Some("claude/claude-sonnet-5-6 | codex".to_string());
        let all = "model_pick: random\nmodel_low: [claude/claude-sonnet-5-6, codex]\nmodel_cutoff: 20\n";
        assert_eq!(pick(all), Ok(Rule { take: By::Random, low, cutoff: Some(20) }));
        assert!(pick("model_pick: best\n").unwrap_err().contains("not most_left, random or first"));
        for cutoff in ["101", "300", "-5"] {
            assert!(pick(&format!("model_cutoff: {cutoff}\n")).unwrap_err().contains("e.g. 20"));
        }
        // `effort:` its level, checked; the model's `@high` its effort too.
        let high = parse("h.md", "---\nagent: claude-opus-5-6\neffort: high\ntrigger:\n  watch: x\n---\n", 0);
        let high = high.unwrap().unwrap();
        assert_eq!((high.agent().as_deref(), high.efforts(false)), (Some("claude-opus-5-6"), vec!["high".to_string()]));
        assert_eq!(event.efforts(false), ["high"]);
        let odd = parse("o.md", "---\neffort: --max\ntrigger:\n  watch: x\n---\n", 0).unwrap();
        assert_eq!(odd.err().as_deref(), Some(r#"effort "--max": not a level, e.g. high"#));
        assert_eq!(parse("Daily.MD", "---\ntrigger:\n  watch: x\n---\n", 0).unwrap().unwrap().name, "Daily");
    }

    #[test]
    fn a_file_with_no_trigger_is_no_routine_and_a_bad_one_says_why() {
        assert!(parse("README.md", "# Routines\n", 0).is_none());
        assert!(parse("n.md", "---\nname: x\n---\ntrigger: in the body\n", 0).is_none());
        let why = |text: &str| parse("x.md", text, 0).unwrap().unwrap_err();
        assert!(why("---\ntrigger:\n  cron: \"every day\"\n---\n").starts_with("cron \"every day\""));
        assert_eq!(
            why("---\ntrigger:\n  cron: \"* * * * *\"\n  event: x\n---\n"),
            "trigger needs exactly one of cron, event, watch"
        );
        assert!(why("---\ntrigger: [\n---\n").starts_with("frontmatter"));
        assert!(why("---\ntrigger:\n  event: x\n  check_every: soon\n---\n").starts_with("check_every \"soon\""));
    }

    #[test]
    fn the_next_fire_is_strictly_after_now_in_local_time() {
        let local = |day: i8| {
            let at = jiff::civil::date(2026, 12, day).at(7, 30, 0, 0).to_zoned_datetime(TimeZone::system());
            at.unwrap().timestamp().as_millisecond() as u64
        };
        let (now, tomorrow) = (local(1), local(2));
        let next_fire = |pattern: &str, now| fires(pattern, now).map(|(_, next)| next);
        assert_eq!(fires("30 7 * * *", now).unwrap(), (Some(now), Some(tomorrow)));
        assert_eq!(fires("30 7 * * *", now + 1).unwrap(), (Some(now), Some(tomorrow)));
        // ottobot's croner: `0/10` reads, a year does not.
        assert!(next_fire("0/10 * * * *", now).unwrap().is_some());
        assert!(fires("0 0 0 1 1 * 2030", now).is_err());
        assert_eq!(next_fire("0/10 * * * *", now).unwrap(), Some(now + 10 * 60_000));
        // Six fields: seconds first.
        assert_eq!(next_fire("*/10 * * * * *", now).unwrap(), Some(now + 10_000));
    }

    #[test]
    fn a_folder_is_read_past_hidden_names_links_and_big_files() {
        let dir = temp("read");
        let root = &dir.0;
        std::fs::create_dir_all(root.join("superfans")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("node_modules")).unwrap();
        std::fs::write(root.join("superfans/ci.md"), CI).unwrap();
        std::fs::write(root.join("README.md"), "# How these work\n").unwrap();
        std::fs::write(root.join("bad.md"), "---\ntrigger:\n  cron: nope\n---\n").unwrap();
        std::fs::write(root.join(".git/hidden.md"), CI).unwrap();
        std::fs::write(root.join("node_modules/dep.md"), CI).unwrap();
        std::fs::write(root.join("big.md"), "x".repeat(MAX_FILE_BYTES as usize + 1)).unwrap();
        link(root.join("superfans/ci.md"), root.join("linked.md"));
        let (listed, broken) = read(root, &[], 0);
        let at = |file: &str| root.join(file).to_string_lossy().into_owned();
        let ci = root.join("superfans").join("ci.md").to_string_lossy().into_owned();
        assert_eq!(listed.iter().map(|r| r.file.clone()).collect::<Vec<_>>(), [ci]);
        // The whole file's hash: a body change counts.
        assert_eq!(listed[0].hash, hash(CI));
        assert_ne!(hash(CI), hash(&CI.replace("Body.", "Body!")));
        let broken: Vec<String> = broken.iter().map(|b| b.file.clone()).collect();
        assert_eq!(broken, [at("bad.md"), at("big.md")]);
        assert_eq!(read(&root.join("none"), &[], 0), (Vec::new(), Vec::new()));
    }

    /// A repository's folder is named for its path: `-code-app`, Windows' `-C--…-code-app`, never
    /// read as a global one.
    #[test]
    fn a_listed_repositorys_routines_are_read_from_its_folder_and_its_own() {
        let dir = temp("repos");
        let (home, repo) = (dir.0.join("routines"), dir.0.join("code").join("app"));
        let repo_path = repo.to_string_lossy().into_owned();
        let mine = home.join(repo_folder(&repo_path));
        for folder in [&mine, &repo.join(IN_REPO), &home.join("-code-gone")] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("ci.md"), CI).unwrap();
        }
        std::fs::write(home.join("global.md"), CI.replace("ci-superfan", "global")).unwrap();
        // A global file named `-…` is read; only a top folder so named is a repository's.
        std::fs::write(home.join("-daily.md"), CI.replace("ci-superfan", "daily")).unwrap();
        // A repository whose `.ottospace` is a link: its folder is not read.
        let linked = dir.0.join("code/linked");
        std::fs::create_dir_all(&linked).unwrap();
        link(repo.join(".ottospace"), linked.join(".ottospace"));
        let linked = linked.to_string_lossy().into_owned();
        assert_eq!(read(&dir.0.join("none"), std::slice::from_ref(&linked), 0), (Vec::new(), Vec::new()));
        let (listed, _) = read(&home, std::slice::from_ref(&repo_path), 0);
        let found: Vec<(&str, Option<&str>, bool, String)> =
            listed.iter().map(|r| (r.name.as_str(), r.repo.as_deref(), r.own, r.file.clone())).collect();
        let at = |path: &Path| path.join("ci.md").to_string_lossy().into_owned();
        let file = |name: &str| home.join(name).to_string_lossy().into_owned();
        // A `-` folder of no listed repository is read for none.
        let want = [
            ("daily", None, false, file("-daily.md")),
            ("global", None, false, file("global.md")),
            ("ci-superfan", Some(repo_path.as_str()), false, at(&mine)),
            ("ci-superfan", Some(repo_path.as_str()), true, at(&repo.join(IN_REPO))),
        ];
        assert_eq!(found, want);
        // Its dashed folder a link (to the repository's own): not read as the user's.
        std::fs::remove_dir_all(&mine).unwrap();
        link(repo.join(IN_REPO), &mine);
        let (listed, _) = read(&home, std::slice::from_ref(&repo_path), 0);
        assert!(listed.iter().filter(|r| r.repo.is_some()).all(|r| r.own));
        // Two repositories of one dashed name: their folder is read for neither, and says why.
        // A link to a folder is a folder's on Windows.
        std::fs::remove_file(&mine).or_else(|_| std::fs::remove_dir(&mine)).unwrap();
        std::fs::create_dir_all(&mine).unwrap();
        let twin = repo_path.replace(&format!("code{}app", std::path::MAIN_SEPARATOR), "code-app");
        assert_ne!(twin, repo_path);
        let (listed, broken) = read(&home, &[repo_path.clone(), twin], 0);
        assert!(listed.iter().filter(|r| r.repo.is_some()).all(|r| r.own));
        assert!(broken.iter().any(|b| b.why.starts_with("its folder is named for each of")));
    }
}
