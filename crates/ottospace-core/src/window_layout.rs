//! Window layouts (`window_layouts`): where an app's windows go on the side rail's display. An app has roles,
//! ranked: the highest with an open window takes the big area, the rest share the column beside it. Each is put
//! there once, when asked; no window is held. Design: `docs/ai/side-rail/layouts.md`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ax::Frame;
use crate::rules::{Rule, glob};
use crate::slot::{Look, Seen, Slot};

/// What a window is to its app: Zoom's shared screen, a browser's DevTools.
#[derive(Debug, PartialEq)]
pub struct Role {
    /// As the settings' `rank` names it.
    pub id: &'static str,
    pub name: &'static str,
    which: Which,
    /// It has a place only while no role before it has a window: Zoom's home.
    alone: bool,
    /// Beside others it has this role instead, if no window has that: Zoom's home shows the meeting's chat.
    instead: Option<&'static str>,
}

/// Which window has a role. Those told by title are told first, `Next` and `Others` from what is left.
#[derive(Debug, PartialEq)]
enum Which {
    /// Its title, a glob.
    Title(&'static str),
    /// The one with this identifier; none has it: the one opened first.
    Main(&'static str),
    /// The frontmost.
    Front,
    /// The one opened first of those left.
    Next,
    /// Each one left.
    Others,
}

const fn role(id: &'static str, name: &'static str, which: Which) -> Role {
    Role { id, name, which, alone: false, instead: None }
}

/// Zoom's: the meeting's title is its topic's, and not every version names its window.
static ZOOM: [Role; 6] = [
    role("share", "Shared screen", Which::Next),
    role("meeting", "Meeting", Which::Main("zm.meeting.window.main")),
    role("chat", "Chat", Which::Title("Meeting chat*")),
    role("participants", "Participants", Which::Title("Participants*")),
    Role { id: "home", name: "Home", which: Which::Title("Zoom Workplace"), alone: true, instead: Some("chat") },
    // Never taken for a share, should it be an ordinary window.
    Role { id: "settings", name: "Settings", which: Which::Title("Settings"), alone: true, instead: None },
];
static BROWSER: [Role; 2] =
    [role("browser", "Browser", Which::Front), role("devtools", "DevTools", Which::Title("DevTools - *"))];
static WINDOWS: [Role; 2] = [role("main", "Main window", Which::Main("")), role("others", "Pop-outs", Which::Others)];
/// An app of no roles, until the user saves a layout of it (then `WINDOWS`).
static FRONT: [Role; 1] = [role("front", "Front window", Which::Front)];

/// The apps whose roles are known, by bundle id and name.
static KNOWN: [(&str, &str, &[Role]); 3] = [
    ("us.zoom.xos", "zoom.us", &ZOOM),
    ("com.google.Chrome", "Google Chrome", &BROWSER),
    ("com.tinyspeck.slackmacgap", "Slack", &WINDOWS),
];

/// How wide the big area may be, as a share of the display (never less than the column: a save tells it by its
/// size), and is until the user says.
const BIG: (f64, f64) = (0.5, 0.82);
const BIG_FIRST: f64 = 0.66;

/// What the user chose of an app's: `{ "rank": ["share", "chat"], "big": 0.7 }`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layout {
    /// Its roles, the highest first; one not named comes after those, as built in.
    pub rank: Vec<String>,
    /// The big area's width, as a share of the display.
    pub big: f64,
}

impl Default for Layout {
    fn default() -> Self {
        Layout { rank: Vec::new(), big: BIG_FIRST }
    }
}

/// Each app's, by bundle id, else name.
pub type Layouts = BTreeMap<String, Layout>;

/// A change to one, from its panel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// A role to this place in the rank, 0 the highest.
    Rank { role: String, to: usize },
    /// The big area's width.
    Big(f64),
}

/// The settings' layouts. What is wrong in them is said without their words: the message is in the state.
pub(crate) fn from_settings<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<Layouts>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(from)?;
    let wrong = |_| serde::de::Error::custom("each app has { \"rank\": [\"main\", \"others\"], \"big\": 0.66 }");
    value.map(serde_json::from_value).transpose().map_err(wrong)
}

/// The settings' layouts, each big area's width one it may be.
pub(crate) fn read(layouts: Option<&Layouts>) -> Layouts {
    let sound = |l: &Layout| Layout { rank: l.rank.clone(), big: width(l.big) };
    layouts.into_iter().flatten().map(|(app, layout)| (app.clone(), sound(layout))).collect()
}

