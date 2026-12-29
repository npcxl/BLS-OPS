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
use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

mod channel;
mod diagnostics;

const FEED: &str =
    "https://raw.githubusercontent.com/npcxl/BLS-OPS/win-work-updates/airlock-windows.json";
const LEGACY_FEED: &str =
    "https://raw.githubusercontent.com/npcxl/BLS-OPS/win-work-updates/windows-work.json";
// Keep the existing feed for installed clients. Never accept a URL from a manifest.
const NATIVE_CHANNELS: [(&str, &str); 2] = [
    ("bls-ops-windows-work", "win-work-v"),
    ("airlock-windows", "airlock-win-v"),
];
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
    read_signed(body, &public_key()?)?.checked()
}
fn read_signed(body: &[u8], key: &PublicKey) -> Result<Package> {
    let envelope: Envelope = serde_json::from_slice(body)?;
    let payload = STANDARD.decode(envelope.payload)?;
    let signature = Signature::decode(std::str::from_utf8(&STANDARD.decode(envelope.signature)?)?)?;
    key.verify(&payload, &signature, false)?;
    Ok(serde_json::from_slice(&payload)?)
}
impl Package {
    fn tag_prefix(&self) -> Result<&'static str> {
        NATIVE_CHANNELS
            .iter()
            .find_map(|&(product, tag)| (product == self.product).then_some(tag))
            .context("与当前版本不兼容")
    }
    fn validate(&self) -> Result<Version> {
        self.validate_for(false)
    }
    fn validate_for(&self, preview: bool) -> Result<Version> {
        self.tag_prefix()?;
        ensure!(self.arch == std::env::consts::ARCH, "与当前版本不兼容");
        ensure!(
            (1..=MAX_BYTES).contains(&self.size)
                && self.sha256.len() == 64
                && self.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "安装包信息无效"
        );
        let v = Version::parse(&self.version)?;
        ensure!(
            (preview || v.pre.is_empty()) && v.build.is_empty(),
            "更新版本与所选渠道不符"
        );
        Ok(v)
    }
    fn checked(self) -> Result<Option<Self>> {
        let v = self.validate()?;
        Ok((v > Version::parse(env!("CARGO_PKG_VERSION"))?).then_some(self))
    }
    fn file(&self) -> String {
        format!("{}-{}-{}-setup.exe", self.product, self.version, self.arch)
    }
    fn url(&self) -> Result<String> {
        Ok(format!(
            "https://github.com/npcxl/BLS-OPS/releases/download/{}{}/{}",
            self.tag_prefix()?,
            self.version,
            self.file()
        ))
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
                "raw.githubusercontent.com"
                    | "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}
async fn fetch(url: &str, limit: usize, progress: Option<&AtomicUsize>) -> Result<Vec<u8>> {
    ensure!(allowed(&url::Url::parse(url)?), "无效的更新地址");
    let client = rust_ops_common::network::apply(reqwest::Client::builder())
        .https_only(true)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 5 && allowed(attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(if progress.is_some() {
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
    // A missing new feed is expected until the first bridge release. Never
    // retry with older metadata on a signature, integrity or transport error.
    if url == FEED && response.status() == reqwest::StatusCode::NOT_FOUND {
        ensure!(allowed(&url::Url::parse(LEGACY_FEED)?), "无效的更新地址");
        response = client
            .get(LEGACY_FEED)
            .send()
            .await
            .map_err(|_| anyhow!("无法访问更新服务"))?;
    }
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "未找到 Airlock Windows 更新清单或安装包"
    );
    ensure!(
        response.content_length().unwrap_or(0) <= limit as u64,
        "文件过大"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(chunk.len() <= limit - bytes.len(), "文件过大");
        bytes.extend_from_slice(&chunk);
        if let Some(counter) = progress {
            counter.store(bytes.len(), Ordering::Relaxed);
        }
    }
    Ok(bytes)
}

#[derive(Default)]
pub(crate) struct Updates {
    busy: bool,
    status: Option<&'static str>,
    package: Option<Package>,
    ready: Option<PathBuf>,
    progress: Option<Arc<AtomicUsize>>,
    preview_note: Option<&'static str>,
}
impl Updates {
    pub(crate) fn available(&self) -> bool {
        self.package.is_some()
    }
}

fn cached_installer(pkg: &Package) -> Result<PathBuf> {
    let dir = dirs::cache_dir()
        .context("no cache directory")?
        .join("BLS-OPS-Windows")
        .join("updates");
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(format!("{}-{}", pkg.sha256, pkg.file())))
}

// Keep this handle until CreateProcess succeeds. On Windows another process
// cannot swap out or modify the validated installer while it is open.
fn verified_file(path: &std::path::Path, pkg: &Package) -> Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(1);
    }
    let mut file = opts.open(path)?;
    ensure!(
        file.metadata()?.len() == pkg.size as u64,
        "installer size mismatch"
    );
    let mut data = Vec::new();
    (&mut file)
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut data)?;
    pkg.verify(&data)?;
    Ok(file)
}

