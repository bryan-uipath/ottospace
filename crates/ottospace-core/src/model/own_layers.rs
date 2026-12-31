//! Layers of the code city that `config.ts`, or `config.builtins.ts`, registers (`cityLayer` in `taloplex.ts`). The file
//! gives pins; Taloplex draws them. Off until the user picks one, for one checkout, until Taloplex quits. `pins` runs as it
//! is picked, on Refresh and once `config.ts` is another. Titles, pins and links are never in the state. Design:
//! `docs/ai/code-city/layers/plan.md`.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Deserialize;

use super::config_ts::Step;
use super::own_sections::{self, HOVER, TEXT, TITLE, Tone};
use super::{Action, Effect, Model};
use crate::ax::truncate;
use crate::layout::Axis;
use crate::links::Target;
use crate::spoken::one_line;
use crate::viewer::Lines;

/// The most layers and pins kept: what a run says is input.
const MOST: usize = 8;
pub const MOST_PINS: usize = 500;

/// A layer as registered.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct OwnLayer {
    pub title: String,
}

/// A pin as `pins` gives it, then cleaned: its `path` from the checkout's top.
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

/// A layer that is there now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown<'a> {
    /// Its title's number, the same for as long as Taloplex runs.
    pub id: u16,
    pub layer: &'a OwnLayer,
    pub built_in: bool,
}

/// A layer picked for a checkout.
#[derive(Clone, Debug, PartialEq)]
pub struct On {
    /// The read it waits for, or had last: another's answer is dropped.
    ask: u64,
    pub reading: bool,
    /// The text of `config.ts` it was read from; none: a built-in one.
    hash: Option<String>,
    /// Those of the last read that did not fail, which one that number is, and when it ended (ms).
    pub pins: Arc<Vec<Pin>>,
    pub read: u64,
    pub read_at: Option<u64>,
    /// Why the last read failed.
    pub failed: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct OwnLayers {
    titles: Vec<String>,
    /// By checkout and layer.
    on: BTreeMap<(String, u16), On>,
    asks: u64,
}

/// `all` as kept: the first `MOST`, cut and on one line.
pub(super) fn registered(all: Vec<OwnLayer>) -> Vec<OwnLayer> {
    all.into_iter().take(MOST).map(|own| OwnLayer { title: truncate(&one_line(&own.title), TITLE) }).collect()
}

/// `pins` cleaned, for the checkout at `folder`: a full path is cut to it, one outside it stays, and is in no city.
fn cleaned(pins: Vec<Pin>, folder: &str) -> Vec<Pin> {
    let clean = |pin: Pin| {
        let inside = pin.path.strip_prefix(folder).and_then(|rest| rest.strip_prefix('/'));
        Pin {
            path: inside.unwrap_or(&pin.path).to_string(),
            line: pin.line.filter(|line| *line > 0),
            title: pin.title.map(|text| truncate(&one_line(&text), TITLE)).filter(|text| !text.is_empty()),
            hover: pin.hover.map(|text| own_sections::lines_of(&text, 12, HOVER)),
            tone: pin.tone,
            value: pin.value.filter(|value| value.is_finite() && *value >= 0.),
            url: pin.url.as_deref().and_then(secure),
        }
    };
    pins.into_iter().take(MOST_PINS).map(clean).collect()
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
    /// The layers there are now, as `own_sections`.
    pub fn own_layers(&self) -> Vec<Shown<'_>> {
        let (theirs, ours) = (self.config_ts_layers(), self.config_ts_layers_built_in());
        let id = |title: &str| self.own_layers.titles.iter().position(|known| known == title);
        own_sections::placed(theirs, ours, |a, b| a.title == b.title)
            .filter_map(|(layer, built_in)| Some(Shown { id: u16::try_from(id(&layer.title)?).ok()?, layer, built_in }))
            .collect()
    }

