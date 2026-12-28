//! Window layouts (`window_layouts`): where an app's windows go on the side rail's display, learned from how the user
//! left them. An app has one for each set of windows saved. A click uses the one nearest the windows open now, and
//! puts each there once; no window is held. Design: `docs/ai/side-rail/layouts.md`.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ax::Frame;
use crate::rules::Rule;
use crate::slot::{Look, Seen, Slot};

/// The most layouts of an app, the oldest going first; and the most windows of one.
const LAYOUTS: usize = 8;
pub const WINDOWS: usize = 8;

/// A window of a layout: what tells it from the app's others, and its place.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Spot {
    /// The app's own name for it (`zm.meeting.window.main`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Its title, if it has no `id`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Its subrole: a dialog never stands in for a window.
    pub kind: String,
    /// Left, top, width and height, as shares of the display.
    pub at: [f64; 4],
}

/// The windows saved together, in the order they opened.
pub type Layout = Vec<Spot>;

/// Each app's, by bundle id, else name; the last saved first.
pub type Layouts = BTreeMap<String, Vec<Layout>>;

/// The settings' layouts. What is wrong in them is said without their words: the message is in the state.
pub(crate) fn from_settings<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<Layouts>, D::Error> {
    let value = Option::<BTreeMap<String, serde_json::Value>>::deserialize(from);
    let wrong = || serde::de::Error::custom("each app has a list of layouts, each a list of windows");
    let Some(mut apps) = value.map_err(|_| wrong())? else { return Ok(None) };
    // As written until 2026-12-28, `{ "rank": [..], "big": 0.66 }`: it names no window. Passed over.
    apps.retain(|_, layouts| !layouts.as_object().is_some_and(|old| old.keys().all(|k| k == "rank" || k == "big")));
    let read = |(app, layouts)| Ok((app, serde_json::from_value(layouts).map_err(|_| wrong())?));
    apps.into_iter().map(read).collect::<Result<_, _>>().map(Some)
}

/// The settings' layouts, those whose every place is on the display.
pub(crate) fn read(layouts: Option<&Layouts>) -> Layouts {
    let on = |spot: &Spot| {
        let [x, y, w, h] = spot.at;
        x >= 0. && y >= 0. && w > 0. && h > 0. && x + w <= 1.001 && y + h <= 1.001
    };
    let sound = |l: &&Layout| (1..=WINDOWS).contains(&l.len()) && l.iter().all(on);
    let of = |all: &Vec<Layout>| all.iter().filter(sound).take(LAYOUTS).cloned().collect::<Vec<_>>();
    let apps = layouts.into_iter().flatten().map(|(app, all)| (app.clone(), of(all)));
    apps.filter(|(_, all)| !all.is_empty()).collect()
}

/// The windows of `look` a layout may move, each once: those a slot of any window may hold.
pub(crate) fn windows<'a>(look: &'a Look, rules: &[Rule]) -> Vec<&'a Seen> {
    let mut seen = std::collections::BTreeSet::new();
    look.candidates(&Slot::default(), rules, |_| false).into_iter().filter(|s| seen.insert(s.window)).collect()
}

/// A window and where it goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub window: u32,
    pub title: String,
    pub kind: String,
    /// Where it is, and where it goes.
    pub from: Frame,
    pub to: Frame,
}

/// What a click on the app's icon does, as its panel shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The largest first.
    pub places: Vec<Place>,
    /// The titles of the windows it leaves alone.
    pub left: Vec<String>,
    /// The saved layout it goes by, of the app's; none: the front window fills the display.
    pub saved: Option<usize>,
    /// The display's area the places are on.
    pub area: Frame,
}

/// What a window is known by: its id, else its title but for its digits (`Participants (4)`).
fn name(id: &str, title: &str) -> (bool, String) {
    if id.is_empty() { (false, title.replace(|c: char| c.is_ascii_digit(), "")) } else { (true, id.to_string()) }
}

fn spot_name(spot: &Spot) -> (bool, String) {
    name(&spot.id, &spot.title)
}

