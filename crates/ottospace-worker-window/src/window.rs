//! The window: one view, refreshed from the worker twice a second.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use gpui::{
    App, Application, Bounds, Context, Div, FocusHandle, KeyDownEvent, PathPromptOptions, SharedString, Stateful,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use ottospace_worker_core::control::{Reply, Req, State};
use ottospace_worker_core::policy::{Folder, Mode, Policy, Shell};

use crate::window::pairing::Pairing;

mod pairing;

/// `<OTTOSPACE_HOME or ~/.ottospace>/worker`, as the worker finds it.
fn home() -> PathBuf {
    let root = std::env::var_os("OTTOSPACE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".ottospace"));
    root.join("worker")
}

/// The running worker's reply; `None` if none runs.
fn ask(req: &Req) -> Option<Reply> {
    let mut stream = UnixStream::connect(home().join("control.sock")).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    writeln!(stream, "{}", serde_json::to_string(req).ok()?).ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

/// `ottospace-worker` beside this binary; never one found on `PATH`, which another could plant.
fn worker() -> std::io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name("ottospace-worker"))
}

/// An alias for a folder: its name, made of the characters an alias may have, unique.
fn alias_for(path: &Path, taken: &[Folder]) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let base: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' }).collect();
    let base = if base.trim_matches(['-', '.']).is_empty() { "folder".to_string() } else { base };
    let free = |a: &str| !taken.iter().any(|f| f.alias == a);
    (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(|a| free(a)).unwrap_or(base)
}

const LIMITS: [u64; 4] = [15 * 60_000, 60 * 60_000, 4 * 60 * 60_000, 8 * 60 * 60_000];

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
}

impl Panel {
    fn refresh(&mut self) {
        self.state = ask(&Req::State).and_then(|r| r.state.map(|s| *s));
        if let Some(p) = &mut self.pairing {
            p.drain();
        }
    }

    fn act(&mut self, req: Req) {
        self.said = Some(match ask(&req) {
            Some(r) => (r.ok, r.text),
            None => (false, "the worker is not running".into()),
        });
        self.refresh();
    }

    fn start_worker(&mut self) {
        self.said = Some(match worker().and_then(|w| Self::spawn_worker(&w).map(|()| w)) {
            Ok(_) => (true, "worker started".into()),
            Err(e) => (false, format!("ottospace-worker: {e}")),
        });
    }

    fn spawn_worker(worker: &Path) -> std::io::Result<()> {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(home().join("worker.log"));
        let mut command = Command::new(worker);
        command.arg("run").stdin(Stdio::null());
        if let Ok(log) = log {
            command.stdout(log.try_clone().map_or(Stdio::null(), Stdio::from)).stderr(Stdio::from(log));
        }
        // Its own group: it outlives this window.
        command.process_group(0);
        command.spawn().map(drop)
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

    fn save(&mut self) {
        if let Some(d) = self.draft.clone() {
            self.act(Req::Policy { policy: Some(Box::new(d)) });
            if self.said.as_ref().is_some_and(|(ok, _)| *ok) {
                self.draft = None;
            }
        }
    }

    fn add_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                        p.folders.push(Folder { alias, path, write: false, bypass: false });
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pair(&mut self) {
        let addr = self.addr.trim().to_string();
        if addr.is_empty() {
            self.said = Some((false, "type the main's address (host:port) first".into()));
            return;
        }
        self.pairing = Some(Pairing::start(worker(), &addr));
    }

    fn key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        match k.key.as_str() {
            "backspace" => drop(self.addr.pop()),
            "enter" => self.pair(),
            _ if k.modifiers.platform || k.modifiers.control => return,
            _ => {
                let typed = k.key_char.as_deref().unwrap_or_default();
                self.addr.extend(typed.chars().filter(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(*c)));
            }
        }
        cx.notify();
    }
}

fn button(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id.into())
        .px_2()
        .py_0p5()
        .rounded_md()
        .bg(rgb(0x374151))
        .hover(|s| s.bg(rgb(0x4b5563)))
        .cursor_pointer()
        .child(label.into())
}

fn section(title: &'static str) -> Div {
    div().flex().flex_col().gap_1().pt_3().child(div().text_color(rgb(0x9ca3af)).text_sm().child(title))
}

fn row() -> Div {
    div().flex().flex_row().gap_2().items_center()
}

fn minutes(ms: u64) -> String {
    match ms {
        ms if ms < 60 * 60_000 => format!("{} min", ms / 60_000),
        ms => format!("{} h", ms / (60 * 60_000)),
    }
}