async fn prepare(pkg: Package, counter: Arc<AtomicUsize>) -> Result<PathBuf> {
    let check = pkg.clone();
    let (path, ready) = tokio::task::spawn_blocking(move || -> Result<_> {
        let path = cached_installer(&check)?;
        let ready = verified_file(&path, &check).is_ok();
        Ok((path, ready))
    })
    .await??;
    if ready {
        return Ok(path);
    }
    let bytes = fetch(&pkg.url()?, pkg.size, Some(&counter)).await?;
    tokio::task::spawn_blocking(move || -> Result<_> {
        pkg.verify(&bytes)?;
        let temp = path.with_extension(format!("{}.part", uuid::Uuid::new_v4()));
        let mut file = std::fs::File::create_new(&temp)?;
        let result = file.write_all(&bytes).and_then(|_| file.sync_all());
        drop(file);
        if let Err(e) = result.and_then(|_| std::fs::rename(&temp, &path)) {
            let _ = std::fs::remove_file(temp);
            if verified_file(&path, &pkg).is_err() {
                return Err(e.into());
            }
        }
        Ok(path)
    })
    .await?
}

impl DesktopApp {
    #[cfg(windows)]
    pub(crate) fn start_update_checks(&self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        // Acknowledge the installation only after the GPUI window has rendered.
        if std::env::args_os()
            .nth(1)
            .is_some_and(|s| s == "--work-update-probe")
        {
            cx.on_next_frame(window, |_, _, _| {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::fs::File::create_new(exe.with_file_name(".work-ready"));
                }
            });
        }
        if std::env::args_os()
            .nth(1)
            .is_some_and(|s| s == "--work-rollback")
        {
            cx.on_next_frame(window, |a, _, _| {
                a.notify_error(a.lang().pick(
                    "新版启动失败，已恢复旧版。",
                    "Startup failed. The previous version has been restored.",
                ));
            });
        }
        if cfg!(debug_assertions)
            || std::env::var_os(rust_ops_common::paths::AppPaths::DATA_DIR_ENV).is_some()
        {
            return;
        }
        cx.spawn(async move |weak, cx| {
            let mut delay = 6;
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(delay))
                    .await;
                if weak
                    .update(cx, |a, cx| {
                        if a.workspace.native.updates.ready.is_none() {
                            a.check_work_update(cx)
                        }
                    })
                    .is_err()
                {
                    break;
                }
                delay = 6 * 60 * 60;
            }
        })
        .detach()
    }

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
        cx.notify();
        let preview = self.config.ui.work.preview;
        state.preview_note = None;
        let task = rt.spawn(channel::check(preview, l));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ =
                this.update(cx, |a, cx| {
                    let state = &mut a.workspace.native.updates;
                    state.busy = false;
                    match result {
                        Ok(Ok((package, note))) => {
                            state.preview_note = note;
                            state.package = package;
                            if state.package.is_some() {
                                a.download_work_update(cx);
                            } else {
                                state.status = Some(l.pick("已是最新版本", "Up to date"));
                            }
                        }
                        _ => state.status = Some(l.pick(
                            "未能获取有效的签名清单，请检查网络后重试。",
                            "Could not verify the update feed. Check your connection and retry.",
                        )),
                    };
                    cx.notify()
                });
        })
        .detach();
    }
    fn download_work_update(&mut self, cx: &mut Context<Self>) {
        let l = self.lang();
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let state = &mut self.workspace.native.updates;
        if state.busy {
            return;
        }
        let Some(pkg) = state.package.clone() else {
            return;
        };
        state.busy = true;
        state.ready = None;
        state.status = Some(l.pick("正在下载并校验…", "Downloading and verifying…"));
        let progress = Arc::new(AtomicUsize::new(0));
        state.progress = Some(progress.clone());
        let task = rt.spawn(prepare(pkg, progress));
        cx.spawn(async move |weak, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            if !weak
                .update(cx, |a, cx| {
                    let active = a.workspace.native.updates.progress.is_some();
                    if active
                        && a.settings_open
                        && a.settings_tab == crate::gpui_app::SettingsTab::Release
                    {
                        cx.notify()
                    }
                    active
                })
                .unwrap_or(false)
            {
                break;
            }
        })
        .detach();
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |a, cx| {
                let state = &mut a.workspace.native.updates;
                state.busy = false;
                state.progress = None;
                state.status = Some(if let Ok(Ok(path)) = result {
                    state.ready = Some(path);
                    l.pick(
                        "更新已就绪。重启会断开连接，历史和设置将保留。",
                        "Update ready. Restarting disconnects sessions and keeps your data.",
                    )
                } else {
                    l.pick(
                        "下载或校验失败，当前版本未变。",
                        "Download or verification failed. The current version is unchanged.",
                    )
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn update_blocked(&self, cx: &Context<Self>) -> bool {
        self.chat.any_active()
            || self.model.active_count() > 0
            || self.workspace.native.jobs.blocks_update()
            || self.workspace.native.data.sql_busy_for_deletion()
            || self.workspace.editors.has_drafts(None, None)
            || self.workspace.native.opskey.busy
            || self.server_busy
            || self.deletion.busy
            || self.workspace.loading.is_some()
            || self.chat.sessions.iter().any(|s| self.scheduling(s.id))
            || self.has_files()
            || !self.composer.read(cx).text().trim().is_empty()
    }

    fn install_work_update(&mut self, w: &mut gpui::Window, cx: &mut Context<Self>) {
        let l = self.lang();
        let blocked = l.pick(
            "请先处理未发送的草稿，并等待任务和保存完成。",
            "Finish pending drafts, tasks and saves before updating.",
        );
        if self.update_blocked(cx) {
            self.notify_error(blocked);
            return;
        }
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let state = &mut self.workspace.native.updates;
        if state.busy || !cfg!(windows) {
            return;
        }
        let (Some(pkg), Some(path)) = (state.package.clone(), state.ready.clone()) else {
            return;
        };
        state.busy = true;
        state.status = Some(l.pick("正在核对安装包…", "Verifying installer…"));
        cx.notify();
        let task = rt.spawn_blocking(move || verified_file(&path, &pkg).map(|file| (path, file)));
        let weak = cx.weak_entity();
        w.spawn(cx, async move |cx| {
            let result = task.await;
            let _ = cx.update(|w, cx| {
                let _ = weak.update(cx, |a, cx| {
                    a.workspace.native.updates.busy = false;
                    cx.notify();
                    if a.update_blocked(cx) {
                        a.workspace.native.updates.status = Some(blocked);
                        return;
                    }
                    if let Ok(Ok((path, _lock))) = result {
                        if std::process::Command::new(path)
                            .arg("/S")
                            .arg(format!("/WORKPID={}", std::process::id()))
                            .spawn()
                            .is_ok()
                        {
                            a.prepare_exit(w);
                            w.remove_window();
                            return;
                        }
                    }
                    let state = &mut a.workspace.native.updates;
                    state.ready = None;
                    state.status = Some(l.pick(
                        "校验或启动失败，请重新下载。",
                        "Could not verify or launch. Download again.",
                    ));
                });
            });
        })
        .detach();
    }

    pub(crate) fn update_controls(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let s = &self.workspace.native.updates;
        let mut ui = div()
            .flex()
            .flex_col()
            .items_start()
            .w_full()
            .gap(px(10.))
            .child(self.channel_controls(cx))
            .when_some(s.preview_note, |el, note| {
                el.child(crate::gpui_management::note(&p, note))
            })
            .when_some(s.status, |el, status| el.child(status));
        if let Some(pkg) = &s.package {
            ui = ui
                .child(format!(
                    "v{} · {:.1} MiB",
                    pkg.version,
                    pkg.size as f64 / 1048576.
                ))
                .child(rust_ops_ui::markdown_gpui::markdown_view(
                    &p,
                    if l == Language::En {
                        &pkg.notes_en
                    } else {
                        &pkg.notes_zh
                    },
                ));
            if let Some(progress) = &s.progress {
                let fraction = progress.load(Ordering::Relaxed) as f32 / pkg.size as f32;
                ui = ui
                    .child(
                        div().w_full().h(px(5.)).rounded_full().bg(p.hover).child(
                            div()
                                .h_full()
                                .rounded_full()
                                .w(gpui::relative(fraction))
                                .bg(p.accent),
                        ),
                    )
                    .child(format!("{:.0}%", 100. * fraction));
            }
            if !s.busy {
                let ready = s.ready.is_some();
                ui = ui.child(
                    button(&p, ButtonKind::Primary)
                        .id("install-work-update")
                        .child(if ready {
                            l.pick("重启并更新", "Restart and update")
                        } else {
                            l.pick("重新下载", "Retry download")
                        })
                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                            if ready {
                                a.install_work_update(w, cx)
                            } else {
                                a.download_work_update(cx)
                            }
                        })),
                );
            }
        }
        ui.when(!s.busy && s.ready.is_none(), |el| {
            el.child(
                button(&p, ButtonKind::Secondary)
                    .id("check-work-updates")
                    .child(l.pick("检查更新", "Check for updates"))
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
    fn only_newer_stable_native_releases() {
        let mut pkg = sample();
        pkg.version = env!("CARGO_PKG_VERSION").into();
        assert!(pkg.clone().checked().unwrap().is_none());
        pkg.version = "1.2.3-dev.1".into();
        assert!(pkg.checked().is_err());
        assert_eq!(sample().url().unwrap(), format!("https://github.com/npcxl/BLS-OPS/releases/download/win-work-v1.2.3/bls-ops-windows-work-1.2.3-{}-setup.exe",std::env::consts::ARCH));
    }

    #[test]
    fn airlock_uses_its_own_tag_and_installer() {
        let mut pkg = sample();
        pkg.product = "airlock-windows".into();
        pkg.validate().unwrap();
        assert_eq!(
            pkg.url().unwrap(),
            format!(
                "https://github.com/npcxl/BLS-OPS/releases/download/airlock-win-v1.2.3/airlock-windows-1.2.3-{}-setup.exe",
                std::env::consts::ARCH
            )
        );
    }

    fn check_artifacts(dir: PathBuf, key: PublicKey) {
        let body = std::fs::read(dir.join("windows-work.json")).unwrap();
        let pkg = read_signed(&body, &key).unwrap();
        assert_eq!(
            pkg.validate().unwrap().to_string(),
            env!("CARGO_PKG_VERSION")
        );
        verified_file(&dir.join(pkg.file()), &pkg).unwrap();
        let mut forged: serde_json::Value = serde_json::from_slice(&body).unwrap();
        forged["payload"] = serde_json::Value::String(STANDARD.encode(b"{}"));
        assert!(read_signed(&serde_json::to_vec(&forged).unwrap(), &key).is_err());
    }

    #[test]
    #[ignore = "requires the signed release artifact directory"]
    fn verify_release_artifacts() {
        check_artifacts(
            std::env::var_os("WORK_RELEASE_DIR").unwrap().into(),
            public_key().unwrap(),
        );
    }

    #[test]
    #[ignore = "requires an isolated Tauri signer test key and installer"]
    fn verify_local_fixture() {
        let dir = PathBuf::from(std::env::var_os("WORK_FIXTURE_DIR").unwrap());
        let encoded = std::fs::read_to_string(dir.join("test.key.pub")).unwrap();
        let decoded = STANDARD.decode(encoded.trim()).unwrap();
        let key = PublicKey::decode(std::str::from_utf8(&decoded).unwrap()).unwrap();
        assert!(verify_manifest(&std::fs::read(dir.join("windows-work.json")).unwrap()).is_err());
        check_artifacts(dir, key);
    }

    #[test]
    fn reject_modified_package() {
        let pkg = sample().checked().unwrap().unwrap();
        assert!(pkg.verify(b"MZdemo").is_ok());
        assert!(pkg.verify(b"MZDemo").is_err());
    }
}
