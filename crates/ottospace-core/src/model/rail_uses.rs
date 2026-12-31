//! Who calls the function the open diff's caret is in and what it uses, on the side rail's display: as arcs over
//! the city, and listed in the files' place. The shell finds them (`uses.rs`). Design: `docs/ai/side-rail/roads.html`.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::Model;
use super::city::At;
use super::rail_review::RAIL;
use crate::outline::Part;
use crate::uses::{What, owner_in, reads, what};

/// The most of each kept.
const MOST: usize = 2000;

/// The light of who calls it, and of what it uses.
pub const CALLERS: u32 = 0xffbe46;
pub const USES: u32 = 0x9678ff;

/// Which of them are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Show {
    #[default]
    Both,
    Callers,
    Uses,
}

/// A function: its checkout, its file from there, and the line it starts on, from 0.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Of {
    pub root: String,
    pub path: String,
    pub name: String,
    pub line: u32,
    /// The type or module it is in (empty: in none): another by its name is not it.
    pub owner: String,
}

/// The other end of a call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct End {
    pub path: String,
    /// The function that calls, or the one used; none: the file's top level.
    pub name: Option<String>,
    /// Where, from 0.
    pub line: u32,
    pub times: usize,
    /// No other definition fits the name.
    pub sure: bool,
    pub test: bool,
}

impl End {
    /// It is in the list, and has an arc: the others are only counted.
    pub fn listed(&self) -> bool {
        self.sure && !self.test
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Links {
    pub callers: Vec<End>,
    pub uses: Vec<End>,
}

/// The function the caret is in. `links`: none yet read; `missed`: it was not found.
#[derive(Clone, Debug, PartialEq)]
pub struct Picked {
    pub of: Of,
    pub links: Option<Links>,
    pub missed: bool,
    /// The change they were read of (`Model::rail_change_id`).
    change: u64,
}

/// One arc over the city, from the function to a file or a folder of several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arc {
    pub uses: bool,
    /// The file; or the outermost folder the function is not in, and each of its files.
    pub path: String,
    pub files: Vec<String>,
    pub folder: bool,
    pub calls: usize,
}

/// A line of the list in the files' place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkLine {
    /// Those listed under it: only certain ones, none a test's.
    Head { uses: bool, count: usize },
    /// `touched`: its file is one the change changes.
    End { uses: bool, end: End, touched: bool },
    /// How many are left out.
    Rest { tests: usize, perhaps: usize },
}

/// `ends` as arcs from file `of`, the most calls first: those of one folder `of` is not in go together. None to
/// its own file.
fn arcs_of(of: &str, ends: &[End], uses: bool) -> Vec<Arc> {
    let shared = |path: &str| {
        path.match_indices('/').map(|(at, _)| at).take_while(|at| of.get(..=*at) == path.get(..=*at)).count()
    };
    let mut arcs: Vec<Arc> = Vec::new();
    let mut place: HashMap<String, usize> = HashMap::new();
    for end in ends.iter().filter(|end| end.listed() && end.path != of) {
        let far = end.path.match_indices('/').nth(shared(&end.path)).map(|(at, _)| end.path[..at].to_string());
        let (folder, path) = (far.is_some(), far.unwrap_or_else(|| end.path.clone()));
        let at = *place.entry(path.clone()).or_insert_with(|| {
            arcs.push(Arc { uses, path, files: Vec::new(), folder, calls: 0 });
            arcs.len() - 1
        });
        arcs[at].calls += end.times;
        if !arcs[at].files.contains(&end.path) {
            arcs[at].files.push(end.path.clone());
        }
    }
    for arc in arcs.iter_mut().filter(|arc| arc.folder && arc.files.len() == 1) {
        (arc.path, arc.folder) = (arc.files[0].clone(), false);
    }
    arcs.sort_by(|a, b| b.calls.cmp(&a.calls).then_with(|| a.path.cmp(&b.path)));
    arcs
}

impl Model {
    /// The function the caret there is in, while its checkout is on show; over the whole city, the last one's.
    /// None of a machine's: callers are found in the files here.
    pub fn rail_function(&self) -> Option<&Picked> {
        self.rail_page()?;
        let root = self.empty_folder(At::Rail)?;
        let here = |picked: &&Picked| picked.of.root == root && self.code_away().is_none();
        self.side_rail.reading.function.as_ref().filter(here)
    }

    pub fn rail_links_shown(&self) -> Show {
        self.side_rail.reading.links
    }

    /// The function whose callers the shell is to find, and of which change: again once that moved.
    pub fn rail_links_asked(&self) -> Option<(Of, u64)> {
        let (picked, change) = (self.rail_function()?, self.rail_change_id());
        let read = picked.links.is_some() || picked.missed;
        (!read || picked.change != change).then(|| (picked.of.clone(), change))
    }

    /// The arcs to draw, at most `most` each way.
    pub fn rail_arcs(&self, most: usize) -> Vec<Arc> {
        let Some((picked, links)) = self.rail_function().and_then(|p| Some((p, p.links.as_ref()?))) else {
            return Vec::new();
        };
        let show = self.side_rail.reading.links;
        let of = |ends: &[End], uses| arcs_of(&picked.of.path, ends, uses).into_iter().take(most);
        let callers = (show != Show::Uses).then(|| of(&links.callers, false));
        let uses = (show != Show::Callers).then(|| of(&links.uses, true));
        callers.into_iter().flatten().chain(uses.into_iter().flatten()).collect()
    }

