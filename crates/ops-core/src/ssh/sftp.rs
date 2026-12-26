//! SFTP: remote file browsing and management over the live session.
//!
//! The subsystem runs on its own channel, so the file browser and the
//! interactive shell never block each other. Two rules run through this file:
//!
//! * **Paths are never canonicalized before a destructive operation.**
//!   `canonicalize` would resolve a symlink to its target, so removing
//!   `link → /var/www/project` would recurse into and delete the real
//!   directory. Everything destructive uses `symlink_metadata` and walks with
//!   lstat at every level.
//! * **Local paths are the one place `std::path::PathBuf` is correct** — they
//!   are on this machine.

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use anyhow::{anyhow, Result};
use base64::Engine as _;
use russh_sftp::client::{fs::DirEntry, SftpSession};
use russh_sftp::protocol::{FileAttributes, FileType, OpenFlags, StatusCode as SftpStatusCode};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt};

use super::manager::SshSessionManager;
use super::model::{
    RemoteBinaryContent, RemoteFileContent, RemoteFileEntry, RemoteFileVersion, SaveFileOutcome,
    KIND_DIRECTORY, KIND_FILE, KIND_OTHER, KIND_SYMLINK,
};
use super::paths::{base_name, format_size_human, parent_of, posix_join, posix_normalize};

/// Hard ceiling on a preview payload. The frontend asks for far less (a text
/// file, an image, a spreadsheet); this only stops a caller from hauling a
/// multi-GB file through the IPC layer by accident.
pub const MAX_PREVIEW_BYTES: u64 = 256 * 1024 * 1024;

/// Maps SFTP client errors onto user-facing messages.
///
/// 服务器把协议错误码的名字当错误说明返回（`No such file` /
/// `Permission denied`），原样透给用户等于没说 —— 用户既不知道哪条路径，
/// 也不知道该怎么办。这里按状态码翻成人话，并带上**出错的远程路径**
/// （`path`）：报错时第一个要回答的问题永远是"哪个路径"。
///
/// 确实没有具体路径的调用（如关闭会话）传空串，消息里就不带路径段。
pub(crate) fn sftp_error(path: &str, error: russh_sftp::client::error::Error) -> anyhow::Error {
    use russh_sftp::client::error::Error as SftpError;
    let at = if path.is_empty() {
        String::new()
    } else {
        format!("：{path}")
    };
    match &error {
        SftpError::Status(status) => match status.status_code {
            SftpStatusCode::NoSuchFile => anyhow!("路径不存在或已被删除{at}"),
            SftpStatusCode::PermissionDenied => anyhow!("权限不足，无法访问{at}"),
            SftpStatusCode::OpUnsupported => anyhow!("服务器不支持该操作{at}"),
            SftpStatusCode::NoConnection | SftpStatusCode::ConnectionLost => {
                anyhow!("SFTP 连接已断开{at}")
            }
            SftpStatusCode::Failure => {
                anyhow!("服务器拒绝了该操作{at}（{}）", status.error_message)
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

/// Builds an entry from a `read_dir` item, remembering whether the server
/// reported a size at all (some servers/servers behind proxies omit it).
fn remote_entry(parent: &str, entry: DirEntry) -> (RemoteFileEntry, bool) {
    let name = entry.file_name();
    let meta = entry.metadata();
    let size_missing = meta.size.is_none();
    (
        build_entry(&posix_join(parent, &name), &name, &meta),
        size_missing,
    )
}

/// 目录大小遍历专用的条目：只有遍历需要的三个字段。
///
/// 不复用 [`RemoteFileEntry`] 是有意的 —— 那会多算 permissions / modified /
/// hidden 等展示字段，还要为此做一次 `canonicalize`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkEntry {
    pub name: String,
    /// `KIND_DIRECTORY` / `KIND_FILE` / 其它（符号链接等，不跟随）。
    pub kind: String,
    /// 服务器未上报时为 `None`（普通文件会补查，目录不补）。
    pub size: Option<u64>,
}

/// Builds an entry for a single path (used by `sftp_stat`).
///
/// Paths are always absolute remote paths, so the name is the last segment.
pub(crate) fn build_entry(
    path: &str,
    name: &str,
    meta: &russh_sftp::client::fs::Metadata,
) -> RemoteFileEntry {
    RemoteFileEntry {
        name: name.to_string(),
        path: path.to_string(),
        kind: sftp_kind(meta.file_type()).to_string(),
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

/// Recursively removes a file, symlink or directory tree.
///
/// SECURITY: symlinks are unlinked, never followed — see the module note.
fn remove_recursive<'a>(
    sftp: &'a SftpSession,
    path: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        let meta = sftp
            .symlink_metadata(path)
            .await
            .map_err(|error| sftp_error(path, error))?;
        if meta.file_type() != FileType::Dir {
            sftp.remove_file(path)
                .await
                .map_err(|error| sftp_error(path, error))?;
            return Ok(());
        }
        for entry in sftp
            .read_dir(path)
            .await
            .map_err(|error| sftp_error(path, error))?
        {
            let child = posix_join(path, &entry.file_name());
            // Use lstat so a symlink inside the tree is unlinked, not followed.
            remove_recursive(sftp, &child).await?;
        }
        sftp.remove_dir(path)
            .await
            .map_err(|error| sftp_error(path, error))?;
        Ok(())
    })
}

fn copy_recursive<'a>(
    sftp: &'a SftpSession,
    from: &'a str,
    to: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        let meta = sftp
            .symlink_metadata(from)
            .await
            .map_err(|error| sftp_error(from, error))?;
        match meta.file_type() {
            FileType::Dir => {
                sftp.create_dir(to)
                    .await
                    .map_err(|error| sftp_error(to, error))?;
                for entry in sftp
                    .read_dir(from)
                    .await
                    .map_err(|error| sftp_error(from, error))?
                {
                    let child_from = posix_join(from, &entry.file_name());
                    let child_to = posix_join(to, &entry.file_name());
                    copy_recursive(sftp, &child_from, &child_to).await?;
                }
                Ok(())
            }
            FileType::Symlink => Err(anyhow!("暂不支持复制符号链接：{from}")),
            _ => {
                let mut source = sftp
                    .open(from)
                    .await
                    .map_err(|error| sftp_error(from, error))?;
                let mut target = sftp
                    .create(to)
                    .await
                    .map_err(|error| sftp_error(to, error))?;
                tokio::io::copy(&mut source, &mut target)
                    .await
                    .map_err(|error| anyhow!("复制 {from} 失败：{error}"))?;
                target
                    .shutdown()
                    .await
                    .map_err(|error| anyhow!("写入 {to} 失败：{error}"))?;
                Ok(())
            }
        }
    })
}

