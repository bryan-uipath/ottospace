//! `GET status`: the status bar's counts and the Mac's load, for a wrist or a HUD. Counts only:
//! no title, no name.

use serde::Serialize;

use super::super::Model;
use crate::status_bar::{Agents, Usage};

/// The roll-up a device reads: the status bar's agents (`Agents`), the cards waiting, the load.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Status {
    /// Agents at work, a terminal's included.
    pub working: usize,
    /// Of `working`, those in a terminal, no task's.
    pub in_terminal: usize,
    pub needs_you: usize,
    /// Question cards waiting, as `GET cards` lists them.
    pub cards: usize,
    /// The Mac's load as the bar holds it; null while none is read.
    pub usage: Option<Load>,
}

/// `Usage` as a device reads it: each share in whole percent, a figure not read null.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Load {
    pub cpu: Option<u8>,
    pub gpu: Option<u8>,
    pub memory: Option<u8>,
    pub disk: Option<Disk>,
}

/// The startup disk's room, in bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Disk {
    pub free: u64,
    pub total: u64,
}

impl Model {
    /// The roll-up, with `usage` the load the shell's bar holds.
    pub fn remote_status(&self, usage: &Usage) -> Status {
        let Agents { working, in_terminal, needs_you } = self.agents();
        let load = (*usage != Usage::default()).then(|| Load {
            cpu: usage.cpu,
            gpu: usage.gpu,
            memory: usage.memory,
            disk: usage.disk.map(|(free, total)| Disk { free, total }),
        });
        Status { working, in_terminal, needs_you, cards: self.remote_cards().len(), usage: load }
    }

    /// The `status` topic: its counts alone. The load is left out: sampled every 2 s, it would
    /// fire the topic on an idle Mac; a device reads it with the counts or on its own timer.
    pub fn remote_status_topic(&self) -> (String, u64) {
        ("status".into(), super::hash(&self.remote_status(&Usage::default())))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Grants;
    use super::super::tests::asking;
    use super::*;
    use crate::model::{Action, Origin};
    use crate::tasks::{Assign, State};

    #[test]
    fn the_status_is_the_bars_counts_the_cards_and_the_load() {
        let mut m = asking();
        let none = m.remote_status(&Usage::default());
        assert_eq!(none, Status { working: 1, in_terminal: 0, needs_you: 0, cards: 1, usage: None });
        let add = Action::TaskAdd {
            title: "b".into(),
            priority: 1,
            state: State::NeedsYou,
            tab: None,
            assign: Assign::default(),
        };
        m.update(add.sent_by(Origin::Socket));
        let usage = Usage { cpu: Some(23), gpu: None, memory: Some(61), disk: Some((412, 994)) };
        let json = serde_json::to_value(m.remote_status(&usage)).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"working": 1, "in_terminal": 0, "needs_you": 1, "cards": 1,
                "usage": {"cpu": 23, "gpu": null, "memory": 61, "disk": {"free": 412, "total": 994}}})
        );
    }

    #[test]
    fn the_topic_moves_with_the_counts_never_by_itself() {
        let mut m = asking();
        let idle = m.remote_status_topic();
        assert_eq!(idle.0, "status");
        assert_eq!(m.remote_status_topic(), idle, "idle: the same each look");
        // A card answered: one fewer waiting.
        let grants = Grants { read: true, answer: true, start: true, control: false };
        let run = m.remote_cards()[0].run;
        let answers = vec![vec![0], vec![1]];
        m.update(Action::RemoteAnswer { task: 1, ticket: 7, run, answers }.sent_by(Origin::Remote(grants)));
        assert_ne!(m.remote_status_topic(), idle);
    }
}