    /// Its callers and what it uses as listed: those in files the change leaves alone first.
    pub fn rail_link_lines(&self) -> Vec<LinkLine> {
        let Some(links) = self.rail_function().and_then(|picked| picked.links.as_ref()) else { return Vec::new() };
        let files: HashSet<&str> =
            self.city_change(At::Rail).into_iter().flat_map(|c| &c.lit).map(|file| file.path.as_str()).collect();
        let show = self.side_rail.reading.links;
        let both = [(false, &links.callers, show != Show::Uses), (true, &links.uses, show != Show::Callers)];
        let mut lines = Vec::new();
        for (uses, ends, _) in both.into_iter().filter(|(.., shown)| *shown) {
            let listed = ends.iter().filter(|end| end.listed());
            let mut listed: Vec<_> = listed.map(|end| (files.contains(end.path.as_str()), end)).collect();
            listed.sort_by_key(|(touched, _)| *touched);
            lines.push(LinkLine::Head { uses, count: listed.len() });
            lines.extend(listed.into_iter().map(|(touched, end)| LinkLine::End { uses, end: end.clone(), touched }));
            let tests = ends.iter().filter(|end| end.sure && end.test).count();
            let perhaps = ends.iter().filter(|end| !end.sure).count();
            if tests + perhaps > 0 {
                lines.push(LinkLine::Rest { tests, perhaps });
            }
        }
        lines
    }

    /// They are listed, in the files' place; still with the caret between two functions.
    pub fn rail_callers_listed(&self) -> bool {
        self.side_rail.reading.listed
            && (self.rail_function().is_some() || self.rail_diff().is_some_and(|(path, _)| reads(path)))
    }

    /// The list, open or closed; closed over the whole city, its arcs go too: no caret is there to change them.
    pub(super) fn rail_callers(&mut self, on: bool) {
        let whole = self.rail_diff().is_none();
        let reading = &mut self.side_rail.reading;
        reading.listed = on;
        if !on && whole {
            reading.function = None;
        }
        if on {
            self.rail_places_open(false);
        }
    }

    /// After every step: the innermost function the open diff's caret is in, else the first line on show. A list
    /// that nothing shows any more is closed: it never comes back by itself.
    pub(super) fn settle_rail_function(&mut self) {
        self.settle_rail_caret();
        if !self.rail_callers_listed() {
            self.side_rail.reading.listed = false;
        }
    }

    fn settle_rail_caret(&mut self) {
        let anew = self.rail_outline_anew();
        // Just read, its outline is on its way.
        let Some(open) = self.rail_open().filter(|open| open.outlined) else { return };
        let is_function = |part: &&Part| what(part.kind) == Some(What::Function);
        let parts = self.crumb_parts(RAIL).filter(|_| reads(&open.path));
        let here = parts.and_then(|(outline, on)| {
            let part = on.iter().rev().filter_map(|at| outline.get(*at)).find(is_function)?;
            let owner = owner_in(&open.path, outline, part).unwrap_or_default();
            Some(Of {
                root: open.root.clone(),
                path: open.path.clone(),
                name: part.name.clone(),
                line: part.line,
                owner,
            })
        });
        let function = &mut self.side_rail.reading.function;
        let Some(of) = here else { return *function = None };
        match function {
            Some(was) if was.of == of => {}
            // Read again, its line moved: what was found stays till it is found again.
            Some(was) if anew && Of { line: of.line, ..was.of.clone() } == of => (was.of, was.change) = (of, 0),
            _ => *function = Some(Picked { of, links: None, missed: false, change: 0 }),
        }
    }

    /// The shell found them, of change `change`; none: no such function there. The caret in another meanwhile: not taken.
    /// The change moved since: shown, and asked again.
    pub(super) fn rail_linked(&mut self, of: &Of, change: u64, links: Option<Links>) {
        if self.rail_links_asked().is_none_or(|(asked, _)| asked != *of) {
            return;
        }
        let Some(picked) = self.side_rail.reading.function.as_mut() else { return };
        let links = links.map(|mut links| {
            for ends in [&mut links.callers, &mut links.uses] {
                // Those listed are the last to go.
                ends.sort_by_key(|end| !end.listed());
                ends.truncate(MOST);
            }
            links
        });
        (picked.missed, picked.links, picked.change) = (links.is_none(), links, change);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(path: &str, times: usize) -> End {
        End { path: path.into(), name: Some("f".into()), line: 1, times, sure: true, test: false }
    }

    #[test]
    fn calls_from_one_folder_share_an_arc() {
        let guess = End { sure: false, ..end("app/x.rs", 9) };
        let test = End { test: true, ..end("app/y.rs", 9) };
        let ends = [
            end("core/src/a.rs", 1),
            end("core/src/model/b.rs", 2),
            end("app/src/c.rs", 1),
            end("app/src/ui/d.rs", 3),
            end("app/src/ui/d.rs", 1),
            end("mac/e.rs", 1),
            end("top.rs", 1),
            guess,
            test,
        ];
        let arcs = arcs_of("core/src/a.rs", &ends, false);
        let said: Vec<_> = arcs.iter().map(|a| (a.path.as_str(), a.folder, a.files.len(), a.calls)).collect();
        // Its own file's calls have none; one file alone is its own end.
        let want = [
            ("app", true, 2, 5),
            ("core/src/model/b.rs", false, 1, 2),
            ("mac/e.rs", false, 1, 1),
            ("top.rs", false, 1, 1),
        ];
        assert_eq!(said, want);
        assert!(arcs_of("a.rs", &[], true).is_empty());
    }

    #[test]
    fn a_folder_named_like_the_functions_is_another() {
        let arcs = arcs_of("app/a.rs", &[end("apple/b.rs", 1), end("apple/c.rs", 1)], true);
        assert_eq!((arcs[0].path.as_str(), arcs[0].folder, arcs[0].uses), ("apple", true, true));
    }
}
