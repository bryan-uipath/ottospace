//! Window layouts (`window_layouts`): where an app's windows go on the side rail's display, as the user
//! arranged them. Each is put there once, when asked; no window is held. Design: `docs/ai/side-rail/plan.md`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ax::Frame;
use crate::model::desktop::near;
use crate::rules::{Rule, Selector};
use crate::slot::{Look, Seen, Slot, Want, pair};

/// A window's place: `{ "identifier": "zm.meeting.window.main", "at": [0, 0, 0.66, 1] }`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// Which window, as a window rule says it. Neither: any window no other place names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identifier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Its left, top, width and height, as shares of the area.
    pub at: [f64; 4],
}

/// One arrangement, kept for when the app has this many windows (Zoom's with a share, and without): some
/// of them may have no place.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub windows: usize,
    pub places: Vec<Place>,
}

/// Each app's, by bundle id, else name.
pub type Layouts = BTreeMap<String, Vec<Layout>>;

/// The settings' layouts. What is wrong in them is said without their words: a title is the user's data, and
/// the message is in the state.
pub(crate) fn from_settings<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<Layouts>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(from)?;
    let wrong = |_| serde::de::Error::custom("each app has a list of { \"windows\": 2, \"places\": [..] }");
    value.map(serde_json::from_value).transpose().map_err(wrong)
}

impl Place {
    fn sound(&self) -> bool {
        self.at.iter().all(|v| v.abs() <= 10.) && self.at[2] > 0. && self.at[3] > 0.
    }

    fn select(&self) -> Selector {
        Selector { identifier: self.identifier.clone(), title: self.title.clone(), ..Selector::default() }
    }

    fn frame(&self, area: Frame) -> Frame {
        let [x, y, w, h] = self.at;
        let (left, top) = (area.x + x * area.w, area.y + y * area.h);
        // Its edges rounded, not its size: neighbours still meet.
        let (right, bottom) = ((left + w * area.w).round(), (top + h * area.h).round());
        let (left, top) = (left.round(), top.round());
        Frame::new(left, top, (right - left).max(1.), (bottom - top).max(1.))
    }
}

/// The settings' layouts, without those that say no place.
pub(crate) fn read(layouts: Option<&Layouts>) -> Layouts {
    let sound = |all: &Vec<Layout>| -> Vec<Layout> {
        all.iter().filter(|l| !l.places.is_empty() && l.places.iter().all(Place::sound)).cloned().collect()
    };
    let read = layouts.into_iter().flatten().map(|(app, all)| (app.clone(), sound(all)));
    read.filter(|(_, all)| !all.is_empty()).collect()
}

/// The windows of `look` a layout may move, each once: those a slot of any window may hold.
pub(crate) fn windows<'a>(look: &'a Look, rules: &[Rule]) -> Vec<&'a Seen> {
    let mut seen = std::collections::BTreeSet::new();
    look.candidates(&Slot::default(), rules, |_| false).into_iter().filter(|s| seen.insert(s.window)).collect()
}

/// `taken` of an app's windows `all`, as they lie on `area`. Each place names its window by the first of
/// these that is no other window's: its id, its title, its title and that it has no id.
pub(crate) fn take(taken: &[&Seen], all: &[&Seen], area: Frame) -> Layout {
    let id = |s: &Seen| s.identifier.clone().unwrap_or_default();
    let one = |same: &dyn Fn(&Seen) -> bool| all.iter().filter(|s| same(s)).count() == 1;
    let share = |v: f64| (v * 10_000.).round() / 10_000.;
    let place = |seen: &&Seen| {
        let own = id(seen);
        let titled = !seen.title.is_empty();
        let (identifier, title) = if !own.is_empty() && one(&|s| id(s) == own) {
            (Some(own), None)
        } else if titled && one(&|s| s.title == seen.title) {
            (None, Some(seen.title.clone()))
        } else if titled && own.is_empty() && one(&|s| s.title == seen.title && id(s).is_empty()) {
            (Some(String::new()), Some(seen.title.clone()))
        } else {
            (None, None)
        };
        // The part of it on the display.
        let on = seen.frame.clip(&area);
        let at = [(on.x - area.x) / area.w, (on.y - area.y) / area.h, on.w / area.w, on.h / area.h];
        Place { identifier, title, at: at.map(share) }
    };
    Layout { windows: all.len(), places: taken.iter().map(place).filter(Place::sound).collect() }
}

