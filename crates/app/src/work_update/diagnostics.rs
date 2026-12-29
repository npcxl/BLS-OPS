//! Offline diagnostics use an allowlist. Never include free-form messages,
//! user paths, environment variables, connection IDs or request/response text.
use super::*;
use crate::gpui_app::run_background;
use flate2::{write::GzEncoder, Compression};
use rust_ops_common::{
    events::NoticeLevel,
    logging::{DEFAULT_LOG_FILE, DEFAULT_MAX_LOG_BYTES},
};
use serde_json::{json, Value};
use std::{collections::VecDeque, fs::File, path::Path};

const MAX_ENTRIES: usize = 2500;

fn entry(line: &str) -> Option<Value> {
    let (timestamp, rest) = line.strip_prefix('[')?.split_once("] ")?;
    let ts = chrono::NaiveDateTime::parse_from_str(timestamp, "%Y-%m-%d %H:%M:%S%.3f").ok()?;
    let (level, details) = rest.split_once(' ')?;
    if !matches!(level, "WARN" | "ERROR" | "INFO" | "DEBUG" | "TRACE") {
        return None;
    }
    let (module, message) = details.trim_start().split_once(": ")?;
    let component = match module.split("::").next()? {
        "rust_ops_ai" => "model",
        "rust_ops_ssh" => "ssh",
        "rust_ops_storage" => "storage",
        "rust_ops_agent" => "agent",
        "rust_ops_common" => "core",
        "rust_ops_app" if module.contains("mcp") => "mcp",
        "rust_ops_app" if module.contains("update") => "updater",
        "rust_ops_app" | "bls_ops_windows" => "work",
        other if other.starts_with("gpui") => "ui",
        _ => "other",
    };
    // Only predefined event codes are emitted. Continuation lines are ignored.
    let lower = message.to_ascii_lowercase();
    let signal = [
        ("timeout", &["timeout", "timed out", "超时"][..]),
        ("authentication", &["unauthorized", "401", "认证失败"]),
        ("permission", &["permission", "forbidden", "403", "权限"]),
        ("network", &["connection", "connect", "dns", "断开", "网络"]),
        ("rate_limit", &["rate limit", "429", "限流"]),
        ("invalid_data", &["parse", "invalid", "格式", "解析"]),
        ("cancel", &["cancel", "取消"]),
        ("start", &["启动", "开始", "started"]),
        ("finish", &["完成", "finished"]),
    ]
    .into_iter()
    .find_map(|(code, terms)| terms.iter().any(|s| lower.contains(s)).then_some(code))
    .unwrap_or("event");
    Some(
        json!({"at":ts.format("%Y-%m-%d %H:%M:%S").to_string(),"severity":level,"component":component,"event":signal}),
    )
}
fn export(dir: &Path, destination: &Path) -> Result<usize> {
    let mut events = VecDeque::new();
    for name in [format!("{DEFAULT_LOG_FILE}.1"), DEFAULT_LOG_FILE.to_owned()] {
        let path = dir.join(name);
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        if !meta.is_file() || meta.is_symlink() {
            continue;
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(DEFAULT_MAX_LOG_BYTES)
            .read_to_end(&mut bytes)?;
        for item in String::from_utf8_lossy(&bytes).lines().filter_map(entry) {
            if events.len() == MAX_ENTRIES {
                events.pop_front();
            }
            events.push_back(item);
        }
    }
    let count = events.len();
    let report = json!({
        "format":"airlock-diagnostics-v1",
        "version":env!("CARGO_PKG_VERSION"),
        "platform":std::env::consts::OS,
        "architecture":std::env::consts::ARCH,
        "debug":cfg!(debug_assertions),
        "entries":events
    });
    let mut compressed = GzEncoder::new(Vec::new(), Compression::fast());
    serde_json::to_writer(&mut compressed, &report)?;
    let data = compressed.finish()?;
    let mut file = File::create_new(destination)?;
    file.write_all(&data)?;
    file.sync_all()?;
    Ok(count)
}
impl DesktopApp {
    pub(crate) fn diagnostic_controls(&self, cx: &mut Context<Self>) -> Div {
        let l = self.lang();
        let p = self.palette();
        div().flex().flex_col().gap(px(6.)).pb(px(12.)).border_b_1().border_color(p.hairline)
            .child(div().flex().items_center().flex_wrap().gap(px(8.))
                .child(div().flex_1().font_weight(gpui::FontWeight::SEMIBOLD).child(l.pick("诊断日志","Diagnostics")))
                .child(button(&p,ButtonKind::Secondary).id("export-diagnostics")
                    .child(l.pick("导出脱敏日志","Export redacted logs"))
                    .on_click(cx.listener(|a,_:&ClickEvent,_,cx|a.export_diagnostics(cx)))))
            .child(crate::gpui_management::note(&p,l.pick(
                "仅导出版本、系统类型和最近 2,500 条日志的时间、级别、模块与事件分类。压缩包不含原文、地址、路径或对话，仅保存在本机。",
                "Exports version, OS and up to 2,500 recent log timestamps, levels, components and event categories. No raw text, addresses, paths or chats. Saved locally.")))
    }
    fn export_diagnostics(&self, cx: &mut Context<Self>) {
        let l = self.lang();
        let Some(dir) = dirs::download_dir().or_else(dirs::home_dir) else {
            self.notify_error(l.pick("未找到下载目录。", "Downloads folder unavailable."));
            return;
        };
        let logs = self.paths.log_dir();
        let name = format!(
            "Airlock-{}.json.gz",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let picker = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |weak, cx| {
            let picked = picker.await;
            let _ = weak.update(cx, |a, cx| match picked {
                Ok(Ok(Some(file))) => run_background(
                    cx,
                    async move { export(&logs, &file) },
                    move |a, result, _| match result {
                        Ok(n) => {
                            let message = if l == Language::En {
                                format!("Exported {n} diagnostic entries locally")
                            } else {
                                format!("已导出 {n} 条脱敏诊断记录到本机")
                            };
                            a.runtime.events().notify(NoticeLevel::Success, message);
                        }
                        Err(_) => a.notify_error(l.pick(
                            "导出失败，请选择新的文件名并检查写入权限。",
                            "Export failed. Use a new filename in a writable directory.",
                        )),
                    },
                ),
                Ok(Ok(None)) => (),
                _ => a.notify_error(
                    l.pick("无法打开保存对话框。", "Could not open the save dialog."),
                ),
            });
        })
        .detach()
    }
}
#[test]
fn bundle_never_contains_original_content_or_overwrites_files() {
    let folder = tempfile::tempdir().unwrap();
    let input = folder.path().join(DEFAULT_LOG_FILE);
    std::fs::write(&input,"[2026-12-29 02:03:04.002] WARN  rust_ops_ssh: timeout at ssh://user@host.invalid password=fixture-secret\nprivate text\n").unwrap();
    let out = folder.path().join("sample.json.gz");
    assert_eq!(export(folder.path(), &out).unwrap(), 1);
    assert!(export(folder.path(), &out).is_err());
    let reader = flate2::read::GzDecoder::new(File::open(out).unwrap());
    let report: Value = serde_json::from_reader(reader).unwrap();
    assert_eq!(report["entries"][0]["event"], "timeout");
    for word in [
        "host.invalid",
        "fixture-secret",
        "private text",
        "password",
        "user@",
    ] {
        assert!(!report.to_string().contains(word));
    }
}
