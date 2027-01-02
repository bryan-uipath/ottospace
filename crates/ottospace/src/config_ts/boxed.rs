//! A repository's `config.ts`, run in macOS's sandbox (`docs/ai/permissions.md`, "The box"): it reads the system, bun and its
//! run's folder, and nothing else; it writes nothing, starts nothing and has no network. What it says comes by its pipe.

use ottospace_core::ax::truncate;
use ottospace_core::spoken::one_line;

use super::*;

/// What bun needs to start, as tried; `BUN` and `RUN` are real paths, given beside it.
const PROFILE: &str = r#"(version 1)
(deny default)
(allow process-exec (literal (param "BUN")))
(allow sysctl-read)
(allow file-read-metadata (path-ancestors (param "RUN")) (path-ancestors (param "BUN")))
(allow file-read* (literal "/") (literal (param "BUN")) (subpath (param "RUN")) (subpath "/usr/lib")
  (subpath "/System/Library") (subpath "/System/Volumes/Preboot/Cryptexes")
  (literal "/dev/null") (literal "/dev/random") (literal "/dev/urandom"))
(allow file-write* (literal "/dev/null"))"#;

/// Runs `text` for what it registers: city layers alone for now. Never without the box: if it cannot start, this fails.
pub(super) fn run(bun: &Path, text: &str) -> Result<Registered, String> {
    let mut all = said(bun, text).map_err(|why| plain(&why))?;
    all.layers.truncate(8);
    for own in &mut all.layers {
        own.title = plain(&own.title);
        own.actions = own.actions.iter().take(2).map(|name| plain(name)).collect();
    }
    Ok(all)
}

fn said(bun: &Path, text: &str) -> Result<Registered, String> {
    let dir = RunDir::new(&text.into()).map_err(|err| format!("it could not be written to run: {err}"))?;
    config::write_private(&dir.0, "boxed.ts", HOST.as_bytes())
        .map_err(|err| format!("it could not be written: {err}"))?;
    let bun = bun.canonicalize().map_err(|err| format!("bun: {err}"))?;
    let (ours, theirs) = UnixStream::pair().map_err(|err| format!("it has no pipe: {err}"))?;
    let mut command = Command::new("/bin/sh");
    command.args(["-c", PIPED, "sh", "/usr/bin/sandbox-exec", "-p", PROFILE, "-D"]);
    command.arg(param("BUN", &bun)).arg("-D").arg(param("RUN", &dir.0)).arg(&bun).args(["--no-install", "boxed.ts"]);
    // Nothing of Taloplex's own environment, which may hold a token.
    command.current_dir(&dir.0).env_clear().env("NO_COLOR", "1");
    command.stdin(Stdio::from(std::os::fd::OwnedFd::from(theirs)));
    let heard = std::thread::spawn(move || {
        let mut said = String::new();
        let whole = ours.take(MAX_ANSWER + 1).read_to_string(&mut said).is_ok() && said.len() as u64 <= MAX_ANSWER;
        whole.then_some(said)
    });
    // In this process's group, where ⌃C reaches it: in the box it has started no other.
    let ended = child::run_fed(command, None, TIMEOUT, MAX_SAID, &|| false, false)
        .map_err(|why| why.replacen("sh ", "bun ", 1))?;
    let said = heard.join().ok().flatten().ok_or("what it gave is over 16 MB, or no text")?;
    let Said::Registered(all) = answered(&said, &ended, &dir)? else {
        return Err("it gave rows, not what it registers".into());
    };
    // Whatever else there is to register, a kind to come too.
    let layers = Registered { layers: all.layers.clone(), lines: all.lines.clone(), ..Registered::default() };
    if all != layers || all.layers.iter().any(|own| own.repo.is_some()) {
        return Err("a repository's config.ts gives city layers of its own alone for now".into());
    }
    Ok(all)
}

fn param(name: &str, path: &Path) -> std::ffi::OsString {
    let mut param = std::ffi::OsString::from(format!("{name}="));
    param.push(path);
    param
}

/// True for a file in a `.ottospace` folder that is not the user's own (`home`): as given, or where its links lead, so
/// that none takes it out of the box. One whose folder cannot be told is in it.
pub(super) fn is_for(file: &Path, home: Option<&Path>) -> bool {
    let given = std::path::absolute(file).ok().and_then(|file| Some(file.parent()?.to_path_buf()));
    let Some((given, folder)) = given.and_then(|given| Some((given.clone(), given.canonicalize().ok()?))) else {
        return true;
    };
    if home.and_then(|home| home.canonicalize().ok()).is_some_and(|home| home == folder) {
        return false;
    }
    let led = file.canonicalize().ok().and_then(|file| Some(file.parent()?.to_path_buf()));
    // The disk may take `.Ottospace` for it.
    let named = |folder: &PathBuf| folder.file_name().is_some_and(|name| name.eq_ignore_ascii_case(".ottospace"));
    [Some(given), Some(folder), led].iter().flatten().any(named)
}

