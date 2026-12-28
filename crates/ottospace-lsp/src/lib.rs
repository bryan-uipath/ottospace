//! Speaks to language servers over their stdin and stdout: starts one, keeps its copy of the open
//! files the same as ours, asks, stops it. Design: `docs/ai/language-support/plan.md`.
//!
//! `client::Client` is the protocol, pure; `server::Server` runs the process. When to start or stop
//! one, and what is too late, is the caller's to say. What a server writes is untrusted: its words are
//! `Untrusted`, an answer is plain JSON, never to be logged.

pub mod client;
pub mod frame;
pub mod known;
pub mod position;
pub mod server;
