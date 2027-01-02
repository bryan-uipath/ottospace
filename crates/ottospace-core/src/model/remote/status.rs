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
    /// At rest while a background command of theirs runs.
    pub background: usize,
    /// Tasks in line for a place (`max_running_tasks`): no agent yet, or a reply that waits.
    pub queued: usize,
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
        let Agents { working, in_terminal, background, queued, needs_you } = self.agents();
        let load = (*usage != Usage::default()).then(|| Load {
            cpu: usage.cpu,
            gpu: usage.gpu,
            memory: usage.memory,
            disk: usage.disk.map(|(free, total)| Disk { free, total }),
        });
        Status { working, in_terminal, background, queued, needs_you, cards: self.remote_cards().len(), usage: load }
    }

    /// The `status` topic's value: the counts alone, `cards` of them cards. Never the load: sampled
    /// every 2 s, it would fire the topic on an idle Mac.
    pub(super) fn remote_status_topic(&self, cards: usize) -> u64 {
        let Agents { working, in_terminal, background, queued, needs_you } = self.agents();
        super::hash(&(working, in_terminal, background, queued, needs_you, cards))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::asking;
    use super::*;
    use crate::model::{Action, Origin};
    use crate::tasks::{Assign, State};

    #[test]
    fn the_status_is_the_bars_counts_the_cards_and_the_load() {
        let mut m = asking();
        let none = m.remote_status(&Usage::default());
        assert_eq!(
            none,
            Status { working: 1, in_terminal: 0, background: 0, queued: 0, needs_you: 0, cards: 1, usage: None }
        );
        let add = Action::TaskAdd {
            title: "b".into(),
            priority: 1,
            state: State::NeedsYou,
            tab: None,
            assign: Assign::default(),
        };
        m.update(add.sent_by(Origin::Socket));
        let usage = Usage { cpu: Some(23), memory: Some(61), disk: Some((412, 994)), ..Usage::default() };
        let json = serde_json::to_value(m.remote_status(&usage)).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"working": 1, "in_terminal": 0, "background": 0, "queued": 0, "needs_you": 1, "cards": 1,
                "usage": {"cpu": 23, "gpu": null, "memory": 61, "disk": {"free": 412, "total": 994}}})
        );
    }
}
