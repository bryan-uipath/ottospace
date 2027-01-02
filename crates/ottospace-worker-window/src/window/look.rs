//! The app's look, mirrored (`ottospace-core`'s `theme`, `ui::button`, `ui::dialog`): its colours
//! and controls, so the worker's window reads as ottospace's. Looks only: the caller adds clicks.

use gpui::{Div, FontWeight, SharedString, Stateful, div, prelude::*, px, rgb};

pub(crate) const BACKGROUND: u32 = 0x09090b;
pub(crate) const RAISED: u32 = 0x18181b;
pub(crate) const WELL: u32 = 0x101013;
pub(crate) const SELECTED: u32 = 0x27272a;
pub(crate) const BORDER: u32 = 0x27272a;
pub(crate) const BORDER_STRONG: u32 = 0x3f3f46;
pub(crate) const TEXT: u32 = 0xfafafa;
pub(crate) const MUTED: u32 = 0x9f9fa9;
pub(crate) const PRIMARY: u32 = 0x00b8db;
pub(crate) const OK: u32 = 0x00d492;
pub(crate) const WARN: u32 = 0xffb900;
pub(crate) const ERROR: u32 = 0xff8484;
const CONTROL: f32 = 26.;

/// A button's kind: one `Primary` a screen, right-most.
pub(crate) enum Kind {
    Primary,
    Secondary,
    Ghost,
}

/// A button, `key` its cap after the label (`↵`, `esc`).
pub(crate) fn button(
    id: impl Into<SharedString>,
    kind: Kind,
    label: impl Into<SharedString>,
    key: Option<&'static str>,
) -> Stateful<Div> {
    let d = div()
        .id(id.into())
        .flex()
        .flex_none()
        .items_center()
        .gap(px(7.))
        .h(px(CONTROL))
        .px(px(9.))
        .rounded(px(4.))
        .text_size(px(12.))
        .cursor_pointer()
        .child(label.into());
    let d = match kind {
        Kind::Primary => {
            d.bg(rgb(PRIMARY)).text_color(rgb(BACKGROUND)).font_weight(FontWeight::SEMIBOLD).hover(|s| s.opacity(0.9))
        }
        Kind::Secondary => d
            .border_1()
            .border_color(rgb(BORDER_STRONG))
            .bg(rgb(RAISED))
            .text_color(rgb(TEXT))
            .hover(|s| s.bg(rgb(SELECTED))),
        Kind::Ghost => d.text_color(rgb(MUTED)).hover(|s| s.bg(rgb(SELECTED)).text_color(rgb(TEXT))),
    };
    let filled = matches!(kind, Kind::Primary);
    d.children(key.map(|k| {
        let cap = div().px(px(4.)).rounded(px(3.)).border_1().text_size(px(10.)).font_weight(FontWeight::NORMAL);
        match filled {
            true => cap.border_color(gpui::black().opacity(0.28)).bg(gpui::black().opacity(0.12)),
            false => cap.border_color(rgb(BORDER_STRONG)).text_color(rgb(MUTED)),
        }
        .child(k)
    }))
}

/// A box and its label: the box is the control (ticked: filled, with a check).
pub(crate) fn checkbox(id: impl Into<SharedString>, on: bool, label: impl Into<SharedString>) -> Stateful<Div> {
    let mark = div()
        .absolute()
        .left_0()
        .top(px(2.))
        .size(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(0x52525b))
        .when(on, |d| {
            d.bg(rgb(TEXT))
                .border_color(rgb(TEXT))
                .text_color(rgb(BACKGROUND))
                .text_size(px(10.))
                .font_weight(FontWeight::BOLD)
                .child("✓")
        });
    // Not a flex row: a wrapped label there is measured one line high.
    div().id(id.into()).relative().pl(px(22.)).cursor_pointer().child(mark).child(label.into())
}

/// Two to four options, one chosen (the app's `ui::dialog::segments`): `segment`s in a well.
pub(crate) fn segments(options: impl IntoIterator<Item = Stateful<Div>>) -> Div {
    let well = div().flex().flex_none().p(px(2.)).gap(px(2.)).rounded(px(7.)).bg(rgb(WELL));
    well.border_1().border_color(rgb(BORDER)).children(options)
}

/// An option of `segments`. Chosen: a lifted fill, never the accent.
pub(crate) fn segment(id: impl Into<SharedString>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .items_center()
        .h(px(CONTROL - 4.))
        .px(px(9.))
        .rounded(px(5.))
        .text_size(px(12.))
        .text_color(rgb(if on { TEXT } else { MUTED }))
        .cursor_pointer()
        // Every option has its edge, so choosing one moves nothing.
        .border_1()
        .border_color(gpui::transparent_black())
        .when(on, |d| d.bg(rgb(SELECTED)).border_color(rgb(BORDER_STRONG)))
        .hover(|s| s.text_color(rgb(TEXT)))
        .child(label.into())
}

/// A screen's card: `title`, one muted line of `purpose`, the body, then the action row.
pub(crate) fn card(title: impl Into<SharedString>, purpose: Option<SharedString>) -> Div {
    let words = div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(title.into()))
        .children(purpose.map(muted));
    div()
        // A set width: shrunk to fit, a wrapped line is measured one line high.
        .w(px(520.))
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(14.))
        .p(px(16.))
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(RAISED))
        .child(words)
}

/// The action row: `left` alone, then the buttons, the primary right-most.
pub(crate) fn actions(left: Option<Stateful<Div>>, right: Vec<Stateful<Div>>) -> Div {
    div().flex().items_center().gap(px(8.)).children(left).child(div().flex_1()).children(right)
}

pub(crate) fn muted(text: impl Into<SharedString>) -> Div {
    div().text_size(px(12.)).text_color(rgb(MUTED)).child(text.into())
}

/// A line in `color` (`OK`, `WARN`, `ERROR`): never the colour alone, the words say it too.
pub(crate) fn said(color: u32, text: impl Into<SharedString>) -> Div {
    div().text_size(px(12.)).text_color(rgb(color)).child(text.into())
}

/// Large and spaced: the code to type, the digits to compare.
pub(crate) fn big(text: impl Into<SharedString>, size: f32) -> Div {
    div()
        .py(px(10.))
        .flex()
        .justify_center()
        .rounded(px(6.))
        .bg(rgb(WELL))
        .border_1()
        .border_color(rgb(BORDER))
        .text_size(px(size))
        .font_family(if cfg!(windows) { "Consolas" } else { "Menlo" })
        .child(text.into())
}

/// A section of the main view: its muted heading, then rows.
pub(crate) fn section(title: &'static str) -> Div {
    div().flex().flex_col().gap(px(6.)).pt(px(14.)).child(
        div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(MUTED)).child(title.to_uppercase()),
    )
}
