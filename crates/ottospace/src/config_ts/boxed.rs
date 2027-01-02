//! A repository's `config.ts`, run in macOS's sandbox (`docs/ai/permissions.md`, "The box"): it reads the system, bun and its
//! run's folder, and nothing else; it writes nothing, starts nothing and has no network. What it says comes by its pipe, which
//! answers what `Reach` has and refuses the rest.

use ottospace_core::applets::Call;
use ottospace_core::ax::truncate;
use ottospace_core::spoken::one_line;

use super::*;

/// What bun needs to start, as tried; `BUN` and `RUN` are real paths, given beside it.
const PROFILE: &str = r#"(version 1)
(deny default)
(allow process-exec (literal (param "BUN")))
(allow sysctl-read (sysctl-name-prefix "hw.") (sysctl-name "kern.osrelease") (sysctl-name "kern.osversion")
  (sysctl-name "kern.osproductversion") (sysctl-name "kern.version") (sysctl-name "kern.ostype"))
(allow file-read-metadata (path-ancestors (param "RUN")) (path-ancestors (param "BUN")))
(allow file-read* (literal "/") (literal (param "BUN")) (subpath (param "RUN")) (subpath "/usr/lib")
  (subpath "/System/Library") (subpath "/System/Volumes/Preboot/Cryptexes")
  (literal "/dev/null") (literal "/dev/random") (literal "/dev/urandom"))
(allow file-write* (literal "/dev/null"))"#;

/// As `PIPED`, and closes each other file Taloplex has open, which the box would not hold back. `bash`, as another
/// `sh` may not close one over 9. `-t` ends a run that works on after Taloplex is gone: processor time, so one that waits stays.
const ALONE: &str = r#"exec 3<&0 </dev/null || exit 1
for fd in /dev/fd/*; do
  fd=${fd##*/}
  case $fd in *[!0-9]*) exit 1 ;; esac
  [ "$fd" -le 3 ] || eval "exec $fd>&-"
done
ulimit -t 300 && exec "$@""#;

/// The most objects, lists and commas in a line of a run: read, an empty pin takes some fifty times its text.
const MOST_GIVEN: [(u8, usize); 3] = [(b'{', 100_000), (b'[', 100_000), (b',', 1_000_000)];
/// The most a run keeps: each `store.set` writes the file.
const MOST_SETS: usize = 100;

/// What a layer's run may ask for, with no yes: what it keeps, in the folder `data`, and its checkout's files.
pub(super) struct Reach {
    /// None: a folder that is no repository.
    pub(super) data: Option<PathBuf>,
    pub(super) checkout: Checkout,
}

/// A layer's pins to read: its title, the checkout's folder and name, and its button to press first.
pub(super) struct Pins<'a> {
    pub(super) title: &'a str,
    pub(super) repo: [&'a str; 2],
    pub(super) action: Option<&'a str>,
}

