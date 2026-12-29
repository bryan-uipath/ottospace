//! Every component in every state, for a test run only (`ui_gallery`, `control::test_refusal`):
//! `scripts/shot ui-gallery` pictures it, so `scripts/shot --compare` shows any change to one.

use gpui::{AnyElement, Div, ElementId, SharedString, div, prelude::*, px};
use ottospace_core::features::Stage;
use ottospace_core::{Mode, notice, theme};

use super::{Button, Face, Pill, Row, Side, State, Tip, dialog};

use crate::look::rgb;

/// A component's name over its row of cases.
fn group(name: &'static str, cases: impl IntoIterator<Item = AnyElement>) -> Div {
    let title = div().text_size(px(theme::TEXT_XS)).text_color(rgb(theme::MUTED)).child(name);
    let cases = div().flex().flex_wrap().items_center().gap(px(theme::SPACE_3)).children(cases);
    div().flex().flex_col().gap(px(theme::SPACE_1_5)).child(title).child(cases)
}

/// One case and its caption below it.
fn case(caption: impl Into<SharedString>, element: impl IntoElement) -> AnyElement {
    let caption = div().text_size(px(theme::TEXT_2XS)).text_color(rgb(theme::MUTED)).child(caption.into());
    div().flex().flex_col().items_start().gap(px(theme::SPACE_1)).child(element).child(caption).into_any_element()
}

fn id(name: String) -> ElementId {
    ElementId::Name(name.into())
}

fn buttons() -> Div {
    let kinds = [
        ("primary", Button::Primary("Transcribe".into())),
        ("secondary", Button::Secondary("Decline".into())),
        ("icon", Button::Icon(crate::slide::PULL)),
        ("ghost", Button::Ghost(Face::Label("Stop".into()))),
        ("ghost icon", Button::Ghost(Face::Icon("icons/plus.svg"))),
        ("danger", Button::Danger("Clear slot".into())),
        ("danger primary", Button::DangerPrimary("Delete worktree".into())),
    ];
    let rows = kinds.into_iter().map(|(name, kind)| {
        let cases = State::ALL.map(|state| {
            case(format!("{state:?}"), super::button(id(format!("{name}{state:?}")), kind.clone(), state))
        });
        group(name, cases)
    });
    div().flex().flex_col().gap(px(theme::SPACE_2)).children(rows)
}

fn pills() -> Div {
    let keys =
        [(false, false, "key"), (true, false, "key lit"), (false, true, "key small"), (true, true, "key small lit")]
            .map(|(lit, small, name)| case(name, super::pill("⌘", Pill::Key { lit, small })));
    let modes = [("LIST", Mode::List), ("SELECT", Mode::Visual), ("APP", Mode::App)]
        .map(|(text, mode)| case("mode", super::pill(text, Pill::Mode(theme::accent(mode)))));
    let away = case("mode away", super::pill("NORMAL", Pill::ModeAway(theme::MUTED)));
    group("pill", keys.into_iter().chain(modes).chain([away]))
}

/// The new-task box's attachments: plain, and in an accent, each with its ×.
fn chips() -> Div {
    let x = || div().px(px(theme::SPACE_1)).text_color(rgb(theme::MUTED)).child("×");
    let cases = [("plain", None, "Workspace · checkout"), ("accent", Some(theme::VISUAL), "Meeting · Team sync")]
        .map(|(name, accent, text)| case(name, super::chip(text, accent).child(x())));
    group("chip", cases)
}

/// Depth: a lifted dialog with a well in it.
fn depth() -> Div {
    let well = super::well(div().h(px(36.)));
    let dialog = super::lifted(div().w(px(260.)).p(px(theme::SPACE_3))).child(well);
    group("lifted, well", [case("dialog", dialog)])
}

/// An empty panel: with its adds, and with words alone.
fn empties() -> Div {
    let panel = |d: Div| div().w(px(200.)).h(px(150.)).flex().bg(rgb(theme::RAISED)).child(d);
    let adds = [("New project", true), ("Jot an idea", false)]
        .map(|(label, hero)| super::empty_add(id(format!("empty-{label}")), label, hero).into_any_element());
    let add = super::empty("icons/projects.svg", None, adds.into());
    let words = super::empty("icons/history.svg", Some("No sessions yet"), Vec::new());
    group("empty", [case("adds", panel(add)), case("words", panel(words))])
}

