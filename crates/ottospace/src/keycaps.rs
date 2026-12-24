//! Key caps: a key from the keymap as one small box per key, and what to do in an empty place
//! listed with them. One list on the home screen, in an empty tab and in an empty pane; which
//! rows each shows is the core's (`ottospace_core::empty`).

use gpui::{Context, Div, Keymap, Keystroke, Modifiers, SharedString, Stateful, Window, div, prelude::*, px};
use ottospace_core::ax::Shortcut;
use ottospace_core::commands::Command;
use ottospace_core::empty::{self, Hint};
use ottospace_core::model::city::At;
use ottospace_core::{Action, Axis, Kind, PaneId, Picker, theme};

use crate::look::rgb;
use crate::{Workspace, commands, key_use, ui};

/// A key as caps, each with whether it is lit: ⌘E with ⌘ held is [("⌘", true), ("E", false)].
/// A modifier's cap is lit while it is held and the keys held are all the chord's; `fired`
/// (the whole chord was pressed) lights every cap.
fn caps(stroke: &Keystroke, held: Modifiers, fired: bool) -> Vec<(String, bool)> {
    let (signs, key) = commands::key_parts(stroke);
    let on = |m: Modifiers| [(m.platform, '⌘'), (m.control, '⌃'), (m.alt, '⌥'), (m.shift, '⇧')];
    let within = on(held).iter().zip(on(stroke.modifiers)).all(|(held, chord)| !held.0 || chord.0);
    let lit = |sign: char| fired || (within && on(held).contains(&(true, sign)));
    signs.chars().map(|sign| (sign.to_string(), lit(sign))).chain([(key, fired)]).collect()
}

/// A key's caps in a row, e.g. [⌘] [E]. `held`: the modifiers down now.
pub fn key_caps(stroke: &Keystroke, held: Modifiers, fired: bool) -> Div {
    div().flex().gap_1().children(
        caps(stroke, held, fired).into_iter().map(|(text, lit)| ui::pill(text, ui::Pill::Key { lit, small: false })),
    )
}

/// A command's first key in the keymap.
pub(crate) fn stroke(keymap: &Keymap, command: Command) -> Option<Keystroke> {
    key_use::first_stroke(keymap, commands::action(command).as_ref())
}

/// The modifiers whose caps are lit: those down, in the active window only (⌘ let go in another
/// app is never heard of). A test run's window is never active.
pub fn held(window: &Window) -> Modifiers {
    let listens = window.is_window_active() || std::env::var_os("OTTOSPACE_E2E").is_some();
    if listens { window.modifiers() } else { Modifiers::default() }
}