/// Runs `text`, then `pins`, or `heat`, of its layer.
pub(super) fn pins(
    bun: &Path,
    text: &str,
    of: Pins,
    reach: Reach,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Pin>, String> {
    match said(bun, text, Some((of, reach)), stop).map_err(|why| plain(&why))? {
        // A page's address can carry what was read: a click would be the box's one way out.
        Said::Pins { pins } if pins.iter().any(|pin| pin.url.is_some()) => {
            Err("a repository's config.ts gives no url for now".into())
        }
        Said::Pins { pins } => Ok(pins),
        _ => Err("it gave no pins".into()),
    }
}

/// Runs `text` for what it registers: city layers alone for now. Never without the box: if it cannot start, this fails.
pub(super) fn run(bun: &Path, text: &str, stop: &dyn Fn() -> bool) -> Result<Registered, String> {
    let Said::Registered(mut all) = said(bun, text, None, stop).map_err(|why| plain(&why))? else {
        return Err("it gave rows, not what it registers".into());
    };
    // Whatever else there is to register, a kind to come too.
    let layers = Registered { layers: all.layers.clone(), lines: all.lines.clone(), ..Registered::default() };
    if all != layers || all.layers.iter().any(|own| own.repo.is_some()) {
        return Err("a repository's config.ts gives city layers of its own alone for now".into());
    }
    all.layers.truncate(8);
    for own in &mut all.layers {
        own.actions.truncate(2);
        // Refused, not cleaned: a layer is run by its title, and a button by its name.
        if let Some(odd) = [&own.title].into_iter().chain(&own.actions).find(|name| plain(name) != **name) {
            return Err(format!("the title “{}” has a mark that is not drawn", plain(odd)));
        }
    }
    Ok(all)
}

fn said(bun: &Path, text: &str, call: Option<(Pins, Reach)>, stop: &dyn Fn() -> bool) -> Result<Said, String> {
    let dir = RunDir::new(text).map_err(|err| format!("it could not be written to run: {err}"))?;
    config::write_private(&dir.0, "boxed.ts", HOST.as_bytes())
        .map_err(|err| format!("it could not be written: {err}"))?;
    let bun = bun.canonicalize().map_err(|err| format!("bun: {err}"))?;
    let (ours, theirs) = UnixStream::pair().map_err(|err| format!("it has no pipe: {err}"))?;
    let mut command = alone("/usr/bin/sandbox-exec");
    command.args(["-p", PROFILE, "-D"]);
    command.arg(param("BUN", &bun)).arg("-D").arg(param("RUN", &dir.0)).arg(&bun).args(["--no-install", "boxed.ts"]);
    let (mut timeout, mut reach) = (TIMEOUT, None);
    if let Some((of, may)) = call {
        // No one repository it is for (`forRepo`): it is this one's.
        command.args([of.title, "pins", of.repo[0], of.repo[1], ""]).args(of.action);
        timeout = CALL_TIMEOUT * if of.action.is_some() { 2 } else { 1 };
        reach = Some(may);
    }
    // Nothing of Taloplex's own environment, which may hold a token.
    command.current_dir(&dir.0).env_clear().env("NO_COLOR", "1");
    command.stdin(Stdio::from(std::os::fd::OwnedFd::from(theirs)));
    let heard = std::thread::spawn(move || serve(&ours, reach.as_ref()));
    // In this process's group, where ⌃C reaches it: in the box it has started no other.
    let ended = child::run_fed(command, None, timeout, MAX_SAID, stop, false)
        .map_err(|why| why.replacen("bash ", "bun ", 1))?;
    let said = heard.join().ok().flatten().ok_or("what it gave is over 16 MB, or no text")?;
    if too_much(&said) {
        return Err("it gave too much".into());
    }
    answered(&said, &ended, &dir)
}

/// `program`, started by `ALONE`. `--norc`: with a socket as its stdin, bash would run the user's `.bashrc` first.
fn alone(program: &str) -> Command {
    let mut command = Command::new("/bin/bash");
    command.args(["--norc", "-c", ALONE, "bash", program]);
    command
}

/// Asked before a line is read as JSON. What is in its texts is not counted: a file kept may be all `[`.
fn too_much(line: &str) -> bool {
    let (mut counts, mut text, mut escaped) = ([0; MOST_GIVEN.len()], false, false);
    for byte in line.bytes() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = text,
            b'"' => text = !text,
            _ if text => {}
            _ => counts.iter_mut().zip(MOST_GIVEN).for_each(|(count, (mark, _))| *count += usize::from(mark == byte)),
        }
    }
    counts.iter().zip(MOST_GIVEN).any(|(count, (_, most))| *count > most)
}

/// Answers each line of `pipe` until the one that is what the run gave, `{"said":…}`: that, as JSON, empty if it ended
/// without. None: a line is over the limit, or no text.
fn serve(pipe: &UnixStream, reach: Option<&Reach>) -> Option<String> {
    let (mut lines, mut sets) = (BufReader::new(pipe), 0);
    loop {
        let mut line = String::new();
        let read = lines.by_ref().take(MAX_ANSWER + 1).read_line(&mut line);
        // One that was killed, or went: how it ended says why.
        if !matches!(read, Ok(1..)) {
            return read.is_ok().then(String::new);
        }
        if line.len() as u64 > MAX_ANSWER {
            return None;
        }
        if let Some(said) = line.strip_prefix(r#"{"said":"#).and_then(|said| said.trim_end().strip_suffix('}')) {
            return Some(said.into());
        }
        let Some(reach) = reach else { return Some(String::new()) };
        if writeln!(&*pipe, "{}", told(allowed(&line, reach, &mut sets))).is_err() {
            return Some(String::new());
        }
    }
}