/// Uploads `root` (file or directory) into `remote_dir`, mirroring the
/// relative structure below `root_base`.
fn upload_walk<'a>(
    sftp: &'a SftpSession,
    current: &'a std::path::Path,
    root_base: &'a std::path::Path,
    remote_dir: &'a str,
    on_file_done: &'a (dyn Fn(&str) + Send + Sync),
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<RemoteFileEntry>>> + Send + 'a>>
{
    Box::pin(
        async move { upload_walk_inner(sftp, current, root_base, remote_dir, on_file_done).await },
    )
}

async fn upload_walk_inner(
    sftp: &SftpSession,
    current: &std::path::Path,
    root_base: &std::path::Path,
    remote_dir: &str,
    on_file_done: &(dyn Fn(&str) + Send + Sync),
) -> Result<Vec<RemoteFileEntry>> {
    // Only used for the parent/child relationship check below; the remote path
    // is derived from `remote_dir` + names, not from this prefix.
    current
        .strip_prefix(root_base)
        .map_err(|_| anyhow!("内部错误：路径前缀不匹配 {}", current.display()))?;
    let name = current
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let remote_path = if name.is_empty() {
        remote_dir.to_string()
    } else {
        posix_join(remote_dir, &name)
    };

    if current.is_dir() {
        if !name.is_empty() {
            // Overwrite-tolerant create: an existing dir makes CREATE fail, so
            // reuse it instead of erroring the whole upload.
            if sftp.symlink_metadata(&remote_path).await.is_err() {
                sftp.create_dir(&remote_path)
                    .await
                    .map_err(|error| sftp_error(&remote_path, error))?;
            }
        }
        let mut uploaded = Vec::new();
        let mut children = tokio::fs::read_dir(current)
            .await
            .map_err(|error| anyhow!("读取本地目录 {} 失败：{error}", current.display()))?;
        while let Some(child) = children
            .next_entry()
            .await
            .map_err(|error| anyhow!("读取本地目录 {} 失败：{error}", current.display()))?
        {
            uploaded.extend(
                upload_walk(sftp, &child.path(), root_base, &remote_path, on_file_done).await?,
            );
        }
        Ok(uploaded)
    } else {
        let size = current
            .metadata()
            .map_err(|error| anyhow!("读取本地文件 {} 失败：{error}", current.display()))?
            .len();
        let mut local = tokio::fs::File::open(current)
            .await
            .map_err(|error| anyhow!("打开本地文件 {} 失败：{error}", current.display()))?;
        let mut remote = sftp
            .create(&remote_path)
            .await
            .map_err(|error| sftp_error(&remote_path, error))?;
        tokio::io::copy(&mut local, &mut remote)
            .await
            .map_err(|error| anyhow!("上传 {name} 失败：{error}"))?;
        remote
            .shutdown()
            .await
            .map_err(|error| anyhow!("上传 {name} 失败：{error}"))?;
        on_file_done(&name);
        let mut entry = build_entry(
            &remote_path,
            &base_name(&remote_path),
            &FileAttributes::empty(),
        );
        entry.size = size;
        entry.kind = KIND_FILE.to_string();
        Ok(vec![entry])
    }
}

