//! What the code city shows over its files, as its layers menu picks: how its buildings are
//! coloured (by commit, hot spots or fixes), the commits behind it, the open pull requests over it, and its
//! checkout's change.

use std::num::NonZeroUsize;

use crate::strata::Layer;

/// What a client that would change it is told.
pub const USERS_ALONE: &str = "only you choose the city's layers";

/// The commits that make a hot spot, and the fixes that mark a file, where the settings say none.
const HOTSPOTS: NonZeroUsize = NonZeroUsize::new(10).unwrap();
const FIXES: NonZeroUsize = NonZeroUsize::new(3).unwrap();

/// How much shows of the buildings a change leaves alone, while the city shows one: the less, the more the
/// changed ones stand out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rest {
    Solid,
    Glass,
    #[default]
    Faint,
    Outlines,
}

impl Rest {
    /// How much of itself a folder none of whose files changed keeps, its name too: its rim and its name are the
    /// brightest things there are.
    pub fn folder(self) -> f32 {
        match self {
            Rest::Solid | Rest::Glass => 1.,
            Rest::Faint => 0.45,
            Rest::Outlines => 0.25,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Layers {
    /// The settings' `city_layer`; none: each commit's own colour.
    pub ground: Option<Layer>,
    /// The settings' `city_commits`.
    pub commits: bool,
    /// The settings' `city_prs`.
    pub prs: bool,
    /// The settings' `city_changes`.
    pub changes: bool,
    /// The settings' `city_unchanged`.
    pub rest: Rest,
}

impl Default for Layers {
    fn default() -> Self {
        Self { ground: None, commits: true, prs: true, changes: true, rest: Rest::default() }
    }
}

/// A row of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// Each commit's own colour on the files it touched.
    Colours,
    Hotspots,
    Fixes,
    /// The commits behind the city, turned over.
    Skyline,
    /// The open pull requests over a repository's own city, turned over.
    Prs,
    /// The checkout's changed files lit, turned over.
    Changes,
    /// The buildings it leaves alone.
    Rest(Rest),
}

const PICKS: [Pick; 10] = [
    Pick::Colours,
    Pick::Hotspots,
    Pick::Fixes,
    Pick::Skyline,
    Pick::Prs,
    Pick::Changes,
    Pick::Rest(Rest::Solid),
    Pick::Rest(Rest::Glass),
    Pick::Rest(Rest::Faint),
    Pick::Rest(Rest::Outlines),
];

impl Pick {
    /// It colours the buildings: a layer of `config.ts` that gives heat takes its place.
    pub fn ground(self) -> bool {
        matches!(self, Pick::Colours | Pick::Hotspots | Pick::Fixes)
    }

    /// Its name; of how the rest looks, under a heading that says so (`REST`).
    pub fn name(self) -> &'static str {
        match self {
            Pick::Colours => "Commit colours",
            Pick::Hotspots => "Hot spots",
            Pick::Fixes => "Fixes",
            Pick::Skyline => "Commit skyline",
            Pick::Prs => "Pull requests",
            Pick::Changes => "Changes",
            Pick::Rest(Rest::Solid) => "Solid",
            Pick::Rest(Rest::Glass) => "Glass",
            Pick::Rest(Rest::Faint) => "Faint",
            Pick::Rest(Rest::Outlines) => "Outlines",
        }
    }
}

/// What the names of `Pick::Rest` are of.
pub const REST: &str = "Unchanged files";

impl Layers {
    /// The menu's rows: how the rest looks only with the changes on.
    pub fn picks(self) -> impl Iterator<Item = Pick> {
        PICKS.into_iter().filter(move |pick| self.changes || !matches!(pick, Pick::Rest(_)))
    }

    pub fn from_settings(settings: &crate::settings::Settings) -> Self {
        Self {
            ground: settings.city_layer,
            commits: settings.city_commits.unwrap_or(true),
            prs: settings.city_prs.unwrap_or(true),
            changes: settings.city_changes.unwrap_or(true),
            rest: settings.city_unchanged,
        }
    }

    /// `pick` is on.
    pub fn has(self, pick: Pick) -> bool {
        match pick {
            Pick::Colours => self.ground.is_none(),
            Pick::Hotspots => matches!(self.ground, Some(Layer::Hotspots(_))),
            Pick::Fixes => matches!(self.ground, Some(Layer::Fixes(_))),
            Pick::Skyline => self.commits,
            Pick::Prs => self.prs,
            Pick::Changes => self.changes,
            Pick::Rest(rest) => self.rest == rest,
        }
    }

