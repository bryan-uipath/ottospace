//! A code file's functions and types and the names it uses, read off its tree (`ottospace_core::uses`
//! says what each name means).

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use ottospace_core::city_kinds::{self, FileKind};
use ottospace_core::model::rail_uses::{End, Links, Of};
use ottospace_core::uses::{Def, File, How, Index, Link, Parsed, Use, What, owner, plain, reads, what};
use ottospace_core::viewer::{Lang, lang_of};
use tree_sitter::Node;

use crate::{outline, syntax};

/// A file that takes longer to parse is left out.
const BUDGET: Duration = Duration::from_secs(4);
/// Nodes deeper in one another are not read: a file nested without end (`((((`) would run the stack out.
const DEEP: usize = 300;

/// `path` is a test's.
fn is_test(path: &str) -> bool {
    city_kinds::kind(path) == Some(FileKind::Test)
}

/// A name, whatever it names.
fn is_name(node: Node) -> bool {
    let kind = node.kind();
    matches!(
        kind,
        "identifier"
            | "field_identifier"
            | "type_identifier"
            | "property_identifier"
            | "private_property_identifier"
            | "namespace_identifier"
            | "constant"
            | "name"
    )
}

/// The last name of a path or type: `b` of `a::b`, `Foo` of `Foo<T>`.
fn last<'a>(node: Node, text: &'a str) -> Option<&'a str> {
    let said = text.get(node.byte_range())?;
    let said = said.split('<').next()?.trim_end_matches(':');
    said.rsplit(|c: char| !c.is_alphanumeric() && c != '_' && c != '$').find(|part| !part.is_empty())
}

/// The part of a tree the walk is in.
#[derive(Clone, Default)]
struct Within {
    /// The type or module around, and the trait it is for.
    owner: Option<String>,
    in_mod: bool,
    of_trait: Option<String>,
    /// The function around, by place.
    by: Option<usize>,
    test: bool,
    /// A trait's, or an `impl` of one: seen where the trait is.
    shared: bool,
}

