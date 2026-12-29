//! Versioned, user-confirmed editing over an existing SFTP connection.
use crate::{sftp::read_snapshot, RemoteFileContent, RemoteFileVersion, TransferFolder};
use anyhow::{bail, ensure, Context, Result};
use russh_sftp::client::fs::File;
use russh_sftp::{
    client::SftpSession,
    protocol::{FileAttributes, FileType, OpenFlags},
};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const MAX_EDIT_BYTES: u64 = 128 * 1024;

pub enum EditResult<T = RemoteFileContent> {
    Saved { file: T, backup: String },
    Conflict(T),
}

pub(crate) fn fingerprint(bytes: &[u8]) -> String {
    digest_hex(&Sha256::digest(bytes))
}

fn digest_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut value = String::with_capacity(64);
    for byte in bytes {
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

// Binary publication shares the editor's guarded replace and recovery path,
// but streams bytes and retains only the digest, never a decoded file.
async fn stream_digest(
    sftp: &SftpSession,
    path: &str,
    mut output: Option<&mut File>,
) -> Result<String> {
    ensure!(
        sftp.canonicalize(path).await? == path,
        "请使用真实路径，发布路径不能包含链接"
    );
    let meta = sftp.symlink_metadata(path).await?;
    ensure!(meta.file_type() == FileType::File, "只能发布已有普通文件");
    let size = meta.size.context("未能获取文件大小")?;
    let mut input = sftp.open(path).await?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 32 * 1024];
    let mut count = 0u64;
    loop {
        let n = input.read(&mut buffer).await?;
        if n == 0 {
            break;
        }
        count += n as u64;
        ensure!(count <= size, "读取期间文件大小变化");
        digest.update(&buffer[..n]);
        if let Some(file) = output.as_mut() {
            file.write_all(&buffer[..n]).await?;
        }
    }
    ensure!(count == size, "文件读取不完整，请重新核对版本");
    Ok(digest_hex(&digest.finalize()))
}

impl crate::SshSessionManager {
    pub async fn publication_digest(&self, session_id: &str, path: &str) -> Result<String> {
        let sftp = self.get(session_id).await?.sftp_client().await?;
        stream_digest(&sftp, path, None).await
    }
}

trait Replacement {
    type Snapshot;
    async fn read(sftp: &SftpSession, path: &str) -> Result<Self::Snapshot>;
    fn hash(snapshot: &Self::Snapshot) -> &str;
    async fn stage(&self, sftp: &SftpSession, file: &mut File) -> Result<()>;
    fn matches(&self, snapshot: &Self::Snapshot) -> bool;
}
impl Replacement for str {
    type Snapshot = RemoteFileContent;
    async fn read(sftp: &SftpSession, path: &str) -> Result<Self::Snapshot> {
        read_text(sftp, path).await
    }
    fn hash(snapshot: &Self::Snapshot) -> &str {
        &snapshot.version.sha256
    }
    async fn stage(&self, _: &SftpSession, file: &mut File) -> Result<()> {
        Ok(file.write_all(self.as_bytes()).await?)
    }
    fn matches(&self, snapshot: &Self::Snapshot) -> bool {
        snapshot.content.as_deref() == Some(self)
    }
}
struct RemoteSource<'a> {
    path: &'a str,
    digest: &'a str,
}
impl Replacement for RemoteSource<'_> {
    type Snapshot = String;
    async fn read(sftp: &SftpSession, path: &str) -> Result<String> {
        stream_digest(sftp, path, None).await
    }
    fn hash(snapshot: &String) -> &str {
        snapshot
    }
    async fn stage(&self, sftp: &SftpSession, file: &mut File) -> Result<()> {
        ensure!(
            stream_digest(sftp, self.path, Some(file)).await? == self.digest,
            "源文件与预览版本不一致，未替换目标"
        );
        Ok(())
    }
    fn matches(&self, snapshot: &String) -> bool {
        snapshot == self.digest
    }
}