impl Panel {
    fn render_pairing(&self, p: &Pairing, cx: &mut Context<Self>) -> Div {
        let mut out = section("Pairing").child(format!("Main at {}", p.addr));
        match &p.code {
            Some(code) => {
                out = out
                    .child(div().text_xl().child(format!("Code: {code}")))
                    .child("Type it on the main (Add worker). This worker will allow:")
                    .children(p.allows.iter().map(|l| div().pl_4().child(l.clone())));
            }
            None => out = out.child("Making the code…"),
        }
        if let (Some(main), Some(digits), false) = (&p.main, &p.digits, p.answered) {
            out = out
                .child(div().pt_2().child(format!("Main: {main}")))
                .child(div().text_xl().child(format!("Digits: {digits}")))
                .child("Allow only if the main shows the same six digits.")
                .child(
                    row()
                        .child(button("allow", "Allow").on_click(cx.listener(|this, _, _, cx| {
                            if let Some(p) = &mut this.pairing {
                                p.answer(true);
                            }
                            cx.notify();
                        })))
                        .child(button("reject", "Reject").on_click(cx.listener(|this, _, _, cx| {
                            if let Some(p) = &mut this.pairing {
                                p.answer(false);
                            }
                            cx.notify();
                        }))),
                );
        }
        if let Some((ok, text)) = &p.outcome {
            let color = if *ok { rgb(0x86efac) } else { rgb(0xfca5a5) };
            out = out.child(div().text_color(color).child(text.clone())).child(button("pair-done", "Close").on_click(
                cx.listener(|this, _, _, cx| {
                    this.pairing = None;
                    cx.notify();
                }),
            ));
        } else {
            out = out.child(button("pair-cancel", "Cancel").on_click(cx.listener(|this, _, _, cx| {
                if let Some(p) = &mut this.pairing {
                    p.cancel();
                }
                this.pairing = None;
                cx.notify();
            })));
        }
        out
    }

