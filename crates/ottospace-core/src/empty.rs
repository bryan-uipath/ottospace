//! One empty state: what a place with nothing in it shows. The same hints, in the same order and
//! words, wherever their actions work there; one backdrop; one fallback for a small pane. Home
//! is a different thing by design (its tasks, its heading); a pane a mark could not fill says
//! why above the same hints; a slot that waits keeps its own text (not reconciled here).
//! Design: `docs/reference.md`, "Empty places".

use crate::commands::Command;

/// A place with nothing in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// The home screen, the first run's too.
    Home,
    /// A tab of a workspace or a task with no pane, in the main window.
    Tab,
    /// An empty pane beside others: from a split, or a pane whose content went.
    Pane,
    /// An empty pane alone in its tab (⌘T's): as a tab with no pane, each hint fills it
    /// (`Model::empty_surface`).
    LonePane,
    /// A tab with no pane, folded out to a window of its own.
    OutTab,
}

/// A way to fill it: its key's caps and what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    /// ⌘E: the picker, whose choice fills the place.
    OpenApp,
    /// ⌘D: a terminal that fills a tab with no pane, or an empty pane alone in it. Beside a
    /// pane it splits, never fills.
    Terminal,
    /// ⌘⇧X: a file explorer of the place's checkout, in the place. Only where it has one.
    Explorer,
    /// ⌘N: a new task, in the workspace on show.
    NewTask,
}

impl Hint {
    /// The command whose key its caps show and whose action its click does.
    pub fn command(self) -> Command {
        match self {
            Hint::OpenApp => Command::PickPane,
            Hint::Terminal => Command::SplitRight,
            Hint::Explorer => Command::FileExplorer,
            Hint::NewTask => Command::NewTask,
        }
    }

    /// Its row's words, the same everywhere.
    pub fn label(self) -> &'static str {
        match self {
            Hint::OpenApp => "Open an app",
            Hint::Terminal => "Terminal",
            Hint::Explorer => "File explorer",
            Hint::NewTask => "New task",
        }
    }

    /// Its row's control id, after the surface's prefix (`home:open_app`).
    pub fn id(self) -> &'static str {
        match self {
            Hint::OpenApp => "open_app",
            Hint::Terminal => "terminal",
            Hint::Explorer => "explorer",
            Hint::NewTask => "new_task",
        }
    }
}

/// What a small pane draws: its hints alone, no backdrop (the lattice there is a few lines).
pub const SMALL: (f32, f32) = (240., 160.);
/// The least pane that draws its folder's city, in points: smaller, a district is a few pixels
/// and a name finds no room, so it keeps the lattice.
pub const CITY_LEAST: (f32, f32) = (320., 220.);

/// What is drawn behind the hints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop {
    None,
    Lattice,
    /// The city of the place's folder (`Model::city_at`), with the `code_city` flag.
    City,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Empty {
    /// In order, top to bottom.
    pub hints: &'static [Hint],
    pub backdrop: Backdrop,
}

/// Every hint, in the order every list keeps.
pub const ALL: &[Hint] = &[Hint::OpenApp, Hint::Terminal, Hint::Explorer, Hint::NewTask];
/// `ALL` but the explorer: a place with no checkout.
const NO_FOLDER: &[Hint] = &[Hint::OpenApp, Hint::Terminal, Hint::NewTask];