// ---------------------------------------------------------------------------

impl SshSessionManager {
    /// Opens SFTP for the session and returns the canonical home directory.
    pub async fn sftp_open(&self, session_id: &str) -> Result<String> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        // "." resolves against the login directory of the authenticated user.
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

    /// Lists a directory over SFTP.
    ///
    /// `None` / empty resolves to the session's current directory (home on
    /// first use). Returns the canonical path plus entries sorted
    /// directories-first, then by natural name order.
    pub async fn sftp_list_dir(
        &self,
        session_id: &str,
        path: Option<String>,
    ) -> Result<(String, Vec<RemoteFileEntry>)> {
        use super::paths::natural_cmp;

        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;

        let requested = match path
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            Some(value) => value.to_string(),
            None => session
                .cwd
                .lock()
                .await
                .clone()
                .unwrap_or_else(|| ".".to_string()),
        };

        // The server canonicalizes (resolving symlinks in the path), so the
        // returned path is always the real, absolute remote path.
        let canonical = sftp
            .canonicalize(requested.as_str())
            .await
            .map_err(|error| sftp_error(&requested, error))?;

        let mut entries: Vec<RemoteFileEntry> = Vec::new();
        // 缺失 SIZE 的条目下标。先收集、再并发补查 —— 以前是边读边逐个
        // `await`，N 个缺失就是 N 次**串行**往返，首屏被放大成 N × RTT。
        let mut missing_sizes: Vec<usize> = Vec::new();
        for (entry, size_missing) in sftp
            .read_dir(&canonical)
            .await
            .map_err(|error| sftp_error(&canonical, error))?
            .map(|entry| remote_entry(&canonical, entry))
        {
            if size_missing {
                missing_sizes.push(entries.len());
            }
            entries.push(entry);
        }

        // 有限并发补查：每批 8 个，批间串行。
        // 不无限并发 —— 同一条 SFTP 通道上打满请求反而会让交互变慢。
        const STAT_CONCURRENCY: usize = 8;
        for chunk in missing_sizes.chunks(STAT_CONCURRENCY) {
            let mut set = tokio::task::JoinSet::new();
            for &index in chunk {
                let sftp = Arc::clone(&sftp);
                let path = entries[index].path.clone();
                let name = entries[index].name.clone();
                set.spawn(async move {
                    let meta = sftp.symlink_metadata(&path).await;
                    (index, path, name, meta)
                });
            }
            while let Some(joined) = set.join_next().await {
                // 单个条目查不到就保留原样（大小未知），不影响整份列表。
                let Ok((index, path, name, Ok(meta))) = joined else {
                    continue;
                };
                entries[index] = build_entry(&path, &name, &meta);
            }
        }

        entries.sort_by(|a, b| {
            (b.kind == KIND_DIRECTORY)
                .cmp(&(a.kind == KIND_DIRECTORY))
                .then_with(|| natural_cmp(&a.name, &b.name))
        });

