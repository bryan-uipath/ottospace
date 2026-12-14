//! Remote devices' dev transport (`docs/ai/remote-devices/plan.md`, "Dev transport"): plain
//! HTTP/1.1 and a WebSocket on the addresses the shell gives, the token in each path. The shell
//! answers every read and write from the model (`server::Call`); this crate parses, routes,
//! counts changes and pushes them.

pub mod client;
pub mod feed;
pub mod http;
pub mod route;
pub mod server;
pub mod wav;
pub mod ws;

/// What `GET /v1/<token>/machine` says it speaks. Changes only by adding.
pub const PROTOCOL: &str = "dev-1";