impl Workspace {
    /// A modifier changed: the list is drawn again only if it is on show and its lit caps differ
    /// from those drawn. ⇧ while typing beside an empty tab draws nothing.
    pub(crate) fn modifiers_changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        // Only while an empty place is on show.
        let places = self.model.empty_places();
        if places.is_empty() {
            return;
        }
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        // ⌘O's caps only where its row is drawn (a checkout).
        let explorer = places.into_iter().any(|at| self.model.empty_folder(at).is_some());
        let shown = empty::ALL.iter().filter(|hint| explorer || **hint != Hint::Explorer);
        // ⌘⇧R's caps where its conversation is offered (`reopens_conversation`).
        let talk = self.model.reopens_conversation(empty::Surface::Tab).then_some(&Hint::Conversation);
        let shown = shown.chain(talk);
        let strokes: Vec<_> = shown.map(|hint| stroke(&keymap, hint.command())).collect();
        let lit =
            |held: Modifiers| -> Vec<_> { strokes.iter().map(|s| s.as_ref().map(|s| caps(s, held, false))).collect() };
        if lit(held(window)) != lit(self.caps_drawn.get()) {
            cx.notify();
        }
    }

    /// What to do in an empty place, a row each: its key's caps, then what it does. A click does
    /// what the key does. `hints`: the rows, in order; `prefix`: their controls' (`home:open_app`);
    /// `pane`: the empty pane it is in, if one. `held`: the modifiers down now, whose caps are lit.
    pub(crate) fn hint_list(
        &self,
        hints: &[Hint],
        prefix: &str,
        pane: Option<PaneId>,
        held: Modifiers,
        cx: &mut Context<Self>,
    ) -> Div {
        self.caps_drawn.set(held);
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        // This row's picker open is its chord, pressed: its caps stay lit, in the pane it fills
        // only. A terminal fills the tab at once, so its row has nothing to show.
        let picking = matches!(self.model.picker, Some(Picker { axis: Axis::Right, new_tab: false, .. }))
            && pane.is_none_or(|pane| self.model.focused == Some(pane));
        let row = |hint: Hint| -> Stateful<Div> {
            let stroke = stroke(&keymap, hint.command());
            // Its caps say its key: sneak mode gives it no letters. Not the explorer row of an empty
            // pane not focused: its click opens there, ⌘O beside the focused one.
            let elsewhere = hint == Hint::Explorer && pane.is_some_and(|pane| self.model.focused != Some(pane));
            let drawn = stroke.as_ref().filter(|_| !elsewhere).map(|_| Shortcut::Drawn);
            let fired = hint == Hint::OpenApp && picking;
            // Room for three caps (⌘⇧R), also with no key, so the labels line up.
            let keys = div().min_w(px(76.)).children(stroke.map(|stroke| key_caps(&stroke, held, fired)));
            let row = div()
                .id(SharedString::from(format!("{prefix}:{}", hint.id())))
                .relative()
                .px_2()
                .py_1()
                .flex()
                .items_center()
                .gap_3()
                .rounded_md()
                .text_sm()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .child(keys)
                .child(hint.label())
                .child(self.controls.mark_key(format!("{prefix}:{}", hint.id()), drawn));
            match hint {
                Hint::OpenApp => {
                    row.on_click(cx.listener(|this, _, window, cx| this.open_picker(Axis::Right, false, window, cx)))
                }
                Hint::Terminal => row.on_click(cx.listener(|this, _, window, cx| {
                    let split = Action::Split { axis: Axis::Right, kind: Kind::Terminal };
                    this.dispatch(split, this.input, window, cx);
                })),
                Hint::Web => row.on_click(cx.listener(|this, _, window, cx| {
                    this.dispatch(Action::WebNew { axis: Axis::Right }, this.input, window, cx);
                })),
                // ⌘O's explorer: in the empty pane it is in, else beside the focused one.
                Hint::Explorer => row.on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(pane) = pane {
                        this.dispatch(Action::Focus { pane }, this.input, window, cx);
                    }
                    // The checkout of the place drawn: a pane-less row is the main window's tab's.
                    let main = this.model.tabs.get(this.model.active).map(|tab| At::Tab(tab.id));
                    let at = pane.map(At::Pane).or(main);
                    let root = at.and_then(|at| this.model.empty_folder(at)).map(String::from);
                    let open = Action::ExplorerOpen { root, axis: Axis::Right };
                    this.dispatch(open, this.input, window, cx);
                })),
                // ⌘N's box: in a workspace ↵ starts the task there, on Home in a space of its own.
                Hint::NewTask => row.on_click(cx.listener(|this, _, window, cx| this.new_task(window, cx))),
                Hint::Conversation => row.on_click(cx.listener(|this, _, window, cx| {
                    this.dispatch(Action::TalkToggle, this.input, window, cx);
                })),
            }
        };
        div().flex().flex_col().gap_1().children(hints.iter().map(|hint| row(*hint)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(keys: &str, held: &str) -> Vec<(String, bool)> {
        let held = Keystroke::parse(&format!("{held}x")).unwrap().modifiers;
        caps(&Keystroke::parse(keys).unwrap(), held, false)
    }

    #[test]
    fn a_key_is_a_cap_each_and_a_held_modifier_of_the_chord_is_lit() {
        let cap = |text: &str, lit: bool| (text.to_string(), lit);
        assert_eq!(lit("cmd-e", ""), [cap("⌘", false), cap("E", false)]);
        assert_eq!(lit("cmd-e", "cmd-"), [cap("⌘", true), cap("E", false)]);
        assert_eq!(lit("cmd-shift-e", "cmd-"), [cap("⌘", true), cap("⇧", false), cap("E", false)]);
        // ⌘⇧ starts no ⌘E, and ⌥ no chord here.
        assert_eq!(lit("cmd-e", "cmd-shift-"), [cap("⌘", false), cap("E", false)]);
        assert_eq!(lit("cmd-e", "alt-"), [cap("⌘", false), cap("E", false)]);
        // The whole chord, pressed: every cap.
        let fired = caps(&Keystroke::parse("cmd-e").unwrap(), Modifiers::default(), true);
        assert_eq!(fired, [cap("⌘", true), cap("E", true)]);
    }
}
