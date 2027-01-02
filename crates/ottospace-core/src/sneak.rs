//! Sneak mode: each control of ottospace's own UI gets a short label, and typing a label does what
//! a click on the control does. The shell says where the controls are; the rules are here.

use serde::Serialize;

use crate::ax::{self, Labelled, Source, Target};
use crate::sneak_apps::AppLabels;
use crate::sneak_place;

/// What a key does in sneak mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SneakKey {
    /// A letter: of a label, or of none, which leaves.
    Type(char),
    /// Take back the last letter.
    Back,
    Leave,
}

/// Sneak-mode keys: a letter narrows the labels, ⌫ takes one back, Esc leaves. Capitals count as
/// their letter. Any other key (a number, an arrow, ↵, a modifier alone) is `None`: it does nothing.
///
/// `key` is GPUI's `Keystroke::key`: on a layout with no Latin letters (Russian, Thai) that is the
/// letter the key has under ⌘, so the labels can be typed there. A letter no label has (`ö`)
/// leaves the mode, as any other wrong letter does.
pub fn sneak_key(key: &str) -> Option<SneakKey> {
    let mut chars = key.chars();
    match (key, chars.next(), chars.next()) {
        ("escape", ..) => Some(SneakKey::Leave),
        ("backspace", ..) => Some(SneakKey::Back),
        (_, Some(c), None) if c.is_alphabetic() => Some(SneakKey::Type(c.to_ascii_lowercase())),
        _ => None,
    }
}

/// A control that ends something: a pane's or a tab's ×, or
/// the × of what the new-task box's line points at (a snapshot, an image, a pill, its folder).
/// Its label always has two letters, so one stray key cannot close a shell. `id` is the shell's name for
/// the control, e.g. `tab-close:2`.
pub fn destructive(id: &str) -> bool {
    id == "compose-folder-clear"
        || ["close:", "tab-close:", "pane-tab-close:", "snapshot:", "compose-image:", "pill:"]
            .iter()
            .any(|of| id.starts_with(of))
}

/// A button that gives or refuses a permission: an app's (`applets::grants`), a site's (`local_access`), an agent's
/// request in a conversation, a language server's start, a machine's Pair, a program's copy. It has no label, so no
/// letters answer, whoever typed them: its click does, and, but for the first two, the key it shows (`a`, `d`, ↵, ⌘↵
/// for Pair, ⌥⌘C and ⌥⇧⌘C for a program's copy).
pub fn permission(id: &str) -> bool {
    ["talk:chat-allow", "talk:chat-deny", "talk:chat-deny-send", "language:on", "machines:pair"].contains(&id)
        || ["copy:", "copy-always:"].iter().any(|of| id.starts_with(of))
        || ["applet-", "local-"]
            .iter()
            .filter_map(|card| id.strip_prefix(card))
            .any(|button| ["allow:", "block:", "later:", "switch:"].iter().any(|of| button.starts_with(of)))
}

/// Why a client's sneak mode does not start over the new-task box: the user's letters are typing
/// its line, and the next one would press a label (Start) instead.
pub const BOX_USERS: &str = "only the user starts sneak mode over the new-task box: their keys type its line";

/// A control of the new-task box a label can press while its line has the keyboard: the rest of
/// the window is under or behind it. e.g. `picker:>` (where it goes). Or its
/// notice's Reload or Relaunch, while nothing draws it.
pub fn in_compose(id: &str) -> bool {
    // A tag's cap with one mark types it (`#`); `p1` only says what a priority looks like.
    let cap = id.strip_prefix("compose:tag:").is_some_and(|key| key.chars().count() == 1);
    let fixed = [
        "compose-attach",
        "compose-comment",
        "compose-sheet",
        "compose-start",
        "compose-there",
        "compose-now",
        "compose-switch",
        "compose-folder-clear",
        "page-reload:box",
        "chromium-relaunch",
    ];
    cap || fixed.contains(&id)
        || ["picker:", "snapshot:", "compose-image:", "pill:"].iter().any(|of| id.starts_with(of))
}

fn own_id(target: &Target) -> Option<&str> {
    match &target.source {
        Source::Own { id } => Some(id),
        Source::App { .. } => None,
    }
}

