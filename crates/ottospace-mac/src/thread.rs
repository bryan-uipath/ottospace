//! The calling thread's scheduling class. A thread spawned from the main thread starts at the
//! default class, not the main thread's: one on the key-to-screen path raises itself.

unsafe extern "C" {
    fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
    static _dispatch_main_q: std::ffi::c_void;
    fn dispatch_async_f(queue: *const std::ffi::c_void, context: *mut std::ffi::c_void, work: extern "C" fn(*mut std::ffi::c_void));
}

/// Runs `work` on the main thread once its run loop drains the main queue: from any thread.
/// A main thread that is busy runs it late, which is how a watchdog sees it busy.
pub fn on_main(work: fn()) {
    extern "C" fn call(context: *mut std::ffi::c_void) {
        let work: fn() = unsafe { std::mem::transmute(context) };
        work();
    }
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, work as *mut std::ffi::c_void, call) }
}

/// `QOS_CLASS_USER_INITIATED` (`<sys/qos.h>`): above default, below the main thread's.
const USER_INITIATED: u32 = 0x19;

/// Runs the calling thread ahead of default work (a build) when the CPU is contended, still behind
/// the main thread: many such threads busy never starve the UI. False if refused.
pub fn user_initiated() -> bool {
    unsafe { pthread_set_qos_class_self_np(USER_INITIATED, 0) == 0 }
}

#[cfg(test)]
mod tests {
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
