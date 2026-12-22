//! The Machines section (`workers` flag; `docs/ai/remote-workers/plan.md` §7): paired worker
//! machines, remote UIs and trusted networks, drawn from the model. Its controls are the user's.

use gpui::{Context, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px, rgb};
use ottospace_core::workers::{Pairing, State, Worker, os_name};
use ottospace_core::{Action, progress, theme};

use crate::skills::sub_heading;
use crate::{Workspace, cut_text, now_ms, row_meta, sidebar_row, ui, well};

fn ghost_label(text: &'static str) -> ui::Button {
    ui::Button::Ghost(ui::Face::Label(text.into()))
}

/// A muted line under a heading: what is there when nothing is.
fn hint(text: impl Into<SharedString>) -> gpui::AnyElement {
    div().px_2().pb_1().text_xs().text_color(rgb(theme::MUTED)).child(text.into()).into_any_element()
}

/// `online`, `busy`, `paired · connecting`, `reconnecting`, `offline · 3h`.
pub(crate) fn state_text(worker: &Worker, now: u64) -> String {
    match worker.state(now) {
        State::Offline { since } => format!("offline · {}", ottospace_core::tasks::age(since, now)),
        State::Connecting => "paired · connecting".into(),
        _ => state_word(worker, now).into(),
    }
}

/// Its OS, then its load while up (`Windows x86_64 · CPU 12% · memory 40%`), or how long its jobs
/// go on without this Mac.
fn detail_line(worker: &Worker, now: u64) -> String {
    let os = format!("{} {}", os_name(worker.os), worker.arch);
    if let Some(left) = worker.lease_left(now) {
        return match left {
            0 => format!("{os} · past its offline limit: its jobs are being stopped"),
            // Counted from when this Mac saw it go: the worker's own clock may run a little ahead.
            ms => format!("{os} · its jobs stop in about {} unless this Mac is back", progress::duration(ms)),
        };
    }
    let up = worker.link == ottospace_core::workers::Link::Up;
    // Up, but no folder shared: it can run nothing yet.
    if up && worker.folders == 0 {
        return format!("{os} · no folder shared yet: on {}, Add folder…", worker.name);
    }
    match worker.vitals.filter(|_| up) {
        Some(v) => {
            let battery = if v.on_battery { " · on battery" } else { "" };
            format!("{os} · CPU {}% · memory {}%{battery}", v.cpu, v.memory)
        }
        None => os,
    }
}

/// Its state in a word, for the state: `online`, `busy`, `connecting`, `reconnecting`, `offline`.
pub(crate) fn state_word(worker: &Worker, now: u64) -> &'static str {
    match worker.state(now) {
        State::Online => "online",
        State::Busy => "busy",
        State::Reconnecting => "reconnecting",
        State::Connecting => "connecting",
        State::Offline { .. } => "offline",
    }
}

impl Workspace {
    /// A heading, marked for tests (`machines:workers`), its count after it.
    fn machines_heading(&self, id: &'static str, label: &'static str, n: usize) -> gpui::AnyElement {
        div().child(sub_heading(label, n)).child(self.controls.mark(id)).into_any_element()
    }

    /// A button of the pane: its click is the user's act, refused in the core from anyone else.
    fn machines_button(
        &self,
        id: &'static str,
        kind: ui::Button,
        action: Action,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        ui::button(id, kind, ui::State::Rest)
            .child(self.controls.mark(id))
            .on_click(
                cx.listener(move |this, _, window, cx| drop(this.dispatch(action.clone(), this.input, window, cx))),
            )
            .into_any_element()
    }

