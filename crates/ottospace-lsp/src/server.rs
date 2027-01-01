//! Runs a language server as a child process: one thread writes its stdin from a queue, one reads
//! its stdout into events and our replies. Neither waits on the caller, nor the caller on them.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Command};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use ottospace_agents::Untrusted;
use ottospace_agents::driver::{Launched, Tree, launch, lock, read_some};
use serde_json::Value;

use crate::client::{Client, Event};
use crate::frame::{Frames, framed};
use crate::position::Encoding;

/// How long one that closed a pipe has to exit before it is killed: its own exit code says more.
const GRACE: Duration = Duration::from_secs(1);

/// Says what the server does, and wakes who listens. After `Broken` or the exit, nothing.
#[derive(Clone)]
struct Voice {
    tx: Arc<Mutex<Option<Sender<Event>>>>,
    wake: fn(),
}

impl Voice {
    fn say(&self, event: Event) {
        let mut tx = lock(&self.tx);
        let last = matches!(event, Event::Broken(_));
        if let Some(tx) = &*tx {
            let _ = tx.send(event);
        }
        if last {
            *tx = None;
        }
        (self.wake)();
    }

    fn broken(&self, why: Untrusted, tree: &Tree) {
        self.say(Event::Broken(why));
        let _ = tree.kill();
    }

    /// A pipe closed: it is exiting, or runs on where nobody can speak to it.
    fn closed(&self, tree: &Tree) {
        if !within(GRACE, || tree.reaped()) {
            let why = "it closed its pipe and runs on";
            self.broken(Untrusted::new(why, why.len()), tree);
        }
    }
}

/// Waits up to `limit` for `done`.
fn within(limit: Duration, done: impl Fn() -> bool) -> bool {
    let step = Duration::from_millis(10);
    for _ in 0..limit.as_millis() / step.as_millis() {
        if done() {
            return true;
        }
        thread::sleep(step);
    }
    done()
}

/// One running server. Dropped, it is killed with everything it started.
pub struct Server {
    tree: Tree,
    client: Arc<Mutex<Client>>,
    writes: Sender<Vec<Value>>,
    events: Receiver<Event>,
}

impl Server {
    /// Starts `command`, an absolute program with its arguments, for the files in `folders`. `wake` is
    /// called after each event, on a thread of ours. `options` and `settings`: `Known`'s.
    pub fn start(
        command: Command,
        folders: Vec<PathBuf>,
        [options, settings]: [Value; 2],
        wake: fn(),
    ) -> io::Result<Self> {
        let Launched { stdin, stdout, tree, ending, .. } = launch(command)?;
        let client = Client::new(folders, settings);
        let (writes, queue) = mpsc::channel();
        let _ = writes.send(vec![client.opening(std::process::id(), options)]);
        let client = Arc::new(Mutex::new(client));
        let (tx, events) = mpsc::channel();
        let voice = Voice { tx: Arc::new(Mutex::new(Some(tx.clone()))), wake };
        if let Some(stdin) = stdin {
            let (voice, tree) = (voice.clone(), tree.clone());
            thread::spawn(move || {
                if write(stdin, queue).is_err() {
                    voice.closed(&tree);
                }
            });
        }
        let (reading, replies, saying, killing) = (client.clone(), writes.clone(), voice.clone(), tree.clone());
        let reader = thread::spawn(move || match stdout.and_then(|stdout| read(stdout, &reading, &replies, &saying)) {
            Some(why) => saying.broken(why, &killing),
            None => saying.closed(&killing),
        });
        thread::spawn(move || {
            let (code, signal, stderr) = ending.wait();
            // What it said before is read first; a process it left may hold its stdout open for good.
            within(GRACE, || reader.is_finished());
            *lock(&voice.tx) = None;
            let _ = tx.send(Event::Exited { code, signal, stderr });
            wake();
        });
        Ok(Self { tree, client, writes, events })
    }

    /// Does `act` and queues what it writes, in the order things are done.
    fn send<T>(&self, act: impl FnOnce(&mut Client) -> (T, Vec<Value>)) -> T {
        let mut client = lock(&self.client);
        let (done, messages) = act(&mut client);
        // Fails only once it is gone: `Exited` says so.
        let _ = self.writes.send(messages);
        done
    }

    /// See `Client::open`, and the same for those below.
    pub fn open(&self, path: &Path, language: &str, text: &str) {
        self.send(|client| ((), client.open(path, language, text)));
    }

    pub fn edit(&self, path: &Path, text: &str) {
        self.send(|client| ((), client.edit(path, text)));
    }

    pub fn close(&self, path: &Path) {
        self.send(|client| ((), client.close(path)));
    }

    pub fn set_folders(&self, folders: Vec<PathBuf>) {
        self.send(|client| ((), client.set_folders(folders)));
    }

    pub fn ask(&self, method: &str, params: Value) -> Option<u64> {
        self.send(|client| client.ask(method, params).map_or((None, Vec::new()), |(id, question)| (Some(id), question)))
    }

    pub fn encoding(&self) -> Option<Encoding> {
        lock(&self.client).encoding()
    }

    pub fn events(&self) -> &Receiver<Event> {
        &self.events
    }

    /// Asks it to end, or kills one not ready. `Exited` follows; one that takes too long, drop.
    pub fn stop(&self) {
        let asked = self.send(|client| client.stop().map_or((false, Vec::new()), |messages| (true, messages)));
        if !asked {
            let _ = self.tree.kill();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.tree.kill();
    }
}

/// Writes what is queued until a write fails or nobody is left to queue.
fn write(mut stdin: ChildStdin, queue: Receiver<Vec<Value>>) -> io::Result<()> {
    for message in queue.into_iter().flatten() {
        stdin.write_all(&framed(&message.to_string()))?;
        stdin.flush()?;
    }
    Ok(())
}

/// Reads until the server's stdout ends, or to why it cannot be read on.
fn read(
    mut stdout: ChildStdout,
    client: &Mutex<Client>,
    replies: &Sender<Vec<Value>>,
    voice: &Voice,
) -> Option<Untrusted> {
    let broken = |why: &str| Some(Untrusted::new(why, why.len()));
    let (mut frames, mut buffer) = (Frames::default(), vec![0; 64 << 10]);
    while let Some(n) = read_some(&mut stdout, &mut buffer) {
        frames.push(&buffer[..n]);
        loop {
            let body = match frames.take() {
                Ok(Some(body)) => body,
                Ok(None) => break,
                Err(why) => return broken(why),
            };
            let Ok(message) = serde_json::from_slice(&body) else { return broken("a message that is no JSON") };
            let mut client = lock(client);
            let read = client.read(&message);
            // Under the lock, so what is done next is written after.
            let _ = replies.send(read.replies);
            drop(client);
            for event in read.events {
                match event {
                    Event::Broken(why) => return Some(why),
                    event => voice.say(event),
                }
            }
        }
    }
    None
}
