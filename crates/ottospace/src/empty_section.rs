//! A sidebar section with nothing in it: its icon and its one add (`ui::empty`), never a sentence.
//! What each add does is `empty_act`, its click's and sneak mode's.

use gpui::{AnyElement, AnyView, AppContext, Context, IntoElement, ParentElement};
use gpui::{SharedString, StatefulInteractiveElement, Window};
use ottospace_core::Section;
use ottospace_core::ax::Shortcut;
use ottospace_core::marks::MarkOf;
use ottospace_core::model::Action;
use ottospace_core::projects::Add;

use crate::{NewTask, SECTIONS, Tooltip, Workspace, commands, ui};

/// An add: its control's id, its label and its tooltip.
pub(crate) type EmptyAdd = (&'static str, &'static str, Option<&'static str>);

impl Workspace {
    /// `section` with nothing in it: `says`, a few words where there is no add or they tell more;
    /// then `adds`, the first the section's hero.
    pub(crate) fn empty_section(
        &self,
        section: Section,
        says: Option<&'static str>,
        adds: &[EmptyAdd],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon = SECTIONS.iter().find(|(of, ..)| *of == section).map_or("icons/plus.svg", |(_, icon, _)| icon);
        let adds = adds.iter().enumerate().map(|(at, &(id, label, tip))| {
            // ⌘N's: sneak mode shows its key, and its tooltip says it.
            let key = (id == "task-new").then(|| commands::action_key(&cx.key_bindings().borrow(), &NewTask)).flatten();
            let tip = tip.map(SharedString::from).or_else(|| key.as_ref().map(|key| format!("{label} · {key}").into()));
            let button = ui::empty_add(id, label, at == 0, ui::State::Rest)
                .child(self.controls.mark_key(id, key.map(Shortcut::Key)))
                .on_click(cx.listener(move |this, _, window, cx| this.empty_act(id, window, cx)));
            match tip {
                Some(tip) => button.tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone())))),
                None => button,
            }
            .into_any_element()
        });
        ui::empty(icon, says.map(SharedString::from), adds.collect()).into_any_element()
    }

    /// What the add with control `id` does.
    pub(crate) fn empty_act(&mut self, id: &str, window: &Window, cx: &mut Context<Self>) {
        match id {
            "task-new" => self.new_task(window, cx),
            "repos-empty:add" => self.row_menu_act(Action::RepoPickFolder, window, cx),
            "repos-empty:clone" => self.row_menu_act(Action::CloneOpen, window, cx),
            "projects-empty:project" => self.row_menu_act(Action::ProjectAdd { add: Add::Project }, window, cx),
            "projects-empty:idea" => self.row_menu_act(Action::ProjectAdd { add: Add::Idea }, window, cx),
            "routines-empty:add" => self.bar_add(Section::Routines, window, cx),
            "applets-empty:add" => self.bar_add(Section::Apps, window, cx),
            "machines:add" => drop(self.dispatch(Action::MachinesPair, self.input, window, cx)),
            "marks-empty:add" => self.toggle_mark(MarkOf::Pane(None), window, cx),
            "changes-empty:open" => {
                drop(self.dispatch(Action::ToggleSection { section: Section::Repos }, self.input, window, cx))
            }
            _ => {}
        }
    }
}
