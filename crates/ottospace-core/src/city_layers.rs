//! What the code city shows over its files, as its layers menu picks: how its buildings are
//! coloured (by commit, hot spots or fixes), the commits behind it, and the open pull requests over it.

use std::num::NonZeroUsize;

use crate::strata::Layer;

/// What a client that would change it is told.
pub const USERS_ALONE: &str = "only you choose the city's layers";

/// The commits that make a hot spot, and the fixes that mark a file, where the settings say none.
const HOTSPOTS: NonZeroUsize = NonZeroUsize::new(10).unwrap();
const FIXES: NonZeroUsize = NonZeroUsize::new(3).unwrap();

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Layers {
    /// The settings' `city_layer`; none: each commit's own colour.
    pub ground: Option<Layer>,
    /// The settings' `city_commits`.
    pub commits: bool,
    /// The settings' `city_prs`.
    pub prs: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Self { ground: None, commits: true, prs: true }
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
}

pub const PICKS: [Pick; 5] = [Pick::Colours, Pick::Hotspots, Pick::Fixes, Pick::Skyline, Pick::Prs];

impl Layers {
    pub fn from_settings(settings: &crate::settings::Settings) -> Self {
        Self {
            ground: settings.city_layer,
            commits: settings.city_commits.unwrap_or(true),
            prs: settings.city_prs.unwrap_or(true),
        }
    }

    fn has(self, pick: Pick) -> bool {
        match pick {
            Pick::Colours => self.ground.is_none(),
            Pick::Hotspots => matches!(self.ground, Some(Layer::Hotspots(_))),
            Pick::Fixes => matches!(self.ground, Some(Layer::Fixes(_))),
            Pick::Skyline => self.commits,
            Pick::Prs => self.prs,
        }
    }

    /// The layers with `pick` picked. The one picked already keeps the count the settings gave it.
    pub fn picked(self, pick: Pick) -> Self {
        let ground = match pick {
            Pick::Skyline => return Self { commits: !self.commits, ..self },
            Pick::Prs => return Self { prs: !self.prs, ..self },
            _ if self.has(pick) => self.ground,
            Pick::Colours => None,
            Pick::Hotspots => Some(Layer::Hotspots(HOTSPOTS)),
            Pick::Fixes => Some(Layer::Fixes(FIXES)),
        };
        Self { ground, ..self }
    }

    /// Its row, as drawn: checked if it is on.
    pub fn label(self, pick: Pick) -> String {
        let name = match pick {
            Pick::Colours => "Commit colours",
            Pick::Hotspots => "Hot spots",
            Pick::Fixes => "Fixes",
            Pick::Skyline => "Commit skyline",
            Pick::Prs => "Pull requests",
        };
        format!("{}{name}", if self.has(pick) { "✓ " } else { "" })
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
        let on = |l: Layers| PICKS.map(|pick| l.has(pick));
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