/// Labels in reading order (the side rail's display last), none a prefix of another. As many one-letter labels as can be, home
/// row first, and never on a destructive control; the letters left over start the two-letter ones.
/// e.g. a tab, its × and a pane: `a`, `da`, `s`. `spare`: labels left unused, as for that many
/// more controls, so an app's elements can be labelled later without changing these.
/// A control with a key of its own gets no letters (label `""`, after the rest): its pill says its
/// key, or none is drawn if it draws the key already.
fn assign(targets: Vec<Target>, spare: usize) -> Vec<Labelled> {
    let (keyed, targets): (Vec<Target>, Vec<Target>) = targets.into_iter().partition(|t| t.key.is_some());
    let keyed = keyed.into_iter().map(|target| Labelled { label: String::new(), target, pill: None });
    let mut labelled = lettered(targets, spare);
    labelled.extend(keyed);
    labelled
}

fn lettered(mut targets: Vec<Target>, spare: usize) -> Vec<Labelled> {
    ax::reading_order(&mut targets);
    // The window's first: a second display takes none of their short labels.
    targets.sort_by_key(|target| target.beside);
    let letters: Vec<char> = ax::ALPHABET.chars().collect();
    let safe = |target: &Target| !own_id(target).is_some_and(destructive);
    let plain = targets.iter().filter(|t| safe(t)).count() + spare;
    let (all, most) = (targets.len() + spare, letters.len());
    // `short` one-letter labels leave `most - short` letters to start the two-letter ones.
    let fits = |short: &usize| (most - short) * most >= all - short;
    let short = match plain == all && all <= most {
        true => Some(all),
        false => (0..most.min(plain + 1)).rev().find(fits),
    };
    // More controls than two letters can name (hundreds): three letters, and none has one.
    let Some(short) = short else {
        let labels = ax::labels(all, ax::ALPHABET);
        return targets.into_iter().zip(labels).map(|(target, label)| Labelled { label, target, pill: None }).collect();
    };
    let mut one = letters[..short].iter().map(char::to_string);
    let mut two = letters[short..].iter().flat_map(|a| letters.iter().map(move |b| format!("{a}{b}")));
    let label = |target: Target| {
        let short = safe(&target).then(|| one.next()).flatten();
        Some(Labelled { label: short.or_else(|| two.next())?, target, pill: None })
    };
    targets.into_iter().filter_map(label).collect()
}

/// What a typed letter did.
#[derive(Clone, Debug, PartialEq)]
pub enum Typed {
    /// Some labels go on with it: they stay, the others go.
    Narrowed,
    /// The letters now spell this control's label.
    Chosen(String),
    /// The letters now spell the label of a hosted app's element.
    App(Target),
    /// No label goes on with it.
    NoLabel,
}

/// The labels on show, and the letters typed so far.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Sneak {
    /// Every label, in reading order. `typed` narrows which are on show (`visible`).
    pub targets: Vec<Labelled>,
    pub typed: String,
    /// Starting the mode hid the accessibility overlay: its chips use the same letters.
    #[serde(skip)]
    pub hid_overlay: bool,
    /// Another than the user started it, or typed in it: a letter of theirs ends no label then.
    #[serde(skip)]
    pub others: bool,
    /// The app pane whose elements carry labels too, once its tree was read (`sneak_apps`).
    pub app: Option<AppLabels>,
}

impl Sneak {
    /// Labels for ottospace's own controls. A hosted app's elements get theirs when its tree is
    /// read (`read_app`). `None`: there is nothing to label.
    pub fn new(targets: Vec<Target>) -> Option<Self> {
        Self::leaving_room(targets, false)
    }

    /// As `new`; with `room`, a label is left free so an app pane's elements get labels later
    /// and these keep theirs.
    pub fn leaving_room(targets: Vec<Target>, room: bool) -> Option<Self> {
        let own = targets.into_iter().filter(|t| own_id(t).is_some_and(|id| !permission(id))).collect();
        let mut targets = assign(own, room.into());
        sneak_place::place(&mut targets);
        // Keys alone: nothing to type.
        targets.iter().any(|t| !t.label.is_empty()).then(|| Self {
            targets,
            typed: String::new(),
            hid_overlay: false,
            others: false,
            app: None,
        })
    }

    /// The labels still in play: those that start with what was typed. A key's pill shows until
    /// a letter is typed.
    pub fn visible(&self) -> impl Iterator<Item = &Labelled> {
        self.targets.iter().filter(|t| t.label.starts_with(&self.typed))
    }

