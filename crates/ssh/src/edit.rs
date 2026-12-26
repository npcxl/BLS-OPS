//! Versioned, user-confirmed editing over an existing SFTP connection.
use crate::{sftp::read_snapshot, RemoteFileContent, RemoteFileVersion, TransferFolder};
use anyhow::{bail, ensure, Context, Result};
use russh_sftp::{
    client::SftpSession,
    protocol::{FileAttributes, FileType, OpenFlags},
};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

pub const MAX_EDIT_BYTES: u64 = 128 * 1024;

pub enum EditResult {
    Saved {
        file: RemoteFileContent,
        backup: String,
    },
    Conflict(RemoteFileContent),
}

pub(crate) fn fingerprint(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut value = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(value, "{byte:02x}").expect("writing to a string");
    }
    value
}

async fn read_text(sftp: &SftpSession, path: &str) -> Result<RemoteFileContent> {
    let file = read_snapshot(sftp, path.to_owned(), MAX_EDIT_BYTES).await?;
    ensure!(!file.binary, "只能编辑 UTF-8 文本文件");
    Ok(file)
}

fn same_identity(a: &FileAttributes, b: &FileAttributes) -> bool {
    a.permissions == b.permissions && a.uid == b.uid && a.gid == b.gid
}

async fn prepare(
    sftp: &SftpSession,
    part: &str,
    text: &str,
    original: &FileAttributes,
) -> Result<()> {
    let permissions = original.permissions.context("服务器未提供文件权限")?;
    ensure!(permissions & 0o7000 == 0, "不支持修改带特殊权限的文件");
    let mut attrs = FileAttributes::empty();
    attrs.permissions = Some(0o600);
    let mut file = sftp
        .open_with_flags_and_attributes(
            part,
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
            attrs,
        )
        .await
        .context("创建临时文件失败")?;
    let result = async {
        file.write_all(text.as_bytes()).await?;
        file.shutdown().await?;
        let staged = sftp.symlink_metadata(part).await?;
        ensure!(staged.file_type() == FileType::File, "临时文件类型已变化");
        if staged.uid != original.uid || staged.gid != original.gid {
            let mut owner = FileAttributes::empty();
            owner.uid = original.uid;
            owner.gid = original.gid;
            sftp.set_metadata(part, owner)
                .await
                .context("无法保留原文件所有者")?;
        }
        if staged.permissions != original.permissions
            || staged.gid != original.gid
            || staged.uid != original.uid
        {
            let mut mode = FileAttributes::empty();
            mode.permissions = Some(permissions & 0o777);
            sftp.set_metadata(part, mode)
                .await
                .context("无法保留原文件权限")?;
        }
        ensure!(
            same_identity(original, &sftp.symlink_metadata(part).await?),
            "临时文件权限或所有者不匹配"
        );
        ensure!(
            read_text(sftp, part).await?.content.as_deref() == Some(text),
            "临时文件校验失败"
        );
        Ok(())
    }
    .await;
    drop(file);
    if result.is_err() {
        let _ = sftp.remove_file(part).await;
    }
    result
}

impl TransferFolder {
    pub async fn read_edit(&self, name: &str) -> Result<RemoteFileContent> {
        let sftp = self.client().await?;
        read_text(&sftp, &self.child_path(name)?).await
    }

    /// A standard SFTP v3 rename cannot overwrite an existing path. Keep the
    /// original under its own name until the duplicate has been checked. Then
    /// move it to a unique, retained backup and check again before publishing.
    pub async fn save_edit(
        &self,
        name: &str,
        expected: &RemoteFileVersion,
        text: &str,
        begin_publish: impl FnOnce() -> Result<()> + Send,
    ) -> Result<EditResult> {
        ensure!(
            text.len() as u64 <= MAX_EDIT_BYTES && !text.contains('\0'),
            "仅支持不超过 128 KiB 的 UTF-8 文本"
        );
        ensure!(!expected.sha256.is_empty(), "缺少原始版本，请重新打开文件");
        let path = self.child_path(name)?;
        let sftp = self.client().await?;
        let current = read_text(&sftp, &path).await?;
        if current.version.sha256 != expected.sha256 {
            return Ok(EditResult::Conflict(current));
        }
        let original = sftp.symlink_metadata(&path).await?;
        ensure!(original.file_type() == FileType::File, "文件类型已变化");
        let unique = uuid::Uuid::new_v4();
        let part = self.child_path(&format!(".rust-ops-{unique}.part"))?;
        let backup = self.child_path(&format!(".rust-ops-{unique}.bak"))?;
        prepare(&sftp, &part, text, &original).await?;
        let result = async {
            let current = read_text(&sftp, &path).await?;
            if current.version.sha256 != expected.sha256 {
                return Ok(EditResult::Conflict(current));
            }
            ensure!(
                same_identity(&original, &sftp.symlink_metadata(&path).await?),
                "远程文件属性发生变化，请刷新后重试"
            );
            self.live()?;
            begin_publish()?;
            sftp.rename(&path, &backup)
                .await
                .with_context(|| format!("备份未确认，请核对 {path} 与 {backup}"))?;
            let publish: Result<()> = async {
                let captured = read_text(&sftp, &backup).await?;
                ensure!(
                    captured.version.sha256 == expected.sha256
                        && same_identity(&original, &sftp.symlink_metadata(&backup).await?),
                    "保存期间远端文件被修改"
                );
                sftp.rename(&part, &path).await.context("替换文件失败")?;
                Ok(())
            }
            .await;
            if let Err(error) = publish {
                // Do not delete any file which appeared after the backup.
                if sftp.rename(&backup, &path).await.is_ok() {
                    return Err(error.context("原文件已恢复"));
                }
                return Err(error.context(format!("未确认恢复，请核对 {path} 和备份 {backup}")));
            }
            let file = read_text(&sftp, &path)
                .await
                .with_context(|| format!("已提交但回读失败，备份 {backup}"))?;
            if file.content.as_deref() != Some(text) {
                bail!("已提交但回读内容不符，备份 {backup}");
            }
            Ok(EditResult::Saved { file, backup })
        }
        .await;
        if !matches!(result, Ok(EditResult::Saved { .. })) {
            let _ = sftp.remove_file(&part).await;
        }
        result
    }
}
