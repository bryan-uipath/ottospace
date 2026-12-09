//! Measurement (`scripts/chat-latency`, `docs/ai/web-conversation-perf.md`): with
//! `OTTOSPACE_CHAT_TRACE` naming a file, each stage of the conversation page's paths is appended to
//! it, one JSON line, `us` microseconds since the epoch: the page's `performance.timeOrigin +
//! now()` is on that clock. Off (no file), each mark costs one check.

use std::io::Write;
use std::sync::{Mutex, OnceLock};

use serde_json::Value;

fn file() -> &'static Option<Mutex<std::fs::File>> {
    static FILE: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    FILE.get_or_init(|| {
        let path = std::env::var_os("OTTOSPACE_CHAT_TRACE")?;
        let mut path = std::path::PathBuf::from(path);
        path.as_mut_os_string().push(format!(".{}", std::process::id()));
        let file = std::fs::OpenOptions::new().create(true).append(true).open(path).ok()?;
        Some(Mutex::new(file))
    })
}

pub(crate) fn on() -> bool {
    file().is_some()
}

pub(crate) fn now_us() -> f64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    since.as_nanos() as f64 / 1000.
}

/// `ev` now, with the fields `fields` makes (an object), made only while tracing.
pub(crate) fn mark(ev: &str, fields: impl FnOnce() -> Value) {
    if on() {
        write(ev, now_us(), fields())
    }
}

fn write(ev: &str, us: f64, fields: Value) {
    let Some(file) = file() else { return };
    let mut line = serde_json::json!({ "us": us, "ev": ev });
    if let (Some(line), Value::Object(fields)) = (line.as_object_mut(), fields) {
        line.extend(fields);
    }
    if let Ok(mut file) = file.lock() {
        let _ = writeln!(file, "{line}");
    }
}

/// A line the page traced (`ottospace-trace:<json>`), with when the app heard it.
// Heard by Chromium's side alone (`--features web`).
#[cfg_attr(not(feature = "web"), allow(dead_code))]
pub(crate) fn page(json: &str) {
    let Ok(Value::Object(mut fields)) = serde_json::from_str::<Value>(json) else { return };
    let ev = fields.remove("ev").and_then(|ev| ev.as_str().map(str::to_string)).unwrap_or_default();
    let us = fields.remove("us").and_then(|us| us.as_f64()).unwrap_or_default();
    fields.insert("heard".into(), now_us().into());
    write(&ev, us, Value::Object(fields));
}
