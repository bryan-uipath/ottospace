//! `ottospace edit --wait <file>` as `$EDITOR` (`terminal_editor`): the command, which waits, and
//! the shell's half of `model::program_edit`: who asks, the answer, and the foot over the file.
//! Where ottospace cannot edit it (over SSH, in tmux, not text), the user's own editor runs instead.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::sync::mpsc::Sender;

use gpui::{Context, Window, div, prelude::*, px};
use ottospace_core::model::program_edit::{End, Step};
use ottospace_core::{Action, Origin, theme};

use crate::look::rgb;
use crate::{Mark, PaneId, Workspace, control};

/// The user's own editor, where `$EDITOR` is this command.
const OWN_VAR: &str = "OTTOSPACE_USER_EDITOR";
/// Set for the user's own editor: one that is this command again goes to `vi`, never round.
const FALLBACK_VAR: &str = "OTTOSPACE_EDIT_FALLBACK";

/// `ottospace edit --wait <file>`: 0 once the user is done, 1 if they cancelled or ottospace went.
pub fn main(args: &[String]) -> ! {
    let files = match args.split_first() {
        Some((flag, files)) if flag == "--wait" && !files.is_empty() => files,
        _ => {
            eprintln!("usage: ottospace edit --wait <file>");
            std::process::exit(2);
        }
    };
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let Some((pane, path)) = asks(files, &var) else { own(files, &var) };
    let Ok(mut stream) = UnixStream::connect(control::path()) else { own(files, &var) };
    let request = serde_json::json!({ "cmd": "edit_wait", "pane": pane, "path": path });
    let mut reply = String::new();
    let read = writeln!(stream, "{request}").and_then(|()| BufReader::new(stream).read_line(&mut reply));
    let reply = read.ok().and_then(|_| serde_json::from_str::<serde_json::Value>(&reply).ok()).unwrap_or_default();
    if reply["own"] == true {
        own(files, &var);
    }
    if reply["ok"] == true {
        std::process::exit(0);
    }
    // Text not saved is in ottospace still, or kept in `~/.ottospace/unsaved`.
    eprintln!("ottospace edit: {}", reply["error"].as_str().unwrap_or("Taloplex went away before you were done"));
    std::process::exit(1);
}

/// The pane to ask from and the file's real path (no `..` or link: a rename knows it by that); none where ottospace is not to be asked: in tmux
/// or over SSH (the pane is another's, or this Mac is not the one looked at), and for several files
/// or a flag (`+12`).
fn asks(files: &[String], var: &dyn Fn(&str) -> Option<String>) -> Option<(PaneId, String)> {
    let [file] = files else { return None };
    let elsewhere = ["TMUX", "STY", "SSH_CONNECTION", "SSH_TTY", FALLBACK_VAR].iter().any(|name| var(name).is_some());
    if elsewhere || file.starts_with(['+', '-']) {
        return None;
    }
    let path = std::path::absolute(file).ok()?.into_os_string().into_string().ok()?;
    Some((var("OTTOSPACE_PANE")?.parse().ok()?, crate::viewer::real_path(&path)))
}

/// The user's own editor in this terminal, in this process's place: split by the shell, as git does.
fn own(files: &[String], var: &dyn Fn(&str) -> Option<String>) -> ! {
    let editor = own_editor(var);
    let err = std::process::Command::new("/bin/sh")
        .args(["-c", &format!("{editor} \"$@\""), "ottospace-editor"])
        .args(files)
        .env(FALLBACK_VAR, "1")
        .exec();
    eprintln!("ottospace edit: {editor}: {err}");
    std::process::exit(1);
}

fn own_editor(var: &dyn Fn(&str) -> Option<String>) -> String {
    var(OWN_VAR).filter(|_| var(FALLBACK_VAR).is_none()).unwrap_or_else(|| "vi".into())
}

/// A program waiting: its ticket, where its answer goes, and its connection.
pub(crate) struct Waiting {
    ticket: u64,
    reply: Sender<String>,
    client: UnixStream,
}

fn answer(end: End) -> String {
    match end {
        End::Done => serde_json::json!({ "ok": true }).to_string(),
        End::Cancelled => control::error("cancelled"),
        // The command then runs `own`.
        End::Own => {
            serde_json::json!({ "ok": false, "own": true, "error": "Taloplex does not edit this here" }).to_string()
        }
    }
}

