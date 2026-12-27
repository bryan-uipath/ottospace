//! Who calls a function and what it calls, over a whole checkout. The shell parses each file (`uses.rs`
//! there): what it defines and the names it uses. Here: which definition a name means. By name, not by type:
//! where several fit, each is only perhaps meant (`Link::sure`).

use std::collections::{HashMap, HashSet};

use crate::outline::{Outline, Part};
use crate::viewer::{Lang, lang_of};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Function,
    Type,
}

/// What the part of a file an outline calls `kind` is to a call.
pub fn what(kind: &str) -> Option<What> {
    match kind {
        "fn" | "function" | "method" | "constructor" => Some(What::Function),
        "struct" | "enum" | "union" | "trait" | "class" | "interface" | "record" | "type" => Some(What::Type),
        _ => None,
    }
}

/// Whether calls in it are read: of another's, none found would not mean that none are.
pub fn reads(path: &str) -> bool {
    use Lang::*;
    lang_of(path)
        .is_some_and(|lang| matches!(lang, Rust | TypeScript | Tsx | JavaScript | Python | Java | CSharp | Ruby | Php))
}

/// A type's own name: `S` of `&m::S<T>`.
pub fn plain(name: &str) -> &str {
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit("::").next().unwrap_or(name).trim_start_matches('&')
}

/// What a type or module of an outline is to the functions in it (`Def::owner`): `Rail` of `impl Go for Rail<T>`;
/// none of a test module, its own are free ones.
pub fn owner(kind: &str, name: &str) -> Option<String> {
    let of = name.split_once(" for ").map_or(name, |(_, of)| of);
    (kind != "mod" || !matches!(of, "tests" | "test")).then(|| plain(of).to_string())
}

/// `Def::owner` of function `part` of file `path`'s outline.
pub fn owner_in(path: &str, outline: &Outline, part: &Part) -> Option<String> {
    let mut up = outline.get(part.up?)?;
    while what(up.kind) == Some(What::Function) {
        // One inside a Rust method is a free one.
        up = outline.get(up.up.filter(|_| lang_of(path) != Some(Lang::Rust))?)?;
    }
    owner(up.kind, &up.name)
}

/// A function or type of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Def {
    pub what: What,
    pub name: String,
    /// The type or inline module it is in; and the trait it is for.
    pub owner: Option<String>,
    pub of_trait: Option<String>,
    /// `owner` is a module: its functions are free ones there.
    pub in_mod: bool,
    /// Its first and last line, from 0.
    pub lines: [u32; 2],
    /// Other files may name it.
    pub open: bool,
    pub test: bool,
}

/// How a name is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum How {
    /// `name(..)`, or `name` handed on; from where it was imported, if it was.
    Plain(Option<String>),
    /// `on::name`
    In(String),
    /// `x.name(..)`: on itself (`self`, `this`), or on `on`, the last name of what is before the dot, in
    /// small letters.
    Method { own: bool, on: String },
    /// A type.
    Type(Option<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub name: String,
    pub line: u32,
    pub how: How,
    /// The function it is in, by place in the file.
    pub by: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub defs: Vec<Def>,
    pub uses: Vec<Use>,
}

/// A file from the checkout's top, and what is in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct File {
    pub path: String,
    pub parsed: std::sync::Arc<Parsed>,
}

/// A definition: its file, and its place there.
pub type At = (usize, usize);

/// One end of a call, seen from the other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub file: usize,
    /// The function that calls, or the one called; none: the file's own top level.
    pub def: Option<usize>,
    /// Where it is called, or defined.
    pub line: u32,
    /// How many times.
    pub times: usize,
    /// No other definition fits.
    pub sure: bool,
}

