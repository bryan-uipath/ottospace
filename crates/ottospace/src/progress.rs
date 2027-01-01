//! Shell half of a task's progress: the Tasks section's State | Project | Machine switch, the
//! last two's groups with their bar of states, the Today footer, and a task's hover card. What each
//! says is the core's (`Model::project_groups`, `Model::today`, `Model::card`); this draws it.

use gpui::{
    AnyElement, AnyView, AppContext, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};
use ottospace_core::model::room::InLine;
use ottospace_core::model::{Card, ProjectGroup, TasksView};
use ottospace_core::progress::count;
use ottospace_core::sessions::Row;
use ottospace_core::tasks::{Group, Heading, Segments};
use ottospace_core::{Action, theme};

use crate::look::rgb;
use crate::{Tooltip, Workspace, home};

/// The segments, in the bar's order; each in its group's colour, as the task's dot.
const SEGMENTS: [Group; 5] = [Group::NeedsYou, Group::Running, Group::Sleeping, Group::Captured, Group::Done];

/// A hover card's frame: its title, then a dot and its state. The task's, the session's and a pull request's.
pub(crate) fn frame(title: String, color: theme::Token, state: String) -> Div {
    frame_with(title, None, color, state)
}

/// `frame` with a muted line right under its title: a named task's prompt.
pub(crate) fn frame_with(title: String, under: Option<String>, color: theme::Token, state: String) -> Div {
    let under = under.map(|text| div().text_xs().text_color(rgb(theme::MUTED)).child(text));
    div()
        .w(px(330.))
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .rounded_md()
        .bg(rgb(theme::RAISED))
        .border_1()
        .border_color(rgb(theme::BORDER_STRONG))
        .text_color(rgb(theme::TEXT))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
                .children(under),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(home::dot(color))
                .child(div().text_xs().truncate().child(state)),
        )
}

/// A named fact of a hover card: `Started  3h ago`.
pub(crate) fn fact(name: &'static str, value: String) -> Div {
    let name = div().w(px(72.)).text_color(rgb(theme::MUTED)).child(name);
    div().flex().gap_2().text_xs().child(name).child(crate::cut_text(value))
}

/// A meeting's hover card, on the band and on a Calendar row: its title, a dot in its colour and
/// its time, then its place, link, status and the calls merged into it. Other people's text.
pub struct MeetingCard(pub ottospace_core::calendar::Facts, pub theme::Token);

impl Render for MeetingCard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (facts, color) = (&self.0, self.1);
        frame(facts.title.clone(), color, facts.when.clone())
            .children(facts.place.clone().map(|place| fact("Place", place)))
            .children(facts.link.map(|link| fact("Link", link.to_string())))
            .children(facts.status.map(|status| fact("Shows as", status.to_string())))
            .when(!facts.more.is_empty(), |d| d.child(fact("Also", facts.more.join(", "))))
    }
}

/// A tooltip that shows a meeting's card.
pub type MeetingTip = Box<dyn Fn(&mut Window, &mut gpui::App) -> AnyView + 'static>;

pub fn meeting_tip(facts: ottospace_core::calendar::Facts, color: theme::Token) -> MeetingTip {
    Box::new(move |_, cx| AnyView::from(cx.new(|_| MeetingCard(facts.clone(), color))))
}

/// The pull requests a task's card lists.
const CARD_PRS: usize = 5;

/// A task's hover card: shown as a tooltip, after the tooltip's own delay.
pub struct CardView(pub Card);

