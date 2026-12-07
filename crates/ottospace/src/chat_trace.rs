//! Measurement only (perf branch, `docs/ai/web-conversation-perf.md`): with `OTTOSPACE_CHAT_TRACE`
//! naming a file, each stage of the conversation page's paths is appended to it, one JSON line,
//! `us` microseconds since the epoch: the page's `performance.timeOrigin + now()` is on that clock.

use std::io::Write;
use std::sync::{Mutex, OnceLock};

fn file() -> &'static Option<Mutex<std::fs::File>> {
    static FILE: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    FILE.get_or_init(|| {
        let path = std::env::var_os("OTTOSPACE_CHAT_TRACE")?;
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

/// `ev` now, with `fields` (an object).
pub(crate) fn mark(ev: &str, fields: serde_json::Value) {
    mark_at(ev, now_us(), fields)
}

pub(crate) fn mark_at(ev: &str, us: f64, fields: serde_json::Value) {
    let Some(file) = file() else { return };
    let mut line = serde_json::json!({ "us": us, "ev": ev });
    if let (Some(line), serde_json::Value::Object(fields)) = (line.as_object_mut(), fields) {
        line.extend(fields);
    }
    if let Ok(mut file) = file.lock() {
        let _ = writeln!(file, "{line}");
    }
}

/// A line the page traced (`ottospace-trace:<json>`), with when the app heard it.
pub(crate) fn page(json: &str) {
    let Ok(serde_json::Value::Object(mut fields)) = serde_json::from_str::<serde_json::Value>(json) else { return };
    let ev = fields.remove("ev").and_then(|ev| ev.as_str().map(str::to_string)).unwrap_or_default();
    let us = fields.remove("us").and_then(|us| us.as_f64()).unwrap_or_default();
    fields.insert("heard".into(), now_us().into());
    mark_at(&ev, us, serde_json::Value::Object(fields));
}
