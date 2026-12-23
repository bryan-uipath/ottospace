//! Reads skills: folders with a `SKILL.md` in each runner's skills folder, global (the user's
//! home) and the workspace's, and those installed Claude Code plugins bring. Gives the core's
//! `skills::Skill`. Read-only. A skill's folder may be a link: it is followed, and said.

use std::path::{Path, PathBuf};

use ottospace_core::skills::{Group, Scope, Skill};
use serde::Deserialize;

use crate::{frontmatter, plain};

/// The most skills listed from one folder, and entries looked at in it: a folder is input. Per
/// folder, so one full folder never hides another runner's.
const MAX_PER_FOLDER: usize = 250;
const MAX_ENTRIES: usize = 4 * MAX_PER_FOLDER;

/// Each runner's skills folder, in a home or a workspace.
const FOLDERS: [(Group, &str); 3] =
    [(Group::Agents, ".agents/skills"), (Group::Claude, ".claude/skills"), (Group::Codex, ".codex/skills")];

#[derive(Deserialize)]
struct Front {
    name: Option<String>,
    description: Option<String>,
}

/// A folder of skills, and what its skills are listed as.
struct Root {
    runner: Group,
    scope: Scope,
    dir: PathBuf,
    /// A plugin's skills are named `plugin:name`.
    prefix: Option<String>,
}

/// Where the global skills are: the user's home (its `.agents/skills`), Claude Code's config
/// folders (`$CLAUDE_CONFIG_DIR`, `~/.claude`) and Codex's (`$CODEX_HOME`, `~/.codex`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Globals {
    pub home: Option<PathBuf>,
    pub claude: Vec<PathBuf>,
    pub codex: Option<PathBuf>,
}

impl Globals {
    /// A home's own folders, no config folder named elsewhere.
    pub fn of_home(home: &Path) -> Self {
        Globals { home: Some(home.into()), claude: vec![home.join(".claude")], codex: Some(home.join(".codex")) }
    }
}

/// Every skill in the global and `workspace`'s skills folders, and in the plugins installed for
/// the user (or for `workspace`), as `installed_plugins.json` lists them.
pub fn read(globals: &Globals, workspace: Option<&Path>) -> Vec<Skill> {
    // A workspace that is the home itself lists its skills once, as global.
    let workspace = workspace.filter(|dir| Some(*dir) != globals.home.as_deref());
    let root = |runner, scope, dir: PathBuf| Root { runner, scope, dir, prefix: None };
    let mut roots = Vec::new();
    for (runner, folder) in FOLDERS {
        roots.extend(workspace.map(|dir| root(runner, Scope::Workspace, dir.join(folder))));
    }
    let global = |runner, dir: PathBuf| root(runner, Scope::Global, dir.join("skills"));
    roots.extend(globals.home.iter().map(|home| global(Group::Agents, home.join(".agents"))));
    roots.extend(globals.claude.iter().map(|dir| global(Group::Claude, dir.clone())));
    if let Some(codex) = &globals.codex {
        roots.push(global(Group::Codex, codex.clone()));
        // Codex's own skills, kept under a hidden name.
        roots.push(root(Group::Codex, Scope::Global, codex.join("skills/.system")));
    }
    for claude in &globals.claude {
        roots.extend(plugins(claude, workspace));
    }
    let mut listed = Vec::new();
    for root in roots {
        list(&root, &mut listed);
    }
    listed
}