    /// Whether a label is left to type: not only keys.
    pub fn has_letters(&self) -> bool {
        self.targets.iter().any(|t| !t.label.is_empty())
    }

    /// Whether a frame that drew `drawn` moved or dropped a labelled control.
    pub fn is_stale(&self, drawn: &[Target]) -> bool {
        self.targets.iter().any(|t| own_id(&t.target).is_some() && !drawn.contains(&t.target))
    }

    /// A new frame was drawn. A control still drawn keeps its letters, at its new place; one no
    /// longer drawn loses its label, so its letters cannot reach what took its place; a new
    /// control gets none until the mode starts again. An app's labels follow its reads instead.
    pub fn redraw(&mut self, drawn: &[Target]) {
        // A control that gained a key loses its letters (a tab moved into the first nine); one that
        // lost its key goes: letters are given only as the mode starts.
        self.targets.retain_mut(|t| match drawn.iter().find(|d| d.source == t.target.source) {
            _ if own_id(&t.target).is_none() => true,
            Some(now) if now.key.is_some() || t.target.key.is_none() => {
                if now.key.is_some() {
                    t.label.clear();
                }
                t.target = now.clone();
                true
            }
            _ => false,
        });
        sneak_place::place(&mut self.targets);
    }

    /// One more letter. Labels are prefix-free, so a spelled label is chosen with no wait and no ↵.
    pub fn type_letter(&mut self, letter: char) -> Typed {
        let typed = format!("{}{letter}", self.typed);
        if !self.targets.iter().any(|t| t.label.starts_with(&typed)) {
            return Typed::NoLabel;
        }
        self.typed = typed;
        match self.targets.iter().find(|t| t.label == self.typed).map(|t| &t.target) {
            Some(target) => own_id(target).map_or_else(|| Typed::App(target.clone()), |id| Typed::Chosen(id.into())),
            None => Typed::Narrowed,
        }
    }

