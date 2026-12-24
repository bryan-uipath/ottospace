//! Reads the user's apps: each folder of `<home>/apps` with an `app.json` (`{"name": "Wheel"}`).
//! Gives the core's `applets::App`. Read-only, no link followed.

use std::path::Path;

use ottospace_core::applets::{App, MAX_APPS, is_id};
use serde::Deserialize;

use crate::plain;

#[derive(Deserialize)]
struct Manifest {
    name: Option<String>,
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

fn app(dir: &Path, id: String) -> Option<App> {
    let folder = dir.join(&id);
    let manifest = folder.join("app.json");
    manifest.symlink_metadata().ok()?;
    // JSON is YAML: no second parser.
    let read = plain(&manifest)
        .and_then(|text| serde_norway::from_str::<Manifest>(&text).map_err(|e| e.to_string()))
        .map_err(|why| format!("app.json: {why}"));
    let page = folder.join("index.html").symlink_metadata().is_ok_and(|meta| meta.is_file());
    let (name, why) = match read {
        Ok(manifest) => (manifest.name, (!page).then(|| "no index.html".to_string())),
        Err(why) => (None, Some(why)),
    };
    Some(App { name: name.unwrap_or_else(|| id.clone()), id, why })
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
        put("wheel/app.json", r#"{"name": "Wheel", "uses": []}"#);
        put("wheel/index.html", "<p>hi");
        put("plain/app.json", "{}");
        put("plain/index.html", "");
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
                ("torn", "torn", true),
                ("wheel", "Wheel", false)
            ]
        );
        assert!(super::read(&temp.0.join("none")).is_empty());
    }
}
