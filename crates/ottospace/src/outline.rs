//! A code file's modules, types and functions (`ottospace_core::outline`), read off the tree its
//! colours come from.

use ottospace_core::outline::Outline;
use tree_sitter::{Node, Tree};

/// The most parts of one file: past it, the rest are left out.
const MAX: usize = 5_000;
/// A name longer than this is cut: `impl` of a long type.
const MAX_NAME: usize = 80;

/// What a node of any grammar here is called, if it is a part. One table: a kind of node means the
/// same in each grammar that has it.
fn kind(node: Node) -> Option<&'static str> {
    Some(match node.kind() {
        "function_item" => "fn",
        "mod_item" => "mod",
        "impl_item" => "impl",
        "trait_item" => "trait",
        "struct_item" | "struct_declaration" => "struct",
        "enum_item" | "enum_declaration" => "enum",
        "union_item" => "union",
        "macro_definition" => "macro",
        "class_declaration" | "abstract_class_declaration" | "class_definition" | "class" => "class",
        "interface_declaration" => "interface",
        "record_declaration" => "record",
        "trait_declaration" => "trait",
        "internal_module" | "namespace_declaration" | "namespace_definition" => "namespace",
        "module" => "module",
        "function_declaration" | "generator_function_declaration" | "function_definition" => "function",
        "method_definition" | "method_declaration" | "method" | "singleton_method" => "method",
        "constructor_declaration" => "constructor",
        "type_spec" => "type",
        // Only one with a body: else a use of the type.
        "class_specifier" if node.child_by_field_name("body").is_some() => "class",
        "struct_specifier" if node.child_by_field_name("body").is_some() => "struct",
        // `const go = () => ..`
        "variable_declarator" => {
            let value = node.child_by_field_name("value")?;
            matches!(value.kind(), "arrow_function" | "function_expression").then_some("function")?
        }
        _ => return None,
    })
}

/// Its name: its own, an `impl`'s trait and type, or (C) the one its declarator ends at.
fn name(node: Node, text: &str) -> Option<String> {
    let said = |node: Node| text.get(node.byte_range());
    let field = |name| node.child_by_field_name(name);
    let name = match (field("name"), field("type")) {
        (Some(name), _) => said(name)?.to_string(),
        (None, Some(of)) if node.kind() == "impl_item" => match field("trait") {
            Some(does) => format!("{} for {}", said(does)?, said(of)?),
            None => said(of)?.to_string(),
        },
        _ => {
            let mut at = field("declarator")?;
            while let Some(inner) = at.child_by_field_name("declarator") {
                at = inner;
            }
            said(at)?.to_string()
        }
    };
    // Over several lines: one.
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(name.chars().take(MAX_NAME).collect()).filter(|name: &String| !name.is_empty())
}

/// The parts of `text`, parsed as `tree`.
pub(crate) fn outline(tree: &Tree, text: &str) -> Outline {
    let (mut out, mut cursor) = (Outline::default(), tree.walk());
    // The part around each node on the way down to the cursor's.
    let mut ups: Vec<Option<usize>> = vec![None];
    loop {
        let node = cursor.node();
        let around = ups.last().copied().flatten();
        let part = node.is_named().then(|| kind(node).zip(name(node, text))).flatten();
        let here = match part {
            Some((kind, name)) => {
                let lines = [node.start_position().row as u32, node.end_position().row as u32];
                Some(out.push(kind, name, lines, around))
            }
            None => around,
        };
        if out.len() >= MAX {
            return out;
        }
        if cursor.goto_first_child() {
            ups.push(here);
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return out;
            }
            ups.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use ottospace_core::viewer::lang_of;

    use super::*;
    use crate::syntax;

    /// `mod a > fn b` for each part of `text`, in order.
    fn said(path: &str, text: &str) -> Vec<String> {
        let lang = lang_of(path).unwrap_or_else(|| panic!("{path}: no grammar"));
        let tree = syntax::parse(lang, text, syntax::deadline(Duration::from_secs(20))).expect("parsed");
        let all = outline(&tree, text);
        let one = |n: usize| all.get(n).map(|part| format!("{} {}", part.kind, part.name)).unwrap_or_default();
        let path = |n: usize| {
            let ups: Vec<_> = std::iter::successors(Some(n), |n| all.up(*n)).map(one).collect();
            ups.into_iter().rev().collect::<Vec<_>>().join(" > ")
        };
        (0..all.len()).map(path).collect()
    }

    #[test]
    fn each_language_says_its_modules_types_and_functions() {
        let rust = "mod m {\n struct S;\n impl<T> Go for S<T> {\n  fn a() { fn b() {} }\n }\n}\ntrait T { fn c(); }\n";
        let of = ["mod m", "mod m > struct S", "mod m > impl Go for S<T>", "mod m > impl Go for S<T> > fn a"];
        let rest = ["mod m > impl Go for S<T> > fn a > fn b", "trait T"];
        assert_eq!(said("a.rs", rust), [&of[..], &rest[..]].concat());
        for (path, text, says) in [
            (
                "a.ts",
                "class A { go() {} }\nconst f = () => 1;\nconst n = 1;\n",
                "class A|class A > method go|function f",
            ),
            ("a.tsx", "export function App() { return <p/>; }\n", "function App"),
            ("a.py", "class A:\n    def go(self):\n        pass\n", "class A|class A > function go"),
            ("a.go", "package p\ntype S struct{}\nfunc (s S) Go() {}\nfunc f() {}\n", "type S|method Go|function f"),
            ("a.c", "struct s { int a; };\nstatic char *f(int a) { struct s b; }\n", "struct s|function f"),
            (
                "a.cpp",
                "namespace n { class A { void go() {} }; }\n",
                "namespace n|namespace n > class A|namespace n > class A > function go",
            ),
            ("a.java", "class A { A() {} void go() {} }\n", "class A|class A > constructor A|class A > method go"),
            (
                "a.cs",
                "namespace N { class A { void Go() {} } }\n",
                "namespace N|namespace N > class A|namespace N > class A > method Go",
            ),
            (
                "a.rb",
                "module M\n class A\n  def go\n  end\n end\nend\n",
                "module M|module M > class A|module M > class A > method go",
            ),
            ("a.php", "<?php class A { function go() {} }\n", "class A|class A > method go"),
            ("a.lua", "function go() end\n", "function go"),
            ("a.json", "{\"a\": 1}", ""),
        ] {
            assert_eq!(said(path, text).join("|"), says, "{path}");
        }
    }
}
