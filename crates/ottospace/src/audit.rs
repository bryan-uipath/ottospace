//! The audit on disk (`ottospace_core::audit`): `<home>/audit/<task>-<its start>/`, private: `steps.jsonl`, a step a
//! line, and each picture once, named by its hash. Kept 7 days, or until the user clears the task.

use std::collections::BTreeSet;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Mutex;

use gpui::Context;
use ottospace_core::agent_mode::{self, AppUse};
use ottospace_core::audit::{Step, kept};
use ottospace_core::tasks::TaskId;
use sha2::Digest;

use crate::{Workspace, now_ms};

const STEPS: &str = "steps.jsonl";
/// What a served step says until its picture is there: also if the app quits first.
const NOT_YET: &str = "not taken: Taloplex quit first, or macOS gave none";
/// One writer at a time: a sweep writes a task's steps again.
static WRITING: Mutex<()> = Mutex::new(());

/// Adds `step` to the audit in `dir` (a task's), `picture` kept unless one that shows the same is there. The
/// step is written even if its picture cannot be.
fn add(dir: &Path, mut step: Step, picture: Option<Result<Vec<u8>, String>>) -> std::io::Result<()> {
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let kept = picture.map(|made| {
        let png = made?;
        let hash: String = sha2::Sha256::digest(&png).iter().map(|b| format!("{b:02x}")).collect();
        let name = format!("{hash}.png");
        if !dir.join(&name).exists() {
            crate::config::write_private(dir, &name, &png).map_err(|why| format!("not kept: {why}"))?;
        }
        Ok(name)
    });
    match kept {
        Some(Ok(name)) => (step.picture, step.no_picture) = (Some(name), None),
        Some(Err(why)) => step.no_picture = Some(why),
        None => {}
    }
    let mut file = std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(dir.join(STEPS))?;
    // A line of its own, also after one a full disk cut short.
    file.write_all(format!("\n{}\n", serde_json::to_string(&step)?).as_bytes())
}

/// Lets go what is over in `root`: the audits named in `over` whole, and each other's old steps and the
/// pictures no step names.
fn sweep(root: &Path, over: &BTreeSet<String>, now: u64) {
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        // Only an audit's own folder, never through a link.
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let dir = entry.path();
        if entry.file_name().to_str().is_some_and(|name| over.contains(name)) {
            let _ = std::fs::remove_dir_all(&dir);
            continue;
        }
        let text = match std::fs::read_to_string(dir.join(STEPS)) {
            Ok(text) => text,
            // A picture whose step was never written.
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => String::new(),
            // Not read: left as it is, never taken for empty.
            Err(_) => continue,
        };
        let lines: Vec<Step> = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
        let left = kept(lines.clone(), now);
        if left.is_empty() {
            let _ = std::fs::remove_dir_all(&dir);
            continue;
        }
        if left != lines {
            let text: String = left.iter().filter_map(|s| Some(serde_json::to_string(s).ok()? + "\n")).collect();
            if crate::config::write_private(&dir, STEPS, text.as_bytes()).is_err() {
                continue;
            }
        }
        let named: BTreeSet<&str> = left.iter().filter_map(|s| s.picture.as_deref()).collect();
        for file in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = file.file_name();
            if name.to_str().is_some_and(|name| name != STEPS && !named.contains(name)) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
}

impl Workspace {
    /// `task`'s use of a window of `app` as it ended at `at`, for the user to go over: written off this thread. A
    /// served one is told again, at the same `at`, once its `picture` is made.
    pub(crate) fn audit(
        &self,
        task: TaskId,
        (window, what, at): (u32, AppUse, u64),
        app: Option<String>,
        refused: Option<String>,
        picture: Option<Result<Vec<u8>, String>>,
        cx: &mut Context<Self>,
    ) {
        let Some(dir) = crate::config::audit_dir().map(|dir| dir.join(self.model.audit_name(task))) else { return };
        let app = app.filter(|app| !app.is_empty()).unwrap_or_else(|| agent_mode::NO_NAME.into());
        let what = serde_json::to_value(what).ok().and_then(|v| Some(v.as_str()?.to_string())).unwrap_or_default();
        let no_picture = refused.is_none().then(|| NOT_YET.to_string());
        let step = Step { at, window, app, what, refused, picture: None, no_picture };
        cx.background_executor()
            .spawn(async move {
                if let Err(why) = add(&dir, step, picture) {
                    eprintln!("audit: a step was not kept: {why}");
                }
            })
            .detach();
    }

