//! A stack over a review list, or over the second display's files: `main › #683 › #684`, the one that shows lit, a
//! click on another shows it; and its base, a menu. `Model::stack_strip`. Design: `docs/ai/review/stacks.md`.

use gpui::{AnyElement, Context, ElementId, MouseDownEvent, canvas, div, prelude::*, px};
use ottospace_core::changes::{Bit, Chip, Place, fold};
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

/// A name's room at most, as its chip is drawn; a `…`'s; a `›` and the gaps beside it; a digit's or letter's.
const NAME: f32 = 110.;
const DOTS: f32 = 16.;
const SEP: f32 = 13.;
const LETTER: f32 = 7.;
/// The row's padding, `14/14` before the base, the base's own padding and arrow, and the gaps.
const BASE: f32 = 16. + 30. + 24. + 8.;

/// A chip's room: its words', padded.
fn chip_wide(chip: &Chip) -> f32 {
    let letters = chip.number.map_or(chip.name.chars().count(), |n| n.to_string().len() + 1);
    (letters as f32 * LETTER + 14.).min(NAME) + SEP
}

impl Workspace {
    /// The strip at `at` as it fits on its row: its chips, and those folded.
    fn stack_bits(&self, root: &str, at: At) -> (Vec<Chip>, Vec<Bit>) {
        let chips = self.model.stack_strip(root);
        if chips.is_empty() {
            return Default::default();
        }
        let widths: Vec<f32> = chips.iter().map(chip_wide).collect();
        // Another stack's shows: this one from its foot.
        let me = chips.iter().position(|chip| chip.place == Place::Me).unwrap_or(0);
        let wide = self.strips_wide.borrow().get(&control(at, "strip")).copied().unwrap_or(360.);
        let base = (self.model.base_label(root).chars().count() as f32 * 6.).min(120.);
        let bits = fold(&widths, me, DOTS + SEP, wide + SEP - BASE - base);
        (chips, bits)
    }

    /// The menu of the `…` at `at` that starts at place `from`, while one is drawn there.
    pub(crate) fn stack_fold(&self, root: &str, at: At, from: usize) -> Option<MenuOf> {
        let (_, bits) = self.stack_bits(root, at);
        let to = bits.iter().find_map(|bit| match bit {
            Bit::Fold(first, to) if *first == from => Some(*to),
            _ => None,
        })?;
        Some(MenuOf::ReviewStack(at, u8::try_from(from).ok()?, u8::try_from(to).unwrap_or(u8::MAX)))
    }

