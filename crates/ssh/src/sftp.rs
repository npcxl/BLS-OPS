//! SFTP file access over the live SSH connection.
//!
//! Paths are remote POSIX strings. The editor uses the connection from
//! the original listing and a content fingerprint for conflict detection.

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use anyhow::{anyhow, Result};
use russh_sftp::protocol::FileType;
use tokio::io::AsyncReadExt as _;

use super::manager::SshSessionManager;
use super::model::{
    RemoteFileContent, RemoteFileEntry, RemoteFileVersion, SaveFileOutcome, KIND_DIRECTORY,
    KIND_FILE, KIND_OTHER, KIND_SYMLINK,
};

pub(crate) fn sftp_error(path: &str, error: russh_sftp::client::error::Error) -> anyhow::Error {
    use russh_sftp::client::error::Error as SftpError;
    let at = if path.is_empty() {
        String::new()
    } else {
        format!("：{path}")
    };
    match &error {
        SftpError::Status(status) => match status.status_code {
            russh_sftp::protocol::StatusCode::NoSuchFile => {
                anyhow!("路径不存在或已被删除{at}")
            }
            russh_sftp::protocol::StatusCode::PermissionDenied => {
                anyhow!("权限不足，无法访问{at}")
            }
            russh_sftp::protocol::StatusCode::OpUnsupported => {
                anyhow!("服务器不支持该操作{at}")
            }
            _ => anyhow!("SFTP 错误{at}：{}", status.error_message),
        },
        _ => anyhow!("SFTP 错误{at}：{error}"),
    }
}

fn sftp_kind(file_type: FileType) -> &'static str {
    match file_type {
        FileType::Dir => KIND_DIRECTORY,
        FileType::File => KIND_FILE,
        FileType::Symlink => KIND_SYMLINK,
        FileType::Other => KIND_OTHER,
    }
}

pub(crate) fn build_entry(
    path: &str,
    name: &str,
    meta: &russh_sftp::client::fs::Metadata,
) -> RemoteFileEntry {
    RemoteFileEntry {
        name: name.to_owned(),
        path: path.to_owned(),
        kind: sftp_kind(meta.file_type()).to_owned(),
        size: meta.len(),
        modified_at: meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64),
        permissions: Some(meta.permissions().to_string()),
        hidden: name.starts_with('.'),
    }
}

fn parse_path(parent: &str, name: &str) -> String {
    if parent == "/" {
        format!("/{name}")
    } else {
        format!("{parent}/{name}")
    }
}

fn location(path: &str, kind: FileType) -> Result<(&str, Option<&str>)> {
    match kind {
        FileType::Dir => Ok((path, None)),
        FileType::File => {
            let (dir, name) = path
                .rsplit_once('/')
                .filter(|(_, name)| !name.is_empty())
                .ok_or_else(|| anyhow!("无效路径 / Invalid path"))?;
            Ok((if dir.is_empty() { "/" } else { dir }, Some(name)))
        }
        _ => Err(anyhow!(
            "只能定位普通文件或目录 / Only files and directories can be located"
        )),
    }
}

impl crate::TransferFolder {
    /// Search reads never follow a child symlink, and remain on the listing connection.
    pub async fn read_search_file(&self, name: &str, max_len: u64) -> Result<RemoteFileContent> {
        let client = self.client().await?;
        read_snapshot(&client, self.child_path(name)?, max_len).await
    }
}

