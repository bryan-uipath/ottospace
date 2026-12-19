//! A slow log must never make a frame wait for disk or for space in a queue.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::time::Duration;

enum Message<T> {
    Record(T),
    Drain(mpsc::Sender<()>),
}

pub(crate) struct Writer<T> {
    tx: SyncSender<Message<T>>,
    lost: Arc<AtomicBool>,
}

impl<T: Send + 'static> Writer<T> {
    pub fn start(
        name: &str,
        capacity: usize,
        mut write: impl FnMut(T) -> std::io::Result<()> + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::sync_channel(capacity);
        let lost = Arc::new(AtomicBool::new(false));
        let failed = lost.clone();
        // Keep trying after a transient disk error. A partial trace must still fail its check.
        let _ = std::thread::Builder::new().name(name.into()).spawn(move || {
            for message in rx {
                match message {
                    Message::Record(row) => {
                        if write(row).is_err() {
                            failed.store(true, Ordering::Relaxed);
                        }
                    }
                    Message::Drain(done) => drop(done.send(())),
                }
            }
        });
        Self { tx, lost }
    }

    pub fn push(&self, row: T) {
        if self.tx.try_send(Message::Record(row)).is_err() {
            self.lost.store(true, Ordering::Relaxed);
        }
    }

    /// Only at a benchmark read boundary or on quit. Reject incomplete measurements.
    pub fn drain(&self, timeout: Duration) -> bool {
        let (done, ack) = mpsc::channel();
        self.tx.try_send(Message::Drain(done)).is_ok()
            && ack.recv_timeout(timeout).is_ok()
            && !self.lost.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stalled_sink_cannot_block_a_producer_or_silently_lose_a_trace() {
        let (ready, started) = mpsc::channel();
        let (resume, wait) = mpsc::channel();
        let sink = Writer::start("test", 2, move |_| {
            ready.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(3)).unwrap();
            Ok(())
        });
        sink.push(1);
        started.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(!sink.drain(Duration::ZERO));
        resume.send(()).unwrap();
        assert!(sink.drain(Duration::from_secs(1)));
    }

    #[test]
    fn an_overflow_invalidates_the_trace_even_after_the_sink_catches_up() {
        let (ready, started) = mpsc::channel();
        let (resume, wait) = mpsc::channel();
        let (seen, written) = mpsc::channel();
        let sink = Writer::start("test", 1, move |i| {
            if i == 1 {
                ready.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(3)).unwrap();
            } else {
                seen.send(i).unwrap();
            }
            Ok(())
        });
        sink.push(1);
        started.recv_timeout(Duration::from_secs(1)).unwrap();
        sink.push(2);
        sink.push(3);
        resume.send(()).unwrap();
        assert_eq!(written.recv_timeout(Duration::from_secs(1)).unwrap(), 2);
        assert!(!sink.drain(Duration::from_secs(1)));
    }

    #[test]
    fn drain_observes_all_prior_records_and_write_errors() {
        let (tx, rx) = mpsc::channel();
        let sink = Writer::start("test", 4, move |i| {
            if i == 3 {
                return Err(std::io::Error::other("full"));
            }
            tx.send(i).unwrap();
            Ok(())
        });
        sink.push(1);
        sink.push(2);
        assert!(sink.drain(Duration::from_secs(1)));
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [1, 2]);
        sink.push(3);
        sink.push(4);
        assert!(!sink.drain(Duration::from_secs(1)));
        assert_eq!(rx.try_recv().unwrap(), 4);
    }
}
