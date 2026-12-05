//! Reads saved agents: each `<name>.md` in a folder (`~/.ottospace/agents`), its frontmatter's
//! `runner:` and `model:`, and its body, the agent's instructions (`docs/ai/routines.md` §2).

use std::path::Path;

use ottospace_core::agents::Saved;
use serde::Deserialize;

/// The most files read: a folder is input.
const MAX_AGENTS: usize = 200;

#[derive(Default, Deserialize)]
struct Front {
    runner: Option<String>,
    model: Option<Model>,
}

/// ottobot's `model:`: one candidate or a list of them.
#[derive(Deserialize)]
#[serde(untagged)]
enum Model {
    One(String),
    Many(Vec<String>),
}

/// Each `<name>.md` in `dir`, by name, past hidden names and links. A file that does not read
/// (too large, not UTF-8) or whose frontmatter does not, names no runner: it starts nothing.
pub fn read(dir: &Path) -> Vec<Saved> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<(String, std::path::PathBuf)> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let stem = name.strip_suffix(".md").filter(|stem| !stem.is_empty() && !stem.starts_with('.'))?;
            Some((stem.to_string(), entry.path()))
        })
        .take(MAX_AGENTS)
        .collect();
    files.sort();
    files.into_iter().map(|(name, path)| saved(name, &crate::plain(&path).unwrap_or_default())).collect()
}

fn saved(name: String, text: &str) -> Saved {
    let (front, body) = crate::frontmatter(text).unwrap_or(("", text));
    let front: Front = serde_norway::from_str(front).unwrap_or_default();
    let model = front.model.and_then(|model| match model {
        Model::One(one) => Some(one),
        Model::Many(many) => many.into_iter().next(),
    });
    Saved::new(name, front.runner.as_deref(), model.as_deref(), body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ottospace_core::runner::RunnerId;

    #[test]
    fn a_saved_agent_is_its_files_runner_model_and_body() {
        let dir = std::env::temp_dir().join(format!("ottospace-routines-agents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("folder.md")).unwrap();
        let files = [
            ("bob.md", "---\nrunner: codex\nmodel: gpt-6-astra\n---\n\nBe Bob.\n"),
            ("ana.md", "---\nmodel: [claude/claude-opus-5-5@high, codex/gpt-6-astra]\n---\nBe Ana."),
            ("plain.md", "No frontmatter."),
            ("odd.md", "---\nrunner: [\n---\nBody."),
            (".hidden.md", "---\nrunner: codex\n---\n"),
            ("notes.txt", "---\nrunner: codex\n---\n"),
        ];
        for (file, text) in files {
            std::fs::write(dir.join(file), text).unwrap();
        }
        let read: Vec<_> =
            read(&dir).into_iter().map(|agent| (agent.name, agent.runner, agent.model, agent.instructions)).collect();
        let _ = std::fs::remove_dir_all(&dir);
        let some = |text: &str| Some(text.to_string());
        assert_eq!(
            read,
            [
                ("ana".into(), Some(RunnerId::Claude), some("claude-opus-5-5"), "Be Ana.".into()),
                ("bob".into(), Some(RunnerId::Codex), some("gpt-6-astra"), "Be Bob.".into()),
                // Frontmatter that does not read: no runner, nothing starts.
                ("odd".into(), None, None, "Body.".into()),
                ("plain".into(), None, None, "No frontmatter.".into()),
            ]
        );
    }
}