fn width(big: f64) -> f64 {
    if big.is_finite() { (big.clamp(BIG.0, BIG.1) * 10_000.).round() / 10_000. } else { BIG_FIRST }
}

/// The roles of an app, `saved` or not.
pub(crate) fn roles(app: &str, bundle: Option<&str>, saved: bool) -> &'static [Role] {
    let named = |known: &&(&str, &str, &'static [Role])| {
        bundle.into_iter().chain([app]).any(|a| a.eq_ignore_ascii_case(known.0) || a.eq_ignore_ascii_case(known.1))
    };
    match KNOWN.iter().find(named) {
        Some((.., roles)) => roles,
        None if saved => &WINDOWS,
        None => &FRONT,
    }
}

/// ottospace knows this app's roles: a click goes by them with nothing saved.
pub(crate) fn known(app: &str, bundle: Option<&str>) -> bool {
    roles(app, bundle, false) != &FRONT[..]
}

/// The windows of `look` a layout may move, each once: those a slot of any window may hold.
pub(crate) fn windows<'a>(look: &'a Look, rules: &[Rule]) -> Vec<&'a Seen> {
    let mut seen = std::collections::BTreeSet::new();
    look.candidates(&Slot::default(), rules, |_| false).into_iter().filter(|s| seen.insert(s.window)).collect()
}

/// A window and where it goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub role: &'static Role,
    pub window: u32,
    pub title: String,
    /// Where it is, and where it goes.
    pub from: Frame,
    pub to: Frame,
}

/// What a click on the app's icon does, as its panel shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The roles, the highest first; none that is only for an app's one window.
    pub roles: Vec<&'static Role>,
    /// The first has the big area.
    pub places: Vec<Place>,
    /// The titles of the windows it leaves alone.
    pub left: Vec<String>,
    pub big: f64,
}