    /// The pairing under way: the code field, the wait, the digits with Pair, or why it failed.
    fn render_pairing(&self, pairing: &Pairing, cx: &mut Context<Self>) -> gpui::AnyElement {
        let line = |text: String| div().text_xs().text_color(rgb(theme::MUTED)).child(text);
        let ghost = |text: &str| ui::Button::Ghost(ui::Face::Label(SharedString::from(text.to_string())));
        let buttons = |children: Vec<gpui::AnyElement>| div().flex().gap_1().pt_1().children(children);
        let body = div().flex().flex_col().gap_1().px_2().py_1();
        let reach = self.workers.reach(&self.model.workers_reach);
        let body = match pairing {
            Pairing::Code { error } => {
                // Dots, never the characters: the code stays out of the window's pictures too.
                let typed = self.workers.code.len();
                let dots: String = (0..typed).map(|i| if i > 0 && i % 7 == 0 { "-•" } else { "•" }).collect();
                let field = div()
                    .px_2()
                    .h(px(theme::CONTROL))
                    .flex()
                    .items_center()
                    .rounded(px(theme::RADIUS_SM))
                    .border_1()
                    .border_color(rgb(theme::PRIMARY))
                    .bg(rgb(theme::BACKGROUND))
                    .when(typed == 0, |d| d.text_color(rgb(theme::MUTED)))
                    .child(if typed == 0 { "Type the code the worker shows".to_string() } else { dots });
                let cancel = self.machines_button("machines:cancel", ghost("Cancel"), Action::MachinesPairCancel, cx);
                body.child(self.reach_line("machines:copy-pair", &reach, cx))
                    .child(field)
                    .children(error.clone().map(|e| div().text_xs().text_color(rgb(theme::ERROR)).child(e)))
                    .child(buttons(vec![cancel]))
            }
            Pairing::Waiting { .. } => {
                let cancel = self.machines_button("machines:cancel", ghost("Cancel"), Action::MachinesPairCancel, cx);
                body.child(line("Waiting for the worker…".into()))
                    .child(self.reach_line("machines:copy-pair", &reach, cx))
                    .child(buttons(vec![cancel]))
            }
            Pairing::Compare { peer, allowed, .. } => {
                let digits = self.workers.digits.clone().unwrap_or_default();
                let (a, b) = digits.split_at(digits.len() / 2);
                let pair = match allowed {
                    true => self.machines_button(
                        "machines:pair",
                        ui::Button::Primary("Pair".into()),
                        Action::MachinesPairConfirm,
                        cx,
                    ),
                    false => ui::button("machines:pair", ui::Button::Primary("Pair".into()), ui::State::Disabled)
                        .into_any_element(),
                };
                let reject = self.machines_button(
                    "machines:reject",
                    ui::Button::Danger("Reject".into()),
                    Action::MachinesPairCancel,
                    cx,
                );
                body.child(div().text_sm().child(format!("{} · {} {}", peer.name, os_name(peer.os), peer.arch)))
                    .children(peer.policy.iter().map(|p| line(p.clone())))
                    .child(div().text_size(px(22.)).child(format!("{a} {b}")))
                    .child(line(match allowed {
                        true => "Same digits on both screens? Pair.".into(),
                        false => "Same digits? Allow on the worker first.".into(),
                    }))
                    .child(buttons(vec![pair, reject]))
            }
            Pairing::Confirmed { peer, .. } => body.child(line(format!("Pairing {}…", peer.name))),
            Pairing::Failed { why } => {
                let again = self.machines_button(
                    "machines:again",
                    ui::Button::Secondary("Pair again".into()),
                    Action::MachinesPair,
                    cx,
                );
                let close = self.machines_button("machines:close", ghost("Close"), Action::MachinesPairCancel, cx);
                body.child(div().text_xs().text_color(rgb(theme::ERROR)).child(why.clone()))
                    .child(buttons(vec![again, close]))
            }
        };
        ui::well(body).into_any_element()
    }

