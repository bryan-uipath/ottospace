//! The calling thread's scheduling class. A thread spawned from the main thread starts at the
//! default class, not the main thread's: one on the key-to-screen path raises itself.

unsafe extern "C" {
    fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
}

/// `QOS_CLASS_USER_INTERACTIVE` (`<sys/qos.h>`): the main thread's class.
const USER_INTERACTIVE: u32 = 0x21;

/// Runs the calling thread as the main thread runs: ahead of default work (a build) when the CPU
/// is contended. False if refused.
pub fn interactive() -> bool {
    unsafe { pthread_set_qos_class_self_np(USER_INTERACTIVE, 0) == 0 }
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
            let raised = super::interactive();
            (before, raised, unsafe { qos_class_self() })
        })
        .join()
        .unwrap_or_default();
        assert_ne!(before, super::USER_INTERACTIVE);
        assert!(raised);
        assert_eq!(after, super::USER_INTERACTIVE);
    }
}
