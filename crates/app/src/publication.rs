//! One-time file publication on an existing, trusted SSH connection.
mod bundle;
mod site;
use crate::server_service::{server_session_key, ServerService};
use anyhow::{bail, ensure, Context, Result};
pub(crate) use bundle::{repo_ok, segment, Bundle};
use rust_ops_common::ids::ServerId;
use rust_ops_ssh::{EditResult, RemoteFileContent, MAX_EDIT_BYTES};
use serde::{Deserialize, Serialize};
pub(crate) use site::{Recovery, VerificationFailure};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct Publication {
    pub source: String,
    pub destination: String,
    pub version: String,
    pub previous: String,
    pub(crate) endpoint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) reviewed_identity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<Bundle>,
}
pub(crate) fn normalize_url(raw: &str) -> Result<String> {
    Ok(site::address(raw)?.to_string())
}
pub(crate) fn validate(src: &str, dst: &str) -> Result<()> {
    ensure!(src != dst, "源文件和目标文件不能相同");
    validate_path(src)?;
    validate_path(dst)?;
    if is_page(dst) {
        ensure!(is_page(src), "发布网页请提供 HTML 源文件");
    }
    Ok(())
}
pub(crate) fn is_page(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".html") || lower.ends_with(".htm")
}
pub(crate) fn category(path: &str) -> (&'static str, &'static str) {
    let name = path
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if is_page(path) {
        return ("HTML 网页", "HTML page");
    }
    if name.starts_with(".env.")
        || matches!(
            name.as_str(),
            "nginx.conf" | "caddyfile" | "dockerfile" | "hosts"
        )
        || matches!(
            name.rsplit('.').next(),
            Some(
                "conf"
                    | "config"
                    | "cfg"
                    | "ini"
                    | "env"
                    | "yaml"
                    | "yml"
                    | "json"
                    | "toml"
                    | "xml"
                    | "properties"
            )
        )
    {
        return ("配置文件", "Configuration");
    }
    match name.rsplit('.').next() {
        Some("zip" | "gz" | "tar" | "7z" | "rar" | "jar") => ("归档文件", "Archive"),
        Some("sh" | "py" | "ps1" | "bat") => ("脚本文件", "Script"),
        _ => ("普通文件", "File"),
    }
}
pub(crate) fn validate_target(path: &str) -> Result<()> {
    ensure!(is_page(path), "内置测试页需要 .html 或 .htm 目标文件");
    validate_path(path)
}
pub(crate) fn validate_path(path: &str) -> Result<()> {
    ensure!(
        path.starts_with('/')
            && !path.chars().any(|c| c.is_control() || c == '\\')
            && path
                .split('/')
                .skip(1)
                .all(|part| !matches!(part, "" | "." | "..")),
        "请填写服务器上已有文件的完整绝对路径，不支持目录或相对路径"
    );
    Ok(())
}
async fn candidate(
    ssh: &ServerService,
    id: ServerId,
    src: &str,
    marker: Option<&str>,
) -> Result<String> {
    let html = match marker {
        Some(marker) => site::test_page(marker)?,
        None => snapshot(ssh, id, src)
            .await?
            .content
            .context("文件内容为空")?,
    };
    check_markup(&html)?;
    Ok(html)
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
        Self::preview(ssh, id, src, dst, None, None).await
    }
    pub async fn preview(
        ssh: &ServerService,
        id: ServerId,
        src: &str,
        dst: &str,
        test_id: Option<String>,
        verify_url: Option<String>,
    ) -> Result<Self> {
        if test_id.is_some() {
            ensure!(src.is_empty(), "请在测试页和源文件中选择一项");
            validate_target(dst)?
        } else {
            validate(src, dst)?
        }
        let verify_url = verify_url
            .as_deref()
            .map(site::address)
            .transpose()?
            .map(|url| url.to_string());
        let endpoint = endpoint(ssh, id).await?;
        let (previous, version) = if is_page(dst) {
            let original = snapshot(ssh, id, dst).await?;
            let html = candidate(ssh, id, src, test_id.as_deref()).await?;
            (original.version.sha256, site::digest(&html))
        } else {
            ensure!(
                verify_url.is_none(),
                "普通文件仅通过 SFTP 回读核对，不支持网页验证"
            );
            let session = server_session_key(id);
            let previous = ssh
                .sessions
                .publication_digest(&session, dst)
                .await
                .map_err(|e| anyhow::anyhow!("无法核对目标文件：{e}"))?;
            let version = ssh
                .sessions
                .publication_digest(&session, src)
                .await
                .map_err(|e| anyhow::anyhow!("无法核对源文件：{e}"))?;
            (previous, version)
        };
        ensure!(previous != version, "文件内容已一致，无需发布");
        Ok(Self {
            source: src.to_owned(),
            destination: dst.to_owned(),
            version,
            previous,
            endpoint,
            reviewed_identity: None,
            test_id,
            bundle: None,
            verify_url,
        })
    }
    pub async fn publish(&self, ssh: &ServerService, id: ServerId) -> Result<String> {
        if self.bundle.is_some() {
            return self.deploy_bundle(ssh, id).await;
        }
        if self.test_id.is_some() {
            validate_target(&self.destination)?
        } else {
            validate(&self.source, &self.destination)?
        }
        if let Some(url) = &self.verify_url {
            site::address(url)?;
        }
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
        if !is_page(&self.destination) {
            ensure!(
                self.verify_url.is_none(),
                "普通文件不支持网页验证，请重新核对"
            );
            ensure!(
                endpoint(ssh, id).await? == self.endpoint,
                "服务器身份或账户已改变，请重新核对"
            );
            let backup = folder
                .publish_file(name, &self.previous, &self.source, &self.version)
                .await?;
            return Ok(format!("已备份并替换文件，SFTP 回读一致\n{} → {}\nSHA-256 {}\n保留备份 {}\n仅替换文件，未执行、解压或重载服务。",self.source,self.destination,self.version,backup));
        }
        let old = snapshot(ssh, id, &self.destination).await?;
        let html = candidate(ssh, id, &self.source, self.test_id.as_deref()).await?;
        ensure!(
            site::digest(&html) == self.version && old.version.sha256 == self.previous,
            "文件版本与预览不一致，未替换目标"
        );
        ensure!(
            endpoint(ssh, id).await? == self.endpoint,
            "服务器身份或账户已改变，请重新核对"
        );
        match folder
            .save_edit(name, &old.version, &html, || Ok(()))
            .await?
        {
            EditResult::Saved { file, backup } => {
                ensure!(
                    file.version.sha256 == self.version,
                    "回读版本不一致，请检查备份 {backup}"
                );
                let report = match &self.verify_url {
                    Some(url) => site::verify(&folder, name, &old, &file, &backup, url).await?,
                    None => "未指定网页地址，未验证网站 HTTP 响应".to_string(),
                };
                Ok(format!(
                    "已替换并通过 SFTP 回读核验\n{}\nSHA-256 {}\n保留备份 {}\n{report}",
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
    fn file_publication_accepts_arbitrary_extensions_but_requires_real_paths() {
        for (src, dst) in [
            ("/staging/default.conf.new", "/etc/nginx/default.conf"),
            ("/tmp/secret", "/srv/.env"),
            ("/tmp/应用 1", "/app/server"),
            ("/build/tool.zip", "/srv/tool.zip"),
        ] {
            assert!(validate(src, dst).is_ok());
            assert!(validate_target(dst).is_err());
        }
        for bad in ["/srv/a", "/a//b", "/a/../x", "/tmp/", "relative", "/a\0b"] {
            assert!(validate(bad, "/srv/a").is_err());
        }
    }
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
