//! A repository's `config.ts`, run in macOS's sandbox (`docs/ai/permissions.md`, "The box"): it reads the system, bun and its
//! run's folder, and nothing else; it writes nothing, starts nothing and has no network. What it says comes by its pipe.

use super::*;

/// What bun needs to start, as tried; `BUN` and `RUN` are real paths, given beside it.
const PROFILE: &str = r#"(version 1)
(deny default)
(allow process-exec (literal (param "BUN")))
(allow sysctl-read)
(allow file-read-metadata)
(allow file-read* (literal "/") (literal (param "BUN")) (subpath (param "RUN")) (subpath "/usr/lib")
  (subpath "/System/Library") (subpath "/System/Volumes/Preboot/Cryptexes")
  (literal "/dev/null") (literal "/dev/random") (literal "/dev/urandom"))
(allow file-write* (literal "/dev/null"))"#;

/// Runs `text` for what it registers: city layers alone for now. Never without the box: if it cannot start, this fails.
pub(super) fn run(bun: &Path, text: &str) -> Result<Registered, String> {
    let dir = RunDir::new(text).map_err(|err| format!("it could not be written to run: {err}"))?;
    let bun = bun.canonicalize().map_err(|err| format!("bun: {err}"))?;
    let (ours, theirs) = UnixStream::pair().map_err(|err| format!("it has no pipe: {err}"))?;
    let mut command = Command::new("/bin/sh");
    command.args(["-c", PIPED, "sh", "/usr/bin/sandbox-exec", "-p", PROFILE, "-D"]);
    command.arg(param("BUN", &bun)).arg("-D").arg(param("RUN", &dir.0)).arg(&bun).args([
        "--no-install",
        "host.ts",
        "--boxed",
    ]);
    // Nothing of Taloplex's own environment, which may hold a token.
    command.current_dir(&dir.0).env_clear().env("NO_COLOR", "1");
    command.stdin(Stdio::from(std::os::fd::OwnedFd::from(theirs)));
    let heard = std::thread::spawn(move || {
        let mut said = String::new();
        let whole = ours.take(MAX_ANSWER + 1).read_to_string(&mut said).is_ok() && said.len() as u64 <= MAX_ANSWER;
        whole.then_some(said)
    });
    let ended =
        child::run_group(command, TIMEOUT, MAX_SAID, &|| false).map_err(|why| why.replacen("sh ", "bun ", 1))?;
    let said = heard.join().ok().flatten().ok_or("what it gave is over 16 MB, or no text")?;
    let Said::Registered(all) = answered(&said, &ended, &dir)? else {
        return Err("it gave rows, not what it registers".into());
    };
    let more = all.commands.len() + all.sections.len() + all.statuses.len() + all.tags.len();
    if more > 0 || all.layers.iter().any(|own| own.repo.is_some()) {
        return Err("a repository's config.ts gives city layers of its own alone for now".into());
    }
    Ok(all)
}

fn param(name: &str, path: &Path) -> std::ffi::OsString {
    let mut param = std::ffi::OsString::from(format!("{name}="));
    param.push(path);
    param
}

/// True for a file in a `.ottospace` folder that is not the user's own (`home`): by the path as given, so that no link
/// takes it out of the box.
pub(super) fn is_for(file: &Path, home: Option<&Path>) -> bool {
    let Some(folder) = std::path::absolute(file).ok().and_then(|file| Some(file.parent()?.to_path_buf())) else {
        return true;
    };
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    folder.file_name().is_some_and(|name| name == ".ottospace") && home.is_none_or(|home| real(home) != real(&folder))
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
            r#"import {{ readFileSync, readdirSync, writeFileSync }} from "node:fs";
import {{ spawnSync }} from "node:child_process";
import {{ cityLayer }} from "taloplex";
const tried = [];
const on = async (run) => {{ try {{ await run(); tried.push("went"); }} catch (thrown) {{ tried.push("no"); }} }};
await on(() => readFileSync("{dir}/secret"));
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
        assert_eq!(all.layers[0].title, "no no no no no no went 0");
        assert!(!dir.join("made").exists());
        let why = |text: &str| run(&bun, &format!("import * as t from \"taloplex\";\n{text}")).map(|_| ()).unwrap_err();
        assert!(why("t.command(\"A\", () => {});").ends_with("city layers of its own alone for now"));
        assert!(why("t.forRepo(\"/a\", () => t.cityLayer(\"A\", { pins: () => [] }));").ends_with("alone for now"));
        assert_eq!(why("throw new Error(\"made up\");"), "line 2: made up");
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
    }
}
