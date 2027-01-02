//! A page's ask to load from this Mac or the local network (`ottospace_core::model::local_access`):
//! its card over the page, and what Chromium says of it (`web::LocalSaid`) told to the core.

use std::time::{Duration, Instant};

use gpui::{Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};
use ottospace_core::model::local_access::LocalAnswer;
use ottospace_core::{Action, Origin, PaneId, theme};

use crate::web::LocalSaid;
use crate::{Workspace, ui};

/// A card takes no click this soon after it came: one meant for the page under it.
const ARMED: Duration = Duration::from_millis(ottospace_core::model::ask_bar::ARM_MS);

impl Workspace {
    pub(crate) fn local_heard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (pane, said) in self.web.take_local() {
            let action = match said {
                LocalSaid::Ask { id, site, target, users } => {
                    Action::LocalAsk { pane, id, site, target, users, now: crate::now_ms() }
                }
                LocalSaid::Gone { id } => Action::LocalGone { pane, id },
                LocalSaid::Kept(kept) => Action::LocalKept { pane, kept },
            };
            self.dispatch(action, Origin::System, window, cx);
        }
    }

    /// A button of `pane`'s card (`local-<name>:<pane>`), clicked: it has no sneak label (`sneak::permission`).
    fn click_local(&mut self, name: &str, pane: PaneId, window: &Window, cx: &mut Context<Self>) {
        let answer = match name {
            "allow" => LocalAnswer::Allow,
            "block" => LocalAnswer::Block,
            _ => LocalAnswer::NotNow,
        };
        let Some(id) = self.model.local_asks.iter().find(|ask| ask.pane == pane).map(|ask| ask.id) else { return };
        let armed = self.local_seen.borrow().get(&(pane, id)).is_some_and(|since| since.elapsed() >= ARMED);
        if armed {
            self.dispatch(Action::LocalAnswer { pane, id, answer }, self.input, window, cx);
        }
    }

    /// `pane`'s oldest ask, over the top of its page.
    pub(crate) fn render_local_ask(&self, pane: PaneId, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let ask = self.model.local_asks.iter().find(|ask| ask.pane == pane)?;
        // When this card was first drawn: a pane may be shown long after its page asked.
        let mut seen = self.local_seen.borrow_mut();
        seen.retain(|(of, n), _| self.model.local_asks.iter().any(|ask| (ask.pane, ask.id) == (*of, *n)));
        seen.entry((pane, ask.id)).or_insert_with(Instant::now);
        let send = |name: &'static str| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                this.click_local(name, pane, window, cx);
            })
        };
        let mark = |name: &str| self.controls.mark(format!("local-{name}:{pane}"));
        let close = ui::dialog::close("local-later", ui::State::Rest).child(mark("later")).on_click(send("later"));
        let block = ui::dialog::action("local-block", ui::Button::Secondary("Block".into()), &[], ui::State::Rest)
            .child(mark("block"))
            .on_click(send("block"));
        let allow = ui::dialog::action("local-allow", ui::Button::Primary("Allow".into()), &[], ui::State::Rest)
            .child(mark("allow"))
            .on_click(send("allow"));
        let actions = ui::dialog::actions(None, None, vec![block.into_any_element(), allow.into_any_element()]);
        let card =
            ui::dialog::frame(ui::dialog::QUESTION, ask.title(), Some(ask.consequence().into()), close, None, actions);
        let place = div().absolute().top_0().left_0().w_full().p(px(theme::SPACE_2)).flex();
        Some(place.child(card.max_w_full().occlude()))
    }

    /// Test runs only: the site is the user's data.
    pub(crate) fn local_json(&self) -> serde_json::Value {
        let asks = self
            .model
            .local_asks
            .iter()
            .map(|ask| serde_json::json!({ "pane": ask.pane, "site": ask.site, "target": ask.target }));
        serde_json::json!({ "asks": asks.collect::<Vec<_>>(), "kept": self.model.local_kept })
    }
}
