//! Reads the user's apps: each folder of `<home>/apps` with an `app.json` (`{"name": "Wheel"}`;
//! with no name there, its page's `<title>`).
//! A checkout's own are in `IN_REPO`. Gives the core's `applets::App`. Read-only, no link followed.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use ottospace_core::applets::grants;
use ottospace_core::applets::{About, App, HEAD, IN_REPO, MAX_APPS, is_id, repo_id, title};
use serde::Deserialize;

use crate::{itself, opened, plain};

#[derive(Deserialize)]
struct Manifest {
    name: Option<String>,
    /// The Claude model that builds it.
    model: Option<String>,
}

/// Every app in `dir`, by folder name. A folder with no `app.json` is none; one that cannot open says why.
pub fn read(dir: &Path) -> Vec<App> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    // Entries looked at are capped too: a folder is input.
    let entries = entries.flatten().take(4 * MAX_APPS).filter(|e| e.file_type().is_ok_and(|kind| kind.is_dir()));
    let mut ids: Vec<String> = entries.filter_map(|e| e.file_name().into_string().ok()).collect();
    ids.sort();
    ids.into_iter().filter(|id| is_id(id)).filter_map(|id| app(dir, id)).take(MAX_APPS).collect()
}

/// Every app `checkout` keeps in `IN_REPO`, of the repository `name`, with its folder. No links.
pub fn read_repo(checkout: &Path, name: &str) -> Vec<(PathBuf, App)> {
    let own = checkout.join(IN_REPO);
    if !itself(&own, 2) {
        return Vec::new();
    }
    let of = |mut app: App| {
        let dir = own.join(&app.id);
        (app.id, app.about.repo) = (id_in(checkout, &app.id), Some(name.to_string()));
        (dir, app)
    };
    read(&own).into_iter().map(of).collect()
}

/// The id of the app in `folder` of `checkout`'s own.
pub fn id_in(checkout: &Path, folder: &str) -> String {
    repo_id(folder, &crate::hash(&checkout.join(IN_REPO).join(folder).to_string_lossy()))
}

/// Why `text` is no `app.json`.
pub fn wrong(text: &[u8]) -> Option<String> {
    if text.len() as u64 > crate::MAX_FILE_BYTES {
        return Some("app.json: too long".into());
    }
    let text = String::from_utf8_lossy(text);
    manifest(&text).err().map(|why| format!("app.json: {why}"))
}

fn manifest(text: &str) -> Result<(Manifest, Vec<grants::Line>), String> {
    Ok((serde_json::from_str(text).map_err(|e| e.to_string())?, grants::uses(text)?))
}

/// What the app in `folder` lists in `uses` now.
pub fn uses(folder: &Path) -> Result<Vec<grants::Line>, String> {
    grants::uses(&plain(&folder.join("app.json"))?)
}

/// The most files and bytes a repository's app may have for `contents`.
const MAX_FILES: usize = 1000;
const MAX_BYTES: u64 = 64 << 20;

/// Which folder `dir` is: one made anew at its path is another. None: it is not there.
pub fn which(dir: &Path) -> Option<String> {
    let meta = dir.symlink_metadata().ok().filter(|meta| meta.is_dir())?;
    let made = meta.created().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0, |at| at.as_nanos());
    #[cfg(unix)]
    let place = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    #[cfg(not(unix))]
    let place = (0, 0);
    Some(format!("{}:{}:{made}", place.0, place.1))
}

/// A hash of every file in `dir`, by name and content. None: a link or anything but files and folders is in it,
/// or too much.
pub fn contents(dir: &Path) -> Option<String> {
    contents_with(dir, &[])
}

