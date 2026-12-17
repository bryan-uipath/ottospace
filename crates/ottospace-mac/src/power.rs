//! Stay awake's power assertions and the power source (`docs/ai/awake.md`). macOS drops an
//! assertion when its process ends: none outlives ottospace.

use std::ffi::{c_char, c_void};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use ottospace_core::awake::{Hold, Power};

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(kind: *const c_void, level: u32, name: *const c_void, id: *mut u32) -> i32;
    fn IOPMAssertionDeclareUserActivity(name: *const c_void, kind: u32, id: *mut u32) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
    fn IOPSCopyPowerSourcesInfo() -> *const c_void;
    fn IOPSGetProvidingPowerSourceType(blob: *const c_void) -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(alloc: *const c_void, s: *const c_char, encoding: u32) -> *const c_void;
    fn CFStringCompare(a: *const c_void, b: *const c_void, options: usize) -> isize;
    fn CFRelease(cf: *const c_void);
}

const UTF8: u32 = 0x0800_0100;
const LEVEL_ON: u32 = 255;
const USER_ACTIVE_LOCAL: u32 = 0;
/// As `super-caffeinate`: user activity said again before idle lock's shortest wait.
const ACTIVITY_EVERY: Duration = Duration::from_secs(240);
const NAME: &std::ffi::CStr = c"ottospace: stay awake";

/// A CFString made here, released on drop.
struct CfString(*const c_void);

impl CfString {
    fn new(s: &std::ffi::CStr) -> Self {
        // SAFETY: a NUL-terminated UTF-8 string; the result is ours to release.
        CfString(unsafe { CFStringCreateWithCString(std::ptr::null(), s.as_ptr(), UTF8) })
    }
}

impl Drop for CfString {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: created by `CFStringCreateWithCString` above.
            unsafe { CFRelease(self.0) }
        }
    }
}

/// One assertion of `kind`, released on drop.
struct Assertion(u32);

impl Assertion {
    fn new(kind: &std::ffi::CStr) -> Option<Self> {
        let (kind, name) = (CfString::new(kind), CfString::new(NAME));
        let mut id = 0;
        // SAFETY: valid CFStrings; `id` is written on success.
        let ok = unsafe { IOPMAssertionCreateWithName(kind.0, LEVEL_ON, name.0, &mut id) } == 0;
        ok.then_some(Assertion(id))
    }
}

impl Drop for Assertion {
    fn drop(&mut self) {
        // SAFETY: an id `IOPMAssertionCreateWithName` gave.
        unsafe { IOPMAssertionRelease(self.0) };
    }
}

/// The hold the shell keeps: replaced as a whole on each change, released on drop.
#[derive(Default)]
pub struct Keeper {
    _assertions: Vec<Assertion>,
    /// Unlocked: the thread that says the user is active; it ends when this drops.
    _activity: Option<Sender<()>>,
}

impl Keeper {
    /// e.g. `Hold::Unlocked`: no idle sleep, display on, user activity every 4 minutes.
    pub fn hold(hold: Hold) -> Self {
        let kinds: &[&std::ffi::CStr] = match hold {
            Hold::None => &[],
            Hold::System => &[c"PreventUserIdleSystemSleep"],
            Hold::Unlocked => &[c"PreventUserIdleSystemSleep", c"PreventUserIdleDisplaySleep"],
        };
        let assertions = kinds.iter().filter_map(|kind| Assertion::new(kind)).collect();
        let activity = (hold == Hold::Unlocked).then(activity);
        Keeper { _assertions: assertions, _activity: activity }
    }
}

/// Says the user is active now and every `ACTIVITY_EVERY` (`caffeinate -u`), until the sender drops.
fn activity() -> Sender<()> {
    let (stop, stopped) = channel::<()>();
    std::thread::spawn(move || {
        let name = CfString::new(NAME);
        let mut id = 0;
        loop {
            // SAFETY: a valid CFString; `id` names the same assertion on each call.
            unsafe { IOPMAssertionDeclareUserActivity(name.0, USER_ACTIVE_LOCAL, &mut id) };
            if stopped.recv_timeout(ACTIVITY_EVERY) != Err(RecvTimeoutError::Timeout) {
                break;
            }
        }
        if id != 0 {
            // SAFETY: an id `IOPMAssertionDeclareUserActivity` gave.
            unsafe { IOPMAssertionRelease(id) };
        }
    });
    stop
}

/// What powers the Mac now: a battery, else the adapter (a Mac with none too).
pub fn source() -> Power {
    // SAFETY: the blob is ours to release; the type string is borrowed from it.
    unsafe {
        let blob = IOPSCopyPowerSourcesInfo();
        if blob.is_null() {
            return Power::Adapter;
        }
        let kind = IOPSGetProvidingPowerSourceType(blob);
        let battery = CfString::new(c"Battery Power");
        let on_battery = !kind.is_null() && CFStringCompare(kind, battery.0, 0) == 0;
        CFRelease(blob);
        if on_battery { Power::Battery } else { Power::Adapter }
    }
}