    /// Once a minute: what is over goes. A task's audit once two of these in a row found it cleared: until then
    /// an Undo has it back whole.
    pub(crate) fn sweep_audits(&mut self, cx: &mut Context<Self>) {
        let Some(root) = crate::config::audit_dir() else { return };
        let over = self.model.audits_over();
        let goes = over.intersection(&self.audits_over).cloned().collect();
        self.audits_over = over;
        cx.background_executor().spawn(async move { sweep(&root, &goes, now_ms()) }).detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ottospace_core::audit::KEEP_MS;

    #[test]
    fn a_picture_is_kept_once_and_goes_with_its_last_step_or_its_task() {
        let root = crate::scratch::Scratch::path(&format!("ottospace-audit-{}", std::process::id()));
        let step = |at| Step {
            at,
            window: 1,
            app: "Notes".into(),
            what: "read".into(),
            refused: None,
            picture: None,
            no_picture: Some(NOT_YET.into()),
        };
        let files = |task: &str| {
            let dir = std::fs::read_dir(root.join(task)).into_iter().flatten().flatten();
            dir.filter(|f| f.path().extension().is_some_and(|e| e == "png")).count()
        };
        let one = root.join("1-70");
        add(&one, step(0), Some(Ok(b"old".to_vec()))).unwrap();
        // Written at once, its picture after: one step.
        add(&one, step(5), None).unwrap();
        add(&one, step(5), Some(Ok(b"new".to_vec()))).unwrap();
        add(&one, step(6), Some(Ok(b"new".to_vec()))).unwrap();
        // Cut short by a full disk: the next is whole.
        std::fs::OpenOptions::new().append(true).open(one.join(STEPS)).unwrap().write_all(b"{\"at\":6,").unwrap();
        add(&one, step(7), Some(Err("no Screen Recording".into()))).unwrap();
        add(&root.join("2-70"), step(6), Some(Ok(b"new".to_vec()))).unwrap();
        assert_eq!((files("1-70"), files("2-70")), (2, 1), "the same picture once");
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&one), mode(&one.join(STEPS))), (0o700, 0o600));
        // The first step is 7 days old: its picture goes with it. Task 2 is cleared: all of it; not another 2.
        add(&root.join("2-90"), step(6), None).unwrap();
        sweep(&root, &BTreeSet::from(["2-70".to_string()]), KEEP_MS + 1);
        assert_eq!(files("1-70"), 1);
        assert!(!root.join("2-70").exists() && root.join("2-90").exists());
        let left = std::fs::read_to_string(one.join(STEPS)).unwrap();
        let left: Vec<Step> = left.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(
            left.iter().map(|s| (s.at, s.picture.is_some())).collect::<Vec<_>>(),
            [(5, true), (6, true), (7, false)]
        );
        assert_eq!(left[2].no_picture.as_deref(), Some("no Screen Recording"));
        // A picture with no step at all goes too.
        std::fs::remove_file(one.join(STEPS)).unwrap();
        sweep(&root, &BTreeSet::new(), 10);
        assert!(!one.exists());
        sweep(&root, &BTreeSet::new(), KEEP_MS * 2);
        assert!(!root.join("2-90").exists(), "nothing left: no folder");
    }

    /// Its picture cannot be kept: the step says so.
    #[test]
    fn a_step_is_kept_without_its_picture() {
        let root = crate::scratch::Scratch::path(&format!("ottospace-audit-full-{}", std::process::id()));
        let dir = root.join("1-70");
        // A folder where its draft goes: the write fails.
        let hash: String = sha2::Sha256::digest(b"x").iter().map(|b| format!("{b:02x}")).collect();
        std::fs::create_dir_all(dir.join(format!(".{hash}.png.{}.tmp", std::process::id()))).unwrap();
        let step = Step {
            at: 1,
            window: 1,
            app: "Notes".into(),
            what: "read".into(),
            refused: None,
            picture: None,
            no_picture: None,
        };
        add(&dir, step, Some(Ok(b"x".to_vec()))).unwrap();
        let text = std::fs::read_to_string(dir.join(STEPS)).unwrap();
        assert!(text.contains("not kept"), "{text}");
    }
}