impl Render for CardView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let card = &self.0;
        let muted = || div().text_xs().text_color(rgb(theme::MUTED));
        let color = card.group.map_or(theme::MUTED, theme::task);
        let priority = Some(format!("P{}", card.priority));
        let state = [priority, Some(card.state.to_string()), card.live.clone(), card.model.clone()];
        let state = state.into_iter().flatten().collect::<Vec<_>>();
        let chip = |tag: &String| {
            div()
                .px_1p5()
                .rounded_sm()
                .bg(rgb(theme::BORDER_STRONG))
                .text_xs()
                .text_color(rgb(theme::TEXT))
                .child(tag.clone())
        };
        let cell = |text: String| div().w(px(52.)).text_right().child(text);
        let tokens = card.tokens.iter().map(|row| {
            let name = if row.sub { format!("  {} (sub-agent)", row.model) } else { row.model.clone() };
            div()
                .flex()
                .text_xs()
                .child(crate::cut_text(name).flex_1())
                .child(cell(count(row.input)))
                .child(cell(count(row.output)))
        });
        let context = card.context.zip(card.window).filter(|(_, window)| *window > 0).map(|(used, window)| {
            let share = (used as f32 / window as f32).clamp(0., 1.);
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(muted().child(format!("CONTEXT  {} of {}", count(used), count(window))))
                .child(
                    div()
                        .h(px(4.))
                        .w_full()
                        .rounded_full()
                        .bg(rgb(theme::BORDER_STRONG))
                        .child(div().h_full().w(relative(share)).rounded_full().bg(rgb(theme::PRIMARY))),
                )
        });
        // Named: the name, its prompt under it, as the conversation's header.
        let (title, prompt) = match &card.name {
            Some(name) => (name.clone(), Some(card.title.clone())),
            None => (card.title.clone(), None),
        };
        frame_with(title, prompt, color, state.join(" · "))
            .when(!card.tags.is_empty(), |d| {
                d.child(div().flex().flex_wrap().gap_1().children(card.tags.iter().map(chip)))
            })
            .children(card.line.as_ref().map(|line| {
                let heading = |text: String| muted().child(text);
                let name = |text: String| crate::cut_text(text).text_xs();
                let more = |n: usize| (n > 0).then(|| muted().child(format!("+{n} more")));
                let (running, rest) = InLine::names(&line.running, None);
                let (waiting, left) = InLine::names(&line.waiting, Some(line.at));
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(heading(line.full.to_uppercase()))
                    .children(running.into_iter().map(|(_, of)| name(of.clone())))
                    .children(more(rest))
                    .child(heading("IN LINE".into()).mt_1())
                    .children(waiting.into_iter().map(|(at, of)| {
                        // This one stands out among those it waits with.
                        let this = at == line.at;
                        name(format!("{}. {of}", at + 1))
                            .text_color(rgb(if this { theme::TEXT } else { theme::MUTED }))
                            .when(this, |d| d.font_weight(FontWeight::SEMIBOLD))
                    }))
                    .children(more(left))
            }))
            .children(card.filed.clone().map(|age| fact("Filed", ottospace_core::tasks::ago(age))))
            .child(fact("Started", card.started.clone().map_or("not yet".into(), ottospace_core::tasks::ago)))
            .child(fact("Agent time", card.agent_time.clone()))
            .child(fact("Workspace", card.workspace.clone()))
            // One a line, the newest first; a long stack's others counted.
            .children(card.prs.iter().take(CARD_PRS).enumerate().map(|(at, pr)| {
                let more = card.prs.len().saturating_sub(CARD_PRS);
                let more = if more > 0 && at + 1 == CARD_PRS { format!(" +{more}") } else { String::new() };
                fact(if at == 0 { "PRs" } else { "" }, format!("{pr}{more}"))
            }))
            .children(card.machine.clone().map(|name| fact("Runs on", name)))
            .when(!card.tokens.is_empty(), |d| {
                let head = muted()
                    .flex()
                    .child(div().flex_1().child("TOKENS"))
                    .child(cell("in".into()))
                    .child(cell("out".into()));
                d.child(div().flex().flex_col().gap_0p5().child(head).children(tokens))
            })
            .children(context)
    }
}

/// A tooltip that shows task `id`'s card, as it is when drawn. None: the task is gone.
pub fn card_tip(workspace: &Workspace, id: u32) -> Option<impl Fn(&mut Window, &mut gpui::App) -> AnyView + 'static> {
    let card = workspace.model.card(id, crate::now_ms())?;
    Some(move |_: &mut Window, cx: &mut gpui::App| AnyView::from(cx.new(|_| CardView(card.clone()))))
}

/// A pull request's hover card, in its mark's colour: title, `Draft → main`, checks, review,
/// merge. Other people's text, cleaned (`prs::Pr::card`), never a link.
pub struct PrCard(pub ottospace_core::prs::Card, pub theme::Token);

impl Render for PrCard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let card = &self.0;
        frame(card.title.clone(), self.1, card.state.clone())
            .child(fact("Checks", card.checks.clone()))
            .child(fact("Review", card.review.clone()))
            .child(fact("Merge", card.merge.clone()))
    }
}

/// An Elsewhere row's hover card: what its one line leaves out. Its title is quoted text.
pub struct SessionCard(pub Row);

