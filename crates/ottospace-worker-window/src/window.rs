//! The window: one view, refreshed from the worker twice a second.

use std::io::{BufRead, BufReader};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use gpui::{
    App, Application, Bounds, Context, Div, FocusHandle, KeyDownEvent, PathPromptOptions, SharedString, Stateful,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use ottospace_core::runner::RunnerId;
use ottospace_core::workers::{Access, HOME_ALIAS};
use ottospace_link::pairing::WINDOW_MS;
use ottospace_worker_core::control::{Req, State};
use ottospace_worker_core::policy::{Folder, Policy, RAISES, SHELL_BY_MAIN, Shell, alias_for, folds};

use crate::window::client::Asked;
use crate::window::look::Kind;
use crate::window::pairing::Pairing;

mod awake;
mod city;
/// The worker's own: its home and socket, never a copy that drifts.
#[path = "../../ottospace-worker/src/client.rs"]
mod client;
mod cover;
mod curtain;
mod dash;
mod look;
mod pairing;
mod repos;

/// The worker's home, as it finds it.
fn home() -> PathBuf {
    client::home_dir().unwrap_or_default()
}

/// The running worker's reply. Blocking: off the window's thread (`Panel::act`).
fn ask(req: &Req) -> Asked {
    client::ask(&home(), req)
}

/// `ottospace-worker` beside this binary; never one found on `PATH`, which another could plant.
fn worker() -> std::io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(format!("ottospace-worker{}", std::env::consts::EXE_SUFFIX)))
}

/// `ottospace-worker <args>`, its output (Windows: no console window, `CREATE_NO_WINDOW`).
fn login_command(args: &[&str]) -> std::io::Result<std::process::Output> {
    let mut command = Command::new(worker()?);
    command.args(args).stdin(Stdio::null());
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    command.output()
}

const LIMITS: [u64; 4] = [15 * 60_000, 60 * 60_000, 4 * 60 * 60_000, 8 * 60 * 60_000];

/// The Mac's listener's port (`workers.port`'s default): an address typed without one gets it.
const MAC_PORT: u16 = 7879;

/// `host:port` as typed, or `host` with the Mac's port: `192.168.1.20` → `192.168.1.20:7879`.
fn with_port(addr: &str) -> String {
    // A bare IPv6 address, `::` ending one included: bracketed, the Mac's port added.
    if let Ok(ip) = addr.trim().parse::<std::net::Ipv6Addr>() {
        return format!("[{ip}]:{MAC_PORT}");
    }
    let addr = addr.trim().trim_end_matches(':');
    let bracketed = addr.starts_with('[');
    let has_port = match addr.rsplit_once(':') {
        Some((host, port)) => {
            !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) && (!bracketed || host.ends_with(']'))
        }
        None => false,
    };
    match (has_port, addr.matches(':').count() > 1 && !bracketed) {
        (true, false) => addr.to_string(),
        // A bare IPv6 address: its colons are not a port.
        (_, true) => format!("[{addr}]:{MAC_PORT}"),
        (false, false) => format!("{addr}:{MAC_PORT}"),
    }
}

/// The policy with the Mac's approval of commands off, saved with no worker running: Allow with
/// the box unchecked at a first pairing. Through `ottospace-worker policy`, which checks it.
fn narrow_offline() -> Result<(), String> {
    let out = login_command(&["policy"]).map_err(|e| format!("ottospace-worker: {e}"))?;
    let mut policy: Policy = serde_json::from_slice(&out.stdout).map_err(|e| format!("the policy: {e}"))?;
    policy.main_approves_shell = false;
    let file = home().join("worker-window-policy.json");
    let text = serde_json::to_string(&policy).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(home()).and_then(|_| std::fs::write(&file, text)).map_err(|e| e.to_string())?;
    let saved = login_command(&["policy", &file.to_string_lossy()]);
    let _ = std::fs::remove_file(&file);
    match saved {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
        Err(e) => Err(format!("ottospace-worker: {e}")),
    }
}

/// The levels `runner` may be given here.
fn levels(runner: RunnerId) -> Vec<Access> {
    let auto = runner.spec().confined.is_some_and(|c| c.has_auto());
    Access::ALL.into_iter().filter(|a| *a != Access::Auto || auto).collect()
}

/// Whether `runner` has a row: found here, or given a level though not found now, which must stay seen to be taken back.
fn has_row(runner: RunnerId, found: &[String], policies: [&Policy; 2]) -> bool {
    found.iter().any(|n| n == runner.name()) || policies.iter().any(|p| p.level(runner.name()) != Access::Ask)
}

/// `runner` at `level` in `policy`. The home folder's path is the worker's to fill in (`control::checked`).
fn give(policy: &mut Policy, runner: RunnerId, level: Access) {
    let home = Folder { alias: HOME_ALIAS.into(), path: String::new(), write: true, bypass: false };
    policy.set_level(runner.name(), level, home);
}

/// The last Mac address paired with (or tried), kept beside the worker's own files.
fn last_mac() -> PathBuf {
    home().join("worker-window-last-mac")
}

/// An address pasted or read back: `192.0.2.10:7879` from `http://192.0.2.10:7879/` or with spaces.
fn pasted(text: &str) -> String {
    let text = text.trim();
    let text = text.split_once("://").map_or(text, |(_, rest)| rest);
    text.trim_end_matches('/').chars().filter(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(*c)).collect()
}

/// Whether a main is paired, as `ottospace-worker status` says with no worker running (its
/// `main …` lines); running, its state says.
fn read_paired() -> bool {
    let out = login_command(&["status"]);
    let text = out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    text.is_none_or(|t| !t.starts_with("not running") || t.lines().any(|l| l.starts_with("main ")))
}

