//! Names ottospace's editor as `$EDITOR` in the shells it starts (`terminal_editor`), after every
//! profile, which would else win. By the environment alone: no file of the user's is changed.
//! zsh: a `ZDOTDIR` of ours whose `.zshenv` puts theirs back. bash: `PROMPT_COMMAND`. fish: a
//! `vendor_conf.d` file found through `XDG_DATA_DIRS`. Any other shell: nothing.

use std::path::Path;

use ottospace_core::terminal::command_line;

const ZSHENV: &str = include_str!("../assets/shell/zshenv");
const FISH: &str = include_str!("../assets/shell/ottospace_terminal_editor.fish");
const BASH: &str = include_str!("../assets/shell/prompt.bash");
/// `PROMPT_COMMAND`'s part: `BASH` once, then only `$?` as it was.
const BASH_HOOK: &str = r#"eval "${OTTOSPACE_PROMPT-(exit $?)}""#;
/// Where fish looks when `XDG_DATA_DIRS` is not set.
const DATA_DIRS: &str = "/usr/local/share:/usr/share";

type Vars = Vec<(&'static str, String)>;

/// What to add to a new terminal's environment. Empty: no folder of ours (a test run that names
/// none), or a shell not known.
pub(crate) fn vars() -> Vars {
    let var = |name: &str| std::env::var(name).ok();
    let shell = var("OTTOSPACE_SHELL").or_else(|| var("SHELL")).unwrap_or_default();
    // Whole: a terminal starts in another folder than ottospace's.
    let dir = crate::config::get().home.as_ref().and_then(|home| std::path::absolute(home.join("shell")).ok());
    let program = std::env::current_exe().ok().and_then(|program| program.into_os_string().into_string().ok());
    let (Some(dir), Some(program)) = (dir, program) else { return Vec::new() };
    let editor = command_line(&[program, "edit".into(), "--wait".into()]);
    vars_for(&shell, &editor, &dir, &var).unwrap_or_default()
}

/// `shell`'s variables, its file written in `dir`. None: not a shell we set up, or no file.
fn vars_for(shell: &str, editor: &str, dir: &Path, var: &dyn Fn(&str) -> Option<String>) -> Option<Vars> {
    let mut vars = vec![("OTTOSPACE_EDITOR", editor.to_string())];
    match shell.rsplit('/').next()? {
        "zsh" => {
            keep(&dir.join("zsh"), ".zshenv", ZSHENV)?;
            vars.extend(var("ZDOTDIR").map(|own| ("OTTOSPACE_ZDOTDIR", own)));
            vars.push(("ZDOTDIR", dir.join("zsh").to_str()?.to_string()));
        }
        "bash" => {
            let own = var("PROMPT_COMMAND").filter(|own| !own.is_empty());
            // Exported only by us: not left to the shells started in this one.
            vars.push(("OTTOSPACE_HOOK_ONLY", if own.is_none() { "1".into() } else { String::new() }));
            let own = own.map(|own| format!("; {own}")).unwrap_or_default();
            vars.push(("PROMPT_COMMAND", format!("{BASH_HOOK}{own}")));
            vars.extend([("OTTOSPACE_HOOK", BASH_HOOK.to_string()), ("OTTOSPACE_PROMPT", BASH.to_string())]);
        }
        "fish" => {
            keep(&dir.join("fish/vendor_conf.d"), "ottospace_terminal_editor.fish", FISH)?;
            let own = var("XDG_DATA_DIRS").filter(|own| !own.is_empty());
            let dirs = format!("{}:{}", dir.to_str()?, own.as_deref().unwrap_or(DATA_DIRS));
            vars.extend(own.map(|own| ("OTTOSPACE_XDG_DATA_DIRS", own)));
            vars.push(("XDG_DATA_DIRS", dirs));
        }
        _ => return None,
    }
    Some(vars)
}

/// `text` in `dir`'s file `name`, written only if it is not there as it is.
fn keep(dir: &Path, name: &str, text: &str) -> Option<()> {
    if std::fs::read_to_string(dir.join(name)).is_ok_and(|was| was == text) {
        return Some(());
    }
    crate::config::write_private(dir, name, text.as_bytes()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::io::Write;
    use std::process::{Command, Stdio};

    const EDITOR: &str = "/made up/ottospace edit --wait";

    /// What `shell`, interactive in a made-up home of `files`, says of `ask` at its second prompt.
    fn said(shell: &str, files: &[(&str, &str)], env: &[(&str, &str)], ask: &str) -> String {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let home = Scratch::dir(&format!("shell-setup-{}-{n}", std::process::id()));
        for (file, text) in files {
            let file = home.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let fill = |value: &str| value.replace("{HOME}", home.to_str().unwrap());
        let env: Vec<(&str, String)> = env.iter().map(|(name, value)| (*name, fill(value))).collect();
        let var = |name: &str| env.iter().find(|(n, _)| *n == name).map(|(_, value)| value.clone());
        let vars = vars_for(shell, EDITOR, &home.join("ours"), &var).unwrap();
        let mut run = Command::new(shell);
        run.args(["-l", "-i"]).env_clear().env("HOME", &*home).env("PATH", "/usr/bin:/bin").env("TERM", "dumb");
        run.envs(env.iter().map(|(name, value)| (*name, value))).envs(vars);
        run.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut run = run.spawn().unwrap();
        write!(run.stdin.take().unwrap(), "true\n{ask}\nexit\n").unwrap();
        let out = String::from_utf8_lossy(&run.wait_with_output().unwrap().stdout).into_owned();
        let at = out.rfind("<<").unwrap_or_else(|| panic!("{shell} said {out:?}"));
        out[at + 2..].split(">>").next().unwrap().replace(home.to_str().unwrap(), "{HOME}")
    }

    const ASK: &str = r#"echo "<<$EDITOR|$VISUAL|$OTTOSPACE_USER_EDITOR|$OTTOSPACE_EDITOR|$ZDOTDIR|$MARK>>""#;

    #[test]
    fn zsh_names_ours_after_the_profile_and_keeps_the_users() {
        let ours = format!("{EDITOR}|{EDITOR}|");
        let zshrc = (".zshrc", "export EDITOR=vim\nMARK=${MARK}rc\n");
        let zshenv = (".zshenv", "MARK=env\n");
        assert_eq!(said("/bin/zsh", &[zshrc, zshenv], &[], ASK), format!("{ours}vim|||envrc"));
        // Their own ZDOTDIR, from the environment or their .zshenv.
        let moved = ("dots/.zshrc", "export VISUAL='code -w'\nMARK=dots\n");
        let dots = [("ZDOTDIR", "{HOME}/dots")];
        assert_eq!(said("/bin/zsh", &[moved], &dots, ASK), format!("{ours}code -w||{{HOME}}/dots|dots"));
        let sets = (".zshenv", "export ZDOTDIR=$HOME/dots\n");
        assert_eq!(said("/bin/zsh", &[moved, sets], &[], ASK), format!("{ours}code -w||{{HOME}}/dots|dots"));
        // Nothing of ours is left behind.
        let left = r#"echo "<<$precmd_functions|$+functions[_ottospace_editor]>>""#;
        assert_eq!(said("/bin/zsh", &[zshrc], &[("MARK", "x")], left), "|0");
    }

    #[test]
    fn one_set_by_hand_stays() {
        let by_hand = "export EDITOR='ottospace edit --wait' OTTOSPACE_USER_EDITOR=nano\n";
        for (shell, file) in [("/bin/zsh", ".zshrc"), ("/bin/bash", ".bash_profile")] {
            assert_eq!(said(shell, &[(file, by_hand)], &[], ASK), "ottospace edit --wait||nano|||");
        }
    }

    #[test]
    fn bash_names_ours_after_the_profile_and_runs_the_users_prompt_command() {
        let ours = format!("{EDITOR}|{EDITOR}|");
        let profile = (".bash_profile", "export EDITOR=vim\nPROMPT_COMMAND=\"MARK=rc; $PROMPT_COMMAND\"\n");
        assert_eq!(said("/bin/bash", &[profile], &[], ASK), format!("{ours}vim|||rc"));
        assert_eq!(said("/bin/bash", &[], &[("PROMPT_COMMAND", "MARK=theirs")], ASK), format!("{ours}|||theirs"));
    }

    /// Where fish is installed, or `OTTOSPACE_TEST_FISH` names one.
    #[test]
    fn fish_names_ours_after_its_config() {
        let named = std::env::var("OTTOSPACE_TEST_FISH").ok();
        let known = ["/opt/homebrew/bin/fish", "/usr/local/bin/fish"].map(String::from);
        let Some(fish) = named.into_iter().chain(known).find(|fish| Path::new(fish).exists()) else { return };
        // It draws no prompt without a terminal: said by hand.
        let ask = format!("emit fish_prompt; {ASK}");
        let config = (".config/fish/config.fish", "set -gx EDITOR vim\nset -g MARK rc\n");
        assert_eq!(said(&fish, &[config], &[], &ask), format!("{EDITOR}|{EDITOR}|vim|||rc"));
        let dirs = r#"echo "<<$XDG_DATA_DIRS|$OTTOSPACE_XDG_DATA_DIRS>>""#;
        assert_eq!(said(&fish, &[config], &[], dirs), "|");
        assert_eq!(said(&fish, &[config], &[("XDG_DATA_DIRS", "/a:/b")], dirs), "/a:/b|");
    }

    /// What the user's prompt command reads and is: `$?`, no unset variable, theirs alone once ours ran.
    #[test]
    fn bash_leaves_the_users_prompt_command_as_it_was() {
        let ask =
            "false\necho \"<<$SEEN|$PROMPT_COMMAND|$(env | grep -c ^PROMPT_COMMAND)|$(env | grep -c OTTOSPACE_)>>\"";
        for (profile, env, left) in [
            ("set -u\nPROMPT_COMMAND=\"$PROMPT_COMMAND; SEEN=\\$?\"\n", None, "1|SEEN=$?|0|0"),
            ("set -u\n", Some(("PROMPT_COMMAND", "SEEN=$?")), "1|SEEN=$?|1|0"),
            ("set -u\n", None, "|0|0"),
        ] {
            let env: Vec<_> = env.into_iter().collect();
            let profile = format!("SEEN=\n{profile}");
            assert!(said("/bin/bash", &[(".bash_profile", &profile)], &env, ask).ends_with(left), "{profile}");
        }
        // Not first: it stays, doing nothing but keep `$?`.
        let profile = (".bash_profile", "PROMPT_COMMAND=\"true; $PROMPT_COMMAND; SEEN=\\$?; false\"\n");
        assert_eq!(said("/bin/bash", &[profile], &[], "false\necho \"<<$SEEN>>\""), "0");
    }

    #[test]
    fn a_shell_not_known_gets_nothing() {
        assert_eq!(vars_for("/bin/sh", EDITOR, Path::new("/nowhere"), &|_| None), None);
    }
}
