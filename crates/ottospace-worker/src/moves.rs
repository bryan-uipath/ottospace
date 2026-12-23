//! A main's move of a task here, stage by stage (plan §11). Its git is `ottospace_moves`'.

use ottospace_link::msg::JobId;
use ottospace_moves::land::Incoming;
use ottospace_worker_core::jobs::Spec;

/// A main's move, one at a time. `n`: this move's number: what a thread says of an older one is dropped.
/// `path`: the shared folder its commits were asked of; the pack lands there alone.
pub(crate) struct Move {
    pub(crate) n: u64,
    pub(crate) job: JobId,
    pub(crate) path: String,
    pub(crate) stage: Stage,
}

pub(crate) enum Stage {
    /// git is asked which commits are here.
    Asking(Incoming),
    Coming(Incoming),
    /// `stopped`: Stop came meanwhile; it never starts.
    Landing {
        spec: Box<Spec>,
        stopped: bool,
    },
}