struct Walk<'a, 't> {
    /// The nodes around the one the walk is at, the nearest last; and those beside it: two before, one after. A
    /// node finds its own only from the tree's top.
    ups: Vec<Node<'t>>,
    beside: [Option<Node<'t>>; 3],
    text: &'a str,
    rust: bool,
    /// A name lives in its block; else (Python) in its whole function.
    blocks: bool,
    /// A script that marks each name it lets out (`export function`), with no list of them (`export { a, b }`).
    marks: bool,
    out: Parsed,
    /// Where each use stands, by byte.
    at: Vec<usize>,
    /// A name as this file says it: as its own module does, and that module.
    imports: HashMap<String, (String, String)>,
    /// Each function's own names, parameters and variables, and the bytes each is seen in.
    locals: HashMap<(usize, String), Vec<Range<usize>>>,
}

impl<'t> Walk<'_, 't> {
    /// The `n`th node around the one the walk is at, from 1.
    fn up(&self, n: usize) -> Option<Node<'t>> {
        self.ups.len().checked_sub(n).map(|at| self.ups[at])
    }

    fn said(&self, node: Node) -> &str {
        self.text.get(node.byte_range()).unwrap_or_default()
    }

    /// `use a::b::{c, d as e}`, `import { c } from './b'`, `from b import c`: `c` is `b`'s.
    fn import(&mut self, node: Node, from: Option<&str>, deep: usize) {
        if deep > DEEP {
            return;
        }
        let field = |name| node.child_by_field_name(name);
        let from = match node.kind() {
            "scoped_use_list" | "scoped_identifier" => {
                field("path").and_then(|path| last(path, self.text)).map(String::from)
            }
            "import_statement" => field("source").and_then(|source| {
                let said = self.said(source).trim_matches(['"', '\'', '`']);
                let (folder, name) = said.rsplit_once('/').unwrap_or(("", said));
                let name = name.split('.').find(|part| !part.is_empty())?;
                Some(if name == "index" { folder.rsplit('/').next()? } else { name }.to_string())
            }),
            "import_from_statement" => field("module_name").and_then(|from| last(from, self.text)).map(String::from),
            _ => None,
        }
        .or(from.map(String::from));
        let mut comes = |name: &str, said: &str, from: String| {
            self.imports.entry(said.to_string()).or_insert_with(|| (name.to_string(), from));
        };
        // `a::b as c`, `{ b as c }`
        if let Some(alias) = field("alias") {
            let name = field("path").or(field("name"));
            let within = name.and_then(|name| name.child_by_field_name("path")).and_then(|path| last(path, self.text));
            let said = self.text.get(alias.byte_range());
            if let (Some(name), Some(said), Some(from)) =
                (name.and_then(|name| last(name, self.text)), said, within.map(String::from).or(from))
            {
                comes(name, said, from);
            }
            return;
        }
        if is_name(node) {
            if let (Some(name), Some(from)) = (self.text.get(node.byte_range()), from) {
                comes(name, name, from);
            }
            return;
        }
        // Of a path its last name is what comes in.
        if node.kind() == "scoped_identifier" {
            return field("name").map_or((), |name| self.import(name, from.as_deref(), deep + 1));
        }
        let mut cursor = node.walk();
        let inner: Vec<Node> = node.named_children(&mut cursor).collect();
        for child in inner {
            self.import(child, from.as_deref(), deep + 1);
        }
    }

    /// The names a pattern binds, for the bytes of `seen`.
    fn bind(&mut self, node: Node, by: usize, seen: &Range<usize>, deep: usize) {
        if deep > DEEP {
            return;
        }
        if node.kind() == "identifier" || node.kind().starts_with("shorthand") {
            let said = self.said(node).to_string();
            self.locals.entry((by, said)).or_default().push(seen.clone());
            return;
        }
        // The path of `Some(x)`, a type, a default value, an arm's `if`: not bound.
        let skip = ["type", "value", "right", "condition"].map(|name| node.child_by_field_name(name));
        let mut cursor = node.walk();
        let inner: Vec<Node> = node.named_children(&mut cursor).collect();
        for (at, child) in inner.into_iter().enumerate() {
            let path = at == 0 && matches!(node.kind(), "tuple_struct_pattern" | "struct_pattern");
            if !path && !skip.contains(&Some(child)) {
                self.bind(child, by, seen, deep + 1);
            }
        }
    }

    fn binds(&mut self, node: Node, by: usize) {
        let field = |name| node.child_by_field_name(name);
        let pattern = match node.kind() {
            "let_declaration" | "parameter" | "for_expression" | "let_condition" | "match_arm" => field("pattern"),
            "closure_parameters" | "formal_parameters" | "parameters" | "parameter_list" | "lambda_parameters" => {
                Some(node)
            }
            "variable_declarator" => field("name").filter(|_| outline::kind(node).is_none()),
            "assignment" | "short_var_declaration" | "for_in_statement" | "for_statement" => field("left"),
            _ => None,
        };
        if let Some(pattern) = pattern {
            // From where its value ends (`let f = f()` calls the other `f`) to the end of the block around.
            let value = match node.kind() {
                "match_arm" => None,
                _ => field("value").or(field("right")).filter(|value| value.start_byte() >= pattern.end_byte()),
            };
            let from = value.map_or(pattern.start_byte(), |value| value.end_byte());
            let around = |up: &&Node| {
                let kind = up.kind();
                let holds =
                    ["function", "closure", "lambda", "method", "constructor"].iter().any(|of| kind.contains(of));
                holds && !kind.ends_with("parameters")
                    || kind.ends_with("block")
                    || ["if_", "while_", "for_", "match_arm"].iter().any(|of| kind.starts_with(of))
            };
            let block = [&node].into_iter().chain(self.ups.iter().rev()).find(around).filter(|_| self.blocks);
            let to = block.map_or(usize::MAX, |up| up.end_byte());
            self.bind(pattern, by, &(from..to), self.ups.len());
        }
    }

    /// How a name's node uses it; none: it is not a use of a function or type.
    fn how(&self, node: Node<'t>) -> Option<How> {
        let up = self.up(1)?;
        let is = |of: Node, name: &str, child: Node| of.child_by_field_name(name) == Some(child);
        // Node `node`, the `n`th up from here, is what a call calls.
        let called = |node: Node<'t>, n: usize| {
            // `f::<T>(..)`: the whole of it is called.
            let whole = self.up(n + 1).filter(|up| up.kind() == "generic_function");
            let (node, up) =
                if whole.is_some() { (whole.unwrap_or(node), self.up(n + 2)) } else { (node, self.up(n + 1)) };
            up.is_some_and(|up| {
                (["call", "invocation"].iter().any(|kind| up.kind().contains(kind))
                    || up.kind().contains("new")
                    || up.kind().contains("creation"))
                    && ["function", "constructor", "method"].iter().any(|name| is(up, name, node))
            })
        };
        let method = |on: Option<Node>| {
            let own = on.is_some_and(|on| matches!(self.said(on), "self" | "this" | "cls"));
            How::Method { own, on: on.and_then(|on| last(on, self.text)).unwrap_or_default().to_lowercase() }
        };
        match up.kind() {
            // A macro's: no tree, only what stands beside it.
            "token_tree" => {
                let [on, before, next] = self.beside;
                let before = before.map(|node| node.kind());
                let call = next.is_some_and(|next| self.said(next).starts_with('('));
                match before {
                    Some(".") if call => Some(method(on)),
                    Some("::") => Some(How::In(on.and_then(|on| last(on, self.text))?.to_string())),
                    Some(".") => None,
                    _ if call => Some(How::Plain(None)),
                    _ => self.said(node).starts_with(char::is_uppercase).then(|| How::Type(None)),
                }
            }
            "field_expression"
            | "member_expression"
            | "attribute"
            | "selector_expression"
            | "member_access_expression"
                if ["field", "property", "attribute", "name"].iter().any(|name| is(up, name, node)) =>
            {
                let on = ["value", "object", "operand", "argument", "expression"]
                    .iter()
                    .find_map(|name| up.child_by_field_name(name));
                // A module as a value: `import * as api`, Go's packages.
                let module = on.filter(|on| is_name(*on)).and_then(|on| self.imports.get(self.said(on)));
                called(up, 1).then(|| match module {
                    Some((_, module)) if !self.rust => How::In(module.clone()),
                    _ => method(on),
                })
            }
            // Java, Ruby, PHP: a call names its method itself.
            "method_invocation" | "call" | "method_call_expression" | "member_call_expression"
                if is(up, "name", node) || is(up, "method", node) =>
            {
                let on = up.child_by_field_name("object").or(up.child_by_field_name("receiver"));
                Some(on.map_or(How::Method { own: true, on: String::new() }, |on| method(Some(on))))
            }
            "scoped_identifier" | "scoped_type_identifier" | "qualified_identifier" if is(up, "name", node) => {
                let on = up.child_by_field_name("path").or(up.child_by_field_name("scope"));
                let on = on.and_then(|on| last(on, self.text))?.to_string();
                // A type by its path: its module.
                let of_type = node.kind() == "type_identifier";
                Some(if of_type { How::Type(Some(on)) } else { How::In(on) })
            }
            // `Type::..`, `module::..`: only a type is one of ours.
            "scoped_identifier" | "scoped_type_identifier" | "qualified_identifier" => {
                self.said(node).starts_with(char::is_uppercase).then(|| How::Type(None))
            }
            _ if node.kind() == "type_identifier" => Some(How::Type(None)),
            _ if node.kind() != "identifier" && node.kind() != "constant" && node.kind() != "name" => None,
            _ if called(node, 0) => Some(How::Plain(None)),
            // Handed on: `map(parse)`.
            "arguments" | "argument_list" | "field_initializer" | "pair" | "array_expression" | "array"
            | "jsx_expression" => {
                let said = self.said(node);
                let name = self.rust && said.starts_with(char::is_uppercase);
                (!name).then(|| How::Plain(None))
            }
            // `<Foo />`
            "jsx_opening_element" | "jsx_self_closing_element" => Some(How::Plain(None)),
            "struct_expression" | "tuple_struct_pattern" => Some(How::Type(None)),
            _ => None,
        }
    }

    fn is_open(&self, node: Node, within: &Within) -> bool {
        if within.by.is_some() {
            return false;
        }
        let mut cursor = node.walk();
        if self.rust {
            return within.shared || node.children(&mut cursor).any(|child| child.kind() == "visibility_modifier");
        }
        let exported = self.ups.iter().rev().take(3);
        !self.marks || within.owner.is_some() || exported.into_iter().any(|up| up.kind() == "export_statement")
    }

    fn walk(&mut self, node: Node<'t>, within: &Within, marked: bool) {
        if matches!(node.kind(), "use_declaration" | "import_statement" | "import_from_statement") {
            return self.import(node, None, self.ups.len());
        }
        if self.ups.len() > DEEP || node.kind().ends_with("comment") {
            return;
        }
        let mut inner = within.clone();
        let part = node.is_named().then(|| outline::kind(node).zip(outline::name(node, self.text))).flatten();
        if let Some((kind, name)) = part {
            let lines = [node.start_position().row as u32, node.end_position().row as u32];
            let test = within.test || marked;
            if let Some(what) = what(kind) {
                let open = self.is_open(node, within);
                let (owner, of_trait, in_mod) = (within.owner.clone(), within.of_trait.clone(), within.in_mod);
                self.out.defs.push(Def { what, name: name.clone(), owner, of_trait, in_mod, lines, open, test });
                if what == What::Function {
                    inner = Within { by: Some(self.out.defs.len() - 1), test, ..Default::default() };
                    // One inside a Rust method is a free one.
                    inner.owner = within.owner.clone().filter(|_| !self.rust);
                }
            }
            if what(kind) != Some(What::Function) {
                let (does, of) = name.split_once(" for ").map_or((None, name.as_str()), |(a, b)| (Some(a), b));
                let tests = kind == "mod" && matches!(of, "tests" | "test");
                let owner = owner(kind, &name);
                let shared = does.is_some() || kind == "trait";
                let in_mod = kind == "mod";
                inner = Within {
                    owner,
                    in_mod,
                    of_trait: does.map(|does| plain(does).to_string()),
                    by: within.by,
                    test: test || tests,
                    shared,
                };
            }
        } else if let Some(by) = within.by {
            self.binds(node, by);
        }
        if is_name(node)
            && let Some(how) = self.how(node)
        {
            self.at.push(node.start_byte());
            let name = self.said(node).to_string();
            self.out.uses.push(Use { name, line: node.start_position().row as u32, how, by: within.by });
        }
        // The name it is defined by is no use of it.
        let own_name = part_name(node);
        let mut cursor = node.walk();
        let children: Vec<Node> = node.children(&mut cursor).collect();
        // An attribute stands before what it marks.
        let mut marked = false;
        self.ups.push(node);
        for (at, child) in children.iter().copied().enumerate() {
            if child.kind() == "attribute_item" {
                let said = self.said(child);
                marked |= ["cfg(test)", "test]", "::test(", "cfg(all(test", "cfg(any(test"]
                    .iter()
                    .any(|mark| said.contains(mark));
                continue;
            }
            if Some(child) != own_name {
                let before = |n| at.checked_sub(n).map(|at| children[at]);
                self.beside = [before(2), before(1), children.get(at + 1).copied()];
                self.walk(child, &inner, marked);
            }
            if !child.kind().ends_with("comment") {
                marked = false;
            }
        }
        self.ups.pop();
    }
}

