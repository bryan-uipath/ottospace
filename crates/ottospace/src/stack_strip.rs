//! A stack over a review list, or over the second display's files: `main › #683 › #684`, the one that shows lit, a
//! click on another shows it; and its base, a menu. `Model::stack_strip`. Design: `docs/ai/review/stacks.md`.

use gpui::{AnyElement, Context, ElementId, MouseDownEvent, div, prelude::*, px};
use ottospace_core::changes::Place;
use ottospace_core::model::city::At;
use ottospace_core::row_menu::MenuOf;
use ottospace_core::{Action, theme};

use crate::look::rgb;
use crate::{Workspace, cut_text};

/// The control of a strip's `part`, at `at`: a pane's, or the second display's.
pub(crate) fn control(at: At, part: &str) -> String {
    match at {
        At::Pane(id) => format!("stack:{id}:{part}"),
        _ => format!("side-rail:stack:{part}"),
    }
}

impl Workspace {
    /// The strip of the checkout at `root`; none unless its pull request is stacked, or what was picked there
    /// went (its note, and the base to leave it by).
    pub(crate) fn stack_strip(&self, root: &str, at: At, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let chips = self.model.stack_strip(root);
        let gone = self.model.change_pick(root).is_some_and(|pick| pick.gone);
        if chips.is_empty() && !gone {
            return None;
        }
        let chip = |(n, chip): (usize, ottospace_core::changes::Chip)| {
            let sep = (n > 0).then(|| div().flex_none().text_color(rgb(theme::BORDER_STRONG)).child("›"));
            let lit = chip.place == Place::Me;
            let name = div().flex_none().max_w(px(110.)).px_1p5().rounded_full().border_1();
            let name = name.border_color(rgb(if lit { theme::PRIMARY } else { theme::BORDER_STRONG }));
            let name = name.text_color(rgb(if lit { theme::TEXT } else { theme::MUTED }));
            let Some(number) = chip.number else {
                return div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(sep)
                    .child(name.border_dashed().child(cut_text(chip.name)));
            };
            // By place: a control's id is in the state (sneak's labels), a number never.
            let id = control(at, &format!("pr:{n}"));
            let title = self.model.stack_prs(root).into_iter().find(|pr| pr.number == number);
            let title = title.and_then(|pr| pr.title.clone()).unwrap_or_default();
            let of = root.to_string();
            let name = name
                .id(ElementId::Name(id.clone().into()))
                .relative()
                .cursor_pointer()
                .when(lit, |name| name.bg(rgb(theme::SELECTED)))
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .child(format!("#{number}"))
                .child(self.controls.mark(id))
                .when(!title.is_empty(), |name| {
                    name.tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(title.clone().into()))))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    let pick = Action::ChangesPr { root: of.clone(), number: Some(number) };
                    this.dispatch(pick, this.input, window, cx);
                    cx.notify();
                }));
            div().flex().items_center().gap_1().children(sep).child(name)
        };
        let chips: Vec<_> = chips.into_iter().enumerate().map(chip).collect();
        let picked = self.model.change_pick(root).is_some_and(|pick| pick.base.is_some());
        let id = control(at, "base");
        let base = div()
            .id(ElementId::Name(id.clone().into()))
            .relative()
            .ml_auto()
            .flex_none()
            .flex()
            .gap_1()
            .px_1()
            .rounded_sm()
            .border_1()
            .border_color(rgb(if picked { theme::PRIMARY } else { theme::BORDER_STRONG }))
            .text_color(rgb(if picked { theme::PRIMARY } else { theme::MUTED }))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::SELECTED)))
            .child(cut_text(self.model.base_label(root)).max_w(px(120.)))
            .child("▾")
            .child(self.controls.mark(id))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_row_menu(MenuOf::ReviewBase(at), false, window, cx);
            }));
        let gone = gone.then(|| div().w_full().child(crate::changes::PICK_GONE));
        let strip = div().relative().flex_none().w_full().px_2().py_1().flex().flex_wrap().items_center().gap_1();
        let strip = strip.border_b_1().border_color(rgb(theme::BORDER)).text_xs().text_color(rgb(theme::MUTED));
        Some(strip.children(chips).child(base).children(gone).children(self.rail_base_menu(at, cx)))
    }

    /// The second display's menu of bases, under its strip: its window is not where the others are drawn.
    fn rail_base_menu(&self, at: At, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (menu, items) = self.model.row_menu().filter(|_| at == At::Rail)?;
        if menu.row != MenuOf::ReviewBase(At::Rail) {
            return None;
        }
        let rows = items.iter().enumerate().map(|(index, item)| {
            let row = div().id(("rail-base", index)).relative().h(px(26.)).px_2().flex().items_center().rounded_sm();
            row.cursor_pointer()
                .text_color(rgb(theme::TEXT))
                .when(menu.selected == Some(index), |row| row.bg(rgb(theme::SELECTED)))
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .child(cut_text(self.model.menu_label(*item)).flex_1())
                .child(self.controls.mark(control(at, &format!("base:{index}"))))
                .on_click(cx.listener(move |this, _, window, cx| this.row_menu_choose(Some(index), window, cx)))
        });
        let close = cx.listener(|this: &mut Self, _: &MouseDownEvent, window, cx| {
            this.row_menu_act(Action::RowMenuClose, window, cx);
        });
        let list = crate::dialog::floating(300.).absolute().right_2().top_full().p_1().occlude();
        let list = list.children(rows).on_mouse_down_out(close);
        // Over the strip: a press on the base's button only closes them.
        let over = div().absolute().inset_0().occlude().child(list);
        Some(gpui::deferred(over).with_priority(1).into_any_element())
    }

    /// A strip as the state gives it: each chip's place and rect, the base's; never a number or a name.
    pub(crate) fn stack_json(&self, root: &str, at: At) -> serde_json::Value {
        let bounds = |part: &str| self.controls.bounds(&control(at, part)).map(crate::rect);
        let chip = |(n, chip): (usize, ottospace_core::changes::Chip)| {
            let row = chip.number.and_then(|_| bounds(&format!("pr:{n}")));
            serde_json::json!({ "place": chip.place, "row": row })
        };
        let strip = self.model.stack_strip(root);
        if strip.is_empty() {
            return serde_json::Value::Null;
        }
        let picked = self.model.change_pick(root).is_some_and(|pick| pick.base.is_some());
        let chips: Vec<_> = strip.into_iter().enumerate().map(chip).collect();
        serde_json::json!({ "chips": chips, "base": { "picked": picked, "button": bounds("base") } })
    }
}
