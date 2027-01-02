//! The Machines section (`workers` flag; `docs/ai/remote-workers/plan.md` §7): paired worker
//! machines, remote UIs and trusted networks, drawn from the model. Its controls are the user's.

use gpui::{
    AnyView, Context, IntoElement, MouseButton, ParentElement, SharedString, Styled, Window, div, prelude::*, px,
};
use ottospace_core::hosts::{Ask, Gh, HostId, Login, Vars, VarsDo};
use ottospace_core::load::{Heat, cores_text};
use ottospace_core::row_menu::MenuOf;
use ottospace_core::runner::RunnerId;
use ottospace_core::status_bar::bytes_text;
use ottospace_core::workers::{Access, Os, Pairing, Peer, State, Worker, WorkerId};
use ottospace_core::{Action, PaneId, progress, theme};
use ottospace_worker_core::policy::folds;

use crate::look::rgb;
use crate::own_sections::sub_heading;
use crate::{Tooltip, Workspace, cut_text, now_ms, row_meta, sidebar_row, ui, well, words};

use ottospace_link::code::{GROUP as CODE_GROUP, LEN as CODE_LEN};

fn ghost_label(text: &'static str) -> ui::Button {
    ui::Button::Ghost(ui::Face::Label(text.into()))
}

/// Connect, Compare, Done: the pairing's steps, `at` lit.
fn pair_steps(at: usize) -> gpui::Div {
    let step = |i: usize, name: &'static str| {
        let colour = if i == at { theme::TEXT } else { theme::MUTED };
        div()
            .text_size(px(theme::TEXT_XS))
            .text_color(rgb(colour))
            .when(i == at, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
            .child(name)
    };
    let arrow = || div().text_size(px(theme::TEXT_XS)).text_color(rgb(theme::MUTED)).child("→");
    div()
        .flex()
        .gap(px(theme::SPACE_2))
        .child(step(0, "Connect"))
        .child(arrow())
        .child(step(1, "Compare"))
        .child(arrow())
        .child(step(2, "Done"))
}

/// What a machine is, as a person says it: `Windows PC`, `Mac`.
fn machine_kind(os: Os) -> &'static str {
    match os {
        Os::Mac => "Mac",
        Os::Windows => "Windows PC",
        Os::Linux => "Linux PC",
    }
}

fn os_icon(os: Os) -> gpui::Svg {
    let path = match os {
        Os::Mac => "icons/os-mac.svg",
        Os::Windows => "icons/os-windows.svg",
        Os::Linux => "icons/os-linux.svg",
    };
    gpui::svg().path(path).flex_none().size(px(theme::ICON_SM)).text_color(rgb(theme::MUTED))
}

/// An agent's number among all machines': its machine's place, then its own. e.g. the second's Claude: 2.
pub(crate) fn agent_nth(at: usize, runner: RunnerId) -> usize {
    at * RunnerId::ALL.len() + RunnerId::ALL.iter().position(|r| *r == runner).unwrap_or(0)
}

/// A section's name under a machine: `Repos · 2`, then its `+`.
fn section(label: &str, count: Option<usize>, add: Option<gpui::Stateful<gpui::Div>>) -> gpui::AnyElement {
    let row = div().mt_1().min_h(px(crate::ROW)).pr_2().flex().items_center().justify_between();
    row.group("machine-section").child(sub_heading(label, count)).children(add).into_any_element()
}

/// What tasks there use, and whether it is signed in: `Claude  Signed in`. The caller adds its controls,
/// the last on a line of its own where the sidebar is too narrow.
fn sign_row(icon: &'static str, name: &'static str, (said, colour): (&'static str, theme::Token)) -> gpui::Div {
    let icon = gpui::svg().path(icon).flex_none().size(px(theme::ICON_SM)).text_color(rgb(theme::MUTED));
    // One width, so what each says lines up.
    let name = div().flex_none().w(px(46.)).text_size(px(theme::TEXT_ROW)).child(name);
    let said = cut_text(said).flex_1().text_xs().text_color(rgb(colour));
    let row = div().min_h(px(crate::ROW)).px_2().flex().flex_wrap().justify_end().items_center().gap_x_2();
    row.child(icon).child(name).child(said)
}

/// A worker's dot: green up, amber connecting or back soon, grey offline. Its word says it too.
fn state_colour(worker: &Worker, now: u64) -> theme::Token {
    match worker.state(now) {
        State::Online | State::Busy => theme::DONE,
        State::Connecting | State::Reconnecting => theme::WARNING,
        State::Offline { .. } => theme::MUTED,
    }
}

/// A machine's repositories and worktree buttons are numbered from its place times this: more than one lists.
const TREES_EACH: usize = 1_000;

/// A muted line under a heading: what is there when nothing is.
fn hint(text: impl Into<SharedString>) -> gpui::AnyElement {
    div().px_2().pb_1().text_xs().text_color(rgb(theme::MUTED)).child(text.into()).into_any_element()
}

/// The most a machine's name takes of its row.
const NAME_MOST: f32 = 120.;

/// Buttons under what they answer, wrapped where the sidebar is narrow.
fn acts_row(acts: Vec<gpui::AnyElement>) -> gpui::AnyElement {
    div().flex().flex_wrap().justify_end().gap_1().px_2().pb_1().children(acts).into_any_element()
}

/// Where what a closed machine says starts: past its chevron.
const UNDER_NAME: f32 = 18.;

/// A line under a repository in a machine's Repos: where its name starts.
fn deep(line: gpui::AnyElement) -> gpui::AnyElement {
    div().pl(px(UNDER_NAME)).child(line).into_any_element()
}

/// Why something failed, under its row or heading.
fn failed(why: &str) -> gpui::AnyElement {
    div().px_2().pb_1().text_xs().text_color(rgb(theme::ERROR)).child(why.to_string()).into_any_element()
}

/// What it is (`Windows PC · x86_64 · 8 cores`), or how long its jobs go on without this Mac. Its load is `load_line`'s.
fn detail_line(worker: &Worker, now: u64) -> String {
    let os = format!("{} · {}", machine_kind(worker.os), worker.arch);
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
        return match worker.host {
            Some(_) => format!("{os} · no repository there yet: clone one in its home folder, then Set up again"),
            None => format!("{os} · no folder shared yet: on {}, Add folder…", worker.name),
        };
    }
    // An older worker does not say its cores.
    match worker.vitals.as_ref().map(|v| v.cores.len()).filter(|n| up && *n > 0) {
        Some(n) => format!("{os} · {}", cores_text(n)),
        None => os,
    }
}

/// Its load now, while up: CPU and memory over a bar each, free disk. One line whatever they say: wrapped at
/// some figures and not others, it would move all under it.
fn load_line(worker: &Worker) -> Option<gpui::AnyElement> {
    let up = worker.link == ottospace_core::workers::Link::Up && worker.folders > 0;
    let v = worker.vitals.as_ref().filter(|_| up)?;
    let meter = |text: String, percent: u8| {
        let heat = Heat::of(percent);
        let colour = if heat == Heat::Pegged { theme::ERROR } else { theme::MUTED };
        // Quiet until it is busy.
        let fill = if matches!(heat, Heat::Busy | Heat::Pegged) { theme::heat(heat) } else { theme::BORDER_STRONG };
        let done = div().h_full().w(gpui::relative(f32::from(percent) / 100.)).bg(rgb(fill));
        div()
            .flex_auto()
            .flex_shrink_0()
            .text_color(rgb(colour))
            .child(text)
            .child(div().mt_1().h(px(2.)).bg(rgb(theme::BORDER)).child(done))
    };
    // Whole ones, for its room: `33/48 GB`.
    let gb = |bytes: u64| (bytes as f64 / (1u64 << 30) as f64).round();
    let memory = v.ram.map_or_else(|| format!("{}%", v.memory), |(used, all)| format!("{}/{} GB", gb(used), gb(all)));
    let line = div().flex().gap_x_2().whitespace_nowrap().px_2().pb_1().text_xs().text_color(rgb(theme::MUTED));
    let line = line
        .child(meter(format!("CPU {}%", v.cpu), v.cpu))
        .child(meter(format!("Mem {memory}"), v.memory))
        .children(v.disk.map(|(free, _)| cut_text(format!("{} free", bytes_text(free))).flex_auto()));
    let battery = v.on_battery.then(|| hint("On battery"));
    Some(div().child(line).children(battery).into_any_element())
}