fn seen_name(seen: &Seen) -> (bool, String) {
    name(seen.identifier.as_deref().unwrap_or_default(), &seen.title)
}

/// The window each spot of `layout` gets, and how many by name. The rest go in the order they opened, a window id
/// growing as they do: a Slack window's title is what it shows.
fn cast<'a>(layout: &Layout, windows: &[&'a Seen]) -> (Vec<Option<&'a Seen>>, usize) {
    let mut left = windows.to_vec();
    left.sort_by_key(|s| s.window);
    let mut take = |is: &dyn Fn(&Seen) -> bool| left.iter().position(|s| is(s)).map(|at| left.remove(at));
    let mut cast: Vec<_> = layout.iter().map(|spot| take(&|s| seen_name(s) == spot_name(spot))).collect();
    let named = cast.iter().flatten().count();
    for (spot, window) in layout.iter().zip(&mut cast).filter(|(_, window)| window.is_none()) {
        *window = take(&|s| s.subrole == spot.kind);
    }
    (cast, named)
}

/// Which of `layouts` is nearest these windows: the most known by name, then the fewest places left empty, then
/// the fewest windows left out, then the last saved. One window alone goes only by a layout of one: it does not sit
/// in a corner.
fn nearest(layouts: &[Layout], windows: &[&Seen]) -> Option<usize> {
    let fits = |layout: &Layout| {
        let (cast, named) = cast(layout, windows);
        let held = cast.iter().flatten().count();
        let score = (named, Reverse(layout.len() - held), Reverse(windows.len() - held));
        (held > 0 && (windows.len() > 1 || layout.len() == 1)).then_some(score)
    };
    let scores = layouts.iter().enumerate().filter_map(|(at, layout)| Some((fits(layout)?, Reverse(at))));
    scores.max().map(|(_, Reverse(at))| at)
}

/// Where `windows`, front first, go on `area`.
pub(crate) fn plan(layouts: &[Layout], windows: &[&Seen], area: Frame) -> Plan {
    let saved = nearest(layouts, windows);
    let mut found: Vec<(&Seen, Frame)> = match saved {
        Some(at) => {
            let spots = layouts[at].iter().zip(cast(&layouts[at], windows).0);
            spots.filter_map(|(spot, window)| Some((window?, place(spot.at, area)))).collect()
        }
        None => windows.iter().find(|s| s.subrole == "AXStandardWindow").map(|s| (*s, area)).into_iter().collect(),
    };
    found.sort_by(|(_, a), (_, b)| (b.w * b.h).total_cmp(&(a.w * a.h)));
    let alone = windows.iter().filter(|s| !found.iter().any(|(f, _)| f.window == s.window));
    let left = alone.map(|s| s.title.clone()).collect();
    let places = found.into_iter().map(|(seen, to)| Place {
        window: seen.window,
        title: seen.title.clone(),
        kind: seen.subrole.clone(),
        from: seen.frame,
        to,
    });
    Plan { places: places.collect(), left, saved, area }
}

/// A place's shares on `area`. The edges rounded, not the sizes: neighbours meet.
fn place([x, y, w, h]: [f64; 4], area: Frame) -> Frame {
    let (across, down) =
        (|share: f64| (area.x + share * area.w).round(), |share: f64| (area.y + share * area.h).round());
    Frame::new(across(x), down(y), across(x + w) - across(x), down(y + h) - down(y))
}

