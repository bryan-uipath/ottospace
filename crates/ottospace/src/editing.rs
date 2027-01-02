//! Shell half of editing in a file viewer (`model::editing`): writes a save safely on a
//! thread of its own and says what it did (`ViewerSaved`), turns editing keys into names, hands
//! the input method the caret's lines, and draws the conflict foot. Design:
//! `docs/ai/editor/plan.md`, "Writing safely".

use std::ffi::CString;
use std::fs::{self, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::ops::Range;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{Context, KeyDownEvent, Window, div, prelude::*, px};
use ottospace_core::caret::{self, Choice, Conflict, Input, Saved};
use ottospace_core::model::rename::Write;
use ottospace_core::{Action, Origin, PaneId, theme};

use crate::Workspace;
use crate::look::rgb;

/// A file's stamp as the core keeps it: modified (ns), size, inode.
pub(crate) fn stamp_of(meta: &fs::Metadata) -> caret::Stamp {
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
    Some([modified.min(u128::from(u64::MAX)) as u64, meta.len(), meta.ino()])
}

/// `Effect::AgentFront`: agent file `path`'s frontmatter set to `sets`, the rest as it was, written
/// as a save is (`write_safely`). A write that lands meanwhile is put back. `Err`: why not.
pub(crate) fn agent_front(path: &str, sets: &[(ottospace_core::front::Field, Option<String>)]) -> Result<(), String> {
    let meta = fs::metadata(path).map_err(|err| err.to_string())?;
    let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
    if !ottospace_core::front::plain(&text) {
        return Err("its frontmatter is not plain `key: value` lines: edit it by hand".into());
    }
    rewrite(path, &ottospace_core::front::apply(&text, sets), stamp_of(&meta))
}

/// `text` written over the file at `path` as `expect` says it was; a write that lands meanwhile is put back.
fn rewrite(path: &str, text: &str, expect: caret::Stamp) -> Result<(), String> {
    match write_safely(path, text, expect, false, || {}) {
        Saved::Written { .. } => Ok(()),
        Saved::Changed { .. } => Err("it changed as it was written: pick again".into()),
        Saved::Displaced { theirs, stamp } => {
            let _ = write_safely(path, &theirs, stamp, false, || {});
            Err("it changed as it was written: that change is kept, pick again".into())
        }
        Saved::Failed { why } => Err(why),
    }
}

/// `Effect::NoteSet`: `set` in the project's note at `path`, made if it is not there. `Err`: why not, no path in it.
pub(crate) fn note_set(path: &str, set: &ottospace_core::note_front::Set) -> Result<(), String> {
    note_change(path, |text| set.apply(text))
}

/// `change` made to the text of the note at `path`, made if it is not there. `Err`: why not, no path in it.
pub(crate) fn note_change(path: &str, change: impl FnOnce(&str) -> Result<String, &'static str>) -> Result<(), String> {
    // Never through a link: a project's note is no link (`markdown_in`), and what one names is not the notes'.
    let (text, stamp) = match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => return Err("its note is a link or a folder: change it there".into()),
        Ok(meta) => (fs::read_to_string(path).map_err(|err| err.kind().to_string())?, stamp_of(&meta)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => (String::new(), None),
        Err(err) => return Err(err.kind().to_string()),
    };
    let now = change(&text)?;
    if now == text {
        return Ok(());
    }
    rewrite(path, &now, stamp).map_err(|why| match why.contains('/') {
        true => {
            eprintln!("note not written: {why}");
            "it could not be written".into()
        }
        false => why,
    })
}

/// Writes `text` to `path` if its file is as `expect` says (none: no file there). Through a
/// link, the file it names is written and the link stays. Written to a temporary file beside it,
/// its mode copied, then swapped in with `renamex_np(RENAME_SWAP)`: the file displaced is looked
/// at, and a write that landed after the check (`between`, for a test) comes back as `Displaced`.
/// A file with other hard links is written in place, so they all keep it; so is one a program waits
/// for (`in_place`): `crontab -e` refuses another put there. A crash midway may cut that one short.
pub(crate) fn write_safely(
    path: &str,
    text: &str,
    expect: caret::Stamp,
    in_place: bool,
    between: impl FnOnce(),
) -> Saved {
    write(path, text, expect, in_place, false, between)
}

/// As `write_safely`. `theirs_stays`: with nobody to ask, a write that landed after the check is put back, and a file
/// with other hard links is not written.
fn write(
    path: &str,
    text: &str,
    expect: caret::Stamp,
    in_place: bool,
    theirs_stays: bool,
    between: impl FnOnce(),
) -> Saved {
    let failed = |err: io::Error| Saved::Failed { why: err.to_string() };
    let real = match fs::canonicalize(path) {
        Ok(real) => real,
        // Gone: written as a new file only if the user knew it was gone.
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            if expect.is_some() {
                return Saved::Changed { stamp: None };
            }
            between();
            let new = OpenOptions::new().write(true).create_new(true).mode(0o644).open(path);
            return match new.and_then(|file| written(file, text)) {
                Ok(stamp) => Saved::Written { stamp },
                Err(err) => failed(err),
            };
        }
        Err(err) => return failed(err),
    };
    let meta = match fs::metadata(&real) {
        Ok(meta) => meta,
        Err(err) => return failed(err),
    };
    let now = stamp_of(&meta);
    if now != expect {
        return Saved::Changed { stamp: now };
    }
    if theirs_stays && meta.nlink() > 1 {
        return Saved::Failed { why: "it has a second name on disk".into() };
    }
    if in_place || meta.nlink() > 1 {
        between();
        let file = OpenOptions::new().write(true).truncate(true).open(&real);
        return match file.and_then(|file| written(file, text)) {
            Ok(stamp) => Saved::Written { stamp },
            Err(err) => failed(err),
        };
    }
    let temp = temporary(&real);
    // Its mode set on the open file: `open`'s is cut by the umask (0o664 would be 0o644).
    let mode = fs::Permissions::from_mode(meta.mode() & 0o7777);
    let ours = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)
        .and_then(|file| file.set_permissions(mode).and_then(|()| written(file, text)));
    let stamp = match ours {
        Ok(stamp) => stamp,
        Err(err) => {
            let _ = fs::remove_file(&temp);
            return failed(err);
        }
    };
    between();
    match swap(&temp, &real) {
        Ok(true) => {
            // `temp` now names what was there: another's write if its stamp moved since the check.
            let displaced = fs::symlink_metadata(&temp).ok().and_then(|meta| stamp_of(&meta));
            if displaced == expect {
                let _ = fs::remove_file(&temp);
                return Saved::Written { stamp };
            }
            match read_text(&temp).filter(|_| !theirs_stays) {
                Some(theirs) => {
                    let _ = fs::remove_file(&temp);
                    Saved::Displaced { theirs: Arc::from(theirs), stamp }
                }
                // Not text the viewer can hold, or nobody is asked: theirs put back, ours dropped, as if found changed.
                None => match swap(&temp, &real) {
                    Ok(true) if fs::symlink_metadata(&temp).ok().and_then(|meta| stamp_of(&meta)) == stamp => {
                        let _ = fs::remove_file(&temp);
                        Saved::Changed { stamp: displaced }
                    }
                    _ => Saved::Failed { why: format!("another write was kept as {}", temp.display()) },
                },
            }
        }
        // A volume that cannot swap: a plain rename, the check its only guard.
        Ok(false) => match fs::rename(&temp, &real) {
            Ok(()) => Saved::Written { stamp },
            Err(err) => {
                let _ = fs::remove_file(&temp);
                failed(err)
            }
        },
        Err(err) => {
            let _ = fs::remove_file(&temp);
            failed(err)
        }
    }
}