/// What the box said, for a terminal: on one line, no escape in it, 200 characters at most.
fn plain(said: &str) -> String {
    // Marks that turn the text round too.
    let turns = |c: char| matches!(c, '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    truncate(&one_line(&said.replace(turns, "")), 200)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    /// With the bun of this machine.
    #[test]
    fn a_repositorys_file_reaches_nothing_and_says_its_layers() {
        let Ok(bun) = bun() else { return eprintln!("skipped: no bun") };
        let dir = Scratch::dir(&format!("ottospace-config-ts-box-{}", std::process::id()));
        let dir = dir.canonicalize().unwrap();
        std::fs::write(dir.join("secret"), "s").unwrap();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let text = format!(
            r#"import {{ readFileSync, readdirSync, statSync, writeFileSync }} from "node:fs";
import {{ spawnSync }} from "node:child_process";
import {{ cityLayer }} from "taloplex";
const tried = [];
const on = async (run) => {{ try {{ await run(); tried.push("went"); }} catch (thrown) {{ tried.push("no"); }} }};
await on(() => readFileSync("{dir}/secret"));
await on(() => statSync("{dir}/secret"));
await on(() => readdirSync("{dir}"));
await on(() => writeFileSync("{dir}/made", ""));
await on(() => writeFileSync(import.meta.dir + "/said.json", "{{}}"));
await on(() => {{ const ran = spawnSync("/bin/ls"); if (ran.error) throw ran.error; }});
await on(() => fetch("http://127.0.0.1:{port}", {{ signal: AbortSignal.timeout(1000) }}));
await on(() => readFileSync(import.meta.dir + "/config.ts"));
cityLayer(tried.join(" ") + " " + Object.keys(process.env).filter((key) => key !== "NO_COLOR").length, {{ pins: () => [] }});"#,
            dir = dir.display(),
            port = server.local_addr().unwrap().port()
        );
        let all = run(&bun, &text).unwrap();
        assert_eq!(all.layers[0].title, "no no no no no no no went 0");
        assert!(!dir.join("made").exists());
        let why = |text: &str| run(&bun, &format!("import * as t from \"taloplex\";\n{text}")).map(|_| ()).unwrap_err();
        assert!(why("t.command(\"A\", () => {});").ends_with("city layers of its own alone for now"));
        assert!(why("t.forRepo(\"/a\", () => t.cityLayer(\"A\", { pins: () => [] }));").ends_with("alone for now"));
        assert_eq!(why("throw new Error(\"made\\x1b]0;up\");"), "line 2: made ]0;up");
        // What it says by the pipe itself, past `taloplex.ts`.
        let layers = r#"[{ title: "A\x1b[2J\u202e", actions: [] }]"#;
        let text = format!(
            "import {{ writeFileSync }} from \"node:fs\";\nwriteFileSync(3, JSON.stringify({{ commands: [], layers: {layers} }}));\nprocess.exit(0);"
        );
        assert_eq!(run(&bun, &text).unwrap().layers[0].title, "A [2J");
    }

    #[test]
    fn a_file_of_a_repositorys_folder_is_boxed_through_any_link_and_the_users_own_is_not() {
        let dir = Scratch::dir(&format!("ottospace-config-ts-boxed-{}", std::process::id()));
        let (home, repo) = (dir.join("user/.ottospace"), dir.join("repo/.ottospace"));
        for folder in [&home, &repo] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(dir.join("else.ts"), "").unwrap();
        std::os::unix::fs::symlink(dir.join("else.ts"), repo.join("config.ts")).unwrap();
        let boxed = |file: PathBuf| is_for(&file, Some(&home));
        assert!(boxed(repo.join("config.ts")), "though a link leads out");
        assert!(!boxed(home.join("config.ts")) && !boxed(dir.join("else.ts")));
        std::fs::create_dir(dir.join("other")).unwrap();
        std::os::unix::fs::symlink(&dir.join("repo"), dir.join("other/.ottospace")).unwrap();
        assert!(boxed(dir.join("other/.ottospace/config.ts")), "a folder that is a link too");
        std::fs::create_dir(repo.join("sub")).unwrap();
        std::os::unix::fs::symlink(&repo, dir.join("named")).unwrap();
        std::fs::write(repo.join("own.ts"), "").unwrap();
        std::os::unix::fs::symlink(repo.join("own.ts"), dir.join("led.ts")).unwrap();
        for file in ["repo/.ottospace/sub/../own.ts", "named/own.ts", "led.ts", "gone/config.ts"] {
            assert!(boxed(dir.join(file)), "{file}");
        }
        std::fs::create_dir_all(dir.join("cased/.Ottospace")).unwrap();
        assert!(boxed(dir.join("cased/.Ottospace/config.ts")));
    }
}
