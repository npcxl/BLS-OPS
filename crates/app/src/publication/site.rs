//! Optional verification of a URL explicitly supplied for this deployment.
use anyhow::{ensure, Context, Result};
use reqwest::Url;
use rust_ops_ssh::{EditResult, RemoteFileContent, TransferFolder, MAX_EDIT_BYTES};
use sha2::{Digest, Sha256};
use std::time::Duration;

pub(super) fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

pub(super) fn address(raw: &str) -> Result<Url> {
    let url = Url::parse(raw.trim()).context("请填写完整的网页地址")?;
    ensure!(
        matches!(url.scheme(), "https" | "http")
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "只接受没有账号、密码、查询参数和片段的 HTTP 或 HTTPS 网页地址"
    );
    Ok(url)
}
async fn check(url: &str, expected: &str) -> Result<()> {
    let endpoint = address(url)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut response = client
        .get(endpoint)
        .header("Cache-Control", "no-cache")
        .header("Accept-Encoding", "identity")
        .send()
        .await?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "网页返回 HTTP {}",
        response.status().as_u16()
    );
    let mut hash = Sha256::new();
    let mut size = 0;
    while let Some(bytes) = response.chunk().await? {
        size += bytes.len() as u64;
        ensure!(size <= MAX_EDIT_BYTES, "网页内容超过已核对的大小限制");
        hash.update(bytes);
    }
    ensure!(
        format!("{:x}", hash.finalize()) == expected,
        "网页内容与计划版本不一致"
    );
    Ok(())
}

/// Only emitted by the post-write HTTP check. Never infer recovery from server text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Recovery {
    Verified,
    NeedsReview,
}
#[derive(Debug, thiserror::Error)]
#[error("网站验证失败，{reason}\n{detail}\n旧版备份 {backup}")]
pub(crate) struct VerificationFailure {
    pub recovery: Recovery,
    pub reason: String,
    pub detail: String,
    pub backup: String,
}
pub(super) async fn verify(
    folder: &TransferFolder,
    name: &str,
    previous: &RemoteFileContent,
    current: &RemoteFileContent,
    backup: &str,
    url: &str,
) -> Result<String> {
    let error = match check(url, &current.version.sha256).await {
        Ok(()) => return Ok(format!("HTTP 200 · 网页内容与发布版本一致\n{url}")),
        Err(e) => e,
    };
    // Always use the exact version just published as the precondition for rollback.
    // A concurrent edit must never be overwritten by a stale failure handler.
    let old = previous
        .content
        .as_deref()
        .context("缺少旧版内容，未执行恢复")?;
    let mut recovery = Recovery::NeedsReview;
    let status = match folder
        .save_edit(name, &current.version, old, || Ok(()))
        .await
    {
        Ok(EditResult::Saved { file, .. }) if file.version.sha256 == previous.version.sha256 => {
            recovery = Recovery::Verified;
            "已恢复旧版并通过 SFTP 回读".to_string()
        }
        Ok(EditResult::Conflict(_)) => "文件已被其他操作修改，未覆盖当前文件".to_string(),
        Ok(EditResult::Saved { .. }) => "恢复后版本不匹配，请人工核对".to_string(),
        Err(e) => format!("无法确认恢复结果，{e:#}"),
    };
    Err(VerificationFailure {
        recovery,
        reason: error.to_string(),
        detail: status,
        backup: backup.to_owned(),
    }
    .into())
}

pub(super) fn test_page(marker: &str) -> Result<String> {
    let id = uuid::Uuid::parse_str(marker).context("测试页标识无效")?;
    Ok(format!(
        r#"<!doctype html>
<html lang="zh-CN"><head><meta charset="UTF-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Work · 发布验证</title>
<style>
html{{color-scheme:light dark}}body{{margin:0;display:grid;place-items:center;min-height:100vh;font:16px system-ui;background:#f3f6fa;color:#142032}}
main{{background:#fff;border:1px solid #dbe3ee;border-radius:22px;padding:clamp(20px,5vw,52px);max-width:78vw}}
small{{letter-spacing:.14em;font-weight:600;color:#187654}}h1{{margin:16px 0 6px;font-size:clamp(24px,5vw,38px)}}p{{color:#607084;line-height:1.6}}code{{overflow-wrap:anywhere}}
@media(prefers-color-scheme:dark){{body{{background:#10151e;color:#f4f7fb}}main{{background:#1a222f;border-color:#293649}}p{{color:#afbbcc}}small{{color:#73d3ad}}}}
</style></head><body><main><small>WORK / HTML</small><h1>静态页面发布测试</h1><p>将下方版本标识与 Work 任务记录对照，确认浏览器加载的页面。</p><code>{id}</code></main></body></html>"#
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_page_is_reproducible_and_has_no_remote_assets() {
        let tag = uuid::Uuid::new_v4().to_string();
        let page = test_page(&tag).unwrap();
        assert!(page.contains(&tag) && !page.contains("<script") && !page.contains("http:"));
        assert_eq!(digest(&page), digest(&test_page(&tag).unwrap()));
        assert!(test_page("<script>").is_err());
        assert!(address("file:///tmp/test.html").is_err());
        assert!(address("https://user:token@example.org/").is_err());
        assert!(address("https://example.org/?token=x").is_err());
    }
    #[tokio::test]
    async fn only_matching_content_with_200_is_valid() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for status in ["200 OK", "200 OK", "302 Found"] {
                let (mut conn, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 2048];
                let _ = conn.read(&mut buf).await.unwrap();
                conn.write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Length: 4\r\nConnection: close\r\n\r\nwork"
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            }
        });
        check(&url, &digest("work")).await.unwrap();
        assert!(check(&url, &digest("other")).await.is_err());
        assert!(check(&url, &digest("work")).await.is_err());
        server.await.unwrap();
    }
}