impl Render for SessionCard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let row = &self.0;
        // A wait says why ("needs you · permission"), quiet or not.
        let state = match (row.waits_for, row.active) {
            (None, false) => "idle".into(),
            _ => row.doing.clone().unwrap_or_else(|| "active".into()),
        };
        let color = match (row.waits_for, row.active) {
            (Some(_), _) => theme::task(Group::NeedsYou),
            (None, true) => theme::task(Group::Running),
            (None, false) => theme::BORDER_STRONG,
        };
        frame(row.title().to_string(), color, state)
            .child(fact("Repository", row.name.clone()))
            .child(fact("Runner", row.runner.clone()))
            .children(row.model.clone().map(|model| fact("Model", model)))
            .children(row.age.clone().map(|age| fact("Last active", ottospace_core::tasks::ago(age))))
            .children(row.pane.map(|pane| fact("Runs in", format!("pane {pane}"))))
    }
}

/// The bar of a project's states: one segment a state, as wide as its share of the tasks.
fn bar(segments: Segments) -> Div {
    let shares = segments.shares();
    let parts = shares.iter().zip(SEGMENTS.map(theme::task)).filter(|(share, _)| **share > 0.);
    div()
        .w(px(64.))
        .h(px(6.))
        .flex()
        .gap(px(1.))
        .rounded_full()
        .overflow_hidden()
        .children(parts.map(|(share, color)| div().h_full().w(relative(*share)).bg(rgb(color))))
}

/// The least sidebar that holds the Tasks header with the three-word switch in it, in points.
const SWITCH_ROOM: f32 = 330.;

impl Workspace {
    /// A switch of a few words, one of them on: (sneak id, label, on). A click on one calls
    /// `click` with its place, and goes no further (a heading under it does not fold).
    fn switch<F>(&self, options: &[(&'static str, &'static str, bool)], click: F, cx: &mut Context<Self>) -> Div
    where
        F: Fn(&mut Self, usize, &Window, &mut Context<Self>) + Clone + 'static,
    {
        let option = |at: usize, (name, label, on): (&'static str, &'static str, bool)| {
            let click = click.clone();
            div()
                .id(name)
                .relative()
                .px_1p5()
                .rounded_sm()
                .cursor_pointer()
                .text_color(rgb(if on { theme::TEXT } else { theme::MUTED }))
                .when(on, |d| d.bg(rgb(theme::SELECTED)))
                .hover(|s| s.text_color(rgb(theme::TEXT)))
                .child(label)
                .child(self.controls.mark(name))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    click(this, at, window, cx);
                }))
        };
        let container = div().ml_2().p(px(2.)).flex().rounded_md().border_1().border_color(rgb(theme::BORDER));
        container.children(options.iter().copied().enumerate().map(|(at, o)| option(at, o)))
    }

    fn machine_view_offered(&self) -> bool {
        self.model.machines_offered() || self.model.tasks_shown() == TasksView::Machine
    }

    /// Whether the switch is on a line under the header: its three words in a narrow sidebar (the default
    /// width too) would push + and the pin out of it.
    pub(crate) fn tasks_switch_under(&self) -> bool {
        self.machine_view_offered() && self.slides.sidebar < SWITCH_ROOM
    }

    /// The Tasks header's switch: State | Project, and Machine once one is paired (or it is on). A click picks one.
    pub(crate) fn tasks_view_switch(&self, cx: &mut Context<Self>) -> Div {
        let view = self.model.tasks_shown();
        let mut options = vec![
            ("tasks-view:state", "State", view == TasksView::State),
            ("tasks-view:project", "Project", view == TasksView::Project),
        ];
        if self.machine_view_offered() {
            options.push(("tasks-view:machine", "Machine", view == TasksView::Machine));
        }
        let views = [TasksView::State, TasksView::Project, TasksView::Machine];
        self.switch(&options, move |this, at, window, cx| this.click_tasks_view(views[at], window, cx), cx)
    }

    pub(crate) fn click_tasks_view(&mut self, view: TasksView, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::TasksView { view }, self.input, window, cx);
        cx.notify();
    }

    /// The Project view, or the Machine view (`by_machine`): per project its line (fold mark, its name, the bar of states), its open
    /// tasks under a caption a state, then "Done · n". `listed`: rows of the list before; each line is a row, as list mode walks them.
    pub(crate) fn render_projects(
        &self,
        groups: Vec<ProjectGroup>,
        by_machine: bool,
        listed: &mut usize,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (control, none) = if by_machine { ("task-machine", "this Mac") } else { ("project", "no project") };
        let toggle = |name: Option<String>, done| match by_machine {
            true => Action::ToggleMachine { machine: name, done },
            false => Action::ToggleProject { project: name, done },
        };
        let mut rows = Vec::new();
        for group in groups {
            let key = group.project.clone().unwrap_or_default();
            let name = group.project.clone().unwrap_or_else(|| none.to_string());
            let (project, tip) = (group.project.clone(), group.bar.tip());
            let open = group.bar.needs_you + group.bar.running + group.bar.sleeping + group.bar.later;
            let states = div()
                .id(gpui::ElementId::Name(format!("{control}-bar:{key}").into()))
                .child(bar(group.bar))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))));
            let view = if by_machine { TasksView::Machine } else { TasksView::Project };
            let add = self.model.group_takes_task(view, project.as_deref()).then(|| {
                let of = project.clone();
                let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                    this.group_new_task(of.clone(), window, cx);
                };
                let (look, row) =
                    (("icons/plus.svg", "New task here"), ("task-group", self.model.list == Some(*listed)));
                self.quiet_icon_word(format!("group-new:{key}"), look, row, click, cx).flex_none()
            });
            let fold = toggle(project, false);
            let head = (!group.folded, *listed);
            let heading =
                self.group_heading(format!("{control}:{key}"), head, (name.clone(), open), Some(name), fold, cx);
            rows.push(heading.group("task-group").child(states).children(add).into_any_element());
            *listed += 1;
            if group.folded {
                continue;
            }
            let mut group_rows = Vec::new();
            let mut state = None;
            for mut row in group.rows {
                // A caption where the state changes: `Running · 2` over the running tasks. Not a list row.
                let heading = Heading::from(row.group);
                if state != Some(heading) {
                    state = Some(heading);
                    let count = match heading {
                        Heading::NeedsYou => group.bar.needs_you,
                        Heading::Running => group.bar.running,
                        Heading::Sleeping => group.bar.sleeping,
                        _ => group.bar.later,
                    };
                    group_rows.push(crate::own_sections::sub_heading(heading.title(), Some(count)).into_any_element());
                }
                let fold = row.fold.take();
                group_rows.push(self.task_row(row, *listed, 0, cx));
                *listed += 1;
                if let Some(fold) = &fold {
                    group_rows.push(self.run_fold_row(fold, self.model.list == Some(*listed), cx));
                    *listed += 1;
                }
            }
            if group.done > 0 {
                let fold = toggle(group.project.clone(), true);
                let (head, name) = ((group.done_open, *listed), ("Done".to_string(), group.done));
                let heading = self.group_heading(format!("{control}-done:{key}"), head, name, None, fold, cx);
                group_rows.push(crate::ui::nested(heading, 1).into_any_element());
                *listed += 1;
                for row in group.done_rows {
                    group_rows.push(self.task_row(row, *listed, 1, cx));
                    *listed += 1;
                }
            }
            rows.extend(crate::well(group_rows, 0.));
        }
        rows
    }

    /// Under the list: `Today  2 done · 1 running · 1h 05m`.
    pub(crate) fn render_today(&self) -> Div {
        let today = self.model.today(crate::day_start(crate::now_ms()));
        div()
            .flex_none()
            .px_3()
            .py_2()
            .flex()
            .gap_2()
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .child(div().text_color(rgb(theme::TEXT)).child("Today"))
            .child(today.line())
    }
}

