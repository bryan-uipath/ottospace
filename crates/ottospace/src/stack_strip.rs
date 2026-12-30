//! A stack over a review list, or over the second display's files: `main › #683 › #684`, the one that shows lit, a
//! click on another shows it; and its base, a menu. `Model::stack_strip`. Design: `docs/ai/review/stacks.md`.

use gpui::{AnyElement, Context, ElementId, MouseDownEvent, Window, canvas, div, prelude::*, px};
use ottospace_core::changes::{Bit, Chip, Place, fold};
use ottospace_core::model::city::At;
use ottospace_core::model::stack_fetch::Fetch;
use ottospace_core::model::stack_update::Update;
use ottospace_core::model::stack_watch::Fresh;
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
/// The row's padding, the base's own and its arrow, and the gap; and `14/14` before the base, once folded.
const BASE: f32 = 16. + 24. + 4.;
const PLACE: f32 = 30. + 4.;
/// `One | Whole`.
const WHOLE: f32 = 88. + 4.;
/// `+2 ▾`.
const OTHERS: f32 = 36. + 4.;

/// A chip's room: its words', padded.
fn chip_wide(chip: &Chip) -> f32 {
    let letters = chip.number.map_or(chip.name.chars().count(), |n| n.to_string().len() + 1);
    (letters as f32 * LETTER + 14.).min(NAME) + SEP
}

/// Under the strip: that it is up to date, being checked, or could not be.
fn fresh_row(fresh: Fresh) -> gpui::Div {
    let (colour, said, under) = match fresh {
        Fresh::Current => (theme::DONE, "✓ Up to date with GitHub", ""),
        Fresh::NothingNewer => (theme::MUTED, "Nothing newer on GitHub", ""),
        Fresh::Checking => (theme::MUTED, "Checking GitHub…", ""),
        Fresh::Comparing => (theme::MUTED, "Comparing your checkout…", ""),
        Fresh::Unread(why) => (theme::WARNING, "GitHub could not be checked", why),
    };
    note(div().text_color(rgb(colour)).child(said), under)
}

/// A line under a strip and, muted under it, what it means or what to do.
fn note(head: gpui::Div, under: &str) -> gpui::Div {
    let under = (!under.is_empty()).then(|| div().child(under.to_string()));
    div().w_full().pt_1().child(head).children(under)
}

impl Workspace {
    /// The strip at `at` as it fits on its row: its chips, those folded, and whether its buttons take a row of
    /// their own: too narrow for the one that shows, a `…` either side, beside them.
    fn stack_bits(&self, root: &str, at: At) -> (Vec<Chip>, Vec<Bit>, bool) {
        let chips = self.model.stack_strip(root);
        if chips.is_empty() {
            return Default::default();
        }
        let widths: Vec<f32> = chips.iter().map(chip_wide).collect();
        // Another stack's shows: this one from its foot.
        let me = chips.iter().position(|chip| chip.place == Place::Me).unwrap_or(0);
        let wide = self.strips_wide.borrow().get(&control(at, "strip")).copied().unwrap_or(360.);
        let base = (self.model.base_label(root).chars().count() as f32 * 6.).min(120.);
        let others = if self.model.strip_others(root).is_empty() { 0. } else { OTHERS };
        let wide = wide - others;
        let beside = wide + SEP - BASE - PLACE - WHOLE - base;
        let apart = beside < widths[me] + 2. * (DOTS + SEP);
        let room = if apart { wide + SEP - 16. - PLACE } else { beside };
        let bits = fold(&widths, me, DOTS + SEP, room, PLACE);
        (chips, bits, apart)
    }

    /// What a click on a strip's `part` does, by its label: `pr:2` (by place), `fold:1:5`, `base`, `base:0` (its
    /// open menu's row), `fetch`, `update`, `update:why`.
    pub(crate) fn stack_click(&mut self, root: String, at: At, part: &str, window: &Window, cx: &mut Context<Self>) {
        let menu = match part.split_once(':') {
            None if part == "base" => MenuOf::ReviewBase(at),
            None if part == "others" => MenuOf::ReviewOthers(at),
            None if part == "fetch" => {
                self.dispatch(Action::StackFetch { root }, self.input, window, cx);
                return;
            }
            None if part == "update" => {
                self.dispatch(Action::StackUpdate { root }, self.input, window, cx);
                return;
            }
            Some(("update", _)) => {
                self.dispatch(Action::StackUpdateWhy { root }, self.input, window, cx);
                return;
            }
            Some(("base", row)) => return self.row_menu_choose(row.parse().ok(), window, cx),
            Some(("fold", run)) => {
                let run = run.split_once(':').and_then(|(from, to)| Some((from.parse().ok()?, to.parse().ok()?)));
                let Some((from, to)) = run else { return };
                MenuOf::ReviewStack(at, from, to)
            }
            Some(("pr", n)) => {
                let chip = n.parse().ok().and_then(|n| self.model.stack_strip(&root).into_iter().nth(n));
                if let Some(number) = chip.and_then(|chip| chip.number) {
                    self.dispatch(Action::ChangesPr { root, number: Some(number) }, self.input, window, cx);
                }
                return;
            }
            _ => return,
        };
        self.open_row_menu(menu, true, window, cx);
    }

