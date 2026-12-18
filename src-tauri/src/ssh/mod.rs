//! SSH transport: sessions, exec channels, SFTP and the handshake.
//!
//! Split by concern during the modularisation pass. The re-exports below keep
//! every existing `crate::ssh::xxx` path working, so the domain modules
//! (`monitor`, `docker`, `nginx`, `systemd`, `journal`, `dirsize`,
//! `capability_probe`, `deployment_collector`) and `commands/*` are untouched.
//!
//! Guarantees that hold across all submodules:
//!
//! * **No PTY for non-interactive work.** Monitoring runs each command on its
//!   own short-lived exec channel, so output can never mix with what a user is
//!   typing. Exec, PTY and SFTP channels coexist on one connection.
//! * **Every command is bounded** by [`DEFAULT_COMMAND_TIMEOUT`] and cancelled
//!   the moment the session disconnects (see [`session::timed`]).
//! * **The registry lock is never held across `await`.**
//! * **Host keys are never accepted silently.** A challenge names the hop that
//!   presented the key — with ProxyJump that is the jump host.
//! * **Destructive SFTP operations never canonicalize first** (see
//!   [`sftp`] for why that would follow a symlink and delete its target).

mod decoder;
mod handshake;
mod host_key;
mod manager;
mod model;
mod paths;
mod session;
mod sftp;
/// 右栏手动终端：在现有连接上开独立 PTY 通道。
pub(crate) mod shell;
pub mod utf8_stream;

pub use decoder::{OutputDecoder, SessionEncoding};
pub use host_key::{evaluate_host_key, HostKeyVerdict};
pub use manager::SshSessionManager;
// 命令的实时输出分片（Agent 面板边跑边显示用）。
pub(crate) use session::{ExecChunk, MONITOR_CHANNELS};
// 数据库模块的 SSH 隧道要复用同一条握手路径（含 ProxyJump 与主机指纹校验），
// 而不是另写一套 `russh` 客户端。只暴露给 crate 内部。
pub(crate) use handshake::{connect_hop, HopConnection, HopResult};
pub use model::{
    parse_ssh_target, ConnectOutcome, ConnectTarget, CredentialSecrets, Endpoint, ExecOutput,
    HostKeyInfo, RemoteBinaryContent, RemoteFileContent, RemoteFileEntry, RemoteFileVersion,
    SaveFileOutcome, DEFAULT_COMMAND_TIMEOUT, DEFAULT_KEEPALIVE_SECS, KIND_DIRECTORY, KIND_FILE,
    KIND_OTHER, KIND_SYMLINK, SFTP_SUBSYSTEM,
};
pub use paths::{
    base_name, format_size_human, natural_cmp, parent_of, posix_join, posix_normalize,
};
pub(crate) use sftp::{sftp_error, UploadOutcome};
pub use utf8_stream::Utf8StreamDecoder;

#[cfg(test)]
mod tests;