struct Panel {
    /// The worker's, as last read; `None`: not running.
    state: Option<State>,
    /// The policy being edited, until saved or discarded.
    draft: Option<Policy>,
    /// What the last action said.
    said: Option<(bool, String)>,
    /// The main's address for a pairing, as typed.
    addr: String,
    focus: FocusHandle,
    pairing: Option<Pairing>,
    /// A worker this window started: reaped, and its early exit told.
    started: Option<Child>,
    /// Start at login, as chosen: `on`, `off`, or `unset` (offered checked: `login_box`).
    login: String,
    login_box: bool,
    /// A main was paired when this window opened, or a pairing here succeeded since.
    paired: bool,
    /// The pairing whose success was acted on (the worker started): once each.
    started_for: Option<u64>,
    /// The pairing's disclosure open: everything the PC allows.
    details: bool,
    /// Paired already, the address screen asked for (Pair with another Mac…, Add address…).
    adding: bool,
    /// The address asked for is one more of this paired Mac's: its key (`fp:…`) and name.
    adding_to: Option<(String, String)>,
}

impl Panel {
    /// The worker's state, as `ask` read it off the window's thread.
    fn shown(&mut self, asked: Asked) {
        match asked {
            Asked::Reply(r) => self.state = r.state.map(|s| *s),
            Asked::NotRunning => self.state = None,
            Asked::NoAnswer => self.said = Some((false, "the worker did not answer; still trying".into())),
        }
        if let Some(p) = &mut self.pairing {
            p.drain();
        }
        // Paired: the worker started (and start at login set, checked by default), so the folders
        // can be granted and the Mac's tasks run.
        let done = self.pairing.as_ref().filter(|p| p.outcome.as_ref().is_some_and(|(ok, _)| *ok)).map(|p| p.id);
        if let Some(id) = done.filter(|id| self.started_for != Some(*id)) {
            (self.started_for, self.paired) = (Some(id), true);
            // Start at login as the box shows: checked unless unchecked, the worker running or not.
            if self.login == "unset" {
                self.set_login(self.login_box);
            }
            if self.state.is_none() {
                self.start_worker();
            }
        }
        // A worker started here that exited: why, from its log.
        if let Some(code) = self.started.as_mut().and_then(|c| c.try_wait().ok().flatten()) {
            self.started = None;
            let log = std::fs::read_to_string(home().join("worker.log")).unwrap_or_default();
            let last = log.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no log").to_string();
            self.said = Some((false, format!("the worker exited ({code}): {last}")));
        }
    }

    /// `req` to the worker off the window's thread; `then` with whether it was done.
    fn act(&mut self, req: Req, cx: &mut Context<Self>, then: impl FnOnce(&mut Panel, bool) + 'static) {
        self.said = Some((true, "…".into()));
        cx.spawn(async move |this, cx| {
            let asked = cx.background_executor().spawn(async move { ask(&req) }).await;
            let _ = this.update(cx, |this: &mut Panel, cx| {
                let (ok, text) = match asked {
                    Asked::Reply(r) => (r.ok, r.text),
                    Asked::NotRunning => (false, "the worker is not running".into()),
                    Asked::NoAnswer => (false, "the worker did not answer in time; it may still be doing it".into()),
                };
                then(this, ok);
                this.said = Some((ok, text));
                cx.notify();
            });
        })
        .detach();
    }

    /// The choice, as `ottospace-worker start-at-login` says it: `on`, `off` or `unset`.
    fn read_login() -> String {
        let out = login_command(&["start-at-login"]);
        let said =
            out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        said.filter(|s| matches!(s.as_str(), "on" | "off")).unwrap_or_else(|| "unset".into())
    }

    /// Start at login on or off (a LaunchAgent; Windows: a Run value), by the worker. Whether it
    /// was set.
    fn set_login(&mut self, on: bool) -> bool {
        let arg = if on { "on" } else { "off" };
        let out = login_command(&["start-at-login", arg]);
        let said = match out {
            Ok(o) if o.status.success() => (true, format!("start at login: {arg}")),
            Ok(o) => (false, String::from_utf8_lossy(&o.stderr).trim().to_string()),
            Err(e) => (false, format!("ottospace-worker: {e}")),
        };
        let ok = said.0;
        self.said = Some(said);
        self.login = Self::read_login();
        ok
    }

    /// The box: checked while on, or while not chosen yet and left checked.
    fn login_checked(&self) -> bool {
        self.login == "on" || (self.login == "unset" && self.login_box)
    }

    fn click_login(&mut self) {
        match self.login.as_str() {
            // Not chosen yet, the worker not started: chosen at Start.
            "unset" if self.state.is_none() => self.login_box = !self.login_box,
            _ => {
                self.set_login(!self.login_checked());
            }
        }
    }

    /// Allow at pairing. The box unchecked: the policy loses `main_approves_shell` first, then
    /// Allow is sent; refused, nothing is allowed.
    /// The save is checked against the revision shown, and its answer goes to the pairing it was
    /// for alone: never one started after a Cancel.
    fn allow(&mut self, cx: &mut Context<Self>) {
        let Some(pairing) = &mut self.pairing else { return };
        if pairing.shell_by_main {
            return pairing.answer(true);
        }
        // No worker running (a first pairing): the policy narrowed on disk, as `policy <file>` does.
        let Some(policy) = self.state.as_ref().map(|s| s.policy.clone()) else {
            match narrow_offline() {
                Ok(()) => pairing.answer(true),
                Err(e) => self.said = Some((false, e)),
            }
            return;
        };
        let id = pairing.id;
        let base = Some(policy.rev);
        let narrowed = Policy { main_approves_shell: false, ..policy };
        self.act(Req::Policy { policy: Some(Box::new(narrowed)), base }, cx, move |this, ok| {
            if let Some(p) = this.pairing.as_mut().filter(|p| ok && p.id == id) {
                p.answer(true);
            }
        });
    }

