//! The one way this process calls the Keychain, so `<home>/log` says each call: which item, why, and
//! how long it took (seconds: macOS asked the user). Never the secret.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use serde_json::json;

/// `errSecItemNotFound`.
pub(crate) const NOT_FOUND: i32 = -25300;

/// Runs `call` (`op`: `read` or `write`) on `item` and logs it. It blocks while macOS's prompt is up:
/// off the main thread only. `Err`: the `OSStatus`. A test run's stand-in is logged as the call it is for.
pub(crate) fn call<T>(
    op: &'static str,
    item: &'static str,
    why: &'static str,
    call: impl FnOnce() -> Result<T, i32>,
) -> Result<T, i32> {
    // This run's calls of each item: a count that climbs is one asked for too often.
    static CALLS: Mutex<BTreeMap<&str, u64>> = Mutex::new(BTreeMap::new());
    let started = Instant::now();
    let got = call();
    let ms = started.elapsed().as_millis() as u64;
    let n = {
        let mut calls = CALLS.lock().unwrap_or_else(PoisonError::into_inner);
        let n = calls.entry(item).or_default();
        *n += 1;
        *n
    };
    let code = got.as_ref().err();
    crate::event_log::event(
        "keychain",
        json!({ "op": op, "item": item, "why": why, "ok": code.is_none(), "code": code, "ms": ms, "n": n }),
    );
    got
}
