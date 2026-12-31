//! How much usage each runner's account has left (`Effect::ReadUsage`), before a routine picks its model:
//! the user's own `usage_commands` prints it, else the runner's CLI is asked, with no turn
//! (`ottospace_agents::usage_ask`). Off the main thread; told as one `Action::UsageRead`.

use std::process::Command;

use gpui::{Context, Window};
use ottospace_core::runner::RunnerId;
use ottospace_core::{Action, Origin};

use crate::Workspace;

type Asked = (RunnerId, Option<String>, Option<String>);

impl Workspace {
    pub(crate) fn read_usage(&mut self, asked: u64, runners: &[Asked], window: &Window, cx: &mut Context<Self>) {
        let runners = runners.to_vec();
        cx.spawn_in(window, async move |this, cx| {
            let left = cx
                .background_executor()
                .spawn(async move {
                    let asks = runners.into_iter().map(|(runner, command, usage)| {
                        std::thread::spawn(move || {
                            let (left, resets) = left(runner, command.as_deref(), usage.as_deref())?;
                            Some((runner, left, resets))
                        })
                    });
                    let asks: Vec<_> = asks.collect();
                    asks.into_iter().filter_map(|ask| ask.join().ok()?).collect()
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(Action::UsageRead { asked, left }, Origin::System, window, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

/// Percent left of `runner`'s account, its fullest window's, and when one starts again.
fn left(runner: RunnerId, command: Option<&str>, usage: Option<&str>) -> Option<(u8, Option<u64>)> {
    let Some(usage) = usage else {
        let windows = crate::models_read::ask(ottospace_agents::usage_ask(runner), command)?;
        let left = windows.iter().map(|window| 100 - window.used).min()?;
        return Some((left, windows.iter().filter_map(|window| window.resets).min()));
    };
    // A test run never reads the user's profile.
    if std::env::var_os("OTTOSPACE_E2E").is_some() && std::env::var_os("OTTOSPACE_SHELL").is_none() {
        return None;
    }
    let (shell, flags) = crate::terminal::script_shell();
    let mut run = Command::new(shell);
    run.args([flags, usage]);
    Some((crate::models_read::listen(run, &[], said)?, None))
}

/// A line that is `{"left": 72}`: a profile may print others before it.
fn said(line: &str) -> Option<u8> {
    let left = serde_json::from_str::<serde_json::Value>(line.trim()).ok()?.get("left")?.as_f64()?;
    Some(left.clamp(0., 100.) as u8)
}

#[cfg(test)]
mod tests {
    use super::said;

    #[test]
    fn a_usage_command_says_the_percent_left() {
        assert_eq!([said("hello from .zshrc"), said("{\"left\": 72.6}")], [None, Some(72)]);
        assert_eq!(
            [said("{\"left\": 140}"), said("{\"left\": null}"), said("72"), said("")],
            [Some(100), None, None, None]
        );
    }
}