/// A free name beside `real` for its next version: `.name.ottospace-<pid>-<n>`.
fn temporary(real: &Path) -> PathBuf {
    let name = real.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = real.parent().unwrap_or(Path::new("/"));
    let pid = std::process::id();
    (0..).map(|n| dir.join(format!(".{name}.ottospace-{pid}-{n}"))).find(|p| !p.exists()).unwrap_or_default()
}

/// Swaps the names of `a` and `b` at once. False: the volume cannot.
fn swap(a: &Path, b: &Path) -> io::Result<bool> {
    let (a, b) = (CString::new(a.as_os_str().as_bytes())?, CString::new(b.as_os_str().as_bytes())?);
    // SAFETY: two NUL-terminated paths that live through the call.
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } == 0 {
        return Ok(true);
    }
    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        Some(libc::ENOTSUP | libc::EINVAL) => Ok(false),
        _ => Err(err),
    }
}

/// `text` into `file`, synced: the stamp it then has (the same once renamed: its inode moves).
fn written(mut file: fs::File, text: &str) -> io::Result<caret::Stamp> {
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    Ok(stamp_of(&file.metadata()?))
}

/// A file's text, whole, and the stamp it had all along; none as `read_text`, if it changed meanwhile, or with other hard
/// links: a write could reach out of its checkout.
pub(crate) fn text_and_stamp(path: &Path) -> Option<(Arc<str>, caret::Stamp)> {
    let stamp =
        || fs::metadata(path).ok().filter(|meta| meta.is_file() && meta.nlink() == 1).and_then(|meta| stamp_of(&meta));
    let was = stamp()?;
    let text = read_text(path)?;
    (stamp() == Some(was)).then(|| (text.into(), Some(was)))
}