/// `contents` once `over` (each a file of `dir` itself) is written there.
pub fn contents_with(dir: &Path, over: &[(&str, &[u8])]) -> Option<String> {
    use sha2::Digest;
    use std::io::Read;
    let (mut all, mut folders, mut left) = (Vec::new(), vec![dir.to_path_buf()], MAX_BYTES);
    while let Some(folder) = folders.pop() {
        if !itself(&folder, 1) {
            return None;
        }
        for entry in std::fs::read_dir(&folder).ok()? {
            let path = entry.ok()?.path();
            match path.symlink_metadata().ok()?.file_type() {
                kind if kind.is_dir() => folders.push(path),
                kind if kind.is_file() => all.push(path),
                _ => return None,
            }
            if all.len() + folders.len() > MAX_FILES {
                return None;
            }
        }
    }
    all.extend(over.iter().map(|(name, _)| dir.join(name)));
    all.sort();
    all.dedup();
    let mut hash = sha2::Sha256::new();
    for path in all {
        let (name, mut bytes) = (path.strip_prefix(dir).ok()?.to_str()?.to_string(), Vec::new());
        match over.iter().find(|(new, _)| *new == name) {
            Some((_, new)) => bytes = new.to_vec(),
            None => drop(opened(&path).ok()?.0.take(left + 1).read_to_end(&mut bytes).ok()?),
        }
        left = left.checked_sub(bytes.len() as u64)?;
        // Each with its length: no two folders say the same.
        for part in [name.as_bytes(), &bytes] {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part);
        }
    }
    Some(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn app(dir: &Path, id: String) -> Option<App> {
    let folder = dir.join(&id);
    let file = folder.join("app.json");
    file.symlink_metadata().ok()?;
    let read = plain(&file).and_then(|text| manifest(&text)).map_err(|why| format!("app.json: {why}"));
    let page = folder.join("index.html").symlink_metadata().ok().filter(|meta| meta.is_file());
    let changed = page.as_ref().and_then(|meta| meta.modified().ok()?.duration_since(UNIX_EPOCH).ok());
    let mut about = About {
        changed: changed.map(|at| at.as_millis() as u64),
        page: page.as_ref().map_or(0, |meta| meta.len()),
        ..About::default()
    };
    let (name, why) = match read {
        Ok((manifest, uses)) => {
            about.uses = uses;
            about.model = manifest.model.filter(|model| ottospace_core::agents::is_name(model));
            (manifest.name, page.is_none().then(|| "no index.html".to_string()))
        }
        Err(why) => (None, Some(why)),
    };
    let name = name.or_else(|| title(&head(&folder.join("index.html"))?)).unwrap_or_else(|| id.clone());
    Some(App { name, id, why, about })
}

/// The page's first bytes, where `title` looks.
fn head(page: &Path) -> Option<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    opened(page).ok()?.0.take(HEAD as u64).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{link, temp};

    #[test]
    fn a_folder_with_an_app_json_is_an_app_and_a_broken_one_says_why() {
        let temp = temp("applets");
        let put = |file: &str, text: &str| {
            let path = temp.0.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        put(
            "wheel/app.json",
            r#"{"name": "\ud83c\udfa1 Wheel", "model": "claude-opus-5-6", "uses": {"network": {"api.example.com": {"access": "read"}}}}"#,
        );
        put("asks/app.json", r#"{"uses": {"network": {}, "made-up": true}}"#);
        put("asks/index.html", "");
        put("wheel/index.html", "<p>hi");
        put("plain/app.json", r#"{"model": "--no such"}"#);
        put("plain/index.html", "");
        put("titled/app.json", "{}");
        put("titled/index.html", "<title>Tea &amp; cake</title>");
        put("no-page/app.json", r#"{"name": "No page"}"#);
        put("torn/app.json", "{");
        put("torn/index.html", "");
        put("notes/readme.md", "not an app");
        put("Not An Id/app.json", "{}");
        link(temp.0.join("wheel"), temp.0.join("linked"));
        let read = read(&temp.0);
        let said: Vec<_> = read.iter().map(|a| (a.id.as_str(), a.name.as_str(), a.why.is_some())).collect();
        assert_eq!(
            said,
            [
                ("asks", "asks", true),
                ("no-page", "No page", true),
                ("plain", "plain", false),
                ("titled", "Tea & cake", false),
                ("torn", "torn", true),
                ("wheel", "🎡 Wheel", false)
            ]
        );
        let about = |id: &str| read.iter().find(|a| a.id == id).map(|a| (a.about.page, a.about.changed.is_some()));
        assert_eq!((about("wheel"), about("no-page")), (Some((5, true)), Some((0, false))));
        let model = |id: &str| read.iter().find(|a| a.id == id).and_then(|a| a.about.model.as_deref());
        assert_eq!((model("wheel"), model("plain")), (Some("claude-opus-5-6"), None), "a model's name alone");
        assert!(super::read(&temp.0.join("none")).is_empty());
        let wheel = read.iter().find(|a| a.id == "wheel").unwrap();
        assert_eq!(wheel.about.uses, uses(&temp.0.join("wheel")).unwrap());
        assert_eq!(wheel.about.uses[0].host, "api.example.com");
    }

    #[test]
    fn a_folder_is_known_by_which_it_is_or_by_all_that_is_in_it() {
        let temp = temp("applets-stamp");
        let dir = temp.0.join("wheel");
        let make = || {
            std::fs::create_dir_all(dir.join("img")).unwrap();
            std::fs::write(dir.join("app.json"), "{}").unwrap();
            std::fs::write(dir.join("img/a.svg"), "a").unwrap();
        };
        make();
        let (was, held) = (which(&dir).unwrap(), contents(&dir).unwrap());
        std::fs::write(dir.join("img/a.svg"), "b").unwrap();
        assert_eq!(which(&dir).as_ref(), Some(&was), "edited, it is the same one");
        assert_ne!(contents(&dir).as_ref(), Some(&held), "a file deeper in changed");
        std::fs::write(dir.join("img/a.svg"), "a").unwrap();
        assert_eq!(contents(&dir), Some(held.clone()));
        let kept = contents_with(&dir, &[("app.json", b"{ }"), ("index.html", b"new")]);
        std::fs::write(dir.join("app.json"), "{ }").unwrap();
        std::fs::write(dir.join("index.html"), "new").unwrap();
        assert_eq!(contents(&dir), kept, "said before it is written");
        std::fs::rename(dir.join("img/a.svg"), dir.join("img/b.svg")).unwrap();
        assert_ne!(contents(&dir), Some(held));
        link(temp.0.join("wheel/app.json"), dir.join("link"));
        assert_eq!(contents(&dir), None, "a link is to anywhere");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((which(&dir), contents(&dir)), (None, None));
        make();
        assert_ne!(which(&dir), Some(was), "made anew, another");
    }

    #[test]
    fn a_checkouts_apps_are_its_own_and_none_is_read_through_a_link() {
        let temp = temp("applets-repo");
        let long = "a".repeat(59);
        for (checkout, folder, name) in
            [("main", "bench", "Bench"), ("tree", "bench", "Bench two"), ("long", &long, "Long")]
        {
            let dir = temp.0.join(checkout).join(IN_REPO).join(folder);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("app.json"), format!(r#"{{"name": "{name}"}}"#)).unwrap();
            std::fs::write(dir.join("index.html"), "<p>hi").unwrap();
        }
        let read = |checkout: &str| read_repo(&temp.0.join(checkout), "canvas").pop().unwrap();
        let ((_, main), (_, tree), (dir, cut)) = (read("main"), read("tree"), read("long"));
        assert!(is_id(&cut.id) && dir.ends_with(&long), "a long name is listed: {}", cut.id);
        assert_eq!((main.name.as_str(), tree.name.as_str()), ("Bench", "Bench two"));
        assert_eq!(main.about.repo.as_deref(), Some("canvas"));
        assert!(main.id != tree.id && is_id(&main.id), "{} {}", main.id, tree.id);
        std::fs::create_dir_all(temp.0.join("linked/.ottospace")).unwrap();
        link(temp.0.join("main").join(IN_REPO), temp.0.join("linked").join(IN_REPO));
        assert!(read_repo(&temp.0.join("linked"), "canvas").is_empty());
    }
}
