//! The stable feed is authoritative. A GitHub release is only a candidate,
//! never a trust root. A preview requires the same signature and installer
//! digest, a matching native tag, a prerelease version, and explicit opt-in.
use super::*;

const RELEASES: &str = "https://api.github.com/repos/npcxl/BLS-OPS/releases?per_page=30";

fn candidate(
    value: &serde_json::Value,
    newer_than: &Version,
) -> Option<(Version, &'static str, &'static str)> {
    let candidates = value.as_array()?;
    candidates
        .iter()
        .filter_map(|r| {
            if r["draft"] != false || r["prerelease"] != true {
                return None;
            }
            let tag = r["tag_name"].as_str()?;
            let (product, prefix, name) =
                NATIVE_CHANNELS.iter().find_map(|&(product, prefix)| {
                    tag.strip_prefix(prefix).map(|name| (product, prefix, name))
                })?;
            if name.len() > 80 {
                return None;
            }
            let version = Version::parse(name).ok()?;
            if version.pre.is_empty() || !version.build.is_empty() || version <= *newer_than {
                return None;
            }
            let assets = r["assets"].as_array()?;
            let setup = format!("{product}-{version}-{}-setup.exe", std::env::consts::ARCH);
            if ["windows-work.json", setup.as_str()]
                .iter()
                .all(|name| assets.iter().any(|v| v["name"] == *name))
            {
                Some((version, product, prefix))
            } else {
                None
            }
        })
        .max()
}

async fn preview(newer_than: &Version) -> Result<Option<Package>> {
    // Keep GitHub's API off the binary/redirect allowlist. Never use asset
    // URLs from this unsigned index; construct the native URL from SemVer.
    let mut response = rust_ops_common::network::apply(reqwest::Client::builder())
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(12))
        .user_agent(concat!("Airlock-Windows/", env!("CARGO_PKG_VERSION")))
        .build()?
        .get(RELEASES)
        .send()
        .await?
        .error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(bytes.len() + chunk.len() <= 2 * 1024 * 1024, "目录内容过大");
        bytes.extend_from_slice(&chunk);
    }
    let releases = serde_json::from_slice::<serde_json::Value>(&bytes)?;
    ensure!(releases.is_array(), "目录格式无效");
    let Some((version, product, prefix)) = candidate(&releases, newer_than) else {
        return Ok(None);
    };
    let url = format!(
        "https://github.com/npcxl/BLS-OPS/releases/download/{prefix}{version}/windows-work.json"
    );
    let data = fetch(&url, 128 * 1024, None).await?;
    let pkg = read_signed(&data, &public_key()?)?;
    ensure!(
        pkg.product == product && pkg.validate_for(true)? == version,
        "测试版版本与签名清单不匹配"
    );
    Ok(Some(pkg))
}

pub(super) async fn check(
    opt_in: bool,
    l: Language,
) -> Result<(Option<Package>, Option<&'static str>)> {
    let stable = verify_manifest(&fetch(FEED, 128 * 1024, None).await?)?;
    if !opt_in {
        return Ok((stable, None));
    }
    let current = Version::parse(env!("CARGO_PKG_VERSION"))?;
    let threshold = stable
        .as_ref()
        .map(|p| p.validate())
        .transpose()?
        .unwrap_or(current);
    match preview(&threshold).await {
        Ok(Some(pkg)) => Ok((
            Some(pkg),
            Some(l.pick("已验证测试版签名", "Verified preview signature")),
        )),
        Ok(None) => Ok((
            stable,
            Some(l.pick(
                "暂无更高版本的已签名测试包，已检查稳定版。",
                "No newer signed preview. Checked stable releases.",
            )),
        )),
        Err(_) => Ok((
            stable,
            Some(l.pick(
                "测试版目录或签名不可用，仅采用稳定版结果。",
                "Preview index or signature unavailable. Showing stable releases.",
            )),
        )),
    }
}

impl DesktopApp {
    pub(super) fn channel_controls(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let preview = self.config.ui.work.preview;
        let mut buttons = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(l.pick("更新渠道", "Update channel"));
        for (value, label) in [
            (false, l.pick("稳定版", "Stable")),
            (true, l.pick("测试版", "Preview")),
        ] {
            buttons = buttons.child(
                button(
                    &p,
                    if value == preview {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Secondary
                    },
                )
                .id(("work-channel", value as usize))
                .child(label)
                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                    if a.config.ui.work.preview == value {
                        return;
                    }
                    if a.workspace.native.updates.busy {
                        a.notify_error(a.lang().pick(
                            "请等待当前更新操作完成。",
                            "Wait for the current update operation to finish.",
                        ));
                        return;
                    }
                    a.config.ui.work.preview = value;
                    a.workspace.native.updates = Default::default();
                    a.persist_config();
                    cx.notify();
                })),
            );
        }
        div().flex().flex_col().gap(px(6.)).w_full().child(buttons)
            .child(crate::gpui_management::note(&p,if preview{
                l.pick("同时检查 GitHub 预发布。仅采用已签名的 Airlock Windows 安装包，测试版可能不稳定。","Also check GitHub prereleases. Only signed Airlock installers for Windows are eligible. Preview builds may be unstable.")
            }else{
                l.pick("仅检查已签名的正式版，不自动降级。","Only signed stable releases. No automatic downgrades.")
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_previews_to_newer_native_tags_with_both_assets() {
        let release = |v: &str| {
            serde_json::json!({
                "draft":false,"prerelease":true,"tag_name":format!("win-work-v{v}"),
                "assets":[{"name":"windows-work.json"},{"name":format!("bls-ops-windows-work-{v}-{}-setup.exe",std::env::consts::ARCH)}]
            })
        };
        let mut wrong = release("9.0.0-dev");
        wrong["tag_name"] = "v9.0.0-dev".into();
        let mut incomplete = release("8.0.0-dev");
        incomplete["assets"][0]["name"] = "latest.json".into();
        let mut draft = release("5.0.0-dev");
        draft["draft"] = true.into();
        let list = serde_json::json!([
            wrong,
            incomplete,
            draft,
            release("4.0.0"),
            release("3.0.0-dev.1"),
            release("3.0.0-dev.2")
        ]);
        assert_eq!(
            candidate(&list, &Version::new(2, 0, 0))
                .unwrap()
                .0
                .to_string(),
            "3.0.0-dev.2"
        );
        assert!(candidate(&list, &Version::new(3, 0, 0)).is_none());
    }
}
