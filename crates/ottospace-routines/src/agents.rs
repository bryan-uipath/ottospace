//! Reads saved agents: each `<name>.md` in a folder (`~/.ottospace/agents`), its frontmatter's
//! `runner:`, `model:`, `effort:` and `icon:`, and its body, the agent's instructions (`docs/ai/routines.md` §2).

use std::path::{Path, PathBuf};

use ottospace_core::agents::{BUILTIN, Saved};
use ottospace_core::memory;
use ottospace_core::model_pick::Rule;
use ottospace_core::projects::md_stem;
use serde::Deserialize;

/// The most files read: a folder is input.
const MAX_AGENTS: usize = 200;

#[derive(Default, Deserialize)]
struct Front {
    runner: Option<String>,
    model: Option<crate::Model>,
    model_pick: Option<String>,
    model_low: Option<crate::Model>,
    model_cutoff: Option<i64>,
    effort: Option<String>,
    /// Any value: one that is no text is no icon, and costs the file nothing else.
    icon: Option<serde_norway::Value>,
}

/// Each `<name>.md` in `dir`, by name, past hidden names; a link read as the file it points to. A
/// file that does not read (too large, not UTF-8) or whose frontmatter does not, names no runner:
/// it starts nothing.
pub fn read(dir: &Path) -> Vec<Saved> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<(String, PathBuf, String)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok().filter(|name| !memory::is_memory_file(name))?;
            let stem = md_stem(&name).filter(|stem| !stem.is_empty() && !stem.starts_with('.'))?;
            // A link (to a dotfiles repo): the file it points to, which `plain` opens.
            let path = std::fs::canonicalize(entry.path()).ok().filter(|path| path.is_file())?;
            Some((stem.to_string(), path, name))
        })
        .collect();
    files.sort();
    // Past the cap, the built-ins still read: without them their jobs would run on another model.
    let (builtins, mut files): (Vec<_>, Vec<_>) =
        files.into_iter().partition(|(name, ..)| BUILTIN.iter().any(|b| name.eq_ignore_ascii_case(b)));
    files.truncate(MAX_AGENTS.saturating_sub(builtins.len()));
    files.extend(builtins);
    files.sort();
    let read = |(name, path, file): (String, PathBuf, String)| Saved {
        file,
        ..saved(name, &crate::plain(&path).unwrap_or_default())
    };
    files.into_iter().map(read).collect()
}

/// Each agent's memory in `dir` (`<name>.memory.md`, `ottospace_core::memory`): its name and text, by
/// name. A file that does not read is left out.
pub fn memories(dir: &Path) -> Vec<(String, String)> {
    notes(dir, ".memory.md")
}

/// Each machine's notes in `dir` (`<name>.md`), the same way.
pub fn machines(dir: &Path) -> Vec<(String, String)> {
    notes(dir, ".md")
}

/// The files of `dir` that end in `end`, whatever the case: each its name before that, and its text.
fn notes(dir: &Path, end: &str) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().into_string().ok()?;
            let at = file.len().checked_sub(end.len()).filter(|at| file.is_char_boundary(*at))?;
            let (name, tail) = file.split_at(at);
            let ours = tail.eq_ignore_ascii_case(end) && !name.is_empty() && !name.starts_with('.');
            ours.then(|| (name.to_string(), entry.path()))
        })
        .collect();
    // Sorted before the cap, as `read`: the same files each time.
    files.sort();
    files.truncate(MAX_AGENTS);
    let read = |(name, path): (String, PathBuf)| Some((name, crate::plain(&std::fs::canonicalize(path).ok()?).ok()?));
    files.into_iter().filter_map(read).collect()
}

