//! Shared, UI-agnostic foundations for Airlock.
//!
//! This crate contains the identifiers and event types exchanged between the
//! native UI and backend services, plus the configuration paths, secret
//! redaction and sanitized logging used by the application entry point.

pub mod error;
pub mod events;
pub mod file_diff;
pub mod ids;
pub mod logging;
pub mod network;
pub mod opskey;
pub mod paths;
pub mod redact;
pub mod secrets;
