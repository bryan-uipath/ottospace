//! What a city layer may read of its checkout (`repo.files`, `repo.read` in `taloplex.ts`): the files git tracks, so not
//! `.git`, nor what git ignores (`.env`, a build). Never through a link.

use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use ottospace_core::applets::Refused;

/// The most of one file, of one answer, and of git's list.
const MOST_FILE: u64 = 4 << 20;
const MOST_READ: usize = 16 << 20;
const MOST_LIST: u64 = 64 << 20;

pub(crate) struct Checkout {
    top: PathBuf,
    /// Asked of git once a run.
    tracked: OnceCell<Option<BTreeSet<String>>>,
}

impl Checkout {
    pub(crate) fn at(folder: &str) -> Self {
        // With no link in it: `bytes` opens past none.
        let top = Path::new(folder).canonicalize().unwrap_or_else(|_| folder.into());
        Self { top, tracked: OnceCell::new() }
    }

    fn tracked(&self) -> Result<&BTreeSet<String>, Refused> {
        self.tracked.get_or_init(|| tracked(&self.top)).as_ref().ok_or(Refused::Unavailable)
    }

    /// As JSON: their paths from its top, `/` between.
    pub(super) fn files(&self) -> Result<String, Refused> {
        Ok(serde_json::json!(self.tracked()?).to_string())
    }

    /// As JSON, one for each of `paths`: its text; null for one git does not track, or that is no text of 4 MB or less.
    pub(super) fn read(&self, paths: &[String]) -> Result<String, Refused> {
        let tracked = self.tracked()?;
        // One file asked for a million times would go on long after the run was ended.
        if paths.len() > tracked.len().max(1000) {
            return Err(Refused::TooBig);
        }
        let (mut texts, mut left) = (Vec::new(), MOST_READ);
        for path in paths {
            let bytes = tracked.contains(path).then(|| self.bytes(path)).flatten();
            // One that is no text was read too.
            left = left.checked_sub(bytes.as_ref().map_or(0, Vec::len)).ok_or(Refused::TooBig)?;
            texts.push(bytes.and_then(|bytes| String::from_utf8(bytes).ok()));
        }
        Ok(serde_json::json!(texts).to_string())
    }

    fn bytes(&self, path: &str) -> Option<Vec<u8>> {
        // No link anywhere on the way, which may lead out; no wait for a pipe's other end.
        let flags = libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK;
        let file = std::fs::OpenOptions::new().read(true).custom_flags(flags).open(self.top.join(path)).ok()?;
        let plain = file.metadata().is_ok_and(|at| at.is_file() && at.len() <= MOST_FILE);
        let mut bytes = Vec::new();
        plain.then(|| file.take(MOST_FILE + 1).read_to_end(&mut bytes))?.ok()?;
        (bytes.len() as u64 <= MOST_FILE).then_some(bytes)
    }
}