    fn start_worker(&mut self) {
        // One at a time: a second would find the first holding the home.
        if self.started.is_some() {
            return;
        }
        // A failed start-at-login stays said.
        let failed = self.login == "unset" && !self.set_login(self.login_box);
        let spawned = worker().and_then(|w| Self::spawn_worker(&w));
        match spawned {
            Ok(child) => {
                self.started = Some(child);
                if !failed {
                    self.said = Some((true, "starting the worker…".into()));
                }
            }
            Err(e) => self.said = Some((false, format!("ottospace-worker: {e}"))),
        }
    }

    fn spawn_worker(worker: &Path) -> std::io::Result<Child> {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(home().join("worker.log"));
        let mut command = Command::new(worker);
        command.arg("run").stdin(Stdio::null());
        if let Ok(log) = log {
            command.stdout(log.try_clone().map_or(Stdio::null(), Stdio::from)).stderr(Stdio::from(log));
        }
        // Its own group: it outlives this window. Windows: and no console window
        // (`CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW`).
        #[cfg(unix)]
        command.process_group(0);
        #[cfg(windows)]
        command.creation_flags(0x0000_0200 | 0x0800_0000);
        command.spawn()
    }

    fn policy(&self) -> Option<&Policy> {
        self.draft.as_ref().or(self.state.as_ref().map(|s| &s.policy))
    }