/// Why a rename may not write `path`: a hard link could reach out of its checkout, and a save needs its folder too.
pub(crate) fn not_to_write(path: &Path) -> Option<&'static str> {
    match fs::metadata(path) {
        Ok(meta) if meta.nlink() == 1 => {}
        Ok(_) => return Some("has a second name on disk"),
        Err(_) => return Some("could not be read"),
    }
    // SAFETY: a NUL-terminated path that lives through the call.
    let may = |path: &Path| {
        CString::new(path.as_os_str().as_bytes())
            .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::W_OK) } == 0)
    };
    (!may(path) || !path.parent().is_some_and(may)).then_some("may not be written")
}

/// `path` was written, moved or relinked at `time` or after: its change time, which no program sets, says so.
pub(crate) fn changed_since(path: &Path, time: SystemTime) -> bool {
    let changed = |meta: fs::Metadata| {
        Some(Duration::new(u64::try_from(meta.ctime()).ok()?, u32::try_from(meta.ctime_nsec()).ok()?))
    };
    let changed = fs::metadata(path).ok().and_then(changed);
    changed.zip(time.duration_since(UNIX_EPOCH).ok()).is_none_or(|(changed, time)| changed >= time)
}

/// A displaced file's text, whole; none if it is past the viewer's cap or not UTF-8.
fn read_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    let cap = ottospace_core::viewer::MAX_BYTES;
    fs::File::open(path).and_then(|file| file.take(cap + 1).read_to_end(&mut bytes)).ok()?;
    (bytes.len() as u64 <= cap).then_some(())?;
    String::from_utf8(bytes).ok()
}

/// An editing key with its ⌘, ⌥ and ⇧, as the core names it (`caret::edit_key`): ⌫ ⌦ ↵ Tab and
/// ⌘S. `None`: no editing key, or with ⌃.
pub(crate) fn edit_name(event: &KeyDownEvent) -> Option<String> {
    let (key, m) = (&event.keystroke.key, event.keystroke.modifiers);
    if m.control || m.function && key != "delete" {
        return None;
    }
    let name = crate::viewer::with_mods(&event.keystroke);
    caret::edit_key(&name).filter(|_| name != "cmd-x").map(|_| name)
}