/// The plain files git tracks in `top`: no link, no submodule.
fn tracked(top: &Path) -> Option<BTreeSet<String>> {
    let mut list = crate::child::git_read(top);
    list.args(["ls-files", "-z", "--stage"]);
    let said = crate::child::run(list, Duration::from_secs(5), MOST_LIST).ok().filter(|said| said.ok)?;
    // `100644 <hash> 0\t<path>`
    // A name that is no UTF-8 came as another's.
    let plain = |line: &str| {
        let (_, path) =
            line.split_once('\t').filter(|(_, path)| line.starts_with("100") && !path.contains('\u{fffd}'))?;
        // The index is a file as any other: one made by hand may name what is outside, or `.git`.
        let inside = |part| matches!(part, Component::Normal(name) if !name.eq_ignore_ascii_case(".git"));
        Path::new(path).components().all(inside).then(|| path.to_string())
    };
    (said.out.len() as u64 != MOST_LIST).then(|| said.out.split('\0').filter_map(plain).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn an_index_made_by_hand_leads_to_nothing_outside() {
        let dir = Scratch::dir(&format!("ottospace-config-ts-index-{}", std::process::id()));
        let top = dir.join("app");
        for folder in ["app/++/+++", "app/+git", "out"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        for file in ["app/++/+++/b.rs", "app/+git/config", "app/a.rs", "out/b.rs"] {
            std::fs::write(dir.join(file), "text").unwrap();
        }
        for args in [&["init", "-q"][..], &["add", "."]] {
            assert!(crate::child::git(&top).args(args).status().unwrap().success());
        }
        let mut index = std::fs::read(top.join(".git/index")).unwrap();
        for (was, now) in [(&b"++/+++/b.rs"[..], &b"../out/b.rs"[..]), (b"+git/config", b".git/config")] {
            let at = index.windows(was.len()).position(|part| part == was).unwrap();
            index[at..at + was.len()].copy_from_slice(now);
        }
        std::fs::write(top.join(".git/index"), index).unwrap();
        let mut git = crate::child::git_read(&top);
        let listed = git.args(["ls-files"]).output().unwrap().stdout;
        assert_eq!(String::from_utf8(listed).unwrap(), "../out/b.rs\n.git/config\na.rs\n", "git does not look");
        let checkout = Checkout::at(top.to_str().unwrap());
        assert_eq!(checkout.files(), Ok(r#"["a.rs"]"#.into()));
        let read = checkout.read(&["../out/b.rs", ".git/config", "a.rs"].map(String::from));
        assert_eq!(read, Ok(r#"[null,null,"text"]"#.into()));
    }

    #[test]
    fn only_what_git_tracks_is_read_and_never_through_a_link() {
        let dir = Scratch::dir(&format!("ottospace-config-ts-checkout-{}", std::process::id()));
        let top = dir.join("app");
        std::fs::create_dir_all(top.join("src")).unwrap();
        std::fs::create_dir(dir.join("out")).unwrap();
        for (file, text) in
            [("app/src/a.rs", "a"), ("app/.env", "secret"), ("app/.gitignore", ".env"), ("out/b.rs", "out")]
        {
            std::fs::write(dir.join(file), text).unwrap();
        }
        std::fs::write(top.join("image"), [0xff, 0xfe]).unwrap();
        std::fs::create_dir(top.join("lib")).unwrap();
        std::fs::write(top.join("lib/b.rs"), "in").unwrap();
        std::os::unix::fs::symlink(dir.join("out/b.rs"), top.join("link.rs")).unwrap();
        for args in [&["init", "-q"][..], &["add", "."]] {
            assert!(crate::child::git(&top).args(args).status().unwrap().success());
        }
        std::fs::write(top.join("new.rs"), "new").unwrap();
        // Tracked as a folder's file, and by now past a link.
        std::fs::remove_dir_all(top.join("lib")).unwrap();
        std::os::unix::fs::symlink(dir.join("out"), top.join("lib")).unwrap();
        let checkout = Checkout::at(top.to_str().unwrap());
        assert_eq!(checkout.files(), Ok(r#"[".gitignore","image","lib/b.rs","src/a.rs"]"#.into()));
        let asked = [
            "src/a.rs",
            ".env",
            "new.rs",
            "link.rs",
            "lib/b.rs",
            "image",
            ".git/config",
            "../out/b.rs",
            "src/../src/a.rs",
        ];
        let read = checkout.read(&asked.map(String::from));
        assert_eq!(read, Ok(r#"["a",null,null,null,null,null,null,null,null]"#.into()));
        std::fs::write(top.join("src/a.rs"), "a".repeat(MOST_FILE as usize)).unwrap();
        assert_eq!(checkout.read(&vec!["src/a.rs".to_string(); 5]), Err(Refused::TooBig));
        std::fs::write(top.join("image"), vec![0xff; MOST_FILE as usize]).unwrap();
        assert_eq!(checkout.read(&vec!["image".to_string(); 5]), Err(Refused::TooBig), "no text, but read");
        assert_eq!(checkout.read(&vec![".gitignore".to_string(); 1001]), Err(Refused::TooBig));
        assert_eq!(Checkout::at(dir.join("out").to_str().unwrap()).files(), Err(Refused::Unavailable), "no repository");
    }
}
