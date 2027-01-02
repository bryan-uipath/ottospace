//! What the services follow (`events.follow`): each is given what is new of the tasks as it asks, four times a second at most, and
//! waits while nothing is. What is new is the core's to say (`ottospace_core::model::follow`).

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::Value;

use ottospace_core::model::Model;
use ottospace_core::model::follow::{Follower, Lists, Whose};

/// Gives the remote's token as it is at a look, hidden in what that look gives: read off this thread, as it may be in a file.
pub(crate) type Token = Box<dyn Fn() -> String + Send>;

/// How often all are looked at, together, at most.
const EVERY: Duration = Duration::from_millis(250);

/// One `follow` of a run asks for what is new, or is over.
pub(crate) struct Asked {
    /// The run, and its `follow` by number.
    pub(crate) of: (u64, u32),
    /// None: it is over.
    pub(crate) whose: Option<Whose>,
    /// Takes what is new, once, off this thread: with the live passes still in it.
    pub(crate) tell: Box<dyn Fn(Vec<Value>, Token) + Send>,
    /// Its run ended.
    pub(crate) gone: Box<dyn Fn() -> bool + Send>,
}

struct Following {
    asked: Asked,
    follower: Follower,
    waits: bool,
}

pub(crate) struct Follows {
    asked: (Sender<Asked>, Receiver<Asked>),
    all: Vec<Following>,
    looked: Option<Instant>,
    /// When to look again, where something may have changed just after a look. None: the next step of the loop is soon enough.
    pub(crate) due: Option<Instant>,
}

impl Default for Follows {
    fn default() -> Self {
        Self { asked: channel(), all: Vec::new(), looked: None, due: None }
    }
}

impl Follows {
    pub(crate) fn asks(&self) -> Sender<Asked> {
        self.asked.0.clone()
    }

    /// Each step of the loop: whatever changes the model makes one.
    pub(crate) fn step(&mut self, model: &Model, token: impl Fn() -> Token, now: Instant) {
        for asked in self.asked.1.try_iter() {
            let at = self.all.iter().position(|one| one.asked.of == asked.of);
            match (&asked.whose, at) {
                (None, at) => drop(at.map(|at| self.all.remove(at))),
                (Some(_), Some(at)) => self.all[at].waits = true,
                (Some(whose), None) => {
                    let follower = Follower::new(whose.clone());
                    self.all.push(Following { asked, follower, waits: true });
                }
            }
        }
        self.all.retain(|one| !(one.asked.gone)());
        self.due = None;
        if !self.all.iter().any(|one| one.waits) {
            return;
        }
        self.due = self.looked.map(|at| at + EVERY).filter(|again| *again > now);
        if self.due.is_some() {
            return;
        }
        self.looked = Some(now);
        let lists = Lists::now(model, &|_| ());
        for one in self.all.iter_mut().filter(|one| one.waits) {
            let new = one.follower.next(model, &lists, &|_| ());
            if !new.is_empty() {
                one.waits = false;
                (one.asked.tell)(new, token());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    #[test]
    fn one_is_told_as_it_asks_four_times_a_second_at_most() {
        let (mut all, mut m, now) = (Follows::default(), Model::default(), Instant::now());
        let (told, heard) = channel();
        let over = Arc::new(AtomicBool::new(false));
        let ask = |all: &Follows, whose: Option<Whose>| {
            let (told, over) = (told.clone(), over.clone());
            let tell = Box::new(move |new: Vec<Value>, _: Token| told.send(new.len()).unwrap());
            all.asks().send(Asked { of: (1, 1), whose, tell, gone: Box::new(move || over.load(Relaxed)) }).unwrap();
        };
        let none = || -> Token { Box::new(String::new) };
        let at = |ms: u64| now + Duration::from_millis(ms);
        let file = |m: &mut Model, title: &str| m.tasks.add(title.into(), 1, ottospace_core::tasks::State::Captured);
        ask(&all, Some(Whose::None));
        all.step(&m, none, at(0));
        assert_eq!(heard.try_recv(), Ok(5), "each list");
        file(&mut m, "Made up");
        all.step(&m, none, at(300));
        assert!(heard.try_recv().is_err() && all.due.is_none(), "it has not asked");
        ask(&all, Some(Whose::None));
        all.step(&m, none, at(310));
        assert_eq!(heard.try_recv(), Ok(1));
        // Changed just after: not yet, and the loop is to come back for it.
        ask(&all, Some(Whose::None));
        file(&mut m, "Another");
        all.step(&m, none, at(320));
        assert!(heard.try_recv().is_err());
        assert_eq!(all.due, Some(at(560)));
        all.step(&m, none, at(560));
        assert_eq!((heard.try_recv(), all.due), (Ok(1), None));
        // Nothing new: it waits, and wakes nobody.
        ask(&all, Some(Whose::None));
        all.step(&m, none, at(900));
        assert!(heard.try_recv().is_err() && all.due.is_none());
        // Over, and asked anew: all again.
        ask(&all, None);
        ask(&all, Some(Whose::None));
        all.step(&m, none, at(1200));
        assert_eq!(heard.try_recv(), Ok(5));
        ask(&all, Some(Whose::None));
        over.store(true, Relaxed);
        all.step(&m, none, at(2000));
        assert!(all.all.is_empty(), "its run ended, also as it had just asked");
    }
}
