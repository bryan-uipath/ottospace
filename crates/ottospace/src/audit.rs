//! The audit on disk (`ottospace_core::audit`): `<home>/audit/<task>/`, private: `steps.jsonl`, a step a line,
//! and each picture once, named by its hash. Kept 7 days, or until the task is cleared.

use std::collections::BTreeSet;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gpui::Context;
use ottospace_core::agent_mode::AppUse;
use ottospace_core::audit::{Step, kept};
use ottospace_core::tasks::TaskId;
use sha2::Digest;

use crate::{Workspace, now_ms};

const STEPS: &str = "steps.jsonl";
/// How often what is over is looked for, while the app has something to do.
const SWEEP_EVERY: Duration = Duration::from_secs(60);
/// One writer at a time: a sweep writes a task's steps again.
static WRITING: Mutex<()> = Mutex::new(());

/// Adds `step` to the audit in `dir` (a task's), its `picture` kept unless one that shows the same is there.
fn add(dir: &Path, mut step: Step, picture: Option<Result<Vec<u8>, String>>) -> std::io::Result<()> {
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    match picture {
        Some(Ok(png)) => {
            let hash: String = sha2::Sha256::digest(&png).iter().map(|b| format!("{b:02x}")).collect();
            let name = format!("{hash}.png");
            if !dir.join(&name).exists() {
                crate::config::write_private(dir, &name, &png)?;
            }
            step.picture = Some(name);
        }
        Some(Err(why)) => step.no_picture = Some(why),
        None => {}
    }
    let mut file = std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(dir.join(STEPS))?;
    file.write_all(format!("{}\n", serde_json::to_string(&step)?).as_bytes())
}

/// Lets go what is over in `root`: the audits of `over`'s tasks whole, and each other's old steps and the
/// pictures no step names.
fn sweep(root: &Path, over: &BTreeSet<TaskId>, now: u64) {
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let task = entry.file_name().to_str().and_then(|name| name.parse::<TaskId>().ok());
        // Only a task's own folder, never through a link.
        let (Some(task), true) = (task, entry.file_type().is_ok_and(|kind| kind.is_dir())) else { continue };
        let dir = entry.path();
        if over.contains(&task) {
            let _ = std::fs::remove_dir_all(&dir);
            continue;
        }
        // Not read: left as it is, never taken for empty.
        let Ok(text) = std::fs::read_to_string(dir.join(STEPS)) else { continue };
        let steps: Vec<Step> = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
        let left = kept(steps.clone(), now);
        if left.is_empty() {
            let _ = std::fs::remove_dir_all(&dir);
            continue;
        }
        if left == steps {
            continue;
        }
        let lines: String = left.iter().filter_map(|s| Some(serde_json::to_string(s).ok()? + "\n")).collect();
        if crate::config::write_private(&dir, STEPS, lines.as_bytes()).is_err() {
            continue;
        }
        let named: BTreeSet<&str> = left.iter().filter_map(|s| s.picture.as_deref()).collect();
        for file in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = file.file_name();
            let name = name.to_str().unwrap_or_default();
            if name.ends_with(".png") && !named.contains(name) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
}

impl Workspace {
    /// `task`'s use of desktop window `id` as it ended at `at`, for the user to go over: written off this thread.
    pub(crate) fn audit(
        &self,
        task: TaskId,
        (window, what, at): (u32, AppUse, u64),
        refused: Option<String>,
        picture: Option<Result<Vec<u8>, String>>,
        cx: &mut Context<Self>,
    ) {
        let Some(dir) = crate::config::audit_dir().map(|dir| dir.join(task.to_string())) else { return };
        let listed = self.model.desktop().windows().iter().find(|w| w.id == window);
        let app = listed.map(|w| w.name.clone()).unwrap_or_default();
        let step = Step { at, window, app, what, refused, picture: None, no_picture: None };
        cx.background_executor()
            .spawn(async move {
                if let Err(why) = add(&dir, step, picture) {
                    eprintln!("audit: a step was not kept: {why}");
                }
            })
            .detach();
    }

    /// Each tick, once a minute: what is over goes.
    pub(crate) fn sweep_audits(&mut self, cx: &mut Context<Self>) {
        if self.audit_swept.is_some_and(|at| at.elapsed() < SWEEP_EVERY) {
            return;
        }
        self.audit_swept = Some(Instant::now());
        let Some(root) = crate::config::audit_dir() else { return };
        let over = self.model.audits_over();
        cx.background_executor().spawn(async move { sweep(&root, &over, now_ms()) }).detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ottospace_core::audit::KEEP_MS;

    struct Temp(std::path::PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_picture_is_kept_once_and_goes_with_its_last_step_or_its_task() {
        let root = Temp(std::env::temp_dir().join(format!("ottospace-audit-{}", std::process::id())));
        let step = |at| Step {
            at,
            window: 1,
            app: "Notes".into(),
            what: AppUse::Read,
            refused: None,
            picture: None,
            no_picture: None,
        };
        let files = |task: &str| {
            let dir = std::fs::read_dir(root.0.join(task)).into_iter().flatten().flatten();
            dir.filter(|f| f.path().extension().is_some_and(|e| e == "png")).count()
        };
        let one = root.0.join("1");
        add(&one, step(0), Some(Ok(b"old".to_vec()))).unwrap();
        add(&one, step(5), Some(Ok(b"new".to_vec()))).unwrap();
        add(&one, step(6), Some(Ok(b"new".to_vec()))).unwrap();
        add(&one, step(7), Some(Err("no Screen Recording".into()))).unwrap();
        add(&root.0.join("2"), step(6), Some(Ok(b"new".to_vec()))).unwrap();
        assert_eq!((files("1"), files("2")), (2, 1), "the same picture once");
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&one), mode(&one.join(STEPS))), (0o700, 0o600));
        // The first step is 7 days old: its picture goes with it. Task 2 is cleared: all of it.
        sweep(&root.0, &BTreeSet::from([2]), KEEP_MS + 1);
        assert_eq!(files("1"), 1);
        assert!(!root.0.join("2").exists());
        let left = std::fs::read_to_string(one.join(STEPS)).unwrap();
        assert_eq!((left.lines().count(), left.contains("no Screen Recording")), (3, true));
        sweep(&root.0, &BTreeSet::new(), KEEP_MS * 2);
        assert!(!one.exists(), "nothing left: no folder");
    }
}