        // Deliberately NOT tracking the last-listed directory as the session
        // cwd here: the frontend owns the current-location state, and helper
        // listings (e.g. child counts) must not disturb it. `None` in a later
        // call still resolves to the session's home via `sftp_open`.
        Ok((canonical, entries))
    }

    /// Canonicalizes a remote path server-side.
    pub async fn sftp_realpath(&self, session_id: &str, path: &str) -> Result<String> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        Ok(sftp
            .canonicalize(path)
            .await
            .map_err(|error| sftp_error(path, error))?)
    }

    /// Stat for a single entry, with true lstat semantics: a symlink is
    /// reported as a link, never resolved to its target. Canonicalizing first
    /// would silently defeat the lstat (and misreport links as directories).
    pub async fn sftp_stat(&self, session_id: &str, path: &str) -> Result<RemoteFileEntry> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let raw = posix_normalize(path);
        let meta = sftp
            .symlink_metadata(&raw)
            .await
            .map_err(|error| sftp_error(&raw, error))?;
        let name = raw.rsplit('/').next().unwrap_or(&raw);
        Ok(build_entry(&raw, name, &meta))
    }

    /// Closes the session's SFTP client and releases its channel.
    pub async fn sftp_close(&self, session_id: &str) -> Result<()> {
        let session = self.get(session_id).await?;
        let mut guard = session.sftp.lock().await;
        if let Some(sftp) = guard.take() {
            // 关闭会话通道没有"目标路径"可报，传空串。
            sftp.close().await.map_err(|error| sftp_error("", error))?;
        }
        Ok(())
    }

    /// Removes a remote file, symlink or directory tree.
    ///
    /// SECURITY: the path is used exactly as given — **never canonicalized**.
    /// `canonicalize` would resolve a symlink to its target, so removing
    /// `link → /var/www/project` would recurse into and delete the real
    /// directory. Instead the entry itself is lstat'd: a symlink is unlinked,
    /// a directory is recursed (with lstat at every level, so links inside the
    /// tree are unlinked too), a file is unlinked.
    pub async fn sftp_remove(&self, session_id: &str, path: &str) -> Result<()> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        remove_recursive(&sftp, &posix_normalize(path)).await
    }

    // -- 回收站 ---------------------------------------------------------------

    /// 把条目移进远程回收站：`~/.bls-ops-trash/<时间戳>/<name>`。
    ///
    /// 用同一文件系统内的 `rename`（原子）；跨文件系统 / 无权限时 `rename`
    /// 会失败，这里**如实报错并清理半成品**，绝不降级成永久删除。
    pub async fn trash_move(
        &self,
        session_id: &str,
        path: &str,
    ) -> Result<crate::trash::TrashEntry> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let root = trash_root(&sftp).await?;
        if !remote_exists(&sftp, &root).await {
            sftp.create_dir(&root)
                .await
                .map_err(|error| sftp_error(&root, error))?;
        }

        let normalized = posix_normalize(path);
        let name = base_name(&normalized).to_string();
        if name.is_empty() || normalized == "/" {
            return Err(anyhow!("不能删除根目录"));
        }
        let meta = sftp
            .symlink_metadata(&normalized)
            .await
            .map_err(|error| sftp_error(&normalized, error))?;
        let kind = sftp_kind(meta.file_type()).to_string();

        let id = chrono::Utc::now().timestamp_millis().to_string();
        let dir = crate::trash::entry_dir(&root, &id);
        sftp.create_dir(&dir)
            .await
            .map_err(|error| sftp_error(&dir, error))?;

        let entry = crate::trash::TrashEntry {
            id: id.clone(),
            name: name.clone(),
            original_path: normalized.clone(),
            deleted_at: chrono::Utc::now().timestamp_millis(),
            kind,
        };
        if let Err(error) = write_remote_text(
            &sftp,
            &crate::trash::meta_path(&root, &id),
            &serde_json::to_string_pretty(&entry)?,
        )
        .await
        {
            let _ = remove_recursive(&sftp, &dir).await;
            return Err(error);
        }

        if let Err(error) = sftp
            .rename(&normalized, &crate::trash::payload_path(&root, &id, &name))
            .await
        {
            // 回收失败（跨文件系统 / 无权限）：清掉半成品目录，把原因说清楚。
            let _ = remove_recursive(&sftp, &dir).await;
            return Err(anyhow!(
                "无法移入回收区：{}。文件未被删除。",
                sftp_error(&normalized, error)
            ));
        }
        prune_trash(&sftp, &root).await;
        Ok(entry)
    }

    /// 列出回收站条目（最近的在前）。
    pub async fn trash_list(&self, session_id: &str) -> Result<Vec<crate::trash::TrashEntry>> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let root = trash_root(&sftp).await?;
        if !remote_exists(&sftp, &root).await {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in sftp
            .read_dir(&root)
            .await
            .map_err(|error| sftp_error(&root, error))?
        {
            if entry.metadata().file_type() != FileType::Dir {
                continue;
            }
            let id = entry.file_name();
            if crate::trash::validate_id(&id).is_err() {
                continue;
            }
            let Ok(text) = read_remote_text(&sftp, &crate::trash::meta_path(&root, &id)).await
            else {
                // 读不到 meta 的目录不冒充条目：宁可不显示，也不编造原路径。
                continue;
            };
            if let Ok(parsed) = serde_json::from_str::<crate::trash::TrashEntry>(&text) {
                out.push(parsed);
            }
        }
        out.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at));
        Ok(out)
    }

    /// 从回收站恢复到原路径。原路径已有同名条目时**拒绝**，不覆盖。
    pub async fn trash_restore(&self, session_id: &str, id: &str) -> Result<String> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        crate::trash::validate_id(id)?;
        let root = trash_root(&sftp).await?;
        let text = read_remote_text(&sftp, &crate::trash::meta_path(&root, id)).await?;
        let entry: crate::trash::TrashEntry = serde_json::from_str(&text)?;

        let source = crate::trash::payload_path(&root, id, &entry.name);
        if !remote_exists(&sftp, &source).await {
            return Err(anyhow!("回收区里找不到 {}，可能已被清理", entry.name));
        }
        if remote_exists(&sftp, &entry.original_path).await {
            return Err(anyhow!(
                "{} 已存在同名文件，请先处理它再恢复",
                entry.original_path
            ));
        }
        let parent = parent_of(&entry.original_path);
        if !remote_exists(&sftp, &parent).await {
            return Err(anyhow!("原目录 {parent} 已不存在，无法恢复"));
        }
        sftp.rename(&source, &entry.original_path)
            .await
            .map_err(|error| sftp_error(&entry.original_path, error))?;
        let _ = remove_recursive(&sftp, &crate::trash::entry_dir(&root, id)).await;
        Ok(entry.original_path)
    }

    /// 永久删除一条回收站条目。
    pub async fn trash_purge(&self, session_id: &str, id: &str) -> Result<()> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        crate::trash::validate_id(id)?;
        let root = trash_root(&sftp).await?;
        remove_recursive(&sftp, &crate::trash::entry_dir(&root, id)).await
    }

    /// 清空回收站，返回清理的条目数。
    pub async fn trash_empty(&self, session_id: &str) -> Result<usize> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let root = trash_root(&sftp).await?;
        if !remote_exists(&sftp, &root).await {
            return Ok(0);
        }
        let mut removed = 0;
        for entry in sftp
            .read_dir(&root)
            .await
            .map_err(|error| sftp_error(&root, error))?
        {
            let id = entry.file_name();
            if crate::trash::validate_id(&id).is_err() {
                continue;
            }
            if remove_recursive(&sftp, &crate::trash::entry_dir(&root, &id))
                .await
                .is_ok()
            {
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// Renames an entry within its directory (`new_name` is a plain name, not
    /// a path). Fails if the target exists — SFTP rename does not overwrite.
    pub async fn sftp_rename(
        &self,
        session_id: &str,
        path: &str,
        new_name: &str,
    ) -> Result<String> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        if new_name.trim().is_empty() || new_name.contains('/') {
            return Err(anyhow!("名称不能为空，且不能包含 /"));
        }
        // Operate on the raw path: rename moves the entry itself, which for a
        // symlink is the link — exactly the semantics we want.
        let source = posix_normalize(path);
        let target = posix_join(&parent_of(&source), new_name);
        sftp.rename(&source, &target)
            .await
            .map_err(|error| sftp_error(&source, error))?;
        Ok(target)
    }

    /// Creates a copy of a file or directory inside its own directory.
    /// Symlinks are reported as unsupported — copying a link by copying its
    /// resolved target is a data-loss trap (and copying "as a link" needs
    /// SFTP extensions not every server has).
    pub async fn sftp_copy(&self, session_id: &str, path: &str, new_name: &str) -> Result<String> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        if new_name.trim().is_empty() || new_name.contains('/') {
            return Err(anyhow!("名称不能为空，且不能包含 /"));
        }
        let source = posix_normalize(path);
        let source_meta = sftp
            .symlink_metadata(&source)
            .await
            .map_err(|error| sftp_error(&source, error))?;
        if source_meta.file_type() == FileType::Symlink {
            return Err(anyhow!("暂不支持复制符号链接：{source}"));
        }
        let target = posix_join(&parent_of(&source), new_name);
        if sftp.symlink_metadata(&target).await.is_ok() {
            return Err(anyhow!("目标已存在：{new_name}"));
        }
        copy_recursive(&sftp, &source, &target).await?;
        Ok(target)
    }

    /// Creates a directory. Parent must already exist (SFTP has no mkdir -p).
    pub async fn sftp_mkdir(&self, session_id: &str, path: &str) -> Result<String> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let target = posix_normalize(path);
        sftp.create_dir(&target)
            .await
            .map_err(|error| sftp_error(&target, error))?;
        Ok(target)
    }

    /// 列出目录，**只取大小遍历需要的字段**。
    ///
    /// 与 [`Self::sftp_list_dir`] 相比省掉的活：
    /// * 不 `canonicalize`（调用方给的是拼接出来的真实路径）；
    /// * 不构建 `RemoteFileEntry`（permissions / modified / hidden）；
    /// * **不排序** —— 遍历不需要顺序，排序是 O(n log n)；
    /// * **不对缺失 size 的目录做 lstat** —— 目录本身的大小对求和没用。
    ///
    /// 唯一保留的额外请求：缺失 size 的**普通文件**补一次 `symlink_metadata`，
    /// 否则会少算字节。符号链接不跟随、不补查。
    pub async fn sftp_walk_dir(&self, session_id: &str, path: &str) -> Result<Vec<WalkEntry>> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        let mut out: Vec<WalkEntry> = Vec::with_capacity(32);
        let mut missing: Vec<usize> = Vec::new();

        for entry in sftp
            .read_dir(path)
            .await
            .map_err(|error| sftp_error(path, error))?
        {
            let name = entry.file_name();
            let meta = entry.metadata();
            let kind = sftp_kind(meta.file_type()).to_string();
            let size = meta.size;
            if size.is_none() && kind == KIND_FILE {
                missing.push(out.len());
            }
            out.push(WalkEntry { name, kind, size });
        }

        // 普通文件补 size：与列目录一样按批并发。
        const STAT_CONCURRENCY: usize = 8;
        for chunk in missing.chunks(STAT_CONCURRENCY) {
            let mut set = tokio::task::JoinSet::new();
            for &index in chunk {
                let sftp = Arc::clone(&sftp);
                let full = posix_join(path, &out[index].name);
                set.spawn(async move {
                    let size = sftp
                        .symlink_metadata(&full)
                        .await
                        .map(|meta| meta.len())
                        .ok();
                    (index, size)
                });
            }
            while let Some(joined) = set.join_next().await {
                if let Ok((index, Some(size))) = joined {
                    out[index].size = Some(size);
                }
            }
        }
        Ok(out)
    }

    /// Creates an empty remote file (fails if it already exists).
    pub async fn sftp_touch(&self, session_id: &str, path: &str) -> Result<String> {
        let session = self.get(session_id).await?;
        let sftp = session.sftp_client().await?;
        if sftp.symlink_metadata(path).await.is_ok() {
            return Err(anyhow!("文件已存在"));
        }
        let mut file = sftp
            .create(path)
            .await
            .map_err(|error| sftp_error(path, error))?;
        file.shutdown()
            .await
            .map_err(|error| anyhow!("创建文件失败：{error}"))?;
        Ok(path.to_string())
    }
}
include!("sftp/files.rs");