    /// The draft, made from the worker's policy on the first edit.
    fn edit(&mut self, change: impl FnOnce(&mut Policy)) {
        if self.draft.is_none() {
            self.draft = self.state.as_ref().map(|s| s.policy.clone());
        }
        if let Some(d) = &mut self.draft {
            change(d);
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.draft.clone() else { return };
        if self.pairing_holds_policy() {
            return;
        }
        if self.state.as_ref().is_some_and(|s| s.policy == d) {
            self.draft = None;
            return;
        }
        // Based on its revision: refused if the policy changed meanwhile, never undone.
        let base = Some(d.rev);
        let sent = d.clone();
        self.act(Req::Policy { policy: Some(Box::new(d)), base }, cx, move |this, ok| {
            // Only what was sent: an edit made meanwhile stays.
            if ok && this.draft.as_ref() == Some(&sent) {
                this.draft = None;
            }
        });
    }

    /// The pairing screen showed the policy as it was: a main must not pair under another, so no
    /// save while one is open (said why).
    fn pairing_holds_policy(&mut self) -> bool {
        let open = self.pairing.as_ref().is_some_and(Pairing::open);
        if open {
            self.said = Some((false, "finish or cancel the pairing first".into()));
        }
        open
    }

    /// Setup's first folder or a level, saved as picked: refused, it goes (never sent again with the next).
    fn save_now(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.draft.clone() else { return };
        if self.pairing_holds_policy() {
            return;
        }
        self.act(Req::Policy { policy: Some(Box::new(d.clone())), base: Some(d.rev) }, cx, move |this, ok| {
            // As the worker has it now: a second pick before the next read is made from this one.
            if let Some(state) = this.state.as_mut().filter(|s| ok && s.policy.rev == d.rev) {
                state.policy = Policy { rev: d.rev + 1, ..d.clone() };
            }
            if this.draft.as_ref() == Some(&d) {
                this.draft = None;
            }
        });
    }

    /// No main paired: the window opens to pairing.
    fn fresh(&self) -> bool {
        self.state.as_ref().map_or(!self.paired, |s| s.mains.is_empty())
    }

    /// `save`: saved at once (the first folder, from its prompt), else a draft to Save.
    fn add_folder(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Grant".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let _ = this.update(cx, |this, cx| {
                for path in paths {
                    this.edit(|p| {
                        let alias = alias_for(&path, &p.folders);
                        let path = path.to_string_lossy().into_owned();
                        // Read and write: a read-only folder needs the shell off (Windows: not offered).
                        p.folders.push(Folder { alias, path, write: true, bypass: false });
                    });
                }
                if save {
                    this.save_now(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The address screen's own act: one more address of a paired Mac, else a pairing.
    fn go(&mut self, cx: &mut Context<Self>) {
        match self.adding_to.clone() {
            Some((main, _)) if !self.addr.trim().is_empty() => self.address("add", main, with_port(&self.addr), cx),
            _ => self.pair(),
        }
    }

    /// `ottospace-worker address <verb>`, off the window's thread. Added: back to the main view; refused, said there.
    fn address(&mut self, verb: &'static str, main: String, addr: String, cx: &mut Context<Self>) {
        self.said = Some((true, "…".into()));
        cx.spawn(async move |this, cx| {
            let run = async move { login_command(&["address", verb, &main, &addr]) };
            let out = cx.background_executor().spawn(run).await;
            let _ = this.update(cx, |this: &mut Panel, cx| {
                let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_string();
                let said = match out {
                    Ok(o) if o.status.success() => (true, said(&o.stdout)),
                    Ok(o) => (false, said(&o.stderr).trim_start_matches("ottospace-worker: ").to_string()),
                    Err(e) => (false, format!("ottospace-worker: {e}")),
                };
                if said.0 && verb == "add" {
                    this.close_address();
                }
                this.said = Some(said);
                cx.notify();
            });
        })
        .detach();
    }

    fn close_address(&mut self) {
        (self.adding, self.adding_to) = (false, None);
    }

    fn pair(&mut self) {
        if self.addr.trim().is_empty() {
            self.said = Some((false, "type the Mac's address first".into()));
            return;
        }
        let addr = with_port(&self.addr);
        // Prefilled next time: a second Mac, or a pairing tried again later.
        let _ = std::fs::create_dir_all(home()).and_then(|_| std::fs::write(last_mac(), &addr));
        (self.pairing, self.adding, self.said) = (Some(Pairing::start(worker(), &addr)), false, None);
    }

    /// Cancel, Back or Doesn't match: a pairing's last answer, or the screen closed.
    fn cancel_pairing(&mut self) {
        match &mut self.pairing {
            Some(p) if p.digits.is_some() && !p.answered => p.answer(false),
            _ => self.pairing = None,
        }
    }

    fn key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        // A held key repeats: never into the next screen's button.
        if e.is_held && k.key == "enter" {
            return;
        }
        if let Some(p) = &self.pairing {
            // ↵ only tries again: Allow and Pair are clicked, never carried by a key.
            match k.key.as_str() {
                "escape" => self.cancel_pairing(),
                "enter" if p.outcome.as_ref().is_some_and(|(ok, _)| !ok) => self.pair(),
                _ => return,
            }
            return cx.notify();
        }
        if !self.fresh() && !self.adding {
            return;
        }
        // Typing clears what the last try said.
        self.said = None;
        match k.key.as_str() {
            "backspace" => drop(self.addr.pop()),
            "enter" => self.go(cx),
            "escape" => self.close_address(),
            // ⌘V (Windows: Ctrl+V): the address copied on the Mac.
            "v" if k.modifiers.platform || k.modifiers.control => {
                let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
                self.addr = pasted(&text);
            }
            _ if k.modifiers.platform || k.modifiers.control => return,
            _ => {
                let typed = k.key_char.as_deref().unwrap_or_default();
                self.addr.extend(typed.chars().filter(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(*c)));
            }
        }
        cx.notify();
    }
}

/// The main view's buttons: the app's secondary.
fn button(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Stateful<Div> {
    look::button(id, Kind::Secondary, label, None)
}

fn section(title: &'static str) -> Div {
    look::section(title)
}

fn row() -> Div {
    div().flex().flex_row().gap_2().items_center()
}

/// Never less than it allows: 90 min stays 90 min, 30 s stays 30 s.
fn minutes(ms: u64) -> String {
    match ms {
        ms if ms < 60_000 => format!("{} s", ms.div_ceil(1_000)),
        ms if ms % (60 * 60_000) != 0 => format!("{} min", ms.div_ceil(60_000)),
        ms => format!("{} h", ms / (60 * 60_000)),
    }
}

impl Panel {
    /// The pairing, one screen at a time: the code to type on the Mac, the digits to compare and
    /// Allow, Allowed (Pair on the Mac next), then paired (a folder next) or why not.
    fn render_pairing(&self, p: &Pairing, cx: &mut Context<Self>) -> Div {
        let mac = p.main.clone().unwrap_or_else(|| "the Mac".into());
        let cancel = |id: &'static str, label: &'static str| {
            look::button(id, Kind::Ghost, label, Some("esc")).on_click(cx.listener(|this, _, _, cx| {
                this.cancel_pairing();
                cx.notify();
            }))
        };
        if let Some((false, why)) = &p.outcome {
            return look::card("Not paired", Some(why.clone().into())).child(look::actions(
                Some(cancel("pair-back", "Back")),
                vec![look::button("pair-again", Kind::Primary, "Try again", Some("↵")).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.pair();
                        cx.notify();
                    },
                ))],
            ));
        }
        if let Some((true, _)) = &p.outcome {
            return self.render_paired(&mac, cx);
        }
        let digits = p.digits.as_deref().map(|d| {
            let (a, b) = d.split_at(d.len() / 2);
            look::big(format!("{a} {b}"), 40.)
        });
        if p.allowed {
            return look::card(format!("✓ Allowed. Now press Pair on {mac}."), None)
                .children(digits)
                .child(look::muted("The same digits stay on both screens until the Mac pairs."))
                .child(look::actions(None, vec![cancel("pair-cancel", "Cancel")]));
        }
        if p.answered {
            return look::card("Not allowed. Ending the pairing…", None);
        }
        if let (Some(_), Some(digits)) = (&p.main, digits) {
            let failed = self.said.as_ref().filter(|(ok, _)| !ok).map(|(_, t)| look::said(look::ERROR, t.clone()));
            let reject = cancel("reject", "Doesn't match");
            let allows = self.render_allows(p, cx);
            return look::card(format!("Does {mac} show these digits?"), Some("Allow only if they match.".into()))
                .child(digits)
                .child(allows)
                .children(failed)
                .child(look::actions(
                    None,
                    vec![
                        reject,
                        // No key: a held ↵ from the screen before never allows.
                        look::button("allow", Kind::Primary, "Allow", None).on_click(cx.listener(|this, _, _, cx| {
                            this.allow(cx);
                            cx.notify();
                        })),
                    ],
                ));
        }
        let Some(code) = &p.code else {
            return look::card("Making the code…", None)
                .child(look::actions(None, vec![cancel("pair-cancel", "Cancel")]));
        };
        let left = p.code_at.map(|at| WINDOW_MS.saturating_sub(at.elapsed().as_millis() as u64) / 1000);
        let expiry = match left {
            Some(0) => "Expired: make a new code.".to_string(),
            Some(s) => format!("Expires in {}:{:02}.", s / 60, s % 60),
            None => String::new(),
        };
        look::card(
            "Type this code on your Mac",
            Some(format!("On the Mac ({}): Machines, Pair a worker…, then type it. {expiry}", p.addr).into()),
        )
        .child(look::big(code.replace('-', "  "), 24.))
        .children(p.waiting.as_ref().map(|why| look::said(look::WARN, format!("Waiting: {why}"))))
        .child(look::actions(
            Some(cancel("pair-cancel", "Cancel")),
            vec![look::button("new-code", Kind::Secondary, "New code", None).on_click(cx.listener(
                |this, _, _, cx| {
                    this.pair();
                    cx.notify();
                },
            ))],
        ))
    }

    /// What Allow grants: a run or write grant (the shell's, a box) always shown; the rest behind
    /// the disclosure.
    fn render_allows(&self, p: &Pairing, cx: &mut Context<Self>) -> Div {
        let kept = p.allows.iter().filter(|l| !folds(l));
        let mut out = div().flex().flex_col().gap(px(6.)).text_size(px(12.)).children(kept.map(|l| {
            if *l == SHELL_BY_MAIN {
                return look::checkbox("shell-by-main", p.shell_by_main, l.clone())
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(p) = &mut this.pairing {
                            p.shell_by_main = !p.shell_by_main;
                        }
                        cx.notify();
                    }))
                    .into_any_element();
            }
            div().child(l.clone()).into_any_element()
        }));
        let mark = if self.details { "▾" } else { "▸" };
        out = out.child(
            div()
                .id("allows")
                .cursor_pointer()
                .text_color(rgb(look::MUTED))
                .child(format!("{mark} Everything else this PC allows"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.details = !this.details;
                    cx.notify();
                })),
        );
        if self.details {
            let folded = p.allows.iter().filter(|l| folds(l));
            out = out.children(folded.map(|l| div().pl_4().text_color(rgb(look::MUTED)).child(l.clone())));
        }
        out
    }

    /// Paired: the worker started (and at each login), then a folder for the Mac's tasks.
    fn render_paired(&self, mac: &str, cx: &mut Context<Self>) -> Div {
        let folders = self.state.as_ref().map(|s| s.policy.folders.clone());
        let levels = self.policy().map(|p| self.render_levels(p, true, cx)).unwrap_or_default();
        let login = look::checkbox("login", self.login_checked(), "Start the worker when I log in").on_click(
            cx.listener(|this, _, _, cx| {
                this.click_login();
                cx.notify();
            }),
        );
        let done = |kind| {
            look::button("pair-done", kind, "Done", None).on_click(cx.listener(|this, _, _, cx| {
                this.pairing = None;
                cx.notify();
            }))
        };
        let failed = self.said.as_ref().filter(|(ok, _)| !ok).map(|(_, t)| look::said(look::ERROR, t.clone()));
        let card = look::card(format!("✓ Paired with {mac}"), None).child(login.text_size(px(12.))).children(failed);
        match folders {
            // Grants edited, not saved: a folder saved at once would save them too.
            Some(_) if self.draft.is_some() => card
                .child(look::muted("Grants has edits not saved: save or discard them there, then add a folder."))
                .child(look::actions(None, vec![done(Kind::Primary)])),
            None => card.child(look::muted("Starting the worker…")).child(look::actions(None, vec![done(Kind::Ghost)])),
            Some(f) if f.is_empty() && self.policy().is_none_or(|p| p.whole().is_none()) => card
                .child(look::muted(format!("Next: a folder {mac}'s tasks may work in. Change it any time.")))
                .child(look::actions(
                    Some(done(Kind::Ghost)),
                    vec![
                        look::button("first-folder", Kind::Primary, "Add folder…", None)
                            .on_click(cx.listener(|this, _, window, cx| this.add_folder(true, window, cx))),
                    ],
                )),
            Some(f) => card
                .children(f.iter().map(|f| look::said(look::OK, format!("✓ {}: {}", f.alias, f.path))))
                .children(levels)
                .child(look::actions(None, vec![done(Kind::Primary)])),
        }
    }

    /// What each agent here does unasked, a row each, with what the level chosen means. `save`: saved at once
    /// (setup), without *Full access*, which is given under Grants and its Save; else a draft.
    fn render_levels(&self, p: &Policy, save: bool, cx: &mut Context<Self>) -> Vec<Div> {
        let Some(state) = &self.state else { return Vec::new() };
        let shown = |r: &RunnerId| has_row(*r, &state.runners, [p, &state.policy]);
        let row_of = |runner: RunnerId| {
            let has = p.level(runner.name());
            let offered = levels(runner).into_iter().filter(|to| !save || *to != Access::Full || has == *to);
            let options = offered.map(|to| {
                let id = format!("{}level-{}-{}", if save { "setup-" } else { "" }, runner.name(), to.id());
                look::segment(id, to.title(), to == has).on_click(cx.listener(move |this, _, _, cx| {
                    if this.policy().is_some_and(|p| p.level(runner.name()) != to) {
                        this.edit(|p| give(p, runner, to));
                        if save {
                            this.save_now(cx);
                        }
                    }
                    cx.notify();
                }))
            });
            let less = has < state.policy.level(runner.name());
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(row().child(div().w(px(90.)).child(runner.spec().display)).child(look::segments(options)))
                .child(match has {
                    Access::Full => look::said(look::WARN, format!("{}.", has.says(runner))),
                    _ => look::muted(format!("{}.", has.says(runner))),
                })
                .children(less.then(|| look::said(look::WARN, "Less than now: stops its tasks running here.")))
        };
        RunnerId::ALL.into_iter().filter(shown).map(row_of).collect()
    }

    /// No pairing yet: the Mac's address, then Pair.
    fn render_address(&self, fresh: bool, cx: &mut Context<Self>) -> Div {
        let to = self.adding_to.as_ref().map(|(_, name)| name);
        let (title, back) = match fresh && to.is_none() {
            true => ("Pair with your Mac".to_string(), None),
            false => (
                to.map_or("Pair with another Mac".into(), |name| format!("Add an address for {name}")),
                Some(look::button("pair-back", Kind::Ghost, "Back", Some("esc")).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.close_address();
                        cx.notify();
                    },
                ))),
            ),
        };
        let field = div()
            .px(px(8.))
            .h(px(30.))
            .flex()
            .items_center()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(look::PRIMARY))
            .bg(rgb(look::WELL))
            .child(match self.addr.is_empty() {
                true => div().text_color(rgb(look::MUTED)).child("192.168.1.20:7879"),
                false => div().child(format!("{}▏", self.addr)),
            });
        let (purpose, act) = match to {
            None => (
                "On the Mac: Machines, Trusted networks. Check the network this PC shares with it, \
                 then Copy the address under it and paste it here. The port is 7879 unless typed.",
                "Pair",
            ),
            Some(_) => (
                "Its address on another network, e.g. at work: on the Mac there, Machines, Trusted networks, Copy. \
                 The worker tries each. No new pairing.",
                "Add",
            ),
        };
        look::card(title, Some(purpose.into()))
            .child(div().flex().flex_col().gap(px(4.)).child(look::muted("The Mac's address")).child(field))
            .children(self.said.as_ref().filter(|(ok, _)| !ok).map(|(_, t)| look::said(look::ERROR, t.clone())))
            .child(look::actions(
                back,
                vec![look::button("pair", Kind::Primary, act, Some("↵")).on_click(cx.listener(|this, _, _, cx| {
                    this.go(cx);
                    cx.notify();
                }))],
            ))
    }

    fn render_policy(&self, p: &Policy, cx: &mut Context<Self>) -> Div {
        let editing = self.draft.is_some();
        let title = if editing { "Policy (edited, not saved)" } else { "Policy" };
        let mut out = section("Grants").child(div().text_sm().child(format!("{title}, revision {}", p.rev)));
        let full = p.whole().is_some();
        out = out.children(self.render_levels(p, false, cx));
        // A Mac set up over SSH may give a task more: each level's words say the rest.
        if p.raises.values().any(|on| *on) {
            out = out.child(row().child(div().flex_1().min_w(px(0.)).child(RAISES)).child(
                button("ask-first", "Ask first").on_click(cx.listener(|this, _, _, cx| {
                    this.edit(|p| p.ask_first());
                    cx.notify();
                })),
            ));
        }
        if p.folders.is_empty() && p.whole().is_none() {
            out = out.child("No folders: the Mac can start nothing.");
        }
        for f in &p.folders {
            let access = if f.write { "read and write" } else { "read only" };
            // By alias, not position: the list may change between this frame and the click.
            let (w, rm) = (f.alias.clone(), f.alias.clone());
            out = out.child(
                row()
                    .child(div().w(px(90.)).child(f.alias.clone()))
                    .child(div().flex_1().min_w(px(0.)).overflow_hidden().text_sm().child(f.path.clone()))
                    // Windows, full access: nothing holds a read-only folder, so none is offered.
                    .child(if cfg!(windows) || full {
                        div().child(access)
                    } else {
                        div().child(button(format!("w-{}", f.alias), access).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.edit(|p| {
                                    p.folders.iter_mut().filter(|f| f.alias == w).for_each(|f| f.write = !f.write)
                                });
                                cx.notify();
                            },
                        )))
                    })
                    .child(button(format!("rm-{}", f.alias), "Remove").on_click(cx.listener(move |this, _, _, cx| {
                        this.edit(|p| p.folders.retain(|f| f.alias != rm));
                        cx.notify();
                    }))),
            );
        }
        let shell = p.shell.label();
        let by_main = if p.main_approves_shell { "on" } else { "off (asked here: not built, so refused)" };
        // In a row: its own width, not the column's.
        let add = row()
            .child(button("add", "Add folder…").on_click(cx.listener(|this, _, w, cx| this.add_folder(false, w, cx))));
        out = out.child(add);
        // Full access asks for no command.
        if !full {
            out = out
                .child(row().child("Shell:").child(button("shell", shell).on_click(cx.listener(|this, _, _, cx| {
                    this.edit(|p| {
                        // Unasked needs a sandbox: not offered.
                        p.shell = match p.shell {
                            Shell::Off => Shell::Ask,
                            Shell::Ask | Shell::Allowed => Shell::Off,
                        }
                    });
                    cx.notify();
                }))))
                .child(row().child("The Mac approves commands (they run as you):").child(
                    button("by-main", by_main).on_click(cx.listener(|this, _, _, cx| {
                        this.edit(|p| p.main_approves_shell = !p.main_approves_shell);
                        cx.notify();
                    })),
                ));
        }
        out.child(row().child("Offline limit:").child(button("limit", minutes(p.offline_limit)).on_click(cx.listener(
            |this, _, _, cx| {
                this.edit(|p| {
                    let at = LIMITS.iter().position(|l| *l == p.offline_limit).map_or(0, |i| (i + 1) % LIMITS.len());
                    p.offline_limit = LIMITS[at];
                });
                cx.notify();
            },
        ))))
        .child(div().text_sm().child(format!(
            "Apps: {}. Network: {}. Bypass and network off need a sandbox (not yet).",
            if p.apps.is_empty() { "none".to_string() } else { p.apps.join(", ") },
            if p.network { "on" } else { "off" }
        )))
        .children(editing.then(|| {
            row()
                .child(button("save", "Save").on_click(cx.listener(|this, _, _, cx| {
                    this.save(cx);
                    cx.notify();
                })))
                .child(button("discard", "Discard").on_click(cx.listener(|this, _, _, cx| {
                    this.draft = None;
                    cx.notify();
                })))
        }))
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .id("root")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .p_4()
            .bg(rgb(look::BACKGROUND))
            .text_color(rgb(look::TEXT))
            .text_size(px(13.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.key(e, cx)));
        // One screen at a time: a pairing, else the Mac's address while none is paired (or asked).
        let fresh = self.fresh();
        if let Some(p) = &self.pairing {
            return root.items_center().justify_center().child(self.render_pairing(p, cx));
        }
        if fresh || self.adding {
            return root.items_center().justify_center().child(self.render_address(fresh, cx));
        }
        let mut root = root.child(div().text_xl().child("Taloplex worker"));
        let state = self.state.clone();
        // The lock: app control paused; shell jobs go on.
        root = root.child(match &state {
            None => div().child("The worker is not running.").child(row().pt_1().child(
                button("start", "Start worker").on_click(cx.listener(|this, _, _, cx| {
                    this.start_worker();
                    cx.notify();
                })),
            )),
            Some(state) if state.locked => div()
                .text_color(rgb(look::WARN))
                .child("Screen locked: app control paused; jobs go on, their questions on the Mac."),
            Some(_) => div().text_color(rgb(look::OK)).child("● Running. Screen unlocked."),
        });
        root = root.child(div().pt_1().child(
            look::checkbox("login", self.login_checked(), "Start the worker when I log in").on_click(cx.listener(
                |this, _, _, cx| {
                    this.click_login();
                    cx.notify();
                },
            )),
        ));
        if let Some((ok, text)) = &self.said {
            root = root.child(look::said(if *ok { look::OK } else { look::ERROR }, text.clone()));
        }
        root = root.child(
            row()
                .pt_2()
                .child(
                    look::button("dashboard", Kind::Primary, "Open dashboard", None)
                        .on_click(|_, _, cx| dash::open(cx)),
                )
                .children(cover::CAN.then(|| {
                    look::button("curtain", Kind::Ghost, "Draw the Curtain", None)
                        .on_click(|_, window, cx| curtain::ask_draw(window, cx))
                })),
        );
        root = root.child(row().pt_2().child(button("pair-another", "Pair with another Mac…").on_click(cx.listener(
            |this, _, _, cx| {
                // Not the Mac paired already: its address would pair it again.
                (this.adding, this.addr) = (true, String::new());
                cx.notify();
            },
        ))));
        // Pairing works without a running worker (a fresh one has no key till it pairs); the rest
        // is the worker's.
        let Some(state) = state else { return root };
        // Paired, nothing granted yet: the Mac can start nothing until a folder is.
        let policy = self.policy().cloned().unwrap_or_default();
        if !state.mains.is_empty() && policy.folders.is_empty() && policy.whole().is_none() && self.draft.is_none() {
            root = root.child(
                section("Next: a folder for the Mac's tasks")
                    .child("Its tasks work only in folders granted here; change them any time under Grants.")
                    .child(
                        row().child(
                            button("first-folder", "Add folder…")
                                .on_click(cx.listener(|this, _, window, cx| this.add_folder(true, window, cx))),
                        ),
                    ),
            );
        }
        // Mains.
        let mut mains = section("Macs");
        if state.mains.is_empty() {
            mains = mains.child("None paired.");
        }
        for m in &state.mains {
            let up = if m.connected {
                "connected"
            } else if m.refused {
                "refused by the Mac: pair again"
            } else if m.pending {
                "paired, not yet confirmed"
            } else {
                "offline"
            };
            // Its whole key: a fingerprint two mains might share.
            let which = format!("fp:{}", m.key);
            let (to, name) = (which.clone(), m.name.clone());
            // More than one: each on a line of its own, with its Remove.
            let at = if m.others.is_empty() { format!(" {}", m.addr) } else { String::new() };
            mains = mains.child(
                row()
                    .child(div().flex_1().child(format!("{} [fp:{}]{at} — {up}", m.name, m.fingerprint)))
                    .child(button(format!("address-{}", m.key), "Add address…").on_click(cx.listener(
                        move |this, _, _, cx| {
                            (this.adding, this.addr, this.said) = (true, String::new(), None);
                            this.adding_to = Some((to.clone(), name.clone()));
                            cx.notify();
                        },
                    )))
                    .child(button(format!("forget-{}", m.key), "Remove").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.act(Req::Forget { main: which.clone() }, cx, |_, _| {});
                            cx.notify();
                        },
                    ))),
            );
            if m.others.is_empty() {
                continue;
            }
            for addr in std::iter::once(&m.addr).chain(&m.others) {
                let (main, gone) = (format!("fp:{}", m.key), addr.clone());
                mains = mains.child(
                    row().pl_4().child(div().flex_1().text_color(rgb(look::MUTED)).child(addr.clone())).child(
                        look::button(format!("address-{}-{addr}", m.key), Kind::Ghost, "Remove address", None)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.address("remove", main.clone(), gone.clone(), cx);
                                cx.notify();
                            })),
                    ),
                );
            }
        }
        root = root.child(mains);
        // Jobs.
        let mut jobs = section("Jobs");
        if state.jobs.is_empty() {
            jobs = jobs.child("None.");
        }
        for j in &state.jobs {
            let left = j.lease_left.map(|ms| format!(", lease {} s left", ms / 1000)).unwrap_or_default();
            let what = if j.running { format!("running{left}") } else { "ended".into() };
            // Two mains' jobs may share an id: the main's key too.
            let (id, main) = (j.id.clone(), format!("fp:{}", j.main_key));
            jobs = jobs.child(
                row().child(div().flex_1().child(format!("{} — {} in {} — {what}", j.id, j.main, j.alias))).children(
                    j.running.then(|| {
                        button(format!("stop-{}-{}", j.main_key, j.id), "Stop").on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.act(Req::Stop { job: Some(id.clone()), main: Some(main.clone()) }, cx, |_, _| {});
                                cx.notify();
                            },
                        ))
                    }),
                ),
            );
        }
        if state.jobs.iter().any(|j| j.running) {
            jobs = jobs.child(row().child(button("stop-all", "Stop all").on_click(cx.listener(|this, _, _, cx| {
                this.act(Req::Stop { job: None, main: None }, cx, |_, _| {});
                cx.notify();
            }))));
        }
        root = root.child(jobs);
        root.child(self.render_policy(&policy, cx))
    }
}

