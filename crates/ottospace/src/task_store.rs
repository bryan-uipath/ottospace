//! The tasks' files, written on a thread of their own: a sync to disk can take seconds
//! (`config::save_task`). One writer, so a task's writes land in order; of those waiting only its
//! newest is written. A task not written is sent again after `AGAIN`, and once more at quit.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gpui::Context;
use ottospace_core::tasks::{Task, TaskId};

use crate::{Workspace, config, event_log};

/// How long after a write failed it is tried again.
const AGAIN: Duration = Duration::from_secs(5);

type Save = Arc<dyn Fn(&Task) -> io::Result<()> + Send + Sync>;

/// What the writer did with a task.
struct Wrote {
    id: TaskId,
    /// How many sends it stood for.
    sends: usize,
    took: Duration,
    result: io::Result<()>,
}

pub(crate) struct TaskStore {
    save: Save,
    /// Each task as its file has it, or will once the writer gets to it. None: to write.
    sent: BTreeMap<TaskId, Task>,
    /// Those whose last write failed, tried again when `due`.
    failed: BTreeSet<TaskId>,
    pub(crate) due: Option<Instant>,
    /// Sends the writer has not answered.
    pub(crate) writing: usize,
    writer: Option<(Sender<Task>, Receiver<Wrote>, JoinHandle<()>)>,
}

impl TaskStore {
    /// `read`: the tasks as their files have them.
    pub(crate) fn new<'a>(read: impl Iterator<Item = &'a Task>) -> Self {
        Self::saving(read, Arc::new(config::save_task))
    }

    fn saving<'a>(read: impl Iterator<Item = &'a Task>, save: Save) -> Self {
        let sent = read.map(|task| (task.id, task.clone())).collect();
        Self { save, sent, failed: BTreeSet::new(), due: None, writing: 0, writer: None }
    }

    /// Sends each of `tasks` that changed to the writer. One that failed waits until `due`, or
    /// goes at once with `quitting`.
    fn keep<'a>(&mut self, tasks: impl Iterator<Item = &'a Task>, quitting: bool) {
        let waits = !quitting && self.due.is_some_and(|due| due > Instant::now());
        for task in tasks {
            if self.sent.get(&task.id) == Some(task) || waits && self.failed.contains(&task.id) {
                continue;
            }
            self.sent.insert(task.id, task.clone());
            self.send(task.clone());
        }
        if !waits {
            self.due = None;
        }
    }

    fn send(&mut self, task: Task) {
        let (send, ..) = self.writer.get_or_insert_with(|| {
            let (send, tasks) = channel();
            let (say, wrote) = channel();
            let save = self.save.clone();
            (send, wrote, std::thread::spawn(move || write(&tasks, &*save, &say)))
        });
        self.writing += 1;
        let _ = send.send(task);
    }

    /// Takes the writer's answers: how long each write took, and the last that failed.
    fn take(&mut self) -> (Vec<Duration>, Option<String>) {
        let wrote: Vec<Wrote> = self.writer.iter().flat_map(|(_, wrote, _)| wrote.try_iter()).collect();
        self.answered(wrote)
    }

    fn answered(&mut self, wrote: Vec<Wrote>) -> (Vec<Duration>, Option<String>) {
        let (mut took, mut why) = (Vec::new(), None);
        for wrote in wrote {
            self.writing -= wrote.sends;
            took.push(wrote.took);
            match wrote.result {
                Ok(()) => {
                    self.failed.remove(&wrote.id);
                }
                Err(err) => {
                    why = Some(format!("tasks: could not save task {}: {err}", wrote.id));
                    self.sent.remove(&wrote.id);
                    self.failed.insert(wrote.id);
                    self.due = Some(Instant::now() + AGAIN);
                }
            }
        }
        (took, why)
    }

    /// Waits for every write sent; the next `keep` starts a writer again.
    fn finish(&mut self) -> (Vec<Duration>, Option<String>) {
        let Some((send, wrote, thread)) = self.writer.take() else { return Default::default() };
        drop(send);
        let _ = thread.join();
        self.answered(wrote.try_iter().collect())
    }
}

/// The writer: each task sent, until the store lets go of it and none waits.
fn write(tasks: &Receiver<Task>, save: &dyn Fn(&Task) -> io::Result<()>, say: &Sender<Wrote>) {
    let mut waiting: VecDeque<(Task, usize)> = VecDeque::new();
    loop {
        if waiting.is_empty() {
            let Ok(task) = tasks.recv() else { return };
            waiting.push_back((task, 1));
        }
        // A newer one takes the place of the same task's still waiting.
        for task in tasks.try_iter() {
            match waiting.iter_mut().find(|(older, _)| older.id == task.id) {
                Some((older, sends)) => (*older, *sends) = (task, *sends + 1),
                None => waiting.push_back((task, 1)),
            }
        }
        let Some((task, sends)) = waiting.pop_front() else { continue };
        let start = Instant::now();
        let result = save(&task);
        let _ = say.send(Wrote { id: task.id, sends, took: start.elapsed(), result });
        ottospace_mac::wake::nudge();
    }
}

