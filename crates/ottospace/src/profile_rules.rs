//! Agent Permissions… in the shell: a web profile's rule (`ottospace_core::profile_rules`) as three
//! rows of options, from the web pane's ⋯ or its profile chip.

use gpui::{Context, KeyDownEvent, Window, div, prelude::*};
use ottospace_core::Action;
use ottospace_core::features::Feature;
use ottospace_core::profile_rules::{Dialog, Row};

use crate::{Workspace, ui};

/// An option's control: `rules:0:2`, its row and place.
fn option_control(row: usize, option: usize) -> String {
    format!("rules:{row}:{option}")
}

impl Workspace {
    /// A key while the dialog is open: ↓ ↑ (Tab) the row, → ← its option, ↵ saves, Esc closes.
    pub(crate) fn profile_rules_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        // A ⌘ shortcut is not the dialog's.
        if event.keystroke.modifiers.platform {
            return;
        }
        cx.stop_propagation();
        let action = match event.keystroke.key.as_str() {
            "escape" => Action::ProfileRulesClose,
            "enter" => Action::ProfileRulesSave,
            "up" => Action::ProfileRulesMove { delta: -1 },
            "tab" if event.keystroke.modifiers.shift => Action::ProfileRulesMove { delta: -1 },
            "down" | "tab" => Action::ProfileRulesMove { delta: 1 },
            "left" => Action::ProfileRulesStep { delta: -1 },
            "right" => Action::ProfileRulesStep { delta: 1 },
            _ => return,
        };
        self.dispatch(action, self.input, window, cx);
    }

    pub(crate) fn render_profile_rules(&self, dialog: &Dialog, cx: &mut Context<Self>) -> impl IntoElement {
        let send = |action: Action| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window: &mut Window, cx: &mut Context<Self>| {
                drop(this.dispatch(action.clone(), this.input, window, cx))
            })
        };
        let (devtools_on, public_only) = (self.on(Feature::WebDevtools), self.model.agent.public_only);
        let rows = Row::ALL.into_iter().enumerate().map(|(at, row)| {
            let options = row.options().into_iter().enumerate().map(|(option, label)| {
                let id = option_control(at, option);
                let on = dialog.picked(row) == option;
                ui::dialog::segment(gpui::SharedString::from(id.clone()), label, None, on, ui::State::Rest)
                    .child(self.controls.mark(id))
                    .on_click(send(Action::ProfileRulesPick { row, option }))
            });
            let options = ui::dialog::segments(options.collect::<Vec<_>>(), dialog.row == row);
            div()
                .flex()
                .flex_col()
                .gap(gpui::px(ottospace_core::theme::SPACE_1))
                .child(ui::dialog::row(row.label(), options))
                .child(ui::dialog::consequence(dialog.consequence(row, devtools_on, public_only)))
        });
        let close = ui::dialog::close("rules:close", ui::State::Rest)
            .child(self.controls.mark("rules:close".to_string()))
            .on_click(send(Action::ProfileRulesClose));
        let save =
            ui::dialog::action("rules:save", ui::Button::Primary("Save permissions".into()), &["↵"], ui::State::Rest)
                .child(self.controls.mark("rules:save".to_string()))
                .on_click(send(Action::ProfileRulesSave));
        let panel = ui::dialog::frame(
            ui::dialog::FORM,
            format!("What may agents do in “{}”?", dialog.profile),
            Some("In every web pane of this profile, with its logins and cookies.".into()),
            close,
            Some(div().children(rows)),
            ui::dialog::actions(None, None, vec![save.into_any_element()]),
        );
        crate::dialog::backdrop("rules-backdrop", ui::dialog::DIM, Action::ProfileRulesClose, cx)
            .flex()
            .items_center()
            .justify_center()
            .child(panel)
    }

    /// The dialog for a test run's state: its picks, never the profile's name.
    pub(crate) fn profile_rules_json(&self) -> serde_json::Value {
        let Some(dialog) = &self.model.profile_rules else { return serde_json::Value::Null };
        let (agents, devtools, reach) = dialog.rule;
        serde_json::json!({ "agents": agents, "devtools": devtools, "reach": reach })
    }
}
