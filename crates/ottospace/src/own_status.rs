//! The status bar's items that `config.ts` gives (`ottospace_core::model::own_status`), in the shell: read by bun as they
//! fall due while the bar is on show (`config_ts.rs`), each drawn in a place whose width never changes.

use gpui::{AnyView, Context, Div, Stateful, Window, div, prelude::*, px, svg};
use ottospace_core::live::File;
use ottospace_core::model::config_ts::Step;
use ottospace_core::model::own_status::{Icon, LOCKED_MS, PLACES, Place, Tone};
use ottospace_core::{Action, Axis, Origin, theme};

use crate::live::{Live, name};
use crate::look::rgb;
use crate::status_bar::{GAP, ICON, core_dots, width};
use crate::{Tooltip, Workspace, cut_text, loop_ms, now_ms, rect};

fn icon_of(icon: Icon) -> &'static str {
    match icon {
        Icon::Check => "icons/run-done.svg",
        Icon::X => "icons/dismiss.svg",
        Icon::Warning => "icons/run-critical.svg",
        Icon::Clock => "icons/routines.svg",
        Icon::Robot => "icons/robot.svg",
        Icon::Web => "icons/tool-web.svg",
    }
}

/// The control of the item at `at`: its title is the user's words, and controls are in the state.
fn control(at: usize) -> String {
    format!("status:item-{at}")
}

/// A place's width in points: its digits, and an icon's room whether or not it has one now.
fn place_width(place: &Place, window: &Window) -> f32 {
    width(window, &"0".repeat(place.own.chars.into())) + ICON
}

fn color_of(tone: Option<Tone>) -> theme::Token {
    match tone {
        Some(Tone::Error) => theme::ERROR,
        Some(Tone::Warning) => theme::WARNING,
        Some(Tone::Dim) | None => theme::MUTED,
    }
}

impl Workspace {
    /// Reads the item due next, while the bar is on show and the Mac is neither locked nor just awake.
    pub(crate) fn tick_status_items(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = now_ms();
        // Each tick: it finds a sleep by what passed since the last look.
        self.config_ts.looks.look(now, loop_ms());
        let next = self.model.item_next(self.status_fit.get().items_hidden, now).map(|(at, id)| (at, id.to_string()));
        let due = next.as_ref().map_or(Err(None), |(at, _)| self.reads_at(*at, now, false, window));
        self.config_ts.items_at = due.err().flatten();
        if let (Ok(()), Some((_, id))) = (due, next) {
            self.dispatch(Action::ConfigTs(Step::ItemRead { id }), Origin::System, window, cx);
        }
    }

    /// Reads the list of tags due next, on the same terms, but the first of a text with the window out of sight too:
    /// a task may start of its own.
    pub(crate) fn tick_tags(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = now_ms();
        let next = self.model.tags_next(now).map(|(at, title)| (at, title.to_string()));
        let due = next.as_ref().map_or(Err(None), |(at, _)| self.reads_at(*at, now, *at == 0, window));
        self.config_ts.tags_at = due.err().flatten();
        if let (Ok(()), Some((_, title))) = (due, next) {
            self.dispatch(Action::ConfigTs(Step::TagsRead { title }), Origin::System, window, cx);
        }
    }

    /// Whether what is due `at` may run now, `unseen` also with the window out of sight; `Err`: when to look again, none
    /// where the frame that shows it wakes the loop.
    fn reads_at(&mut self, at: u64, now: u64, unseen: bool, window: &Window) -> Result<(), Option<u64>> {
        let at = at.max(self.config_ts.looks.look(now, loop_ms()));
        // SAFETY: GPUI's own view, on the main thread.
        if !unseen && !crate::ns_view(window).is_some_and(|view| unsafe { ottospace_mac::window::visible(view) }) {
            return Err(None);
        }
        if at > now {
            return Err(Some(at));
        }
        if ottospace_mac::window::screen_locked() {
            self.config_ts.looks.wait(now + LOCKED_MS);
            return Err(Some(now + LOCKED_MS));
        }
        Ok(())
    }

    /// Tells the live process what is live now, and the Mac's load.
    pub(crate) fn tick_live_items(&mut self, window: &Window) {
        let live = self.model.items_live(self.status_fit.get().items_hidden);
        let file = |(hash, ids): (Option<&str>, _)| File {
            name: name(hash.is_none()).into(),
            hash: hash.map_or_else(|| self.config_ts.ours.hash(), String::from),
            ids,
        };
        let files: Vec<File> = live.into_iter().map(file).collect();
        // SAFETY: GPUI's own view, on the main thread.
        let shows = || crate::ns_view(window).is_some_and(|view| unsafe { ottospace_mac::window::visible(view) });
        let want = if files.is_empty() || !shows() { Vec::new() } else { files };
        if let Some(reader) = &self.usage_reader {
            reader.whole.store(!want.is_empty(), std::sync::atomic::Ordering::Relaxed);
        }
        if want.is_empty() {
            return self.config_ts.live.iter_mut().for_each(Live::rest);
        }
        let load = self.model.load_json(&self.status_usage, &self.status_busy);
        if let Some(live) = self.live_process() {
            live.now(want, load);
        }
    }

