//! Stay awake's power assertions and the power source (`docs/ai/awake.md`). macOS drops an
//! assertion when its process ends: none outlives ottospace.

use std::ffi::c_void;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use objc2_core_foundation::CFString;
use ottospace_core::awake::{Hold, Power};

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(kind: &CFString, level: u32, name: &CFString, id: *mut u32) -> i32;
    fn IOPMAssertionDeclareUserActivity(name: &CFString, kind: u32, id: *mut u32) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
    fn IOPSCopyPowerSourcesInfo() -> *const c_void;
    fn IOPSGetProvidingPowerSourceType(blob: *const c_void) -> *const CFString;
    fn IOPSCopyPowerSourcesList(blob: *const c_void) -> *const c_void;
    fn IOPSGetPowerSourceDescription(blob: *const c_void, source: *const c_void) -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, at: isize) -> *const c_void;
    fn CFDictionaryGetValue(dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFNumberGetValue(number: *const c_void, kind: i32, out: *mut c_void) -> bool;
}

const LEVEL_ON: u32 = 255;
const USER_ACTIVE_LOCAL: u32 = 0;
/// As `super-caffeinate`: user activity said again before idle lock's shortest wait.
const ACTIVITY_EVERY: Duration = Duration::from_secs(240);
const NAME: &str = "ottospace: stay awake";

/// One assertion of `kind`, released on drop.
struct Assertion(u32);

impl Assertion {
    fn new(kind: &'static str) -> Option<Self> {
        let mut id = 0;
        // SAFETY: valid CFStrings; `id` is written on success.
        let ok = unsafe {
            IOPMAssertionCreateWithName(
                &CFString::from_static_str(kind),
                LEVEL_ON,
                &CFString::from_static_str(NAME),
                &mut id,
            )
        } == 0;
        ok.then(|| Assertion(id))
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
    /// The hold made: none if an assertion was refused, so the shell asks again.
    held: Hold,
    _assertions: Vec<Assertion>,
    /// Unlocked: the thread that says the user is active; it ends when this drops.
    _activity: Option<Sender<()>>,
}

impl Keeper {
    /// e.g. `Hold::Unlocked`: no idle sleep, display on, user activity now and every 4 minutes.
    pub fn hold(hold: Hold) -> Self {
        let kinds: &[&'static str] = match hold {
            Hold::None => &[],
            Hold::System => &["PreventUserIdleSystemSleep"],
            Hold::Unlocked => &["PreventUserIdleSystemSleep", "PreventUserIdleDisplaySleep"],
        };
        let assertions: Option<Vec<Assertion>> = kinds.iter().map(|kind| Assertion::new(kind)).collect();
        let Some(assertions) = assertions else { return Keeper::default() };
        let activity = (hold == Hold::Unlocked).then(activity);
        Keeper { held: hold, _assertions: assertions, _activity: activity }
    }

    pub fn held(&self) -> Hold {
        self.held
    }
}

/// Says the user is active now (`caffeinate -u`), then each `ACTIVITY_EVERY` until the sender drops.
fn activity() -> Sender<()> {
    let name = CFString::from_static_str(NAME);
    let mut id = 0;
    // SAFETY: a valid CFString; `id` names the same assertion on each call.
    unsafe { IOPMAssertionDeclareUserActivity(&name, USER_ACTIVE_LOCAL, &mut id) };
    let (stop, stopped) = channel::<()>();
    std::thread::spawn(move || {
        let name = CFString::from_static_str(NAME);
        while stopped.recv_timeout(ACTIVITY_EVERY) == Err(RecvTimeoutError::Timeout) {
            // SAFETY: as above.
            unsafe { IOPMAssertionDeclareUserActivity(&name, USER_ACTIVE_LOCAL, &mut id) };
        }
        if id != 0 {
            // SAFETY: an id `IOPMAssertionDeclareUserActivity` gave.
            unsafe { IOPMAssertionRelease(id) };
        }
    });
    stop
}

/// What powers the Mac now: the adapter only when macOS says so; a battery, a UPS or no answer
/// is a battery, so Auto never holds on one.
pub fn source() -> Power {
    // SAFETY: the blob is ours to release; the type string is borrowed from it, compared first.
    unsafe {
        let blob = IOPSCopyPowerSourcesInfo();
        if blob.is_null() {
            return Power::Battery;
        }
        let kind = IOPSGetProvidingPowerSourceType(blob);
        let adapter = kind.as_ref().is_some_and(|kind| *kind == *CFString::from_static_str("AC Power"));
        CFRelease(blob);
        if adapter { Power::Adapter } else { Power::Battery }
    }
}

/// The internal battery's charge in percent (a UPS's is not); None with no battery (a desktop Mac)
/// or no answer.
pub fn battery() -> Option<u8> {
    // `kCFNumberSInt64Type`; the keys are `kIOPSCurrentCapacityKey`, `kIOPSMaxCapacityKey`.
    const SINT64: i32 = 4;
    let (current, max) = (CFString::from_static_str("Current Capacity"), CFString::from_static_str("Max Capacity"));
    // `kIOPSTypeKey`, `kIOPSInternalBatteryType`.
    let (kind, internal) = (CFString::from_static_str("Type"), CFString::from_static_str("InternalBattery"));
    // SAFETY: the blob and list are ours to release; descriptions and numbers are borrowed from them.
    unsafe {
        let blob = IOPSCopyPowerSourcesInfo();
        if blob.is_null() {
            return None;
        }
        let list = IOPSCopyPowerSourcesList(blob);
        let number = |dict: *const c_void, key: &CFString| {
            let value = CFDictionaryGetValue(dict, (key as *const CFString).cast());
            let mut out = 0i64;
            (!value.is_null() && CFNumberGetValue(value, SINT64, (&raw mut out).cast())).then_some(out)
        };
        let mut charge = None;
        let count = if list.is_null() { 0 } else { CFArrayGetCount(list) };
        for at in 0..count {
            let dict = IOPSGetPowerSourceDescription(blob, CFArrayGetValueAtIndex(list, at));
            let typed = !dict.is_null() && {
                let value = CFDictionaryGetValue(dict, (&*kind as *const CFString).cast()) as *const CFString;
                value.as_ref().is_some_and(|value| *value == *internal)
            };
            if !typed {
                continue;
            }
            if let (Some(now), Some(full)) = (number(dict, &current), number(dict, &max))
                && full > 0
            {
                charge = Some((now * 100 / full).clamp(0, 100) as u8);
                break;
            }
        }
        if !list.is_null() {
            CFRelease(list);
        }
        CFRelease(blob);
        charge
    }
}