fn saved(name: String, text: &str) -> Saved {
    let (front, body) = crate::frontmatter(text).unwrap_or(("", text));
    let mut front: Front = serde_norway::from_str(front).unwrap_or_default();
    // A rule that does not read is frontmatter that does not: it starts nothing.
    let pick = crate::rule(front.model_pick.as_deref(), front.model_low.take(), front.model_cutoff);
    let pick = pick.unwrap_or_else(|_| {
        front = Front::default();
        Default::default()
    });
    let model = front.model.map(crate::Model::text);
    let saved = Saved::new(name, front.runner.as_deref(), model.as_deref(), body);
    // `effort:` over the model's `@effort`; a word no level is, none.
    let effort = front.effort.map(|level| level.trim().to_string());
    let effort = effort.filter(|level| ottospace_core::agents::is_effort(level));
    // So over each model a routine's run may pick, too.
    let plain = |models: String| match effort {
        Some(_) => models
            .split('|')
            .map(|one| ottospace_core::agents::split_file(one.trim()).0)
            .collect::<Vec<_>>()
            .join(" | "),
        None => models,
    };
    let models = saved.models.map(plain);
    let pick = Rule { low: pick.low.map(plain), ..pick };
    Saved {
        models,
        pick,
        effort: effort.or(saved.effort),
        hash: crate::hash(&saved.instructions),
        icon: front.icon.as_ref().and_then(|icon| icon.as_str()).and_then(ottospace_core::agents::icon),
        ..saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ottospace_core::runner::RunnerId;

    #[test]
    fn past_the_cap_the_briefer_still_reads() {
        let temp = crate::tests::temp("agents-cap");
        let dir = &temp.0;
        for at in 0..MAX_AGENTS {
            std::fs::write(dir.join(format!("a{at:03}.md")), "---\nrunner: claude\n---\n").unwrap();
        }
        std::fs::write(dir.join("briefer.md"), "---\nrunner: codex\n---\n").unwrap();
        std::fs::write(dir.join("dispatcher.md"), "---\nrunner: codex\n---\n").unwrap();
        let read = read(dir);
        assert_eq!(read.len(), MAX_AGENTS);
        for builtin in BUILTIN {
            assert!(
                read.iter().any(|agent| agent.name == builtin && agent.runner == Some(RunnerId::Codex)),
                "{builtin}"
            );
        }
    }

    /// What an armed start keeps of them: other words, another hash; its icon alone, the same.
    #[test]
    fn an_agents_hash_is_its_instructions() {
        let hash = |text: &str| saved("bob".into(), text).hash;
        let armed = hash("---\nrunner: claude\n---\nBe Bob.");
        assert_eq!(armed, crate::hash("Be Bob."));
        assert_eq!(hash("---\nrunner: claude\nicon: 🦊\n---\nBe Bob.\n"), armed);
        assert_ne!(hash("---\nrunner: claude\n---\nBe Bob. Push to main."), armed);
    }

    #[test]
    fn an_agents_models_are_all_kept_with_its_rule_for_a_routine_to_pick_from() {
        let read = |front: &str| saved("ana".into(), &format!("---\n{front}---\nBe Ana."));
        let two =
            "model: [claude/claude-opus-5-6@high, codex/gpt-6-astra@low]\nmodel_low: claude/claude-haiku-5-5@low\n";
        let ana = read(&format!("{two}model_pick: random\nmodel_cutoff: 20\n"));
        assert_eq!(ana.models.as_deref(), Some("claude/claude-opus-5-6@high | codex/gpt-6-astra@low"));
        let low = Some("claude/claude-haiku-5-5@low".into());
        assert_eq!(ana.pick, Rule { take: ottospace_core::model_pick::By::Random, low, cutoff: Some(20) });
        // `effort:` wins over each one's own level.
        let ana = read(&format!("{two}effort: max\n"));
        assert_eq!(ana.models.as_deref(), Some("claude/claude-opus-5-6 | codex/gpt-6-astra"));
        assert_eq!((ana.pick.low.as_deref(), ana.effort.as_deref()), (Some("claude/claude-haiku-5-5"), Some("max")));
        // A rule that does not read starts nothing.
        for wrong in ["model_pick: best\n", "model_cutoff: 101\n", "model_cutoff: some\n"] {
            assert_eq!(read(&format!("{two}{wrong}")).runner, None, "{wrong}");
        }
    }

    #[test]
    fn an_agents_icon_is_one_character() {
        let icon = |text: &str| saved("ana".into(), &format!("---\nrunner: claude\nicon: {text}\n---\n")).icon;
        assert_eq!(icon("🦊").as_deref(), Some("🦊"));
        assert_eq!(icon("👩‍💻").as_deref(), Some("👩‍💻"));
        assert_eq!((icon("fox"), icon("''"), icon("[1]")), (None, None, None));
        for text in ["[fox]", "{emoji: 🦊}", "7"] {
            let ana = saved("ana".into(), &format!("---\nrunner: claude\nicon: {text}\n---\n"));
            assert_eq!((ana.icon, ana.runner), (None, Some(RunnerId::Claude)), "{text}: it still starts");
        }
    }

    #[test]
    fn a_memory_is_no_agent_and_reads_by_its_agents_name() {
        let temp = crate::tests::temp("agents-memory");
        let dir = &temp.0;
        std::fs::write(dir.join("bob.md"), "---\nrunner: claude\n---\nBe Bob.").unwrap();
        std::fs::write(dir.join("bob.memory.md"), "## General\n- terse\n").unwrap();
        std::fs::write(dir.join(".x.memory.md"), "hidden").unwrap();
        let names: Vec<String> = read(dir).into_iter().map(|agent| agent.name).collect();
        assert_eq!(names, ["bob"]);
        assert_eq!(memories(dir), [("bob".to_string(), "## General\n- terse\n".to_string())]);
    }

    #[test]
    fn a_saved_agent_is_its_files_runner_model_and_body() {
        let temp = crate::tests::temp("agents");
        let dir = &temp.0;
        std::fs::create_dir_all(dir.join("folder.md")).unwrap();
        let files = [
            ("bob.md", "---\nrunner: codex\nmodel: gpt-6-astra\neffort: high\n---\n\nBe Bob.\n"),
            ("ana.md", "---\nmodel: [claude/claude-opus-5-5@high, codex/gpt-6-astra]\n---\nBe Ana."),
            ("plain.md", "No frontmatter."),
            ("odd.md", "---\nrunner: [\n---\nBody."),
            (".hidden.md", "---\nrunner: codex\n---\n"),
            ("notes.txt", "---\nrunner: codex\n---\n"),
            ("Cy.MD", "---\nmodel: codex-gpt-6-astra\n---\nBe Cy."),
            ("dee.md", "---\nmodel: claude/opus@high\n---\nBe Dee."),
            ("real.txt", "---\nrunner: codex\n---\nBe Eve."),
        ];
        for (file, text) in files {
            std::fs::write(dir.join(file), text).unwrap();
        }
        crate::tests::link(dir.join("real.txt"), dir.join("eve.md"));
        // `effort:`, else the model's `@effort`; a word no level is, none.
        let efforts: Vec<_> = read(dir).into_iter().map(|agent| (agent.name, agent.effort)).collect();
        let level = |name: &str, level: Option<&str>| (name.to_string(), level.map(str::to_string));
        let want =
            [level("Cy", None), level("ana", Some("high")), level("bob", Some("high")), level("dee", Some("high"))];
        assert_eq!(efforts[..4], want);
        let read: Vec<_> =
            read(dir).into_iter().map(|agent| (agent.name, agent.runner, agent.model, agent.instructions)).collect();
        let some = |text: &str| Some(text.to_string());
        assert_eq!(
            read,
            [
                // A model alone: a tag's id. An alias no tag names (`claude/opus`): as written, for `--model`.
                ("Cy".into(), Some(RunnerId::Codex), some("gpt-6-astra"), "Be Cy.".into()),
                ("ana".into(), Some(RunnerId::Claude), some("claude-opus-5-5"), "Be Ana.".into()),
                ("bob".into(), Some(RunnerId::Codex), some("gpt-6-astra"), "Be Bob.".into()),
                ("dee".into(), Some(RunnerId::Claude), some("opus"), "Be Dee.".into()),
                // A link: the file it points to.
                ("eve".into(), Some(RunnerId::Codex), None, "Be Eve.".into()),
                // Frontmatter that does not read: no runner, nothing starts.
                ("odd".into(), None, None, "Body.".into()),
                ("plain".into(), None, None, "No frontmatter.".into()),
            ]
        );
    }
}
