//! Layers of the code city that `config.ts`, or `config.builtins.ts`, registers (`cityLayer` in `taloplex.ts`). The file
//! gives pins, or heat; Taloplex draws them. Off until the user picks one, for one checkout, until Taloplex quits. It is read as it
//! is picked, on Refresh and once `config.ts` is another. A repository's own `.ottospace/config.ts` gives some too, in its
//! cities alone (`RepoFile`). Titles, pins and links are never in the state. Design:
//! `docs/ai/code-city/layers/plan.md`.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde::Deserialize;

use super::config_ts::Step;
use super::own_sections::{self, TEXT, TITLE, Tone};
use super::{Action, Effect, Model};
use crate::PaneId;
use crate::atlas::Atlas;
use crate::ax::truncate;
use crate::layout::Axis;
use crate::links::Target;
use crate::spoken::one_line;
use crate::viewer::Lines;

/// The most layers and pins kept: what a run says is input.
const MOST: usize = 8;
const MOST_PINS: usize = 500;
const MOST_HEATS: usize = 20_000;
/// The most buttons a layer has on its line.
const MOST_ACTIONS: usize = 2;

/// A layer as registered.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct OwnLayer {
    pub title: String,
    /// It gives heat, not pins: a ground, one at most in a city.
    #[serde(default)]
    pub heat: bool,
    /// The names of its buttons (`actions`): the user presses one by its place, and it runs by its name.
    #[serde(default)]
    pub actions: Vec<String>,
    /// The folder of the one repository it is for (`forRepo`): in no other's cities.
    #[serde(default)]
    pub repo: Option<String>,
}

/// A pin as `pins` gives it, or a heat (`value` its own, no `tone` or `url`), then cleaned: its `path` from the checkout's top.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Pin {
    pub path: String,
    pub line: Option<u32>,
    pub title: Option<String>,
    pub hover: Option<String>,
    pub tone: Option<Tone>,
    /// How large it is beside the others.
    pub value: Option<f64>,
    /// The `https` page a click opens in place of the file.
    pub url: Option<String>,
}

/// A read's heat by file, as a city colours its buildings.
#[derive(Debug, Default, PartialEq)]
pub struct Heat {
    pub files: HashMap<String, Warm>,
}

impl Heat {
    /// The file with an id of `plan`, there with `/` after it if a folder has its name.
    pub fn of(&self, id: &str) -> Option<&Warm> {
        self.files.get(id.trim_end_matches('/'))
    }

    /// The hottest of the files in `plan`, and its share: one that is not there dims none of the others. None if no
    /// file there is over 0.
    pub fn hottest<'a>(&self, plan: &'a Atlas) -> Option<(&'a str, f64)> {
        let files = plan.places.iter().filter(|place| !place.group);
        let hot = files.filter_map(|place| Some((place.id.trim_end_matches('/'), self.of(&place.id)?.share)));
        hot.filter(|(_, share)| *share > 0.).max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(a.0)))
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Warm {
    /// Its heats' sum, as a share of the largest single heat.
    pub share: f64,
    /// Its layer and its hottest, as a hover says them: `Trace: parse 120 ms (line 40) +2`.
    pub said: String,
}

/// A layer that is there now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown<'a> {
    /// Its title's number, the same for as long as Taloplex runs.
    pub id: u16,
    pub layer: &'a OwnLayer,
    pub built_in: bool,
    /// The folder of the repository whose own file it is of.
    pub repo: Option<&'a str>,
}

/// A repository's own `.ottospace/config.ts`. One that fails keeps the layers it had, which read nothing until it is right:
/// a save halfway turns none off.
#[derive(Debug)]
struct RepoFile {
    hash: String,
    /// What this text said, once it ran.
    ran: Option<Result<(), String>>,
    layers: Vec<OwnLayer>,
}

/// A layer picked for a checkout.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct On {
    /// The read it waits for, or had last: another's answer is dropped.
    ask: u64,
    pub reading: bool,
    /// It was picked as one that gives heat.
    ground: bool,
    /// The text of `config.ts` it was read from; none: a built-in one.
    hash: Option<String>,
    /// Those of the last read that did not fail, which one that number is, and when it ended (ms).
    pub pins: Arc<Vec<Pin>>,
    pub read: u64,
    pub read_at: Option<u64>,
    /// `pins` as heat, of a layer that gave it.
    pub heat: Option<Arc<Heat>>,
    /// Why the last read failed.
    pub failed: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct OwnLayers {
    /// Each layer's `named`, its number its place.
    titles: Vec<String>,
    /// By the repository's folder: those whose city was on show.
    repos: BTreeMap<String, RepoFile>,
    /// By checkout and layer.
    on: BTreeMap<(String, u16), On>,
    asks: u64,
}

/// What a layer's number is of: a repository's `Errors` is not yours. No title has a line's end.
fn named(title: &str, repo: Option<&str>) -> String {
    repo.map_or_else(|| title.into(), |repo| format!("{title}\n{repo}"))
}

/// `all` as kept: the first `MOST`, cut and on one line.
pub(super) fn registered(all: Vec<OwnLayer>) -> Vec<OwnLayer> {
    let named = |text: String| truncate(&one_line(&text), TITLE);
    let kept = |own: OwnLayer| OwnLayer {
        title: named(own.title),
        actions: own.actions.into_iter().take(MOST_ACTIONS).map(named).collect(),
        ..own
    };
    all.into_iter().take(MOST).map(kept).collect()
}

