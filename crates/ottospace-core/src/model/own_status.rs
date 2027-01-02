//! Items of the status bar that the user's `config.ts` registers (`status` in `taloplex.ts`). The file gives a text;
//! Taloplex draws it, in a place whose width never changes. Each is read by itself, on a timer, one short run of bun at a
//! time (`Effect::ConfigTsItem`), and only while the shell says the bar is on show. As a yes to a file is not a yes to
//! what runs by itself, each waits until the user lets it (`Allowed`). Titles, texts and addresses are the user's words:
//! never in the state. One that is `live` is no run of its own: the process that stays up calls it as the Mac's load changes
//! (`live.rs`). Design: `docs/ai/config-ts/status.md`.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::config_ts::Step;
use super::{Confirm, Effect, Kind, Model};
use crate::awake::Power;
use crate::ax::truncate;
use crate::spoken::one_line;

/// The most items of the user's with a place.
pub const MOST: usize = 4;
/// Every place there can be: theirs, then ours.
pub const PLACES: usize = MOST + 1;
const TITLE: usize = 80;
const TEXT: usize = WIDEST_LIVE as usize;
/// The widest place, in digits: a live one's may hold as many figures as the load.
const WIDEST: u8 = 24;
const WIDEST_LIVE: u8 = 90;
/// The most parts of a text, and dots of each part.
const PARTS: usize = 8;
const DOTS: usize = 64;
const FAILED: usize = 300;
const HOVER: usize = 1000;
pub(super) const LEAST_EVERY: u64 = 10_000;
pub(super) const MOST_EVERY: u64 = 86_400_000;
/// On battery none is read more often.
const BATTERY_EVERY: u64 = 300_000;
/// After the Mac wakes, its network needs a moment.
const WOKEN_MS: u64 = 10_000;
/// While the screen is locked, how long until the next look.
pub const LOCKED_MS: u64 = 30_000;

/// An item as registered.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct OwnStatus {
    pub title: String,
    pub id: String,
    /// In ms, from the end of one read to the next; of no use to a live one.
    pub every: u64,
    /// Called as the Mac's load changes.
    #[serde(default)]
    pub live: bool,
    /// Its place's width, in digits.
    pub chars: u8,
    /// Read as the workspace changes too.
    pub workspace: bool,
}

impl OwnStatus {
    /// What sets it off, e.g. "every 5m".
    pub fn when(&self) -> String {
        match (self.live, self.workspace) {
            (true, _) => "as the Mac's load changes".into(),
            (_, true) => format!("{} and as you switch workspace", every(self.every)),
            _ => every(self.every),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Icon {
    Check,
    X,
    Warning,
    Clock,
    Robot,
    Web,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Dim,
    Warning,
    Error,
}

/// A piece of an item's text, with a tone of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Part {
    pub text: String,
    /// None: the item's.
    pub tone: Option<Tone>,
    /// Shares of 100, each a dot after the text, coloured by how high, e.g. each core's.
    pub dots: Vec<u8>,
}

/// What an item shows, as its `item` gave it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Item {
    pub text: String,
    /// The text in parts, a dot between; none: it is one.
    pub parts: Vec<Part>,
    pub icon: Option<Icon>,
    pub tone: Option<Tone>,
    pub hover: Option<String>,
    /// An `https:` page, or a file's full path.
    pub open: Option<String>,
}

/// The items the user lets run by themselves, by id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Allowed {
    /// All the text they have just turned on registers: the question said so.
    All,
    These(Vec<String>),
}

impl Allowed {
    pub(crate) fn lets(&self, id: &str) -> bool {
        match self {
            Self::All => true,
            Self::These(ids) => ids.iter().any(|known| known == id),
        }
    }
}

impl Default for Allowed {
    fn default() -> Self {
        Self::These(Vec::new())
    }
}

/// What a read is of: another is due at once when any of it changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Of {
    /// None: of `config.builtins.ts`.
    hash: Option<String>,
    /// The workspace's folder, for an item that asks for it.
    folder: Option<String>,
}

#[derive(Debug)]
struct Asked {
    id: String,
    of: Of,
}

#[derive(Debug, Default)]
struct Held {
    of: Of,
    item: Option<Item>,
    /// When the last read ended, and the last that did not fail (ms).
    ended: u64,
    read: Option<u64>,
    failed: Option<String>,
    /// Live, and it froze too often: not called.
    off: bool,
}

#[derive(Debug, Default)]
pub(crate) struct OwnStatuses {
    held: BTreeMap<String, Held>,
    /// The read that goes on: one at a time.
    asked: Option<Asked>,
}

/// An item's place in the bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Place<'a> {
    pub own: &'a OwnStatus,
    /// Of `config.builtins.ts`.
    pub built_in: bool,
    /// It runs only once the user lets it.
    pub waits: bool,
    /// The last it gave; none: not read yet, or nothing to show.
    pub item: Option<&'a Item>,
    /// Old, or not the workspace's on show.
    pub dim: bool,
    /// Of the workspace before: a click opens nothing.
    pub stale: bool,
    pub failed: Option<&'a str>,
    /// Live, and it froze too often: a click tries again.
    pub off: bool,
    pub read: Option<u64>,
}