    /// The strip of the checkout at `root`; none unless its pull request is stacked, or what was picked there
    /// went (its note, and the base to leave it by).
    pub(crate) fn stack_strip(&self, root: &str, at: At, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let (all, bits) = self.stack_bits(root, at);
        let chips = &all;
        let gone = self.model.change_pick(root).is_some_and(|pick| pick.gone);
        if chips.is_empty() && !gone {
            return None;
        }
        let sep = |n: usize| (n > 0).then(|| div().flex_none().text_color(rgb(theme::BORDER_STRONG)).child("›"));
        let chip = |n: usize| {
            let (sep, chip) = (sep(n), chips[n].clone());
            let lit = chip.place == Place::Me;
            let name = div().flex_none().max_w(px(NAME)).px_1p5().rounded_full().border_1();
            let name = name.border_color(rgb(if lit { theme::PRIMARY } else { theme::BORDER_STRONG }));
            let name = name.text_color(rgb(if lit { theme::TEXT } else { theme::MUTED }));
            let Some(number) = chip.number else {
                return div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_0p5()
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
            div().flex_none().flex().items_center().gap_0p5().children(sep).child(name)
        };
        // Those that do not fit: a `…`, its menu them.
        let folded = |from: usize, to: usize| {
            let id = control(at, &format!("fold:{from}"));
            let of = root.to_string();
            let numbers = [from, to].map(|n| chips[n].number.map_or(chips[n].name.clone(), |n| format!("#{n}")));
            let tip = if from == to { numbers[0].clone() } else { numbers.join(" to ") };
            let more = div().id(ElementId::Name(id.clone().into())).relative().flex_none().w(px(DOTS)).rounded_full();
            let more = more.flex().justify_center().cursor_pointer().hover(|s| s.bg(rgb(theme::SELECTED))).child("…");
            let more = more
                .child(self.controls.mark(id))
                .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.clone().into()))))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(menu) = this.stack_fold(&of, at, from) {
                        this.open_row_menu(menu, false, window, cx);
                    }
                }));
            div().flex_none().flex().items_center().gap_0p5().children(sep(from)).child(more)
        };
        let whole = !bits.iter().any(|bit| matches!(bit, Bit::Fold(..)));
        let bits: Vec<_> = bits
            .iter()
            .map(|bit| match bit {
                Bit::Chip(n) => chip(*n),
                Bit::Fold(from, to) => folded(*from, *to),
            })
            .collect();
        // Folded, where in the stack: `8/14`.
        let place = self.model.stack_place(root).filter(|_| !whole).map(|(at, of)| format!("{at}/{of}"));
        let picked = self.model.change_pick(root).is_some_and(|pick| pick.base.is_some());
        let id = control(at, "base");
        let base = div()
            .id(ElementId::Name(id.clone().into()))
            .relative()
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
        let strip = div().relative().flex_none().w_full().px_2().py_1();
        let strip = strip.border_b_1().border_color(rgb(theme::BORDER)).text_xs().text_color(rgb(theme::MUTED));
        // Its width as laid out: another, and what fits is told again.
        let (wide, key) = (self.strips_wide.clone(), control(at, "strip"));
        let laid = canvas(
            move |bounds, window, _| {
                let now = f32::from(bounds.size.width);
                if wide.borrow_mut().insert(key.clone(), now) != Some(now) {
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        );
        // Never a second row: a name wider than told is cut.
        let bits = div().flex_1().min_w_0().overflow_hidden().flex().items_center().gap_1().children(bits);
        let place = place.map(|place| div().flex_none().child(place));
        let row = div().flex().items_center().gap_1().child(bits).children(place).child(base);
        Some(strip.child(laid.absolute().inset_0()).child(row).children(gone).children(self.rail_stack_menu(at, cx)))
    }

    /// The second display's menu of bases, or of the pull requests folded, under its strip: its window is not where the others are drawn.
    fn rail_stack_menu(&self, at: At, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (menu, items) = self.model.row_menu().filter(|_| at == At::Rail)?;
        if !matches!(menu.row, MenuOf::ReviewBase(At::Rail) | MenuOf::ReviewStack(At::Rail, ..)) {
            return None;
        }
        let rows = items.iter().enumerate().map(|(index, item)| {
            let row = div()
                .id(("rail-base", index))
                .relative()
                .flex_none()
                .h(px(26.))
                .px_2()
                .flex()
                .items_center()
                .rounded_sm();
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
        let rows = div().id("rail-base-rows").flex().flex_col().max_h(px(400.)).overflow_y_scroll().children(rows);
        let list = list.child(rows).on_mouse_down_out(close);
        // Over the strip: a press on the base's button only closes them.
        let over = div().absolute().inset_0().occlude().child(list);
        Some(gpui::deferred(over).with_priority(1).into_any_element())
    }

    /// A strip as the state gives it: each chip's place and rect, the base's; never a number or a name.
    pub(crate) fn stack_json(&self, root: &str, at: At) -> serde_json::Value {
        let (strip, bits) = self.stack_bits(root, at);
        if strip.is_empty() {
            return serde_json::Value::Null;
        }
        let bounds = |part: &str| self.controls.bounds(&control(at, part)).map(crate::rect);
        let chip = |(n, chip): (usize, Chip)| {
            let drawn = bits.contains(&Bit::Chip(n));
            let row = chip.number.filter(|_| drawn).and_then(|_| bounds(&format!("pr:{n}")));
            serde_json::json!({ "place": chip.place, "row": row })
        };
        let picked = self.model.change_pick(root).is_some_and(|pick| pick.base.is_some());
        let chips: Vec<_> = strip.into_iter().enumerate().map(chip).collect();
        let folds: Vec<_> = (bits.iter())
            .filter_map(|bit| match bit {
                Bit::Fold(from, to) => Some(serde_json::json!({
                    "from": from, "to": to, "button": bounds(&format!("fold:{from}")),
                })),
                _ => None,
            })
            .collect();
        serde_json::json!({ "chips": chips, "folds": folds, "base": { "picked": picked, "button": bounds("base") } })
    }
}