/// The client closed its end: ⌃C, or its terminal is gone.
pub(crate) fn hung_up(client: &UnixStream) -> bool {
    let mut fd = libc::pollfd { fd: client.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one live fd, checked without blocking the UI.
    unsafe { libc::poll(&mut fd, 1, 0) > 0 && fd.revents & (libc::POLLHUP | libc::POLLERR) != 0 }
}

impl Workspace {
    /// `edit_wait`: `path` for the program in front of terminal `pane`, answered when the user is done.
    pub(crate) fn edit_wait(
        &mut self,
        pane: PaneId,
        path: String,
        reply: Sender<String>,
        client: Option<UnixStream>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = client else { return };
        // The system says who asks, never the request: only what runs in front of that terminal,
        // so no job in the background and no agent's child opens a pane.
        let program = self.terminals.get(&pane).and_then(|terminal| {
            let group = ottospace_mac::process::peer(&client).and_then(ottospace_mac::process::group)?;
            (terminal.front_pid() == Some(group)).then(|| ottospace_mac::process::name(group)).flatten()
        });
        if crate::viewer::open_refusal(&path).is_some() {
            return drop(reply.send(answer(End::Own)));
        }
        self.program_tickets += 1;
        let ticket = self.program_tickets;
        let wait = Step::Ask { ticket, terminal: pane, path, program };
        self.dispatch(Action::ProgramEdit { wait }, Origin::Socket, window, cx);
        // Not taken: the flag is off, or it is not the program in front.
        if !self.model.program_waits(ticket) {
            return drop(reply.send(answer(End::Own)));
        }
        self.program_waits.push(Waiting { ticket, reply, client });
        cx.notify();
    }

    /// `Effect::ProgramEdited`: the program goes on.
    pub(crate) fn program_edited(&mut self, ticket: u64, end: End) {
        if let Some(at) = self.program_waits.iter().position(|wait| wait.ticket == ticket) {
            let _ = self.program_waits.remove(at).reply.send(answer(end));
        }
    }

    /// Each tick: a program that went away waits no more.
    pub(crate) fn sync_program_waits(&mut self, window: &Window, cx: &mut Context<Self>) {
        let gone: Vec<u64> = self.program_waits.iter().filter(|w| hung_up(&w.client)).map(|w| w.ticket).collect();
        for ticket in gone {
            self.program_waits.retain(|wait| wait.ticket != ticket);
            self.dispatch(Action::ProgramEdit { wait: Step::Gone { ticket } }, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// Over the foot of a file a program waits for: who waits, Cancel and Done.
    pub(crate) fn program_foot(&self, id: PaneId, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let wait = self.model.program_edit(id)?;
        let button = |label: &'static str, step: Step, at: u8, primary: bool| {
            crate::viewer::tray_button(label, primary, &self.marks, Mark::ProgramEdit(id, at)).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.dispatch(Action::ProgramEdit { wait: step.clone() }, this.input, window, cx);
                    cx.notify();
                },
            ))
        };
        let said = format!("{} waits for this file", wait.program);
        Some(
            div()
                .absolute()
                .left_2()
                .right_2()
                .bottom_2()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(rgb(theme::RAISED))
                .border_1()
                .border_color(rgb(theme::BORDER))
                .text_xs()
                .child(div().flex_1().min_w_0().text_color(rgb(theme::TEXT)).child(crate::cut_text(said)))
                .child(button("Cancel", Step::Cancel { pane: id }, 1, false))
                .child(button("Done  ⌘↵", Step::Done { pane: id }, 0, true))
                .min_h(px(28.)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn vars<'a>(set: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        |name| set.iter().find(|(n, _)| *n == name).map(|(_, value)| value.to_string())
    }

    fn files(files: &[&str]) -> Vec<String> {
        files.iter().map(|file| file.to_string()).collect()
    }

    #[test]
    fn it_asks_from_its_pane_and_nowhere_else() {
        let here = [("OTTOSPACE_PANE", "3")];
        assert_eq!(asks(&files(&["/w/a.txt"]), &vars(&here)), Some((3, "/w/a.txt".into())));
        let (_, path) = asks(&files(&["a.txt"]), &vars(&here)).unwrap();
        assert!(path.starts_with('/') && path.ends_with("/a.txt"));
        let real = std::fs::canonicalize("Cargo.toml").unwrap();
        let (_, path) = asks(&files(&["src/../Cargo.toml"]), &vars(&here)).unwrap();
        assert_eq!(Path::new(&path), real);
        assert_eq!(asks(&files(&["/w/a.txt"]), &vars(&[])), None);
        for elsewhere in ["TMUX", "STY", "SSH_CONNECTION", "SSH_TTY", FALLBACK_VAR] {
            assert_eq!(asks(&files(&["/w/a.txt"]), &vars(&[here[0], (elsewhere, "1")])), None, "{elsewhere}");
        }
        for odd in [&["/w/a", "/w/b"][..], &["+12", "/w/a"], &["+12"]] {
            assert_eq!(asks(&files(odd), &vars(&here)), None, "{odd:?}");
        }
    }

    #[test]
    fn the_fallback_is_the_users_editor_and_never_goes_round() {
        assert_eq!(own_editor(&vars(&[(OWN_VAR, "code -w")])), "code -w");
        assert_eq!(own_editor(&vars(&[])), "vi");
        assert_eq!(own_editor(&vars(&[(OWN_VAR, "ottospace edit --wait"), (FALLBACK_VAR, "1")])), "vi");
    }
}
