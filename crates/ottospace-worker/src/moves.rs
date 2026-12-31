//! A main's move of a task here or back, stage by stage (plan §11). Its git is `ottospace_moves`'.

use ottospace_link::msg::JobId;
use ottospace_moves::land::Incoming;
use ottospace_worker_core::jobs::Spec;

/// A main's move, one at a time. `n`: this move's number: what a thread says of an older one is dropped.
/// `path`: the shared folder its commits were asked of; the pack lands there alone, or is of it.
pub(crate) struct Move {
    pub(crate) n: u64,
    pub(crate) job: JobId,
    pub(crate) path: String,
    pub(crate) stage: Stage,
}

/// A new task's own worktree on its way: many at once, unlike moves. `stopped`: Stop came meanwhile.
pub(crate) struct Making {
    pub(crate) n: u64,
    pub(crate) spec: Spec,
    pub(crate) stopped: bool,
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
    /// git takes a job's work, asked for as `ask` on connection `link`, past `commits`. `stale`: an agent began in its
    /// folder meanwhile (not of a look), or it was asked again past others: what git read does not go.
    Taking {
        ask: u64,
        link: u64,
        commits: Vec<String>,
        stale: bool,
        look: bool,
    },
    /// Its pack goes back, part `n` sent last.
    Giving {
        ask: u64,
        look: bool,
        pack: Vec<u8>,
        n: u32,
    },
}

impl Stage {
    /// Only to be shown there: an agent at work in its folder does not stop it.
    pub(crate) fn looks(&self) -> bool {
        matches!(self, Stage::Taking { look: true, .. } | Stage::Giving { look: true, .. })
    }

    /// git is at it on a thread: another waits. One only sent or received gives way.
    pub(crate) fn busy(&self) -> bool {
        !matches!(self, Stage::Coming(_) | Stage::Giving { .. })
    }
}