/// The name of a part, of a node that is one.
fn part_name(node: Node) -> Option<Node> {
    outline::kind(node)?;
    node.child_by_field_name("name")
}

/// What file `path` defines and uses; none: not code here.
pub(crate) fn parsed(path: &str, text: &str) -> Option<Parsed> {
    let lang = lang_of(path)?;
    if !reads(path) {
        return None;
    }
    let tree = syntax::parse(lang, text, syntax::deadline(BUDGET))?;
    let script = matches!(lang, Lang::TypeScript | Lang::Tsx | Lang::JavaScript);
    let mut walk = Walk {
        ups: Vec::new(),
        beside: [None; 3],
        text,
        rust: lang == Lang::Rust,
        blocks: !matches!(lang, Lang::Python | Lang::Ruby | Lang::Php),
        marks: script && !["export {", "module.exports", "export default"].iter().any(|list| text.contains(list)),
        out: Parsed::default(),
        at: Vec::new(),
        imports: HashMap::new(),
        locals: HashMap::new(),
    };
    walk.walk(tree.root_node(), &Within { test: is_test(path), ..Default::default() }, false);
    let Walk { mut out, locals, imports, at, .. } = walk;
    // A variable by that name is what is meant.
    let mut at = at.into_iter();
    out.uses.retain(|one| {
        let at = at.next().unwrap_or_default();
        let seen = one.by.and_then(|by| locals.get(&(by, one.name.clone())));
        !(matches!(one.how, How::Plain(_)) && seen.is_some_and(|all| all.iter().any(|seen| seen.contains(&at))))
    });
    // Imports may stand under what uses them.
    for one in &mut out.uses {
        match &mut one.how {
            How::Plain(from @ None) | How::Type(from @ None) => {
                if let Some((name, module)) = imports.get(&one.name) {
                    (one.name, *from) = (name.clone(), Some(module.clone()));
                }
            }
            How::In(on) => {
                if let Some((name, _)) = imports.get(on) {
                    *on = name.clone();
                }
            }
            _ => {}
        }
    }
    Some(out)
}

