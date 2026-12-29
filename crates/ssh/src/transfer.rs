//! Manual, single-file SFTP transfers. The destination appears only once all
//! bytes are written. An existing file is never removed to retry a rename.
use crate::{session::SshSession, sftp::sftp_error};
use anyhow::{anyhow, bail, ensure, Context, Result};
use russh_sftp::{
    client::{error::Error, SftpSession},
    protocol::{FileAttributes, FileType, OpenFlags, StatusCode},
};
use std::{
    path::Path,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use tokio::{
    fs::File,
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct TransferFolder {
    session: Weak<SshSession>,
    path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferProgress {
    Copying { done: u64, total: u64 },
    Publishing { bytes: u64 },
}

enum UploadSource<'a> {
    Local(File, std::fs::Metadata),
    Text(&'a [u8]),
}

type Report<'a> = &'a mut (dyn FnMut(TransferProgress) -> Result<()> + Send);

fn child(dir: &str, name: &str) -> Result<String> {
    ensure!(
        dir.starts_with('/') && !dir.contains('\0'),
        "无效的远程目录"
    );
    ensure!(
        !matches!(name, "" | "." | "..")
            && !name.contains('/')
            && !name.chars().any(char::is_control),
        "无效的文件名"
    );
    Ok(format!("{}/{name}", dir.trim_end_matches('/')))
}

async fn require_absent(sftp: &SftpSession, path: &str) -> Result<()> {
    match sftp.symlink_metadata(path).await {
        Ok(_) => bail!("目标已存在，请更换文件名"),
        Err(Error::Status(status)) if status.status_code == StatusCode::NoSuchFile => Ok(()),
        Err(error) => Err(sftp_error(path, error)),
    }
}

impl TransferFolder {
    pub(crate) fn new(session: &Arc<SshSession>, path: String) -> Self {
        Self {
            session: Arc::downgrade(session),
            path,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn child_path(&self, name: &str) -> Result<String> {
        child(&self.path, name)
    }

    pub(crate) fn live(&self) -> Result<Arc<SshSession>> {
        self.session
            .upgrade()
            .filter(|s| s.is_alive() && !*s.closed.borrow())
            .ok_or_else(|| anyhow!("原 SSH 连接已断开，请刷新文件列表"))
    }

    pub(crate) async fn client(&self) -> Result<Arc<SftpSession>> {
        let session = self.live()?;
        let sftp = session.sftp_client().await?;
        ensure!(
            sftp.canonicalize(&self.path).await? == self.path,
            "远程目录已变化，请刷新"
        );
        Ok(sftp)
    }

    /// Same-directory, standard SFTP v3 rename. Never use the POSIX overwrite
    /// extension, unlink the destination, or retry on a replacement connection.
    pub async fn rename_entry(&self, source: &crate::RemoteFileEntry, name: &str) -> Result<()> {
        let old = self.child_path(&source.name)?;
        let new = self.child_path(name)?;
        ensure!(old == source.path && new != old, "请核对原路径并输入新名称");
        ensure!(
            !name.trim().is_empty()
                && !name
                    .chars()
                    .any(|c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')),
            "无效的文件名"
        );
        let sftp = self.client().await?;
        require_absent(&sftp, &new).await?;
        let meta = sftp
            .symlink_metadata(&old)
            .await
            .map_err(|e| sftp_error(&old, e))?;
        let current = crate::sftp::build_entry(&old, &source.name, &meta);
        ensure!(
            matches!(
                current.kind.as_str(),
                crate::KIND_FILE | crate::KIND_DIRECTORY
            ) && source.kind == current.kind
                && source.modified_at == current.modified_at
                && source.size == current.size,
            "源文件或目录已变化，请刷新后重试"
        );
        self.live()?;
        sftp.rename(&old, &new)
            .await
            .map_err(|e| sftp_error(&new, e))
    }

    /// Create a new file only. Never follow a destination symlink.
    pub async fn upload_new(
        &self,
        source: &Path,
        name: &str,
        cancel: &CancellationToken,
        report: Report<'_>,
    ) -> Result<u64> {
        let destination = self.child_path(name)?;
        ensure!(!cancel.is_cancelled(), "已取消");
        let meta = tokio::fs::symlink_metadata(source)
            .await
            .context("无法读取本地文件信息")?;
        ensure!(meta.is_file(), "请选择本地普通文件");
        let local = File::open(source).await.context("无法打开本地文件")?;
        let before = local.metadata().await?;
        self.put_new(
            UploadSource::Local(local, before),
            destination,
            cancel,
            report,
        )
        .await
    }

    /// New UTF-8 files share the manual upload's no-clobber staging and are read back.
    pub async fn create_text(
        &self,
        name: &str,
        text: &str,
        cancel: &CancellationToken,
    ) -> Result<crate::RemoteFileContent> {
        ensure!(
            text.len() as u64 <= crate::MAX_EDIT_BYTES && !text.contains('\0'),
            "仅支持最长 128 KiB 的 UTF-8 文本"
        );
        self.put_new(
            UploadSource::Text(text.as_bytes()),
            self.child_path(name)?,
            cancel,
            &mut |_| Ok(()),
        )
        .await?;
        let actual = self
            .read_edit(name)
            .await
            .context("已新建，回读未完成，请先核对目标")?;
        ensure!(
            actual.content.as_deref() == Some(text),
            "已新建，但回读内容不同，请核对目标"
        );
        Ok(actual)
    }

    async fn put_new(
        &self,
        mut source: UploadSource<'_>,
        destination: String,
        cancel: &CancellationToken,
        report: Report<'_>,
    ) -> Result<u64> {
        let size = match &source {
            UploadSource::Local(_, meta) => meta.len(),
            UploadSource::Text(bytes) => bytes.len() as u64,
        };
        let sftp = self.client().await?;
        require_absent(&sftp, &destination).await?;
        let part = self.child_path(&format!(".rust-ops-{}.part", uuid::Uuid::new_v4()))?;
        let mut attrs = FileAttributes::empty();
        attrs.permissions = Some(0o600);
        ensure!(!cancel.is_cancelled(), "已取消");
        let mut remote = sftp
            .open_with_flags_and_attributes(
                &part,
                OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
                attrs,
            )
            .await
            .map_err(|e| sftp_error(&part, e))?;
        let result: Result<()> = async {
            match &mut source {
                UploadSource::Local(local, before) => {
                    copy_exact(local, &mut remote, size, cancel, report).await?;
                    let after = local.metadata().await?;
                    ensure!(
                        after.len() == size && after.modified().ok() == before.modified().ok(),
                        "上传期间源文件已变化"
                    );
                }
                UploadSource::Text(bytes) => {
                    copy_exact(bytes, &mut remote, size, cancel, report).await?
                }
            }
            remote.shutdown().await.context("远程文件写入未完成")?;
            ensure!(
                sftp.symlink_metadata(&part).await?.size == Some(size),
                "远程文件大小校验失败"
            );
            self.live()?;
            require_absent(&sftp, &destination).await?;
            ensure!(!cancel.is_cancelled(), "已取消");
            report(TransferProgress::Publishing { bytes: size })?;
            // Standard SFTP v3 RENAME fails if the new path already exists.
            // Prefer the OpenSSH hardlink extension for atomic no-clobber.
            if sftp.hardlink(&part, &destination).await? {
                sftp.remove_file(&part)
                    .await
                    .context("文件已上传，但临时文件清理失败")?;
            } else {
                sftp.rename(&part, &destination)
                    .await
                    .context("上传改名未确认，请刷新目录核对")?;
            }
            Ok(())
        }
        .await;
        drop(remote);
        if let Err(err) = result {
            if let Err(cleanup) = sftp.remove_file(&part).await {
                return Err(err.context(format!("临时文件可能残留 {part} ({cleanup})")));
            }
            return Err(err);
        }
        Ok(size)
    }

    pub async fn download_new(
        &self,
        name: &str,
        destination: &Path,
        cancel: &CancellationToken,
        report: Report<'_>,
    ) -> Result<u64> {
        let path = self.child_path(name)?;
        ensure!(!cancel.is_cancelled(), "已取消");
        let sftp = self.client().await?;
        let meta = sftp
            .symlink_metadata(&path)
            .await
            .map_err(|e| sftp_error(&path, e))?;
        ensure!(meta.file_type() == FileType::File, "仅支持下载普通文件");
        let mut remote = sftp.open(&path).await.map_err(|e| sftp_error(&path, e))?;
        let before = remote.metadata().await?;
        let size = before.size.context("服务器未报告文件大小")?;
        let (mut local, part) = local_part(destination).await?;
        let copied = async {
            copy_exact(&mut remote, &mut local, size, cancel, report).await?;
            local.sync_all().await.context("本地文件写入未完成")
        }
        .await;
        drop(local);
        copied?;
        let after = remote.metadata().await?;
        ensure!(
            after.size == before.size && after.mtime == before.mtime,
            "下载期间源文件已变化"
        );
        remote.shutdown().await?;
        self.live()?;
        ensure!(!cancel.is_cancelled(), "已取消");
        report(TransferProgress::Publishing { bytes: size })?;
        publish_local(part, destination).await?;
        Ok(size)
    }
}

async fn local_part(destination: &Path) -> Result<(File, tempfile::TempPath)> {
    ensure!(
        destination.is_absolute() && destination.file_name().is_some(),
        "无效的保存路径"
    );
    let dir = destination.parent().context("未选择保存目录")?.to_owned();
    ensure!(
        !tokio::fs::try_exists(destination).await?,
        "本地已有同名文件，请另存"
    );
    let (file, temp) = tokio::task::spawn_blocking(move || {
        tempfile::Builder::new()
            .prefix(".rust-ops-")
            .suffix(".part")
            .tempfile_in(dir)
    })
    .await??
    .into_parts();
    Ok((File::from_std(file), temp))
}

async fn publish_local(part: tempfile::TempPath, destination: &Path) -> Result<()> {
    let path = destination.to_owned();
    tokio::task::spawn_blocking(move || part.persist_noclobber(path))
        .await?
        .context("保存未完成，请检查目标名称及目录权限")?;
    Ok(())
}

async fn copy_exact(
    source: &mut (impl AsyncRead + Unpin),
    destination: &mut (impl AsyncWrite + Unpin),
    total: u64,
    cancel: &CancellationToken,
    report: Report<'_>,
) -> Result<()> {
    let mut buffer = vec![0; 64 * 1024];
    let mut done = 0;
    let mut last = Instant::now();
    report(TransferProgress::Copying { done, total })?;
    loop {
        let bytes = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("已取消"),
            result = source.read(&mut buffer) => result.context("读取文件失败")?,
        };
        if bytes == 0 {
            break;
        }
        ensure!(bytes as u64 <= total - done, "传输期间文件变大，请重新选择");
        tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("已取消"),
            result = destination.write_all(&buffer[..bytes]) => result.context("写入文件失败")?,
        }
        done += bytes as u64;
        if done == total || last.elapsed() >= Duration::from_millis(100) {
            report(TransferProgress::Copying { done, total })?;
            last = Instant::now();
        }
    }
    ensure!(
        done == total,
        "文件长度不符，实际 {done} 字节，预期 {total} 字节"
    );
    destination.flush().await?;
    Ok(())
}

#[cfg(test)]
#[path = "transfer_tests.rs"]
mod tests;