pub(crate) fn main() {
    // `--start-worker` (start at login, Windows' Run value): the worker started, no window.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--start-worker") {
        // `--home <root>`: the home start at login was set from.
        if let [_, _, flag, root] = args.as_slice()
            && flag == "--home"
        {
            // SAFETY: before any thread of this process starts.
            unsafe { std::env::set_var("OTTOSPACE_HOME", root) };
        }
        if let Err(e) = worker().and_then(|w| Panel::spawn_worker(&w)) {
            eprintln!("ottospace-worker-window: ottospace-worker: {e}");
            std::process::exit(2);
        }
        return;
    }
    Application::new().run(|cx: &mut App| {
        // The last window closed ends it: the dashboard may outlive the window that opened it.
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        // `--dashboard`: this machine's dashboard alone, for a display of its own.
        if std::env::args().nth(1).as_deref() == Some("--dashboard") {
            return dash::open(cx);
        }
        // `--curtain-trial`: the Curtain for half a minute, to see it.
        if std::env::args().nth(1).as_deref() == Some("--curtain-trial") {
            return curtain::draw(true, cx);
        }
        let bounds = Bounds::centered(None, size(px(720.), px(760.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("Taloplex worker".into()), ..Default::default() }),
            // Not taken from the user's window in front: they click it when they want it.
            focus: std::env::var_os("OTTOSPACE_WORKER_WINDOW_UNFOCUSED").is_none(),
            ..Default::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                window.focus(&focus);
                let mut panel = Panel {
                    state: None,
                    draft: None,
                    said: None,
                    addr: std::fs::read_to_string(last_mac()).map(|a| pasted(&a)).unwrap_or_default(),
                    focus,
                    pairing: None,
                    started: None,
                    login: Panel::read_login(),
                    login_box: true,
                    paired: read_paired(),
                    started_for: None,
                    details: false,
                    adding: false,
                    adding_to: None,
                };
                // `--pair <host:port>`: a pairing with that main, started at once.
                let args: Vec<String> = std::env::args().collect();
                if let [_, flag, addr] = args.as_slice()
                    && flag == "--pair"
                {
                    panel.addr = addr.clone();
                    panel.pair();
                }
                // A test run's pairing screen, no Mac: `Pairing::fixture`'s script (`windows.yml`).
                if let Some(script) = std::env::var_os("OTTOSPACE_WORKER_WINDOW_PAIRING")
                    .filter(|_| std::env::var_os("OTTOSPACE_E2E").is_some())
                {
                    let p = Pairing::fixture("192.0.2.10:7879", &script.to_string_lossy().replace("\\n", "\n"));
                    // Acted on already: a picture starts no worker.
                    (panel.started_for, panel.pairing) = (Some(p.id), Some(p));
                }
                // Twice a second: the worker's state (read off this thread), and the pairing's output.
                cx.spawn(async move |this, cx| {
                    loop {
                        let asked = cx.background_executor().spawn(async { ask(&Req::State) }).await;
                        let alive = this.update(cx, |this: &mut Panel, cx| {
                            this.shown(asked);
                            cx.notify();
                        });
                        if alive.is_err() {
                            break;
                        }
                        cx.background_executor().timer(Duration::from_millis(500)).await;
                    }
                })
                .detach();
                panel
            })
        });
        if opened.is_err() {
            eprintln!("ottospace-worker-window: no window");
            cx.quit();
        }
    });
}

