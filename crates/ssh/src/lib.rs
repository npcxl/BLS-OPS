//! SSH transport for Rust-OPS: sessions, exec channels, SFTP and host-key
//! verification.
//!
//! The registry lock is never held across network I/O, non-interactive
//! commands run on short-lived exec channels, and host keys are never accepted
//! silently (a challenge names the hop that presented the key).

mod decoder;
mod edit;
mod handshake;
mod host_key;
mod log_source;
mod logs;
mod manager;
mod shell;
pub use shell::ShellInput;
mod model;
mod session;
mod sftp;
mod transfer;
pub mod utf8_stream;

pub use decoder::{OutputDecoder, SessionEncoding};
pub use edit::{EditResult, MAX_EDIT_BYTES};
pub use host_key::{evaluate_host_key, HostKeyVerdict};
pub use log_source::LogSource;
pub use logs::{LogConnection, LogFrame, LogInventory};
pub use manager::SshSessionManager;
pub use model::{
    parse_ssh_target, ConnectOutcome, ConnectTarget, CredentialSecrets, Endpoint, ExecOutput,
    HostKeyInfo, RemoteFileContent, RemoteFileEntry, RemoteFileVersion, SaveFileOutcome,
    DEFAULT_COMMAND_TIMEOUT, DEFAULT_KEEPALIVE_SECS, KIND_DIRECTORY, KIND_FILE, KIND_OTHER,
    KIND_SYMLINK, SFTP_SUBSYSTEM,
};
pub use session::ExecChunk;
pub use transfer::{TransferFolder, TransferProgress};
pub use utf8_stream::Utf8StreamDecoder;

#[cfg(test)]
mod tests;