    /// The strip of the checkout at `root`; none unless its pull request is stacked or pushed to, its tasks have others, or what
    /// was picked there went (its note, and the base to leave it by).
    pub(crate) fn stack_strip(&self, root: &str, at: At, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let (chips, bits, apart) = self.stack_bits(root, at);
        let gone = self.model.change_pick(root).is_some_and(|pick| pick.gone);
        let others = self.model.strip_others(root).len();
        let update = self.own_row(root, control(at, "update"), cx);
        if chips.is_empty() && !gone && others == 0 && update.is_none() {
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
            let id = control(at, &format!("fold:{from}:{to}"));
            let numbers = [from, to].map(|n| chips[n].number.map_or(chips[n].name.clone(), |n| format!("#{n}")));
            let tip = if from == to { numbers[0].clone() } else { numbers.join(" to ") };
            let more = div().id(ElementId::Name(id.clone().into())).relative().flex_none().w(px(DOTS)).rounded_full();
            let more = more.flex().justify_center().child("…");
            let more = more.tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.clone().into()))));
            // The root alone: no pull request to pick, so no button.
            let more = more.when(chips[to].number.is_some(), |more| {
                let more = more.cursor_pointer().hover(|s| s.bg(rgb(theme::SELECTED))).child(self.controls.mark(id));
                more.on_click(cx.listener(move |this, _, window, cx| {
                    this.open_row_menu(MenuOf::ReviewStack(at, from, to), false, window, cx);
                }))
            });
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
        let others = (others > 0).then(|| self.others_button(root, at, chips.is_empty(), others, cx));
        let gone = gone.then(|| div().w_full().child(crate::changes::PICK_GONE));
        let whole = (!chips.is_empty()).then(|| self.whole_turn(root, at, cx));
        let behind = self.behind_row(root);
        let fetch = self.fetch_row(root, control(at, "fetch"), cx);
        // That GitHub does not answer, beside what was newer too.
        let fresh = self.stack_fresh(root).filter(|fresh| update.is_none() || matches!(fresh, Fresh::Unread(_)));
        let fresh = fresh.map(fresh_row);
        let strip = div().relative().flex_none().w_full().px_2().py_1();
        let strip = strip.border_b_1().border_color(rgb(theme::BORDER)).text_xs().text_color(rgb(theme::MUTED));
        // Its width as laid out: another, and what fits is told again.
        let (wide, key) = (self.strips_wide.clone(), control(at, "strip"));
        let laid = canvas(
            move |bounds, window, cx| {
                let now = f32::from(bounds.size.width);
                if wide.borrow_mut().insert(key.clone(), now) != Some(now) {
                    // After this draw: a refresh within one is dropped.
                    let handle = window.window_handle();
                    cx.defer(move |cx| drop(handle.update(cx, |_, window, _| window.refresh())));
                }
            },
            |_, _, _, _| {},
        );
        // Never a second row: a name wider than told is cut.
        let bits = div().flex_1().min_w_0().overflow_hidden().flex().items_center().gap_1().children(bits);
        let place = place.map(|place| div().flex_none().child(place));
        let row = div().flex().items_center().gap_1().child(bits).children(others).children(place);
        let (row, under) = match apart {
            true => (row, Some(div().pt_1().flex().justify_between().children(whole).child(base))),
            false => (row.children(whole).child(base), None),
        };
        Some(
            strip
                .child(laid.absolute().inset_0())
                .child(row)
                .children(under)
                .children(gone)
                .children(behind)
                .children(update)
                .children(fresh)
                .children(fetch)
                .children(self.rail_stack_menu(at, cx)),
        )
    }

    /// The pull requests the strip does not show, a menu: `+2 ▾`; with no strip, by the one that shows: `#991 ▾`.
    fn others_button(
        &self,
        root: &str,
        at: At,
        alone: bool,
        n: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let shown = self.model.shown_pr(root).filter(|_| alone).map(|pr| format!("#{} ▾", pr.number));
        let id = control(at, "others");
        let button = div().id(ElementId::Name(id.clone().into())).relative().flex_none().px_1().rounded_sm().border_1();
        button
            .border_color(rgb(theme::BORDER_STRONG))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::SELECTED)))
            .child(shown.unwrap_or_else(|| format!("+{n} ▾")))
            .child(self.controls.mark(id))
            .tooltip(|_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip("The task's pull requests".into()))))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_row_menu(MenuOf::ReviewOthers(at), false, window, cx);
            }))
    }

    /// `One | Whole`: one pull request, or the whole stack as one change; the one that shows lit.
    fn whole_turn(&self, root: &str, at: At, cx: &mut Context<Self>) -> gpui::Div {
        let on = self.model.change_pick(root).is_some_and(|pick| pick.whole);
        let half = |whole: bool, name: &'static str, tip: &'static str| {
            let (id, root) = (control(at, if whole { "whole" } else { "one" }), root.to_string());
            let lit = on == whole;
            div()
                .id(ElementId::Name(id.clone().into()))
                .relative()
                .px_1p5()
                .rounded_sm()
                .cursor_pointer()
                .text_color(rgb(if lit { theme::TEXT } else { theme::MUTED }))
                .when(lit, |half| half.bg(rgb(theme::SELECTED)))
                .hover(|s| s.text_color(rgb(theme::TEXT)))
                .child(name)
                .child(self.controls.mark(id))
                .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.into()))))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let pick = Action::ChangesWhole { root: root.clone(), whole };
                    this.dispatch(pick, this.input, window, cx);
                    cx.notify();
                }))
        };
        let turn = div().flex_none().flex().rounded_sm().border_1().border_color(rgb(theme::BORDER_STRONG));
        turn.child(half(false, "One", "One pull request at a time (ga)")).child(half(
            true,
            "Whole",
            "The whole stack as one change (ga)",
        ))
    }

    /// Under a whole stack out of step: who lacks whose last commit.
    pub(crate) fn behind_row(&self, root: &str) -> Option<gpui::Div> {
        let behind = self.model.prs_behind(root);
        let said: Vec<String> = behind.iter().map(|(over, under)| format!("#{over} is behind #{under}")).collect();
        let head = div().text_color(rgb(theme::WARNING)).child(said.join(", "));
        (!behind.is_empty()).then(|| note(head, "Lines with no number are in no pull request"))
    }

    /// Under the strip of a checkout behind its own pull request: so it says, and Update or what is in its way under it.
    pub(crate) fn own_row(&self, root: &str, id: String, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let (number, update) = self.model.own_update(root)?;
        let newer = format!("#{number} has newer commits on GitHub");
        let failed = format!("#{number} was not updated");
        let (head, under) = match update {
            Update::Updating => return Some(div().w_full().pt_1().child(format!("Updating #{number}…"))),
            Update::Offered => (newer, String::new()),
            Update::Failed(why) => (failed, why.to_string()),
            Update::Half => (failed, "Git changed some files. See git status".into()),
            Update::Uncommitted => (newer, "Commit or stash your changes to update".into()),
            Update::Programs => (newer, "Its git config runs programs: use git pull".into()),
            Update::Working => (newer, "Wait for the agent working here to update".into()),
            Update::Parted { here, there } => {
                let commits = if here == 1 { "commit" } else { "commits" };
                let under = format!("{here} {commits} only here, {there} only on GitHub");
                (format!("#{number} and your branch have parted"), under)
            }
        };
        let button = matches!(update, Update::Offered | Update::Failed(_)).then(|| {
            let press = Action::StackUpdate { root: root.to_string() };
            self.line_button(id.clone(), "Update", press, cx)
        });
        let head = div().text_color(rgb(theme::WARNING)).child(head);
        let head = div().flex().items_center().gap_2().child(head).children(button);
        let Some((words, open)) = self.model.own_words(root) else { return Some(note(head, &under)) };
        // Git's own words, under a line that opens them.
        let id = format!("{id}:why");
        let why = Action::StackUpdateWhy { root: root.to_string() };
        let fold = div()
            .id(ElementId::Name(id.clone().into()))
            .relative()
            .flex()
            .items_center()
            .gap_1()
            .cursor_pointer()
            .hover(|s| s.text_color(rgb(theme::TEXT)))
            .child(crate::ui::fold_mark(open).text_color(rgb(theme::MUTED)))
            .child(under)
            .child(self.controls.mark(id.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(why.clone(), this.input, window, cx);
                cx.notify();
            }));
        let words = open.then(|| {
            div()
                .id(ElementId::Name(format!("{id}:words").into()))
                .mt_1()
                .px_2()
                .py_1()
                .max_h(px(120.))
                .overflow_y_scroll()
                .rounded_sm()
                .bg(rgb(theme::BACKGROUND))
                .font_family(crate::terminal::font_family())
                .child(words.to_string())
        });
        Some(div().w_full().pt_1().child(head).child(fold).children(words))
    }

    /// A button at the end of a line under a strip.
    fn line_button(
        &self,
        id: String,
        name: &'static str,
        press: Action,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .id(ElementId::Name(id.clone().into()))
            .relative()
            .flex_none()
            .px_1()
            .rounded_sm()
            .border_1()
            .border_color(rgb(theme::PRIMARY))
            .text_color(rgb(theme::PRIMARY))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::SELECTED)))
            .child(name)
            .child(self.controls.mark(id))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(press.clone(), this.input, window, cx);
                cx.notify();
            }))
    }

    /// Under a strip whose commits are not all on this Mac: how many, and the button that fetches them.
    pub(crate) fn fetch_row(&self, root: &str, id: String, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let row = div().w_full().pt_1().flex().items_center().gap_2();
        let missing = match self.model.stack_fetch(root)? {
            Fetch::Fetching => return Some(row.child("Fetching the stack…")),
            Fetch::Missing(n) => {
                // Beside the checkout's own (`own_row`).
                let other = if self.model.own_brings(root) { "other " } else { "" };
                if n == 1 {
                    format!("1 {other}pull request is not on this Mac")
                } else {
                    format!("{n} {other}pull requests are not on this Mac")
                }
            }
        };
        let button = self.line_button(id, "Fetch stack", Action::StackFetch { root: root.to_string() }, cx);
        Some(row.child(div().flex_none().child(missing)).child(button))
    }

    /// The second display's menu of its strip, under it: its window is not where the others are drawn.
    fn rail_stack_menu(&self, at: At, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (menu, items) = self.model.row_menu().filter(|_| at == At::Rail)?;
        if !matches!(
            menu.row,
            MenuOf::ReviewBase(At::Rail) | MenuOf::ReviewStack(At::Rail, ..) | MenuOf::ReviewOthers(At::Rail)
        ) {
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
        self.menu_follow("rail-base", menu.selected);
        let rows = div().id("rail-base-rows").flex().flex_col().max_h(px(400.)).overflow_y_scroll().children(rows);
        let list = list
            .child(self.bars.rounded("rail-base", rows, crate::scrollbar::Fade::to(theme::RAISED)))
            .on_mouse_down_out(close);
        // Over the strip: a press on the base's button only closes them.
        let over = div().absolute().inset_0().occlude().child(list);
        Some(gpui::deferred(over).with_priority(1).into_any_element())
    }

    /// A strip as the state gives it: each chip's place and rect, each `…`'s, the base's; never a number or a name.
    pub(crate) fn stack_json(&self, root: &str, at: At) -> serde_json::Value {
        let (strip, bits, _) = self.stack_bits(root, at);
        if strip.is_empty() {
            return serde_json::Value::Null;
        }
        let bounds = |part: &str| self.controls.bounds(&control(at, part)).map(crate::rect);
        let chip = |(n, chip): (usize, Chip)| {
            let row = chip.number.and_then(|_| bounds(&format!("pr:{n}")));
            serde_json::json!({ "place": chip.place, "row": row })
        };
        let picked = self.model.change_pick(root).is_some_and(|pick| pick.base.is_some());
        let chips: Vec<_> = strip.into_iter().enumerate().map(chip).collect();
        let folds: Vec<_> = (bits.iter())
            .filter_map(|bit| match bit {
                Bit::Fold(from, to) => Some(serde_json::json!({
                    "from": from, "to": to, "button": bounds(&format!("fold:{from}:{to}")),
                })),
                _ => None,
            })
            .collect();
        let missing = match self.model.stack_fetch(root) {
            Some(Fetch::Missing(n)) => n,
            _ => 0,
        };
        serde_json::json!({
            "chips": chips, "folds": folds, "base": { "picked": picked, "button": bounds("base") },
            "missing": missing, "fetch": bounds("fetch"),
            "update": self.model.own_update(root).map(|(_, update)| match update {
                Update::Offered => "offered",
                Update::Failed(_) => "failed",
                Update::Updating => "updating",
                Update::Uncommitted => "uncommitted",
                Update::Half => "half",
                Update::Programs => "programs",
                Update::Working => "working",
                Update::Parted { .. } => "parted",
            }),
            "update_button": bounds("update"),
            "fresh": self.stack_fresh(root).map(|fresh| match fresh {
                Fresh::Current => "current",
                Fresh::Checking => "checking",
                Fresh::Comparing => "comparing",
                Fresh::NothingNewer => "nothing_newer",
                Fresh::Unread(_) => "unread",
            }),
            // Whether git's words are open; null: it said none.
            "update_why": self.model.own_words(root).map(|(_, open)| open),
            "whole": self.model.whole_at(root).is_some(), "behind": self.model.prs_behind(root).len(),
        })
    }
}