/// The files of a checkout read last, each parsed once until it changes, and what they say together.
#[derive(Default)]
pub(crate) struct Kept {
    root: String,
    files: HashMap<String, Read>,
    index: Option<Arc<Index>>,
}

/// A file as last read: its size, when it changed, and what is in it; none: no code.
type Read = ((u64, Option<SystemTime>), Option<Arc<Parsed>>);

/// Past these a checkout has no callers to show: half of them would read as all.
const MOST: (usize, u64, Duration) = (100_000, 64 << 20, Duration::from_secs(60));
/// A file larger is generated, most likely: left out.
const LARGE: u64 = 2 << 20;

fn read_code(path: &Path) -> Option<String> {
    String::from_utf8(crate::collect::read_plain(path, LARGE)?).ok()
}

impl Kept {
    /// The checkout at `root` as it is now; none: git could not list it.
    fn read(&mut self, root: &str, roots: &[String]) -> Option<Arc<Index>> {
        if self.root != root {
            *self = Kept { root: root.into(), ..Kept::default() };
        }
        let top = Path::new(root).canonicalize().ok()?;
        let code = |name: &str| reads(name);
        let (listed, _) = crate::city::checkout_files(&top, roots, MOST, true, &[], &code, &|| false)?;
        let mut files = HashMap::new();
        let mut unread = Vec::new();
        for (name, size) in listed.into_iter().filter(|(_, size)| *size <= LARGE) {
            let stamp = (size, std::fs::symlink_metadata(top.join(&name)).and_then(|at| at.modified()).ok());
            match self.files.remove(&name).filter(|(was, _)| *was == stamp) {
                Some(kept) => drop(files.insert(name, kept)),
                None => unread.push((name, stamp)),
            }
        }
        // None changed, none gone: as it was.
        if unread.is_empty() && self.files.is_empty() && self.index.is_some() {
            self.files = files;
            return self.index.clone();
        }
        let next = AtomicUsize::new(0);
        let some = || {
            let mut out = Vec::new();
            while let Some((name, stamp)) = unread.get(next.fetch_add(1, Ordering::Relaxed)) {
                let read = read_code(&top.join(name)).and_then(|text| parsed(name, &text)).map(Arc::new);
                out.push((name.clone(), (*stamp, read)));
            }
            out
        };
        // Some cores are the agents'.
        let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 6));
        let read: Vec<_> = std::thread::scope(|s| {
            let all: Vec<_> = (0..threads).map(|_| s.spawn(some)).collect();
            all.into_iter().flat_map(|one| one.join().unwrap_or_default()).collect()
        });
        files.extend(read);
        self.files = files;
        let code = |(path, (_, parsed)): (&String, &Read)| Some(File { path: path.clone(), parsed: parsed.clone()? });
        let mut all: Vec<File> = self.files.iter().filter_map(code).collect();
        all.sort_by(|a, b| a.path.cmp(&b.path));
        self.index = Some(Arc::new(Index::new(all)));
        self.index.clone()
    }
}