async fn prepare<R: Replacement + ?Sized>(
    sftp: &SftpSession,
    part: &str,
    data: &R,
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
        data.stage(sftp, &mut file).await?;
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
            data.matches(&R::read(sftp, part).await?),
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

    /// Only accept an editor-created sibling with the exact pre-save contents.
    pub async fn read_edit_backup(&self, path: &str, original_hash: &str) -> Result<String> {
        let name = path.rsplit('/').next().unwrap_or_default();
        let token = name
            .strip_prefix(".rust-ops-")
            .and_then(|s| s.strip_suffix(".bak"))
            .and_then(|s| uuid::Uuid::parse_str(s).ok())
            .context("无效的备份名称")?;
        ensure!(
            self.child_path(&format!(".rust-ops-{token}.bak"))? == path,
            "备份不在原文件目录"
        );
        let snapshot = self.read_edit(name).await?;
        ensure!(
            !original_hash.is_empty() && snapshot.version.sha256 == original_hash,
            "备份内容已变化，请手动核对"
        );
        snapshot.content.context("无法读取备份文本")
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
        self.save_checked_edit(name, expected, text, false, begin_publish)
            .await
    }

    /// Only used from a reviewed main configuration in the native file editor.
    /// Testing a config may load modules or open referenced files on the host.
    pub async fn save_checked_edit(
        &self,
        name: &str,
        expected: &RemoteFileVersion,
        text: &str,
        test_nginx: bool,
        begin_publish: impl FnOnce() -> Result<()> + Send,
    ) -> Result<EditResult> {
        ensure!(
            !test_nginx || name == "nginx.conf",
            "仅支持检查 Nginx 主配置"
        );
        ensure!(
            text.len() as u64 <= MAX_EDIT_BYTES && !text.contains('\0'),
            "仅支持不超过 128 KiB 的 UTF-8 文本"
        );
        ensure!(!expected.sha256.is_empty(), "缺少原始版本，请重新打开文件");
        self.replace_file(name, &expected.sha256, text, test_nginx, begin_publish)
            .await
    }

    pub async fn publish_file(
        &self,
        name: &str,
        expected: &str,
        source: &str,
        digest: &str,
    ) -> Result<String> {
        ensure!(
            source != self.child_path(name)?
                && !expected.is_empty()
                && !digest.is_empty()
                && expected != digest,
            "请重新核对源文件与目标版本"
        );
        match self
            .replace_file(
                name,
                expected,
                &RemoteSource {
                    path: source,
                    digest,
                },
                false,
                || Ok(()),
            )
            .await?
        {
            EditResult::Saved { backup, .. } => Ok(backup),
            EditResult::Conflict(_) => bail!("目标文件与预览版本不一致，未替换目标"),
        }
    }

    async fn replace_file<R: Replacement + ?Sized>(
        &self,
        name: &str,
        expected: &str,
        data: &R,
        test_nginx: bool,
        begin_publish: impl FnOnce() -> Result<()> + Send,
    ) -> Result<EditResult<R::Snapshot>> {
        let path = self.child_path(name)?;
        let sftp = self.client().await?;
        let current = R::read(&sftp, &path).await?;
        if R::hash(&current) != expected {
            return Ok(EditResult::Conflict(current));
        }
        let original = sftp.symlink_metadata(&path).await?;
        ensure!(original.file_type() == FileType::File, "文件类型已变化");
        let unique = uuid::Uuid::new_v4();
        let part = self.child_path(&format!(".rust-ops-{unique}.part"))?;
        let backup = self.child_path(&format!(".rust-ops-{unique}.bak"))?;
        prepare(&sftp, &part, data, &original).await?;
        let result = async {
            if test_nginx {
                let command = test_command(&part)?;
                let output = self
                    .live()?
                    .exec(&command, std::time::Duration::from_secs(15))
                    .await
                    .context("无法完成 nginx -t，未替换原配置")?;
                check_nginx_output(output, &part)?;
                ensure!(
                    data.matches(&R::read(&sftp, &part).await?),
                    "预检后临时文件发生变化，未替换原配置"
                );
            }
            let current = R::read(&sftp, &path).await?;
            if R::hash(&current) != expected {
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
                let captured = R::read(&sftp, &backup).await?;
                ensure!(
                    R::hash(&captured) == expected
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
            let file = R::read(&sftp, &path)
                .await
                .with_context(|| format!("已提交但回读失败，备份 {backup}"))?;
            if !data.matches(&file) {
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

// Validate the same-directory temporary file, preserving relative include semantics.
// Neither the editor buffer nor user-supplied arguments are interpolated into a shell.
fn test_command(path: &str) -> Result<String> {
    ensure!(
        path.starts_with('/') && !path.chars().any(char::is_control),
        "无效的预检路径"
    );
    Ok(format!("nginx -t -q -c '{}'", path.replace('\'', "'\\''")))
}

fn check_nginx_output(output: crate::ExecOutput, staged: &str) -> Result<()> {
    if output.exit_code == Some(0) {
        return Ok(());
    }
    let reason = if output.exit_code == Some(127) {
        "服务器找不到 nginx，请检查安装位置和 PATH".to_string()
    } else {
        let detail =
            rust_ops_common::redact::redact_str(&output.stderr.replace(staged, "nginx.conf"));
        detail
            .lines()
            .next()
            .filter(|line| !line.trim().is_empty())
            .unwrap_or("未返回成功状态")
            .chars()
            .take(400)
            .collect()
    };
    bail!("预检未通过 · nginx -t 失败，未替换原配置 · {reason}")
}

#[cfg(test)]
mod preflight_tests {
    use super::*;
    #[test]
    fn checked_edit_quotes_the_path_and_requires_confirmed_exit() {
        assert_eq!(
            test_command("/ng'inx/$dir/.part").unwrap(),
            r"nginx -t -q -c '/ng'\''inx/$dir/.part'"
        );
        assert!(test_command("/dir\nfile").is_err());
        for code in [None, Some(0), Some(1), Some(127)] {
            let output = crate::ExecOutput {
                stdout: String::new(),
                stderr: "bad syntax at /tmp/.part:23".into(),
                exit_code: code,
                truncated: false,
            };
            let result = check_nginx_output(output, "/tmp/.part");
            assert_eq!(result.is_ok(), code == Some(0));
            if code == Some(1) {
                assert!(result.unwrap_err().to_string().contains("nginx.conf:23"));
            }
        }
    }
}
