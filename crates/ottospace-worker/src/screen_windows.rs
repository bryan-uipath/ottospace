//! Whether this Windows session's screen is locked (`screen.rs` on macOS). While it is, app control
//! is paused (`Host::locked`); shell jobs go on. Unlocked only when the input desktop is the
//! session's `Default` one (the lock screen and UAC's prompt are on `Winlogon`, which this account
//! cannot open) and the session is active (`WTSActive`: logged on and connected). Anything else,
//! or anything unreadable: locked.

use windows_sys::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSActive, WTSConnectState, WTSFreeMemory,
    WTSQuerySessionInformationW,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_READOBJECTS, GetUserObjectInformationW, OpenInputDesktop, UOI_NAME,
};

/// The input desktop, as read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Desktop {
    /// The session's own: `Default`.
    Default,
    /// Another (`Winlogon`, `Screen-saver`, a program's own).
    Other,
    /// Not openable or not named: the secure desktop, or a session with no input (a service's).
    Unreadable,
}

/// The session's connect state, as read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Connect {
    Active,
    /// Connected with nobody logged on, disconnected, or any other.
    Other,
    Unreadable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Session {
    desktop: Desktop,
    connect: Connect,
}

/// Unlocked only on the `Default` desktop of an active session.
fn locked_of(s: Session) -> bool {
    !matches!(s, Session { desktop: Desktop::Default, connect: Connect::Active })
}

pub(crate) fn locked() -> bool {
    locked_of(Session { desktop: desktop(), connect: connect() })
}

fn desktop() -> Desktop {
    // SAFETY: a desktop handle we own, closed below.
    let desk = unsafe { OpenInputDesktop(0, 0, DESKTOP_READOBJECTS) };
    if desk.is_null() {
        return Desktop::Unreadable;
    }
    let mut name = [0u16; 64];
    let mut needed = 0u32;
    let size = std::mem::size_of_val(&name) as u32;
    // SAFETY: the buffer and its size in bytes.
    let got = unsafe { GetUserObjectInformationW(desk, UOI_NAME, name.as_mut_ptr().cast(), size, &mut needed) };
    unsafe { CloseDesktop(desk) };
    if got == 0 {
        return Desktop::Unreadable;
    }
    let len = name.iter().position(|c| *c == 0).unwrap_or(name.len());
    match String::from_utf16(&name[..len]) {
        Ok(n) if n.eq_ignore_ascii_case("Default") => Desktop::Default,
        Ok(_) => Desktop::Other,
        Err(_) => Desktop::Unreadable,
    }
}

fn connect() -> Connect {
    let mut buf: *mut u16 = std::ptr::null_mut();
    let mut bytes = 0u32;
    // SAFETY: this session's state, in a buffer the call allocates; freed below.
    let ok = unsafe {
        WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSConnectState,
            &mut buf,
            &mut bytes,
        )
    };
    if ok == 0 || buf.is_null() {
        return Connect::Unreadable;
    }
    let state = (bytes as usize >= std::mem::size_of::<i32>()).then(|| unsafe { buf.cast::<i32>().read_unaligned() });
    unsafe { WTSFreeMemory(buf.cast()) };
    match state {
        Some(s) if s == WTSActive => Connect::Active,
        Some(_) => Connect::Other,
        None => Connect::Unreadable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlocked_only_on_the_default_desktop_of_an_active_session() {
        let s = |desktop, connect| Session { desktop, connect };
        assert!(!locked_of(s(Desktop::Default, Connect::Active)));
        for desktop in [Desktop::Other, Desktop::Unreadable] {
            assert!(locked_of(s(desktop, Connect::Active)), "{desktop:?}");
        }
        for connect in [Connect::Other, Connect::Unreadable] {
            assert!(locked_of(s(Desktop::Default, connect)), "{connect:?}");
        }
        assert!(locked_of(s(Desktop::Unreadable, Connect::Unreadable)));
    }

    /// The real session answers (on the runner: no crash, a bool, whatever its desktop).
    #[test]
    fn the_real_session_reads() {
        let _ = locked();
    }
}
