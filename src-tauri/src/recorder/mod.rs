//! Records, shows, and operates the app window on request from `bid-hero-mcp`.
//!
//! `server` accepts requests on a local socket, `session` plays the script and captures it,
//! `capture` takes the snapshots, and `clip` encodes them. `agent` answers single UI actions.
//! Off unless the user enables it.

mod agent;
mod capture;
mod clip;
mod server;
mod session;

pub use server::apply_setting;