/// `pins` cleaned, for the checkout at `folder`: a full path is cut to it, one outside it stays, and is in no city.
/// None of them if a link is one no click may open.
fn cleaned(pins: Vec<Pin>, folder: &str, heat: bool) -> Result<Vec<Pin>, String> {
    let sound = |pin: &Pin| pin.value.is_some_and(|value| value.is_finite() && value >= 0.);
    let clean = |pin: Pin| {
        if heat && !sound(&pin) {
            return Err(format!("the heat of {}: its value is not a number from 0", pin.path));
        }
        let url = match pin.url.as_deref() {
            Some(url) => Some(secure(url).ok_or_else(|| format!("a pin of {}: its url cannot be opened", pin.path))?),
            None => None,
        };
        Ok(Pin {
            path: crate::city_shell::path(&pin.path, folder, "").unwrap_or(pin.path),
            line: pin.line.filter(|line| *line > 0),
            title: pin.title.map(|text| truncate(&one_line(&text), TITLE)).filter(|text| !text.is_empty()),
            hover: pin.hover.map(|text| own_sections::lines_of(&text)),
            tone: pin.tone,
            value: pin.value.filter(|value| value.is_finite() && *value >= 0.),
            url,
        })
    };
    pins.into_iter().take(if heat { MOST_HEATS } else { MOST_PINS }).map(clean).collect()
}

/// `all`, cleaned, by file.
fn heat_of(all: &[Pin], layer: &str) -> Heat {
    // As shares of the largest: a sum of any stays finite.
    let value = |pin: &Pin| pin.value.unwrap_or_default();
    let largest = all.iter().map(value).fold(0., f64::max).max(f64::MIN_POSITIVE);
    let mut files: HashMap<&str, (f64, &Pin, usize)> = HashMap::new();
    for pin in all {
        let (sum, hottest, more) = files.entry(&pin.path).or_insert((0., pin, 0));
        *sum += value(pin) / largest;
        *more += 1;
        if value(pin) > value(hottest) {
            *hottest = pin;
        }
    }
    let warm = |(path, (share, pin, count)): (&str, (f64, &Pin, usize))| {
        let name = pin.title.clone().unwrap_or_else(|| truncate(&value(pin).to_string(), 12));
        let line = pin.line.map(|line| format!(" (line {line})")).unwrap_or_default();
        let more = if count > 1 { format!(" +{}", count - 1) } else { String::new() };
        (path.to_string(), Warm { share, said: format!("{layer}: {name}{line}{more}") })
    };
    Heat { files: files.into_iter().map(warm).collect() }
}

/// `url` as a click opens it, if it is an `https` page.
fn secure(url: &str) -> Option<String> {
    let https = url.get(..8).is_some_and(|start| start.eq_ignore_ascii_case("https://"));
    match crate::links::target(url, None).filter(|_| https)? {
        Target::Web(url) => Some(url),
        _ => None,
    }
}