/// Methods the languages' own types have: one of the checkout's by that name is only perhaps meant.
const COMMON: &str = "add all any append apply as_bytes as_deref as_mut as_ref as_slice as_str borrow build bytes call \
    chain chars clear clone close cmp collect concat contains contains_key copy count default delete \
    drain drop end ends_with entries entry eq every extend filter filter_map find finish first flat_map \
    flush fmt fold forEach format from get get_mut get_or_insert_with has hash includes index indexOf \
    insert into into_iter is_empty is_err is_none is_ok is_some is_some_and items iter iter_mut join keys \
    kill last len lines lock map match max metadata min name next open parse path pop position push \
    push_str read read_to_string recv remove repeat replace reset resize retain rev reverse round run \
    send set shift size skip slice some sort spawn split start starts_with status step strip sum swap \
    take test text then to_owned to_string toString trim truncate try_from try_into unwrap update values \
    wait with wrap write zip";

impl Link {
    /// Once more, on `line`: only the sure times count once one is.
    fn again(&mut self, line: u32, sure: bool) {
        if sure && !self.sure {
            (self.line, self.times, self.sure) = (line, 0, true);
        }
        self.times += usize::from(sure == self.sure);
    }
}

/// Languages that call each other's files.
fn family(path: &str) -> &str {
    let ext = path.rsplit('.').next().unwrap_or_default();
    match ext {
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" => "js",
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => "c",
        ext => ext,
    }
}

/// What other files call the file: its name, or its folder's.
fn module(path: &str) -> &str {
    let mut parts = path.rsplit('/');
    let name = parts.next().unwrap_or_default();
    let stem = name.split('.').next().unwrap_or_default();
    match stem {
        "mod" | "index" | "__init__" => parts.next().unwrap_or(stem),
        "lib" | "main" => parts.find(|part| *part != "src").unwrap_or(stem),
        _ => stem,
    }
}

