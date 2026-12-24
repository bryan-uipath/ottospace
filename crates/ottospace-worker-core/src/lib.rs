//! A remote worker's rules (`docs/ai/remote-workers/plan.md` §1, §5): its policy and what it
//! decides (`policy`), the job table its journal replays (`jobs`), leases (`lease`) and pending
//! approvals (`approvals`), the local control socket's messages (`control`), the variables its tasks get (`variables`). Pure: the worker passes the time in and carries out what this returns.

pub mod approvals;
pub mod control;
pub mod jobs;
pub mod lease;
pub mod policy;
#[cfg(test)]
mod rng;
pub mod variables;

use ottospace_link::Key;

/// Who asks: the worker's own user, at its screen or console, or a paired main, by its pinned key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Local,
    Main(Key),
}