impl Place<'_> {
    /// What the place says: the title where there is no text to say it with.
    pub fn text(&self) -> &str {
        match self.item {
            Some(item) => &item.text,
            None if self.waits || self.failed.is_some() => &self.own.title,
            None => "",
        }
    }

    /// Its tone; an old one has none, as an old red may be wrong by now.
    pub fn tone(&self) -> Option<Tone> {
        self.item.filter(|_| !self.dim).and_then(|item| item.tone)
    }

    /// Its text's parts, each with its tone; none: `text` is all.
    pub fn parts(&self) -> impl Iterator<Item = (&Part, Option<Tone>)> {
        let tone = |part: &Part| part.tone.filter(|_| !self.dim).or(self.tone());
        self.item.into_iter().flat_map(|item| &item.parts).map(move |part| (part, tone(part)))
    }

    pub fn opens(&self) -> bool {
        !self.stale && self.item.is_some_and(|item| item.open.is_some())
    }

    /// The hover, `at` saying a time of day.
    pub fn hover(&self, at: impl Fn(u64) -> String) -> String {
        if self.waits {
            return format!("{}\nWaits to run by itself, {}\nClick to let it", self.own.title, self.own.when());
        }
        let failed = self.failed.map(|why| match self.read {
            Some(read) => format!("Not read since {}: {why}", at(read)),
            None => format!("Can't read: {why}"),
        });
        // A live one is as the load is now.
        let read = self.read.filter(|_| failed.is_none() && !self.own.live);
        let read = read.map(|read| format!("Read at {}", at(read)));
        // The whole text, where its place may cut it.
        let text = self.item.map(|item| &item.text).filter(|text| text.chars().count() > self.own.chars.into());
        let hover = self.item.and_then(|item| item.hover.clone());
        let click = match self.off {
            true => Some("Not called any more: click to try again".to_string()),
            false => self.opens().then(|| "Click to open it".to_string()),
        };
        let all = [failed, Some(self.own.title.clone()), text.cloned(), hover, read, click];
        all.into_iter().flatten().collect::<Vec<_>>().join("\n")
    }
}

/// e.g. "every 5m".
pub fn every(ms: u64) -> String {
    let (count, unit) = match ms / 1000 {
        s if s % 3600 == 0 => (s / 3600, "h"),
        s if s % 60 == 0 => (s / 60, "m"),
        s => (s, "s"),
    };
    format!("every {count}{unit}")
}

/// When items may run: never as the bar is off show, and not in the first moment after the Mac slept.
#[derive(Debug, Default)]
pub struct Looks {
    /// How far the wall's clock was ahead of the one that stands still in sleep.
    ahead: Option<u64>,
    from: u64,
}

impl Looks {
    /// `now`: the wall's clock, `up`: the one that stands still in sleep (ms). From when on items may run.
    pub fn look(&mut self, now: u64, up: u64) -> u64 {
        let ahead = now.saturating_sub(up);
        if self.ahead.replace(ahead).is_some_and(|was| ahead > was + 5_000) {
            self.from = now + WOKEN_MS;
        }
        // The clock put back does not hold them for as long.
        self.from = self.from.min(now + LOCKED_MS);
        self.from
    }

    /// Not before `at`: the screen is locked now.
    pub fn wait(&mut self, at: u64) {
        self.from = self.from.max(at);
    }
}

/// `all` as kept: the first `MOST`, cut and on one line.
pub(super) fn registered(all: Vec<OwnStatus>) -> Vec<OwnStatus> {
    let kept = |own: OwnStatus| OwnStatus {
        title: truncate(&one_line(&own.title), TITLE),
        id: truncate(&one_line(&own.id), TITLE),
        every: if own.live { 0 } else { own.every.clamp(LEAST_EVERY, MOST_EVERY) },
        chars: own.chars.clamp(4, if own.live { WIDEST_LIVE } else { WIDEST }),
        ..own
    };
    all.into_iter().take(MOST).map(kept).collect()
}

fn cleaned(item: Item) -> Item {
    let part = |part: Part| Part {
        text: truncate(&one_line(&part.text), TEXT),
        dots: part.dots.into_iter().take(DOTS).collect(),
        ..part
    };
    let parts: Vec<Part> = item.parts.into_iter().take(PARTS).map(part).collect();
    let text = match parts.is_empty() {
        true => truncate(&one_line(&item.text), TEXT),
        false => parts.iter().map(|part| part.text.as_str()).collect::<Vec<_>>().join(" · "),
    };
    Item {
        text,
        parts,
        hover: item
            .hover
            .map(|text| truncate(&super::own_sections::lines_of(&text), HOVER))
            .filter(|t| !t.trim().is_empty()),
        open: item.open.filter(|open| crate::viewer::sound(open) || crate::calendar::joinable(open)),
        ..item
    }
}