/// What the state reply says of the Tasks section's progress: the Project view as drawn, the
/// Machine view while it is on, the footer, and every listed task's card (numbers and names; the title is the user's own).
pub fn snapshot(workspace: &Workspace) -> serde_json::Value {
    let now = crate::now_ms();
    let model = &workspace.model;
    let today = model.today(crate::day_start(now));
    let cards: serde_json::Map<String, serde_json::Value> = model
        .tasks
        .list
        .iter()
        // The listed tasks, those snoozed for a time (under Later) too.
        .filter(|task| task.group().is_some() || (task.snoozed_until().is_some() && task.undone()))
        .filter_map(|task| Some((task.id.to_string(), serde_json::json!(model.card(task.id, now)?))))
        .collect();
    // Only while on: each reply carries it.
    let machines = (model.tasks_shown() == TasksView::Machine).then(|| {
        let named = |group: ProjectGroup| {
            let machine = group.project.clone();
            let mut group = serde_json::json!(group);
            group.as_object_mut().map(|fields| fields.remove("project"));
            group["machine"] = machine.into();
            group
        };
        model.machine_groups(now).into_iter().map(named).collect::<Vec<_>>()
    });
    serde_json::json!({
        "view": model.tasks_shown(),
        "projects": model.project_groups(now),
        "machines": machines,
        "today": { "done": today.done, "running": today.running, "agent_ms": today.agent_ms, "line": today.line() },
        "cards": cards,
    })
}
