//! Runs a language server as a child process: one thread writes its stdin from a queue, one reads
//! its stdout into events and our replies. Neither waits on the caller, nor the caller on them.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Command};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use ottospace_agents::Untrusted;
use ottospace_agents::driver::{Ending, Launched, Tree, launch, lock};
use serde_json::Value;

use crate::client::{Client, Event};
use crate::frame::{Frames, framed};
use crate::position::Encoding;

/// One running server. Dropped, it is killed with everything it started.
pub struct Server {
    tree: Tree,
    client: Arc<Mutex<Client>>,
    writes: Sender<Vec<Value>>,
    events: Receiver<Event>,
}

impl Server {
    /// Starts `command`, an absolute program with its arguments, for the files in `folders`.
    pub fn start(command: Command, folders: Vec<PathBuf>, options: Value) -> io::Result<Self> {
        let Launched { stdin, stdout, tree, ending, .. } = launch(command)?;
        let client = Client::new(folders, options);
        let (writes, queue) = mpsc::channel();
        let _ = writes.send(vec![client.opening(std::process::id())]);
        if let Some(stdin) = stdin {
            thread::spawn(move || write(stdin, queue));
        }
        let client = Arc::new(Mutex::new(client));
        let (tx, events) = mpsc::channel();
        let (reading, replies, killing) = (client.clone(), writes.clone(), tree.clone());
        thread::spawn(move || {
            if let Some(why) = stdout.and_then(|stdout| read(stdout, &reading, &replies, &tx)) {
                let _ = tx.send(Event::Broken(why));
                let _ = killing.kill();
            }
            // Its stdin closes with the last sender: ours here, and the `Server`'s.
            drop(replies);
            exited(ending, &tx);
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

    pub fn ask(&self, method: &str, params: Value) -> u64 {
        self.send(|client| client.ask(method, params))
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
fn write(mut stdin: ChildStdin, queue: Receiver<Vec<Value>>) {
    for message in queue.into_iter().flatten() {
        if stdin.write_all(&framed(&message.to_string())).and_then(|()| stdin.flush()).is_err() {
            return;
        }
    }
}

/// Reads until the server's stdout ends, or to why it cannot be read on.
fn read(
    mut stdout: ChildStdout,
    client: &Mutex<Client>,
    replies: &Sender<Vec<Value>>,
    tx: &Sender<Event>,
) -> Option<Untrusted> {
    let broken = |why: &str| Some(Untrusted::new(why, why.len()));
    let (mut frames, mut buffer) = (Frames::default(), vec![0; 64 << 10]);
    loop {
        match stdout.read(&mut buffer) {
            Ok(0) => return None,
            Ok(n) => frames.push(&buffer[..n]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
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
                    event => drop(tx.send(event)),
                }
            }
        }
    }
}

fn exited(ending: Ending, tx: &Sender<Event>) {
    let (code, signal, stderr) = ending.wait();
    let _ = tx.send(Event::Exited { code, signal, stderr });
}