/// Rust: a private item of `of` is in sight of `from`: the same module, or one inside it.
fn inside(of: &str, from: &str) -> bool {
    let stem = of.strip_suffix(".rs").unwrap_or(of);
    let folder = ["/mod", "/lib", "/main"].iter().find_map(|root| stem.strip_suffix(root)).unwrap_or(stem);
    from.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

/// A checkout's files, and where each name is defined.
#[derive(Debug, Default)]
pub struct Index {
    files: Vec<File>,
    names: HashMap<String, Vec<At>>,
    /// Where each name is used: the file, and its place there.
    used: HashMap<String, Vec<(usize, usize)>>,
    /// What the files are called by others (`module`), `-` as `_`.
    modules: HashSet<String>,
    /// The files that name each type.
    named: HashMap<String, HashSet<usize>>,
}

impl Index {
    pub fn new(files: Vec<File>) -> Self {
        let (mut names, mut used): (HashMap<_, Vec<_>>, HashMap<_, Vec<_>>) = Default::default();
        for (at, file) in files.iter().enumerate() {
            for (n, def) in file.parsed.defs.iter().enumerate() {
                names.entry(def.name.clone()).or_default().push((at, n));
            }
        }
        for (at, file) in files.iter().enumerate() {
            for (n, one) in file.parsed.uses.iter().enumerate().filter(|(_, one)| names.contains_key(&one.name)) {
                used.entry(one.name.clone()).or_default().push((at, n));
            }
        }
        let mut named: HashMap<String, HashSet<usize>> = HashMap::new();
        for (at, file) in files.iter().enumerate() {
            let types = file.parsed.uses.iter().filter(|one| matches!(one.how, How::Type(_))).map(|one| &one.name);
            for name in types.chain(file.parsed.defs.iter().filter_map(|def| def.owner.as_ref())) {
                if !named.get(name).is_some_and(|files| files.contains(&at)) {
                    named.entry(name.clone()).or_default().insert(at);
                }
            }
        }
        let modules = files.iter().map(|file| module(&file.path).replace('-', "_")).collect();
        Index { files, names, used, modules, named }
    }

    pub fn files(&self) -> &[File] {
        &self.files
    }

    pub fn def(&self, (file, at): At) -> Option<&Def> {
        self.files.get(file)?.parsed.defs.get(at)
    }

    /// Function `name` of file `path`, of several the one that starts nearest `line`; with `owner`, only one in that
    /// type or module (empty: in none).
    pub fn named(&self, path: &str, name: &str, line: u32, owner: Option<&str>) -> Option<At> {
        let file = self.files.iter().position(|file| file.path == path)?;
        let defs = self.files[file].parsed.defs.iter().enumerate();
        let fits = |def: &Def| {
            let owned = owner.is_none_or(|owner| def.owner.as_deref().unwrap_or_default() == owner);
            def.what == What::Function && def.name == name && owned
        };
        let of = defs.filter(|(_, def)| fits(def)).min_by_key(|(_, def)| def.lines[0].abs_diff(line))?;
        Some((file, of.0))
    }

    /// The definitions a use may mean, and whether it can only be that one.
    fn meant(&self, from: usize, one: &Use) -> (Vec<At>, bool) {
        let file = &self.files[from];
        let rust = file.path.ends_with(".rs");
        let what = if matches!(one.how, How::Type(_)) { What::Type } else { What::Function };
        let of = |at: &At| &self.files[at.0].parsed.defs[at.1];
        let mut all: Vec<At> = self.names.get(&one.name).into_iter().flatten().copied().collect();
        all.retain(|at| {
            let def = of(at);
            // A class is called too (`Foo()`, `new Foo()`).
            let kind = def.what == what || !rust && matches!(one.how, How::Plain(_));
            let seen = at.0 == from
                || family(&self.files[at.0].path) == family(&file.path)
                    && (def.open || rust && !def.test && inside(&self.files[at.0].path, &file.path));
            kind && seen
        });
        let holder = one.by.and_then(|by| file.parsed.defs.get(by)).and_then(|def| def.owner.as_deref());
        let owned =
            |at: &At, owner: &str| of(at).owner.as_deref() == Some(owner) || of(at).of_trait.as_deref() == Some(owner);
        let free = |at: &At| of(at).owner.is_none();
        let from_module =
            |at: &At, name: &str| module(&self.files[at.0].path).replace('-', "_") == name.replace('-', "_");
        let first = |all: &[At], tests: &[&dyn Fn(&At) -> bool]| -> (Vec<At>, bool) {
            let found = tests.iter().map(|test| all.iter().filter(|at| test(at)).copied().collect::<Vec<_>>());
            let found = found.into_iter().find(|found| !found.is_empty()).unwrap_or_default();
            let one = found.len() == 1;
            (found, one)
        };
        let here = |at: &At| at.0 == from;
        let common = COMMON.split(' ').any(|word| word == one.name);
        match &one.how {
            How::Method { own: true, .. } if holder.is_some() => {
                let holder = holder.unwrap_or_default();
                let own = first(&all, &[&|at| here(at) && owned(at, holder), &|at| owned(at, holder)]);
                if !own.0.is_empty() {
                    return own;
                }
                all.retain(|at| !free(at));
                (all, false)
            }
            How::Method { on, .. } => {
                // A module's function reads the same where a module is a value (`api.get(..)`).
                all.retain(|at| !rust || !free(at));
                // Another library's method may have the name: the type is one this file names, or the value is
                // called as it (`self.model.go()`: `Model`'s).
                let near = |owner: &Option<String>| {
                    owner.as_ref().is_some_and(|owner| {
                        let small = owner.to_lowercase();
                        on.len() > 2 && small.len() > 2 && (small.contains(on.as_str()) || on.contains(&small))
                            || self.named.get(owner).is_some_and(|files| files.contains(&from))
                    })
                };
                all.retain(|at| here(at) || near(&of(at).owner) || near(&of(at).of_trait));
                let sure = all.len() == 1 && !common;
                (all, sure)
            }
            How::In(on) => {
                let on = if on == "Self" { holder.unwrap_or(on) } else { on.as_str() };
                if matches!(on, "self" | "super" | "crate") {
                    return first(&all, &[&|at| here(at) && free(at) && on == "self", &free]);
                }
                let mine = |at: &At| here(at) && owned(at, on);
                let found =
                    first(&all, &[&mine, &|at| owned(at, on), &|at| from_module(at, on) && (free(at) || !rust)]);
                // Handed on by another module (`pub use`), or a library's: only perhaps.
                if found.0.is_empty() && !common && on.starts_with(char::is_lowercase) {
                    all.retain(free);
                    return (all, false);
                }
                found
            }
            How::Plain(import) | How::Type(import) => {
                if rust {
                    all.retain(|at| free(at) || here(at) && (what == What::Type || of(at).test || of(at).in_mod));
                }
                let import = import.as_deref();
                let named = import.filter(|import| !matches!(*import, "self" | "super" | "crate"));
                if let Some(import) = named {
                    let found = first(&all, &[&|at| from_module(at, import), &|at| owned(at, import)]);
                    if !found.0.is_empty() {
                        return found;
                    }
                    // Of no module here: a library's, most likely.
                    if !self.modules.contains(&import.replace('-', "_")) {
                        return (all, false);
                    }
                }
                let (near, _) = first(&all, &[&here, &|_| true]);
                // Not imported nor of this file, a common name is most likely the language's own.
                let sure = near.len() == 1 && (here(&near[0]) || import.is_some() || !common);
                (near, sure)
            }
        }
    }

    /// Who calls `of`: one for each function that does, in the files' order.
    pub fn callers(&self, of: At) -> Vec<Link> {
        let Some(def) = self.def(of) else { return Vec::new() };
        let mut links: Vec<Link> = Vec::new();
        let mut at: HashMap<(usize, Option<usize>), usize> = HashMap::new();
        for (file, n) in self.used.get(&def.name).into_iter().flatten() {
            let one = &self.files[*file].parsed.uses[*n];
            let (meant, sure) = self.meant(*file, one);
            // One that calls itself is no caller of it.
            if !meant.contains(&of) || (*file, one.by) == (of.0, Some(of.1)) {
                continue;
            }
            let key = (*file, one.by);
            let place = *at.entry(key).or_insert_with(|| {
                links.push(Link { file: *file, def: one.by, line: one.line, times: 0, sure: false });
                links.len() - 1
            });
            links[place].again(one.line, sure);
        }
        links
    }

    /// What `of` uses: one for each function or type of the checkout, in the order it first does.
    pub fn calls(&self, of: At) -> Vec<Link> {
        let Some(file) = self.files.get(of.0) else { return Vec::new() };
        let mut links: Vec<Link> = Vec::new();
        let mut known: HashSet<&str> = HashSet::new();
        // A function inside it has its own.
        for one in file.parsed.uses.iter().filter(|one| one.by == Some(of.1)) {
            let (meant, sure) = self.meant(of.0, one);
            // One place for a name: of several it may mean, the nearest file's.
            let near = |at: &At| (at.0 != of.0, at.0.abs_diff(of.0));
            let Some(to) = meant.iter().min_by_key(|at| near(at)).filter(|to| **to != of) else { continue };
            let line = self.files[to.0].parsed.defs[to.1].lines[0];
            if let Some(link) = links.iter_mut().find(|link| (link.file, link.def) == (to.0, Some(to.1))) {
                link.again(line, sure);
            } else if sure || known.insert(&one.name) {
                links.push(Link { file: to.0, def: Some(to.1), line, times: 1, sure });
            }
        }
        links
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(name: &str, owner: Option<&str>, lines: [u32; 2], open: bool) -> Def {
        let owner = owner.map(String::from);
        Def { what: What::Function, name: name.into(), owner, of_trait: None, in_mod: false, lines, open, test: false }
    }

    fn used(name: &str, line: u32, how: How) -> Use {
        Use { name: name.into(), line, how, by: Some(0) }
    }

    fn index(files: Vec<(&str, Vec<Def>, Vec<Use>)>) -> Index {
        let file = |(path, defs, uses): (&str, _, _)| File { path: path.into(), parsed: Parsed { defs, uses }.into() };
        Index::new(files.into_iter().map(file).collect())
    }

    #[test]
    fn a_function_knows_its_callers_and_what_it_uses() {
        let on = |on: &str| How::Method { own: false, on: on.into() };
        let index = index(vec![
            ("src/rail.rs", vec![def("open", Some("Rail"), [0, 3], true), def("shut", None, [5, 6], false)], vec![]),
            (
                "src/main.rs",
                vec![def("go", None, [0, 9], false)],
                vec![used("open", 2, How::In("Rail".into())), used("open", 4, How::In("Rail".into()))],
            ),
            // A method of that name, on what no `Rail` is; and a private function of another file.
            ("src/else.rs", vec![def("x", None, [0, 9], false)], vec![used("open", 1, on("file"))]),
            ("src/far.rs", vec![def("y", None, [0, 9], false)], vec![used("shut", 1, How::Plain(None))]),
        ]);
        let open = index.named("src/rail.rs", "open", 1, None).unwrap();
        assert_eq!(index.callers(open), [Link { file: 1, def: Some(0), line: 2, times: 2, sure: true }]);
        assert!(index.callers(index.named("src/rail.rs", "shut", 5, None).unwrap()).is_empty());
        let go = index.named("src/main.rs", "go", 0, None).unwrap();
        assert_eq!(index.calls(go), [Link { file: 0, def: Some(0), line: 0, times: 2, sure: true }]);
        assert_eq!((index.named("src/main.rs", "open", 0, None), index.named("no.rs", "go", 0, None)), (None, None));
    }

    #[test]
    fn of_two_by_one_name_neither_is_sure() {
        let two = || def("draw", None, [0, 1], true);
        let index = index(vec![
            ("a.rs", vec![two()], vec![]),
            ("b.rs", vec![two(), def("draw", None, [8, 9], true)], vec![]),
            ("c.rs", vec![def("go", None, [0, 9], false)], vec![used("draw", 1, How::Plain(None))]),
        ]);
        let links = index.callers((0, 0));
        assert_eq!((links.len(), links[0].sure), (1, false));
        // The one nearest its line.
        assert_eq!(index.named("b.rs", "draw", 7, None), Some((1, 1)));
    }

    #[test]
    fn a_librarys_name_is_only_perhaps_ours() {
        let go = || vec![def("go", None, [0, 9], false)];
        let from = |module: &str| vec![used("charge", 1, How::Plain(Some(module.into())))];
        let index = index(vec![
            ("pay-kit/src/lib.rs", vec![def("charge", None, [0, 1], true)], vec![]),
            ("b.rs", go(), from("payment_sdk")),
            ("c.rs", go(), from("pay_kit")),
            ("d.rs", go(), vec![used("charge", 1, How::In("pay_kit".into()))]),
            ("e.rs", go(), vec![used("charge", 1, How::In("shop".into()))]),
        ]);
        let sure: Vec<_> = index.callers((0, 0)).iter().map(|link| (link.file, link.sure)).collect();
        assert_eq!(sure, [(1, false), (2, true), (3, true), (4, false)]);
    }

    #[test]
    fn a_function_has_its_own_calls_alone_and_keeps_its_owner() {
        let by = |by, name: &str, line| Use { by: Some(by), ..used(name, line, How::Plain(None)) };
        let index = index(vec![
            ("a.rs", vec![def("run", Some("A"), [2, 3], true), def("run", Some("B"), [5, 6], true)], vec![]),
            // One line, two functions; the second calls itself too.
            (
                "b.rs",
                vec![def("one", None, [0, 0], false), def("two", None, [0, 0], false)],
                vec![by(1, "one", 0), by(1, "two", 0)],
            ),
        ]);
        assert_eq!((index.calls((1, 0)).len(), index.calls((1, 1)).len(), index.callers((1, 1)).len()), (0, 1, 0));
        assert_eq!(index.named("a.rs", "run", 5, Some("A")), Some((0, 0)));
        assert_eq!(index.named("a.rs", "run", 2, Some("C")), None);
    }

    #[test]
    fn only_the_sure_times_count_once_one_is() {
        let any = How::Method { own: false, on: "x".into() };
        let index = index(vec![
            ("a.rs", vec![def("draw", Some("Aa"), [0, 1], true)], vec![]),
            ("b.rs", vec![def("draw", Some("Bb"), [0, 1], true)], vec![]),
            (
                "c.rs",
                vec![def("go", None, [0, 9], false)],
                vec![
                    used("Aa", 0, How::Type(None)),
                    used("Bb", 0, How::Type(None)),
                    used("draw", 2, any),
                    used("draw", 3, How::In("Aa".into())),
                ],
            ),
        ]);
        assert_eq!(index.callers((0, 0)), [Link { file: 2, def: Some(0), line: 3, times: 1, sure: true }]);
    }
}
