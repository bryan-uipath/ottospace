//! Who calls a function and what it calls, over a whole checkout. The shell parses each file (`uses.rs`
//! there): what it defines and the names it uses. Here: which definition a name means. By name, not by type:
//! where several fit, each is only perhaps meant (`Link::sure`).

use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Function,
    Type,
}

/// A function or type of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Def {
    pub what: What,
    pub name: String,
    /// The type or inline module it is in; and the trait it is for.
    pub owner: Option<String>,
    pub of_trait: Option<String>,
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
const COMMON: &[&str] = &[
    "add",
    "all",
    "any",
    "append",
    "apply",
    "as_bytes",
    "as_deref",
    "as_mut",
    "as_ref",
    "as_slice",
    "as_str",
    "borrow",
    "build",
    "bytes",
    "call",
    "chain",
    "chars",
    "clear",
    "clone",
    "close",
    "cmp",
    "collect",
    "concat",
    "contains",
    "contains_key",
    "copy",
    "count",
    "default",
    "delete",
    "drain",
    "drop",
    "end",
    "ends_with",
    "entries",
    "entry",
    "eq",
    "every",
    "extend",
    "filter",
    "filter_map",
    "find",
    "finish",
    "first",
    "flat_map",
    "flush",
    "fmt",
    "fold",
    "forEach",
    "format",
    "from",
    "get",
    "get_mut",
    "get_or_insert_with",
    "has",
    "hash",
    "includes",
    "index",
    "indexOf",
    "insert",
    "into",
    "into_iter",
    "is_empty",
    "is_err",
    "is_none",
    "is_ok",
    "is_some",
    "is_some_and",
    "items",
    "iter",
    "iter_mut",
    "join",
    "keys",
    "kill",
    "last",
    "len",
    "lines",
    "lock",
    "map",
    "match",
    "max",
    "metadata",
    "min",
    "name",
    "next",
    "open",
    "parse",
    "path",
    "pop",
    "position",
    "push",
    "push_str",
    "read",
    "read_to_string",
    "recv",
    "remove",
    "repeat",
    "replace",
    "reset",
    "resize",
    "retain",
    "rev",
    "reverse",
    "round",
    "run",
    "send",
    "set",
    "shift",
    "size",
    "skip",
    "slice",
    "some",
    "sort",
    "spawn",
    "split",
    "start",
    "starts_with",
    "status",
    "step",
    "strip",
    "sum",
    "swap",
    "take",
    "test",
    "text",
    "then",
    "to_owned",
    "to_string",
    "toString",
    "trim",
    "truncate",
    "try_from",
    "try_into",
    "unwrap",
    "update",
    "values",
    "wait",
    "with",
    "wrap",
    "write",
    "zip",
];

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
        Index { files, names, used, named }
    }

    pub fn files(&self) -> &[File] {
        &self.files
    }

    pub fn def(&self, (file, at): At) -> Option<&Def> {
        self.files.get(file)?.parsed.defs.get(at)
    }

    /// Function `name` of file `path`, of several the one that starts nearest `line`.
    pub fn named(&self, path: &str, name: &str, line: u32) -> Option<At> {
        let file = self.files.iter().position(|file| file.path == path)?;
        let defs = self.files[file].parsed.defs.iter().enumerate();
        let of = defs.filter(|(_, def)| def.name == name).min_by_key(|(_, def)| def.lines[0].abs_diff(line))?;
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
        let from_module = |at: &At, name: &str| module(&self.files[at.0].path) == name;
        let first = |all: &[At], tests: &[&dyn Fn(&At) -> bool]| -> Vec<At> {
            let found = tests.iter().map(|test| all.iter().filter(|at| test(at)).copied().collect::<Vec<_>>());
            found.into_iter().find(|found| !found.is_empty()).unwrap_or_default()
        };
        let here = |at: &At| at.0 == from;
        let common = COMMON.contains(&one.name.as_str());
        match &one.how {
            How::Method { own: true, .. } if holder.is_some() => {
                let holder = holder.unwrap_or_default();
                let own = first(&all, &[&|at| here(at) && owned(at, holder), &|at| owned(at, holder)]);
                if !own.is_empty() {
                    let sure = own.len() == 1;
                    return (own, sure);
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
                        on.len() > 2 && (small.contains(on.as_str()) || on.contains(&small))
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
                    let found = first(&all, &[&|at| here(at) && free(at) && on == "self", &free]);
                    let sure = found.len() == 1;
                    return (found, sure);
                }
                let mine = |at: &At| here(at) && owned(at, on);
                let found =
                    first(&all, &[&mine, &|at| owned(at, on), &|at| from_module(at, on) && (free(at) || !rust)]);
                let sure = found.len() == 1;
                (found, sure)
            }
            How::Plain(import) | How::Type(import) => {
                if rust || what == What::Function {
                    all.retain(|at| free(at) || here(at) && what == What::Type || of(at).test && here(at) || !rust);
                }
                if let Some(import) = import.as_deref().filter(|import| !matches!(*import, "self" | "super" | "crate"))
                {
                    let found = first(&all, &[&|at| from_module(at, import), &|at| owned(at, import)]);
                    if !found.is_empty() {
                        let sure = found.len() == 1;
                        return (found, sure);
                    }
                }
                let near = first(&all, &[&here, &|_| true]);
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
            if !meant.contains(&of) {
                continue;
            }
            let key = (*file, one.by);
            let place = *at.entry(key).or_insert_with(|| {
                links.push(Link { file: *file, def: one.by, line: one.line, times: 0, sure: false });
                links.len() - 1
            });
            links[place].times += 1;
            links[place].sure |= sure;
        }
        links
    }

    /// What `of` uses: one for each function or type of the checkout, in the order it first does.
    pub fn calls(&self, of: At) -> Vec<Link> {
        let Some(def) = self.def(of) else { return Vec::new() };
        let mut links: Vec<Link> = Vec::new();
        let mut known: HashSet<(String, bool)> = HashSet::new();
        let inside = |one: &&Use| def.lines[0] <= one.line && one.line <= def.lines[1];
        for one in self.files[of.0].parsed.uses.iter().filter(inside) {
            let (meant, sure) = self.meant(of.0, one);
            // One place for a name: of several it may mean, the nearest file's.
            let near = |at: &At| (at.0 != of.0, at.0.abs_diff(of.0));
            let Some(to) = meant.iter().min_by_key(|at| near(at)).filter(|to| **to != of) else { continue };
            let line = self.files[to.0].parsed.defs[to.1].lines[0];
            if let Some(link) = links.iter_mut().find(|link| (link.file, link.def) == (to.0, Some(to.1))) {
                link.times += 1;
                link.sure |= sure;
            } else if sure || known.insert((one.name.clone(), sure)) {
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
        Def { what: What::Function, name: name.into(), owner, of_trait: None, lines, open, test: false }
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
        let open = index.named("src/rail.rs", "open", 1).unwrap();
        assert_eq!(index.callers(open), [Link { file: 1, def: Some(0), line: 2, times: 2, sure: true }]);
        assert!(index.callers(index.named("src/rail.rs", "shut", 5).unwrap()).is_empty());
        let go = index.named("src/main.rs", "go", 0).unwrap();
        assert_eq!(index.calls(go), [Link { file: 0, def: Some(0), line: 0, times: 2, sure: true }]);
        assert_eq!((index.named("src/main.rs", "open", 0), index.named("no.rs", "go", 0)), (None, None));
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
        assert_eq!(index.named("b.rs", "draw", 7), Some((1, 1)));
    }
}
