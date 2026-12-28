//! The servers we know how to start: a program's arguments and the files it reads. Its path is the
//! user's to give.

use std::path::Path;

use serde_json::{Value, json};

/// How one server is started.
pub struct Known {
    pub name: &'static str,
    pub args: &'static [&'static str],
    /// A file's extension and the protocol's name for its language.
    languages: &'static [(&'static str, &'static str)],
    options: fn() -> Value,
}

impl Known {
    /// Its own settings, sent as it starts.
    pub fn options(&self) -> Value {
        (self.options)()
    }

    /// The protocol's name for `file`'s language; none for one it does not read.
    pub fn language(&self, file: &Path) -> Option<&'static str> {
        let extension = file.extension()?;
        self.languages.iter().find(|(of, _)| extension.eq_ignore_ascii_case(of)).map(|(_, language)| *language)
    }
}

/// TypeScript 7 or later: its compiler is its server.
pub const TYPESCRIPT: Known = Known {
    name: "typescript",
    args: &["--lsp", "--stdio"],
    languages: &[
        ("ts", "typescript"),
        ("mts", "typescript"),
        ("cts", "typescript"),
        ("tsx", "typescriptreact"),
        ("js", "javascript"),
        ("mjs", "javascript"),
        ("cjs", "javascript"),
        ("jsx", "javascriptreact"),
    ],
    options: || Value::Null,
};

/// Build scripts and proc macros off, nothing indexed ahead: a third of the memory (the plan's A0).
/// Not a sandbox: the repository's `.cargo/config.toml` or `rust-analyzer.toml` can still name
/// programs to run. Start it only in a repository the user trusts.
pub const RUST: Known = Known {
    name: "rust-analyzer",
    args: &[],
    languages: &[("rs", "rust")],
    options: || {
        json!({
            "checkOnSave": false,
            "cachePriming": { "enable": false },
            "cargo": { "buildScripts": { "enable": false } },
            "procMacro": { "enable": false },
        })
    },
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_by_the_server_of_its_language() {
        assert_eq!(TYPESCRIPT.language(Path::new("/a/b.tsx")), Some("typescriptreact"));
        assert_eq!(TYPESCRIPT.language(Path::new("/a/B.TS")), Some("typescript"));
        assert_eq!(TYPESCRIPT.language(Path::new("/a/b.rs")), None);
        assert_eq!(RUST.language(Path::new("/a/b.rs")), Some("rust"));
        assert_eq!(RUST.language(Path::new("/a/Makefile")), None);
    }
}
