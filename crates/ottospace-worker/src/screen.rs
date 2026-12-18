//! Whether this Mac's screen is locked, from the login session's dictionary. While it is, app
//! control is paused (`Host::locked`); shell jobs go on. Unlocked only when the session says so
//! plainly: anything missing, of another type, or a session not on the console is locked.

use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::CFString;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGSessionCopyCurrentDictionary() -> CFDictionaryRef;
}

/// One key of the session's dictionary, as read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Absent,
    Bool(bool),
    /// Present, not a boolean.
    Other,
}

/// The session as the decision needs it. `None`: no session at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Session {
    on_console: Key,
    screen_locked: Key,
}

/// Unlocked only on the console (`kCGSessionOnConsoleKey` true) with `CGSSessionScreenIsLocked`
/// false or absent. No session, another user's console (fast user switching), or any other value:
/// locked.
fn locked_of(session: Option<Session>) -> bool {
    !matches!(session, Some(Session { on_console: Key::Bool(true), screen_locked: Key::Absent | Key::Bool(false) }))
}

pub(crate) fn locked() -> bool {
    locked_of(session())
}

/// The CF call: a thin shell over `locked_of`.
fn session() -> Option<Session> {
    // SAFETY: returns a dictionary we own (create rule), or null.
    let raw = unsafe { CGSessionCopyCurrentDictionary() };
    if raw.is_null() {
        return None;
    }
    let dict: CFDictionary<CFString, CFType> = unsafe { CFDictionary::wrap_under_create_rule(raw) };
    let key = |name: &'static str| match dict.find(CFString::from_static_string(name)) {
        None => Key::Absent,
        Some(v) => v.downcast::<CFBoolean>().map_or(Key::Other, |b| Key::Bool(b.into())),
    };
    Some(Session { on_console: key("kCGSSessionOnConsoleKey"), screen_locked: key("CGSSessionScreenIsLocked") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlocked_only_when_the_session_says_so_plainly() {
        let s = |on_console, screen_locked| Some(Session { on_console, screen_locked });
        assert!(!locked_of(s(Key::Bool(true), Key::Absent)));
        assert!(!locked_of(s(Key::Bool(true), Key::Bool(false))));
        assert!(locked_of(s(Key::Bool(true), Key::Bool(true))));
        assert!(locked_of(s(Key::Bool(true), Key::Other)), "a lock value of another type");
        assert!(locked_of(s(Key::Bool(false), Key::Absent)), "another user's console");
        assert!(locked_of(s(Key::Absent, Key::Absent)), "no console key");
        assert!(locked_of(s(Key::Other, Key::Bool(false))));
        assert!(locked_of(None), "no session");
    }

    /// The real session answers (this test runs logged in, unlocked or not): no crash, a bool.
    #[test]
    fn the_real_session_reads() {
        let _ = locked();
    }
}
