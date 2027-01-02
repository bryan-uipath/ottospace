//! A speech model's files (Whisper's one, Parakeet's many), downloaded once by the user's own
//! start from Hugging Face with `/usr/bin/curl` (`https:` only), each checked against its SHA-256
//! before it is put in place under `<home>/models`. Never in a test run.

use std::io::Read;
use std::path::PathBuf;
use std::sync::Mutex;

/// One file: from `url` to `path`, of `bytes`, its SHA-256.
pub(crate) struct File {
    pub(crate) url: String,
    pub(crate) path: PathBuf,
    pub(crate) bytes: u64,
    pub(crate) sha256: &'static str,
}

/// A model to have: its name for the user (`Whisper`) and its files. No files: no `<home>`.
pub(crate) struct Model {
    pub(crate) name: &'static str,
    pub(crate) files: Option<Vec<File>>,
}

impl File {
    /// In, at its size (its checksum was checked when it came).
    fn present(&self) -> bool {
        self.path.metadata().is_ok_and(|meta| meta.len() == self.bytes)
    }
}

impl Model {
    pub(crate) fn present(&self) -> bool {
        self.files.as_ref().is_some_and(|files| files.iter().all(File::present))
    }

    /// What a test run says of a model not in.
    pub(crate) fn not_here(&self) -> String {
        format!("the {} model is not here (a test run downloads none)", self.name.to_lowercase())
    }

    /// Removes each file whose SHA-256 is not its own: the next download fetches it again.
    pub(crate) fn drop_corrupt(&self) {
        for file in self.files.iter().flatten().filter(|file| file.present()) {
            if checksum(&file.path).ok().as_deref() != Some(file.sha256) {
                let _ = std::fs::remove_file(&file.path);
            }
        }
    }

    /// Which model it is, for the one download at a time: its first file's place.
    fn key(&self) -> Option<PathBuf> {
        self.files.as_ref()?.first().map(|file| file.path.clone())
    }

    pub(crate) fn megabytes(&self) -> u64 {
        self.files.iter().flatten().map(|file| file.bytes).sum::<u64>() / 1_000_000
    }
}

/// `<home>/models`. None with no folder (a test run that names none).
pub(crate) fn folder() -> Option<PathBuf> {
    crate::config::get().home.as_ref().map(|home| home.join("models"))
}

/// One download at a time: a second start waits, then finds it in.
static DOWNLOADING: Mutex<()> = Mutex::new(());
/// The model downloading (`Model::key`), for a start of another that cannot wait.
static CURRENT: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Which model's last download failed, and why, for a start that did not wait for it (`fetch`).
static FAILED: Mutex<Option<(Option<PathBuf>, String)>> = Mutex::new(None);

/// For a start that cannot wait (a dictation): what to tell the user. This model's last
/// download's failure, once; else a download begun in the background, or the one under way.
pub(crate) fn fetch(model: Model) -> String {
    let (name, key) = (model.name, model.key());
    let failed = FAILED.lock().ok().and_then(|mut failed| failed.take_if(|(of, _)| *of == key)).map(|(_, why)| why);
    if let Some(why) = failed {
        return format!("the {name} model did not download ({why}): try again to download it again");
    }
    let megabytes = model.megabytes();
    let other = CURRENT.lock().ok().and_then(|current| current.clone()).is_some_and(|current| Some(current) != key);
    if other {
        return "another speech model is downloading: try again once it is in".into();
    }
    if DOWNLOADING.try_lock().is_ok() {
        std::thread::spawn(move || {
            if let (Err(why), Ok(mut failed)) = (download(&model), FAILED.lock()) {
                *failed = Some((model.key(), why));
            }
        });
    }
    format!("the {name} model ({megabytes} MB) is downloading: try again once it is in")
}

/// Downloads each of `model`'s files not yet in, and waits: off the main thread.
pub(crate) fn download(model: &Model) -> Result<(), String> {
    let name = model.name.to_lowercase();
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        return Err(model.not_here());
    }
    let _one = DOWNLOADING.lock().map_err(|_| format!("a {name} download failed"))?;
    let files = model.files.as_ref().ok_or(format!("the {name} model has no folder"))?;
    if let Ok(mut current) = CURRENT.lock() {
        *current = model.key();
    }
    let done = files.iter().filter(|file| !file.present()).try_for_each(|file| fetch_file(file, &name));
    if let Ok(mut current) = CURRENT.lock() {
        *current = None;
    }
    done
}

fn fetch_file(file: &File, name: &str) -> Result<(), String> {
    let path = &file.path;
    let folder = path.parent().ok_or(format!("the {name} model has no folder"))?;
    std::fs::create_dir_all(folder).map_err(|why| format!("{}: {why}", folder.display()))?;
    let part = path.with_extension("part");
    let status = std::process::Command::new("/usr/bin/curl")
        .args(["-q", "--fail", "--silent", "--show-error", "--location"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        // At least 1 MB: a redirect's own body may be larger than a small file.
        .args(["--max-filesize", &file.bytes.max(1 << 20).to_string()])
        // A stalled transfer gives up: under 10 kB/s for a minute.
        .args(["--connect-timeout", "30", "--speed-limit", "10000", "--speed-time", "60"])
        .arg("--output")
        .arg(&part)
        .arg(&file.url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .status()
        .map_err(|why| format!("curl did not start: {why}"))?;
    let checked = if status.success() { checksum(&part) } else { Err(format!("the download failed ({status})")) };
    match checked {
        Ok(sum) if sum == file.sha256 => {
            std::fs::rename(&part, path).map_err(|why| format!("{}: {why}", path.display()))
        }
        Ok(_) => {
            let _ = std::fs::remove_file(&part);
            Err(format!("the downloaded {name} model is not the one expected (its SHA-256 differs)"))
        }
        Err(why) => {
            let _ = std::fs::remove_file(&part);
            Err(why)
        }
    }
}

fn checksum(path: &std::path::Path) -> Result<String, String> {
    use sha2::Digest;
    let mut file = std::fs::File::open(path).map_err(|why| format!("{}: {why}", path.display()))?;
    let mut sum = sha2::Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let n = file.read(&mut buffer).map_err(|why| format!("{}: {why}", path.display()))?;
        if n == 0 {
            break;
        }
        sum.update(&buffer[..n]);
    }
    Ok(sum.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn a_model_is_in_when_every_file_is_and_a_corrupt_one_is_dropped() {
        let dir = Scratch::dir(&format!("ottospace-model-files-{}", std::process::id()));
        let file = |name: &str, bytes: u64, sha256| File { url: String::new(), path: dir.join(name), bytes, sha256 };
        // SHA-256 of "ab" and of "cd".
        let ab = "fb8e20fc2e4c3f248c60c39bd652f3c1347298bb977b8b4d5903b85055620603";
        let cd = "21e721c35a5823fdb452fa2f9f0a612c74fb952e06927489c6b27a43b817bed4";
        let model = Model { name: "Test", files: Some(vec![file("a", 2, ab), file("b", 2, cd)]) };
        std::fs::write(dir.join("a"), "ab").unwrap();
        assert!(!model.present(), "b is missing");
        // The size of b, not its bytes: in, until a load fails and it is checked.
        std::fs::write(dir.join("b"), "xy").unwrap();
        assert!(model.present());
        model.drop_corrupt();
        assert!(dir.join("a").exists() && !dir.join("b").exists());
        assert_eq!(model.not_here(), "the test model is not here (a test run downloads none)");
        assert_eq!(Model { name: "Test", files: None }.key(), None);
    }
}