fn rows() -> Div {
    let width = |d: gpui::Stateful<Div>| div().w(px(220.)).child(d);
    let rows = [("normal", Row::Normal), ("dim", Row::Dim)].map(|(name, row)| {
        let states = [State::Rest, State::Hover, State::Focus];
        let cases = states.map(|state| {
            let r = super::list_row(id(format!("row-{name}{state:?}")), row, state).child("fix the login loop");
            case(format!("{state:?}"), width(r))
        });
        group(name, cases)
    });
    let headings =
        [(true, State::Rest), (false, State::Rest), (true, State::Hover), (true, State::Focus)].map(|(open, state)| {
            let h = super::section_heading(id(format!("heading{open}{state:?}")), open, "app-api", 3, None, state);
            case(format!("{} {state:?}", if open { "open" } else { "folded" }), width(h))
        });
    // A tree: a heading, one in it, and that one's leaf.
    let heading = |name: &'static str, depth| {
        super::nested(super::section_heading(id(format!("nested-{name}")), true, name, 1, None, State::Rest), depth)
    };
    let leaf = super::list_row(id("nested-leaf".into()), Row::Normal, State::Rest).child("fix-login");
    let tree = div().w(px(220.)).child(heading("Repos", 0)).child(heading("app", 1)).child(super::nested(leaf, 1));
    let nested = group("nested", [case("0, 1, a leaf at 1", tree)]);
    let headings = group("section heading", headings);
    div().flex().flex_col().gap(px(theme::SPACE_2)).children(rows).child(headings).child(nested)
}

/// A filter list's rows (the palette's): one line, and a flag's two (on; off), at rest
/// and highlighted. Then the stage's icon with its tooltip.
fn filter_rows() -> Div {
    use ottospace_core::commands::FeatureChoice;
    use ottospace_core::features::Feature;
    let width = |d: gpui::Stateful<Div>| div().w(px(300.)).bg(rgb(theme::RAISED)).child(d);
    let looks = [(false, "rest"), (true, "selected")];
    let one = looks.map(|(selected, name)| {
        let row = crate::dialog::filter_row(id(format!("filter-one-{name}")), selected);
        case(format!("one line {name}"), width(row.child(crate::cut_text("Terminal Right").flex_1()).child("⌘D")))
    });
    let flags = [(Feature::SideQuestions, true), (Feature::Whisper, false)];
    let two = looks.into_iter().zip(flags).enumerate().map(|(at, ((selected, name), (feature, on)))| {
        let row = crate::dialog::filter_row(id(format!("filter-two-{name}")), selected);
        let row = crate::commands::flag_row(row, 1000 + at, &FeatureChoice { feature, on });
        case(format!("flag {name}"), width(row))
    });
    let tip = div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(theme::SPACE_1))
        .children(super::stage_icon(Stage::Experimental))
        .child(super::tooltip(Stage::Experimental.label().into(), Tip::Hint));
    let stage = case("stage icon, hover", tip);
    group("filter row", one.into_iter().chain(two).chain([stage]))
}

fn header() -> Div {
    let header = super::panel_header("Tasks").child(div().flex_1()).child(super::button(
        "gallery-add",
        Button::Ghost(Face::Icon("icons/plus.svg")),
        State::Rest,
    ));
    group("panel header", [div().w(px(260.)).bg(rgb(theme::RAISED)).child(header).into_any_element()])
}

fn rails() -> Div {
    let icon = || gpui::svg().path("icons/tasks.svg").size(px(theme::ICON)).text_color(rgb(theme::MUTED));
    let cells = [Side::Left, Side::Right].map(|side| {
        let looks = [("rest", None, State::Rest), ("hover", None, State::Hover), ("focus", None, State::Focus)]
            .into_iter()
            .chain([("open", Some(theme::PRIMARY), State::Rest)])
            .chain([("open focus", Some(theme::PRIMARY), State::Focus)]);
        let name = match side {
            Side::Left => "left",
            Side::Right => "right",
        };
        // As wide as its rail: the right one is narrower.
        let width = match side {
            Side::Left => crate::RAIL,
            Side::Right => crate::drawer_rail::WIDTH,
        };
        let cases = looks.map(|(look, open, state)| {
            let cell = super::rail_cell(id(format!("rail-{name}-{look}")), side, open, state).child(icon());
            case(look, div().w(px(width)).bg(rgb(theme::BACKGROUND)).child(cell))
        });
        group(if matches!(side, Side::Left) { "rail cell, left" } else { "rail cell, right" }, cases)
    });
    div().flex().flex_col().gap(px(theme::SPACE_2)).children(cells)
}

fn tips() -> Div {
    let tips = [("hint", Tip::Hint, "Collapse into the rail · ⌘⇧R"), ("drag", Tip::Drag, "app-api · cargo test")]
        .map(|(name, tip, text)| case(name, super::tooltip(text.into(), tip)));
    group("tooltip", tips)
}