/// `all` in the order `layout` ranks them.
fn ranked(all: &'static [Role], layout: &Layout) -> Vec<&'static Role> {
    let at = |role: &Role| layout.rank.iter().position(|id| id == role.id).unwrap_or(usize::MAX);
    let mut roles: Vec<&Role> = all.iter().collect();
    roles.sort_by_key(|role| (role.alone, at(role)));
    roles
}

/// The windows of each of `roles`, those of several in the order they opened: a click again swaps none. `open`: all
/// of the app's, those no layout moves too (a chat in a pane is open).
fn cast<'a>(roles: &[&'static Role], windows: &[&'a Seen], open: &[Seen]) -> Vec<Vec<&'a Seen>> {
    let mut left = windows.to_vec();
    let mut cast = vec![Vec::new(); roles.len()];
    let stage = |which: &Which| match which {
        Which::Title(_) => 0,
        Which::Main(_) | Which::Front => 1,
        Which::Next | Which::Others => 2,
    };
    // By its identifier, whatever its title: a meeting called `Participants`.
    let named = |s: &Seen| {
        let is = |id: &str| !id.is_empty() && s.identifier.as_deref() == Some(id);
        roles.iter().any(|role| matches!(role.which, Which::Main(id) if is(id)))
    };
    let mut order: Vec<usize> = (0..roles.len()).collect();
    order.sort_by_key(|at| stage(&roles[*at].which));
    for at in order {
        // A window's id grows as they open. A dialog or a panel has only a role that names it.
        let plain = || left.iter().filter(|s| s.subrole == "AXStandardWindow").copied();
        let mut own: Vec<&Seen> = match &roles[at].which {
            Which::Title(title) => left.iter().filter(|s| glob(title, &s.title) && !named(s)).copied().collect(),
            Which::Main(id) => left
                .iter()
                .find(|s| !id.is_empty() && s.identifier.as_deref() == Some(id))
                .copied()
                .or_else(|| plain().min_by_key(|s| s.window))
                .into_iter()
                .collect(),
            Which::Front => plain().take(1).collect(),
            Which::Next => plain().min_by_key(|s| s.window).into_iter().collect(),
            Which::Others => plain().collect(),
        };
        own.sort_by_key(|s| s.window);
        left.retain(|s| !own.iter().any(|o| o.window == s.window));
        cast[at] = own;
    }
    // One for an app's only window: not beside another's.
    let beside = roles.iter().zip(&cast).any(|(role, own)| !role.alone && !own.is_empty());
    let elsewhere = |role: &Role| {
        let is = |s: &Seen| matches!(role.which, Which::Title(title) if glob(title, &s.title));
        open.iter().any(|s| is(s) && !windows.iter().any(|w| w.window == s.window))
    };
    let mut any = false;
    for (at, role) in roles.iter().enumerate() {
        if role.alone && any {
            let own = std::mem::take(&mut cast[at]);
            let to = roles.iter().position(|r| role.instead == Some(r.id));
            if let Some(to) = to.filter(|to| beside && cast[*to].is_empty() && !elsewhere(roles[*to])) {
                cast[to] = own;
            }
        }
        any |= !cast[at].is_empty();
    }
    // Of the highest role's, the largest has the big area, as it had after the last click or as it was saved.
    if let Some(first) = cast.iter_mut().find(|own| !own.is_empty()) {
        let size = |s: &Seen| s.frame.w * s.frame.h;
        let most = first.iter().map(|s| size(s)).fold(0., f64::max);
        // As large but for a point or two: the leftmost.
        let large = first.iter().enumerate().filter(|(_, s)| size(s) >= 0.98 * most);
        let lead = large.min_by(|(_, a), (_, b)| a.frame.x.total_cmp(&b.frame.x)).map_or(0, |(at, _)| at);
        first[..=lead].rotate_right(1);
    }
    cast
}

/// Where each of `n` windows goes on `area`: one fills it, else the first has the big part, `big` of its width,
/// and the rest share the column beside it.
fn places(n: usize, big: f64, area: Frame) -> Vec<Frame> {
    if n < 2 {
        return vec![area; n];
    }
    // The edges rounded, not the sizes: neighbours meet.
    let (across, right) = ((area.x + big * area.w).round(), area.x + area.w);
    let down = |i: usize| (area.y + area.h * i as f64 / (n - 1) as f64).round();
    let beside = (0..n - 1).map(|i| Frame::new(across, down(i), right - across, down(i + 1) - down(i)));
    [Frame { w: across - area.x, ..area }].into_iter().chain(beside).collect()
}

/// Where the `windows` of an app with these roles go on `area`, `open` being all it has.
pub(crate) fn plan(all: &'static [Role], layout: &Layout, windows: &[&Seen], open: &[Seen], area: Frame) -> Plan {
    let roles = ranked(all, layout);
    let cast = cast(&roles, windows, open);
    let found: Vec<_> = roles.iter().zip(&cast).flat_map(|(role, own)| own.iter().map(move |s| (*role, *s))).collect();
    let places = found.iter().zip(places(found.len(), layout.big, area)).map(|((role, seen), to)| Place {
        role,
        window: seen.window,
        title: seen.title.clone(),
        from: seen.frame,
        to,
    });
    let alone = windows.iter().filter(|s| !found.iter().any(|(_, f)| f.window == s.window));
    Plan {
        places: places.collect(),
        left: alone.map(|s| s.title.clone()).collect(),
        roles: roles.iter().filter(|role| !role.alone).copied().collect(),
        big: layout.big,
    }
}

/// `layout` as the windows `lie` on `area`, `windows` being all of them: a larger one's role ranks higher, and the
/// largest is as wide as the big area. A role with no window there keeps its place among those.
pub(crate) fn take(
    all: &'static [Role],
    layout: &Layout,
    windows: &[&Seen],
    open: &[Seen],
    lie: &[&Seen],
    area: Frame,
) -> Layout {
    let mut roles = ranked(all, layout);
    let cast = cast(&roles, windows, open);
    let on = |s: &&Seen| s.frame.clip(&area);
    let largest = |own: &Vec<&Seen>| {
        let here = own.iter().filter(|s| lie.iter().any(|l| l.window == s.window)).map(on);
        here.max_by(|a, b| (a.w * a.h).total_cmp(&(b.w * b.h)))
    };
    let ranks = roles.iter().zip(&cast).filter(|(role, _)| !role.alone);
    let mut sizes: Vec<(&'static Role, Frame)> = ranks.filter_map(|(role, own)| Some((*role, largest(own)?))).collect();
    sizes.sort_by(|(_, a), (_, b)| (b.w * b.h).total_cmp(&(a.w * a.h)));
    let shown = cast.iter().flatten().filter(|s| lie.iter().any(|l| l.window == s.window)).count();
    let big = sizes.first().filter(|_| shown > 1).map_or(layout.big, |(_, f)| width(f.w / area.w));
    // The places those roles had, in their new order.
    let held: Vec<usize> = (0..roles.len()).filter(|at| sizes.iter().any(|(r, _)| r.id == roles[*at].id)).collect();
    held.into_iter().zip(sizes).for_each(|(at, (role, _))| roles[at] = role);
    Layout { rank: ids(&roles), big }
}

fn ids(roles: &[&Role]) -> Vec<String> {
    roles.iter().filter(|role| !role.alone).map(|role| role.id.to_string()).collect()
}

/// `layout` changed; none: it is as it was.
pub(crate) fn change(all: &'static [Role], layout: &Layout, change: &Change) -> Option<Layout> {
    let mut rank = ids(&ranked(all, layout));
    let mut big = layout.big;
    match change {
        Change::Rank { role, to } => {
            let from = rank.iter().position(|id| id == role)?;
            let role = rank.remove(from);
            rank.insert((*to).min(rank.len()), role);
        }
        Change::Big(share) => big = width(*share),
    }
    Some(Layout { rank, big }).filter(|new| new.big != layout.big || new.rank != ids(&ranked(all, layout)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Frame = Frame { x: 1000., y: 30., w: 1000., h: 800. };

    /// Windows in front first, as a look finds them: each its id, identifier, title.
    fn seen(windows: &[(u32, &str, &str)]) -> Vec<Seen> {
        let one = |(window, id, title): &(u32, &str, &str)| Seen {
            pid: 1,
            window: *window,
            title: title.to_string(),
            identifier: Some(id.to_string()).filter(|id| !id.is_empty()),
            subrole: "AXStandardWindow".into(),
            frame: Frame::new(0., 0., 600., 400.),
            sheet: false,
        };
        windows.iter().map(one).collect()
    }

    fn of(app: &str, saved: bool, layout: &Layout, windows: &[Seen]) -> Plan {
        plan(roles(app, None, saved), layout, &windows.iter().collect::<Vec<_>>(), windows, AREA)
    }

    /// Each window's role, the big one's first.
    fn who(plan: &Plan) -> Vec<(&'static str, u32)> {
        plan.places.iter().map(|p| (p.role.id, p.window)).collect()
    }

    #[test]
    fn the_shared_screen_is_the_largest_while_there_is_one() {
        let zoom = |windows: &[(u32, &str, &str)]| of("zoom.us", false, &Layout::default(), &seen(windows));
        let (home, chat) = ((1, "", "Zoom Workplace"), (4, "", "Meeting chat"));
        // The meeting's title is its topic; its share's too.
        let (meeting, share) = ((2, "", "Weekly sync"), (3, "", "Weekly sync"));
        let talk = zoom(&[meeting, home]);
        assert_eq!((who(&talk), talk.left.len()), (vec![("meeting", 2), ("chat", 1)], 0), "home has the chat");
        assert_eq!(who(&zoom(&[meeting, share, home])), [("share", 3), ("meeting", 2), ("chat", 1)]);
        assert_eq!(who(&zoom(&[meeting, share])), [("share", 3), ("meeting", 2)]);
        let popped = zoom(&[chat, meeting, home]);
        assert_eq!(
            (who(&popped), popped.left),
            (vec![("meeting", 2), ("chat", 4)], vec!["Zoom Workplace".to_string()])
        );
        let all = zoom(&[chat, meeting, share, home, (5, "", "Participants (4)")]);
        assert_eq!(who(&all), [("share", 3), ("meeting", 2), ("chat", 4), ("participants", 5)]);
        let frames: Vec<_> = all.places.iter().map(|p| p.to).collect();
        assert_eq!(frames[0], Frame::new(1000., 30., 660., 800.));
        assert_eq!(frames[1], Frame::new(1660., 30., 340., 267.));
        assert_eq!(frames[3], Frame::new(1660., 563., 340., 267.));
        // The version that names the meeting's window: that one, opened later or not.
        let named = zoom(&[(2, "", "Zoom Meeting"), (3, "zm.meeting.window.main", "Zoom Meeting")]);
        assert_eq!(who(&named), [("share", 2), ("meeting", 3)]);
        // The chat is open where no layout moves it, in a pane: home is not it.
        let open = seen(&[chat, meeting, home]);
        let held = plan(&ZOOM, &Layout::default(), &[&open[1], &open[2]], &open, AREA);
        assert_eq!((who(&held), held.left), (vec![("meeting", 2)], vec!["Zoom Workplace".to_string()]));
        // Beside the settings alone, ranked by hand, it is no chat.
        let odd = Layout { rank: vec!["settings".into()], ..Layout::default() };
        assert_eq!(who(&of("zoom.us", false, &odd, &seen(&[(5, "", "Settings"), home]))), [("settings", 5)]);
        // Home alone fills the display.
        assert_eq!(who(&zoom(&[home])), [("home", 1)]);
        assert_eq!(all.roles.len(), 4, "home is not ranked");
    }

    #[test]
    fn a_dialog_has_only_a_role_that_names_it() {
        let mut windows = seen(&[(1, "", "Weekly sync"), (2, "", "Meeting chat"), (3, "", "Audio settings")]);
        windows[1..].iter_mut().for_each(|s| s.subrole = "AXSystemDialog".into());
        let plan = of("us.zoom.xos", false, &Layout::default(), &windows);
        assert_eq!((who(&plan), plan.left), (vec![("meeting", 1), ("chat", 2)], vec!["Audio settings".to_string()]));
    }

    #[test]
    fn slack_fills_the_display_until_a_window_pops_out() {
        let slack = |windows: &[(u32, &str, &str)]| of("Slack", false, &Layout::default(), &seen(windows));
        let one = slack(&[(7, "", "general")]);
        assert_eq!((who(&one), one.places[0].to), (vec![("main", 7)], AREA));
        // Whichever is in front, the one opened first is the main one.
        let popped = slack(&[(9, "", "Huddle"), (7, "", "random"), (8, "", "Thread")]);
        assert_eq!(who(&popped), [("main", 7), ("others", 8), ("others", 9)]);
        assert_eq!(popped.left, Vec::<String>::new());
    }

    #[test]
    fn devtools_go_beside_the_frontmost_browser_window_alone() {
        let chrome = |windows: &[(u32, &str, &str)]| of("Google Chrome", false, &Layout::default(), &seen(windows));
        let (docs, shop) = ((1, "", "Docs - Google Chrome"), (2, "", "DevTools tips - Google Chrome"));
        assert_eq!(who(&chrome(&[shop, docs])), [("browser", 2)]);
        let both = chrome(&[(3, "", "DevTools - localhost:3000/"), docs, shop]);
        assert_eq!(who(&both), [("browser", 1), ("devtools", 3)]);
        assert_eq!(both.left, ["DevTools tips - Google Chrome"]);
    }

    #[test]
    fn an_app_of_no_roles_goes_by_its_front_window_until_saved() {
        let windows = seen(&[(5, "", "New message"), (4, "", "Inbox")]);
        let mail = |saved| of("Mail", saved, &Layout::default(), &windows);
        assert_eq!((who(&mail(false)), mail(false).left), (vec![("front", 5)], vec!["Inbox".to_string()]));
        assert_eq!(who(&mail(true)), [("main", 4), ("others", 5)]);
        assert!(!known("Mail", None) && known("Work", Some("COM.google.chrome")));
    }

    #[test]
    fn a_change_ranks_a_role_or_sizes_the_big_area() {
        let first = Layout::default();
        let up = |role: &str, to| change(&ZOOM, &first, &Change::Rank { role: role.into(), to });
        let chat = up("chat", 0).unwrap();
        assert_eq!(chat.rank, ["chat", "share", "meeting", "participants"]);
        assert_eq!(up("share", 9).unwrap().rank[3], "share");
        assert_eq!((up("share", 0), up("home", 0), up("nope", 0)), (None, None, None));
        let windows = seen(&[(2, "", "Weekly sync"), (4, "", "Meeting chat")]);
        assert_eq!(who(&of("zoom.us", false, &chat, &windows)), [("chat", 4), ("meeting", 2)]);
        let big = |share| change(&ZOOM, &first, &Change::Big(share)).map(|l| l.big);
        assert_eq!((big(0.6), big(9.), big(-1.), big(f64::NAN)), (Some(0.6), Some(0.82), Some(0.5), None));
        // One the settings name that is no role is passed over, one not named comes last.
        let odd = Layout { rank: vec!["nope".into(), "chat".into()], big: 0.66 };
        assert_eq!(ids(&ranked(&ZOOM, &odd)), ["chat", "share", "meeting", "participants"]);
    }

    #[test]
    fn a_layout_is_taken_from_the_windows_as_they_lie() {
        let mut windows = seen(&[(2, "", "Weekly sync"), (4, "", "Meeting chat"), (1, "", "Zoom Workplace")]);
        // The chat the larger, half off the display.
        windows[0].frame = Frame::new(1700., 30., 300., 800.);
        windows[1].frame = Frame::new(500., 30., 1200., 800.);
        let all: Vec<&Seen> = windows.iter().collect();
        let taken = take(&ZOOM, &Layout::default(), &all, &windows, &all, AREA);
        assert_eq!((taken.rank.join(" "), taken.big), ("share chat meeting participants".into(), 0.7));
        // The chat in Zoom's home: that one's size says.
        let mut talk = seen(&[(2, "", "Weekly sync"), (1, "", "Zoom Workplace")]);
        talk[0].frame = Frame::new(1600., 30., 400., 800.);
        talk[1].frame = Frame::new(1000., 30., 600., 800.);
        let talk: Vec<&Seen> = talk.iter().collect();
        let beside = take(&ZOOM, &Layout::default(), &talk, &[], &talk, AREA);
        assert_eq!((beside.rank.join(" "), beside.big), ("share chat meeting participants".into(), 0.6));
        // One of them there: nothing to say how wide.
        assert_eq!(take(&ZOOM, &taken, &all, &windows, &all[..1], AREA), taken);
        // The largest first, of several with one role.
        let slack = take(&WINDOWS, &Layout::default(), &all, &windows, &all, AREA);
        assert_eq!((slack.rank.join(" "), slack.big), ("others main".into(), 0.7));
    }

    #[test]
    fn a_layout_saved_again_untouched_is_as_it_was_and_keeps_the_same_window_big() {
        // Slack, three windows; the second pop-out the largest, then as wide as the column.
        for wide in [600., 505.] {
            let mut windows = seen(&[(7, "", "general"), (8, "", "Thread"), (9, "", "Huddle")]);
            let on = [[1000., 30., 300., 300.], [1300., 30., 300., 300.], [1000., 330., wide, 500.]];
            windows.iter_mut().zip(on).for_each(|(s, [x, y, w, h])| s.frame = Frame::new(x, y, w, h));
            let mut layout = Layout::default();
            for _ in 0..3 {
                let all: Vec<&Seen> = windows.iter().collect();
                layout = take(&WINDOWS, &layout, &all, &windows, &all, AREA);
                assert_eq!((layout.rank[0].as_str(), layout.big), ("others", wide / 1000.));
                let to = of("Slack", false, &layout, &windows);
                assert_eq!(who(&to), [("others", 9), ("others", 8), ("main", 7)]);
                for place in to.places {
                    windows.iter_mut().filter(|s| s.window == place.window).for_each(|s| s.frame = place.to);
                }
            }
        }
    }

    #[test]
    fn a_meeting_named_by_its_identifier_is_it_whatever_its_title_and_settings_are_no_share() {
        let zoom = |windows: &[(u32, &str, &str)]| of("zoom.us", false, &Layout::default(), &seen(windows));
        let named = zoom(&[(2, "zm.meeting.window.main", "Participants planning"), (3, "", "Zoom Meeting")]);
        assert_eq!(who(&named), [("share", 3), ("meeting", 2)]);
        let meeting = zoom(&[(5, "", "Settings"), (2, "", "Weekly sync"), (1, "", "Zoom Workplace")]);
        assert_eq!((who(&meeting), meeting.left.len()), (vec![("meeting", 2), ("chat", 1)], 1));
        assert_eq!(who(&zoom(&[(5, "", "Settings"), (1, "", "Zoom Workplace")])), [("home", 1)]);
    }

    #[test]
    fn a_layouts_width_is_one_it_may_be_as_read() {
        let layouts: Layouts = [("a".to_string(), Layout { big: 7., ..Layout::default() })].into();
        assert_eq!(read(Some(&layouts))["a"].big, 0.82);
        assert_eq!(read(None), Layouts::new());
    }
}
