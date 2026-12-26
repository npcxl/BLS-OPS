//! Native Work never consumes the Tauri installer feed. The shared public
//! verification key authenticates the manifest, including its package digest.
use crate::gpui_app::DesktopApp;
use anyhow::{anyhow, ensure, Context as _, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use gpui::{div, prelude::*, px, ClickEvent, Context, Div};
use minisign_verify::{PublicKey, Signature};
use rust_ops_ui::{
    theme::Language,
    widgets::{button, ButtonKind},
};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{io::Write, path::PathBuf, time::Duration};

const FEED: &str = "https://github.com/npcxl/BLS-OPS/releases/latest/download/windows-work.json";
const MAX_BYTES: usize = 256 * 1024 * 1024;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    payload: String,
    signature: String,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    product: String,
    version: String,
    arch: String,
    sha256: String,
    size: usize,
    notes_zh: String,
    notes_en: String,
}

fn public_key() -> Result<PublicKey> {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../../src-tauri/tauri.conf.json"))?;
    let key = config["plugins"]["updater"]["pubkey"]
        .as_str()
        .context("缺少更新公钥")?;
    Ok(PublicKey::decode(std::str::from_utf8(
        &STANDARD.decode(key)?,
    )?)?)
}
fn verify_manifest(body: &[u8]) -> Result<Option<Package>> {
    let envelope: Envelope = serde_json::from_slice(body)?;
    let payload = STANDARD.decode(envelope.payload)?;
    let signature = Signature::decode(std::str::from_utf8(&STANDARD.decode(envelope.signature)?)?)?;
    public_key()?.verify(&payload, &signature, false)?;
    let pkg: Package = serde_json::from_slice(&payload)?;
    pkg.checked()
}
impl Package {
    fn checked(self) -> Result<Option<Self>> {
        ensure!(
            self.product == "bls-ops-windows-work" && self.arch == std::env::consts::ARCH,
            "不匹配当前原生客户端"
        );
        ensure!(
            (1..=MAX_BYTES).contains(&self.size)
                && self.sha256.len() == 64
                && self.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "安装包信息无效"
        );
        let v = Version::parse(&self.version)?;
        ensure!(v.pre.is_empty() && v.build.is_empty(), "仅支持正式发布版本");
        Ok((v > Version::parse(env!("CARGO_PKG_VERSION"))?).then_some(self))
    }
    fn file(&self) -> String {
        format!(
            "bls-ops-windows-work-{}-{}-setup.exe",
            self.version, self.arch
        )
    }
    fn url(&self) -> String {
        format!(
            "https://github.com/npcxl/BLS-OPS/releases/download/v{}/{}",
            self.version,
            self.file()
        )
    }
    fn verify(&self, data: &[u8]) -> Result<()> {
        ensure!(
            data.len() == self.size
                && data.starts_with(b"MZ")
                && format!("{:x}", Sha256::digest(data)).eq_ignore_ascii_case(&self.sha256),
            "安装包校验失败"
        );
        Ok(())
    }
}
fn allowed(url: &url::Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}
async fn fetch(url: &str, limit: usize) -> Result<Vec<u8>> {
    ensure!(allowed(&url::Url::parse(url)?), "无效的更新地址");
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 5 && allowed(attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(if limit == MAX_BYTES {
            240
        } else {
            25
        }))
        .build()?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| anyhow!("无法访问更新服务"))?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "未找到 Windows Work 更新清单或安装包"
    );
    ensure!(
        response.content_length().unwrap_or(0) <= limit as u64,
        "文件过大"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(chunk.len() <= limit - bytes.len(), "文件过大");
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[derive(Default)]
pub(crate) struct Updates {
    busy: bool,
    status: Option<&'static str>,
    package: Option<Package>,
}
impl DesktopApp {
    fn check_work_update(&mut self, cx: &mut Context<Self>) {
        let l = self.lang();
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let state = &mut self.workspace.native.updates;
        if state.busy {
            return;
        }
        state.busy = true;
        state.status = Some(l.pick("正在检查更新…", "Checking…"));
        state.package = None;
        cx.notify();
        let task = rt.spawn(async {
            let bytes = fetch(FEED, 128 * 1024).await?;
            verify_manifest(&bytes)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |a, cx| {
                let state = &mut a.workspace.native.updates;
                state.busy = false;
                state.status = Some(match result {
                    Ok(Ok(Some(pkg))) => {
                        state.package = Some(pkg);
                        l.pick("有新版本 · 签名已验证", "Signed update available")
                    }
                    Ok(Ok(None)) => l.pick("已是最新版本", "Up to date"),
                    _ => l.pick(
                        "未取得有效签名的原生版更新，请检查网络或稍后重试。",
                        "No verified native update feed. Check the network or try later.",
                    ),
                });
                cx.notify()
            });
        })
        .detach();
    }
    fn download_work_update(&mut self, pkg: Package, directory: PathBuf, cx: &mut Context<Self>) {
        let l = self.lang();
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let state = &mut self.workspace.native.updates;
        if state.busy {
            return;
        }
        state.busy = true;
        state.status = Some(l.pick("正在下载并校验…", "Downloading and verifying…"));
        cx.notify();
        let task = rt.spawn(async move {
            let bytes = fetch(&pkg.url(), MAX_BYTES).await?;
            tokio::task::spawn_blocking(move || -> Result<()> {
                pkg.verify(&bytes)?;
                let path = directory.join(pkg.file());
                let mut file = std::fs::File::create_new(&path)?;
                if let Err(error) = file.write_all(&bytes).and_then(|_| file.sync_all()) {
                    drop(file);
                    let _ = std::fs::remove_file(path);
                    return Err(error.into());
                }
                Ok(())
            })
            .await?
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |a, cx| {
                let state = &mut a.workspace.native.updates;
                state.busy = false;
                state.status = Some(if matches!(result, Ok(Ok(()))) {
                    state.package = None;
                    l.pick(
                        "已校验并保存，请关闭 Work 后手动安装。",
                        "Verified and saved. Close Work before installing.",
                    )
                } else {
                    l.pick(
                        "下载、校验或保存失败。请检查网络及目录中是否有同名文件。",
                        "Could not verify or save. Check connectivity and existing files.",
                    )
                });
                cx.notify()
            });
        })
        .detach();
    }
    pub(crate) fn update_controls(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let state = &self.workspace.native.updates;
        let mut ui = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(10.))
            .when_some(state.status, |el, s| el.child(s));
        if let Some(pkg) = &state.package {
            ui = ui
                .child(format!(
                    "v{} · {:.1} MiB",
                    pkg.version,
                    pkg.size as f64 / 1048576.
                ))
                .child(if l == Language::En {
                    pkg.notes_en.clone()
                } else {
                    pkg.notes_zh.clone()
                });
            if !state.busy {
                let pkg = pkg.clone();
                ui = ui.child(
                    button(&p, ButtonKind::Primary)
                        .id("save-work-update")
                        .child(l.pick("选择下载目录", "Choose download folder"))
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            if a.workspace.native.updates.busy {
                                return;
                            }
                            let pkg = pkg.clone();
                            let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                                files: false,
                                directories: true,
                                multiple: false,
                                prompt: None,
                            });
                            cx.spawn(async move |this, cx| {
                                if let Ok(Ok(Some(mut paths))) = picker.await {
                                    if let Some(dir) = paths.pop() {
                                        let _ = this.update(cx, |a, cx| {
                                            a.download_work_update(pkg, dir, cx)
                                        });
                                    }
                                }
                            })
                            .detach()
                        })),
                );
            }
        }
        ui.when(!state.busy, |el| {
            el.child(
                button(&p, ButtonKind::Secondary)
                    .id("check-work-updates")
                    .child(l.pick("检查原生版更新", "Check for native updates"))
                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.check_work_update(cx))),
            )
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Package {
        Package {
            product: "bls-ops-windows-work".into(),
            version: "1.2.3".into(),
            arch: std::env::consts::ARCH.into(),
            sha256: format!("{:x}", Sha256::digest(b"MZdemo")),
            size: 6,
            notes_zh: String::new(),
            notes_en: String::new(),
        }
    }
    #[test]
    fn reject_unsigned_and_cross_product_updates() {
        public_key().unwrap();
        assert!(verify_manifest(br#"{"payload":"e30=","signature":""}"#).is_err());
        let mut other = sample();
        other.product = "BLS-OPS".into();
        assert!(other.checked().is_err());
        let mut older = sample();
        older.version = "0.0.1".into();
        assert!(older.checked().unwrap().is_none());
        let mut arm = sample();
        arm.arch = "another".into();
        assert!(arm.checked().is_err());
        assert!(!allowed(
            &url::Url::parse("https://github.com.other.invalid/my.exe").unwrap()
        ));
    }
    #[test]
    fn reject_modified_package() {
        let pkg = sample().checked().unwrap().unwrap();
        assert!(pkg.verify(b"MZdemo").is_ok());
        assert!(pkg.verify(b"MZDemo").is_err());
    }
}