/// The pairing child's stdin and output, kept apart from the view for its tests.
pub(crate) type Lines = Receiver<pairing::Line>;

pub(crate) fn lines_of(child: &mut Child) -> (Option<ChildStdin>, Lines) {
    let (tx, rx) = mpsc::channel();
    let stdin = child.stdin.take();
    if let Some(out) = child.stdout.take() {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tx.send(pairing::Line::Out(line, std::time::Instant::now()));
            }
            let _ = tx.send(pairing::Line::Done);
        });
    }
    if let Some(err) = child.stderr.take() {
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                let _ = tx.send(pairing::Line::Err(line));
            }
            let _ = tx.send(pairing::Line::Done);
        });
    }
    (stdin, rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_address_is_read_plain() {
        assert_eq!(pasted(" http://192.0.2.10:7879/\n"), "192.0.2.10:7879");
        assert_eq!(pasted("192.0.2.10"), "192.0.2.10");
        assert_eq!(with_port(&pasted("192.0.2.10 ")), "192.0.2.10:7879");
    }

    #[test]
    fn an_address_typed_without_a_port_gets_the_macs() {
        for (typed, want) in [
            ("192.168.1.20", "192.168.1.20:7879"),
            (" 192.168.1.20:9000 ", "192.168.1.20:9000"),
            ("mac.tail1234.ts.net", "mac.tail1234.ts.net:7879"),
            ("fe80::1", "[fe80::1]:7879"),
            ("2001:db8::", "[2001:db8::]:7879"),
            ("[fe80::1]", "[fe80::1]:7879"),
            ("[fe80::1]:9000", "[fe80::1]:9000"),
            ("mac:", "mac:7879"),
        ] {
            assert_eq!(with_port(typed), want, "{typed}");
        }
    }

    #[test]
    fn a_level_is_given_to_its_agent_alone_and_taken_back() {
        let mut p = Policy::default();
        let levels_of = |p: &Policy| [RunnerId::Claude, RunnerId::Codex].map(|r| p.level(r.name()));
        give(&mut p, RunnerId::Claude, Access::Auto);
        assert_eq!(levels_of(&p), [Access::Auto, Access::Ask]);
        give(&mut p, RunnerId::Codex, Access::Full);
        assert_eq!(levels_of(&p), [Access::Auto, Access::Full]);
        assert_eq!(p.whole().map(|f| f.alias.as_str()), Some(HOME_ALIAS));
        give(&mut p, RunnerId::Codex, Access::Ask);
        give(&mut p, RunnerId::Claude, Access::Ask);
        assert_eq!(p, Policy::default());
    }

    #[test]
    fn an_agent_not_found_now_is_shown_while_it_has_a_level() {
        let (asks, mut given) = (Policy::default(), Policy::default());
        give(&mut given, RunnerId::Codex, Access::Full);
        let found = ["claude".to_string()];
        assert!(has_row(RunnerId::Claude, &found, [&asks, &asks]));
        assert!(!has_row(RunnerId::Codex, &found, [&asks, &asks]));
        // In the draft or as saved.
        assert!(has_row(RunnerId::Codex, &found, [&given, &asks]) && has_row(RunnerId::Codex, &found, [&asks, &given]));
    }

    #[test]
    fn an_offline_limit_is_never_shown_as_less() {
        assert_eq!([30_000, 90 * 60_000, 2 * 60 * 60_000].map(minutes), ["30 s", "90 min", "2 h"]);
    }
}