fn dividers() -> Div {
    let looks = [State::Rest, State::Hover, State::Pressed];
    let cases = looks.into_iter().flat_map(|state| {
        [ottospace_core::Axis::Right, ottospace_core::Axis::Down].map(|axis| {
            let grab = super::divider(id(format!("divider-{axis:?}{state:?}")), axis, state);
            // Two panes' borders, the grab over the line between them.
            let panes = div().size(px(60.)).relative().border_1().border_color(rgb(theme::BORDER));
            let grab = match axis {
                ottospace_core::Axis::Right => div().absolute().top_0().bottom_0().left(px(27.)).child(grab),
                ottospace_core::Axis::Down => div().absolute().left_0().right_0().top(px(27.)).child(grab),
            };
            case(format!("{axis:?} {state:?}"), panes.child(grab))
        })
    });
    group("divider", cases)
}

fn notices() -> Div {
    let levels = [
        (notice::Level::Error, "!", "error"),
        (notice::Level::Warning, "▲", "warning"),
        (notice::Level::Info, "ⓘ", "info"),
        (notice::Level::Meeting, "◷", "meeting"),
    ];
    let lines = levels.map(|(level, glyph, name)| {
        let text = format!("A made-up {name} line");
        let close = super::button(name, Button::Ghost(Face::Label("×".into())), State::Rest);
        div()
            .w(px(420.))
            .child(super::notice_line(level, glyph, div().flex_1().child(text)).child(close))
            .into_any_element()
    });
    group("notice line", lines)
}

fn shimmers() -> Div {
    let phases = [("still", None), ("a third in", Some(0.33)), ("two thirds in", Some(0.66))];
    let lines = phases.map(|(name, phase)| {
        let line = div().w(px(200.)).text_size(px(theme::TEXT_XS)).text_color(rgb(theme::MUTED));
        case(name, line.child(super::shimmer("Reticulating… · 0:06", phase)))
    });
    group("shimmer", lines)
}

/// A dialog's buttons with their keys, in each state that differs.
fn dialog_buttons() -> Div {
    let kinds: [(&str, Button, &[&'static str]); 5] = [
        ("primary", Button::Primary("Keep slot".into()), &["↵"]),
        ("secondary", Button::Secondary("Cancel".into()), &[]),
        ("ghost", Button::Ghost(Face::Label("Offer again".into())), &[]),
        ("danger", Button::Danger("Clear slot".into()), &[]),
        ("danger primary", Button::DangerPrimary("Delete worktree".into()), &["⌘", "↵"]),
    ];
    let rows = kinds.into_iter().map(|(name, kind, keys)| {
        let cases = State::ALL.map(|state| {
            let button = dialog::action(id(format!("dialog-{name}{state:?}")), kind.clone(), keys, state);
            case(format!("{state:?}"), button)
        });
        group(name, cases)
    });
    let closes = [State::Rest, State::Hover, State::Focus]
        .map(|state| case(format!("{state:?}"), dialog::close(id(format!("close{state:?}")), state)));
    div().flex().flex_col().gap(px(theme::SPACE_2)).children(rows).child(group("close ×", closes))
}

/// Segments, choice rows, a field with its test, the summary line, the windows that match.
fn dialog_controls() -> Div {
    let offer = |name: &str, focus: bool, take: bool| {
        let options = [("Offer it", "O", !take), ("Take it", "T", take)].map(|(label, key, on)| {
            dialog::segment(id(format!("seg-{name}-{label}")), label, Some(key), on, State::Rest)
        });
        dialog::segments(options, focus)
    };
    let segments = group(
        "segments",
        [
            case("rest", offer("rest", false, false)),
            case("other chosen", offer("other", false, true)),
            case("focus", offer("focus", true, false)),
        ],
    );
    let rows = [
        ("box on", false, true, State::Rest),
        ("box off", false, false, State::Rest),
        ("box hover", false, false, State::Hover),
        ("round on", true, true, State::Rest),
        ("round focus", true, false, State::Focus),
    ]
    .map(|(name, radio, on, state)| {
        let row = dialog::choice_row(id(format!("choice-{name}")), radio, on, "Kind", Some("panel".into()), state);
        case(name, row)
    });
    let tests = ["is", "contains", "starts with"]
        .map(|test| dialog::segment(id(format!("test-{test}")), test, None, test == "contains", State::Rest));
    let field = div()
        .w(px(360.))
        .flex()
        .gap(px(theme::SPACE_1_5))
        .child(dialog::segments(tests, false))
        .child(dialog::text_box(true).child("Standup"));
    let windows = vec![
        dialog::Listed { taken: true, title: "Weekly sync".into(), detail: "900×700 · display 1".into() },
        dialog::Listed { taken: false, title: "Huddle".into(), detail: "small · panel".into() },
    ];
    let summary = dialog::summary("Waits for any Meetings window, the largest, and offers it.");
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SPACE_2))
        .child(segments)
        .child(group("choice row", rows))
        .child(group("field with a test", [case("contains, focused", field)]))
        .child(group("summary line", [case("headline", div().w(px(360.)).child(summary))]))
        .child(group("windows that match", [case("one of two", div().w(px(360.)).child(dialog::window_list(windows)))]))
}