/// Its state in a word, for the state: `online`, `busy`, `connecting`, `reconnecting`, `offline`.
pub(crate) fn state_word(worker: &Worker, now: u64) -> &'static str {
    worker.state(now).word()
}

/// A provider's machine's part of a row.
struct HostParts {
    /// Its question's buttons, or Connect…: with any, its state gives way.
    ends: Vec<gpui::AnyElement>,
    /// Its ⋯, not over a question.
    dots: Option<gpui::AnyElement>,
    /// The lines and buttons under it.
    under: Vec<gpui::AnyElement>,
    /// Open, what one of its sections says instead: a sign-in under way, under its row; clones, in Repos.
    signing: Option<(Login, Vec<gpui::AnyElement>)>,
    clones: Vec<gpui::AnyElement>,
    /// Whether a sign-in may be offered: nothing is asked or set up there.
    signs_in: bool,
}

impl Workspace {
    /// A heading, marked for tests (`machines:workers`), its count after it.
    fn machines_heading(&self, id: &str, label: &str, n: usize) -> gpui::AnyElement {
        // None: the label alone, never `· 0`.
        div()
            .child(sub_heading(label, (n > 0).then_some(n)))
            .child(self.controls.mark(id.to_string()))
            .into_any_element()
    }

    /// A button of the pane: its click is the user's act, refused in the core from anyone else.
    fn machines_button(&self, id: &str, kind: ui::Button, action: Action, cx: &mut Context<Self>) -> gpui::AnyElement {
        ui::button(gpui::SharedString::from(id.to_string()), kind, ui::State::Rest)
            .child(self.controls.mark(id.to_string()))
            .on_click(
                cx.listener(move |this, _, window, cx| drop(this.dispatch(action.clone(), this.input, window, cx))),
            )
            .into_any_element()
    }

    /// Pairing…, under way while the dialog lost the keys (a pane took them): back to it.
    fn pairing_resume(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let resume = ui::Button::Ghost(ui::Face::Label("Pairing… show it".into()));
        self.machines_button("machines:resume", resume, Action::FocusList, cx)
    }