impl Model {
    /// The layers there are now, as `own_sections`, then each repository's own.
    pub fn own_layers(&self) -> Vec<Shown<'_>> {
        let (theirs, ours) = (self.config_ts_layers(), self.config_ts_layers_built_in());
        let id = |own: &OwnLayer, repo: Option<&str>| {
            let name = named(&own.title, repo);
            self.own_layers.titles.iter().position(|known| *known == name).and_then(|at| u16::try_from(at).ok())
        };
        let placed = own_sections::placed(theirs, ours, |a, b| a.title == b.title)
            .filter_map(|(layer, built_in)| Some(Shown { id: id(layer, None)?, layer, built_in, repo: None }));
        let repos = self.own_layers.repos.iter().flat_map(|(repo, file)| {
            let repo = Some(repo.as_str());
            file.layers
                .iter()
                .filter_map(move |layer| Some(Shown { id: id(layer, repo)?, layer, built_in: false, repo }))
        });
        placed.chain(repos).collect()
    }

    /// The listed repository the checkout at `folder` is of.
    pub fn layers_repo(&self, folder: &str) -> Option<&crate::repos::Repo> {
        self.repos.iter().find(|repo| super::worktrees::paths(repo).any(|path| path == folder))
    }

    /// Why the own file of the repository of `folder` fails now, and that file.
    pub fn repo_layers_failed(&self, folder: &str) -> Option<(String, &str)> {
        let repo = self.layers_repo(folder)?;
        let why = self.own_layers.repos.get(&repo.path)?.ran.as_ref()?.as_ref().err()?;
        Some((format!("{}/.ottospace/config.ts", repo.path), why))
    }

    /// The text `own` is of, as it is now (none: built in), and what that said as it ran: none yet.
    fn layer_text(&self, own: &Shown<'_>) -> (Option<String>, Option<Result<(), String>>) {
        match own.repo.map(|repo| &self.own_layers.repos[repo]) {
            Some(file) => (Some(file.hash.clone()), file.ran.clone()),
            None if own.built_in => (None, Some(Ok(()))),
            None => (self.config_ts.on.clone(), (!self.config_ts_pending()).then_some(Ok(()))),
        }
    }

    /// Those of the cities of the checkout at `folder`: not one for another repository.
    pub fn own_layers_at(&self, folder: &str) -> Vec<Shown<'_>> {
        let of = self.layers_repo(folder);
        let here = |own: &Shown<'_>| {
            own.repo.or(own.layer.repo.as_deref()).is_none_or(|only| of.is_some_and(|of| of.path == only))
        };
        self.own_layers().into_iter().filter(here).collect()
    }

    pub fn own_layer(&self, id: u16) -> Option<Shown<'_>> {
        self.own_layers().into_iter().find(|own| own.id == id)
    }

    /// Those picked for the checkout at `folder`, in the menu's order.
    pub fn city_layers_on(&self, folder: &str) -> Vec<(Shown<'_>, &On)> {
        let on = |own: Shown<'_>| self.own_layers.on.get(&(folder.to_string(), own.id));
        self.own_layers_at(folder).into_iter().filter_map(|own| Some((own, on(own)?))).collect()
    }

    pub(crate) fn city_layer_on(&self, folder: &str, id: u16) -> Option<&On> {
        let here = self.own_layers_at(folder).iter().any(|own| own.id == id);
        self.own_layers.on.get(&(folder.to_string(), id)).filter(|_| here)
    }

    /// The heat that colours the city of `folder`, once read, in place of the ground picked for every city.
    pub fn city_heat(&self, folder: &str) -> Option<&Arc<Heat>> {
        self.city_layers_on(folder).into_iter().find_map(|(_, on)| on.heat.as_ref())
    }

    /// A layer that gives heat is on there, read or not.
    pub(crate) fn city_heated(&self, folder: &str) -> bool {
        self.city_layers_on(folder).iter().any(|(_, on)| on.ground)
    }

    /// Turns off the heat in the city of `folder`: another ground is picked there.
    pub(crate) fn city_heat_off(&mut self, folder: &str) {
        self.own_layers.on.retain(|(at, _), on| at != folder || !on.ground);
    }

    pub(super) fn own_layer_step(&mut self, step: Step, effects: &mut Vec<Effect>) {
        match step {
            Step::Layer { folder, layer } => {
                let on = self.own_layers.on.remove(&(folder.clone(), layer)).is_some();
                if !on && self.own_layers_at(&folder).iter().any(|own| own.id == layer) {
                    if self.own_layer(layer).is_some_and(|own| own.layer.heat) {
                        self.city_heat_off(&folder);
                    }
                    self.layer_read(folder, layer, None, effects);
                }
            }
            Step::LayerRefresh { folder, layer } if self.city_layer_on(&folder, layer).is_some() => {
                self.layer_read(folder, layer, None, effects)
            }
            Step::LayerAct { folder, layer, action } if self.city_layer_on(&folder, layer).is_some() => {
                let named = self.own_layer(layer).and_then(|own| own.layer.actions.get(usize::from(action)).cloned());
                if named.is_some() {
                    self.layer_read(folder, layer, named, effects);
                }
            }
            Step::LayerPins { ask, now, said } => {
                // Off since, asked again or of a text no longer on: another answer is on its way, or none is wanted.
                let waits = |on: &On| on.reading && on.ask == ask;
                let asked = self.own_layers.on.iter().find(|(_, on)| waits(on));
                let Some((own, hash)) = asked.and_then(|((_, id), on)| Some((self.own_layer(*id)?, &on.hash))) else {
                    return;
                };
                if self.layer_text(&own).0 != *hash {
                    return;
                }
                let heat = own.layer.heat.then(|| own.layer.title.clone());
                let Some(((folder, _), on)) = self.own_layers.on.iter_mut().find(|(_, on)| waits(on)) else {
                    return;
                };
                on.reading = false;
                match said.and_then(|pins| cleaned(pins, folder, heat.is_some())) {
                    Ok(pins) => {
                        on.heat = heat.map(|title| Arc::new(heat_of(&pins, &title)));
                        on.pins = Arc::new(pins);
                        (on.read, on.read_at, on.failed) = (ask, Some(now), None);
                    }
                    Err(why) => on.failed = Some(truncate(&one_line(&why), TEXT)),
                }
            }
            Step::RepoRead { repo, hash } => match hash {
                // Not listed by now, or as it was.
                Some(_) if !self.repos.iter().any(|of| of.path == repo) => {}
                Some(hash) if self.own_layers.repos.get(&repo).is_some_and(|file| file.hash == hash) => {}
                Some(hash) => {
                    let layers = self.own_layers.repos.remove(&repo).map(|file| file.layers).unwrap_or_default();
                    let file = RepoFile { hash: hash.clone(), ran: None, layers };
                    self.own_layers.repos.insert(repo.clone(), file);
                    effects.push(Effect::ConfigTsRepo { repo, hash });
                }
                None => drop(self.own_layers.repos.remove(&repo)),
            },
            Step::RepoRan { repo, hash, said } => {
                let Some(file) = self.own_layers.repos.get_mut(&repo).filter(|file| file.hash == hash) else { return };
                file.ran = Some(match said {
                    // In no other repository's city, whatever it says.
                    Ok(all) => {
                        file.layers = registered(all).into_iter().map(|own| OwnLayer { repo: None, ..own }).collect();
                        Ok(())
                    }
                    Err(why) => Err(truncate(&one_line(&why), TEXT)),
                });
            }
            Step::PinOpen { folder, layer, read, pin, browser, beside } => {
                // Read again since it was drawn: the pin at that place may be another.
                let on = self.city_layer_on(&folder, layer).filter(|on| on.read == read);
                let Some(pin) = on.and_then(|on| on.pins.get(pin)) else { return };
                match &pin.url {
                    Some(url) => self.link_open(url.clone(), None, browser, Axis::Right, effects),
                    None => {
                        let at = pin.line.map(|line| Lines { first: line, last: line });
                        let path = format!("{folder}/{}", pin.path);
                        if crate::viewer::sound(&path) {
                            self.open_file(path, Axis::Right, beside, false, at, false, effects);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Asks for the pins of `layer`, its button `action` run first, in the city of `folder`: those it has stay
    /// until it answers.
    fn layer_read(&mut self, folder: String, layer: u16, action: Option<String>, effects: &mut Vec<Effect>) {
        let Some(own) = self.own_layer(layer) else { return };
        let (hash, ran) = self.layer_text(&own);
        // A text that has not said yet what it registers is not asked: `own_layers_settle` is, once it has.
        let (title, heat, repo) = (own.layer.title.clone(), own.layer.heat, own.repo.map(String::from));
        let Some(ran) = ran else {
            // Picked by then, it is on: of no text yet.
            let on = self.own_layers.on.entry((folder, layer)).or_default();
            (on.hash, on.ground, on.reading) = (None, heat, true);
            return;
        };
        if let Err(why) = ran {
            let on = self.own_layers.on.entry((folder, layer)).or_default();
            (on.hash, on.ground, on.reading, on.failed) = (hash, heat, false, Some(why));
            return;
        }
        self.own_layers.asks += 1;
        let ask = self.own_layers.asks;
        let on = self.own_layers.on.entry((folder.clone(), layer)).or_default();
        (on.ask, on.reading, on.hash, on.ground) = (ask, true, hash.clone(), heat);
        effects.push(Effect::ConfigTsPins { hash, repo, title, folder, ask, action });
    }

    /// After what is registered changed: numbers for new titles, those gone off, and those of another text read again.
    pub(super) fn own_layers_settle(&mut self, effects: &mut Vec<Effect>) {
        // One no longer listed, or `config_ts` off.
        let listed = self.features.on(crate::features::Feature::ConfigTs);
        let repos = &self.repos;
        self.own_layers.repos.retain(|path, _| listed && repos.iter().any(|repo| repo.path == *path));
        let all = self.config_ts_layers().iter().chain(self.config_ts_layers_built_in());
        let mut new: Vec<String> = all.map(|own| own.title.clone()).collect();
        for (repo, file) in &self.own_layers.repos {
            new.extend(file.layers.iter().map(|own| named(&own.title, Some(repo))));
        }
        own_sections::number(&mut self.own_layers.titles, new);
        // One that gives another kind now is off too: heat takes a ground's place, by the user's pick alone.
        let heat: BTreeMap<u16, bool> = self.own_layers().iter().map(|own| (own.id, own.layer.heat)).collect();
        // And one for another repository now.
        let here = |(folder, id): &&(String, u16)| self.city_layer_on(folder, *id).is_some();
        let here: Vec<_> = self.own_layers.on.keys().filter(here).cloned().collect();
        self.own_layers.on.retain(|at, on| here.contains(at) && heat.get(&at.1) == Some(&on.ground));
        let now: BTreeMap<u16, _> = self.own_layers().iter().map(|own| (own.id, self.layer_text(own).0)).collect();
        let other = |(at, on): (&(String, u16), &On)| (now.get(&at.1) != Some(&on.hash)).then(|| at.clone());
        let again: Vec<(String, u16)> = self.own_layers.on.iter().filter_map(other).collect();
        for (folder, layer) in again {
            self.layer_read(folder, layer, None, effects);
        }
    }

    /// A click on the pins `pins` of a layer, drawn as one: the menu of them, or the one's own act.
    pub fn city_pins_click(
        &self,
        at: super::city::At,
        folder: &str,
        layer: u16,
        read: u64,
        pins: &[usize],
        browser: bool,
    ) -> Option<Action> {
        match *pins {
            [] => None,
            [pin] => {
                let (folder, beside) = (folder.into(), pane_of(at));
                Some(Action::ConfigTs(Step::PinOpen { folder, layer, read, pin, browser, beside }))
            }
            _ => {
                let row = crate::row_menu::MenuOf::CityPins { at, layer, read, pins: pins.to_vec(), browser };
                Some(Action::RowMenu { row, dots: None, keys: false })
            }
        }
    }
}

/// The pane a city at `at` is in: a pin's file opens there, as a building's.
pub(crate) fn pane_of(at: super::city::At) -> Option<PaneId> {
    match at {
        super::city::At::Pane(pane) => Some(pane),
        _ => None,
    }
}

impl Pin {
    /// What it is called: its title, else its file's name.
    pub fn name(&self) -> &str {
        self.title.as_deref().unwrap_or_else(|| self.path.rsplit('/').next().unwrap_or(&self.path))
    }

    /// Its file, and line.
    pub fn place(&self) -> String {
        self.line.map_or_else(|| self.path.clone(), |line| format!("{}:{line}", self.path))
    }

    /// Its name among `all`, drawn as one with it: its place too where another has the name.
    pub fn told<'a>(&self, all: impl Iterator<Item = &'a Pin>) -> String {
        match all.filter(|other| other.name() == self.name()).nth(1) {
            Some(_) => format!("{} · {}", self.name(), self.place()),
            None => self.name().into(),
        }
    }

    /// The host its link opens.
    pub fn host(&self) -> Option<&str> {
        self.url.as_deref()?.get(8..)?.split(['/', '?', '#']).next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::config_ts::Registered;
    use crate::model::{Kind, Origin, city::At};
    use crate::row_menu::{Item, MenuOf};

    const DIR: &str = "/code/app";

    fn step(m: &mut Model, step: Step) -> Vec<Effect> {
        m.update(Action::ConfigTs(step).sent_by(Origin::System))
    }

    fn user(m: &mut Model, step: Step) -> Vec<Effect> {
        m.update(Action::ConfigTs(step).sent_by(Origin::User))
    }

    /// `config.ts` on, with these layers.
    fn on(m: &mut Model, hash: &str, titles: &[&str]) -> Vec<Effect> {
        step(
            m,
            Step::Read {
                file: Some(hash.into()),
                on: Some(hash.into()),
                reloads: false,
                saved: true,
                items: Default::default(),
            },
        );
        let layers = titles
            .iter()
            .map(|title| OwnLayer { title: title.to_string(), heat: title.starts_with("Trace"), ..OwnLayer::default() })
            .collect();
        let said = Ok(Registered { layers, ..Registered::default() });
        step(m, Step::Ran { hash: hash.into(), said, taken: vec![] })
    }

    fn pick(m: &mut Model) -> Vec<Effect> {
        user(m, Step::Layer { folder: DIR.into(), layer: 0 })
    }

    fn answer(m: &mut Model, ask: u64, said: Result<&str, &str>) {
        let said = said.map(|json| serde_json::from_str(json).unwrap()).map_err(String::from);
        step(m, Step::LayerPins { ask, now: 7, said });
    }

    fn read(hash: &str, ask: u64) -> [Effect; 1] {
        [Effect::ConfigTsPins {
            hash: Some(hash.into()),
            repo: None,
            title: "Sentry".into(),
            folder: DIR.into(),
            ask,
            action: None,
        }]
    }

    fn held(m: &Model) -> &On {
        m.city_layer_on(DIR, 0).unwrap()
    }

    #[test]
    fn a_layer_is_off_until_the_user_picks_it_for_one_checkout() {
        let mut m = Model::default();
        assert!(on(&mut m, "a", &["Sentry"]).is_empty() && m.city_layers_on(DIR).is_empty(), "nothing is read");
        for origin in [Origin::Socket, Origin::System] {
            for act in [
                Step::Layer { folder: DIR.into(), layer: 0 },
                Step::LayerRefresh { folder: DIR.into(), layer: 0 },
                Step::LayerAct { folder: DIR.into(), layer: 0, action: 0 },
                Step::PinOpen { folder: DIR.into(), layer: 0, read: 0, pin: 0, browser: true, beside: None },
            ] {
                assert_eq!(m.refusal(&Action::ConfigTs(act), origin), Some(crate::city_layers::USERS_ALONE));
            }
        }
        assert_eq!(pick(&mut m), read("a", 1));
        assert!(m.city_layers_on("/code/other").is_empty());
        assert!(pick(&mut m).is_empty() && m.city_layers_on(DIR).is_empty(), "picked again: off");
        answer(&mut m, 1, Ok(r#"[{"path": "a.rs"}]"#));
        assert!(m.city_layers_on(DIR).is_empty(), "a late answer turns nothing on");
        assert!(user(&mut m, Step::LayerRefresh { folder: DIR.into(), layer: 0 }).is_empty());
    }

    #[test]
    fn pins_are_cleaned_and_a_failure_or_a_late_answer_keeps_those_there() {
        let mut m = Model::default();
        on(&mut m, "a", &["Sentry"]);
        pick(&mut m);
        answer(
            &mut m,
            1,
            Ok(r#"[{"path": "/code/app/src/a.rs", "line": 4, "title": "12\nerrors", "tone": "error", "value": 12,
                "url": "https://a.example/1"},
                {"path": "/code/app-2/b.rs", "line": 0, "value": -1},
                {"path": "./src//c.rs"}]"#),
        );
        let pins = held(&m).pins.clone();
        assert_eq!(
            (pins[0].path.as_str(), pins[0].name(), pins[0].host()),
            ("src/a.rs", "12 errors", Some("a.example"))
        );
        assert_eq!((pins[1].path.as_str(), pins[1].line, pins[1].value), ("/code/app-2/b.rs", None, None));
        assert_eq!((pins[2].path.as_str(), pins[2].name(), pins[2].host()), ("src/c.rs", "c.rs", None));
        let again = Step::LayerRefresh { folder: DIR.into(), layer: 0 };
        assert_eq!((user(&mut m, again.clone()), user(&mut m, again)), (read("a", 2).to_vec(), read("a", 3).to_vec()));
        answer(&mut m, 2, Ok("[]"));
        assert!(held(&m).reading && held(&m).pins.len() == 3, "asked again since");
        answer(&mut m, 3, Err("no\ntoken"));
        assert_eq!((held(&m).failed.as_deref(), held(&m).pins.len(), held(&m).read), (Some("no token"), 3, 1));
        let many = format!("[{}]", vec![r#"{"path": "a.rs"}"#; MOST_PINS + 1].join(","));
        user(&mut m, Step::LayerRefresh { folder: DIR.into(), layer: 0 });
        answer(&mut m, 4, Ok(&many));
        assert_eq!((held(&m).pins.len(), &held(&m).failed), (MOST_PINS, &None));
        // A link no click may open fails the read: it is not quietly the file's.
        for (ask, url) in [(5, "http://a.example"), (6, "javascript:alert(1)"), (7, "https://a.example/a%20b")] {
            user(&mut m, Step::LayerRefresh { folder: DIR.into(), layer: 0 });
            answer(&mut m, ask, Ok(&format!(r#"[{{"path": "c.rs", "url": "{url}"}}]"#)));
            assert_eq!(held(&m).failed.as_deref(), Some("a pin of c.rs: its url cannot be opened"));
            assert_eq!(held(&m).pins.len(), MOST_PINS);
        }
    }

    #[test]
    fn another_text_reads_it_again_and_one_without_it_turns_it_off() {
        let mut m = Model::default();
        on(&mut m, "a", &["Sentry"]);
        pick(&mut m);
        answer(&mut m, 1, Ok(r#"[{"path": "a.rs"}]"#));
        step(
            &mut m,
            Step::Read {
                file: Some("b".into()),
                on: Some("a".into()),
                reloads: true,
                saved: true,
                items: Default::default(),
            },
        );
        let layers = vec![OwnLayer { title: "Sentry".into(), ..OwnLayer::default() }];
        let said = Ok(Registered { layers, ..Registered::default() });
        let effects = step(&mut m, Step::Tried { hash: "b".into(), said, taken: vec![] });
        assert!(effects.contains(&read("b", 2)[0]), "{effects:?}");
        assert_eq!(held(&m).pins.len(), 1, "those before stay");
        // Undone: the text before, once it has said what it registers.
        step(
            &mut m,
            Step::Read {
                file: Some("a".into()),
                on: Some("a".into()),
                reloads: true,
                saved: true,
                items: Default::default(),
            },
        );
        assert_eq!(m.city_layers_on(DIR).len(), 1);
        // What the undone one says by then is dropped.
        answer(&mut m, 2, Ok("[]"));
        assert!(held(&m).reading && held(&m).pins.len() == 1);
        assert_eq!(on(&mut m, "a", &["Sentry"]).last(), Some(&read("a", 3)[0]));
        on(&mut m, "c", &[]);
        assert!(m.city_layers_on(DIR).is_empty() && m.own_layers().is_empty());
    }

    #[test]
    fn a_button_runs_for_a_layer_that_is_on_and_its_answer_is_a_read() {
        let mut m = Model::default();
        step(
            &mut m,
            Step::Read {
                file: Some("a".into()),
                on: Some("a".into()),
                reloads: false,
                saved: true,
                items: Default::default(),
            },
        );
        let actions = ["Choose\ntrace…", "Clear", "One too many"].map(String::from).to_vec();
        let layers = vec![OwnLayer { title: "Sentry".into(), actions, ..OwnLayer::default() }];
        let said = Ok(Registered { layers, ..Registered::default() });
        step(&mut m, Step::Ran { hash: "a".into(), said, taken: vec![] });
        assert_eq!(m.own_layer(0).unwrap().layer.actions, ["Choose trace…", "Clear"]);
        let act = |m: &mut Model, action| user(m, Step::LayerAct { folder: DIR.into(), layer: 0, action });
        assert!(act(&mut m, 0).is_empty(), "off");
        pick(&mut m);
        let ran = Effect::ConfigTsPins {
            hash: Some("a".into()),
            repo: None,
            title: "Sentry".into(),
            folder: DIR.into(),
            ask: 2,
            action: Some("Clear".into()),
        };
        assert_eq!((act(&mut m, 1), act(&mut m, 2)), (vec![ran], vec![]));
        // The read it was picked with is late: the one after the button counts.
        answer(&mut m, 1, Ok("[]"));
        assert!(held(&m).reading);
        answer(&mut m, 2, Ok(r#"[{"path": "a.rs"}]"#));
        assert_eq!((held(&m).reading, held(&m).pins.len()), (false, 1));
    }

    #[test]
    fn a_layer_for_one_repository_is_in_its_checkouts_alone() {
        let mut m = Model::default();
        let of = |path: &str| crate::repos::Repo {
            name: "app".into(),
            path: path.into(),
            branch: None,
            worktrees: vec![crate::repos::Worktree {
                name: "fix".into(),
                path: format!("{path}-fix"),
                branch: None,
                locked: false,
            }],
        };
        m.update(Action::SetRepos { repos: vec![of(DIR), of("/else/app")] }.sent_by(Origin::System));
        let run = |m: &mut Model, hash: &str, repo: &str| {
            let (file, on) = (Some(hash.into()), Some(hash.into()));
            step(m, Step::Read { file, on, reloads: false, saved: true, items: Default::default() });
            let only = OwnLayer { title: "Mine".into(), repo: Some(repo.into()), ..OwnLayer::default() };
            let layers = vec![OwnLayer { title: "Sentry".into(), ..OwnLayer::default() }, only];
            let said = Ok(Registered { layers, ..Registered::default() });
            step(m, Step::Ran { hash: hash.into(), said, taken: vec![] })
        };
        run(&mut m, "a", DIR);
        let there = |m: &Model, dir: &str| m.own_layers_at(dir).iter().map(|own| own.id).collect::<Vec<_>>();
        assert_eq!((there(&m, DIR), there(&m, "/code/app-fix")), (vec![0, 1], vec![0, 1]), "its worktree too");
        assert_eq!((there(&m, "/else/app"), there(&m, "/code")), (vec![0], vec![0]));
        let pick = |m: &mut Model, dir: &str| user(m, Step::Layer { folder: dir.into(), layer: 1 });
        assert!(pick(&mut m, "/else/app").is_empty(), "nothing runs for another");
        assert_eq!(pick(&mut m, "/code/app-fix").len(), 1);
        // Another repository's checkout is there now: nothing of it is on.
        let mut moved = of("/else/app");
        moved.worktrees[0].path = "/code/app-fix".into();
        m.update(Action::SetRepos { repos: vec![moved] }.sent_by(Origin::System));
        assert!(m.city_layer_on("/code/app-fix", 1).is_none());
        m.update(Action::SetRepos { repos: vec![of(DIR), of("/else/app")] }.sent_by(Origin::System));
        assert!(m.city_layer_on("/code/app-fix", 1).is_some());
        // The file now says another repository: off where it was.
        assert!(run(&mut m, "b", "/else/app").is_empty());
        assert!(m.city_layer_on("/code/app-fix", 1).is_none());
    }

    #[test]
    fn a_repositorys_own_file_gives_its_cities_layers_and_one_that_fails_keeps_them() {
        let mut m = Model::default();
        let of = |path: &str| {
            let (name, path) = ("fix".into(), path.to_string());
            let tree = crate::repos::Worktree { name, path: format!("{path}-fix"), branch: None, locked: false };
            crate::repos::Repo { name: "app".into(), path, branch: None, worktrees: vec![tree] }
        };
        let list = |m: &mut Model, repos| m.update(Action::SetRepos { repos }.sent_by(Origin::System));
        list(&mut m, vec![of(DIR), of("/else/app")]);
        on(&mut m, "a", &["Sentry"]);
        let text = |m: &mut Model, hash: &str| step(m, Step::RepoRead { repo: DIR.into(), hash: Some(hash.into()) });
        let ran =
            |m: &mut Model, hash: &str, said| step(m, Step::RepoRan { repo: DIR.into(), hash: hash.into(), said });
        let layers = |titles: &[&str]| -> Result<Vec<OwnLayer>, String> {
            let own = |title: &&str| OwnLayer {
                title: title.to_string(),
                repo: Some("/else/app".into()),
                ..Default::default()
            };
            Ok(titles.iter().map(own).collect())
        };
        assert_eq!(text(&mut m, "r"), [Effect::ConfigTsRepo { repo: DIR.into(), hash: "r".into() }]);
        assert!(text(&mut m, "r").is_empty(), "once a text");
        ran(&mut m, "r", layers(&["Sentry", "Tests"]));
        let there = |m: &Model, dir: &str| -> Vec<_> {
            m.own_layers_at(dir).iter().map(|own| (own.id, own.layer.title.clone(), own.repo.is_some())).collect()
        };
        let all = vec![(0, "Sentry".into(), false), (1, "Sentry".into(), true), (2, "Tests".into(), true)];
        assert_eq!(there(&m, DIR), all, "yours is not replaced");
        assert_eq!((there(&m, "/code/app-fix"), there(&m, "/else/app").len()), (all, 1), "its worktree too");
        // Read for the worktree, by its repository's text.
        let tree = "/code/app-fix";
        let asked = |hash: &str, ask| Effect::ConfigTsPins {
            hash: Some(hash.into()),
            repo: Some(DIR.into()),
            title: "Tests".into(),
            folder: tree.into(),
            ask,
            action: None,
        };
        assert_eq!(user(&mut m, Step::Layer { folder: tree.into(), layer: 2 }), [asked("r", 1)]);
        answer(&mut m, 1, Ok(r#"[{"path": "a.rs"}]"#));
        let held = |m: &Model| m.city_layer_on(tree, 2).map(|on| (on.pins.len(), on.reading, on.failed.clone()));
        assert_eq!(held(&m), Some((1, false, None)));
        // Yours is another text: nothing of its is read.
        assert!(on(&mut m, "b", &["Sentry"]).is_empty());
        // A save halfway: it stays, says why, and reads nothing.
        text(&mut m, "s");
        assert!(user(&mut m, Step::LayerRefresh { folder: tree.into(), layer: 2 }).is_empty(), "not said yet");
        assert!(ran(&mut m, "s", Err("line 2:\nno".into())).is_empty());
        assert_eq!(held(&m), Some((1, false, Some("line 2: no".into()))));
        assert_eq!(m.repo_layers_failed(tree), Some(("/code/app/.ottospace/config.ts".into(), "line 2: no")));
        assert!(m.repo_layers_failed("/else/app").is_none());
        assert!(user(&mut m, Step::LayerRefresh { folder: tree.into(), layer: 2 }).is_empty());
        // Its row in the menu says why, and opens the file.
        m.update(Action::OpenRepo { path: DIR.into(), axis: Axis::Right }.sent_by(Origin::User));
        m.update(Action::Close { pane: None }.sent_by(Origin::User));
        let row = MenuOf::CityLayers(At::Tab(m.tabs[m.active].id));
        m.update(Action::RowMenu { row, dots: None, keys: false }.sent_by(Origin::User));
        let items = m.row_menu().unwrap().1.to_vec();
        assert_eq!(
            (items.last(), &*m.menu_label(Item::RepoConfig)),
            (Some(&Item::RepoConfig), "app: failed: line 2: no")
        );
        m.update(Action::RowMenuChoose { index: Some(items.len() - 1) }.sent_by(Origin::User));
        let opened = |kind: &Kind| matches!(kind, Kind::File { path, .. } if path == "/code/app/.ottospace/config.ts");
        assert!(m.panes.iter().any(|pane| opened(&pane.kind)));
        text(&mut m, "t");
        assert!(ran(&mut m, "s", layers(&[])).is_empty(), "late");
        assert_eq!(ran(&mut m, "t", layers(&["Tests"])), [asked("t", 2)]);
        answer(&mut m, 2, Ok("[]"));
        assert_eq!(held(&m), Some((0, false, None)));
        // Picked while a save has not said what it gives: read once it has.
        text(&mut m, "u");
        user(&mut m, Step::Layer { folder: tree.into(), layer: 2 });
        assert!(user(&mut m, Step::Layer { folder: tree.into(), layer: 2 }).is_empty());
        assert_eq!(held(&m), Some((0, true, None)));
        assert_eq!(ran(&mut m, "u", layers(&["Tests"])), [asked("u", 3)]);
        // Asked while a save has not, and the text before is back: read all the same.
        text(&mut m, "v");
        user(&mut m, Step::LayerRefresh { folder: tree.into(), layer: 2 });
        text(&mut m, "u");
        assert_eq!(ran(&mut m, "u", layers(&["Tests"])), [asked("u", 4)]);
        // Gone with its file, and with its repository.
        step(&mut m, Step::RepoRead { repo: DIR.into(), hash: None });
        assert!(held(&m).is_none() && there(&m, DIR).len() == 1);
        text(&mut m, "t");
        ran(&mut m, "t", layers(&["Tests"]));
        list(&mut m, vec![of("/else/app")]);
        assert!(held(&m).is_none() && there(&m, DIR).len() == 1);
        assert!(step(&mut m, Step::RepoRead { repo: DIR.into(), hash: Some("t".into()) }).is_empty(), "not listed");
    }

    #[test]
    fn heat_adds_up_by_file_and_names_its_hottest() {
        let mut m = Model::default();
        on(&mut m, "a", &["Trace"]);
        pick(&mut m);
        assert!(m.city_heated(DIR) && m.city_heat(DIR).is_none(), "none until it is read");
        answer(
            &mut m,
            1,
            Ok(r#"[{"path": "a.rs", "value": 1}, {"path": "/code/app/a.rs", "value": 3, "title": "parse", "line": 4},
                {"path": "b.rs", "value": 2}, {"path": "c.rs", "value": 0}]"#),
        );
        let heat = m.city_heat(DIR).unwrap().clone();
        let warm = |path: &str| (heat.files[path].share, heat.files[path].said.as_str());
        assert_eq!(warm("a.rs"), (4. / 3., "Trace: parse (line 4) +1"));
        assert_eq!((warm("b.rs"), warm("c.rs")), ((2. / 3., "Trace: 2"), (0., "Trace: 0")));
        let plan = |files: &[&str]| {
            let files: Vec<_> = files.iter().map(|path| (path.to_string(), 10)).collect();
            crate::atlas::atlas(&crate::atlas::repo(&files))
        };
        assert_eq!(heat.hottest(&plan(&["a.rs", "b.rs", "c.rs"])), Some(("a.rs", 4. / 3.)));
        assert_eq!(heat.hottest(&plan(&["b.rs", "c.rs"])), Some(("b.rs", 2. / 3.)), "of those in the city alone");
        assert_eq!(heat.hottest(&plan(&["c.rs", "d.rs"])), None);
        // A heat with no value, or one below 0, fails the read: those before stay.
        for (ask, bad) in [(2, r#"{"path": "b.rs"}"#), (3, r#"{"path": "b.rs", "value": -1}"#)] {
            user(&mut m, Step::LayerRefresh { folder: DIR.into(), layer: 0 });
            answer(&mut m, ask, Ok(&format!("[{bad}]")));
            assert_eq!(held(&m).failed.as_deref(), Some("the heat of b.rs: its value is not a number from 0"));
            assert_eq!(m.city_heat(DIR), Some(&heat));
        }
        // Nothing hot, and values whose sum is no number.
        for (ask, value, share) in [(4, "0", 0.), (5, "1e308", 3.)] {
            user(&mut m, Step::LayerRefresh { folder: DIR.into(), layer: 0 });
            let one = format!(r#"{{"path": "a.rs", "value": {value}}}"#);
            answer(&mut m, ask, Ok(&format!("[{one}, {one}, {one}]")));
            assert_eq!(m.city_heat(DIR).unwrap().files["a.rs"].share, share);
        }
    }

    #[test]
    fn heat_is_the_ground_of_one_city_alone() {
        let mut m = Model::default();
        on(&mut m, "a", &["Trace", "Trace 2", "Sentry"]);
        let at = At::Rail;
        for layer in [2, 0, 1] {
            user(&mut m, Step::Layer { folder: DIR.into(), layer });
        }
        user(&mut m, Step::Layer { folder: "/code/other".into(), layer: 0 });
        let ids = |m: &Model, folder| m.city_layers_on(folder).iter().map(|(own, _)| own.id).collect::<Vec<_>>();
        assert_eq!((ids(&m, DIR), ids(&m, "/code/other")), (vec![1, 2], vec![0]), "one heat, beside the pins");
        m.city_heat_off(DIR);
        assert_eq!((ids(&m, DIR), ids(&m, "/code/other")), (vec![2], vec![0]));
        // Its menu's own grounds are the settings' again once it is off.
        assert!(!m.menu_items(&MenuOf::CityLayers(at)).is_empty());
        // Pins that give heat in another text go off: the heat picked stays the ground.
        for layer in [0, 2] {
            m.own_layers.on.remove(&(DIR.into(), layer));
            user(&mut m, Step::Layer { folder: DIR.into(), layer });
        }
        let text = |m: &mut Model, hash: &str, heat: [bool; 3]| {
            step(
                m,
                Step::Read {
                    file: Some(hash.into()),
                    on: Some(hash.into()),
                    reloads: false,
                    saved: true,
                    items: Default::default(),
                },
            );
            let all = ["Sentry", "Trace", "Trace 2"].into_iter().zip(heat);
            let layers =
                all.map(|(title, heat)| OwnLayer { title: title.into(), heat, ..OwnLayer::default() }).collect();
            let said = Ok(Registered { layers, ..Registered::default() });
            step(m, Step::Ran { hash: hash.into(), said, taken: vec![] });
        };
        text(&mut m, "b", [true; 3]);
        assert_eq!(ids(&m, DIR), [0]);
        // And heat that gives pins: its colours go with it.
        text(&mut m, "c", [false; 3]);
        assert!(m.city_layers_on(DIR).is_empty() && m.city_heat(DIR).is_none());
    }

    #[test]
    fn a_click_opens_the_link_or_the_file_and_several_a_menu() {
        let mut m = Model::default();
        on(&mut m, "a", &["Sentry"]);
        pick(&mut m);
        answer(&mut m, 1, Ok(r#"[{"path": "a.rs", "line": 4}, {"path": "b.rs", "url": "https://a.example/1"}]"#));
        let click = |m: &Model, pins: &[usize]| m.city_pins_click(At::Rail, DIR, 0, 1, pins, true);
        assert_eq!(click(&m, &[]), None);
        assert!(matches!(
            click(&m, &[0, 1]),
            Some(Action::RowMenu { row: MenuOf::CityPins { browser: true, .. }, .. })
        ));
        let pane = m.city_pins_click(At::Pane(3), DIR, 0, 1, &[0], false);
        assert!(matches!(pane, Some(Action::ConfigTs(Step::PinOpen { beside: Some(3), .. }))));
        let link = click(&m, &[1]).unwrap();
        assert_eq!(m.update(link.sent_by(Origin::User)), [Effect::OpenWeb { url: "https://a.example/1".into() }]);
        let file = click(&m, &[0]).unwrap();
        m.update(file.sent_by(Origin::User));
        assert!(m.panes.iter().any(|pane| pane.kind == Kind::File { path: "/code/app/a.rs".into() }));
        // A place in another read's pins is no pin of these.
        let old = Step::PinOpen { folder: DIR.into(), layer: 0, read: 9, pin: 1, browser: true, beside: None };
        assert!(user(&mut m, old).is_empty());
    }

    #[test]
    fn pins_of_one_name_are_told_apart_by_their_places() {
        let pin = |path: &str, line, title: Option<&str>| Pin {
            path: path.into(),
            line,
            title: title.map(String::from),
            ..Pin::default()
        };
        let all = [pin("a/index.ts", None, None), pin("b/index.ts", Some(4), None), pin("c.ts", None, Some("Late"))];
        let told: Vec<String> = all.iter().map(|pin| pin.told(all.iter())).collect();
        assert_eq!(told, ["index.ts · a/index.ts", "index.ts · b/index.ts:4", "Late"]);
    }

    #[test]
    fn the_layers_menu_lists_it_after_taloplexs_own() {
        let mut m = Model::default();
        let items = |m: &Model| m.menu_items(&MenuOf::CityLayers(At::Rail));
        assert!(!items(&m).iter().any(|item| matches!(item, Item::OwnLayer(_))));
        on(&mut m, "a", &["Sentry"]);
        assert_eq!(items(&m).last(), Some(&Item::OwnLayer(0)));
    }
}