/// What `surface`, `size` points wide and tall, shows; `city`: it has a city (a folder, and the
/// flag on: `Model::city_at`); `folder`: it has a checkout Repos lists (`Model::empty_folder`). A
/// hint only where its action fills that place: beside a pane ⌘D splits it and ⌘N fills
/// nothing, so a pane among others shows ⌘E and ⌘⇧X (the explorer opens in an empty pane), and
/// one alone in its tab all, as the tab would; in a folded-out window the picker and the explorer
/// open in the main window, so a folded-out tab shows ⌘D (a terminal there) and ⌘N (a task in its
/// workspace). ⌘⇧X only with a checkout. Home has no folder, so never a city nor an explorer.
pub fn empty(surface: Surface, size: (f32, f32), city: bool, folder: bool) -> Empty {
    let folder = folder && surface != Surface::Home;
    let hints = match surface {
        Surface::Home | Surface::Tab | Surface::LonePane if folder => ALL,
        Surface::Home | Surface::Tab | Surface::LonePane => NO_FOLDER,
        Surface::Pane if folder => &[Hint::OpenApp, Hint::Explorer],
        Surface::Pane => &ALL[..1],
        Surface::OutTab => &[Hint::Terminal, Hint::NewTask],
    };
    let pane = matches!(surface, Surface::Pane | Surface::LonePane);
    let under = |least: (f32, f32)| pane && (size.0 < least.0 || size.1 < least.1);
    let backdrop = match () {
        _ if city && surface != Surface::Home && !under(CITY_LEAST) => Backdrop::City,
        _ if under(SMALL) => Backdrop::None,
        _ => Backdrop::Lattice,
    };
    Empty { hints, backdrop }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY: [Surface; 5] = [Surface::Home, Surface::Tab, Surface::Pane, Surface::LonePane, Surface::OutTab];

    /// Every surface's hints are rows of the one list, in its order and words.
    #[test]
    fn every_surface_shows_the_same_hints_in_the_same_order() {
        for surface in EVERY {
            let hints = empty(surface, (1000., 800.), false, false).hints;
            let at: Vec<usize> = hints.iter().filter_map(|hint| ALL.iter().position(|h| h == hint)).collect();
            assert!(!hints.is_empty() && at.is_sorted() && at.len() == hints.len(), "{surface:?}: {hints:?}");
        }
        let big = (1000., 800.);
        assert_eq!(empty(Surface::Tab, big, false, false).hints, empty(Surface::Home, big, false, false).hints);
        assert_eq!(empty(Surface::Pane, big, false, false).hints, [Hint::OpenApp]);
        assert_eq!(empty(Surface::LonePane, big, false, false).hints, NO_FOLDER, "alone in its tab: as the tab");
        assert_eq!(empty(Surface::OutTab, big, false, true).hints, [Hint::Terminal, Hint::NewTask]);
        let labels: Vec<&str> = ALL.iter().map(|hint| hint.label()).collect();
        assert_eq!(labels, ["Open an app", "Terminal", "File explorer", "New task"]);
    }

    /// A place with a checkout offers its explorer (⌘⇧X), where the explorer opens in it: a tab,
    /// a pane alone or beside others. Not Home (no checkout), nor a folded-out tab (it opens in
    /// the main window), nor a place with no checkout (⌘⇧X there only says so).
    #[test]
    fn a_place_with_a_checkout_offers_its_explorer() {
        let big = (1000., 800.);
        let offers = |surface, folder| empty(surface, big, false, folder).hints.contains(&Hint::Explorer);
        for surface in [Surface::Tab, Surface::LonePane, Surface::Pane] {
            assert!(offers(surface, true) && !offers(surface, false), "{surface:?}");
        }
        assert!(!offers(Surface::Home, true) && !offers(Surface::OutTab, true));
        assert_eq!(empty(Surface::Tab, big, true, true).hints, ALL);
        assert_eq!(empty(Surface::Pane, big, true, true).hints, [Hint::OpenApp, Hint::Explorer]);
    }

    /// The lattice behind every surface, but a pane too small for it.
    #[test]
    fn a_small_pane_shows_its_hints_alone() {
        for surface in EVERY {
            assert_eq!(empty(surface, (1000., 800.), false, false).backdrop, Backdrop::Lattice, "{surface:?}");
            let pane = matches!(surface, Surface::Pane | Surface::LonePane);
            let small = if pane { Backdrop::None } else { Backdrop::Lattice };
            assert_eq!(empty(surface, (200., 120.), false, false).backdrop, small, "{surface:?}");
        }
        assert_eq!(empty(Surface::Pane, (SMALL.0 - 1., 800.), false, false).backdrop, Backdrop::None);
        assert_eq!(empty(Surface::Pane, (800., SMALL.1 - 1.), false, false).backdrop, Backdrop::None);
        assert_eq!(empty(Surface::Pane, SMALL, false, false).backdrop, Backdrop::Lattice);
    }

    /// Every surface with a folder draws its city, but Home (it has none) and a pane too small
    /// for one, which keeps its lattice, or nothing when smaller still.
    #[test]
    fn every_surface_with_a_folder_draws_its_city_but_a_small_pane() {
        for surface in EVERY {
            let city = if surface == Surface::Home { Backdrop::Lattice } else { Backdrop::City };
            assert_eq!(empty(surface, (1000., 800.), true, true).backdrop, city, "{surface:?}");
            let pane = matches!(surface, Surface::Pane | Surface::LonePane);
            let small = if pane { Backdrop::Lattice } else { city };
            assert_eq!(empty(surface, (CITY_LEAST.0 - 1., 300.), true, true).backdrop, small, "{surface:?}");
        }
        assert_eq!(empty(Surface::Pane, CITY_LEAST, true, true).backdrop, Backdrop::City);
        assert_eq!(empty(Surface::Pane, (CITY_LEAST.0, CITY_LEAST.1 - 1.), true, true).backdrop, Backdrop::Lattice);
        assert_eq!(empty(Surface::Pane, (200., 120.), true, true).backdrop, Backdrop::None);
    }
}
