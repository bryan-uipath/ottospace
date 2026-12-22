//! The models each runner's CLI offers (`Effect::ReadModels`): its structured mode asked once
//! (`ottospace_agents::models_ask`), as the user's shell runs it (`account_switch`), then ended.
//! Off the main thread; told as one `Action::ModelsRead`. In a test run the stand-in
//! `OTTOSPACE_MODELS` answers in the CLI's place, or none is asked.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::runner::RunnerId;
use ottospace_core::{Action, Origin};

use crate::Workspace;

/// How long a CLI has to answer: a cold login shell and `npx`-style start included.
const TIMEOUT: Duration = Duration::from_secs(30);

impl Workspace {
    /// Asks every runner at once; the core hears all of them together.
    pub(crate) fn read_models(
        &mut self,
        asked: u64,
        runners: &[(RunnerId, Option<String>)],
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let runners = runners.to_vec();
        cx.spawn_in(window, async move |this, cx| {
            let models = cx
                .background_executor()
                .spawn(async move {
                    let asks = runners.into_iter().map(|(runner, command)| {
                        std::thread::spawn(move || (runner, read(runner, command.as_deref()).unwrap_or_default()))
                    });
                    let asks: Vec<_> = asks.collect();
                    asks.into_iter().filter_map(|ask| ask.join().ok()).collect()
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(Action::ModelsRead { asked, models }, Origin::System, window, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

/// `runner`'s models, as its CLI lists them, each with its effort levels. `None`: not started, or
/// no answer in time.
fn read(runner: RunnerId, command: Option<&str>) -> Option<Vec<ottospace_core::agents::Found>> {
    let ask = ottospace_agents::models_ask(runner);
    let mut run = if std::env::var_os("OTTOSPACE_E2E").is_some() {
        // Never the user's CLI: the stand-in, given the CLI's arguments.
        let mut stand_in = Command::new(std::env::var_os("OTTOSPACE_MODELS")?);
        stand_in.args(&ask.argv.args);
        stand_in
    } else {
        // As a task's agent starts (`start_native`): the login shell finds it, after the account switch.
        let (script, argv, path) = crate::talk::shell_run(ask.argv.program, &ask.argv.args, command).ok()?;
        let (shell, flags) = crate::terminal::script_shell();
        let mut shell = Command::new(shell);
        shell.args([flags, script, "ottospace-models"]).args(&argv).envs(path);
        if std::env::var_os("ANTHROPIC_API_KEY").is_some_and(|key| key.is_empty()) {
            shell.env_remove("ANTHROPIC_API_KEY");
        }
        shell
    };
    use std::os::unix::process::CommandExt;
    // From an empty folder: no repository's settings load.
    let empty = crate::dictate_card::Fresh::new("ottospace-models").ok()?;
    run.current_dir(&empty.0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // A session of its own, as `Driver::spawn`: no `zsh -i` stops on the terminal ottospace started from.
    // SAFETY: `setsid` is async-signal-safe and touches no memory of ours.
    unsafe {
        run.pre_exec(|| if libc::setsid() == -1 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
    }
    let mut child = run.spawn().ok()?;
    let group = child.id() as libc::pid_t;
    let (mut stdin, stdout) = (child.stdin.take()?, child.stdout.take()?);
    // A stand-in that answers and ends at once: a write it never reads is no failure.
    let _ = ask.lines.iter().try_for_each(|line| writeln!(stdin, "{line}"));
    let (send, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || BufReader::new(stdout).lines().map_while(Result::ok).try_for_each(|l| send.send(l)));
    let started = Instant::now();
    let mut found = None;
    while let Some(left) = TIMEOUT.checked_sub(started.elapsed()) {
        let Ok(line) = lines.recv_timeout(left) else { break };
        if let Some(models) = (ask.read)(&line) {
            found = Some(models);
            break;
        }
    }
    // Answered or not: stdin closed ends it; then its group, whatever stayed (a wrapper's child).
    drop(stdin);
    let ended = Instant::now();
    while !exited(group) && ended.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(50));
    }
    // SAFETY: plain integers. Not reaped yet, so the group its id names is still its own.
    unsafe { libc::killpg(group, libc::SIGKILL) };
    let _ = child.wait();
    found
}

/// Whether `pid`, our child, has exited, leaving it unreaped (`WNOWAIT`).
fn exited(pid: libc::pid_t) -> bool {
    // SAFETY: `info` is a zeroed `siginfo_t` that `waitid` writes into.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let flags = libc::WEXITED | libc::WNOWAIT | libc::WNOHANG;
    let waited = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, flags) };
    // With `WNOHANG`, a child still running leaves `si_pid` 0.
    waited != 0 || unsafe { info.si_pid() } != 0
}