/// Whether one of `theirs` takes the place of `our`.
pub(super) fn replaced(theirs: &[OwnStatus], our: &OwnStatus) -> bool {
    theirs.iter().any(|own| own.title == our.title || own.id == our.id)
}

impl Model {
    fn item_of(&self, own: &OwnStatus, built_in: bool) -> Of {
        let folder = self.workspace_folder().filter(|_| own.workspace).map(String::from);
        Of { hash: self.config_ts.on.clone().filter(|_| !built_in), folder }
    }

    /// The user's items, in their file's order, then ours, each with whether it is ours. One of theirs with the title of
    /// one of ours is in its stead.
    fn items(&self) -> impl Iterator<Item = (&OwnStatus, bool)> {
        let theirs = self.config_ts_statuses();
        let ours = self.config_ts_statuses_built_in().iter().filter(|our| !replaced(theirs, our));
        theirs.iter().map(|own| (own, false)).chain(ours.map(|own| (own, true)))
    }

    /// Those with room: all but the last `hidden`.
    fn items_shown(&self, hidden: usize) -> impl Iterator<Item = (&OwnStatus, bool)> {
        self.items().take(self.items().count().saturating_sub(hidden))
    }

    pub(super) fn item_waits(&self, own: &OwnStatus) -> bool {
        !self.config_ts.items.lets(&own.id)
    }

    /// The least time from one read to the next of what asks for `every`, as the Mac is powered now.
    pub(super) fn own_every(&self, every: u64) -> u64 {
        if self.awake.power == Power::Battery { every.max(BATTERY_EVERY) } else { every }
    }

