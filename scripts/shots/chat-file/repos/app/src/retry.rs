/// Waits twice as long after each try, up to a minute.
pub fn backoff(tries: u32) -> u64 {
    (1 << tries.min(6)).min(60)
}
