//! SQLite persistence for the native Airlock application.
//!
//! Every operation opens its own connection to the database file, enables
//! foreign keys and waits up to a few seconds on locks. That keeps the UI
//! thread and background tasks independent without a shared connection mutex.

pub mod chat;
pub mod library;
pub mod providers;
pub mod servers;
pub mod store;
pub mod workspaces;

pub use chat::{ChatMessageRecord, ChatSessionRecord, WorkspaceRecord};
pub use providers::AiProviderRecord;
pub use servers::{HostKeyRecord, ServerRecord};
pub use store::{Store, SCHEMA_VERSION};
