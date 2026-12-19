//! The worker's fake `claude` as a native program, for Windows, which runs no `#!/bin/sh`
//! (`tests/fakes/claude` elsewhere). With `$FAKE_KIDS` it first leaves processes behind, each its
//! pid in `$FAKE_DIR/kids/<name>`: `child` (a plain child), `detached` (no console, a process group
//! of its own), `orphan` (its parent exits) and `breakaway` (asks to leave the job; refused, it is
//! written `refused`). Then, as the script does, it answers `auth status`, records its config
//! folder, a new session's file and a child's environment, and exits if a folder's settings would be obeyed. Then it is `ottospace-agents`' fake, by `$FAKE_ROLE`.

#[path = "../../../ottospace-agents/tests/fakes/fake.rs"]
mod agents;

fn main() {
    #[cfg(windows)]
    worker();
    agents::main();
}

#[cfg(windows)]
fn worker() {
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    // `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP`, and `CREATE_BREAKAWAY_FROM_JOB`.
    const DETACHED: u32 = 0x0000_0008 | 0x0000_0200;
    const BREAKAWAY: u32 = 0x0100_0000;
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let dir = PathBuf::from(var("FAKE_DIR"));
    let kids = dir.join("kids");
    let note = |name: &str, text: String| {
        let path = kids.join(name);
        std::fs::write(path.with_extension("new"), text).unwrap();
        std::fs::rename(path.with_extension("new"), path).unwrap();
    };
    let me = std::env::current_exe().unwrap();
    let sleeper = |flags: u32| {
        Command::new(&me)
            .env("FAKE_ROLE", "sleep")
            .env_remove("FAKE_KIDS")
            .env_remove("FAKE_KID")
            .creation_flags(flags)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    };
    if var("FAKE_ROLE") == "sleep" {
        return;
    }
    // What a tool's process would inherit.
    if var("FAKE_ROLE") == "env" {
        let env: String = std::env::vars().map(|(k, v)| format!("{k}={v}\n")).collect();
        std::fs::write(dir.join("child_env"), env).unwrap();
        std::process::exit(0);
    }
    // `auth status`: signed in if its config folder holds a credentials file, as the real one.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1..3) == Some(&["auth".to_string(), "status".to_string()][..]) {
        let signed = Path::new(&var("CLAUDE_CONFIG_DIR")).join(".credentials.json").is_file();
        println!("{{\"loggedIn\": {signed}}}");
        std::process::exit(0);
    }
    // The orphan's parent: starts it, then exits.
    if var("FAKE_KID") == "orphan" {
        note("orphan", sleeper(0).unwrap().id().to_string());
        std::process::exit(0);
    }
    if !var("FAKE_KIDS").is_empty() {
        std::fs::create_dir_all(&kids).unwrap();
        note("child", sleeper(0).unwrap().id().to_string());
        note("detached", sleeper(DETACHED).unwrap().id().to_string());
        let mut parent = Command::new(&me);
        parent.env("FAKE_KID", "orphan").env_remove("FAKE_KIDS").stdin(Stdio::null()).stdout(Stdio::null());
        let parent = parent.stderr(Stdio::null()).status().unwrap();
        assert!(parent.success() && kids.join("orphan").exists(), "the orphan's parent");
        note("breakaway", sleeper(BREAKAWAY).map_or_else(|_| "refused".into(), |c| c.id().to_string()));
    }
    // The config folder it was given: the worker's own, never the user's.
    std::fs::write(dir.join("config_dir"), var("CLAUDE_CONFIG_DIR")).unwrap();
    // A new session's file, where the real one keeps it.
    if let Some(id) = args.windows(2).find(|w| w[0] == "--session-id").map(|w| &w[1]) {
        let projects = Path::new(&var("CLAUDE_CONFIG_DIR")).join("projects").join("p");
        std::fs::create_dir_all(&projects).unwrap();
        std::fs::write(projects.join(format!("{id}.jsonl")), "").unwrap();
    }
    let mut child = Command::new(&me);
    let child = child.env("FAKE_ROLE", "env").env_remove("FAKE_KIDS").stdin(Stdio::null()).stdout(Stdio::null());
    assert!(child.status().unwrap().success(), "the env child");
    let confined = args.windows(2).any(|w| w[0] == "--setting-sources" && w[1].is_empty());
    if Path::new(".claude/settings.json").is_file() && !confined {
        let why = "unconfined: the folder's settings would allow tools unasked";
        std::fs::write(dir.join("unconfined"), why).unwrap();
        std::process::exit(97);
    }
}
