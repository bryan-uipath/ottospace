//! The calling thread's scheduling class. A thread spawned from the main thread starts at the
//! default class, not the main thread's: one on the key-to-screen path raises itself.
//! And a thread's stack, read from another (`Watched`): what holds the main thread, while it does.

use std::ffi::{CStr, c_char, c_int, c_void};

unsafe extern "C" {
    fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
    fn CFRunLoopGetMain() -> *mut std::ffi::c_void;
    fn CFRunLoopPerformBlock(
        run_loop: *mut std::ffi::c_void,
        mode: *const std::ffi::c_void,
        block: &block2::Block<dyn Fn()>,
    );
    fn CFRunLoopWakeUp(run_loop: *mut std::ffi::c_void);
    static kCFRunLoopCommonModes: *const std::ffi::c_void;
}

/// Runs `work` on the main thread at its run loop's next turn, in any common mode: from any
/// thread. Not the main queue: a modal or a menu's tracking run from a main-queue item holds
/// that queue while the run loop still turns. A busy main thread runs it late.
pub fn on_main(work: fn()) {
    let block = block2::RcBlock::new(work);
    unsafe {
        let main = CFRunLoopGetMain();
        CFRunLoopPerformBlock(main, kCFRunLoopCommonModes, &block);
        CFRunLoopWakeUp(main);
    }
}

/// `QOS_CLASS_USER_INITIATED` (`<sys/qos.h>`): above default, below the main thread's.
const USER_INITIATED: u32 = 0x19;

/// Runs the calling thread ahead of default work (a build) when the CPU is contended, still behind
/// the main thread: many such threads busy never starve the UI. False if refused.
pub fn user_initiated() -> bool {
    unsafe { pthread_set_qos_class_self_np(USER_INITIATED, 0) == 0 }
}

/// The most frames read of a stack, innermost first.
const DEPTH: usize = 128;
/// `ARM_THREAD_STATE64` (`<mach/arm/thread_status.h>`) as 64-bit words: x0 to x28, fp, lr, sp, pc, flags.
const STATE64: c_int = 6;
const WORDS: usize = 34;
const FP: usize = 29;
const LR: usize = 30;
const SP: usize = 31;
const PC: usize = 32;
/// An address without a pointer signature's bits.
const ADDRESS: u64 = 0x0000_7fff_ffff_ffff;

#[repr(C)]
struct DlInfo {
    file: *const c_char,
    base: *const c_void,
    name: *const c_char,
    address: *const c_void,
}

unsafe extern "C" {
    fn pthread_self() -> *mut c_void;
    fn pthread_mach_thread_np(thread: *mut c_void) -> u32;
    fn pthread_get_stackaddr_np(thread: *mut c_void) -> *mut c_void;
    fn pthread_get_stacksize_np(thread: *mut c_void) -> usize;
    fn thread_suspend(thread: u32) -> c_int;
    fn thread_resume(thread: u32) -> c_int;
    fn thread_get_state(thread: u32, flavor: c_int, state: *mut u64, count: *mut u32) -> c_int;
    fn dladdr(address: *const c_void, info: *mut DlInfo) -> c_int;
}

/// A thread whose stack another may read. It must outlive its `Watched`: the main thread does.
#[derive(Clone, Copy)]
pub struct Watched {
    port: u32,
    /// Its stack's bounds: no read leaves them.
    low: u64,
    high: u64,
}

impl Watched {
    /// The calling thread.
    pub fn this() -> Self {
        unsafe {
            let this = pthread_self();
            let high = pthread_get_stackaddr_np(this) as u64;
            Watched { port: pthread_mach_thread_np(this), low: high - pthread_get_stacksize_np(this) as u64, high }
        }
    }

    /// Its stack's code addresses, innermost first, from another thread. It is suspended for
    /// microseconds, and nothing here may allocate or lock meanwhile: it may hold that lock.
    /// `held`, asked while it is suspended (so an atomic's read alone): false, nothing is read.
    /// Empty then, if refused, on the calling thread itself, or not on arm64.
    pub fn stack(&self, held: impl Fn() -> bool) -> Vec<u64> {
        let (mut frames, mut len) = ([0; DEPTH], 0);
        // Suspended by itself, it would never resume.
        let own = unsafe { pthread_mach_thread_np(pthread_self()) } == self.port;
        if cfg!(target_arch = "aarch64") && !own && unsafe { thread_suspend(self.port) } == 0 {
            len = if held() { unsafe { self.walk(&mut frames) } } else { 0 };
            unsafe { thread_resume(self.port) };
        }
        frames[..len].to_vec()
    }