/// The skills folders of plugins installed in Claude Code's config folder `claude` for the user,
/// or for `workspace`.
fn plugins(claude: &Path, workspace: Option<&Path>) -> Vec<Root> {
    #[derive(Deserialize)]
    struct Installed {
        plugins: std::collections::BTreeMap<String, Vec<Install>>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Install {
        scope: Option<String>,
        project_path: Option<PathBuf>,
        install_path: PathBuf,
    }
    let file = claude.join("plugins/installed_plugins.json");
    let Ok(text) = plain(&file) else { return Vec::new() };
    // JSON is YAML: no second parser.
    let Ok(installed) = serde_norway::from_str::<Installed>(&text) else { return Vec::new() };
    let mut roots = Vec::new();
    for (key, installs) in installed.plugins {
        let plugin = key.split('@').next().unwrap_or(&key).to_string();
        for install in installs {
            let scope = match (install.scope.as_deref(), &install.project_path) {
                (Some("user") | None, _) => Scope::Global,
                (_, Some(project)) if Some(project.as_path()) == workspace => Scope::Workspace,
                _ => continue,
            };
            let dir = install.install_path.join("skills");
            roots.push(Root { runner: Group::Plugins, scope, dir, prefix: Some(plugin.clone()) });
        }
    }
    roots
}

/// The skills in one folder: each folder in it with a `SKILL.md`, past hidden names.
fn list(root: &Root, listed: &mut Vec<Skill>) {
    let Ok(entries) = std::fs::read_dir(&root.dir) else { return };
    let is_link = |path: &Path| path.symlink_metadata().is_ok_and(|meta| meta.file_type().is_symlink());
    // The runner's folder itself a link (`~/.codex/skills` → `~/.agents/skills`): each of its skills is.
    let root_linked = is_link(&root.dir);
    let start = listed.len();
    let mut names: Vec<String> =
        entries.flatten().take(MAX_ENTRIES).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for name in names.into_iter().filter(|name| !name.starts_with('.')) {
        if listed.len() - start >= MAX_PER_FOLDER {
            return;
        }
        // A link is followed: its skill is listed here, and where it really is said. So is a
        // `SKILL.md` that is a link (read plain, never through one).
        let at = root.dir.join(&name);
        let Ok(real) = at.canonicalize() else { continue };
        let Ok(file) = real.join("SKILL.md").canonicalize() else { continue };
        if !real.is_dir() || !file.is_file() {
            continue;
        }
        let linked = root_linked || is_link(&at);
        let source = linked.then(|| real.to_string_lossy().into_owned());
        let (front, why) = match plain(&file) {
            Ok(text) => (front(&text), None),
            Err(why) => (Front { name: None, description: None }, Some(why)),
        };
        let own = front.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| name.clone());
        let name = match &root.prefix {
            Some(plugin) => format!("{plugin}:{own}"),
            None => own,
        };
        listed.push(Skill {
            name,
            description: front.description.unwrap_or_default(),
            runner: root.runner,
            scope: root.scope,
            at: at.to_string_lossy().into_owned(),
            file: file.to_string_lossy().into_owned(),
            source,
            why,
        });
    }
}

/// The words of a skill that is its `SKILL.md` alone, for an agent that cannot load it; else why not. Its
/// folder may be a link, never the file: a repository's could name any file of the user's.
pub fn page(skill: &Skill) -> Result<String, String> {
    let dir = Path::new(&skill.at).canonicalize().map_err(|e| e.to_string())?;
    let file = dir.join("SKILL.md");
    if file != Path::new(&skill.file) {
        return Err("its SKILL.md is a link".into());
    }
    let other = |name: &str| !name.starts_with('.') && name != "SKILL.md" && !name.starts_with("LICENSE");
    let beside = std::fs::read_dir(&dir).map_err(|e| e.to_string())?;
    if beside.flatten().any(|entry| other(&entry.file_name().to_string_lossy())) {
        return Err("it has more files than SKILL.md".into());
    }
    let text = plain(&file)?;
    let body = frontmatter(&text).map_or(text.as_str(), |(_, body)| body).trim();
    match body {
        "" => Err("it says nothing".into()),
        _ if runs(body) => Err("it runs a command as it loads".into()),
        _ => Ok(body.into()),
    }
}

/// Whether Claude Code runs a command as it loads `body`, its output put there: !`command` at a line's
/// start or after a space, or a block opened with ```!.
fn runs(body: &str) -> bool {
    let starts = |at: usize| body[..at].chars().next_back().is_none_or(char::is_whitespace);
    body.match_indices("!`").any(|(at, _)| starts(at)) || body.lines().any(|line| line.trim_start().starts_with("```!"))
}