impl Workspace {
    /// After every action: sends the tasks it changed to the writer. Timed: it is on the main thread.
    pub(crate) fn store_tasks(&mut self) {
        let start = Instant::now();
        self.tasks_saved();
        if self.keeping {
            self.task_store.keep(self.model.tasks.all(), self.quit_done);
        }
        // An action after the quit's own flush: nothing else waits for its write.
        if self.quit_done {
            self.tasks_quit();
        }
        let now = Instant::now();
        for (event, fields) in self.task_times.add(now, now - start, self.model.tasks.all().count()) {
            event_log::event(event, fields);
        }
    }

    /// Each tick: what the writer did, and what failed sent again once due.
    pub(crate) fn sync_tasks(&mut self, cx: &mut Context<Self>) {
        let unsaved = self.unsaved.clone();
        self.tasks_saved();
        if self.task_store.due.is_some_and(|due| due <= Instant::now()) {
            self.store_tasks();
        }
        if self.unsaved != unsaved {
            cx.notify();
        }
    }

    fn tasks_saved(&mut self) {
        let taken = self.task_store.take();
        self.tasks_taken(taken);
    }

    fn tasks_taken(&mut self, (took, why): (Vec<Duration>, Option<String>)) {
        let wrote = !took.is_empty();
        took.into_iter().for_each(|took| self.task_times.saved(took));
        if why.is_some() {
            self.unsaved = why;
        } else if wrote && self.task_store.failed.is_empty() {
            self.unsaved = None;
        }
    }

    /// The run ends: every task is written before it does, one that failed tried once more.
    pub(crate) fn tasks_quit(&mut self) {
        // What failed before is known first.
        let taken = self.task_store.finish();
        self.tasks_taken(taken);
        if self.keeping {
            self.task_store.keep(self.model.tasks.all(), true);
        }
        let (took, why) = self.task_store.finish();
        if let Some(why) = &why {
            eprintln!("{why}");
        }
        self.tasks_taken((took, why));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn task(id: TaskId, title: &str) -> Task {
        serde_json::from_value(serde_json::json!({ "id": id, "title": title, "state": "captured" })).unwrap()
    }

    type Saved = Arc<Mutex<Vec<(TaskId, String)>>>;

    /// A store whose disk notes each save, as `save` lets it.
    fn store(save: impl Fn(&Task) -> io::Result<()> + Send + Sync + 'static) -> (TaskStore, Saved) {
        let saved = Saved::default();
        let disk = saved.clone();
        let save = move |task: &Task| {
            save(task)?;
            disk.lock().unwrap().push((task.id, task.title.clone()));
            Ok(())
        };
        (TaskStore::saving([].iter(), Arc::new(save)), saved)
    }

    /// A disk that says when a write begins, then holds it until let go (or its test ends).
    fn slow() -> (impl Fn(&Task) -> io::Result<()> + Send + Sync + 'static, Receiver<TaskId>, Sender<()>) {
        let ((began, begins), (go, gate)) = (channel(), channel());
        let gate = Mutex::new(gate);
        let save = move |task: &Task| {
            let _ = began.send(task.id);
            let _ = gate.lock().unwrap().recv();
            Ok(())
        };
        (save, begins, go)
    }

    #[test]
    fn a_slow_disk_holds_no_caller_and_the_newest_of_a_task_is_written_last() {
        let (save, begins, go) = slow();
        let (mut store, saved) = store(save);
        store.keep([task(1, "a")].iter(), false);
        // The write of "a" is held at the disk: all below runs on the caller meanwhile.
        assert_eq!(begins.recv().unwrap(), 1);
        store.keep([task(1, "b"), task(2, "x")].iter(), false);
        store.keep([task(1, "c"), task(2, "x")].iter(), false);
        assert!(store.take().0.is_empty() && saved.lock().unwrap().is_empty());
        assert_eq!(store.writing, 4);
        drop(go);
        let (took, why) = store.finish();
        // "b" was never written: "c" took its place.
        assert_eq!(*saved.lock().unwrap(), [(1, "a".into()), (1, "c".into()), (2, "x".into())]);
        assert_eq!((took.len(), why, store.writing), (3, None, 0));
        // As its file has it: not written again.
        store.keep([task(1, "c"), task(2, "x")].iter(), false);
        assert_eq!(store.writing, 0);
    }

    #[test]
    fn a_failed_save_is_said_and_sent_again_when_due_or_at_quit() {
        let full = Arc::new(Mutex::new(true));
        let disk = full.clone();
        let (mut store, saved) = store(move |task| match task.id == 1 && *disk.lock().unwrap() {
            true => Err(io::Error::other("disk full")),
            false => Ok(()),
        });
        let tasks = [task(1, "a"), task(2, "x")];
        store.keep(tasks.iter(), false);
        assert_eq!(store.finish().1.as_deref(), Some("tasks: could not save task 1: disk full"));
        assert!(store.due.is_some() && store.failed.contains(&1));
        // Not before it is due; another task's change is.
        store.keep([task(1, "a"), task(2, "y")].iter(), false);
        store.finish();
        assert_eq!(*saved.lock().unwrap(), [(2, "x".into()), (2, "y".into())]);
        // Due, and it fails again: due again.
        store.due = Some(Instant::now());
        store.keep([task(1, "a")].iter(), false);
        assert!(store.finish().1.is_some() && store.due.is_some());
        // At quit it does not wait.
        *full.lock().unwrap() = false;
        store.keep([task(1, "a")].iter(), true);
        assert_eq!(store.finish().1, None);
        assert_eq!(saved.lock().unwrap().last(), Some(&(1, "a".into())));
        assert!(store.failed.is_empty() && store.due.is_none());
    }
}