    pub fn backspace(&mut self) {
        self.typed.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ax::{Frame, Shortcut};

    fn own(id: &str, x: f64, y: f64) -> Target {
        Target {
            beside: false,
            frame: Frame { x, y, w: 20., h: 20. },
            source: Source::Own { id: id.into() },
            clip: None,
            key: None,
        }
    }

    /// `n` controls in a row, left to right: `c0`, `c1`, ...
    fn row(n: usize) -> Vec<Target> {
        (0..n).map(|i| own(&format!("c{i}"), i as f64 * 30., 0.)).collect()
    }

    fn label_of<'a>(sneak: &'a Sneak, id: &str) -> &'a str {
        let own = Source::Own { id: id.into() };
        &sneak.targets.iter().find(|t| t.target.source == own).expect("a label").label
    }

    fn assert_prefix_free(sneak: &Sneak) {
        let labels: Vec<&str> = sneak.targets.iter().map(|t| t.label.as_str()).collect();
        for (i, a) in labels.iter().enumerate() {
            assert!(labels.iter().enumerate().all(|(j, b)| i == j || !b.starts_with(a)), "{a} is a prefix");
        }
    }

    #[test]
    fn labels_go_out_in_reading_order_from_the_home_row() {
        let sneak = Sneak::new(vec![own("low", 0., 50.), own("right", 40., 0.), own("left", 0., 0.)]).unwrap();
        assert_eq!((label_of(&sneak, "left"), label_of(&sneak, "right"), label_of(&sneak, "low")), ("a", "s", "d"));
        assert!(Sneak::new(Vec::new()).is_none(), "nothing to label");
    }

    /// The side rail's display: after the window's, however high its controls are, and placed by itself.
    #[test]
    fn a_second_displays_controls_are_labelled_after_the_windows() {
        let there = |id: &str, x, y| Target { beside: true, ..own(id, x, y) };
        let mut targets = vec![there("side-rail:file-1", 0., 0.), own("pane:1", 40., 90.), own("tab:1", 0., 0.)];
        let sneak = Sneak::new(targets.clone()).unwrap();
        let labels = ["tab:1", "pane:1", "side-rail:file-1"].map(|id| label_of(&sneak, id));
        assert_eq!(labels, ["a", "s", "d"]);
        // At the same place on their displays: the same pill, neither out of the other's way.
        let pill = |id: &str| {
            let own = Source::Own { id: id.into() };
            sneak.targets.iter().find(|t| t.target.source == own).unwrap().pill
        };
        assert_eq!(pill("tab:1"), pill("side-rail:file-1"));
        // More than the letters: the window's keep the short ones.
        targets.extend((0..30).map(|i| there(&format!("side-rail:done-{i}"), 200., i as f64 * 30.)));
        let sneak = Sneak::new(targets).unwrap();
        assert_eq!([label_of(&sneak, "tab:1").len(), label_of(&sneak, "pane:1").len()], [1, 1]);
        assert_prefix_free(&sneak);
        assert!(sneak.targets.iter().all(|t| t.pill.is_some()));
    }

    #[test]
    fn a_hosted_apps_nodes_get_no_label() {
        let node = Target {
            beside: false,
            frame: Frame { x: 0., y: 0., w: 9., h: 9. },
            source: Source::App { pane: 1, path: vec![0], role: "AXButton".into(), at: Frame::default() },
            clip: None,
            key: None,
        };
        let sneak = Sneak::new(vec![node.clone(), own("rail:apps", 0., 40.)]).unwrap();
        assert_eq!(sneak.targets.len(), 1);
        assert_eq!(label_of(&sneak, "rail:apps"), "a");
        assert!(Sneak::new(vec![node]).is_none());
    }

    /// A control with a key of its own (the top row's ⌘⌃B) takes no letter: its pill says its key
    /// until a letter is typed; one that draws its key (Home's caps) has no pill.
    #[test]
    fn a_control_with_a_key_shows_its_key_not_letters() {
        let key = |id: &str, x: f64, key: Shortcut| Target { key: Some(key), ..own(id, x, 0.) };
        let bug = key("top:bug", 0., Shortcut::Key("⌘⌃B".into()));
        let caps = key("home:terminal", 30., Shortcut::Drawn);
        let mut sneak = Sneak::new(vec![bug.clone(), caps, own("rail:apps", 60., 0.)]).unwrap();
        assert_eq!((label_of(&sneak, "rail:apps"), label_of(&sneak, "top:bug")), ("a", ""));
        let drawn = sneak.targets.iter().find(|t| own_id(&t.target) == Some("home:terminal")).unwrap();
        assert_eq!((drawn.label.as_str(), drawn.pill), ("", None), "no pill on a control that draws its key");
        // In the state: no `key` and no `pill` for it; a key's pill says its text.
        let json = |t: &Labelled| serde_json::to_value(t).unwrap();
        assert!(json(drawn).get("key").is_none() && json(drawn).get("pill").is_none());
        let pill = sneak.targets.iter().find(|t| t.target == bug).unwrap();
        assert_eq!(json(pill)["key"], "⌘⌃B");
        assert_eq!(
            (pill.text(), pill.pill.map(|p| p.w)),
            ("⌘⌃B", Some(sneak_place::KEY_PAD + 3. * sneak_place::KEY_GLYPH))
        );
        assert_eq!(sneak.visible().filter(|t| t.pill.is_some()).count(), 2);
        assert_eq!(sneak.type_letter('x'), Typed::NoLabel, "a key is not typed as letters");
        assert_eq!(sneak.type_letter('a'), Typed::Chosen("rail:apps".into()));
        // Keys alone: nothing to type, no mode.
        assert!(Sneak::new(vec![bug]).is_none());
    }

    /// A control that gains a key mid-mode (a tab moved into the first nine) shows it, its letters
    /// gone; one that loses its key (a space selected) goes: no letters mid-mode.
    #[test]
    fn a_redraw_keeps_letters_and_keys_apart() {
        let key = |id: &str, k: &str| Target { key: Some(Shortcut::Key(k.into())), ..own(id, 0., 0.) };
        let start = vec![own("tab:10", 0., 0.), key("space:1", "⌘⌃2"), key("tab:2", "⌘2"), own("pane:1", 0., 50.)];
        let mut sneak = Sneak::new(start).unwrap();
        sneak.redraw(&[key("tab:10", "⌘9"), own("space:1", 0., 0.), key("tab:2", "⌘1"), own("pane:1", 0., 50.)]);
        let shown: Vec<_> = sneak.targets.iter().map(|t| (own_id(&t.target).unwrap(), t.text())).collect();
        assert_eq!(shown, [("tab:10", "⌘9"), ("pane:1", label_of(&sneak, "pane:1")), ("tab:2", "⌘1")]);
        assert!(label_of(&sneak, "tab:10").is_empty() && sneak.targets.iter().all(|t| t.pill.is_some()));
    }

    #[test]
    fn a_typed_letter_hides_the_keys() {
        let bug = Target { key: Some(Shortcut::Key("⌘⌃B".into())), ..own("top:bug", 0., 0.) };
        let mut sneak = Sneak::new([vec![bug], row(30)].concat()).unwrap();
        let first = label_of(&sneak, "c29").chars().next().unwrap();
        assert_eq!(sneak.type_letter(first), Typed::Narrowed);
        assert!(sneak.visible().all(|t| !t.label.is_empty()));
        sneak.backspace();
        assert!(sneak.visible().any(|t| t.label.is_empty()), "back to nothing typed: the key again");
    }

    #[test]
    fn one_letter_chooses_while_the_alphabet_is_enough() {
        let mut sneak = Sneak::new(row(ax::ALPHABET.len())).unwrap();
        assert!(sneak.targets.iter().all(|t| t.label.len() == 1));
        assert_eq!(sneak.type_letter('s'), Typed::Chosen("c1".into()));
    }

    #[test]
    fn more_targets_than_letters_get_prefix_free_labels_that_narrow_then_choose() {
        let mut sneak = Sneak::new(row(30)).unwrap();
        // All but one letter keep their one-letter labels: `p` alone starts the other twelve.
        let count = |len: usize| sneak.targets.iter().filter(|t| t.label.len() == len).count();
        assert_eq!((count(1), count(2)), (18, 12));
        assert_eq!((label_of(&sneak, "c0"), label_of(&sneak, "c17"), label_of(&sneak, "c18")), ("a", "o", "pa"));
        assert_prefix_free(&sneak);
        // The first letter of a two-letter label narrows; the second chooses.
        assert_eq!(sneak.type_letter('p'), Typed::Narrowed);
        assert_eq!((sneak.typed.as_str(), sneak.visible().count()), ("p", 12));
        assert_eq!(sneak.type_letter('s'), Typed::Chosen("c19".into()));
    }

    #[test]
    fn over_the_box_its_caps_and_its_xs_have_labels_and_each_x_two_letters() {
        let box_ids = [
            "compose:tag:#",
            "compose:tag:$",
            "pill:meeting",
            "compose-image:0",
            "compose-folder-clear",
            "compose-switch",
            "compose-there",
            "compose-now",
        ];
        assert!(box_ids.iter().all(|id| in_compose(id)));
        // `p1` is an example, not a control; a chat's image is no box's.
        assert!(!in_compose("compose:tag:p1") && !in_compose("talk-image:0") && !in_compose("compose-edge"));
        let xs = ["snapshot:0", "compose-image:0", "pill:meeting", "compose-folder-clear"];
        assert!(xs.iter().all(|id| destructive(id)) && !destructive("compose:tag:#"));
    }

    #[test]
    fn a_permission_cards_buttons_get_no_label() {
        let card = |of: &str| ["allow", "block", "later"].map(|button| format!("{of}-{button}:3"));
        let keyed = [
            "talk:chat-allow",
            "talk:chat-deny",
            "talk:chat-deny-send",
            "language:on",
            "machines:pair",
            "copy:3.1",
            "copy-always:3.1",
        ]
        .map(String::from);
        let ids: Vec<String> = [&card("applet")[..], &card("local"), &["applet-switch:3:0".into()], &keyed].concat();
        let drawn = |ids: &[String]| ids.iter().enumerate().map(|(n, id)| own(id, n as f64 * 30., 0.)).collect();
        let others = ["applet-menu:3", "close:3", "talk:chat-deny-note", "language:not", "copy-dismiss:3.1"];
        let all = [ids.clone(), others.map(String::from).to_vec()].concat();
        let mut sneak = Sneak::new(drawn(&all)).unwrap();
        let labelled = |sneak: &Sneak| -> Vec<String> {
            sneak.targets.iter().filter_map(|t| own_id(&t.target).map(String::from)).collect()
        };
        assert_eq!(labelled(&sneak), others);
        sneak.redraw(&drawn(&all));
        assert_eq!(labelled(&sneak), others, "nor in a later frame");
        assert!(Sneak::new(drawn(&ids)).is_none(), "nothing to type");
    }

    #[test]
    fn a_destructive_control_always_gets_two_letters() {
        // A tab bar and a pane, as drawn: the × of each among them.
        let ids = ["pane-tab:1", "pane-tab-close:1", "pane-tab:2", "pane-tab-close:2", "header:1", "close:1", "pane:1"];
        let targets = ids.iter().enumerate().map(|(i, id)| own(id, i as f64 * 30., 0.)).collect();
        let sneak = Sneak::new(targets).unwrap();
        let labels: Vec<&str> = ids.iter().map(|id| label_of(&sneak, id)).collect();
        assert_eq!(labels, ["a", "ga", "s", "gs", "d", "gd", "f"]);
        assert_prefix_free(&sneak);
        // Alone, too: one stray key never closes anything.
        let alone = Sneak::new(vec![own("close:1", 0., 0.)]).unwrap();
        assert_eq!(label_of(&alone, "close:1"), "aa");
        // And among more controls than letters.
        let mut many = row(40);
        many.push(own("pane-tab-close:9", 5., 0.));
        let many = Sneak::new(many).unwrap();
        assert_eq!(label_of(&many, "pane-tab-close:9").len(), 2);
        assert_prefix_free(&many);
        assert!(many.targets.iter().all(|t| t.label.len() <= 2));
        // Hundreds of controls: three letters, still none with one.
        let crowd = Sneak::new(row(400)).unwrap();
        assert_eq!(crowd.targets.len(), 400);
        assert!(crowd.targets.iter().all(|t| t.label.len() >= 2));
        assert_prefix_free(&crowd);
    }

    #[test]
    fn a_letter_no_label_goes_on_with_is_no_label() {
        let mut sneak = Sneak::new(row(3)).unwrap();
        assert_eq!((sneak.type_letter('z'), sneak.typed.as_str()), (Typed::NoLabel, ""));
        // Also after a first letter: `pa` is a label of 30, `pz` is not.
        let mut sneak = Sneak::new(row(30)).unwrap();
        sneak.type_letter('p');
        assert_eq!((sneak.type_letter('z'), sneak.typed.as_str()), (Typed::NoLabel, "p"));
    }

    #[test]
    fn a_new_frame_moves_a_label_with_its_control_and_drops_the_label_of_one_not_drawn() {
        let mut sneak = Sneak::new(row(3)).unwrap();
        assert!(!sneak.is_stale(&row(3)));
        // c1 is gone, c2 slid into its place, and c9 is new.
        let drawn = vec![own("c0", 0., 0.), own("c2", 30., 0.), own("c9", 60., 0.)];
        assert!(sneak.is_stale(&drawn));
        sneak.redraw(&drawn);
        let labels: Vec<(&str, f64)> = sneak.targets.iter().map(|t| (t.label.as_str(), t.target.frame.x)).collect();
        assert_eq!(labels, [("a", 0.), ("d", 30.)], "c2 keeps `d`; `s` names nothing; c9 has no label");
        assert!(!sneak.is_stale(&drawn), "a new control alone is no reason to draw again");
        assert_eq!(sneak.type_letter('s'), Typed::NoLabel);
        assert_eq!(sneak.type_letter('d'), Typed::Chosen("c2".into()));
    }

    #[test]
    fn backspace_shows_every_label_again() {
        let mut sneak = Sneak::new(row(30)).unwrap();
        sneak.type_letter('p');
        sneak.backspace();
        assert_eq!((sneak.typed.as_str(), sneak.visible().count()), ("", 30));
        sneak.backspace(); // nothing typed: nothing to take back
        assert_eq!(sneak.typed, "");
    }

    #[test]
    fn keys_are_letters_backspace_and_escape() {
        assert_eq!(sneak_key("a"), Some(SneakKey::Type('a')));
        assert_eq!(sneak_key("A"), Some(SneakKey::Type('a')));
        assert_eq!(sneak_key("backspace"), Some(SneakKey::Back));
        assert_eq!(sneak_key("escape"), Some(SneakKey::Leave));
        // A letter no label has is still a letter: it leaves the mode, it does not trap.
        assert_eq!((sneak_key("ö"), sneak_key("ф")), (Some(SneakKey::Type('ö')), Some(SneakKey::Type('ф'))));
        // Not letters: they do nothing.
        for key in ["1", "enter", "f1", "", "left", "tab", "space", ";", "shift"] {
            assert_eq!(sneak_key(key), None, "{key}");
        }
    }
}