/// `layout` in place of the one of as many windows.
pub(crate) fn keep(layouts: &mut Vec<Layout>, layout: Layout) {
    layouts.retain(|l| l.windows != layout.windows);
    layouts.push(layout);
    layouts.sort_by_key(|l| l.windows);
}

/// Where each of an app's `windows` goes on `area`, or within its `free` part if a place is not in that
/// (a panel lies there now): by the arrangement of as many windows, else of the most fewer, else of the
/// fewest. A place whose window is not found (a title changes) takes one no place names. Of several,
/// one that lies `here`, on the display, then the nearest: a window at work elsewhere stays, and
/// one in its place already keeps it. A window with no place is left alone.
pub(crate) fn give(
    layouts: &[Layout],
    look: &Look,
    windows: &[&Seen],
    (area, free): (Frame, Frame),
    here: impl Fn(&Seen) -> bool,
) -> Vec<(u32, Frame)> {
    let fits = layouts.iter().filter(|l| l.windows <= windows.len()).max_by_key(|l| l.windows);
    let Some(layout) = fits.or(layouts.iter().min_by_key(|l| l.windows)) else { return Vec::new() };
    let on = |area: Frame| layout.places.iter().map(|place| place.frame(area)).collect::<Vec<_>>();
    let mut frames = on(area);
    let within = |f: &Frame| near(*f, f.clip(&free));
    if !frames.iter().all(within) {
        frames = on(free);
    }
    let off = |seen: &Seen, to: Frame| {
        let f = seen.frame;
        let size = (f.w - to.w).abs() + (f.h - to.h).abs();
        // Where it lies says nothing on another display.
        if here(seen) { (false, size + (f.x - to.x).abs() + (f.y - to.y).abs()) } else { (true, size) }
    };
    let nearer = |a: (bool, f64), b: (bool, f64)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1));
    let wants = layout.places.iter().zip(&frames).map(|(place, to)| {
        let named = place.identifier.is_some() || place.title.is_some();
        let select = place.select();
        let mut found: Vec<&Seen> =
            windows.iter().filter(|s| named && select.selects(&look.facts(s))).copied().collect();
        // Its very title first: a selector takes any case, and `*`.
        let other = |s: &Seen| place.title.as_ref().is_some_and(|title| *title != s.title);
        found.sort_by(|a, b| other(a).cmp(&other(b)).then(nearer(off(a, *to), off(b, *to))));
        Want { windows: found.iter().map(|s| s.window).collect(), by_size: false }
    });
    let mut given = pair(&wants.collect::<Vec<_>>());
    let open = |given: &[Option<u32>]| {
        let left = windows.iter().filter(|s| !given.contains(&Some(s.window)));
        let pairs = left.flat_map(|s| (0..frames.len()).filter(|i| given[*i].is_none()).map(move |i| (i, *s)));
        pairs.min_by(|a, b| nearer(off(a.1, frames[a.0]), off(b.1, frames[b.0]))).map(|(i, s)| (i, s.window))
    };
    while let Some((i, window)) = open(&given) {
        given[i] = Some(window);
    }
    frames.into_iter().zip(given).filter_map(|(to, window)| Some((window?, to))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Frame = Frame { x: 1000., y: 30., w: 1000., h: 800. };

    fn seen(window: u32, id: &str, title: &str, at: [f64; 4]) -> Seen {
        Seen {
            pid: 1,
            window,
            title: title.into(),
            identifier: Some(id.to_string()).filter(|id| !id.is_empty()),
            subrole: "AXStandardWindow".into(),
            frame: Frame::new(at[0], at[1], at[2], at[3]),
            sheet: false,
        }
    }

    /// Zoom's: a meeting and a share of one title, and the chat.
    fn zoom() -> Look {
        let windows = vec![
            seen(1, "zm.main", "Zoom Meeting", [1000., 30., 600., 400.]),
            seen(2, "", "Zoom Meeting", [1600., 30., 400., 800.]),
            seen(3, "", "Meeting chat", [1000., 430., 600., 400.]),
        ];
        Look { name: "zoom.us".into(), running: true, windows, ..Look::default() }
    }

    fn all(look: &Look) -> Vec<&Seen> {
        windows(look, &[])
    }

    #[test]
    fn a_place_names_its_window_as_tightly_as_tells_it_apart() {
        let look = zoom();
        let layout = take(&all(&look), &all(&look), AREA);
        let names: Vec<_> = layout.places.iter().map(|p| (p.identifier.as_deref(), p.title.as_deref())).collect();
        assert_eq!(names, [(Some("zm.main"), None), (Some(""), Some("Zoom Meeting")), (None, Some("Meeting chat"))]);
        assert_eq!(layout.places[1].at, [0.6, 0., 0.4, 1.]);
    }

    #[test]
    fn each_window_goes_back_to_its_place_whatever_their_order_and_the_area() {
        let look = zoom();
        let layout = take(&all(&look), &all(&look), AREA);
        let mut moved = zoom();
        moved.windows.reverse();
        moved.windows.iter_mut().for_each(|s| s.frame = Frame::new(5., 5., 300., 300.));
        let to = Frame::new(0., 0., 2000., 1000.);
        let given = give(&[layout], &moved, &all(&moved), (to, to), |_| true);
        assert_eq!(
            given,
            [
                (1, Frame::new(0., 0., 1200., 500.)),
                (2, Frame::new(1200., 0., 800., 1000.)),
                (3, Frame::new(0., 500., 1200., 500.))
            ]
        );
    }

    #[test]
    fn the_arrangement_is_the_one_of_as_many_windows() {
        let look = zoom();
        let mut layouts = Vec::new();
        keep(&mut layouts, take(&all(&look), &all(&look), AREA));
        let mut two = zoom();
        two.windows.remove(1);
        two.windows[0].frame = Frame::new(1000., 30., 700., 800.);
        keep(&mut layouts, take(&all(&two), &all(&two), AREA));
        assert_eq!(layouts.iter().map(|l| l.windows).collect::<Vec<_>>(), [2, 3]);
        assert_eq!(
            give(&layouts, &two, &all(&two), (AREA, AREA), |_| true)[0],
            (1, Frame::new(1000., 30., 700., 800.))
        );
        assert_eq!(
            give(&layouts, &look, &all(&look), (AREA, AREA), |_| true)[0],
            (1, Frame::new(1000., 30., 600., 400.))
        );
        // One window: the smallest arrangement's place for it, the other's left empty.
        let mut one = zoom();
        one.windows.truncate(1);
        assert_eq!(give(&layouts, &one, &all(&one), (AREA, AREA), |_| true), [(1, Frame::new(1000., 30., 700., 800.))]);
        // Saved again: in place of the one of as many.
        keep(&mut layouts, take(&all(&two), &all(&two), AREA));
        assert_eq!(layouts.len(), 2);
    }

    #[test]
    fn a_window_whose_title_changed_takes_the_place_left() {
        let slack = |title: &str| Look {
            name: "Slack".into(),
            windows: vec![
                seen(1, "", title, [1000., 30., 700., 800.]),
                seen(2, "", "Huddle", [1700., 30., 300., 800.]),
            ],
            ..Look::default()
        };
        let before = slack("#general");
        let layout = take(&all(&before), &all(&before), AREA);
        let after = slack("#random");
        assert_eq!(give(&[layout], &after, &all(&after), (AREA, AREA), |_| true).len(), 2);
        assert!(give(&[], &after, &all(&after), (AREA, AREA), |_| true).is_empty());
    }

    #[test]
    fn a_layout_of_no_size_is_not_read() {
        let place = |at| Layout { windows: 1, places: vec![Place { at, ..Place::default() }] };
        let layouts: Layouts = [
            ("a".to_string(), vec![place([0., 0., 0., 1.]), Layout::default()]),
            ("b".to_string(), vec![place([0., 0., 0.5, 1.]), place([f64::NAN, 0., 1., 1.])]),
        ]
        .into();
        let kept = read(Some(&layouts));
        assert_eq!(kept.keys().collect::<Vec<_>>(), ["b"]);
        assert_eq!(kept["b"].len(), 1);
    }

    /// Two of one app with no ids, `a` on the left and `b` on the right.
    fn pair_of(a: &str, b: &str) -> Look {
        let windows = vec![seen(1, "", a, [1000., 30., 500., 800.]), seen(2, "", b, [1500., 30., 500., 800.])];
        Look { name: "Notes".into(), windows, ..Look::default() }
    }

    fn ids(given: Vec<(u32, Frame)>) -> Vec<(u32, f64)> {
        given.into_iter().map(|(id, f)| (id, f.x)).collect()
    }

    #[test]
    fn titles_alike_but_for_case_and_windows_in_front_do_not_swap() {
        let before = pair_of("Draft", "draft");
        let layout = take(&all(&before), &all(&before), AREA);
        let mut now = pair_of("Draft", "draft");
        now.windows[1].frame.h = 900.;
        now.windows.reverse();
        assert_eq!(ids(give(&[layout.clone()], &now, &all(&now), (AREA, AREA), |_| true)), [(1, 1000.), (2, 1500.)]);
        // Both renamed, the right one in front: each keeps its side.
        let mut renamed = pair_of("x", "y");
        renamed.windows.reverse();
        assert_eq!(ids(give(&[layout], &renamed, &all(&renamed), (AREA, AREA), |_| true)), [(1, 1000.), (2, 1500.)]);
    }

    #[test]
    fn a_window_at_work_on_another_display_stays_there() {
        let mut before = pair_of("Docs", "Mail");
        before.windows[1].frame = Frame::new(0., 0., 990., 900.);
        let layout = take(&all(&before)[..1], &all(&before), AREA);
        assert_eq!((layout.windows, layout.places.len()), (2, 1));
        let mut now = before.clone();
        now.windows[0].title = "News".into();
        now.windows.reverse();
        assert_eq!(ids(give(&[layout], &now, &all(&now), (AREA, AREA), |s| s.frame.x >= 1000.)), [(1, 1000.)]);
    }

    #[test]
    fn a_panel_over_a_place_squeezes_them_all_beside_it_and_none_goes_off_the_display() {
        let mut look = pair_of("a", "b");
        // Half off the display: the part on it.
        look.windows[0].frame = Frame::new(500., 30., 1000., 800.);
        let layout = take(&all(&look), &all(&look), AREA);
        assert_eq!(layout.places[0].at, [0., 0., 0.5, 1.]);
        let free = Frame::new(1400., 30., 600., 800.);
        let given = give(&[layout.clone()], &look, &all(&look), (AREA, free), |_| true);
        assert_eq!(given, [(1, Frame::new(1400., 30., 300., 800.)), (2, Frame::new(1700., 30., 300., 800.))]);
        // Not in the way: where it lay.
        let one = Layout { windows: 1, places: layout.places[1..].to_vec() };
        let mut right = look.clone();
        right.windows.remove(0);
        assert_eq!(ids(give(&[one], &right, &all(&right), (AREA, free), |_| true)), [(2, 1500.)]);
    }
}