/// A question and a form, whole, as a dialog draws them: the questions left, the form right.
fn dialog_examples() -> (Div, Div) {
    let x = |name: &str| dialog::close(id(format!("x-{name}")), State::Rest);
    let quit = dialog::frame(
        dialog::QUESTION,
        "Quit Taloplex?",
        Some("Two programs are still running.".into()),
        x("quit"),
        Some(div().text_size(px(theme::TEXT_XS)).child("npm run dev · in shop").child("cargo watch · in docs")),
        dialog::actions(
            None,
            None,
            vec![
                dialog::action("q-cancel", Button::Secondary("Cancel".into()), &[], State::Rest).into_any_element(),
                dialog::action("q-quit", Button::Primary("Quit".into()), &["↵"], State::Rest).into_any_element(),
            ],
        ),
    );
    let delete = dialog::frame(
        dialog::QUESTION,
        "Delete the fix-promo worktree?",
        Some("Its folder goes for good. The branch stays.".into()),
        x("delete"),
        None,
        dialog::actions(
            None,
            None,
            vec![
                dialog::action("d-keep", Button::Secondary("Keep it".into()), &[], State::Rest).into_any_element(),
                dialog::action("d-delete", Button::DangerPrimary("Delete worktree".into()), &["⌘", "↵"], State::Rest)
                    .into_any_element(),
            ],
        ),
    );
    let offers = [("Offer it", "O", true), ("Take it", "T", false)]
        .map(|(label, key, on)| dialog::segment(id(format!("f-{label}")), label, Some(key), on, State::Rest));
    let form_body = div()
        .child(dialog::summary("Waits for any Meetings window, the largest, and offers it."))
        .child(dialog::row("When it opens", dialog::segments(offers, false)))
        .child(dialog::consequence("Shows it here with Put it here; nothing moves until you press it."));
    let form = dialog::frame(
        dialog::FORM,
        "Keep this pane for Meetings",
        Some("The pane stays when the window goes, and waits for the next one.".into()),
        x("form"),
        Some(form_body),
        dialog::actions(
            Some(dialog::action("f-clear", Button::Danger("Clear slot".into()), &[], State::Rest).into_any_element()),
            Some("1 of 2 windows match".into()),
            vec![dialog::action("f-keep", Button::Primary("Keep slot".into()), &["↵"], State::Rest).into_any_element()],
        ),
    );
    let left = div().flex().flex_col().gap(px(theme::SPACE_3)).child(quit).child(delete).child(empties());
    (left, div().child(form))
}

/// Which page `ui_gallery` shows: each fits CI's 1024×674 window.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Page {
    #[default]
    Components,
    Dialogs,
    Examples,
}

/// The gallery, over the whole window.
pub(crate) fn view(page: Page) -> Div {
    let (left, right) = match page {
        Page::Components => (components_left(), components_right()),
        Page::Dialogs => (div().w(px(560.)).flex_none().child(dialog_buttons()), dialog_controls()),
        Page::Examples => dialog_examples(),
    };
    div()
        .absolute()
        // Takes the pointer: nothing under it is hovered or clicked.
        .occlude()
        .inset_0()
        .bg(rgb(theme::BACKGROUND))
        .text_color(rgb(theme::TEXT))
        .p(px(theme::SPACE_3))
        // Clear of the window's buttons.
        .pt(px(crate::TOP_BAR))
        .flex()
        .gap(px(24.))
        .child(left)
        .child(right)
}

fn components_left() -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SPACE_3))
        .child(buttons())
        .child(pills())
        .child(chips())
        .child(depth())
        .child(tips())
        .child(filter_rows())
}

fn components_right() -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SPACE_3))
        .child(rows())
        .child(header())
        .child(rails())
        .child(dividers())
        .child(notices())
        .child(shimmers())
}