    /// The address a worker types, with Copy; none checked, where to check one.
    fn reach_line(&self, id: &'static str, reach: &[std::net::SocketAddr], cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(addr) = reach.first().map(|a| a.to_string()) else {
            let why = "No network checked under Trusted networks: a worker can't reach this Mac.";
            return div().text_xs().text_color(rgb(theme::ERROR)).child(why).into_any_element();
        };
        let copy = ui::button(id, ui::Button::Ghost(ui::Face::Label("Copy".into())), ui::State::Rest)
            .child(self.controls.mark(id))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.copy_text(addr.clone(), None, ottospace_core::clip::Verb::Copied, cx);
            }));
        let text = reach.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(" or ");
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_2()
            .child(div().text_xs().child(format!("On the worker, pair with {text}")))
            .child(copy)
            .into_any_element()
    }

    /// Trusted networks: each interface, checked if workers reach this Mac on it (the user's
    /// click writes `workers.interfaces`), then the address to type on a worker.
    fn render_networks(&self, children: &mut Vec<gpui::AnyElement>, cx: &mut Context<Self>) {
        let chosen = &self.model.workers_reach.interfaces;
        let nics = crate::workers::nics_listed(self.workers.nics(), chosen);
        let on = nics.iter().filter(|n| chosen.contains(&n.name)).count();
        children.push(self.machines_heading("machines:networks", "Trusted networks", on));
        children.push(hint("Workers reach this Mac on the networks checked."));
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        for (at, nic) in nics.into_iter().enumerate() {
            let checked = chosen.contains(&nic.name);
            let name = match &nic.kind {
                Some(kind) => format!("{kind} · {}", nic.name),
                None => nic.name.clone(),
            };
            let ip = nic.ip.map_or("down".to_string(), |ip| ip.to_string());
            let tick = div().w(px(12.)).text_color(rgb(theme::PRIMARY)).child(if checked { "✓" } else { "" });
            let interface = nic.name.clone();
            let row = sidebar_row(("machine-net", at), false)
                .child(self.controls.mark(format!("machines:net:{}", nic.name)))
                .child(tick)
                .child(cut_text(name).flex_1())
                .child(row_meta(ip))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let action = Action::MachinesReach { interface: interface.clone(), on: !checked };
                    drop(this.dispatch(action, this.input, window, cx));
                }));
            rows.push(row.into_any_element());
        }
        if rows.is_empty() {
            children.push(hint("No network is up."));
        }
        children.extend(well(rows, 0.));
        let reach = self.workers.reach(&self.model.workers_reach);
        children.push(div().px_2().pt_1().child(self.reach_line("machines:copy", &reach, cx)).into_any_element());
        // An address it could not take (another program holds the port) is said, never shown as open.
        let shut: Vec<String> =
            reach.iter().filter(|a| !self.workers.listens(Some(**a))).map(|a| a.to_string()).collect();
        let open = match (self.workers.listens(None), shut.is_empty()) {
            (false, _) => "The port opens while a worker is paired or pairing.".to_string(),
            (true, true) => "Open now.".to_string(),
            (true, false) => format!("Not open on {}: another program may hold the port.", shut.join(", ")),
        };
        children.push(hint(open));
    }

    /// Workers, then remote UIs, then trusted networks, each under its heading.
    pub(crate) fn render_machines_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let now = now_ms();
        let workers = &self.model.workers;
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        for (at, worker) in workers.iter().enumerate() {
            let id = worker.id;
            let remove = ui::button(
                ("machine-remove", at),
                ui::Button::Ghost(ui::Face::Label("Remove".into())),
                ui::State::Rest,
            )
            .child(self.controls.mark(format!("machine-remove:{at}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                drop(this.dispatch(Action::WorkerRemove { worker: id }, this.input, window, cx));
            }));
            // A click opens its tasks under it, or closes them.
            let row = sidebar_row(("machine", at), false)
                .child(self.controls.mark(format!("machine:{at}")))
                .child(cut_text(worker.name.clone()).flex_1())
                .child(row_meta(state_text(worker, now)))
                .child(remove)
                .on_click(cx.listener(move |this, _, window, cx| {
                    drop(this.dispatch(Action::MachineOpen { worker: id }, this.input, window, cx));
                }));
            rows.push(row.into_any_element());
            rows.push(hint(detail_line(worker, now)));
            if self.model.machines_open.contains(&id) {
                let tasks = self.model.worker_tasks(id);
                if tasks.is_empty() {
                    rows.push(hint("No tasks on it."));
                }
                for task in tasks {
                    let group = task.state.group().map_or("", |g| g.title());
                    let line = div().flex().items_center().gap_2().pl_4().pr_2().text_xs();
                    let line = line.child(cut_text(task.title.clone()).flex_1()).child(row_meta(group));
                    // Only while the worker cannot have its job: a lost `Accepted` never runs it twice.
                    let id = task.id;
                    let here = self.model.run_here(id).then(|| {
                        ui::button(("machine-run-here", id as usize), ghost_label("Run here"), ui::State::Rest)
                            .child(self.controls.mark(format!("machine-run-here:{id}")))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                drop(this.dispatch(Action::RunHere { task: id }, this.input, window, cx));
                            }))
                    });
                    rows.push(line.children(here).into_any_element());
                }
            }
        }
        let add = ui::Button::Ghost(ui::Face::Label("Pair a worker…".into()));
        let pair =
            (self.model.pairing.is_none()).then(|| self.machines_button("machines:add", add, Action::MachinesPair, cx));
        let heading = div()
            .flex()
            .items_center()
            .justify_between()
            .child(self.machines_heading("machines:workers", "Workers", workers.len()))
            .children(pair);
        let mut children = vec![heading.into_any_element()];
        children.extend(self.model.pairing.as_ref().map(|p| self.render_pairing(p, cx)));
        if rows.is_empty() && self.model.pairing.is_none() {
            children.push(hint("None paired yet."));
        }
        children.extend(well(rows, 0.));
        children.push(self.machines_heading("machines:remote", "Remote UIs", 0));
        children.push(hint("None yet."));
        self.render_networks(&mut children, cx);
        let list = div().id("machines").flex_1().flex().flex_col().p_2().gap(px(2.)).overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(children);
        self.bars.tracked("machines", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
    }
}
