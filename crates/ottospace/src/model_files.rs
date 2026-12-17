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

impl Model {
    /// Every file is in, at its size (its checksum was checked when it came).
    pub(crate) fn present(&self) -> bool {
        let at_size = |file: &File| file.path.metadata().is_ok_and(|meta| meta.len() == file.bytes);
        self.files.as_ref().is_some_and(|files| files.iter().all(at_size))
    }

    fn megabytes(&self) -> u64 {
        self.files.iter().flatten().map(|file| file.bytes).sum::<u64>() / 1_000_000
    }
}

/// `<home>/models`. None with no folder (a test run that names none).
pub(crate) fn folder() -> Option<PathBuf> {
    crate::config::get().home.as_ref().map(|home| home.join("models"))
}

/// One download at a time: a second start waits, then finds it in.
static DOWNLOADING: Mutex<()> = Mutex::new(());
/// Why the last download failed, for a start that did not wait for it (`fetch`).
static FAILED: Mutex<Option<String>> = Mutex::new(None);

/// For a start that cannot wait (a dictation): what to tell the user. The last download's
/// failure, once; else a download begun in the background, or the one under way.
pub(crate) fn fetch(model: Model) -> String {
    let name = model.name;
    if let Some(why) = FAILED.lock().ok().and_then(|mut failed| failed.take()) {
        return format!("the {name} model did not download ({why}): try again to download it again");
    }
    let megabytes = model.megabytes();
    if DOWNLOADING.try_lock().is_ok() {
        std::thread::spawn(move || {
            if let (Err(why), Ok(mut failed)) = (download(&model), FAILED.lock()) {
                *failed = Some(why);
            }
        });
    }
    format!("the {name} model ({megabytes} MB) is downloading: try again once it is in")
}

/// Downloads each of `model`'s files not yet in, and waits: off the main thread.
pub(crate) fn download(model: &Model) -> Result<(), String> {
    let name = model.name.to_lowercase();
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        return Err(format!("the {name} model is not here (a test run downloads none)"));
    }
    let _one = DOWNLOADING.lock().map_err(|_| format!("a {name} download failed"))?;
    let files = model.files.as_ref().ok_or(format!("the {name} model has no folder"))?;
    for file in files {
        if !file.path.metadata().is_ok_and(|meta| meta.len() == file.bytes) {
            fetch_file(file, &name)?;
        }
    }
    Ok(())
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
