//! *Keep screen on*: asks Windows to keep the display lit, as a video player does. It sends no
//! input, so a lock the machine's policy sets still comes. Windows drops it as this process ends.

/// Whether this machine can be asked.
pub(crate) const CAN: bool = cfg!(windows);

/// One more holder, or one less: held while there is any (the dashboard, the Curtain). For the calling thread: always
/// the window's.
#[cfg(windows)]
pub(crate) fn hold(on: bool) -> bool {
    thread_local!(static HOLDERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });
    let holders = HOLDERS.get();
    HOLDERS.set(if on { holders + 1 } else { holders.saturating_sub(1) });
    let on = HOLDERS.get() > 0;
    use windows_sys::Win32::System::Power::{
        ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };
    let flags = if on { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
    // SAFETY: flags only, no pointer.
    unsafe { SetThreadExecutionState(flags) != 0 }
}

#[cfg(not(windows))]
pub(crate) fn hold(_: bool) -> bool {
    false
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn windows_takes_the_request_and_lets_it_go() {
        assert!(super::hold(true) && super::hold(false));
    }
}