    /// Each place's width with its gap, for `status_bar::fit`.
    pub(crate) fn item_widths(&self, window: &Window) -> [f32; PLACES] {
        let mut all = [0.; PLACES];
        for (width, place) in all.iter_mut().zip(self.model.status_items(now_ms())) {
            *width = place_width(&place, window) + GAP;
        }
        all
    }

    pub(crate) fn item_segments(&self, hidden: usize, window: &Window, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let places = self.model.status_items(now_ms());
        let shown = places.len().saturating_sub(hidden);
        places.iter().take(shown).enumerate().map(|(at, place)| self.item_segment(at, place, window, cx)).collect()
    }

    fn item_segment(&self, at: usize, place: &Place, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let color = color_of(place.tone());
        let dim = place.dim || place.tone() == Some(Tone::Dim);
        let tip = place.hover(|ms| ottospace_core::calendar::clock(ms, crate::calendar::zone_offset(ms)));
        let icon = place.item.and_then(|item| item.icon).map(icon_of);
        let icon = icon.map(|path| svg().path(path).size(px(12.)).flex_none().text_color(rgb(color)));
        let id = place.own.id.clone();
        // As the load's own segment: a dot between, each part's dots after its text. What has no room is cut.
        let parts = place.parts().enumerate().flat_map(|(n, (part, tone))| {
            let between = (n > 0).then(|| div().flex_none().text_color(rgb(theme::BORDER_STRONG)).child("·"));
            let text = div()
                .flex_none()
                .text_color(rgb(color_of(tone)))
                .when(tone == Some(Tone::Dim) && !dim, |d| d.opacity(0.55))
                .child(part.text.clone());
            between.into_iter().chain([text]).chain(core_dots(&part.dots))
        });
        let parts: Vec<Div> = parts.collect();
        div()
            .id(("status-item", at))
            .relative()
            .flex_none()
            .w(px(place_width(place, window)))
            .h_full()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_color(rgb(color))
            .when(dim, |d| d.opacity(0.55))
            .children(icon)
            .map(|d| match parts.is_empty() {
                true => d.child(cut_text(place.text().to_string())),
                false => d.child(
                    div().flex().flex_1().min_w_0().overflow_hidden().items_center().gap(px(6.)).children(parts),
                ),
            })
            .child(crate::mark(&self.marks, crate::Mark::StatusItem(at)))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
            .when(place.waits || place.off || place.opens(), |d| {
                // The item drawn: another in its place by the click is not the one clicked.
                d.cursor_pointer().child(self.controls.mark(control(at))).on_click(cx.listener(
                    move |this, e: &gpui::ClickEvent, window, cx| {
                        let axis = if e.modifiers().shift { Axis::Down } else { Axis::Right };
                        this.dispatch(
                            Action::ConfigTs(Step::ItemClick { id: id.clone(), axis }),
                            this.input,
                            window,
                            cx,
                        );
                        cx.notify();
                    },
                ))
            })
    }

    /// A sneak label's click on the item at `at`.
    pub(crate) fn click_status_item(&mut self, at: usize, window: &Window, cx: &mut Context<Self>) {
        let id = self.model.status_items(now_ms()).get(at).map(|place| place.own.id.clone());
        if let Some(id) = id {
            self.dispatch(Action::ConfigTs(Step::ItemClick { id, axis: Axis::Right }), self.input, window, cx);
        }
    }

    /// The lists of tags as the state gives them: no title and no name.
    pub(crate) fn tag_lists_json(&self) -> serde_json::Value {
        let list = |(waits, read, failed)| serde_json::json!({ "waits": waits, "read": read, "failed": failed });
        self.model.tag_lists().into_iter().map(list).collect()
    }

    /// The items as the state gives them, never a word of theirs: how often each is read (0: live), whether it froze too often (`off`), waits for the user,
    /// was read, failed, is dimmed, a click opens something, and where it was drawn.
    pub(crate) fn status_items_json(&self) -> serde_json::Value {
        let marks = self.marks.borrow();
        let item = |(at, place): (usize, Place)| {
            let drawn = marks.get(&crate::Mark::StatusItem(at)).copied().map(rect);
            serde_json::json!({ "every_ms": place.own.every, "built_in": place.built_in, "live": place.own.live, "off": place.off, "waits": place.waits, "read": place.read.is_some(),
                "failed": place.failed.is_some(), "dim": place.dim, "opens": place.opens(), "rect": drawn })
        };
        self.model.status_items(now_ms()).into_iter().enumerate().map(item).collect()
    }
}