/// Who calls `of` and what it uses; none: it is not there. Slow the first time: not for the main thread.
pub(crate) fn linked(of: &Of, roots: &[String], kept: &Mutex<Kept>) -> Option<Links> {
    let index = kept.lock().unwrap_or_else(|held| held.into_inner()).read(&of.root, roots)?;
    let at = index.named(&of.path, &of.name, of.line, Some(&of.owner))?;
    let end = |link: Link| {
        let file = &index.files()[link.file];
        let def = link.def.and_then(|def| file.parsed.defs.get(def));
        End {
            path: file.path.clone(),
            name: def.map(|def| def.name.clone()),
            line: link.line,
            times: link.times,
            sure: link.sure,
            test: def.map_or_else(|| is_test(&file.path), |def| def.test),
        }
    };
    let ends = |links: Vec<Link>| links.into_iter().map(end).collect();
    Some(Links { callers: ends(index.callers(at)), uses: ends(index.calls(at)) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rust_files_functions_and_calls_are_read() {
        let text = "use crate::rail::{open, Rail as R};\n\nimpl Rail {\n    pub fn go(&self) {\n        open(1);\n        self.shut();\n        let open2 = 1;\n    }\n    fn shut(&self) {}\n}\n#[cfg(test)]\nmod tests {\n    fn t() { super::open(2); }\n}\n";
        let all = parsed("src/a.rs", text).unwrap();
        let defs: Vec<_> = all.defs.iter().map(|d| (d.name.as_str(), d.owner.as_deref(), d.open, d.test)).collect();
        assert_eq!(
            defs,
            [("go", Some("Rail"), true, false), ("shut", Some("Rail"), false, false), ("t", None, false, true)]
        );
        let calls: Vec<_> = all.uses.iter().filter(|u| !matches!(u.how, How::Type(_))).collect();
        let said: Vec<_> = calls.iter().map(|u| (u.name.as_str(), u.line, u.by)).collect();
        assert_eq!(said, [("open", 4, Some(0)), ("shut", 5, Some(0)), ("open", 12, Some(2))]);
        assert_eq!(calls[0].how, How::Plain(Some("rail".into())));
        assert!(matches!(calls[1].how, How::Method { own: true, .. }));
    }

    /// The caret's function, by its outline, is the one the index has.
    #[test]
    fn a_functions_owner_is_the_same_by_its_outline() {
        let rust = "fn a() {}\nmod m {\n    impl<T> Go for x::S<T> {\n        fn b() { fn c() {} }\n    }\n    fn d() {}\n}\nmod tests {\n    fn e() {}\n}\n";
        for (path, text) in [("a.rs", rust), ("a.ts", "class A { go() { const f = () => 1; } }\nfunction g() {}\n")] {
            let tree = syntax::parse(lang_of(path).unwrap(), text, syntax::deadline(BUDGET)).unwrap();
            let outline = outline::outline(&tree, text);
            let parts = (0..outline.len()).filter_map(|at| outline.get(at));
            let parts = parts.filter(|part| what(part.kind) == Some(What::Function));
            let by_outline: Vec<_> =
                parts.map(|part| (part.name.clone(), ottospace_core::uses::owner_in(path, &outline, part))).collect();
            let defs = parsed(path, text).unwrap().defs.into_iter().filter(|def| def.what == What::Function);
            assert_eq!(by_outline, defs.map(|def| (def.name, def.owner)).collect::<Vec<_>>(), "{path}");
        }
    }

    #[test]
    fn a_file_nested_without_end_is_read_as_far_as_it_goes() {
        let deep = |open: &str, shut: &str| format!("{}a{}", open.repeat(50_000), shut.repeat(50_000));
        let said = [
            format!("use {};\nfn f() {{ go(); }}\n", deep("a::{", "}")),
            format!("fn f() {{ go(); let {} = 1; }}\n", deep("(", ",)")),
            format!("fn f() {{ go(); {}; }}\n", deep("(", ")")),
        ];
        for text in said {
            let all = parsed("src/a.rs", &text).unwrap();
            assert!(all.defs.iter().any(|def| def.name == "f"), "{}", &text[..40]);
        }
    }

    #[test]
    fn a_scripts_imports_say_where_a_name_is_from() {
        let text = "import { load } from './api/store';\nexport function go(load2: number) {\n  return load(load2);\n}\nfunction mine() { go(1); }\n";
        let all = parsed("src/a.ts", text).unwrap();
        let open: Vec<_> = all.defs.iter().map(|d| (d.name.as_str(), d.open)).collect();
        assert_eq!(open, [("go", true), ("mine", false)]);
        assert_eq!((all.uses[0].name.as_str(), &all.uses[0].how), ("load", &How::Plain(Some("store".into()))));
        assert!(parsed("a.json", "{}").is_none());
    }

    /// The names a file's functions use plainly, each with its module.
    fn plain(path: &str, text: &str) -> Vec<(String, Option<String>)> {
        let all = parsed(path, text).unwrap();
        let plain = all.uses.into_iter().filter_map(|one| match one.how {
            How::Plain(from) => Some((one.name, from)),
            _ => None,
        });
        plain.collect()
    }

    #[test]
    fn a_variable_hides_a_function_only_where_it_is_seen() {
        let names = |text: &str| plain("src/a.rs", text).into_iter().map(|(name, _)| name).collect::<Vec<_>>();
        assert_eq!(names("fn a() { let load = load(1); load(2); }"), ["load"]);
        assert_eq!(names("fn a() { { let load = 1; load(); } load(2); }"), ["load"]);
        assert_eq!(names("fn a(load: F) { load(2); }"), [""; 0]);
        assert_eq!(names("fn a() { b(|load| load(1)); load(2); }"), ["b", "load"]);
        assert_eq!(names("fn a() { match x { Some(n) if big(n) => big(n), big => big() } }"), ["big", "big"]);
        assert_eq!(names("fn a() { if let Some(load) = load() { load(); } load(); }"), ["load", "load"]);
        assert_eq!(names("fn a() { for go in go() { go(); } go(); }"), ["go", "go"]);
    }

    #[test]
    fn a_name_brought_in_as_another_is_its_own() {
        let from = |name: &str, module: &str| (name.to_string(), Some(module.to_string()));
        assert_eq!(plain("a.rs", "use crate::rail::open as show;\nfn a() { show(); }"), [from("open", "rail")]);
        assert_eq!(plain("a.rs", "use crate::rail::{open as show};\nfn a() { show(); }"), [from("open", "rail")]);
        let text = "import { load as fetchIt } from './store';\nfunction a() { fetchIt(); }";
        assert_eq!(plain("a.ts", text), [from("load", "store")]);
        assert_eq!(plain("a.py", "from store import load as get\ndef a():\n    get()\n"), [from("load", "store")]);
    }

    /// Each language `reads` names: a function's caller in another file, and a method's in its own.
    #[test]
    fn a_call_is_found_in_every_language_read() {
        let sources: [(&str, &str, &str); 7] = [
            ("rs", "pub fn load() {}\n", "use crate::store::load;\nfn go() { load(); }\n"),
            ("ts", "export function load() {}\n", "import { load } from './store';\nfunction go() { load(); }\n"),
            ("py", "def load():\n    pass\n", "from store import load\ndef go():\n    load()\n"),
            ("java", "class Store { static void load() {} }\n", "class A { void go() { Store.load(); } }\n"),
            ("cs", "class Store { public static void load() {} }\n", "class A { void go() { Store.load(); } }\n"),
            ("rb", "class Store\n  def load\n  end\nend\n", "def go\n  store = Store.new\n  store.load\nend\n"),
            ("php", "<?php\nfunction load() {}\n", "<?php\nfunction go() { load(); }\n"),
        ];
        for (ext, store, user) in sources {
            let file = |name: &str, text: &str| {
                let path = format!("{name}.{ext}");
                File { parsed: parsed(&path, text).unwrap().into(), path }
            };
            let index = Index::new(vec![file("store", store), file("user", user)]);
            let load = index.named(&format!("store.{ext}"), "load", 0, None).unwrap();
            let callers: Vec<_> = index.callers(load).iter().map(|link| (link.file, link.def.is_some())).collect();
            assert_eq!(callers, [(1, true)], "{ext}");
        }
        assert!(!reads("a.go") && !reads("a.cpp") && !reads("a.json"));
    }

    #[test]
    fn a_function_inside_another_or_a_module_is_called_there() {
        let text = "impl Rail {\n    fn go(&self) {\n        fn step() {}\n        step();\n    }\n}\nmod imp {\n    fn help() {}\n    pub fn run() { help(); }\n}\n";
        let index = Index::new(vec![File { path: "a.rs".into(), parsed: parsed("a.rs", text).unwrap().into() }]);
        for name in ["step", "help"] {
            assert_eq!(index.callers(index.named("a.rs", name, 0, None).unwrap()).len(), 1, "{name}");
        }
    }
}