/// A `SKILL.md`'s name and description. Frontmatter that is no valid YAML (an unquoted `: ` in a
/// description, as agents accept) is read a line at a time.
fn front(text: &str) -> Front {
    let Some((front, _)) = frontmatter(text) else { return Front { name: None, description: None } };
    if let Ok(read) = serde_norway::from_str::<Front>(front) {
        return read;
    }
    let key = |key: &str| {
        let line = front.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))?;
        Some(line.trim().trim_matches(['"', '\'']).to_string())
    };
    Front { name: key("name"), description: key("description") }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own under the temp dir, removed on drop.
    struct Temp(PathBuf);

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("ottospace-skills-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir.canonicalize().unwrap())
    }

    fn skill(dir: &Path, text: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), text).unwrap();
    }

    #[test]
    fn a_skill_of_one_file_is_a_page() {
        let home = temp("page");
        let at = |name: &str| home.0.join(".claude/skills").join(name);
        skill(&at("one"), "---\nname: one\nallowed-tools: Bash\n---\n\nDo it.\n");
        skill(&at("bare"), "No frontmatter.");
        skill(&at("two"), "---\nname: two\n---\nSee more.md\n");
        std::fs::write(at("two").join("more.md"), "more").unwrap();
        skill(&at("runs"), "---\nname: runs\n---\nNow: !`date`\n");
        skill(&at("block"), "Now:\n```!\ndate\n```\n");
        skill(&at("says"), "Escape the `!` character, and stop!`");
        // A link to a file elsewhere, alone in its folder: never read out.
        std::fs::create_dir_all(home.0.join("private")).unwrap();
        std::fs::write(home.0.join("private/.env"), "KEY=1").unwrap();
        std::fs::create_dir_all(at("leak")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(home.0.join("private/.env"), at("leak").join("SKILL.md")).unwrap();
        #[cfg(unix)]
        assert!(page(read(&Globals::of_home(&home.0), None).iter().find(|s| s.name == "leak").unwrap()).is_err());
        skill(&at("empty"), "---\nname: empty\n---\n");
        for beside in ["LICENSE.txt", ".DS_Store"] {
            std::fs::write(at("one").join(beside), "x").unwrap();
        }
        let listed = read(&Globals::of_home(&home.0), None);
        let page = |name: &str| page(listed.iter().find(|s| s.name == name).unwrap());
        assert_eq!(page("one").as_deref(), Ok("Do it."));
        assert!(page("says").is_ok());
        assert_eq!(page("bare").as_deref(), Ok("No frontmatter."));
        assert!(["two", "runs", "block", "empty"].iter().all(|name| page(name).is_err()));
    }

    #[test]
    fn a_skill_reads_its_name_and_description_even_from_loose_yaml() {
        let read = front("---\nname: tidy\ndescription: Tidy up.\n---\nBody");
        assert_eq!((read.name.as_deref(), read.description.as_deref()), (Some("tidy"), Some("Tidy up.")));
        let loose = front("---\nname: dri\ndescription: Use when: things break\n---\n");
        assert_eq!(loose.description.as_deref(), Some("Use when: things break"));
        assert!(front("# No frontmatter").name.is_none());
    }

    #[test]
    fn home_workspace_links_and_plugins_are_read_by_runner() {
        let dir = temp("read");
        let (home, ws) = (dir.0.join("home"), dir.0.join("ws"));
        skill(&home.join(".agents/skills/shared"), "---\nname: shared\ndescription: Any agent's.\n---\n");
        skill(&home.join(".claude/skills/own"), "---\nname: own-name\n---\n");
        crate::tests::link(home.join(".agents/skills/shared"), home.join(".claude/skills/shared"));
        // No SKILL.md, a hidden name: no skill.
        std::fs::create_dir_all(home.join(".claude/skills/empty")).unwrap();
        skill(&home.join(".claude/skills/.hidden"), "---\nname: h\n---\n");
        skill(&home.join(".codex/skills/.system/creator"), "---\nname: creator\n---\n");
        // A SKILL.md that is itself a link (stow) reads as the file it points to.
        std::fs::create_dir_all(home.join(".codex/skills/stowed")).unwrap();
        std::fs::write(dir.0.join("stowed.md"), "---\nname: stowed\n---\n").unwrap();
        crate::tests::link(dir.0.join("stowed.md"), home.join(".codex/skills/stowed/SKILL.md"));
        skill(&ws.join(".claude/skills/repo-only"), "no frontmatter");
        let plugin = dir.0.join("cache/tools");
        skill(&plugin.join("skills/lint"), "---\nname: lint\n---\n");
        let other = dir.0.join("cache/elsewhere");
        skill(&other.join("skills/no"), "---\nname: no\n---\n");
        let installed = serde_json_like(&[
            ("tools@market", "user", None, &plugin),
            ("other@market", "project", Some(&dir.0.join("other-repo")), &other),
        ]);
        std::fs::create_dir_all(home.join(".claude/plugins")).unwrap();
        std::fs::write(home.join(".claude/plugins/installed_plugins.json"), installed).unwrap();

        let listed = read(&Globals::of_home(&home), Some(&ws));
        let names: Vec<(&str, Group, Scope, bool)> =
            listed.iter().map(|s| (s.name.as_str(), s.runner, s.scope, s.source.is_some())).collect();
        assert_eq!(
            names,
            [
                // The workspace's folders first, then the global ones.
                ("repo-only", Group::Claude, Scope::Workspace, false),
                ("shared", Group::Agents, Scope::Global, false),
                ("own-name", Group::Claude, Scope::Global, false),
                ("shared", Group::Claude, Scope::Global, true),
                ("stowed", Group::Codex, Scope::Global, false),
                ("creator", Group::Codex, Scope::Global, false),
                ("tools:lint", Group::Plugins, Scope::Global, false),
            ]
        );
        let linked = &listed[3];
        assert_eq!(linked.source.as_deref(), Some(home.join(".agents/skills/shared").to_str().unwrap()));
        assert_eq!(linked.file, home.join(".agents/skills/shared/SKILL.md").to_str().unwrap());
        assert_eq!(listed[1].description, "Any agent's.");
        assert!(listed[4].why.is_none());
        assert_eq!(linked.at, home.join(".claude/skills/shared").to_str().unwrap());

        // A runner's whole folder a link: each of its skills is linked.
        std::fs::remove_dir_all(home.join(".codex/skills")).unwrap();
        crate::tests::link(home.join(".agents/skills"), home.join(".codex/skills"));
        let codex: Vec<bool> = read(&Globals::of_home(&home), None)
            .iter()
            .filter(|s| s.runner == Group::Codex)
            .map(|s| s.source.is_some())
            .collect();
        assert_eq!(codex, [true]);
        // Nothing to read: nothing listed.
        assert!(read(&Globals::default(), None).is_empty());
        assert!(read(&Globals::of_home(&dir.0.join("none")), None).is_empty());
        // Claude's config folder named elsewhere (`$CLAUDE_CONFIG_DIR`): its skills, as Claude's.
        let elsewhere = dir.0.join("claude-config");
        skill(&elsewhere.join("skills/moved"), "---\nname: moved\n---\n");
        let globals = Globals { claude: vec![elsewhere], ..Globals::default() };
        let moved: Vec<(String, Group)> = read(&globals, None).into_iter().map(|s| (s.name, s.runner)).collect();
        assert_eq!(moved, [("moved".to_string(), Group::Claude)]);
    }

    /// `installed_plugins.json` as Claude Code writes it.
    fn serde_json_like(plugins: &[(&str, &str, Option<&PathBuf>, &PathBuf)]) -> String {
        let entry = |(key, scope, project, path): &(&str, &str, Option<&PathBuf>, &PathBuf)| {
            let project = project.map(|p| format!(", \"projectPath\": {:?}", p.to_str().unwrap())).unwrap_or_default();
            format!("{key:?}: [{{\"scope\": {scope:?}{project}, \"installPath\": {:?}}}]", path.to_str().unwrap())
        };
        format!("{{\"version\": 2, \"plugins\": {{{}}}}}", plugins.iter().map(entry).collect::<Vec<_>>().join(", "))
    }
}