    /// The layers with `pick` picked. The one picked already keeps the count the settings gave it.
    pub fn picked(self, pick: Pick) -> Self {
        let ground = match pick {
            Pick::Skyline => return Self { commits: !self.commits, ..self },
            Pick::Prs => return Self { prs: !self.prs, ..self },
            Pick::Changes => return Self { changes: !self.changes, ..self },
            Pick::Rest(rest) => return Self { rest, ..self },
            _ if self.has(pick) => self.ground,
            Pick::Colours => None,
            Pick::Hotspots => Some(Layer::Hotspots(HOTSPOTS)),
            Pick::Fixes => Some(Layer::Fixes(FIXES)),
        };
        Self { ground, ..self }
    }

    /// Its row, as drawn: checked if it is on.
    pub fn label(self, pick: Pick) -> String {
        let (check, name) = (if self.has(pick) { "✓ " } else { "" }, pick.name());
        match pick {
            Pick::Rest(_) => format!("{check}{REST}: {}", name.to_lowercase()),
            _ => format!("{check}{name}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Effect, Model, Origin, city::At};
    use crate::row_menu::MenuOf;

    #[test]
    fn a_colour_is_one_of_three_and_the_commits_are_their_own() {
        let layers = Layers::default();
        let on =
            |l: Layers| [Pick::Colours, Pick::Hotspots, Pick::Fixes, Pick::Skyline, Pick::Prs].map(|pick| l.has(pick));
        assert_eq!(on(layers), [true, false, false, true, true]);
        let hot = layers.picked(Pick::Hotspots);
        assert_eq!((on(hot), hot.ground), ([false, true, false, true, true], Some(Layer::Hotspots(HOTSPOTS))));
        assert_eq!(on(hot.picked(Pick::Fixes).picked(Pick::Skyline)), [false, false, true, false, true]);
        assert_eq!(on(layers.picked(Pick::Prs)), [true, false, false, true, false]);
        assert_eq!(hot.picked(Pick::Colours), layers);
        let own = Layers { ground: Some(Layer::Hotspots(NonZeroUsize::new(4).unwrap())), ..layers };
        assert_eq!(own.picked(Pick::Hotspots), own, "the settings' own count stays");
        assert_eq!((own.label(Pick::Hotspots), own.label(Pick::Fixes)), ("✓ Hot spots".into(), "Fixes".into()));
    }

    #[test]
    fn the_changes_go_and_come_and_the_rest_is_one_of_four_while_they_show() {
        let layers = Layers::default();
        let rests = |l: Layers| l.picks().filter(|pick| matches!(pick, Pick::Rest(_))).count();
        assert_eq!((layers.changes, layers.rest, rests(layers)), (true, Rest::Faint, 4));
        let off = layers.picked(Pick::Changes);
        assert_eq!((off.changes, rests(off), off.picked(Pick::Changes)), (false, 0, layers));
        let lines = layers.picked(Pick::Rest(Rest::Outlines));
        assert_eq!(lines.label(Pick::Rest(Rest::Outlines)), "✓ Unchanged files: outlines");
        assert_eq!(lines.label(Pick::Rest(Rest::Faint)), "Unchanged files: faint");
        let read = |json: &str| Layers::from_settings(&serde_json::from_str(json).unwrap());
        assert_eq!(read("{}"), layers);
        assert_eq!(
            read(r#"{"city_changes": false, "city_unchanged": "outlines"}"#),
            off.picked(Pick::Rest(Rest::Outlines))
        );
    }

    #[test]
    fn the_users_pick_is_kept_and_a_client_has_none() {
        let mut m = Model::default();
        m.update(Action::NewTab.sent_by(Origin::User));
        let layers = Layers { commits: false, ..Layers::default() };
        let set = Action::CityLayers { layers };
        assert_eq!(m.refusal(&set, Origin::Socket), Some(USERS_ALONE));
        // The settings', read again: nothing to write.
        assert_eq!((m.update(set.clone().sent_by(Origin::System)), m.city_layers), (vec![], layers));
        let layers = Layers::default();
        let effects = m.update(Action::CityLayers { layers }.sent_by(Origin::User));
        assert_eq!((effects, m.city_layers), (vec![Effect::SaveCityLayers { layers }], layers));
        let open = Action::RowMenu { row: MenuOf::CityLayers(At::Tab(1)), dots: None, keys: false };
        assert_eq!(m.refusal(&open, Origin::Socket), Some(USERS_ALONE));
    }
}
