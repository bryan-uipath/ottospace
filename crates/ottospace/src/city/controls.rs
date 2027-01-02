//! What a city pane shows over its picture: its tools (follow, reset) in one corner, and a tour's
//! offer, then its stops, in another.
use super::*;
// Controls, not the picture: the theme's, as their buttons are.
use crate::look::rgb;
use gpui::{ClickEvent, svg};
use ottospace_core::row_menu::MenuOf;
use ottospace_core::tasks::Caller;

/// A task's title is cut past this many bytes in an offer: it is any length.
const NAME: usize = 40;

/// In the city's top left corner, at most `room` wide.
fn card(room: Pixels) -> gpui::Div {
    div()
        .absolute()
        .top(px(8.))
        .left(px(8.))
        .max_w(room)
        .flex()
        .gap(px(theme::SPACE_2))
        .px(px(theme::SPACE_2))
        .py(px(theme::SPACE_1))
        .rounded(px(theme::RADIUS_MD))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::RAISED))
        .text_size(px(theme::TEXT_XS))
        .text_color(rgb(theme::TEXT))
        .occlude()
        // No press on the city under it.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

impl Workspace {
    /// Layers, Follow (a dedicated city's) and Reset (a moved camera's): icons, their words in tooltips.
    /// Follow is last, so it stays put as Reset comes and goes.
    pub(super) fn city_tools(&self, at: At, id: &str, own: bool, moved: bool, cx: &mut Context<Self>) -> AnyElement {
        let following = self.model.following_city() == Some(at);
        let tip = match (following, self.model.city_terminal().is_some()) {
            (false, _) => "Follow the terminal: frame the folder its shell is in",
            (true, true) => "Following the terminal. Click to stop",
            (true, false) => "Follows the next terminal you focus. Click to stop",
        };
        let icon = |path, on: bool| {
            svg().path(path).size(px(theme::ICON_SM)).text_color(rgb(if on { theme::PRIMARY } else { theme::MUTED }))
        };
        let reset = moved.then(|| {
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                this.city_button(at, "reset", window, cx);
            };
            let icon = icon("icons/city-reset.svg", false);
            self.icon_button(format!("city:reset:{id}"), "Reset view", icon, click, cx).size(px(24.))
        });
        let follow = own.then(|| {
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                this.city_button(at, "follow", window, cx);
            };
            let icon = icon("icons/city-follow.svg", following);
            let button = self.icon_button(format!("city:follow:{id}"), tip, icon, click, cx);
            button.size(px(24.)).when(following, |d| d.bg(rgb(theme::SELECTED)))
        });
        // Not under a tab's panes, nor on the side rail's map.
        let layers = self.city_ranges_fit(at).then(|| {
            let menu = MenuOf::CityLayers(at);
            let open = self.model.row_menu().is_some_and(|(of, _)| of.row == menu);
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                this.open_row_menu(menu.clone(), false, window, cx);
            };
            let icon = icon("icons/stack.svg", open);
            self.icon_button(format!("city:layers:{id}"), "Layers", icon, click, cx).size(px(24.))
        });
        div()
            .absolute()
            .bottom(px(8.))
            .right(px(if at == At::Rail { self.rail_tools_off() } else { 8. }))
            .flex()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(theme::RADIUS_MD))
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::BACKGROUND))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(reset)
            .children(layers)
            .children(follow)
            .into_any_element()
    }

    /// What its button `button` does: a click, or its label (then a menu's keys are on its first item).
    pub(crate) fn city_button(&mut self, at: At, button: &str, window: &Window, cx: &mut Context<Self>) {
        match button {
            own if own.starts_with("own-") => self.city_own_button(at, own, window, cx),
            "layers" => self.open_row_menu(MenuOf::CityLayers(at), true, window, cx),
            "follow" => self.city_step(at, CameraStep::Follow, window, cx),
            // A tour is answered by the user alone.
            "tour" | "tour-show" | "tour-no" if self.input != Origin::User => {}
            "tour" => self.city_step(at, CameraStep::Tour, window, cx),
            "tour-show" => self.city_tour_show(at, window, cx),
            "tour-no" => self.city_step(at, CameraStep::Decline, window, cx),
            _ => {
                let from = self.eased_view(at, self.model.city_view(at));
                self.city_ease_from(at, from);
                self.city_step(at, CameraStep::Reset, window, cx);
            }
        }
    }

    /// A tour on: its stops, and End. An agent's request for one: who, what, Show and ×. Else nothing.
    pub(super) fn city_tour(
        &self,
        at: At,
        id: &str,
        trail: Option<&[(String, usize)]>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let width = self.city_drawn.borrow().places.get(&self.floor_of(at)).map(|place| place.bounds.size.width);
        let room = width.unwrap_or_default() - px(16.);
        let last = |path: &str| path.rsplit('/').next().unwrap_or_default().to_string();
        if let Some(trail) = trail {
            let end = crate::ui::Button::Ghost(crate::ui::Face::Label("End tour".into()));
            let end = crate::ui::button(SharedString::from(format!("city-tour-{id}")), end, crate::ui::State::Rest)
                .child(self.controls.mark(format!("city:tour:{id}")))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.city_step(at, CameraStep::Tour, window, cx);
                }));
            let stops = trail.iter().enumerate().map(|(n, (path, _))| {
                let first = trail.iter().position(|(id, _)| id == path).unwrap_or(n);
                let number = div().text_color(rgb(theme::identity(Some(first as u8)))).child(format!("{}", n + 1));
                div().flex().gap(px(theme::SPACE_2)).child(number).child(last(path))
            });
            let card = card(room).flex_col().items_start().children(stops);
            return Some(card.child(end).into_any_element());
        }
        let asked = self.model.tour_asked(at)?;
        let who = match asked.caller {
            Caller::Task(task) => {
                self.model.tasks.live(task).map(|task| task.shown_name(self.model.briefing().names).to_string())
            }
            _ => None,
        };
        let who = who.unwrap_or_else(|| "An agent".into());
        let what = if asked.path.is_empty() { "the whole city".into() } else { last(&asked.path) };
        let show = crate::ui::Button::Primary("Show".into());
        let show = crate::ui::button(SharedString::from(format!("city-tour-show-{id}")), show, crate::ui::State::Rest)
            .child(self.controls.mark(format!("city:tour-show:{id}")))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.city_tour_show(at, window, cx)));
        let no = svg().path("icons/dismiss.svg").size(px(12.)).text_color(rgb(theme::MUTED));
        let no = self.icon_button(
            format!("city:tour-no:{id}"),
            "Not now",
            no,
            move |this, window, cx| this.city_step(at, CameraStep::Decline, window, cx),
            cx,
        );
        // One line, cut at its end in a narrow pane: a long title first, so the words stay.
        let short = ottospace_core::transcript::cut(&who, NAME);
        let dots = if short.len() < who.len() { "…" } else { "" };
        let words = crate::cut_text(format!("{short}{dots} wants to show you {what}"));
        Some(card(room).items_center().child(words).child(show).child(no.flex_none()).into_any_element())
    }

    /// The user's Show: the city is the agents' to guide, and goes where the one that asked said. Not
    /// if what it asked for has gone since.
    fn city_tour_show(&mut self, at: At, window: &Window, cx: &mut Context<Self>) {
        let (Some(asked), At::Pane(pane)) = (self.model.tour_asked(at).cloned(), at) else { return };
        self.city_step(at, CameraStep::Tour, window, cx);
        if self.city_visit(pane, asked.caller, &asked.path, &asked.trail, window, cx).is_err() {
            self.city_step(at, CameraStep::Tour, window, cx);
        }
    }
}