    /// Follows the frame pointers (arm64 macOS code always keeps them). The thread is suspended.
    unsafe fn walk(&self, frames: &mut [u64; DEPTH]) -> usize {
        let (mut state, mut count) = ([0u64; WORDS], (WORDS * 2) as u32);
        if unsafe { thread_get_state(self.port, STATE64, state.as_mut_ptr(), &mut count) } != 0 {
            return 0;
        }
        // A leaf (`memcmp`) keeps no frame: its caller is only in `lr`, stale in any other function.
        // `pc` is the instruction itself, the rest the one after a call: `function_at` takes one off.
        (frames[0], frames[1]) = ((state[PC] & ADDRESS) + 1, state[LR] & ADDRESS);
        let low = self.low.max(state[SP] & ADDRESS);
        let (mut len, mut fp) = (2, state[FP] & ADDRESS);
        while len < DEPTH && fp >= low && fp + 16 <= self.high && fp % 8 == 0 {
            let frame = fp as *const u64;
            let (next, back) = unsafe { (frame.read() & ADDRESS, frame.add(1).read() & ADDRESS) };
            if back == 0 {
                break;
            }
            frames[len] = back;
            len += 1;
            if next <= fp {
                break;
            }
            fp = next;
        }
        len
    }
}

/// The function at `address` and its library, as `name (library)`; never a path. In a library
/// without its own names (Chromium's) it is the nearest exported one, as `sample` says it.
pub fn function_at(address: u64) -> String {
    let mut info =
        DlInfo { file: std::ptr::null(), base: std::ptr::null(), name: std::ptr::null(), address: std::ptr::null() };
    // A return address may be the next function's first: the call is before it.
    let at = address.saturating_sub(1);
    if unsafe { dladdr(at as *const c_void, &mut info) } == 0 {
        return "?".into();
    }
    let text = |at: *const c_char| (!at.is_null()).then(|| unsafe { CStr::from_ptr(at) }.to_string_lossy());
    let library = text(info.file).unwrap_or_default();
    let library = library.rsplit('/').next().unwrap_or_default();
    match text(info.name) {
        Some(name) => format!("{name} ({library})"),
        None => format!("? ({library})"),
    }
}

#[cfg(test)]
mod tests {
    use super::{Watched, function_at};

    #[inline(never)]
    fn held_here(until: &std::sync::mpsc::Receiver<()>) {
        let _ = std::hint::black_box(until.recv());
    }

    /// The stack of a held thread names the function that holds it; the thread then runs on.
    #[test]
    #[cfg(target_arch = "aarch64")]
    fn a_held_threads_stack_names_what_holds_it() {
        let (tell, told) = std::sync::mpsc::channel();
        let (release, until) = std::sync::mpsc::channel();
        let held = std::thread::spawn(move || {
            tell.send(Watched::this()).unwrap();
            held_here(&until);
        });
        let watched = told.recv().unwrap();
        let holds = || watched.stack(|| true).into_iter().map(function_at).any(|name| name.contains("held_here"));
        // It may not have got there yet.
        assert!((0..200).any(|_| holds() || {
            std::thread::sleep(std::time::Duration::from_millis(10));
            false
        }));
        assert!(watched.stack(|| false).is_empty());
        assert!(Watched::this().stack(|| true).is_empty(), "never its own");
        release.send(()).unwrap();
        held.join().unwrap();
    }

    unsafe extern "C" {
        fn qos_class_self() -> u32;
    }

    #[test]
    fn a_spawned_thread_starts_at_default_and_is_raised() {
        let (before, raised, after) = std::thread::spawn(|| {
            let before = unsafe { qos_class_self() };
            let raised = super::user_initiated();
            (before, raised, unsafe { qos_class_self() })
        })
        .join()
        .unwrap_or_default();
        assert_ne!(before, super::USER_INITIATED);
        assert!(raised);
        assert_eq!(after, super::USER_INITIATED);
    }
}