    /// The items' places, in the file's order, as at `now`.
    pub fn status_items(&self, now: u64) -> Vec<Place<'_>> {
        let places = self.items().map(|(own, built_in)| {
            let of = self.item_of(own, built_in);
            let held = self.own_statuses.held.get(&own.id);
            let read = held.and_then(|held| held.read);
            let stale = held.is_some_and(|held| held.of.folder != of.folder);
            let failed = held.and_then(|held| held.failed.as_deref());
            let old = !own.live && read.is_some_and(|read| now.saturating_sub(read) > 3 * self.own_every(own.every));
            let off = own.live && held.is_some_and(|held| held.off && held.of == of);
            let waits = !built_in && self.item_waits(own);
            let item = held.and_then(|held| held.item.as_ref());
            let dim = waits || stale || failed.is_some() || old;
            Place { own, built_in, waits, item, dim, stale, failed, off, read }
        });
        places.collect()
    }

    /// The item to read next and when, but for the last `hidden`, which have no room: the one due longest first; 0: at once.
    /// None while one is read, or the bar is not on show.
    pub fn item_next(&self, hidden: usize, now: u64) -> Option<(u64, &str)> {
        if self.own_statuses.asked.is_some() || self.config_ts_pending() || self.zen.is_some() || self.curtain.is_some()
        {
            return None;
        }
        let at = |own: &OwnStatus| match self.own_statuses.held.get(&own.id) {
            // Ended later than now: the clock was put back.
            Some(held) if held.of == self.item_of(own, false) && held.ended <= now => {
                held.ended + self.own_every(own.every)
            }
            _ => 0,
        };
        let own = self.items_shown(hidden).filter(|(own, built_in)| !built_in && !own.live && !self.item_waits(own));
        own.map(|(own, _)| (at(own), own.id.as_str())).min_by_key(|(at, _)| *at)
    }

    /// The live items to call now, by id, with the hash of their text (none: ours), but for the last `hidden`. None while the
    /// bar is not on show.
    pub fn items_live(&self, hidden: usize) -> Vec<(Option<&str>, Vec<String>)> {
        if self.zen.is_some() || self.curtain.is_some() {
            return Vec::new();
        }
        let ids = |ours: bool| -> Vec<String> {
            let all = self.items_shown(hidden).filter(|(own, built_in)| *built_in == ours && own.live);
            all.filter(|(own, _)| ours || !self.item_waits(own)).map(|(own, _)| own.id.clone()).collect()
        };
        let theirs =
            self.config_ts.on.as_deref().filter(|_| !self.config_ts_pending()).map(|hash| (Some(hash), ids(false)));
        theirs.into_iter().chain([(None, ids(true))]).filter(|(_, ids)| !ids.is_empty()).collect()
    }

    /// The items that wait for the user, by title and how often each would run.
    pub fn items_waiting(&self) -> Vec<&OwnStatus> {
        self.config_ts_statuses().iter().filter(|own| self.item_waits(own)).collect()
    }

    /// "Let these run by themselves?" stands: what waits is what it lists.
    pub(super) fn items_ask(&self, ids: &[String]) -> bool {
        self.items_waiting().iter().map(|own| &own.id).eq(ids)
    }

    /// The user lets `ids` run by themselves.
    pub(super) fn items_allow(&mut self, ids: Vec<String>, effects: &mut Vec<Effect>) {
        if let Allowed::These(all) = &mut self.config_ts.items {
            all.extend(ids);
            effects.push(Effect::ConfigTsItems { ids: all.clone() });
        }
    }

    /// The text just turned on said what it has: that, and nothing a later save adds, is what the yes was to.
    pub(super) fn items_settle_yes(&mut self, effects: &mut Vec<Effect>) {
        if self.config_ts.items == Allowed::All {
            let ids = self.config_ts_statuses().iter().map(|own| own.id.clone());
            let ids: Vec<String> = ids.chain(self.tag_ids()).collect();
            self.config_ts.items = Allowed::These(ids.clone());
            effects.push(Effect::ConfigTsItems { ids });
        }
    }

    pub(super) fn item_step(&mut self, step: Step, effects: &mut Vec<Effect>) {
        match step {
            Step::ItemRead { id } => {
                let found =
                    self.config_ts_statuses().iter().find(|own| own.id == id && !own.live && !self.item_waits(own));
                let Some(of) = found.map(|own| self.item_of(own, false)).filter(|_| self.own_statuses.asked.is_none())
                else {
                    return;
                };
                let Some(hash) = of.hash.clone() else { return };
                self.own_statuses.asked = Some(Asked { id: id.clone(), of });
                effects.push(Effect::ConfigTsItem { hash, id });
            }
            Step::ItemSaid { now, said } => {
                let Some(Asked { id, of }) = self.own_statuses.asked.take() else { return };
                // Of another text or workspace by now, or no longer there: dropped, and read again.
                let now_of =
                    self.config_ts_statuses().iter().find(|own| own.id == id).map(|own| self.item_of(own, false));
                if now_of.as_ref() != Some(&of) {
                    return;
                }
                let held = self.own_statuses.held.entry(id).or_default();
                // The text of another workspace is not this one's old one.
                if held.of.folder != of.folder {
                    *held = Held::default();
                }
                (held.of, held.ended) = (of, now);
                match said {
                    Ok(item) => (held.item, held.read, held.failed) = (item.map(cleaned), Some(now), None),
                    Err(why) => held.failed = Some(truncate(&one_line(&why), FAILED)),
                }
            }
            Step::ItemLive { hash, id, now, said } => {
                let found =
                    self.items().find(|(own, built_in)| own.id == id && own.live && *built_in == hash.is_none());
                let of = found.filter(|(own, built_in)| *built_in || !self.item_waits(own));
                // Of another text by now: dropped.
                let of = of.map(|(own, built_in)| self.item_of(own, built_in)).filter(|of| of.hash == hash);
                let Some(of) = of else { return };
                let held = self.own_statuses.held.entry(id).or_default();
                (held.of, held.ended, held.off) = (of, now, false);
                match said {
                    Ok(item) => (held.item, held.read, held.failed) = (item.map(cleaned), Some(now), None),
                    Err(why) => held.failed = Some(truncate(&one_line(&why), FAILED)),
                }
            }
            Step::ItemOff { hash, id } => {
                if let Some(held) = self.own_statuses.held.get_mut(&id).filter(|held| held.of.hash == hash) {
                    held.off = true;
                }
            }
            Step::ItemClick { id, axis } => {
                let places = self.status_items(0);
                let Some(place) = places.iter().find(|place| place.own.id == id) else { return };
                if place.waits {
                    let ids = self.items_waiting().iter().map(|own| own.id.clone()).collect();
                    // The question is Taloplex's own UI: a live window would cover it.
                    self.leave(effects);
                    self.confirm = Some(Confirm { config_ts_items: Some(ids), ..Confirm::default() });
                    return;
                }
                if place.off {
                    let built_in = place.built_in;
                    if let Some(held) = self.own_statuses.held.get_mut(&id) {
                        held.off = false;
                    }
                    return effects.push(Effect::ConfigTsAgain { id, built_in });
                }
                let open = place.item.filter(|_| place.opens()).and_then(|item| item.open.clone());
                match open {
                    Some(path) if path.starts_with('/') => {
                        self.open_file(path, axis, None, false, None, false, effects)
                    }
                    // Checked as it was read, by a rule of its own (`joinable`): not a chat's link.
                    Some(url) => self.web_pane_open(Kind::Web { url, profile: None }, None, axis, effects),
                    None => {}
                }
            }
            _ => {}
        }
    }

    /// Taloplex's own are another text now: one that was off may be right.
    pub(super) fn items_again(&mut self) {
        self.own_statuses.held.values_mut().filter(|held| held.of.hash.is_none()).for_each(|held| held.off = false);
    }

    /// After what is registered changed: what was held of one no longer there goes.
    pub(super) fn items_settle(&mut self) {
        let there: Vec<(String, bool)> = self.items().map(|(own, built_in)| (own.id.clone(), built_in)).collect();
        // One of theirs in the place of ours has none of its words, nor the other way round.
        let of = |held: &Held| held.of.hash.is_none();
        self.own_statuses.held.retain(|id, held| there.iter().any(|(own, ours)| own == id && *ours == of(held)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Axis;
    use crate::model::config_ts::Registered;
    use crate::model::{Action, Origin};

    const M: u64 = 60_000;

    pub(crate) fn own(id: &str, every: u64) -> OwnStatus {
        OwnStatus { title: format!("{id}\u{301}!"), id: id.into(), every, live: false, chars: 12, workspace: false }
    }

    fn step(m: &mut Model, step: Step, origin: Origin) -> Vec<Effect> {
        m.update(Action::ConfigTs(step).sent_by(origin))
    }

    /// A model whose `config.ts` is on with `items`, `allowed` as kept on disk.
    fn on(items: Vec<OwnStatus>, allowed: Allowed) -> (Model, Vec<Effect>) {
        let mut m = Model::default();
        let hash = Some("a".to_string());
        let read = Step::Read { file: hash.clone(), on: hash, reloads: true, saved: false, items: allowed };
        step(&mut m, read, Origin::System);
        let said = Ok(Registered { statuses: items, ..Registered::default() });
        let effects = step(&mut m, Step::Ran { hash: "a".into(), said, taken: vec![] }, Origin::System);
        (m, effects)
    }

    fn all(ids: &[&str]) -> Allowed {
        Allowed::These(ids.iter().map(|id| id.to_string()).collect())
    }

    fn save(m: &mut Model, hash: &str, items: Vec<OwnStatus>) {
        let (file, on) = (Some(hash.to_string()), m.config_ts.on.clone());
        let items_were = m.config_ts.items.clone();
        step(m, Step::Read { file, on, reloads: true, saved: true, items: items_were }, Origin::System);
        let said = Ok(Registered { statuses: items, ..Registered::default() });
        step(m, Step::Tried { hash: hash.into(), said, taken: vec![] }, Origin::System);
    }

    /// Reads `id`, which says `said` at `now`.
    fn read(m: &mut Model, id: &str, now: u64, said: Result<Option<Item>, &str>) {
        let asked = step(m, Step::ItemRead { id: id.into() }, Origin::System);
        assert!(matches!(asked[..], [Effect::ConfigTsItem { .. }]), "{asked:?}");
        step(m, Step::ItemSaid { now, said: said.map_err(String::from) }, Origin::System);
    }

    fn text(text: &str) -> Result<Option<Item>, &'static str> {
        Ok(Some(Item { text: text.into(), tone: Some(Tone::Error), ..Item::default() }))
    }

    #[test]
    fn the_one_due_longest_is_read_first_one_at_a_time_and_every_from_its_end() {
        let (mut m, _) = on(vec![own("a", 5 * M), own("b", M)], all(&["a", "b"]));
        assert_eq!(m.item_next(0, 0), Some((0, "a")));
        let asked = step(&mut m, Step::ItemRead { id: "a".into() }, Origin::System);
        assert_eq!(asked, [Effect::ConfigTsItem { hash: "a".into(), id: "a".into() }]);
        assert_eq!(m.item_next(0, 0), None, "one at a time");
        assert_eq!(step(&mut m, Step::ItemRead { id: "b".into() }, Origin::System), []);
        step(&mut m, Step::ItemSaid { now: M, said: Ok(None) }, Origin::System);
        assert_eq!(m.item_next(0, M), Some((0, "b")));
        assert_eq!((m.item_next(1, M), m.item_next(2, M)), (Some((6 * M, "a")), None), "one not drawn is not read");
        read(&mut m, "b", M, text("x"));
        assert_eq!(m.item_next(0, M), Some((2 * M, "b")));
        assert_eq!(m.item_next(0, 0), Some((0, "a")), "the clock was put back");
    }

    #[test]
    fn on_battery_none_is_read_more_than_every_five_minutes() {
        let (mut m, _) = on(vec![own("a", M)], all(&["a"]));
        read(&mut m, "a", 0, text("x"));
        assert_eq!(m.item_next(0, 0), Some((M, "a")));
        m.update(Action::SetPower { power: Power::Battery, battery: None }.sent_by(Origin::System));
        assert_eq!(m.item_next(0, 0), Some((5 * M, "a")));
        assert!(!m.status_items(15 * M)[0].dim && m.status_items(15 * M + 1)[0].dim, "old at three times as much");
    }

    #[test]
    fn none_is_read_while_zen_hides_the_bar_nor_in_the_first_moment_after_sleep() {
        let (mut m, _) = on(vec![own("a", M)], all(&["a"]));
        m.update(Action::Split { axis: Axis::Right, kind: crate::Kind::Terminal });
        m.update(Action::Zen.sent_by(Origin::User));
        assert!(m.zen.is_some() && m.item_next(0, 0).is_none());
        let mut looks = Looks::default();
        assert_eq!((looks.look(1_000, 500), looks.look(61_000, 60_500)), (0, 0));
        // An hour asleep.
        assert_eq!(looks.look(3_661_000, 60_600), 3_661_000 + WOKEN_MS);
        assert_eq!(looks.look(3_662_000, 61_600), 3_661_000 + WOKEN_MS);
        // Then the clock is put back by an hour.
        assert_eq!(looks.look(62_000, 61_700), 62_000 + LOCKED_MS);
    }

    #[test]
    fn a_yes_from_before_items_runs_none_until_the_user_lets_them() {
        let (mut m, effects) = on(vec![own("a", M), own("b", M)], Allowed::default());
        assert_eq!((effects, m.item_next(0, 0)), (vec![], None));
        assert_eq!(step(&mut m, Step::ItemRead { id: "a".into() }, Origin::System), []);
        let place = &m.status_items(0)[0];
        assert!(
            place.waits
                && place.dim
                && place.text() == place.own.title
                && place.hover(|_| String::new()).contains("every 1m")
        );
        // A client's click asks nothing.
        step(&mut m, Step::ItemClick { id: "a".into(), axis: Axis::Down }, Origin::Socket);
        assert!(m.confirm.is_none());
        step(&mut m, Step::ItemClick { id: "a".into(), axis: Axis::Down }, Origin::User);
        assert!(m.confirm.as_ref().is_some_and(|c| c.deliberate() && !c.destroys() && !c.quits()));
        m.update(Action::QuitConfirm.sent_by(Origin::Socket));
        assert!(m.confirm.is_some(), "nor answers");
        let yes = m.update(Action::QuitConfirm.sent_by(Origin::User));
        assert!(yes.contains(&Effect::ConfigTsItems { ids: vec!["a".into(), "b".into()] }), "{yes:?}");
        assert!(m.confirm.is_none() && m.item_next(0, 0) == Some((0, "a")));
    }

    #[test]
    fn the_yes_to_a_text_is_to_its_items_and_one_a_save_adds_waits() {
        let (mut m, effects) = on(vec![own("a", M)], Allowed::All);
        assert_eq!(effects, [Effect::ConfigTsItems { ids: vec!["a".into()] }]);
        read(&mut m, "a", 0, text("x"));
        // Not kept on disk, so it is `All` as read again: still to that text alone.
        let again = Some("a".to_string());
        let read_again =
            Step::Read { file: again.clone(), on: again, reloads: true, saved: false, items: Allowed::All };
        step(&mut m, read_again, Origin::System);
        save(&mut m, "b", vec![own("a", M), own("new", M)]);
        assert_eq!(m.items_waiting().iter().map(|own| own.id.as_str()).collect::<Vec<_>>(), ["new"]);
        assert_eq!(m.item_next(0, 1), Some((0, "a")), "another text: read again");
        assert_eq!(m.status_items(1)[0].text(), "x", "what it said stays meanwhile");
        assert!(m.config_ts_reloaded().is_some_and(|(card, _)| card.text.contains("waits for your click")));
        // A question that lists one goes as a save adds another: its yes would be to less than it shows.
        step(&mut m, Step::ItemClick { id: "new".into(), axis: Axis::Right }, Origin::User);
        assert_eq!(m.confirm.as_ref().map(Confirm::title).as_deref(), Some("Let this run by itself?"));
        save(&mut m, "c", vec![own("a", M), own("new", M), own("more", M)]);
        assert!(m.confirm.is_none() && m.items_waiting().len() == 2);
    }

    #[test]
    fn a_text_that_failed_as_it_was_turned_on_is_no_yes_to_what_mends_it() {
        let mut m = Model::default();
        let hash = Some("a".to_string());
        let read = Step::Read { file: hash.clone(), on: hash, reloads: true, saved: false, items: Allowed::All };
        step(&mut m, read, Origin::System);
        let failed = Step::Ran { hash: "a".into(), said: Err("line 1: no".into()), taken: vec![] };
        let effects = step(&mut m, failed, Origin::System);
        assert!(effects.contains(&Effect::ConfigTsItems { ids: vec![] }), "{effects:?}");
        save(&mut m, "b", vec![own("a", M)]);
        assert_eq!(m.items_waiting().len(), 1);
    }

    #[test]
    fn a_failure_keeps_the_text_dimmed_with_no_tone_and_says_why_and_since() {
        let (mut m, _) = on(vec![own("a", M)], all(&["a"]));
        let at = |ms: u64| format!("{}m", ms / M);
        read(&mut m, "a", 0, Err("no\nnetwork"));
        assert_eq!(m.status_items(0)[0].text(), "a\u{301}!", "no text yet: its title");
        assert!(m.status_items(0)[0].hover(at).starts_with("Can't read: no network"));
        read(&mut m, "a", 5 * M, text("main\nred"));
        let place = &m.status_items(5 * M)[0];
        assert_eq!((place.text(), place.tone(), place.dim), ("main red", Some(Tone::Error), false));
        assert_eq!(place.hover(at), "a\u{301}!\nRead at 5m");
        read(&mut m, "a", 6 * M, Err("line 3: no"));
        let place = &m.status_items(6 * M)[0];
        assert_eq!((place.text(), place.tone(), place.dim), ("main red", None, true));
        assert_eq!(place.hover(at), "Not read since 5m: line 3: no\na\u{301}!");
        read(&mut m, "a", 7 * M, Ok(None));
        assert_eq!((m.status_items(7 * M)[0].text(), m.status_items(7 * M)[0].dim), ("", false));
    }

    #[test]
    fn an_answer_of_a_text_let_go_is_dropped_and_off_forgets_it_all() {
        let (mut m, _) = on(vec![own("a", M)], all(&["a"]));
        step(&mut m, Step::ItemRead { id: "a".into() }, Origin::System);
        save(&mut m, "b", vec![own("a", M)]);
        step(&mut m, Step::ItemSaid { now: 5, said: text("x").map_err(String::from) }, Origin::System);
        assert_eq!((m.status_items(5)[0].item, m.item_next(0, 5)), (None, Some((0, "a"))));
        read(&mut m, "a", 5, text("x"));
        step(&mut m, Step::Toggle, Origin::User);
        assert!(m.status_items(5).is_empty() && m.item_next(0, 5).is_none() && m.own_statuses.held.is_empty());
    }

    #[test]
    fn only_the_users_click_opens_and_only_a_page_or_a_file() {
        let (mut m, _) = on(vec![own("a", M)], all(&["a"]));
        for (open, opens) in [
            ("https://example.com/a?q=is%3Aopen%20x", true),
            ("/tmp/a.md", true),
            ("file:///etc", false),
            ("http://a.b/", false),
        ] {
            read(&mut m, "a", 0, Ok(Some(Item { text: "x".into(), open: Some(open.into()), ..Item::default() })));
            assert_eq!(m.status_items(0)[0].opens(), opens, "{open}");
            let before = m.panes.len();
            step(&mut m, Step::ItemClick { id: "a".into(), axis: Axis::Down }, Origin::Socket);
            assert_eq!(m.panes.len(), before, "a client's");
            let effects = step(&mut m, Step::ItemClick { id: "a".into(), axis: Axis::Down }, Origin::User);
            assert_eq!(m.panes.len() > before || !effects.is_empty(), opens, "{open}: {effects:?}");
        }
    }

    #[test]
    fn a_live_item_is_called_only_as_the_user_lets_it_and_the_bar_is_on_show_and_never_on_the_timer() {
        let live = || OwnStatus { live: true, every: 0, ..own("load", 0) };
        let (mut m, _) = on(vec![own("a", M), live()], all(&["a"]));
        assert_eq!(m.items_live(0), [], "it waits");
        assert!(m.status_items(0)[1].hover(|_| String::new()).contains("by itself, as the Mac's load changes"));
        m.config_ts.items = all(&["a", "load"]);
        assert_eq!((m.items_live(0), m.items_live(1)), (vec![(Some("a"), vec!["load".into()])], vec![]));
        assert_eq!(m.item_next(0, 0), Some((0, "a")));
        assert_eq!(step(&mut m, Step::ItemRead { id: "load".into() }, Origin::System), []);
        m.update(Action::Split { axis: Axis::Right, kind: crate::Kind::Terminal });
        m.update(Action::Zen.sent_by(Origin::User));
        assert_eq!(m.items_live(0), []);
    }

    #[test]
    fn a_live_item_never_grows_old_and_one_turned_off_is_tried_again_by_the_users_click_alone() {
        let (mut m, _) = on(vec![OwnStatus { live: true, ..own("load", 0) }], all(&["load"]));
        let says = |hash: &str, now, said: Result<Option<Item>, &str>| {
            let said = said.map_err(String::from);
            Step::ItemLive { hash: Some(hash.into()), id: "load".into(), now, said }
        };
        step(&mut m, says("other", 0, text("no")), Origin::System);
        assert_eq!(m.status_items(0)[0].item, None, "of another text");
        step(&mut m, says("a", 0, text("41%")), Origin::System);
        let place = &m.status_items(9_000 * M)[0];
        assert_eq!((place.text(), place.dim, place.hover(|_| "x".into()).as_str()), ("41%", false, "load\u{301}!"));
        step(&mut m, says("a", 1, Err("it froze")), Origin::System);
        assert!(m.status_items(1)[0].dim && !m.status_items(1)[0].off);
        step(&mut m, Step::ItemOff { hash: Some("a".into()), id: "load".into() }, Origin::System);
        assert!(m.status_items(1)[0].off && m.status_items(1)[0].hover(|_| "x".into()).ends_with("try again"));
        let click = || Step::ItemClick { id: "load".into(), axis: Axis::Down };
        assert_eq!(
            step(&mut m, click(), Origin::Socket).iter().filter(|e| matches!(e, Effect::ConfigTsAgain { .. })).count(),
            0
        );
        assert_eq!(step(&mut m, click(), Origin::User), [Effect::ConfigTsAgain { id: "load".into(), built_in: false }]);
        assert!(!m.status_items(1)[0].off);
        step(&mut m, Step::ItemOff { hash: Some("a".into()), id: "load".into() }, Origin::System);
        save(&mut m, "b", vec![OwnStatus { live: true, ..own("load", 0) }]);
        assert!(!m.status_items(1)[0].off, "a save is tried");
    }

    /// Ours is last, runs with no yes and with no file of theirs, goes first, and gives way to one of theirs, with none of its words.
    #[test]
    fn a_built_in_one_is_live_alone_last_and_gives_way_to_theirs() {
        let mut m = Model::default();
        let live = |id: &str| OwnStatus { live: true, ..own(id, 0) };
        let statuses = vec![own("timed", M), live("load"), live("more")];
        let ours = Registered { statuses, ..Registered::default() };
        step(&mut m, Step::BuiltIn { of: None, said: Ok(ours) }, Origin::System);
        let ids = |m: &Model| -> Vec<(String, bool, bool)> {
            m.status_items(0).iter().map(|place| (place.own.id.clone(), place.built_in, place.waits)).collect()
        };
        assert_eq!(ids(&m), [("load".into(), true, false)], "not a timed one, which could run a program");
        assert_eq!(m.items_live(0), [(None, vec!["load".into()])]);
        assert_eq!(m.item_next(0, 0), None);
        let said = Ok(Some(Item { text: "41%".into(), hover: Some(String::new()), ..Item::default() }));
        step(&mut m, Step::ItemLive { hash: None, id: "load".into(), now: 0, said }, Origin::System);
        assert_eq!(m.status_items(0)[0].text(), "41%");
        assert_eq!(m.status_items(0)[0].hover(|_| String::new()), "load\u{301}!", "no empty line for no hover");
        let read = Step::Read {
            file: Some("a".into()),
            on: Some("a".into()),
            reloads: true,
            saved: false,
            items: Allowed::All,
        };
        step(&mut m, read, Origin::System);
        let said = Ok(Registered { statuses: vec![own("x", M), own("y", M)], ..Registered::default() });
        step(&mut m, Step::Ran { hash: "a".into(), said, taken: vec![] }, Origin::System);
        assert_eq!(ids(&m).last(), Some(&("load".into(), true, false)));
        assert_eq!(m.items_live(1), [], "the first to go");
        assert_eq!(m.item_next(1, 0).map(|(_, id)| id), Some("x"), "theirs have their room");
        save(&mut m, "b", vec![live("load")]);
        assert_eq!(ids(&m), [("load".into(), false, true)], "theirs waits for its yes");
        assert_eq!(m.status_items(0)[0].item, None);
        m.update(Action::SetFeatures { features: crate::features::Features::default() }.sent_by(Origin::System));
        assert_eq!(ids(&m), []);
    }

    #[test]
    fn parts_are_cut_take_the_items_tone_for_their_own_and_lose_both_once_it_fails() {
        let part = |text: &str, tone| Part { text: text.into(), tone, dots: vec![7; 99] };
        let given = Item {
            text: "no".into(),
            parts: [vec![part("CPU\n9%", Some(Tone::Error)), part("GPU", None)], vec![part("x", None); 9]].concat(),
            tone: Some(Tone::Warning),
            ..Item::default()
        };
        let item = cleaned(given);
        assert_eq!((item.parts.len(), item.parts[0].dots.len()), (PARTS, DOTS));
        assert!(item.text.starts_with("CPU 9% · GPU · x"), "{}", item.text);
        let wide = cleaned(Item { text: "9".repeat(90), ..Item::default() });
        assert_eq!(wide.text.len(), 90, "the widest place is filled");
        let of = own("a", 0);
        let mut place = Place {
            own: &of,
            built_in: false,
            waits: false,
            item: Some(&item),
            dim: false,
            stale: false,
            failed: None,
            off: false,
            read: None,
        };
        let tones = |place: &Place| place.parts().take(2).map(|(_, tone)| tone).collect::<Vec<_>>();
        assert_eq!(tones(&place), [Some(Tone::Error), Some(Tone::Warning)]);
        place.dim = true;
        assert_eq!(tones(&place), [None, None]);
    }

    #[test]
    fn what_a_run_says_is_cut_and_a_fifth_has_no_place() {
        let long = OwnStatus { every: 1, chars: 200, title: "x\n".repeat(99), ..own("a", 0) };
        let kept = registered(vec![long; 6]);
        assert_eq!((kept.len(), kept[0].every, kept[0].chars), (MOST, LEAST_EVERY, 24));
        assert_eq!(registered(vec![OwnStatus { live: true, ..own("a", 5) }])[0].every, 0);
        assert!(kept[0].title.chars().count() <= TITLE + 1 && !kept[0].title.contains('\n'));
        assert_eq!([30_000, 5 * M, 120 * M].map(every), ["every 30s", "every 5m", "every 2h"]);
    }
}