impl SshSessionManager {
    /// Opens SFTP and resolves the login home directory.
    pub async fn sftp_open(&self, session_id: &str) -> Result<String> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let home = sftp
            .canonicalize(".")
            .await
            .map_err(|error| sftp_error(".", error))?;
        let mut cwd = session.cwd.lock().await;
        if cwd.is_none() {
            *cwd = Some(home.clone());
        }
        Ok(home)
    }

    /// Lists a directory over SFTP, returning canonical path and sorted entries
    /// (directories first, then name).
    pub async fn sftp_list_dir(
        &self,
        session_id: &str,
        path: Option<String>,
    ) -> Result<(String, Vec<RemoteFileEntry>)> {
        let (folder, entries) = self.browse_folder(session_id, path).await?;
        Ok((folder.path().to_owned(), entries))
    }

    /// Returns the directory together with the exact connection that listed it.
    pub async fn browse_folder(
        &self,
        session_id: &str,
        path: Option<String>,
    ) -> Result<(crate::TransferFolder, Vec<RemoteFileEntry>)> {
        self.browse_location(session_id, path, false)
            .await
            .map(|(dir, entries, _)| (dir, entries))
    }

    /// Resolve a clicked path and list on the same live session. Never read file contents.
    pub async fn locate_path(
        &self,
        session_id: &str,
        path: String,
    ) -> Result<(crate::TransferFolder, Vec<RemoteFileEntry>, Option<usize>)> {
        self.browse_location(session_id, Some(path), true).await
    }

    async fn browse_location(
        &self,
        session_id: &str,
        path: Option<String>,
        locate: bool,
    ) -> Result<(crate::TransferFolder, Vec<RemoteFileEntry>, Option<usize>)> {
        let session = self.get(session_id).await?;
        let sftp = Arc::clone(&session.sftp_client().await?);
        let requested = match path.as_deref().filter(|value| !value.is_empty()) {
            Some(value) => value.to_owned(),
            None => session
                .cwd
                .lock()
                .await
                .clone()
                .unwrap_or_else(|| ".".to_owned()),
        };
        let (directory, selected) = if locate {
            let meta = sftp
                .symlink_metadata(&requested)
                .await
                .map_err(|e| sftp_error(&requested, e))?;
            location(&requested, meta.file_type())?
        } else {
            (requested.as_str(), None)
        };
        let canonical = sftp
            .canonicalize(directory)
            .await
            .map_err(|error| sftp_error(&requested, error))?;
        let mut entries = Vec::new();
        for entry in sftp
            .read_dir(&canonical)
            .await
            .map_err(|error| sftp_error(&canonical, error))?
        {
            let name = entry.file_name();
            if matches!(name.as_str(), "" | "." | "..") || name.contains(['/', '\0']) {
                continue;
            }
            let entry_path = parse_path(&canonical, &name);
            let meta = entry.metadata();
            entries.push(build_entry(&entry_path, &name, &meta));
        }
        entries.sort_by(|left, right| {
            (right.kind == KIND_DIRECTORY)
                .cmp(&(left.kind == KIND_DIRECTORY))
                .then_with(|| left.name.cmp(&right.name))
        });
        let index = selected
            .map(|name| {
                entries
                    .iter()
                    .position(|entry| entry.name == name && entry.kind == KIND_FILE)
                    .ok_or_else(|| anyhow!("文件已变化，请重新定位 / File changed, try again"))
            })
            .transpose()?;
        Ok((
            crate::TransferFolder::new(&session, canonical),
            entries,
            index,
        ))
    }

    /// Resolve a candidate without reading file contents or listing its parent.
    pub async fn describe_path(&self, session_id: &str, path: &str) -> Result<RemoteFileEntry> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let canonical = sftp
            .canonicalize(path)
            .await
            .map_err(|e| sftp_error(path, e))?;
        let meta = sftp
            .symlink_metadata(&canonical)
            .await
            .map_err(|e| sftp_error(path, e))?;
        Ok(build_entry(
            &canonical,
            canonical.rsplit('/').next().unwrap_or(""),
            &meta,
        ))
    }

    /// Reads a remote text file up to `max_len` bytes. Binary or oversized
    /// content is reported explicitly instead of being truncated silently.
    pub async fn sftp_read_file(
        &self,
        session_id: &str,
        path: &str,
        max_len: u64,
    ) -> Result<RemoteFileContent> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let canonical = sftp
            .canonicalize(path)
            .await
            .map_err(|error| sftp_error(path, error))?;
        read_snapshot(&sftp, canonical, max_len).await
    }

    /// Compatibility entry point. Interactive callers use save_edit with the
    /// fingerprint from the original preview.
    pub async fn sftp_write_text(
        &self,
        session_id: &str,
        path: &str,
        content: &str,
    ) -> Result<SaveFileOutcome> {
        let session = self.get(session_id).await?;
        let (parent, name) = path
            .rsplit_once('/')
            .ok_or_else(|| anyhow!("需要绝对文件路径"))?;
        let folder = crate::TransferFolder::new(
            &session,
            if parent.is_empty() {
                "/".into()
            } else {
                parent.into()
            },
        );
        let before = folder.read_edit(name).await?;
        match folder
            .save_edit(name, &before.version, content, || Ok(()))
            .await?
        {
            crate::EditResult::Saved { file, .. } => Ok(SaveFileOutcome::Saved {
                version: file.version,
            }),
            crate::EditResult::Conflict(file) => Ok(SaveFileOutcome::Conflict {
                current: Some(file.version),
            }),
        }
    }
}

pub(crate) async fn read_snapshot(
    sftp: &russh_sftp::client::SftpSession,
    canonical: String,
    max_len: u64,
) -> Result<RemoteFileContent> {
    let meta = sftp
        .symlink_metadata(&canonical)
        .await
        .map_err(|error| sftp_error(&canonical, error))?;
    if meta.file_type() != FileType::File {
        return Err(anyhow!("只能读取普通文件"));
    }
    let size = meta.len();
    if size > max_len {
        return Err(anyhow!(
            "文件过大（{} 字节），超出读取上限 {} 字节",
            size,
            max_len
        ));
    }
    let mut file = sftp
        .open(&canonical)
        .await
        .map_err(|error| sftp_error(&canonical, error))?;
    let mut bytes = Vec::with_capacity(size as usize);
    let mut limited = (&mut file).take(max_len + 1);
    limited
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| anyhow!("读取文件失败：{error}"))?;
    if bytes.len() as u64 > max_len {
        return Err(anyhow!("文件在读取期间变大，超过读取上限"));
    }
    let binary = bytes.contains(&0) || std::str::from_utf8(&bytes).is_err();
    let version = RemoteFileVersion {
        size: bytes.len() as u64,
        modified_at: meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64),
        sha256: crate::edit::fingerprint(&bytes),
    };
    let content = if binary {
        None
    } else {
        Some(String::from_utf8(bytes).unwrap_or_default())
    };
    Ok(RemoteFileContent {
        path: canonical,
        size: version.size,
        binary,
        content,
        version,
    })
}

#[cfg(test)]
mod locate_path_tests {
    use super::*;
    #[test]
    fn locate_path_uses_observed_file_type_not_extension() {
        assert_eq!(
            location("/etc/cron.d", FileType::Dir).unwrap(),
            ("/etc/cron.d", None)
        );
        assert_eq!(
            location("/etc/hosts", FileType::File).unwrap(),
            ("/etc", Some("hosts"))
        );
        assert_eq!(
            location("/file", FileType::File).unwrap(),
            ("/", Some("file"))
        );
        assert!(location("/link", FileType::Symlink).is_err());
    }
}