    /// A button of the pairing dialog, its `keys` as caps: its click is the user's act.
    fn pair_action(
        &self,
        id: &'static str,
        kind: ui::Button,
        keys: &[&'static str],
        action: Action,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        ui::dialog::action(id, kind, keys, ui::State::Rest)
            .child(self.controls.mark(id))
            .on_click(
                cx.listener(move |this, _, window, cx| drop(this.dispatch(action.clone(), this.input, window, cx))),
            )
            .into_any_element()
    }

    /// The code as typed, in three groups of seven, each a box of dots (never the characters: the
    /// code stays out of pictures), the group being typed lit.
    fn code_groups(&self) -> gpui::Div {
        let typed = self.workers.code.len();
        let at = (typed / CODE_GROUP).min(2);
        let group = |g: usize| {
            let n = typed.saturating_sub(g * CODE_GROUP).min(CODE_GROUP);
            let dots: String = "•".repeat(n) + &"·".repeat(CODE_GROUP - n);
            div()
                .flex_1()
                .h(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(theme::RADIUS_MD))
                .border_1()
                .border_color(rgb(if g == at { theme::PRIMARY } else { theme::BORDER_STRONG }))
                .bg(rgb(theme::WELL))
                .text_size(px(theme::TEXT_SM))
                .text_color(rgb(if n > 0 { theme::TEXT } else { theme::MUTED }))
                .child(dots)
        };
        div().flex().gap(px(theme::SPACE_2)).children((0..3).map(group))
    }

    /// The digits to compare, large, a space between the halves.
    fn pair_digits(&self) -> gpui::Div {
        let digits = self.workers.digits.clone().unwrap_or_default();
        let (a, b) = digits.split_at(digits.len() / 2);
        div()
            .py(px(theme::SPACE_3))
            .flex()
            .justify_center()
            .rounded(px(theme::RADIUS_MD))
            .bg(rgb(theme::WELL))
            .border_1()
            .border_color(rgb(theme::BORDER))
            .text_size(px(40.))
            .child(format!("{a} {b}"))
    }

    /// What Allow there grants: a grant to run or write (or a line not known) always; the rest
    /// behind the disclosure.
    fn pair_allows(&self, peer: &Peer, cx: &mut Context<Self>) -> gpui::Div {
        let line = |text: &String, colour: theme::Token| {
            div().text_size(px(theme::TEXT_XS)).text_color(rgb(colour)).child(text.clone())
        };
        let kept = peer.policy.iter().filter(|l| !folds(l));
        let open = self.workers.details;
        let toggle = div()
            .id("machines:allows")
            .child(self.controls.mark("machines:allows"))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(theme::SPACE_1))
            .text_size(px(theme::TEXT_XS))
            .text_color(rgb(theme::MUTED))
            .child(ui::fold_mark(open).text_color(rgb(theme::MUTED)))
            .child("Everything else it allows")
            .on_click(cx.listener(|this, _, _, cx| {
                this.workers.details = !this.workers.details;
                cx.notify();
            }));
        let folded = peer.policy.iter().filter(|l| folds(l)).map(|l| line(l, theme::MUTED).pl_4());
        // Its own scroll: however many folders it shares, the digits and Pair stay in the window.
        let grants = div()
            .id("machines:grants")
            .max_h(px(200.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(theme::SPACE_1))
            .children(kept.map(|l| line(l, theme::TEXT)))
            .child(toggle)
            .children(open.then_some(folded).into_iter().flatten());
        div()
            .flex()
            .flex_col()
            .gap(px(theme::SPACE_1))
            .child(ui::dialog::summary(format!("If you allow, {} lets this Mac:", peer.name)))
            .child(grants)
    }

    /// The pairing, centred over the window while Machines shows: Connect (the address, the code),
    /// Compare (the digits, what it allows, Pair once the worker allowed), Done; or why not.
    pub(crate) fn render_pairing_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let pairing = self.model.pairing.as_ref()?;
        // Only while it has the keys: never over a terminal that takes the code typed.
        if !self.pairing_has_keys() {
            return None;
        }
        let ghost = |text: &str| ui::Button::Ghost(ui::Face::Label(SharedString::from(text.to_string())));
        let cancel = self.pair_action("machines:cancel", ghost("Cancel"), &["esc"], Action::MachinesPairCancel, cx);
        let reach = self.workers.reach(&self.model.workers_reach);
        let muted = |text: String| div().text_size(px(theme::TEXT_XS)).text_color(rgb(theme::MUTED)).child(text);
        let col = || div().flex().flex_col().gap(px(theme::SPACE_3));
        // (step: Connect, Compare, Done; or none when it failed), title, purpose, body, left, status, buttons.
        type Parts = (
            Option<usize>,
            String,
            Option<SharedString>,
            gpui::Div,
            Option<gpui::AnyElement>,
            Option<SharedString>,
            Vec<gpui::AnyElement>,
        );
        let parts: Parts = match pairing {
            Pairing::Code { error } => {
                let typed = self.workers.code.len();
                let waits = self.workers.pair_waits.is_some();
                // Continue: the code tried (a typo is said, the text kept), never sent by itself.
                let go = ui::dialog::action(
                    "machines:continue",
                    ui::Button::Primary("Continue".into()),
                    &["↵"],
                    ui::State::Rest,
                )
                .child(self.controls.mark("machines:continue"))
                .on_click(cx.listener(|this, _, window, cx| this.pair_code_enter(window, cx)))
                .into_any_element();
                let body = col().child(self.reach_line("machines:copy-pair", &reach, cx)).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(theme::SPACE_1_5))
                        .child(muted("The code the worker shows".into()))
                        .child(self.code_groups())
                        .children(
                            error
                                .clone()
                                .filter(|_| !waits)
                                .map(|e| div().text_size(px(theme::TEXT_XS)).text_color(rgb(theme::ERROR)).child(e)),
                        ),
                );
                let purpose = "On the worker: open Taloplex worker, pair with this Mac's address, then type the code it shows here.";
                (
                    Some(0),
                    "Pair a worker".into(),
                    Some(purpose.into()),
                    body,
                    None,
                    Some(match waits {
                        true => "Waiting for the Keychain…".into(),
                        false => format!("{typed} of {CODE_LEN}").into(),
                    }),
                    vec![cancel, go],
                )
            }
            Pairing::Waiting { .. } => {
                let body = col()
                    .child(self.reach_line("machines:copy-pair", &reach, cx))
                    .child(muted("Its window connects to this Mac; then both show six digits.".into()));
                (Some(0), "Waiting for the worker…".into(), None, body, None, None, vec![cancel])
            }
            Pairing::Compare { peer, allowed, .. } => {
                let reject = self.pair_action(
                    "machines:reject",
                    ghost("Doesn't match"),
                    &["esc"],
                    Action::MachinesPairCancel,
                    cx,
                );
                // No Pair before the worker's Allow: said instead. Then ⌘↵, as ↵ has just sent the code (`pair_key`).
                let (status, buttons) = match allowed {
                    false => (format!("Waiting for Allow on {}…", peer.name), Vec::new()),
                    true => (
                        format!("✓ Allowed on {}", peer.name),
                        vec![self.pair_action(
                            "machines:pair",
                            ui::Button::Primary("Pair".into()),
                            // Shown only in a list where it will act, its half second aside.
                            if self.model.pair_key(u64::MAX) { &["⌘", "↵"] } else { &[] },
                            Action::MachinesPairConfirm,
                            cx,
                        )],
                    ),
                };
                let body = col().child(self.pair_digits()).child(self.pair_allows(peer, cx));
                let purpose =
                    format!("{} · {}. Pair only if it shows the same six digits.", machine_kind(peer.os), peer.arch);
                (
                    Some(1),
                    format!("Does {} show these digits?", peer.name),
                    Some(purpose.into()),
                    body,
                    Some(reject),
                    Some(status.into()),
                    buttons,
                )
            }
            Pairing::Confirmed { peer } => {
                let body = col().child(self.pair_digits()).child(muted("Saving its key on both…".into()));
                (Some(2), format!("Pairing {}…", peer.name), None, body, None, None, Vec::new())
            }
            Pairing::Failed { why } => {
                let close =
                    self.pair_action("machines:close", ghost("Close"), &["esc"], Action::MachinesPairCancel, cx);
                let again = self.pair_action(
                    "machines:again",
                    ui::Button::Primary("Pair again".into()),
                    &["↵"],
                    Action::MachinesPair,
                    cx,
                );
                let body =
                    col().child(div().text_size(px(theme::TEXT_XS)).text_color(rgb(theme::ERROR)).child(why.clone()));
                (None, "Not paired".into(), None, body, None, None, vec![close, again])
            }
        };
        let (step, title, purpose, body, left, status, buttons) = parts;
        // Pair pressed, both are saving the key: no ×, a cancel then would leave it paired.
        let saving = matches!(pairing, Pairing::Confirmed { .. });
        let close = match saving {
            true => div().into_any_element(),
            false => ui::dialog::close("machines:dismiss", ui::State::Rest)
                .child(self.controls.mark("machines:dismiss"))
                .on_click(cx.listener(|this, _, window, cx| {
                    drop(this.dispatch(Action::MachinesPairCancel, this.input, window, cx))
                }))
                .into_any_element(),
        };
        let body = col().children(step.map(pair_steps)).child(body);
        let panel = ui::dialog::frame(
            ui::dialog::FORM,
            title,
            purpose,
            close,
            Some(body),
            ui::dialog::actions(left, status, buttons),
        );
        // A click beside it does nothing: a stray one never ends a pairing.
        let dim = div().id("machines-pair-backdrop").absolute().top_0().left_0().size_full();
        Some(
            dim.bg(crate::look::veil().opacity(ui::dialog::DIM))
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .child(panel)
                .into_any_element(),
        )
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
        // Every worker comes over SSH: none needs an address, so none missing is no fault.
        let workers = &self.model.workers;
        if !reach.is_empty() || workers.is_empty() || workers.iter().any(|w| w.host.is_none()) {
            children.push(div().px_2().pt_1().child(self.reach_line("machines:copy", &reach, cx)).into_any_element());
        }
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

    /// Provider `nth`'s machines: listed on the user's word, each one set up as a worker on their
    /// confirm. A row's number is its place in `hosted` (`Model::host_rows`).
    fn render_hosts(
        &self,
        (nth, key, provider): (usize, &str, &ottospace_core::settings::Provider),
        hosted: &[HostId],
        children: &mut Vec<gpui::AnyElement>,
        cx: &mut Context<Self>,
    ) {
        let hosts = &self.model.hosts;
        let none = Default::default();
        let listing = hosts.of.get(key).unwrap_or(&none);
        let list = listing.list.as_deref().unwrap_or_default();
        let label = match (listing.reading, &listing.list) {
            (true, _) => "Listing…",
            (false, None) => "Show machines",
            (false, Some(_)) => "Refresh",
        };
        let read = Action::HostsRead { provider: key.to_string() };
        let create = Ask::Create(key.to_string());
        let asking = hosts.asked.as_ref() == Some(&create);
        let new = Action::HostAsk { ask: Some(create.clone()) };
        let make = self.model.host_may(&create) && !asking;
        let make = make.then(|| self.machines_button(&format!("host-new:{nth}"), ghost_label("New…"), new, cx));
        let heading = div()
            .flex()
            .items_center()
            .justify_between()
            .child(self.machines_heading(&format!("host-heading:{nth}"), provider.title(key), list.len()))
            .child(div().flex().items_center().children(make).child(self.machines_button(
                &format!("host-list:{nth}"),
                ghost_label(label),
                read,
                cx,
            )));
        children.push(heading.into_any_element());
        // What will run, as the user wrote it: what it makes, and costs, is in it.
        if let Some(argv) = provider.create.as_ref().filter(|_| asking) {
            let (program, args) = argv.split_first().map_or(("", &[][..]), |(p, args)| (p.as_str(), args));
            let program = program.rsplit('/').next().unwrap_or(program);
            children.push(hint(format!("Makes a machine: {program} {}", args.join(" "))));
            let (no, yes) = (Action::HostAsk { ask: None }, Action::HostDo { ask: create });
            let buttons = div()
                .flex()
                .justify_end()
                .gap_1()
                .px_2()
                .pb_1()
                .child(self.machines_button(&format!("host-keep:{nth}"), ghost_label("Cancel"), no, cx))
                .child(self.machines_button(
                    &format!("host-create:{nth}"),
                    ui::Button::Primary("Create".into()),
                    yes,
                    cx,
                ));
            children.push(buttons.into_any_element());
        }
        if hosts.making.contains(key) {
            children.push(hint("Making one… it can take minutes. It is listed once it is there."));
        }
        if listing.list.is_none() {
            children.push(hint("Connect one over SSH and tasks can run there."));
        }
        children.extend(hosts.unmade.get(key).map(|why| failed(&format!("Not made: {why}"))));
        children.extend(listing.why.as_deref().map(failed));
        if listing.list.is_some() && list.is_empty() {
            children.push(hint("None listed."));
        }
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        for host in list {
            let Some(at) = hosted.iter().position(|id| *id == host.id) else { continue };
            // One set up: listed here too, what it offers in its worker's row, above.
            if let Some(worker) = self.model.host_worker(&host.id) {
                let tip = SharedString::from(worker.name.clone());
                let row = sidebar_row(("host", at), false)
                    .child(crate::home::dot(state_colour(worker, now_ms())))
                    .child(os_icon(worker.os))
                    .child(cut_text(worker.name.clone()).flex_1())
                    .child(row_meta("worker, above"))
                    .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone()))));
                rows.push(row.into_any_element());
                continue;
            }
            let menu = MenuOf::Host(host.id.clone());
            let HostParts { ends, dots, under, .. } = self.host_parts(&host.id, at, false, cx);
            let tip = SharedString::from(host.name.clone());
            let row = sidebar_row(("host", at), false)
                .child(crate::home::dot(if host.ready { theme::DONE } else { theme::MUTED }))
                .child(os_icon(host.os))
                .child(cut_text(host.name.clone()).flex_1())
                .when(ends.is_empty(), |r| r.child(row_meta(host.status.clone())))
                .children(ends)
                .children(dots)
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone()))))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_row_menu_at(menu.clone(), e.position, window, cx);
                    }),
                );
            rows.push(row.into_any_element());
            rows.extend(under);
        }
        children.extend(well(rows, 0.));
    }

    /// What machine `id` offers and says, numbered `at`: in its worker's row once set up, else in its own.
    /// `open`: that row is, so its sections say who is signed in.
    fn host_parts(&self, id: &HostId, at: usize, open: bool, cx: &mut Context<Self>) -> HostParts {
        let hosts = &self.model.hosts;
        let known = self.model.host_known(id);
        let name = known.as_ref().map_or(id.id.as_str(), |host| host.name.as_str());
        let ask = |ask: Ask| Action::HostAsk { ask: Some(ask) };
        let worker = self.model.host_worker(id);
        let under = hosts.connecting.as_ref().filter(|(at, _)| at == id).map(|(_, stage)| *stage);
        let connect = Ask::Connect(id.clone());
        let delete = Ask::Delete(id.clone());
        let asked = hosts.asked.as_ref() == Some(&connect);
        let ending = hosts.asked.as_ref() == Some(&delete);
        let access = match &hosts.asked {
            Some(ask @ Ask::Access(of, ..)) if of == id => Some(ask),
            _ => None,
        };
        let going = hosts.deleting.as_ref() == Some(id);
        let unfit = known.as_ref().and_then(|host| ottospace_core::hosts::unfit(host, worker, now_ms()));
        let button = |kind, look, action, cx: &mut Context<Self>| self.machine_act(kind, at, look, action, cx);
        let logins = self.model.host_logins(id);
        let unsigned =
            hosts.signed.get(id).is_some_and(|s| s.runners.get(&RunnerId::DEFAULT) == Some(&false)) && worker.is_some();
        let signing = hosts.signing.as_ref().filter(|s| s.host == *id);
        // Its menu's acts ask, as a worker's Unpair….
        let menu = MenuOf::Host(id.clone());
        let more = (!self.model.menu_items(&menu).is_empty())
            .then(|| self.row_dots(("host-more", at), format!("host-more:{at}"), menu.clone(), cx).into_any_element());
        let ends = match (under, asked) {
            (Some(_), _) => Vec::new(),
            _ if going => Vec::new(),
            _ if ending => vec![
                button("host-delete", ui::Button::Danger("Delete".into()), Action::HostDo { ask: delete }, cx),
                button("host-cancel", ghost_label("Keep"), Action::HostAsk { ask: None }, cx),
            ],
            // Under its words: three do not fit beside its name.
            _ if access.is_some() => Vec::new(),
            (None, true) => vec![
                button("host-cancel", ghost_label("Cancel"), Action::HostAsk { ask: None }, cx),
                button(
                    "host-connect",
                    ui::Button::Primary("Connect".into()),
                    Action::HostDo { ask: connect.clone() },
                    cx,
                ),
            ],
            (None, false) if worker.is_none() && self.model.host_may(&connect) => {
                vec![button("host-ask", ghost_label("Connect…"), ask(connect.clone()), cx)]
            }
            _ => Vec::new(),
        };
        let dots = more.filter(|_| !asked && !ending && access.is_none());
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        let said = match (under, asked) {
            (Some(stage), _) => Some(stage.words().to_string()),
            _ if going => Some("Deleting it…".to_string()),
            _ if ending => Some(match worker.map(|w| self.model.worker_tasks(w.id).len()) {
                Some(1) => format!("Deletes {name} for good, with all on it: 1 task there is not done."),
                Some(n) if n > 1 => {
                    format!("Deletes {name} for good, with all on it: {n} tasks there are not done.")
                }
                _ => format!("Deletes {name} for good, with all on it."),
            }),
            (None, true) => Some(format!(
                "Installs the Taloplex worker on {name} over SSH and shares the repositories in its home folder. \
                 Tasks run there as you, with the sign-ins it holds."
            )),
            // `access_rows` says it.
            _ if access.is_some() => None,
            (None, false) if hosts.granting.as_ref() == Some(id) => {
                Some("Changing what agents there may do…".to_string())
            }
            // Its rows say it.
            (None, false) if hosts.cloning.as_ref() == Some(id) => None,
            // Said above.
            (None, false) if signing.is_some() => None,
            (None, false) if unsigned && !open => {
                Some("Claude is not signed in there: its tasks cannot run yet.".to_string())
            }
            (None, false) => match (worker, unfit) {
                // Its row's tooltip, or its state, says it.
                (Some(_), _) | (None, Some("not running")) => None,
                (None, unfit) => unfit.map(str::to_string),
            },
        };
        let free = !asked && !ending && access.is_none() && under.is_none();
        // Beside a clone's words, not in their place.
        let signs = signing.filter(|_| free).map(|s| match (s.login, &s.code) {
            _ if s.failed => "Not signed in: its terminal says why. Close it to try again.".to_string(),
            (Login::GitHub, Some(code)) => {
                format!("Signing in to GitHub… Enter {code} on its page; this ends by itself once you have.")
            }
            (Login::GitHub, None) => "Signing in to GitHub… Asking for a code.".to_string(),
            (login, _) => format!("Signing in to {}… Finish in the terminal opened, which then closes.", login.name()),
        });
        // Beside whatever else its row says or asks.
        let opening = (hosts.opening.as_ref() == Some(id)).then(|| "Opening your editor…".to_string());
        // Each other runner signed out: only its own tasks wait on it.
        let others = logins.iter().filter(|_| free && !open).filter_map(|login| match login {
            Login::Runner(runner) if *runner != RunnerId::DEFAULT => {
                Some(format!("{} is not signed in there: its tasks cannot run yet.", login.name()))
            }
            _ => None,
        });
        rows.extend(opening.into_iter().chain(said).chain(others).map(hint));
        let mut signs: Vec<_> = signs.map(hint).into_iter().collect();
        if free && signing.is_some_and(|s| s.code.is_some()) {
            signs.push(acts_row(vec![
                button("host-code", ghost_label("Copy code"), Action::HostSignHelp { copy: true }, cx),
                button("host-page", ghost_label("Open GitHub"), Action::HostSignHelp { copy: false }, cx),
            ]));
        }
        let mut acts = Vec::new();
        // One an older ottospace installed lacks what these need.
        if worker.is_some_and(|w| w.older()) && self.model.host_may(&connect) {
            acts.push(button("host-ask", ghost_label("Set up again…"), ask(connect), cx));
        }
        // Closed, its agents' alone: GitHub's is only for private repositories, so it waits in Resources.
        for login in logins.iter().filter(|login| !open && **login != Login::GitHub) {
            acts.extend(self.sign_in(id, at, *login, format!("{}…", login.title()), cx));
        }
        if let Some(ask) = access.filter(|_| !open) {
            rows.extend(self.access_rows(at, ask, cx).into_iter().flatten());
        }
        let vars = hosts.vars.as_ref().filter(|v| free && v.host == *id);
        if let Some(vars) = vars {
            rows.extend(self.render_vars(vars, name, at, cx));
        }
        let signs_in = free && vars.is_none();
        if !acts.is_empty() && signs_in {
            rows.push(acts_row(acts));
        }
        let why = hosts.failed.as_ref().filter(|(at, _)| at == id && under.is_none());
        rows.extend(why.map(|(_, why)| failed(why)));
        let mut clones = match free && hosts.cloning.as_ref() == Some(id) {
            true => self.render_clones(id, cx),
            false => Vec::new(),
        };
        // By its name on GitHub: the folder's there may be another (`app-2`), so no row of Repos is marked.
        let landed = hosts.cloned.as_ref().filter(|(at, _)| at == id && under.is_none());
        clones.extend(landed.map(|(_, names)| hint(format!("✓ Cloned {}", names.join(", ")))));
        let why = hosts.unclonable.as_ref().filter(|(at, _)| at == id && under.is_none());
        clones.extend(why.map(|(_, why)| failed(why)));
        let signing = signing.map(|s| (s.login, signs));
        if open {
            return HostParts { ends, dots, under: rows, signing, clones, signs_in };
        }
        let under = signing.into_iter().flat_map(|(_, signs)| signs).chain(rows).chain(clones).collect();
        HostParts { ends, dots, under, signing: None, clones: Vec::new(), signs_in }
    }

    /// Sign in to `login` on machine `id`, numbered `at`, if it is offered.
    fn sign_in(
        &self,
        id: &HostId,
        at: usize,
        login: Login,
        label: String,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let nth = self.model.host_logins(id).iter().position(|l| *l == login)?;
        let kind = ["host-sign-in", "host-sign-in-too"].get(nth)?;
        // The default runner's tasks need it; the others are for who uses them.
        let look = match login {
            Login::Runner(RunnerId::DEFAULT) => ui::Button::Primary(label.into()),
            _ => ui::Button::Ghost(ui::Face::Label(label.into())),
        };
        Some(self.machine_act(kind, at, look, Action::HostSignIn { host: id.clone(), login }, cx))
    }

    /// The question of `ask`, an agent's new level: what it means, Cancel and its yes.
    fn access_rows(&self, at: usize, ask: &Ask, cx: &mut Context<Self>) -> Option<[gpui::AnyElement; 2]> {
        let Ask::Access(id, runner, to) = ask else { return None };
        let why = self.model.host_worker(id)?.level_asks(*runner, *to)?;
        let yes = match to {
            Access::Full => "Give full access".to_string(),
            to => format!("Change to {}", to.title()),
        };
        let give = Action::HostDo { ask: ask.clone() };
        let acts = vec![
            self.machine_act("host-cancel", at, ghost_label("Cancel"), Action::HostAsk { ask: None }, cx),
            self.machine_act("host-access-yes", at, ui::Button::Danger(yes.into()), give, cx),
        ];
        Some([hint(why), acts_row(acts)])
    }

    /// The menu of the level of the agent numbered `nth` (`agent_nth`).
    pub(crate) fn access_menu(&self, nth: usize) -> Option<MenuOf> {
        let host = self.model.workers.get(nth / RunnerId::ALL.len())?.host.clone()?;
        Some(MenuOf::Access(host, RunnerId::ALL[nth % RunnerId::ALL.len()]))
    }

    /// Machine `at`'s Coding agents: each signed in or not, and what it may do unasked, a click to change it.
    fn render_agents(
        &self,
        worker: &Worker,
        at: usize,
        host: Option<(&HostId, usize)>,
        signs_in: bool,
        signing: &mut Option<(Login, Vec<gpui::AnyElement>)>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let signed = host.and_then(|(id, _)| self.model.hosts.signed.get(id));
        // What its worker runs, as it said at its start; what is installed, as SSH says.
        let runs = |r: &RunnerId| worker.runners.contains(r);
        let found = |r: &RunnerId| signed.is_some_and(|s| s.runners.contains_key(r));
        if !RunnerId::ALL.iter().any(|r| runs(r) || found(r)) {
            return worker.no_agent().map(hint).into_iter().collect();
        }
        let heard = worker.link == ottospace_core::workers::Link::Up || !worker.runners.is_empty();
        let mut rows = vec![section("Coding agents", None, None)];
        for runner in RunnerId::ALL {
            let (icon, name) = (runner.spec().icon, Login::Runner(runner).name());
            let not = match (runs(&runner), found(&runner)) {
                (false, false) => Some("Not installed"),
                // Installed since its worker started.
                (false, true) if heard => Some("Set up again to use it"),
                _ => None,
            };
            if let Some(not) = not {
                let row = sign_row(icon, name, (not, theme::MUTED));
                rows.push(row.text_color(rgb(theme::MUTED)).into_any_element());
                continue;
            }
            let said = match signed.and_then(|s| s.runners.get(&runner)) {
                Some(true) => ("Signed in", theme::MUTED),
                Some(false) => ("Not signed in", theme::WARNING),
                // One paired by hand is not asked.
                None => ("", theme::MUTED),
            };
            let access = worker.access(runner);
            let colour = if access == Access::Full { theme::WARNING } else { theme::MUTED };
            let menu = host.map(|(id, _)| MenuOf::Access(id.clone(), runner));
            // None while its question shows, or its machine is away.
            let level = match menu.filter(|menu| !self.model.menu_items(menu).is_empty()) {
                Some(menu) => Some({
                    let nth = agent_nth(at, runner);
                    ui::button(("host-access", nth), ghost_label(access.title()), ui::State::Rest)
                        .text_color(rgb(colour))
                        .gap_1()
                        .child(ui::fold_mark(true).text_color(rgb(colour)))
                        .child(self.controls.mark(format!("host-access:{nth}")))
                        .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("What it may do unasked".into()))))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_row_menu(menu.clone(), false, window, cx);
                        }))
                        .into_any_element()
                }),
                // Not heard from since a restart: its level is not known.
                None => runs(&runner).then(|| row_meta(access.title()).text_color(rgb(colour)).into_any_element()),
            };
            let login = Login::Runner(runner);
            let sign =
                host.filter(|_| signs_in).and_then(|(id, nth)| self.sign_in(id, nth, login, "Sign in…".into(), cx));
            // Its button says it: with the level beside it, both do not fit.
            let said = if sign.is_some() { ("", theme::MUTED) } else { said };
            rows.push(sign_row(icon, name, said).children(level).children(sign).into_any_element());
            rows.extend(signing.take_if(|(of, _)| *of == login).into_iter().flat_map(|(_, signs)| signs));
            if let (Some((id, nth)), Some(ask @ Ask::Access(of, about, _))) = (host, &self.model.hosts.asked)
                && (of, *about) == (id, runner)
            {
                rows.extend(self.access_rows(nth, ask, cx).into_iter().flatten());
            }
        }
        rows
    }

    /// Machine `id`'s Resources: what its tasks can use beside its repositories. GitHub, once it said.
    fn render_resources(
        &self,
        (id, nth): (&HostId, usize),
        signs_in: bool,
        signing: &mut Option<(Login, Vec<gpui::AnyElement>)>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let Some(github) = self.model.hosts.signed.get(id).and_then(|s| s.github) else { return Vec::new() };
        // Muted: only private repositories need it.
        let said = match github {
            Gh::In => "Signed in",
            Gh::Out => "Not signed in",
            Gh::Absent => "gh not installed",
        };
        let sign = signs_in.then(|| self.sign_in(id, nth, Login::GitHub, "Sign in…".into(), cx)).flatten();
        let row = sign_row("icons/github.svg", "GitHub", (said, theme::MUTED)).id(("machine-github", nth));
        let row = row.children(sign).tooltip(|_, cx| {
            AnyView::from(cx.new(|_| Tooltip("Tasks there use your private repositories as you".into())))
        });
        let mut rows = vec![section("Resources", None, None), row.into_any_element()];
        rows.extend(signing.take_if(|(of, _)| *of == Login::GitHub).into_iter().flat_map(|(_, signs)| signs));
        rows
    }

    /// Machine `at`'s Tasks: rows as in Tasks, or New task.
    fn render_machine_tasks(
        &self,
        worker: WorkerId,
        at: usize,
        now: u64,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let tasks = self.model.tasks_there(worker, now);
        let may = self.model.takes_new_task(worker);
        let control = format!("machine-new:{at}");
        let new = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
            this.machine_new_task(worker, window, cx);
        };
        if tasks.is_empty() {
            let row = may.then(|| {
                self.empty_row(control, "New task", None, false)
                    .on_click(cx.listener(move |this, _, window, cx| new(this, window, cx)))
                    .into_any_element()
            });
            return vec![section("Tasks", None, None), row.unwrap_or_else(|| hint("No tasks."))];
        }
        let look = ("icons/plus.svg", "New task here");
        let add = may.then(|| self.quiet_icon_word(control, look, ("machine-section", false), new, cx));
        let mut rows = vec![section("Tasks", Some(tasks.len()), add)];
        for row in tasks {
            let id = row.id;
            let Some(task) = self.model.tasks.get(id) else { continue };
            // As in Tasks: a click opens it, a right click its menu.
            rows.push(self.task_row_body(task, &row, false, cx).into_any_element());
            // Only while the worker cannot have its job: a lost `Accepted` never runs it twice.
            let here = self.model.run_here(id).then(|| {
                ui::button(("machine-run-here", id as usize), ghost_label("Run here"), ui::State::Rest)
                    .child(self.controls.mark(format!("machine-run-here:{id}")))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        drop(this.dispatch(Action::RunHere { task: id }, this.input, window, cx));
                    }))
            });
            rows.extend(here.map(|b| div().flex().justify_end().px_2().child(b).into_any_element()));
        }
        rows
    }

    /// A machine's desktop in its pane, or why it is not there yet.
    pub(crate) fn desktop_body(&self, id: PaneId, host: &HostId, cx: &mut Context<Self>) -> gpui::AnyElement {
        use crate::workers::desktop::Shown;
        let name = self.model.host_name(host);
        let words = match self.workers.desks.shown(host) {
            // Its address is not said, should no page be drawn: its secret is in it.
            Some(Shown::Up(_)) => {
                return match self.web.stopped(id) {
                    Some(stop) => self.page_stop_body(Some(id), None, stop, cx),
                    None => self.web_body(id, "", cx),
                };
            }
            Some(Shown::Opening(None)) => format!("Opening {name}'s desktop…"),
            Some(Shown::Opening(Some(why))) => format!("{name}'s desktop: {why}. Trying again…"),
            None => format!("{name} is not connected: its desktop opens once it is."),
        };
        div().p_3().text_sm().text_color(rgb(theme::MUTED)).child(words).into_any_element()
    }

    /// The clones asked for on `id`: the one on its way (how far, the command, git's last line), then each
    /// waiting, with × to take it off.
    fn render_clones(&self, id: &HostId, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let hosts = &self.model.hosts;
        let said = &hosts.clone_said;
        let line = || div().flex().items_center().gap_2().px_2().text_xs();
        let mono = |text: String| {
            let text = cut_text(text).font_family(crate::terminal::font_family());
            line().text_color(rgb(theme::MUTED)).child(text.flex_1()).into_any_element()
        };
        let mut rows = Vec::new();
        for (n, remote) in hosts.clones.iter().enumerate() {
            let name = cut_text(remote.slug()).flex_1();
            if n > 0 {
                let off = Action::HostUnclone { host: id.clone(), remote: remote.clone() };
                let off = self.machine_act("host-unclone", remote.key() as usize, ghost_label("×"), off, cx);
                let row = line().text_color(rgb(theme::MUTED)).child(name).child(row_meta("waiting"));
                rows.push(row.child(off).into_any_element());
                continue;
            }
            let percent = ottospace_core::clone::percent(&said.line);
            let state = percent.map_or("cloning…".to_string(), |n| format!("cloning · {n}%"));
            rows.push(line().child(name).child(row_meta(state)).into_any_element());
            if let Some(percent) = percent {
                let done = div().h_full().w(gpui::relative(f32::from(percent) / 100.)).bg(rgb(theme::PRIMARY));
                let bar = div().h(px(2.)).w_full().bg(rgb(theme::BORDER)).child(done);
                rows.push(div().px_2().py_1().child(bar).into_any_element());
            }
            if !said.command.is_empty() {
                rows.push(mono(format!("$ {}", said.command)));
            }
            rows.push(match said.line.is_empty() {
                true => hint("Starting… a large repository can take minutes."),
                false => div().pb_1().child(mono(said.line.clone())).into_any_element(),
            });
        }
        rows
    }

    /// A machine's variables under its row: each name with Remove, and the ways to add more.
    fn render_vars(&self, vars: &Vars, name: &str, at: usize, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let act = |does| Action::HostVars { host: vars.host.clone(), does };
        let mut rows = vec![hint(format!(
            "Variables: every task started on {name} from now on gets them, and its agent can read them."
        ))];
        for (n, var) in vars.names.iter().flatten().enumerate() {
            let remove = act(VarsDo::Remove(var.clone()));
            let row = div().flex().items_center().gap_1().px_2().text_xs().child(crate::cut_text(var.clone()).flex_1());
            let remove =
                (!vars.busy).then(|| self.machine_act("host-var-remove", n, ghost_label("Remove"), remove, cx));
            rows.push(row.children(remove).into_any_element());
        }
        let said = match (&vars.names, vars.busy) {
            // The panel hides them by itself.
            (_, true) if vars.picks => Some("Choose a file (⌘⇧. shows hidden ones, as .env): it is sent at once."),
            (None, true) => Some("Reading them…"),
            (_, true) => Some("Changing them…"),
            (Some(names), false) if names.is_empty() => Some("None yet. Copy NAME=value lines, then paste them here."),
            _ => None,
        };
        rows.extend(said.map(|said| hint(said.to_string())));
        rows.extend(vars.why.as_ref().map(|why| failed(why)));
        let mut acts = Vec::new();
        if !vars.busy {
            acts.push(self.machine_act("host-var-paste", at, ghost_label("Paste"), act(VarsDo::Paste), cx));
            acts.push(self.machine_act("host-var-import", at, ghost_label("Import .env…"), act(VarsDo::Import), cx));
        }
        acts.push(self.machine_act("host-var-done", at, ghost_label("Done"), Action::HostVarsClose, cx));
        rows.push(acts_row(acts));
        rows
    }

    /// Machine `at`'s Repos: the repositories a task can work in there, each opening to its worktrees, over its
    /// `clones`. Empty: it shares none, and takes none. One paired by hand shares any folder.
    /// `host`: its provider's machine and that one's place among them, which number its + as its other controls.
    fn render_shared(
        &self,
        worker: &Worker,
        at: usize,
        host: Option<(&HostId, usize)>,
        clones: Vec<gpui::AnyElement>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let id = worker.id;
        let repos = self.model.machine_repos(id);
        let adds = host.filter(|(host, _)| self.model.host_adds(host));
        if repos.is_empty() && worker.folders == 0 && adds.is_none() {
            return clones;
        }
        let trees = self.model.trees.get(&id);
        let list = trees.and_then(|t| t.list.as_deref());
        let what = if worker.host.is_some() { "Repos" } else { "Folders" };
        let total = repos.len().max(worker.folders);
        // One no tag can name is only counted till its worktrees are read.
        let more = total - repos.len();
        let add = adds.map(|(host, nth)| {
            let host = host.clone();
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                drop(this.dispatch(Action::HostClone { host: host.clone() }, this.input, window, cx));
            };
            let look = ("icons/plus.svg", "Add repo…");
            self.quiet_icon_word(format!("host-clone:{nth}"), look, ("machine-section", false), click, cx)
        });
        let mut rows = vec![section(what, Some(total), add)];
        for (n, repo) in repos.into_iter().enumerate() {
            let shown = self.model.repo_open(id, &repo);
            let count = list.map(|list| list.iter().filter(|t| t.alias == repo).count());
            let fact = count.map(|n| if n == 1 { "1 worktree".to_string() } else { format!("{n} worktrees") });
            let nth = at * TREES_EACH + n;
            let fold = Action::MachineRepos { worker: id, repo: repo.clone() };
            let head = sidebar_row(("machine-repo", nth), false)
                .child(self.controls.mark(format!("machine-repo:{nth}")))
                .child(div().w(px(theme::ICON_SM)).flex_none().child(ui::fold_cell(shown)))
                .child(cut_text(repo.clone()).flex_1())
                .children(fact.map(row_meta))
                .on_click(cx.listener(move |this, _, window, cx| {
                    drop(this.dispatch(fold.clone(), this.input, window, cx));
                }));
            rows.push(head.into_any_element());
            if shown {
                let none = match (list, trees.is_some_and(|t| t.reading)) {
                    (Some(_), _) => "No worktrees.",
                    (None, true) => "Reading its worktrees…",
                    (None, false) if worker.link == ottospace_core::workers::Link::Up => "Not read.",
                    (None, false) => "Its worktrees are listed once it is connected.",
                };
                let under = self.render_trees(id, at, &repo, cx);
                if under.is_empty() {
                    rows.push(deep(hint(none)));
                }
                rows.extend(under);
            }
        }
        rows.extend((more > 0).then(|| deep(hint(format!("+ {more} more")))));
        rows.extend(trees.and_then(|t| t.why.as_deref()).map(failed));
        rows.extend(clones);
        rows
    }

    /// What a click on the repository numbered `nth` does (`render_shared`).
    pub(crate) fn repo_fold(&self, nth: usize) -> Option<Action> {
        let worker = self.model.workers.get(nth / TREES_EACH)?.id;
        let repo = self.model.machine_repos(worker).into_iter().nth(nth % TREES_EACH)?;
        Some(Action::MachineRepos { worker, repo })
    }

    /// The worktrees tasks got in `repo` on machine `at`: each with what only it holds, and Remove… once its
    /// task is done.
    fn render_trees(&self, worker: WorkerId, at: usize, repo: &str, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let list = self.model.trees.get(&worker).and_then(|t| t.list.as_deref()).unwrap_or_default();
        let mut rows = Vec::new();
        for (n, tree) in list.iter().enumerate().filter(|(_, tree)| tree.alias == repo) {
            let nth = at * TREES_EACH + n;
            let asked = self.model.tree_asked(worker) == Some((&tree.alias, &tree.name));
            let ask = Ask::Tree(worker, tree.alias.clone(), tree.name.clone());
            let button = |kind, look, action, cx: &mut Context<Self>| self.machine_act(kind, nth, look, action, cx);
            let may = !asked && self.model.tree_may_go(worker, &tree.alias, &tree.name);
            let more = Action::HostAsk { ask: Some(ask.clone()) };
            let remove = may.then(|| {
                let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                    drop(this.dispatch(more.clone(), this.input, window, cx));
                };
                let word = self.word(format!("tree-ask:{nth}"), ("Remove…", "Removes this folder there"), click, cx);
                words::words("machine-tree", self.model.sneak.is_some()).top_0().bottom_0().items_center().child(word)
            });
            let says = self.model.tree_words(worker, tree);
            let tip = SharedString::from(format!("{} · {says}", tree.title()));
            // As a checkout's in Repos: its dot (lit while an agent is in it), its branch, one fact.
            let row = sidebar_row(("machine-tree", nth), false)
                .group("machine-tree")
                .cursor_default()
                .child(crate::home::dot(if tree.busy { theme::RUNNING } else { theme::BORDER_STRONG }))
                .child(cut_text(tree.title().to_string()).flex_1())
                // Cut before the branch is: the tooltip has it whole.
                .child(cut_text(says).max_w(gpui::relative(0.5)).text_xs().text_color(rgb(theme::MUTED)))
                .children(remove)
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone()))));
            rows.push(ui::nested(row, 1).into_any_element());
            if asked {
                rows.push(deep(hint(tree.goes())));
                let keep = button("tree-keep", ghost_label("Keep"), Action::HostAsk { ask: None }, cx);
                let yes = ui::Button::Danger("Remove".into());
                let yes = button("tree-remove", yes, Action::HostDo { ask }, cx);
                let line = div().flex().justify_end().gap_1().px_2().pb_1();
                rows.push(line.child(keep).child(yes).into_any_element());
            }
        }
        rows
    }

    /// The question of the worktree button numbered `nth` (`render_trees`).
    pub(crate) fn tree_ask(&self, nth: usize) -> Option<Ask> {
        let worker = self.model.workers.get(nth / TREES_EACH)?.id;
        let tree = self.model.trees.get(&worker)?.list.as_ref()?.get(nth % TREES_EACH)?;
        Some(Ask::Tree(worker, tree.alias.clone(), tree.name.clone()))
    }

    /// Machine `at`'s +, on hover: the new-task box with it picked.
    fn new_task_button(&self, worker: WorkerId, at: usize, cx: &mut Context<Self>) -> gpui::Div {
        let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
            this.machine_new_task(worker, window, cx);
        };
        let icon = self.icon_word(format!("machine-task:{at}"), ("icons/plus.svg", "New task here"), click, cx);
        // Left of ⋯, as a repository's are of its →.
        words::words("machine", self.model.sneak.is_some()).right(px(28.)).top_0().bottom_0().items_center().child(icon)
    }

    /// A machine row's button: its act alone, never the row's click too.
    fn machine_act(
        &self,
        kind: &'static str,
        at: usize,
        look: ui::Button,
        action: Action,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        ui::button((kind, at), look, ui::State::Rest)
            .child(self.controls.mark(format!("{kind}:{at}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                drop(this.dispatch(action.clone(), this.input, window, cx));
            }))
            .into_any_element()
    }

    /// Workers, then remote UIs, then trusted networks, each under its heading.
    pub(crate) fn render_machines_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let now = now_ms();
        let workers = &self.model.workers;
        let mut machines: Vec<gpui::AnyElement> = Vec::new();
        let hosted = self.model.host_rows();
        for (at, worker) in workers.iter().enumerate() {
            let id = worker.id;
            // A provider's machine: what it offers is in this one row.
            let host = worker.host.as_ref().and_then(|h| Some((h, hosted.iter().position(|row| row == h)?)));
            // Its menu's Unpair… asks here: Unpair, or Keep.
            let ask = Some(Ask::Remove(id));
            let removing = self.model.hosts.asked == ask;
            let menu = host.map_or(MenuOf::Machine(id), |(host, _)| MenuOf::Host(host.clone()));
            let open = self.model.machines_open.contains(&id);
            let (mut under, mut signing, mut clones, mut signs_in) = (Vec::new(), None, Vec::new(), false);
            let mut asks = removing;
            let ends: Vec<gpui::AnyElement> = if removing {
                vec![
                    self.machine_act("machine-keep", at, ghost_label("Keep"), Action::HostAsk { ask: None }, cx),
                    self.machine_act(
                        "machine-remove",
                        at,
                        ui::Button::Danger("Unpair".into()),
                        Action::HostDo { ask: Ask::Remove(id) },
                        cx,
                    ),
                ]
            } else if let Some((host, at)) = host {
                let parts = self.host_parts(host, at, open, cx);
                (under, signing, clones, signs_in) = (parts.under, parts.signing, parts.clones, parts.signs_in);
                asks = !parts.ends.is_empty();
                parts.ends.into_iter().chain(parts.dots).collect()
            } else {
                let dots = self.row_dots(("machine-more", at), format!("machine-more:{at}"), menu.clone(), cx);
                vec![dots.into_any_element()]
            };
            let tip = SharedString::from(match worker.full() {
                true => format!("{} · full access: a task tagged %{0} runs there unasked", worker.name),
                false => format!("{} · a task tagged %{0} runs there", worker.name),
            });
            let new = (!asks && self.model.takes_new_task(id)).then(|| self.new_task_button(id, at, cx));
            // Cut before the name is: `atlas  paired · conn…`. The name gives way only once this is gone.
            let mut state = cut_text(worker.state_text(now)).text_xs().text_color(rgb(theme::MUTED));
            state.style().flex_shrink = Some(1_000.);
            // A click opens all of it under it, or closes it: a heading, as a repository's name in Repos.
            let row = sidebar_row(("machine", at), false)
                .group("machine")
                .when(at > 0, |d| d.mt_1())
                .child(self.controls.mark(format!("machine:{at}")))
                .child(ui::fold_cell(open))
                .child(crate::home::dot(state_colour(worker, now)))
                .child(os_icon(worker.os))
                .child(cut_text(worker.name.clone()).max_w(px(NAME_MOST)))
                .child(div().flex_1())
                // Confirming, the state gives way so the name and both buttons fit.
                .children((!asks).then_some(state))
                .children(ends)
                .children(new)
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone()))))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_row_menu_at(menu.clone(), e.position, window, cx);
                    }),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    drop(this.dispatch(Action::MachineOpen { worker: id }, this.input, window, cx));
                }));
            machines.push(row.into_any_element());
            // Closed: only what is wrong, asked or under way, and its tasks counted.
            let mut rows: Vec<gpui::AnyElement> = Vec::new();
            let up = worker.link == ottospace_core::workers::Link::Up;
            if open || worker.lease_left(now).is_some() || (up && worker.folders == 0) {
                rows.push(hint(detail_line(worker, now)));
            }
            rows.extend(load_line(worker).filter(|_| open));
            // Its SSH forward down: why, not only that it is offline.
            let down = worker.host.as_ref().filter(|_| worker.link != ottospace_core::workers::Link::Up);
            let port = self.model.workers_reach.port();
            if let Some(host) = down.filter(|h| !self.model.workers_reach.providers.contains_key(&h.provider)) {
                rows.push(hint(format!("SSH: no {:?} in the settings' workers.providers.", host.provider)));
            } else if down.is_some() && !self.workers.listens(Some(crate::workers::loopback(port))) {
                rows.push(hint(format!("SSH: port {port} is not open on this Mac: another program may hold it.")));
            }
            rows.extend(
                down.and_then(|host| self.workers.hosts.why(host))
                    .map(|why| hint(format!("SSH: {}", why.trim_start_matches("ssh: ")))),
            );
            // Listed as down: its provider's word for it.
            let status = down.and_then(|h| self.model.hosts.find(h)).filter(|h| !h.ready);
            rows.extend(status.map(|h| hint(format!("Its provider says: {}.", h.status))));
            rows.extend(under);
            if open {
                rows.extend(self.render_agents(worker, at, host, signs_in, &mut signing, cx));
                rows.extend(self.render_machine_tasks(id, at, now, cx));
                rows.extend(self.render_shared(worker, at, host, clones, cx));
                rows.extend(host.into_iter().flat_map(|host| self.render_resources(host, signs_in, &mut signing, cx)));
                machines.extend(well(rows, 0.));
                continue;
            }
            // A worktree's removal goes on, or did not come about, though its row is not on show.
            let trees = self.model.trees.get(&id);
            rows.extend(trees.filter(|t| t.going.is_some()).map(|_| hint("Removing a worktree…")));
            // Never read (an older worker's): open, its Repos say why.
            let why = trees.filter(|t| t.list.is_some()).and_then(|t| t.why.as_deref());
            rows.extend(why.map(failed));
            rows.extend(self.model.machine_counts(id).map(hint));
            machines.extend(rows.into_iter().map(|row| div().pl(px(UNDER_NAME)).child(row).into_any_element()));
        }
        // None paired: one card says what this is for, with Pair a worker…; else the heading's.
        let idle = machines.is_empty();
        let label = if idle { "Pair a worker…" } else { "Pair another…" };
        let add = match idle {
            true => ui::Button::Primary(label.into()),
            false => ui::Button::Ghost(ui::Face::Label(label.into())),
        };
        let pair =
            (self.model.pairing.is_none()).then(|| self.machines_button("machines:add", add, Action::MachinesPair, cx));
        let mut children = Vec::new();
        match idle {
            true => {
                children.push(self.machines_heading("machines:workers", "Workers", 0));
                let card = div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SPACE_2))
                    .p(px(theme::SPACE_3))
                    .child(div().text_sm().child("Run tasks on another computer"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::MUTED))
                            .child("Pair a Windows PC or Mac: its tasks run there, in folders it shares."),
                    )
                    .children(pair.map(|b| div().flex().child(b)))
                    .children(self.model.pairing.is_some().then(|| self.pairing_resume(cx)));
                children.push(ui::well(card).into_any_element());
            }
            false => {
                let heading = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(self.machines_heading("machines:workers", "Workers", workers.len()))
                    .children(pair);
                children.push(heading.into_any_element());
                children.extend(machines);
            }
        }
        for (nth, (key, provider)) in self.model.workers_reach.providers.iter().enumerate() {
            self.render_hosts((nth, key, provider), &hosted, &mut children, cx);
        }
        // Remote UIs: none can pair yet, so no heading for an empty list.
        self.render_networks(&mut children, cx);
        // No gap: it would show between a well's rows, as lines.
        let list = div().id("machines").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(self.task_undo_line(cx)).children(children);
        self.bars.tracked("machines", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
    }
}
