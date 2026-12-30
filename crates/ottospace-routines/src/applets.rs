//! Reads the user's apps: each folder of `<home>/apps` with an `app.json` (`{"name": "Wheel"}`;
//! with no name there, its page's `<title>`).
//! A checkout's own are in `IN_REPO`. Gives the core's `applets::App`. Read-only, no link followed.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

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

fn app(dir: &Path, id: String) -> Option<App> {
    let folder = dir.join(&id);
    let manifest = folder.join("app.json");
    manifest.symlink_metadata().ok()?;
    let read = plain(&manifest)
        .and_then(|text| serde_json::from_str::<Manifest>(&text).map_err(|e| e.to_string()))
        .map_err(|why| format!("app.json: {why}"));
    let page = folder.join("index.html").symlink_metadata().ok().filter(|meta| meta.is_file());
    let changed = page.as_ref().and_then(|meta| meta.modified().ok()?.duration_since(UNIX_EPOCH).ok());
    let mut about = About {
        changed: changed.map(|at| at.as_millis() as u64),
        page: page.as_ref().map_or(0, |meta| meta.len()),
        ..About::default()
    };
    let (name, why) = match read {
        Ok(manifest) => {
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
        put("wheel/app.json", r#"{"name": "\ud83c\udfa1 Wheel", "model": "claude-opus-5-6", "uses": []}"#);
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