impl Workspace {
    /// `Effect::SaveFile`: `text` written to file `file` on a thread; `ViewerSaved` once done.
    pub(crate) fn save_file(
        &mut self,
        file: &str,
        text: Arc<str>,
        save: u64,
        expect: caret::Stamp,
        [in_place, renames]: [bool; 2],
    ) {
        let (send, saving) = channel();
        let path = file.to_string();
        std::thread::spawn(move || {
            let _ = send.send(write(&path, &text, expect, in_place, renames, || {}));
            ottospace_mac::wake::post();
        });
        self.saves.push((file.to_string(), save, saving));
    }

    /// `Effect::SaveClosed`: one after another on a thread, each said as `save_file`'s.
    pub(crate) fn save_closed(&mut self, writes: Vec<Write>) {
        let (sends, saves): (Vec<_>, Vec<_>) = (writes.iter())
            .map(|write| {
                let (send, saving) = channel();
                (send, (write.file.clone(), write.save, saving))
            })
            .unzip();
        self.saves.extend(saves);
        std::thread::spawn(move || {
            for (Write { file, text, expect, .. }, send) in writes.iter().zip(sends) {
                let _ = send.send(write(file, text, *expect, false, true, || {}));
            }
            ottospace_mac::wake::post();
        });
    }

    /// Each tick: the saves done, said to the core. One that found the file changed reads it again.
    pub(crate) fn sync_saves(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut done = Vec::new();
        self.saves.retain(|(file, save, saving)| match saving.try_recv() {
            Ok(saved) => {
                done.push((file.clone(), *save, saved));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        });
        for (file, save, saved) in done {
            self.save_seen(&file, save, &saved);
            self.dispatch(Action::ViewerSaved { file, save, saved }, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// What a save of `file` did, to every pane on it.
    fn save_seen(&mut self, file: &str, save: u64, saved: &Saved) {
        let own = self.model.saves_as(file, save);
        for pane in self.model.file_viewers(file) {
            match saved {
                // A rename's, queued before the pane was on it: what it shows is from before.
                Saved::Written { .. } if !own => self.viewer_reread(pane),
                // What it wrote is no change to read again.
                Saved::Written { stamp } | Saved::Displaced { stamp, .. } => self.viewer_written(pane, *stamp),
                Saved::Changed { .. } => self.viewer_reread(pane),
                Saved::Failed { .. } => {}
            }
        }
    }

    /// Before a quit: each idea's words saved, and every save on its way waited for (2 s at most
    /// each), so one that fails is asked about. `act` sends an action on.
    pub(crate) fn save_ideas(&mut self, mut act: impl FnMut(&mut Self, Action)) {
        // Twice: words typed while a save was on its way go in the next.
        for _ in 0..2 {
            act(self, Action::IdeasSave);
            for (file, save, saving) in std::mem::take(&mut self.saves) {
                match saving.recv_timeout(std::time::Duration::from_secs(2)) {
                    Ok(saved) => {
                        self.save_seen(&file, save, &saved);
                        act(self, Action::ViewerSaved { file, save, saved });
                    }
                    Err(_) => self.saves.push((file, save, saving)),
                }
            }
        }
    }

    /// The text the input method sees, while an editable viewer has the keyboard and no field does:
    /// its caret's lines (`caret::ime_span`), their bytes, and the caret.
    pub(crate) fn viewer_ime(&self) -> Option<(Range<usize>, &str, &caret::Caret)> {
        let id = self.model.keyboard_editor().filter(|_| self.model.field().is_none())?;
        let (buffer, caret) = (self.model.viewer_buffer(id)?, self.model.viewer(id)?.caret.as_ref()?);
        let span = caret::ime_span(buffer, caret);
        Some((span.clone(), buffer.text().get(span)?, caret))
    }

    /// The input method's `text` over `over` (UTF-16 within `viewer_ime`'s span; none: the marked
    /// text or the selection), marked while `mark`.
    pub(crate) fn viewer_ime_input(
        &mut self,
        over: Option<Range<usize>>,
        text: &str,
        mark: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((span, shown, _)) = self.viewer_ime() else { return false };
        let at = |units| span.start + ottospace_core::edit::byte_at(shown, units);
        let over = over.map(|over| [at(over.start), at(over.end.max(over.start))]);
        let input = Input::Type { text: text.to_string(), over, mark };
        self.dispatch(Action::ViewerInput { input, at: crate::now_ms() }, self.input, window, cx);
        cx.notify();
        true
    }

    /// The input method ended its composition: the text stays as it is, unmarked.
    pub(crate) fn viewer_unmark(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.viewer_ime().is_none() {
            return false;
        }
        self.dispatch(Action::ViewerInput { input: Input::Unmark, at: crate::now_ms() }, self.input, window, cx);
        true
    }

    /// ⌘V into an editable viewer: the clipboard's text, the user's alone. False: none has the keyboard.
    pub(crate) fn viewer_paste(&mut self, text: Option<String>, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.model.keyboard_editor().is_none() {
            return false;
        }
        if let Some(text) = text.filter(|_| self.input == Origin::User) {
            self.dispatch(
                Action::ViewerInput { input: Input::Paste { text }, at: crate::now_ms() },
                self.input,
                window,
                cx,
            );
            cx.notify();
        }
        true
    }

    /// ⌘X in an editable viewer: its selection to the clipboard, then out of the text. The user's.
    pub(crate) fn viewer_cut(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.model.keyboard_editor().is_none() {
            return false;
        }
        if let Some((id, text)) = self.model.viewer_copy().filter(|_| self.input == Origin::User) {
            let text = text.to_string();
            self.copy_text(text, Some(id), ottospace_core::clip::Verb::Cut, cx);
            self.dispatch(Action::ViewerKey { key: "cmd-x".into() }, self.input, window, cx);
            cx.notify();
        }
        true
    }

    /// ⌘Z or ⇧⌘Z in an editable viewer. False: none has the keyboard.
    pub(crate) fn viewer_undo(&mut self, redo: bool, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.model.keyboard_editor().is_none() {
            return false;
        }
        let key = if redo { "cmd-shift-z" } else { "cmd-z" };
        self.dispatch(Action::ViewerKey { key: key.into() }, self.input, window, cx);
        cx.notify();
        true
    }

    /// The bar over an agent's file (`Model::agent_front`): its runner, model and effort, each a
    /// chip that opens its picker. Top right, over the frontmatter's short lines.
    pub(crate) fn front_bar(&self, id: PaneId, cx: &mut Context<Self>) -> Option<gpui::Div> {
        use ottospace_core::front::Field;
        use ottospace_core::row_menu::MenuOf;
        self.model.agent_front(id)?;
        let open = self.model.row_menu().and_then(|(menu, _)| match menu.row {
            MenuOf::Front(pane, field) if pane == id => Some(field),
            _ => None,
        });
        let chip = |field: Field| {
            let shown = self.model.front_shown(id, field).unwrap_or_default();
            div()
                .id(gpui::SharedString::from(format!("agent-front-{id}-{}", field.key())))
                .flex_none()
                .px_1()
                .rounded_sm()
                .when(open == Some(field), |d| d.bg(rgb(theme::BORDER_STRONG)))
                .hover(|s| s.bg(rgb(theme::BORDER_STRONG)))
                .child(format!("{shown} ▾"))
                .child(self.controls.mark(format!("agent-front:{id}:{}", field.key())))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_row_menu(MenuOf::Front(id, field), false, window, cx)
                }))
                .tooltip(move |_, cx| {
                    let tip = match field {
                        Field::Runner => "Runner: who runs this agent",
                        Field::Model => "Model: default is its runner's own",
                        Field::Effort => "Effort: default is its model's own",
                    };
                    gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.into())))
                })
        };
        Some(
            div()
                .absolute()
                .top_1()
                .right_3()
                .flex()
                .items_center()
                .gap_1()
                .px_1()
                .rounded_md()
                .bg(rgb(theme::RAISED))
                .border_1()
                .border_color(rgb(theme::BORDER))
                .text_xs()
                .text_color(rgb(theme::TEXT))
                .child(chip(Field::Runner))
                .child(chip(Field::Model))
                .child(chip(Field::Effort)),
        )
    }

    /// Over the viewer's foot while its file and its unsaved text disagree: why, and Keep mine,
    /// Take theirs and (for a change on disk) Show diff. A test run notes where each is.
    pub(crate) fn conflict_foot(&self, id: PaneId, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let conflict = self.model.viewer(id)?.conflict?;
        // Gone, or no longer text: nothing of theirs to take or diff.
        let theirs = self.model.viewer_theirs(id);
        let said = match conflict {
            Conflict::Changed if !theirs => "The file is gone or no longer text. Your changes are not saved.",
            Conflict::Changed => "The file changed on disk. Your changes are not saved.",
            Conflict::Displaced => "Saved over a change made at the same moment. Theirs is kept here.",
        };
        let button = |label: &'static str, choice: Choice, at: u8, primary: bool| {
            crate::viewer::tray_button(label, primary, &self.marks, crate::Mark::Conflict(id, at)).on_click(
                cx.listener(move |this, _, window, cx| {
                    this.dispatch(Action::ViewerConflict { pane: id, choice }, this.input, window, cx);
                    cx.notify();
                }),
            )
        };
        let diff = (conflict == Conflict::Changed && theirs).then(|| button("Show diff", Choice::Diff, 2, false));
        Some(
            div()
                .absolute()
                .left_2()
                .right_2()
                .bottom_2()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(rgb(theme::RAISED))
                .border_1()
                .border_color(rgb(theme::CONFIRM))
                .text_xs()
                .child(div().flex_none().text_color(rgb(theme::CONFIRM)).child("!"))
                .child(div().flex_1().min_w_0().text_color(rgb(theme::TEXT)).child(crate::cut_text(said)))
                .child(button("Keep mine", Choice::Mine, 0, true))
                .children(theirs.then(|| button("Take theirs", Choice::Theirs, 1, false)))
                .children(diff)
                .min_h(px(28.)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `path`'s stamp now, through a link: none if nothing is there.
    fn stamp_now(path: &Path) -> caret::Stamp {
        stamp_of(&fs::metadata(path).ok()?)
    }

    /// A folder of its own under the temp dir, removed on drop.
    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn dir(name: &str) -> Dir {
        let path = std::env::temp_dir().join(format!("ottospace-save-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Dir(fs::canonicalize(&path).unwrap())
    }

    #[test]
    fn a_save_replaces_the_file_keeps_its_mode_and_writes_through_a_link() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("link");
        let file = d.0.join("AGENTS.md");
        fs::write(&file, "old\n").unwrap();
        // Group-writable: a umask of 022 would take that bit from a new file.
        fs::set_permissions(&file, fs::Permissions::from_mode(0o664)).unwrap();
        let link = d.0.join("CLAUDE.md");
        std::os::unix::fs::symlink("AGENTS.md", &link).unwrap();
        let link = link.to_str().unwrap();
        let saved = write_safely(link, "new\n", stamp_now(&file), false, || {});
        // Its stamp is the file's now.
        assert_eq!(saved, Saved::Written { stamp: stamp_now(&file) });
        assert_eq!(fs::read_to_string(&file).unwrap(), "new\n");
        assert!(fs::symlink_metadata(link).unwrap().file_type().is_symlink(), "the link stays a link");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o7777, 0o664);
        // Nothing left beside it.
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 2);
    }

    #[test]
    fn a_closed_files_write_leaves_one_that_came_between_and_a_second_name() {
        let dir = dir("closed");
        let (file, second) = (dir.0.join("a.ts"), dir.0.join("b.ts"));
        let path = file.to_str().unwrap();
        fs::write(&file, "tide\n").unwrap();
        let (_, stamp) = text_and_stamp(&file).unwrap();
        let saved = write(path, "swell\n", stamp, false, true, || fs::write(&file, "theirs\n").unwrap());
        assert!(matches!(saved, Saved::Changed { .. }), "{saved:?}");
        assert_eq!(fs::read_to_string(&file).unwrap(), "theirs\n");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1, "nothing left beside it");
        fs::hard_link(&file, &second).unwrap();
        assert!(text_and_stamp(&file).is_none());
        let saved = write(path, "swell\n", stamp_now(&file), false, true, || {});
        assert!(matches!(saved, Saved::Failed { .. }), "{saved:?}");
        assert_eq!(fs::read_to_string(&second).unwrap(), "theirs\n");
    }

    #[test]
    fn a_changed_file_is_not_written_and_a_write_between_check_and_rename_comes_back() {
        let d = dir("race");
        let file = d.0.join("a.rs");
        fs::write(&file, "mine\n").unwrap();
        let read = stamp_now(&file);
        fs::write(&file, "theirs, longer\n").unwrap();
        let path = file.to_str().unwrap();
        let saved = write_safely(path, "ours\n", read, false, || {});
        assert_eq!(saved, Saved::Changed { stamp: stamp_now(&file) });
        assert_eq!(fs::read_to_string(&file).unwrap(), "theirs, longer\n");
        // An agent's write lands after the check: ours is written, theirs comes back.
        let read = stamp_now(&file);
        let saved = write_safely(path, "ours\n", read, false, || fs::write(&file, "agent's\n").unwrap());
        match saved {
            Saved::Displaced { theirs, .. } => assert_eq!(&*theirs, "agent's\n"),
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read_to_string(&file).unwrap(), "ours\n");
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 1);
        // One that is not text: put back, ours not written.
        let read = stamp_now(&file);
        let saved = write_safely(path, "ours again\n", read, false, || fs::write(&file, b"\xff\xfe").unwrap());
        assert_eq!(saved, Saved::Changed { stamp: stamp_now(&file) });
        assert_eq!(fs::read(&file).unwrap(), b"\xff\xfe");
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 1);
    }

    #[test]
    fn a_file_a_program_waits_for_is_the_same_file_after_a_save() {
        use std::os::unix::fs::MetadataExt;
        let d = dir("program");
        let file = d.0.join("COMMIT_EDITMSG");
        fs::write(&file, "a longer text than the new one").unwrap();
        let (path, inode) = (file.to_str().unwrap(), fs::metadata(&file).unwrap().ino());
        assert!(matches!(write_safely(path, "new", stamp_now(&file), true, || {}), Saved::Written { .. }));
        assert_eq!((fs::read_to_string(&file).unwrap().as_str(), fs::metadata(&file).unwrap().ino()), ("new", inode));
        assert!(matches!(write_safely(path, "again", None, true, || {}), Saved::Changed { .. }));
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        // Gone, and the user keeps theirs: made again.
        fs::remove_file(&file).unwrap();
        assert!(matches!(write_safely(path, "again", None, true, || {}), Saved::Written { .. }));
    }

    #[test]
    fn a_hard_linked_file_is_written_in_place_and_a_gone_one_only_if_known_gone() {
        let d = dir("hard");
        let file = d.0.join("a.txt");
        fs::write(&file, "one\n").unwrap();
        let other = d.0.join("b.txt");
        fs::hard_link(&file, &other).unwrap();
        let saved = write_safely(file.to_str().unwrap(), "two\n", stamp_now(&file), false, || {});
        assert!(matches!(saved, Saved::Written { .. }), "{saved:?}");
        assert_eq!(fs::read_to_string(&other).unwrap(), "two\n", "both names keep it");
        let gone = d.0.join("gone.txt");
        let path = gone.to_str().unwrap();
        assert_eq!(write_safely(path, "x", Some([1, 1, 1]), false, || {}), Saved::Changed { stamp: None });
        assert!(!gone.exists());
        assert!(matches!(write_safely(path, "x", None, false, || {}), Saved::Written { .. }));
        assert_eq!(fs::read_to_string(&gone).unwrap(), "x");
    }
}
