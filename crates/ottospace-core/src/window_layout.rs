//! Window layouts (`window_layouts`): where an app's windows go on the side rail's display, as the user
//! arranged them. Each is put there once, when asked; no window is held. Design: `docs/ai/side-rail/plan.md`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ax::Frame;
use crate::rules::{self, Rule, Selector};
use crate::slot::{Look, Seen, Want, pair};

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

/// One arrangement: a place a window.
pub type Layout = Vec<Place>;
/// Each app's, by bundle id, else name: one for each number of windows (Zoom's with a share, and without).
pub type Layouts = BTreeMap<String, Vec<Layout>>;

impl Place {
    fn sound(&self) -> bool {
        self.at.iter().all(|v| v.is_finite() && v.abs() <= 10.) && self.at[2] > 0. && self.at[3] > 0.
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
        all.iter().filter(|l| !l.is_empty() && l.iter().all(Place::sound)).cloned().collect()
    };
    let read = layouts.into_iter().flatten().map(|(app, all)| (app.clone(), sound(all)));
    read.filter(|(_, all)| !all.is_empty()).collect()
}

/// The windows of `look` a layout may move: not a sheet, a tooltip, or one a window rule leaves alone.
pub(crate) fn windows<'a>(look: &'a Look, rules: &[Rule]) -> Vec<&'a Seen> {
    look.windows.iter().filter(|seen| rules::slot_holds(rules, &look.facts(seen), &seen.shape())).collect()
}

/// `taken` of an app's windows `all`, as they lie on `area`. Each place names its window by the first of
/// these that is no other window's: its id, its title, its title and that it has no id.
pub(crate) fn take(taken: &[&Seen], all: &[&Seen], area: Frame) -> Layout {
    let id = |s: &Seen| s.identifier.clone().unwrap_or_default();
    let one = |same: &dyn Fn(&Seen) -> bool| all.iter().filter(|s| same(s)).count() == 1;
    let share = |v: f64| (v * 10_000.).round() / 10_000.;
    let place = |seen: &&Seen| {
        let (own, f) = (id(seen), seen.frame);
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
        let at = [(f.x - area.x) / area.w, (f.y - area.y) / area.h, f.w / area.w, f.h / area.h].map(share);
        Place { identifier, title, at }
    };
    taken.iter().map(place).filter(Place::sound).collect()
}

/// `layout` in place of the one of as many windows.
pub(crate) fn keep(layouts: &mut Vec<Layout>, layout: Layout) {
    layouts.retain(|l| l.len() != layout.len());
    layouts.push(layout);
    layouts.sort_by_key(Vec::len);
}

/// Where each of `look`'s windows goes on `area`: by the arrangement of as many windows, else the largest of
/// fewer, else the smallest. A place whose window is not found (a title changes) takes one no place
/// names, the largest to the largest; a window with no place is left alone.
pub(crate) fn give(layouts: &[Layout], look: &Look, windows: &[&Seen], area: Frame) -> Vec<(u32, Frame)> {
    let fits = layouts.iter().filter(|l| l.len() <= windows.len()).max_by_key(|l| l.len());
    let Some(layout) = fits.or(layouts.iter().min_by_key(|l| l.len())) else { return Vec::new() };
    let mut free: Vec<&Seen> = windows.to_vec();
    // Stable: of two the same size, the one in front.
    free.sort_by_key(|s| std::cmp::Reverse((s.frame.w * s.frame.h) as i64));
    let wants = layout.iter().map(|place| {
        let named = place.identifier.is_some() || place.title.is_some();
        let select = place.select();
        let found = free.iter().filter(|s| named && select.selects(&look.facts(s))).map(|s| s.window);
        Want { windows: found.collect(), by_size: false }
    });
    let mut given = pair(&wants.collect::<Vec<_>>());
    free.retain(|s| !given.contains(&Some(s.window)));
    let mut open: Vec<usize> = (0..layout.len()).filter(|i| given[*i].is_none()).collect();
    open.sort_by(|a, b| {
        let size = |i: &usize| layout[*i].at[2] * layout[*i].at[3];
        size(b).total_cmp(&size(a))
    });
    for (i, seen) in open.into_iter().zip(free) {
        given[i] = Some(seen.window);
    }
    layout.iter().zip(given).filter_map(|(place, window)| Some((window?, place.frame(area)))).collect()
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
        let names: Vec<_> = layout.iter().map(|p| (p.identifier.as_deref(), p.title.as_deref())).collect();
        assert_eq!(names, [(Some("zm.main"), None), (Some(""), Some("Zoom Meeting")), (None, Some("Meeting chat"))]);
        assert_eq!(layout[1].at, [0.6, 0., 0.4, 1.]);
    }

    #[test]
    fn each_window_goes_back_to_its_place_whatever_their_order_and_the_area() {
        let look = zoom();
        let layout = take(&all(&look), &all(&look), AREA);
        let mut moved = zoom();
        moved.windows.reverse();
        moved.windows.iter_mut().for_each(|s| s.frame = Frame::new(5., 5., 300., 300.));
        let to = Frame::new(0., 0., 2000., 1000.);
        let given = give(&[layout], &moved, &all(&moved), to);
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
        assert_eq!(layouts.iter().map(Vec::len).collect::<Vec<_>>(), [2, 3]);
        assert_eq!(give(&layouts, &two, &all(&two), AREA)[0], (1, Frame::new(1000., 30., 700., 800.)));
        assert_eq!(give(&layouts, &look, &all(&look), AREA)[0], (1, Frame::new(1000., 30., 600., 400.)));
        // One window: the smallest arrangement's place for it, the other's left empty.
        let mut one = zoom();
        one.windows.truncate(1);
        assert_eq!(give(&layouts, &one, &all(&one), AREA), [(1, Frame::new(1000., 30., 700., 800.))]);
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
        assert_eq!(give(&[layout], &after, &all(&after), AREA).len(), 2);
        assert!(give(&[], &after, &all(&after), AREA).is_empty());
    }

    #[test]
    fn a_layout_of_no_size_is_not_read() {
        let place = |at| vec![Place { at, ..Place::default() }];
        let layouts: Layouts = [
            ("a".to_string(), vec![place([0., 0., 0., 1.]), Vec::new()]),
            ("b".to_string(), vec![place([0., 0., 0.5, 1.]), place([f64::NAN, 0., 1., 1.])]),
        ]
        .into();
        let kept = read(Some(&layouts));
        assert_eq!(kept.keys().collect::<Vec<_>>(), ["b"]);
        assert_eq!(kept["b"].len(), 1);
    }
}
