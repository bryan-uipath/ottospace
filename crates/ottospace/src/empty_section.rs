//! A sidebar section with nothing in it: its icon and its one add (`ui::empty`), never a sentence.
//! A click on an add is sneak mode's `activate`.

use gpui::{AnyElement, AnyView, AppContext, Context, IntoElement, ParentElement};
use gpui::{StatefulInteractiveElement, Window};
use ottospace_core::Section;
use ottospace_core::marks::MarkOf;
use ottospace_core::model::Action;
use ottospace_core::projects::Add;

use crate::{SECTIONS, Tooltip, Workspace, new_task_key, ui};

/// An add: its control's id, its label and its tooltip.
pub(crate) type EmptyAdd = (&'static str, &'static str, Option<&'static str>);

impl Workspace {
    /// `section` with nothing in it: its `adds`, the first the hero; with none, `says`, a few words.
    pub(crate) fn empty_section(
        &self,
        section: Section,
        says: Option<&'static str>,
        adds: &[EmptyAdd],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon = SECTIONS.iter().find(|(of, ..)| *of == section).map_or("icons/plus.svg", |(_, icon, _)| icon);
        let adds = adds.iter().enumerate().map(|(at, &(id, label, tip))| {
            let key = new_task_key(cx).filter(|_| id == "task-new");
            let button = ui::empty_add(id, label, at == 0)
                .child(self.controls.mark_key(id, key))
                .on_click(cx.listener(move |this, _, window, cx| this.activate(id, window, cx)));
            match tip {
                Some(tip) => button.tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.into())))),
                None => button,
            }
            .into_any_element()
        });
        ui::empty(icon, says, adds.collect()).into_any_element()
    }

    /// What an `<section>-empty` add does.
    pub(crate) fn empty_act(&mut self, id: &str, window: &Window, cx: &mut Context<Self>) {
        match id {
            "repos-empty:add" => self.row_menu_act(Action::RepoPickFolder, window, cx),
            "repos-empty:clone" => self.row_menu_act(Action::CloneOpen, window, cx),
            "projects-empty:project" => self.row_menu_act(Action::ProjectAdd { add: Add::Project }, window, cx),
            "projects-empty:idea" => self.row_menu_act(Action::ProjectAdd { add: Add::Idea }, window, cx),
            "projects-empty:todo" => self.row_menu_act(Action::ProjectAdd { add: Add::Todo }, window, cx),
            "routines-empty:add" => self.bar_add(Section::Routines, window, cx),
            "applets-empty:add" => self.bar_add(Section::Apps, window, cx),
            "marks-empty:pane" => self.toggle_mark(MarkOf::Pane(None), window, cx),
            "marks-empty:tab" => self.toggle_mark(MarkOf::Tab(None), window, cx),
            "changes-empty:open" => {
                drop(self.dispatch(Action::ToggleSection { section: Section::Repos }, self.input, window, cx))
            }
            _ => {}
        }
    }
}
