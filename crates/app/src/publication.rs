//! Explicit one-time HTML publication between two existing files on the same SSH host.
use crate::server_service::{server_session_key, ServerService};
use anyhow::{bail, ensure, Context, Result};
use rust_ops_common::ids::ServerId;
use rust_ops_ssh::{EditResult, RemoteFileContent, MAX_EDIT_BYTES};
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct Publication {
    pub source: String,
    pub destination: String,
    pub version: String,
    pub previous: String,
    endpoint: String,
}
fn validate(src: &str, dst: &str) -> Result<()> {
    ensure!(src != dst, "源文件和目标文件不能相同");
    for path in [src, dst] {
        ensure!(
            path.starts_with('/')
                && path.to_ascii_lowercase().ends_with(".html")
                && !path.chars().any(|c| c.is_control() || c == '\\')
                && path
                    .split('/')
                    .skip(1)
                    .all(|part| !matches!(part, "" | "." | "..")),
            "请填写远端 .html 文件的完整绝对路径，不支持相对路径"
        );
    }
    Ok(())
}
fn check_markup(text: &str) -> Result<()> {
    let t = text.to_ascii_lowercase();
    let start = t.find("<html").context("缺少 HTML 起始标签")?;
    let body = t.find("<body").context("缺少页面主体")?;
    let end = t.rfind("</body>").context("缺少页面主体结束标签")?;
    let close = t.rfind("</html>").context("缺少 HTML 结束标签")?;
    ensure!(
        start < body && body < end && end < close && !t.contains('\0'),
        "页面结构不完整"
    );
    Ok(())
}
async fn endpoint(ssh: &ServerService, id: ServerId) -> Result<String> {
    let store = ssh.store.clone();
    tokio::task::spawn_blocking(move || -> Result<String> {
        let s = store.get_server(id)?.context("服务器已移除")?;
        let pin = store
            .get_host_key(&s.host, s.port)?
            .context("请先连接并核实服务器身份")?;
        Ok(serde_json::to_string(&(
            s.host,
            s.port,
            s.username,
            pin.fingerprint,
        ))?)
    })
    .await?
}
async fn snapshot(ssh: &ServerService, id: ServerId, path: &str) -> Result<RemoteFileContent> {
    let f = ssh.read_file(id, path, MAX_EDIT_BYTES).await?;
    ensure!(f.path == path, "请使用真实路径，发布路径不能包含链接");
    ensure!(
        !f.binary && f.content.is_some() && !f.version.sha256.is_empty(),
        "文件必须是 128 KiB 以内的 UTF-8 文本"
    );
    Ok(f)
}
impl Publication {
    pub async fn prepare(ssh: &ServerService, id: ServerId, src: &str, dst: &str) -> Result<Self> {
        validate(src, dst)?;
        let endpoint = endpoint(ssh, id).await?;
        let original = snapshot(ssh, id, dst).await?;
        let candidate = snapshot(ssh, id, src).await?;
        check_markup(candidate.content.as_deref().unwrap_or_default())?;
        ensure!(
            original.version.sha256 != candidate.version.sha256,
            "文件内容已一致，无需发布"
        );
        Ok(Self {
            source: src.to_owned(),
            destination: dst.to_owned(),
            version: candidate.version.sha256,
            previous: original.version.sha256,
            endpoint,
        })
    }
    pub async fn publish(&self, ssh: &ServerService, id: ServerId) -> Result<String> {
        validate(&self.source, &self.destination)?;
        ensure!(
            endpoint(ssh, id).await? == self.endpoint,
            "服务器身份或账户已改变，请重新核对"
        );
        let (dir, name) = self.destination.rsplit_once('/').context("缺少目录")?;
        let dir = if dir.is_empty() { "/" } else { dir };
        let (folder, _) = ssh
            .sessions
            .browse_folder(&server_session_key(id), Some(dir.to_owned()))
            .await?;
        ensure!(
            folder.child_path(name)? == self.destination,
            "目标目录已变化，已停止发布"
        );
        let old = snapshot(ssh, id, &self.destination).await?;
        let new = snapshot(ssh, id, &self.source).await?;
        ensure!(
            new.version.sha256 == self.version && old.version.sha256 == self.previous,
            "文件版本与预览不一致，未替换目标"
        );
        let html = new.content.as_deref().context("文件内容为空")?;
        check_markup(html)?;
        ensure!(
            endpoint(ssh, id).await? == self.endpoint,
            "服务器身份或账户已改变，请重新核对"
        );
        match folder
            .save_edit(name, &old.version, html, || Ok(()))
            .await?
        {
            EditResult::Saved { file, backup } => {
                ensure!(
                    file.version.sha256 == self.version,
                    "回读版本不一致，请检查备份 {backup}"
                );
                Ok(format!(
                    "已替换并通过 SFTP 回读核验\n{}\nSHA-256 {}\n保留备份 {}\n未验证网站 HTTP 响应",
                    file.path, self.version, backup
                ))
            }
            EditResult::Conflict(_) => bail!("目标已经变化，未写入"),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn publication_requires_distinct_explicit_html() {
        for bad in [
            "",
            "index.html",
            "/../www/x.html",
            "/home/./x.html",
            "/srv/a.html",
            "/www/a.sh",
            "/a\n.html",
        ] {
            assert!(validate(bad, "/srv/a.html").is_err());
        }
        assert!(validate("/staging/test.html", "/www/index.html").is_ok());
        assert!(check_markup("<html><body>test").is_err());
        assert!(check_markup("<HTML lang='zh'><BODY>test</BODY></HTML>").is_ok());
    }
}