    pub fn own_layer(&self, id: u16) -> Option<Shown<'_>> {
        self.own_layers().into_iter().find(|own| own.id == id)
    }

    /// Those picked for the checkout at `folder`, in the menu's order.
    pub fn city_layers_on(&self, folder: &str) -> Vec<(Shown<'_>, &On)> {
        let on = |own: Shown<'_>| self.own_layers.on.get(&(folder.to_string(), own.id));
        self.own_layers().into_iter().filter_map(|own| Some((own, on(own)?))).collect()
    }

    pub(crate) fn city_layer_on(&self, folder: &str, id: u16) -> Option<&On> {
        self.own_layers.on.get(&(folder.to_string(), id))
    }

    pub(super) fn own_layer_step(&mut self, step: Step, effects: &mut Vec<Effect>) {
        match step {
            Step::Layer { folder, layer } => {
                if self.own_layers.on.remove(&(folder.clone(), layer)).is_none() {
                    self.layer_read(folder, layer, effects);
                }
            }
            Step::LayerRefresh { folder, layer } if self.city_layer_on(&folder, layer).is_some() => {
                self.layer_read(folder, layer, effects)
            }
            Step::LayerPins { ask, now, said } => {
                // Off since, or asked again: another answer is on its way, or none is wanted.
                let Some(((folder, _), on)) = self.own_layers.on.iter_mut().find(|(_, on)| on.reading && on.ask == ask)
                else {
                    return;
                };
                on.reading = false;
                match said {
                    Ok(pins) => {
                        on.pins = Arc::new(cleaned(pins, folder));
                        (on.read, on.read_at, on.failed) = (ask, Some(now), None);
                    }
                    Err(why) => on.failed = Some(truncate(&one_line(&why), TEXT)),
                }
            }
            Step::PinOpen { folder, layer, read, pin, browser } => {
                // Read again since it was drawn: the pin at that place may be another.
                let on = self.city_layer_on(&folder, layer).filter(|on| on.read == read);
                let Some(pin) = on.and_then(|on| on.pins.get(pin)) else { return };
                match &pin.url {
                    Some(url) => self.link_open(url.clone(), None, browser, Axis::Right, effects),
                    None => {
                        let at = pin.line.map(|line| Lines { first: line, last: line });
                        let path = format!("{folder}/{}", pin.path);
                        if crate::viewer::sound(&path) {
                            self.open_file(path, Axis::Right, None, false, at, false, effects);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Asks for the pins of `layer` in the city of `folder`: those it has stay until it answers.
    fn layer_read(&mut self, folder: String, layer: u16, effects: &mut Vec<Effect>) {
        let Some(own) = self.own_layer(layer) else { return };
        // A text that has not said yet what it registers is not asked: `own_layers_settle` is, once it has.
        if self.config_ts_pending() && !own.built_in {
            return;
        }
        let (title, hash) = (own.layer.title.clone(), if own.built_in { None } else { self.config_ts.on.clone() });
        self.own_layers.asks += 1;
        let ask = self.own_layers.asks;
        let on = self.own_layers.on.entry((folder.clone(), layer)).or_insert_with(|| On {
            ask,
            reading: true,
            hash: None,
            pins: Default::default(),
            read: 0,
            read_at: None,
            failed: None,
        });
        (on.ask, on.reading, on.hash) = (ask, true, hash.clone());
        effects.push(Effect::ConfigTsPins { hash, title, folder, ask });
    }

    /// After what is registered changed: numbers for new titles, those gone off, and those of another text read again.
    pub(super) fn own_layers_settle(&mut self, effects: &mut Vec<Effect>) {
        let all = self.config_ts_layers().iter().chain(self.config_ts_layers_built_in());
        let new: Vec<String> = all.map(|own| own.title.clone()).collect();
        own_sections::number(&mut self.own_layers.titles, new);
        let live: BTreeMap<u16, bool> = self.own_layers().iter().map(|own| (own.id, own.built_in)).collect();
        self.own_layers.on.retain(|(_, id), _| live.contains_key(id));
        let (now, pending) = (self.config_ts.on.clone(), self.config_ts_pending());
        let other = |(at, on): (&(String, u16), &On)| {
            let built_in = live.get(&at.1) == Some(&true);
            let hash = if built_in { &None } else { &now };
            (on.hash != *hash && (built_in || !pending)).then(|| at.clone())
        };
        let again: Vec<(String, u16)> = self.own_layers.on.iter().filter_map(other).collect();
        for (folder, layer) in again {
            self.layer_read(folder, layer, effects);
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
            [pin] => Some(Action::ConfigTs(Step::PinOpen { folder: folder.into(), layer, read, pin, browser })),
            _ => {
                let row = crate::row_menu::MenuOf::CityPins { at, layer, read, pins: pins.to_vec() };
                Some(Action::RowMenu { row, dots: None, keys: false })
            }
        }
    }
}

impl Pin {
    /// What it is called: its title, else its file's name.
    pub fn name(&self) -> &str {
        self.title.as_deref().unwrap_or_else(|| self.path.rsplit('/').next().unwrap_or(&self.path))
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
        step(m, Step::Read { file: Some(hash.into()), on: Some(hash.into()), reloads: false, saved: true });
        let layers = titles.iter().map(|title| OwnLayer { title: title.to_string() }).collect();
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
        [Effect::ConfigTsPins { hash: Some(hash.into()), title: "Sentry".into(), folder: DIR.into(), ask }]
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
                Step::PinOpen { folder: DIR.into(), layer: 0, read: 0, pin: 0, browser: true },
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
                {"path": "/code/app-2/b.rs", "line": 0, "value": -1, "url": "http://a.example"},
                {"path": "c.rs", "url": "javascript:alert(1)"}]"#),
        );
        let pins = held(&m).pins.clone();
        assert_eq!(
            (pins[0].path.as_str(), pins[0].name(), pins[0].host()),
            ("src/a.rs", "12 errors", Some("a.example"))
        );
        assert_eq!(
            (pins[1].path.as_str(), pins[1].line, pins[1].value, &pins[1].url),
            ("/code/app-2/b.rs", None, None, &None)
        );
        assert_eq!((pins[2].name(), pins[2].host()), ("c.rs", None));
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
    }

    #[test]
    fn another_text_reads_it_again_and_one_without_it_turns_it_off() {
        let mut m = Model::default();
        on(&mut m, "a", &["Sentry"]);
        pick(&mut m);
        answer(&mut m, 1, Ok(r#"[{"path": "a.rs"}]"#));
        step(&mut m, Step::Read { file: Some("b".into()), on: Some("a".into()), reloads: true, saved: true });
        let layers = vec![OwnLayer { title: "Sentry".into() }];
        let said = Ok(Registered { layers, ..Registered::default() });
        let effects = step(&mut m, Step::Tried { hash: "b".into(), said, taken: vec![] });
        assert!(effects.contains(&read("b", 2)[0]), "{effects:?}");
        assert_eq!(held(&m).pins.len(), 1, "those before stay");
        // Undone: the text before, once it has said what it registers.
        step(&mut m, Step::Read { file: Some("a".into()), on: Some("a".into()), reloads: true, saved: true });
        assert_eq!(m.city_layers_on(DIR).len(), 1);
        on(&mut m, "c", &[]);
        assert!(m.city_layers_on(DIR).is_empty() && m.own_layers().is_empty());
    }

    #[test]
    fn a_click_opens_the_link_or_the_file_and_several_a_menu() {
        let mut m = Model::default();
        on(&mut m, "a", &["Sentry"]);
        pick(&mut m);
        answer(&mut m, 1, Ok(r#"[{"path": "a.rs", "line": 4}, {"path": "b.rs", "url": "https://a.example/1"}]"#));
        let click = |m: &Model, pins: &[usize]| m.city_pins_click(At::Rail, DIR, 0, 1, pins, true);
        assert_eq!(click(&m, &[]), None);
        assert!(matches!(click(&m, &[0, 1]), Some(Action::RowMenu { row: MenuOf::CityPins { .. }, .. })));
        let link = click(&m, &[1]).unwrap();
        assert_eq!(m.update(link.sent_by(Origin::User)), [Effect::OpenWeb { url: "https://a.example/1".into() }]);
        let file = click(&m, &[0]).unwrap();
        m.update(file.sent_by(Origin::User));
        assert!(m.panes.iter().any(|pane| pane.kind == Kind::File { path: "/code/app/a.rs".into() }));
        // A place in another read's pins is no pin of these.
        let old = Step::PinOpen { folder: DIR.into(), layer: 0, read: 9, pin: 1, browser: true };
        assert!(user(&mut m, old).is_empty());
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