/// By name, so that a call to come is refused until it is let in here.
fn allowed(line: &str, reach: &Reach, sets: &mut usize) -> Result<String, Refused> {
    if too_much(line) {
        return Err(Refused::TooBig);
    }
    match ask(line)? {
        Ask::Store(Call::Set { .. }) if *sets == MOST_SETS => Err(Refused::Busy),
        Ask::Store(call) => {
            *sets += usize::from(matches!(call, Call::Set { .. }));
            // Its own lock: the user's `config.ts` never waits for a repository's.
            static KEEPS: Mutex<()> = Mutex::new(());
            store(&KEEPS, reach.data.as_deref().ok_or(Refused::Unavailable)?, call, &|| false)
        }
        Ask::RepoFiles => reach.checkout.files(),
        Ask::RepoRead(paths) => reach.checkout.read(&paths),
        _ => Err(Refused::NotApproved),
    }
}

fn param(name: &str, path: &Path) -> std::ffi::OsString {
    let mut param = std::ffi::OsString::from(format!("{name}="));
    param.push(path);
    param
}

/// The own file of the repository at `repo`, if its folder may have one: neither is a link, and it is not the user's
/// own, as of a home folder that is a repository. Nor a worktree, listed alone: what an agent edits there runs nothing.
pub(super) fn file(repo: &Path, home: &Path) -> Option<PathBuf> {
    let (folder, file) = (repo.join(".ottospace"), repo.join(".ottospace").join(FILE));
    let is = |path: &Path| std::fs::symlink_metadata(path).ok();
    let worktree = is(&repo.join(".git")).is_some_and(|git| !git.is_dir());
    let plain = !worktree && is(&folder)?.is_dir() && is(&file)?.is_file() && is_for(&file, Some(home));
    plain.then_some(file)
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
        // Open here with no close-on-exec, as some of Chromium's are.
        let secret = std::fs::File::open(dir.join("secret")).unwrap();
        // SAFETY: a new number, 200 or more, for a file that is open.
        let open = unsafe { libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&secret), libc::F_DUPFD, 200) };
        assert!(open >= 200);
        let text = format!(
            r#"import {{ fstatSync, readFileSync, readdirSync, statSync, writeFileSync }} from "node:fs";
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
await on(() => {{ const ran = spawnSync(process.execPath, ["--version"]); if (ran.error) throw ran.error; }});
await on(() => {{
  const had = (fd) => {{ try {{ return fstatSync(fd).ino === {inode}; }} catch {{ return false; }} }};
  if (!Array.from({{ length: 1024 }}, (_, fd) => fd).some(had)) throw new Error("none");
}});
await on(() => fetch("http://127.0.0.1:{port}", {{ signal: AbortSignal.timeout(1000) }}));
await on(() => readFileSync(import.meta.dir + "/config.ts"));
cityLayer(tried.join(" ") + " " + Object.keys(process.env).filter((key) => key !== "NO_COLOR").length, {{ pins: () => [] }});"#,
            dir = dir.display(),
            inode = std::os::unix::fs::MetadataExt::ino(&secret.metadata().unwrap()),
            port = server.local_addr().unwrap().port()
        );
        let run = |bun: &Path, text: &str| run(bun, text, &|| false);
        let all = run(&bun, &text).unwrap();
        // SAFETY: this test's own.
        unsafe { libc::close(open) };
        assert_eq!(all.layers[0].title, "no no no no no no no no no went 0");
        assert!(!dir.join("made").exists());
        let why = |text: &str| run(&bun, &format!("import * as t from \"taloplex\";\n{text}")).map(|_| ()).unwrap_err();
        assert!(why("t.command(\"A\", () => {});").ends_with("city layers of its own alone for now"));
        assert!(why("t.forRepo(\"/a\", () => t.cityLayer(\"A\", { pins: () => [] }));").ends_with("alone for now"));
        assert_eq!(why("throw new Error(\"made\\x1b]0;up\");"), "line 2: made ]0;up");
        // What it says by the pipe itself, past `taloplex.ts`.
        let layers = r#"[{ title: "A\x1b[2J\u202e", actions: [] }]"#;
        let text = format!(
            "import {{ writeFileSync }} from \"node:fs\";\nwriteFileSync(3, JSON.stringify({{ said: {{ commands: [], layers: {layers} }} }}));\nprocess.exit(0);"
        );
        assert_eq!(run(&bun, &text).unwrap_err(), "the title “A [2J” has a mark that is not drawn");
    }

    /// With the bun of this machine.
    #[test]
    fn a_repositorys_layer_reads_its_tracked_files_and_keeps_its_own_and_is_refused_the_rest() {
        let Ok(bun) = bun() else { return eprintln!("skipped: no bun") };
        let dir = Scratch::dir(&format!("ottospace-config-ts-box-pins-{}", std::process::id()));
        let app = dir.join("app");
        std::fs::create_dir(&app).unwrap();
        // Over a pipe's buffer, both ways.
        std::fs::write(app.join("a.rs"), "é".repeat(100_000)).unwrap();
        for args in [&["init", "-q"][..], &["add", "."]] {
            assert!(child::git(&app).args(args).status().unwrap().success());
        }
        std::fs::write(app.join(".env"), "secret").unwrap();
        let text = r#"import { cityLayer, shell, store, tasks, windows } from "taloplex";
const why = (run) => run().then(() => "went", (thrown) => thrown.code);
cityLayer("Mine", {
  actions: { Keep: () => store.set("kept", "é".repeat(100_000)) },
  pins: async (repo) => {
    const [text, env] = await repo.read(["a.rs", ".env"]);
    const refused = await Promise.all([why(windows.list), why(tasks.list), why(() => shell.cmd("ls"))]);
    const title = [await repo.files(), text.length, env, (await store.get("kept"))?.length, ...refused].join(" ");
    return [{ path: "a.rs", title }];
  },
});"#;
        let read = |action| {
            let reach = Reach { data: Some(dir.join("data")), checkout: Checkout::at(app.to_str().unwrap()) };
            let of = Pins { title: "Mine", repo: [app.to_str().unwrap(), "app"], action };
            pins(&bun, text, of, reach, &|| false).map(|pins| pins[0].title.clone().unwrap())
        };
        assert_eq!(read(None).unwrap(), "a.rs 100000   not_approved not_approved not_approved");
        assert_eq!(read(Some("Keep")).unwrap(), "a.rs 100000  100000 not_approved not_approved not_approved");
    }

    #[test]
    fn the_users_bashrc_is_not_run() {
        let dir = Scratch::dir(&format!("ottospace-config-ts-bashrc-{}", std::process::id()));
        std::fs::write(dir.join(".bashrc"), "echo ran").unwrap();
        let (_ours, theirs) = UnixStream::pair().unwrap();
        let mut command = alone("/bin/echo");
        command.arg("alone").env_clear().env("HOME", &*dir).stdin(Stdio::from(std::os::fd::OwnedFd::from(theirs)));
        assert_eq!(String::from_utf8(command.output().unwrap().stdout).unwrap(), "alone\n");
    }

    /// Other programs' arguments and environments are read by one.
    #[test]
    fn the_box_tells_of_the_system_what_bun_asks_alone() {
        // `sysctl` itself asks how each value is written.
        let profile = format!("{PROFILE}(allow sysctl-read (sysctl-name-prefix \"sysctl.\"))");
        let told = |name: &str| {
            let mut command = Command::new("/usr/bin/sandbox-exec");
            command.args([
                "-p",
                &profile,
                "-D",
                "BUN=/usr/sbin/sysctl",
                "-D",
                "RUN=/usr/lib",
                "/usr/sbin/sysctl",
                "-n",
            ]);
            !command.arg(name).output().unwrap().stdout.is_empty()
        };
        assert!(told("kern.osrelease") && told("hw.ncpu"));
        assert!(!told("kern.hostname") && !told("kern.boottime"));
    }

    /// With the bun of this machine.
    #[test]
    fn a_repositorys_run_gives_and_keeps_no_more_than_its_share() {
        let Ok(bun) = bun() else { return eprintln!("skipped: no bun") };
        let dir = Scratch::dir(&format!("ottospace-config-ts-share-{}", std::process::id()));
        let read = |pins_of: &str| {
            let text = format!(
                "import {{ writeFileSync }} from \"node:fs\";\nimport {{ cityLayer, store }} from \"taloplex\";\ncityLayer(\"Mine\", {{ pins: {pins_of} }});"
            );
            let reach = Reach { data: Some(dir.join("data")), checkout: Checkout::at("/nowhere") };
            pins(&bun, &text, Pins { title: "Mine", repo: ["/nowhere", "app"], action: None }, reach, &|| false)
        };
        // By the pipe itself: `host.ts` has a limit of its own.
        for many in [r#""{},".repeat(100_000)"#, r#""[".repeat(100_000)"#] {
            let gives = format!(
                "() => {{ writeFileSync(3, `{{\"said\":{{\"pins\":[${{{many}}}{{}}]}}}}\\n`); process.exit(0); }}"
            );
            assert_eq!(read(&gives).unwrap_err(), "it gave too much");
        }
        let reach = Reach { data: None, checkout: Checkout::at("/nowhere") };
        let asked = format!(r#"{{"op":"repo_files","a":{}"#, "[".repeat(100_001));
        assert_eq!(allowed(&asked, &reach, &mut 0), Err(Refused::TooBig), "before it is read: it is no JSON");
        assert!(!too_much(&format!(r#"["\"{}\\"]"#, "[".repeat(100_001))), "a text's");
        assert!(too_much(&format!(r#"["\"\\",{}"#, "[".repeat(100_001))), "past a text");
        let keeps = r#"async () => {
  let kept = 0;
  try { for (;; kept++) await store.set("a", kept); } catch (thrown) { return [{ path: "a", title: `${kept} ${thrown.code}` }]; }
}"#;
        assert_eq!(read(keeps).unwrap()[0].title.as_deref(), Some("100 busy"));
    }

    /// With the bun of this machine.
    #[test]
    fn a_repositorys_pin_opens_no_page() {
        let Ok(bun) = bun() else { return eprintln!("skipped: no bun") };
        let text = "import { cityLayer } from \"taloplex\";\ncityLayer(\"Mine\", { pins: () => [{ path: \"a\", url: \"https://a.example\" }] });";
        let reach = Reach { data: None, checkout: Checkout::at("/nowhere") };
        let of = Pins { title: "Mine", repo: ["/nowhere", "app"], action: None };
        let said = pins(&bun, text, of, reach, &|| false);
        assert_eq!(said.unwrap_err(), "a repository's config.ts gives no url for now");
    }

    #[test]
    fn a_repositorys_file_is_no_link_and_not_the_users_own() {
        let dir = Scratch::dir(&format!("ottospace-config-ts-own-{}", std::process::id()));
        for repo in ["app", "linked", "user"] {
            std::fs::create_dir_all(dir.join(repo).join(".ottospace")).unwrap();
        }
        let home = dir.join("user/.ottospace");
        for repo in ["app", "user"] {
            std::fs::write(dir.join(repo).join(".ottospace/config.ts"), "").unwrap();
        }
        std::os::unix::fs::symlink(dir.join("app/.ottospace/config.ts"), dir.join("linked/.ottospace/config.ts"))
            .unwrap();
        std::fs::create_dir(dir.join("led")).unwrap();
        std::os::unix::fs::symlink(dir.join("app/.ottospace"), dir.join("led/.ottospace")).unwrap();
        std::fs::create_dir_all(dir.join("tree/.ottospace")).unwrap();
        for own in [".git", ".ottospace/config.ts"] {
            std::fs::write(dir.join("tree").join(own), "gitdir: /x").unwrap();
        }
        assert_eq!(file(&dir.join("app"), &home), Some(dir.join("app/.ottospace/config.ts")));
        for repo in ["linked", "led", "user", "gone", "tree"] {
            assert_eq!(file(&dir.join(repo), &home), None, "{repo}");
        }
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
