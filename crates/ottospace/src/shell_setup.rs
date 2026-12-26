//! Names ottospace's editor as `$EDITOR` in the shells it starts (`terminal_editor`), after every
//! profile, which would else win. By the environment alone: no file of the user's is changed.
//! zsh: a `ZDOTDIR` of ours whose `.zshenv` puts theirs back. bash: `PROMPT_COMMAND`. fish: a
//! `vendor_conf.d` file found through `XDG_DATA_DIRS`. Any other shell: nothing.

use std::path::Path;

const ZSHENV: &str = include_str!("../assets/shell/zshenv");
const FISH: &str = include_str!("../assets/shell/ottospace.fish");
const BASH: &str = include_str!("../assets/shell/bash_prompt");
/// Where fish looks when `XDG_DATA_DIRS` is not set.
const DATA_DIRS: &str = "/usr/local/share:/usr/share";

type Vars = Vec<(&'static str, String)>;

/// What to add to a new terminal's environment. Empty: no folder of ours (a test run that names
/// none), or a shell not known.
pub(crate) fn vars() -> Vars {
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let shell = var("OTTOSPACE_SHELL").or_else(|| var("SHELL")).unwrap_or_default();
    let (Some(home), Ok(program)) = (crate::config::get().home.as_deref(), std::env::current_exe()) else {
        return Vec::new();
    };
    let Some(program) = program.to_str() else { return Vec::new() };
    vars_for(&shell, &command(program), &home.join("shell"), &var).unwrap_or_default()
}

/// `$EDITOR`'s command: programs run it through a shell, so a path with a space is quoted.
fn command(program: &str) -> String {
    let plain = program.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c));
    let program = if plain { program.to_string() } else { format!("'{}'", program.replace('\'', r"'\''")) };
    format!("{program} edit --wait")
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
            let own = var("PROMPT_COMMAND").map(|own| format!("; {own}")).unwrap_or_default();
            vars.push(("PROMPT_COMMAND", format!("{}{own}", BASH.trim_end())));
        }
        "fish" => {
            keep(&dir.join("fish/vendor_conf.d"), "ottospace.fish", FISH)?;
            let own = var("XDG_DATA_DIRS");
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

/// At start, before any thread: an ottospace started from its own terminal takes the user's editor
/// back, so what it runs as the user's own is never this command.
pub(crate) fn restore() {
    let ours = |name: &str| std::env::var(name).is_ok_and(|value| value.ends_with(" edit --wait"));
    let own = std::env::var("OTTOSPACE_USER_EDITOR").ok();
    for name in ["EDITOR", "VISUAL"].into_iter().filter(|name| ours(name)) {
        // SAFETY: no thread has started yet.
        match &own {
            Some(own) => unsafe { std::env::set_var(name, own) },
            None => unsafe { std::env::remove_var(name) },
        }
    }
    // SAFETY: as above.
    unsafe { std::env::remove_var("OTTOSPACE_USER_EDITOR") };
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

    #[test]
    fn a_shell_not_known_gets_nothing_and_a_path_with_a_space_is_quoted() {
        let dir = Scratch::dir("shell-setup-none");
        assert_eq!(vars_for("/bin/sh", EDITOR, &dir, &|_| None), None);
        assert_eq!(command("/a/ottospace"), "/a/ottospace edit --wait");
        assert_eq!(command("/a b/it's"), r"'/a b/it'\''s' edit --wait");
    }
}
