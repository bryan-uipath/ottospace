//! The apps agents use outside ottospace's panes (`Model::apps_in_use`), at the rail's foot: each its icon,
//! ringed in its task's colour, bright while its window is the task's. Its words are beside the rail; a click
//! goes to the task.

use gpui::{AnyElement, Context, SharedString, point, prelude::*, px};
use ottospace_core::Action;
use ottospace_core::model::desktop::InUse;

use super::{PinRead, Pinned, Press};
use crate::Workspace;

#[derive(Default)]
pub(super) struct InUses {
    pub(super) apps: Vec<InUse>,
    /// Their icons, by bundle id, and the read of those not known yet.
    icons: Vec<Pinned>,
    read: PinRead,
    asked: Vec<String>,
}

impl InUses {
    fn icon(&self, app: &str) -> Pinned {
        self.icons.iter().find(|icon| icon.app == app).cloned().unwrap_or_else(|| Pinned::unread(app))
    }
}

impl Workspace {
    /// Each tick: who uses what now.
    pub(super) fn rail_in_use_tick(&mut self, cx: &mut Context<Self>) {
        let apps = if self.model.side_rail().is_some() { self.model.apps_in_use(crate::now_ms()) } else { Vec::new() };
        let uses = &mut self.side_rail.in_use;
        let read = uses.read.take(&uses.asked);
        let changed = apps != uses.apps || read.is_some();
        // The pointer's words go with their app: a cell gone says no goodbye.
        let is = |of: &[InUse], at: usize| of.get(at).map(|used| (used.app.clone(), used.task));
        if let Some(Press::Agent(at)) = self.side_rail.hovered
            && is(&apps, at) != is(&uses.apps, at)
        {
            self.side_rail.hovered = None;
        }
        uses.icons.extend(read.into_iter().flatten());
        uses.apps = apps;
        let known = |app: &String| uses.icons.iter().any(|icon| icon.app == *app);
        let due: Vec<String> = uses.apps.iter().map(|used| used.app.clone()).filter(|app| !known(app)).collect();
        if !due.is_empty() && !uses.read.running() {
            uses.asked.clone_from(&due);
            uses.read.start(due, Pinned::read);
        }
        if changed {
            self.side_rail.drawn.clear();
            cx.notify();
        }
    }

    /// `UiPath Studio · T12 Running the workflow · pressed`.
    pub(super) fn rail_in_use_says(&self, at: usize) -> SharedString {
        self.side_rail.in_use.apps.get(at).map(|used| used.says.clone()).unwrap_or_default().into()
    }

    /// The last is drawn first: the first is the one just over the pin (`Press::middle`).
    pub(super) fn rail_in_use_view(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let cell = |(at, used): (usize, &InUse)| {
            let ring = self.task_colours(used.task).0.opacity(if used.live { 1. } else { 0.45 });
            let glow = gpui::BoxShadow {
                color: ring.opacity(0.5),
                offset: point(px(0.), px(0.)),
                blur_radius: px(10.),
                spread_radius: px(1.),
            };
            let icon = self.side_rail.in_use.icon(&used.app).tile(&used.name);
            let cell = self.side_rail_cell(format!("agent-{at}").into(), icon, false, Press::Agent(at), cx);
            let cell = cell.border_2().border_color(ring);
            cell.when(used.live, |cell| cell.shadow(vec![glow])).into_any_element()
        };
        self.side_rail.in_use.apps.iter().enumerate().rev().map(cell).collect()
    }

    pub(super) fn rail_in_use_pressed(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(task) = self.side_rail.in_use.apps.get(at).map(|used| used.task) else { return };
        self.side_rail_main_forward(cx);
        self.next_in_main(cx, move |ws, window, cx| {
            ws.dispatch(Action::TaskGo { id: Some(task) }, ottospace_core::Origin::User, window, cx);
        });
    }
}