    fn render_policy(&self, p: &Policy, cx: &mut Context<Self>) -> Div {
        let editing = self.draft.is_some();
        let title = if editing { "Policy (edited, not saved)" } else { "Policy" };
        let mut out = section("Grants").child(div().text_sm().child(format!("{title}, revision {}", p.rev)));
        if p.folders.is_empty() {
            out = out.child("No folders: a main can start nothing.");
        }
        for (i, f) in p.folders.iter().enumerate() {
            let access = if f.write { "read and write" } else { "read only" };
            out = out.child(
                row()
                    .child(div().w(px(90.)).child(f.alias.clone()))
                    .child(div().flex_1().min_w(px(0.)).overflow_hidden().text_sm().child(f.path.clone()))
                    .child(button(format!("w{i}"), access).on_click(cx.listener(move |this, _, _, cx| {
                        this.edit(|p| p.folders[i].write = !p.folders[i].write);
                        cx.notify();
                    })))
                    .child(button(format!("rm{i}"), "Remove").on_click(cx.listener(move |this, _, _, cx| {
                        this.edit(|p| drop(p.folders.remove(i)));
                        cx.notify();
                    }))),
            );
        }
        let shell = match p.shell {
            Shell::Off => "off",
            Shell::Ask => "ask (no local prompt yet: refused)",
            Shell::Allowed => "allowed",
        };
        let mode = match p.mode {
            Mode::Attended => "attended",
            Mode::Dedicated => "dedicated",
        };
        out.child(button("add", "Add folder…").on_click(cx.listener(|this, _, window, cx| this.add_folder(window, cx))))
            .child(row().child("Shell:").child(button("shell", shell).on_click(cx.listener(|this, _, _, cx| {
                this.edit(|p| {
                    p.shell = match p.shell {
                        Shell::Off => Shell::Ask,
                        Shell::Ask => Shell::Allowed,
                        Shell::Allowed => Shell::Off,
                    }
                });
                cx.notify();
            }))))
            .child(row().child("Mode:").child(button("mode", mode).on_click(cx.listener(|this, _, _, cx| {
                this.edit(|p| {
                    p.mode = match p.mode {
                        Mode::Attended => Mode::Dedicated,
                        Mode::Dedicated => Mode::Attended,
                    }
                });
                cx.notify();
            }))))
            .child(row().child("Offline limit:").child(button("limit", minutes(p.offline_limit)).on_click(
                cx.listener(|this, _, _, cx| {
                    this.edit(|p| {
                        let at =
                            LIMITS.iter().position(|l| *l == p.offline_limit).map_or(0, |i| (i + 1) % LIMITS.len());
                        p.offline_limit = LIMITS[at];
                    });
                    cx.notify();
                }),
            )))
            .child(div().text_sm().child(format!(
                "Apps: {}. Network: {}. Bypass and network off need a sandbox (not yet).",
                if p.apps.is_empty() { "none".to_string() } else { p.apps.join(", ") },
                if p.network { "on" } else { "off" }
            )))
            .children(editing.then(|| {
                row()
                    .child(button("save", "Save").on_click(cx.listener(|this, _, _, cx| {
                        this.save();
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
        let mut root = div()
            .id("root")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .p_4()
            .bg(rgb(0x111827))
            .text_color(rgb(0xf9fafb))
            .text_sm()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.key(e, cx)))
            .child(div().text_xl().child("ottospace worker"));
        let Some(state) = self.state.clone() else {
            return root.child("The worker is not running.").child(row().child(
                button("start", "Start worker").on_click(cx.listener(|this, _, _, cx| {
                    this.start_worker();
                    cx.notify();
                })),
            ));
        };
        // The lock: app control paused; shell jobs go on.
        root = root.child(if state.locked {
            let rest = match state.policy.mode {
                Mode::Dedicated => "shell jobs go on (dedicated)",
                Mode::Attended => "nobody is here to answer this screen's questions",
            };
            div().text_color(rgb(0xfcd34d)).child(format!("Screen locked: app control paused; {rest}."))
        } else {
            div().text_color(rgb(0x86efac)).child("Running. Screen unlocked.")
        });
        if let Some((ok, text)) = &self.said {
            root = root.child(div().text_color(if *ok { rgb(0x86efac) } else { rgb(0xfca5a5) }).child(text.clone()));
        }
        // Pairing.
        root = match &self.pairing {
            Some(p) => root.child(self.render_pairing(p, cx)),
            None => root.child(
                section("Pair with a main").child(
                    row()
                        .child(
                            div()
                                .w(px(260.))
                                .px_2()
                                .py_0p5()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(0x4b5563))
                                .child(if self.addr.is_empty() {
                                    "host:port (type here)".to_string()
                                } else {
                                    self.addr.clone()
                                }),
                        )
                        .child(button("pair", "Pair").on_click(cx.listener(|this, _, _, cx| {
                            this.pair();
                            cx.notify();
                        }))),
                ),
            ),
        };
        // Mains.
        let mut mains = section("Mains");
        if state.mains.is_empty() {
            mains = mains.child("None paired.");
        }
        for m in &state.mains {
            let up = if m.connected {
                "connected"
            } else if m.pending {
                "paired, not yet confirmed"
            } else {
                "offline"
            };
            let which = format!("fp:{}", m.fingerprint);
            mains = mains.child(
                row()
                    .child(div().flex_1().child(format!("{} [fp:{}] {} — {up}", m.name, m.fingerprint, m.addr)))
                    .child(button(format!("forget-{}", m.fingerprint), "Remove").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.act(Req::Forget { main: which.clone() });
                            cx.notify();
                        },
                    ))),
            );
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
            let id = j.id.clone();
            jobs = jobs.child(
                row().child(div().flex_1().child(format!("{} — {} in {} — {what}", j.id, j.main, j.alias))).children(
                    j.running.then(|| {
                        button(format!("stop-{}", j.id), "Stop").on_click(cx.listener(move |this, _, _, cx| {
                            this.act(Req::Stop { job: Some(id.clone()) });
                            cx.notify();
                        }))
                    }),
                ),
            );
        }
        if state.jobs.iter().any(|j| j.running) {
            jobs = jobs.child(button("stop-all", "Stop all").on_click(cx.listener(|this, _, _, cx| {
                this.act(Req::Stop { job: None });
                cx.notify();
            })));
        }
        root = root.child(jobs);
        let policy = self.policy().cloned().unwrap_or_default();
        root.child(self.render_policy(&policy, cx))
    }
}

pub(crate) fn main() {
    Application::new().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(720.), px(760.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("ottospace worker".into()), ..Default::default() }),
            // Not taken from the user's window in front: they click it when they want it.
            focus: std::env::var_os("OTTOSPACE_WORKER_WINDOW_UNFOCUSED").is_none(),
            ..Default::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                window.focus(&focus);
                let mut panel =
                    Panel { state: None, draft: None, said: None, addr: String::new(), focus, pairing: None };
                // `--pair <host:port>`: a pairing with that main, started at once.
                let args: Vec<String> = std::env::args().collect();
                if let [_, flag, addr] = args.as_slice()
                    && flag == "--pair"
                {
                    panel.addr = addr.clone();
                    panel.pair();
                }
                panel.refresh();
                // Twice a second: the worker's state, and the pairing's output.
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_millis(500)).await;
                        let alive = this.update(cx, |this: &mut Panel, cx| {
                            this.refresh();
                            cx.notify();
                        });
                        if alive.is_err() {
                            break;
                        }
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
        cx.on_window_closed(|cx| cx.quit()).detach();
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
                let _ = tx.send(pairing::Line::Out(line));
            }
            let _ = tx.send(pairing::Line::Done);
        });
    }
    if let Some(err) = child.stderr.take() {
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                let _ = tx.send(pairing::Line::Err(line));
            }
        });
    }
    (stdin, rx)
}