/// `layouts` with these windows as they lie on `area`, in place of the one of the same windows.
pub(crate) fn keep(layouts: &[Layout], windows: &[&Seen], area: Frame) -> Vec<Layout> {
    let mut windows = windows[..windows.len().min(WINDOWS)].to_vec();
    windows.sort_by_key(|s| s.window);
    let spot = |s: &&Seen| {
        let id = s.identifier.clone().unwrap_or_default();
        let round = |share: f64| (share * 10_000.).round() / 10_000.;
        let at = s.frame.clip(&area).share(area).map(|share| round(f64::from(share)));
        Spot { title: if id.is_empty() { s.title.clone() } else { String::new() }, id, kind: s.subrole.clone(), at }
    };
    let new: Layout = windows.iter().map(spot).collect();
    let names = |layout: &Layout| {
        let mut names: Vec<_> = layout.iter().map(spot_name).collect();
        names.sort();
        names
    };
    let others = layouts.iter().filter(|old| names(old) != names(&new)).cloned();
    [new.clone()].into_iter().chain(others).take(LAYOUTS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Frame = Frame { x: 1000., y: 30., w: 1000., h: 800. };
    const MAIN: &str = "zm.meeting.window.main";
    const BIG: [f64; 4] = [1000., 30., 660., 800.];
    const TOP: [f64; 4] = [1660., 30., 340., 400.];
    const LOW: [f64; 4] = [1660., 430., 340., 400.];
    const SIDE: [f64; 4] = [1700., 30., 300., 800.];

    /// Windows in front first, as a look finds them: each its id, identifier, title and frame.
    fn seen(windows: &[(u32, &str, &str, [f64; 4])]) -> Vec<Seen> {
        let one = |(window, id, title, [x, y, w, h]): &(u32, &str, &str, [f64; 4])| Seen {
            pid: 1,
            window: *window,
            title: title.to_string(),
            identifier: Some(id.to_string()).filter(|id| !id.is_empty()),
            subrole: "AXStandardWindow".into(),
            frame: Frame::new(*x, *y, *w, *h),
            sheet: false,
        };
        windows.iter().map(one).collect()
    }

    fn save(layouts: &[Layout], windows: &[Seen]) -> Vec<Layout> {
        keep(layouts, &windows.iter().collect::<Vec<_>>(), AREA)
    }

    fn of(layouts: &[Layout], windows: &[Seen]) -> Plan {
        plan(layouts, &windows.iter().collect::<Vec<_>>(), AREA)
    }

    /// Each window and where it goes, the largest first.
    fn goes(plan: &Plan) -> Vec<(u32, [f64; 4])> {
        plan.places.iter().map(|p| (p.window, [p.to.x, p.to.y, p.to.w, p.to.h])).collect()
    }

    /// Zoom's two: with the chat (in its home window), and without.
    fn zoom() -> Vec<Layout> {
        let with = save(
            &[],
            &seen(&[(2, MAIN, "Zoom Meeting", TOP), (3, "", "Zoom Meeting", BIG), (1, "", "Zoom Workplace", LOW)]),
        );
        let two = [1000., 30., 700., 800.];
        save(&with, &seen(&[(2, MAIN, "Zoom Meeting", SIDE), (3, "", "Zoom Meeting", two)]))
    }

    #[test]
    fn each_set_of_windows_has_a_layout_of_its_own() {
        let saved = zoom();
        assert_eq!(saved.len(), 2);
        // The next meeting: other windows, in another order, somewhere else.
        let at = [0., 0., 500., 500.];
        let (share, meeting, chat) =
            ((13, "", "Zoom Meeting", at), (12, MAIN, "Weekly sync", at), (1, "", "Zoom Workplace", at));
        let three = of(&saved, &seen(&[chat, meeting, share]));
        assert_eq!((goes(&three), three.left.len()), (vec![(13, BIG), (1, LOW), (12, TOP)], 0));
        let two = of(&saved, &seen(&[meeting, share]));
        assert_eq!(goes(&two), [(13, [1000., 30., 700., 800.]), (12, SIDE)]);
        // One saved again takes its old one's place; the other stays.
        let again = save(&saved, &seen(&[(12, MAIN, "Weekly sync", BIG), (13, "", "Zoom Meeting", SIDE)]));
        assert_eq!((again.len(), goes(&of(&again, &seen(&[meeting, share])))), (2, vec![(12, BIG), (13, SIDE)]));
        assert_eq!(goes(&of(&again, &seen(&[chat, meeting, share]))), goes(&three));
    }

    #[test]
    fn a_set_not_saved_goes_by_the_nearest_and_one_window_fills_the_display() {
        let saved = zoom();
        let at = [0., 0., 500., 500.];
        let (meeting, chat) = ((12, MAIN, "Weekly sync", at), (1, "", "Zoom Workplace", at));
        assert_eq!(goes(&of(&saved, &seen(&[chat, meeting]))), [(1, LOW), (12, TOP)]);
        let more = of(&saved, &seen(&[(13, "", "Zoom Meeting", at), chat, meeting, (20, "", "Settings", at)]));
        assert_eq!((more.places.len(), more.left), (3, vec!["Settings".to_string()]));
        let home = of(&saved, &seen(&[chat]));
        assert_eq!((goes(&home), home.saved), (vec![(1, [1000., 30., 1000., 800.])], None));
        // Nothing saved: the front one, the rest left alone.
        let none = of(&[], &seen(&[chat, meeting]));
        assert_eq!((goes(&none), none.left), (vec![(1, [1000., 30., 1000., 800.])], vec!["Weekly sync".to_string()]));
        assert_eq!(goes(&of(&saved, &[])), []);
    }

    #[test]
    fn a_window_whose_title_changed_is_known_by_the_order_it_opened() {
        let slack = save(&[], &seen(&[(8, "", "Thread", SIDE), (7, "", "general", BIG)]));
        let at = [0., 0., 500., 500.];
        assert_eq!(goes(&of(&slack, &seen(&[(9, "", "Huddle", at), (7, "", "random", at)]))), [(7, BIG), (9, SIDE)]);
        // Digits are not its name; a dialog is no window's stand-in.
        let people = save(&[], &seen(&[(1, "", "Participants (4)", SIDE), (2, "", "Call", BIG)]));
        let mut now = seen(&[(5, "", "Call", at), (6, "", "Participants (12)", at), (4, "", "Alert", at)]);
        now[2].subrole = "AXDialog".into();
        let plan = of(&people, &now);
        assert_eq!((goes(&plan), plan.left), (vec![(5, BIG), (6, SIDE)], vec!["Alert".to_string()]));
    }

    #[test]
    fn a_layout_keeps_no_title_beside_an_id_and_the_last_few_alone() {
        let saved = zoom();
        assert_eq!((saved[0][0].id.as_str(), saved[0][0].title.as_str()), (MAIN, ""));
        let mut many = Vec::new();
        for title in ["a", "b", "c", "d", "e", "f", "g", "h", "i"] {
            many = save(&many, &seen(&[(1, "", title, BIG)]));
        }
        assert_eq!((many.len(), many[0][0].title.as_str(), many[7][0].title.as_str()), (LAYOUTS, "i", "b"));
        let lots: Vec<_> = (0..12).map(|n| (n, "", "x", BIG)).collect();
        assert_eq!(save(&[], &seen(&lots))[0].len(), WINDOWS);
    }

    #[test]
    fn the_settings_layouts_are_those_on_the_display() {
        let from = |text: &str| from_settings(&mut serde_json::Deserializer::from_str(text)).map(|l| read(l.as_ref()));
        let one = |at: &str| format!(r#"{{"a": [[{{"title": "x", "kind": "AXStandardWindow", "at": {at}}}]]}}"#);
        assert_eq!(from(&one("[0, 0, 0.5, 1]")).unwrap()["a"][0][0].at, [0., 0., 0.5, 1.]);
        for off in ["[0.8, 0, 0.5, 1]", "[0, 0, 0, 1]", "[-1, 0, 1, 1]"] {
            assert_eq!(from(&one(off)).unwrap(), Layouts::new(), "{off}");
        }
        assert_eq!(from(r#"{"us.zoom.xos": {"rank": ["chat"], "big": 0.6}}"#).unwrap(), Layouts::new());
        assert!(from(r#"{"a": 1}"#).is_err() && from(&one("[0]")).is_err());
        assert_eq!(from("null").unwrap(), Layouts::new());
    }
}
