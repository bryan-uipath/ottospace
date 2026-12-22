//! The screen's lock on Linux: always locked, as no app control is offered here yet (plan, slice 8)
//! and a server has no screen. Shell and file jobs go on while locked.

pub(crate) fn locked() -> bool {
    true
}
