//! Registry browsing is explicit. A catalog listing never implies a connected tool.
use crate::mcp::McpServerConfig;
use crate::{
    gpui_app::{run_background, DesktopApp, SettingsTab},
    gpui_management::note,
};
use gpui::{div, prelude::*, px, ClickEvent, ClipboardItem, Context, Div, Entity, FontWeight};
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    text_input::{TextInput, TextInputEvent},
    theme::OpsPalette,
    widgets::{button, icon_button, ButtonKind},
};
use serde_json::Value;

struct Listing {
    choices: Vec<crate::mcp_market::Install>,
    name: String,
    description: String,
    version: String,
}
pub(crate) struct McpUi {
    pub query: Entity<TextInput>,
    entries: Vec<Listing>,
    results_for: Option<String>,
    pub local: Vec<McpServerConfig>,
    pub setup: crate::mcp_ui::Setup,
    error: bool,
    loading: bool,
    reading: bool,
    reload_pending: bool,
    runtimes: Vec<crate::mcp_market::Detected>,
    read_error: bool,
    expanded: Option<usize>,
}
impl McpUi {
    pub fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        let query = cx.new(|cx| TextInput::new("", false, p.fg.into(), p.text(13.), cx));
        cx.subscribe(&query, |app, _, event: &TextInputEvent, cx| {
            if matches!(event, TextInputEvent::Submit)
                && app.settings_open
                && app.settings_tab == SettingsTab::Market
            {
                app.search_registry(cx);
            }
        })
        .detach();
        Self {
            query,
            entries: vec![],
            results_for: None,
            local: vec![],
            setup: crate::mcp_ui::Setup::new(p, cx),
            error: false,
            loading: false,
            reading: false,
            reload_pending: false,
            runtimes: vec![],
            read_error: false,
            expanded: None,
        }
    }
}
fn listings(body: &Value) -> anyhow::Result<Vec<Listing>> {
    let rows = body["servers"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("missing servers"))?;
    Ok(rows
        .iter()
        .take(50)
        .filter_map(|item| {
            let entry = &item["server"];
            let name = entry["name"].as_str()?.trim();
            if name.is_empty() {
                return None;
            }
            Some(Listing {
                choices: crate::mcp_market::choices(entry),
                name: name.chars().take(220).collect(),
                description: entry["description"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(1500)
                    .collect(),
                version: entry["version"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(80)
                    .collect(),
            })
        })
        .collect())
}
async fn browse(query: &str) -> anyhow::Result<Vec<Listing>> {
    let mut url = reqwest::Url::parse("https://registry.modelcontextprotocol.io/v0.1/servers")?;
    url.query_pairs_mut()
        .append_pair("limit", "30")
        .append_pair("version", "latest");
    if !query.is_empty() {
        url.query_pairs_mut().append_pair("search", query);
    }
    let mut response = rust_ops_common::network::apply(reqwest::Client::builder())
        .timeout(std::time::Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()?
        .get(url)
        .header("Accept", "application/json")
        .send()
        .await?
        .error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(
            bytes.len() + chunk.len() <= 4 * 1024 * 1024,
            "catalog response too large"
        );
        bytes.extend_from_slice(&chunk);
    }
    listings(&serde_json::from_slice(&bytes)?)
}
impl DesktopApp {
    pub(crate) fn mcp_scope_label(&self, server: rust_ops_common::ids::ServerId) -> String {
        let l = self.lang();
        let state = &self.workspace.mcp;
        if state.reading {
            return l
                .pick("MCP · 正在读取工具目录", "MCP · Reading catalog")
                .into();
        }
        if state.read_error {
            return l
                .pick("MCP · 工具目录读取失败", "MCP · Cannot load catalog")
                .into();
        }
        let target = server.to_string();
        let count = state
            .local
            .iter()
            .filter(|s| crate::mcp_ui::allowed(s, &target))
            .flat_map(|s| s.tools.iter())
            .filter(|t| t.enabled)
            .count();
        format!(
            "MCP · {} {count}",
            l.pick("当前服务器可检索工具", "Tools available on this server")
        )
    }
    pub(crate) fn load_connections(&mut self, cx: &mut Context<Self>) {
        if self.workspace.mcp.reading {
            self.workspace.mcp.reload_pending = true;
            return;
        }
        self.workspace.mcp.reading = true;
        let store = self.store.clone();
        run_background(
            cx,
            async move { (crate::mcp::list_servers(&store), crate::mcp_market::scan()) },
            |app, (result, runtimes), cx| {
                let state = &mut app.workspace.mcp;
                state.runtimes = runtimes;
                state.reading = false;
                state.read_error = result.is_err();
                if let Ok(items) = result {
                    state.local = items;
                }
                if std::mem::take(&mut state.reload_pending) {
                    app.load_connections(cx);
                }
                cx.notify();
            },
        );
        cx.notify();
    }
    fn search_registry(&mut self, cx: &mut Context<Self>) {
        let m = &mut self.workspace.mcp;
        if m.loading {
            return;
        }
        let Some(handle) = self.runtime.handle() else {
            m.error = true;
            cx.notify();
            return;
        };
        let query = m.query.read(cx).text().trim().to_owned();
        m.loading = true;
        m.error = false;
        m.expanded = None;
        m.entries.clear();
        m.results_for = None;
        let input = query.clone();
        let task = handle.spawn(async move { browse(&input).await });
        run_background(cx, task, move |app, result, cx| {
            let m = &mut app.workspace.mcp;
            m.loading = false;
            match result {
                Ok(Ok(entries)) => {
                    m.entries = entries;
                    m.results_for = Some(query);
                }
                _ => m.error = true,
            }
            cx.notify();
        });
        cx.notify();
    }
    pub(crate) fn mcp_page(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let m = &self.workspace.mcp;
        let mut body = div().flex().flex_col().w_full().gap(px(12.));
        let mut bar = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(8.))
            .p(px(10.))
            .rounded_lg()
            .bg(p.surface2)
            .border_1()
            .border_color(p.hairline)
            .child(note(&p, l.pick("本机环境", "Runtimes")));
        for runtime in &m.runtimes {
            let color = if runtime.path.is_some() {
                p.success
            } else {
                p.fg_subtle
            };
            let detail = runtime.path.clone().unwrap_or_else(|| {
                l.pick("未找到，安装后刷新即可", "Missing. Install and refresh.")
                    .into()
            });
            bar = bar.child(
                div()
                    .id(format!("mcp-runtime-{}", runtime.name))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .rounded(px(6.))
                    .bg(p.surface1)
                    .px(px(8.))
                    .py(px(3.))
                    .text_size(p.text(12.))
                    .child(
                        if runtime.path.is_some() {
                            Icon::Check
                        } else {
                            Icon::Info
                        }
                        .tinted(12., color),
                    )
                    .child(runtime.name)
                    .when(runtime.path.is_none(), |b| {
                        b.text_color(p.fg_muted).child(l.pick("缺失", "missing"))
                    })
                    .tooltip(crate::gpui_chrome::hint(&p, &detail)),
            );
        }
        bar = bar.child(div().flex_1()).child(
            button(&p, ButtonKind::Ghost)
                .id("mcp-reload")
                .h(px(28.))
                .py(px(0.))
                .rounded(px(6.))
                .motion_icon(Icon::Refresh, 14., p.icon())
                .child(if m.reading {
                    l.pick("检测中…", "Scanning…")
                } else {
                    l.pick("刷新环境", "Refresh")
                })
                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.load_connections(cx))),
        );
        body = body.child(bar);
        if m.read_error {
            body = body.child(div().text_color(p.danger).child(l.pick(
                "读取本地连接失败，请刷新",
                "Could not load connections. Refresh to retry.",
            )));
        }
        if self.settings_tab == SettingsTab::Connections {
            return body.child(self.connections_ui(cx));
        }
        body = body
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(10.))
                            .h(px(34.))
                            .bg(p.surface1)
                            .border_1()
                            .border_color(p.line)
                            .rounded(px(6.))
                            .child(Icon::Search.tinted(14., p.fg_subtle))
                            .child(div().flex_1().min_w(px(0.)).child(m.query.clone())),
                    )
                    .child(
                        button(&p, ButtonKind::Primary)
                            .id("mcp-search")
                            .h(px(34.))
                            .py(px(0.))
                            .px(px(14.))
                            .child(if m.loading {
                                l.pick("搜索中…", "Searching…")
                            } else {
                                l.pick("搜索", "Search")
                            })
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.search_registry(cx)
                            })),
                    ),
            )
            .child(note(
                &p,
                l.pick(
                    "搜索词会发送至 MCP 官方目录。浏览不会安装或启动服务。",
                    "Queries go to the official MCP Registry. Browsing never installs or runs a service.",
                ),
            ));
        if m.error {
            body = body.child(div().text_color(p.danger).child(l.pick(
                "目录请求失败，请重新搜索。",
                "Registry unavailable. Search again to retry.",
            )));
        }
        if let Some(query) = &m.results_for {
            body = body.child(note(
                &p,
                format!(
                    "{} · {} {}",
                    if query.is_empty() {
                        "MCP Registry"
                    } else {
                        query
                    },
                    m.entries.len(),
                    l.pick("条结果", "results")
                ),
            ));
        } else if !m.loading {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .flex_col()
                    .gap(px(12.))
                    .py(px(65.))
                    .child(Icon::Network.tinted(32., p.fg_subtle))
                    .child("MCP Registry")
                    .child(note(
                        &p,
                        l.pick(
                            "直接搜索可浏览最新条目。",
                            "Search with an empty query to browse recent entries.",
                        ),
                    )),
            );
        }
        body.children(m.entries.iter().enumerate().map(|(index, item)| {
            let open = m.expanded == Some(index);
            let name = item.name.clone();
            let saved = m
                .local
                .iter()
                .find(|s| s.catalog_id.as_deref() == Some(&name))
                .map(|s| s.id.clone());
            let mut options = div().flex().flex_col().gap(px(8.));
            for (i, choice) in item.choices.iter().enumerate() {
                let entry = choice.clone();
                let title = name.clone();
                let saved = saved.clone();
                let remote = entry.address.starts_with("https:");
                let label = if saved.is_some() {
                    l.pick("管理连接", "Manage")
                } else if remote {
                    l.pick("配置连接", "Connect")
                } else {
                    l.pick("配置安装", "Set up install")
                };
                options = options.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .child(note(
                                    &p,
                                    format!("{} {}", entry.address, entry.args.join(" ")),
                                ))
                                .when(!entry.required.is_empty(), |v| {
                                    v.child(note(
                                        &p,
                                        format!(
                                            "{} {}",
                                            l.pick("需要填写", "Required"),
                                            entry.required.join(", ")
                                        ),
                                    ))
                                }),
                        )
                        .child(
                            button(&p, ButtonKind::Secondary)
                                .id(format!("configure-{index}-{i}"))
                                .child(label)
                                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                    if let Some(id) = &saved {
                                        a.edit_mcp(id, w, cx)
                                    } else {
                                        a.market_form(&title, &entry, w, cx)
                                    }
                                })),
                        ),
                );
            }
            if item.choices.is_empty() {
                options = options.child(note(
                    &p,
                    l.pick(
                        "目录未提供可直接安装的包或兼容地址，可手动配置。",
                        "No compatible endpoint or standalone package. Configure manually.",
                    ),
                ));
            }
            let no_target = item.choices.is_empty();
            let single =
                (item.choices.len() == 1).then(|| (item.name.clone(), item.choices[0].clone()));
            let configured = saved.is_some();
            let target = saved;
            div()
                .border_b_1()
                .border_color(p.hairline)
                .py(px(12.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            div()
                                .id(("mcp-result", index))
                                .cursor_pointer()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .items_center()
                                .gap(px(9.))
                                .motion_icon(
                                    if open { Icon::Down } else { Icon::Next },
                                    15.,
                                    p.icon(),
                                )
                                .child(
                                    div()
                                        .min_w(px(0.))
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(item.name.clone()),
                                )
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.workspace.mcp.expanded = (!open).then_some(index);
                                    cx.notify();
                                })),
                        )
                        .child(note(&p, item.version.clone()))
                        .child(
                            button(&p, ButtonKind::Secondary)
                                .id(("mcp-setup", index))
                                .child(if configured {
                                    l.pick("管理", "Manage")
                                } else if no_target {
                                    l.pick("手动添加", "Manual")
                                } else if item.choices[0].address.starts_with("https:") {
                                    l.pick("接入", "Connect")
                                } else {
                                    l.pick("下载", "Download")
                                })
                                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                    if let Some(id) = &target {
                                        a.edit_mcp(id, w, cx);
                                        return;
                                    }
                                    if no_target {
                                        a.select_management_tab(SettingsTab::Connections, cx);
                                        return;
                                    }
                                    if let Some((name, entry)) = &single {
                                        a.market_form(name, entry, w, cx);
                                        return;
                                    }
                                    a.workspace.mcp.expanded = (!open).then_some(index);
                                    cx.notify()
                                })),
                        )
                        .child(
                            icon_button(&p)
                                .id(("mcp-copy", index))
                                .motion_icon(Icon::Copy, 14., p.icon())
                                .tooltip(crate::gpui_chrome::hint(
                                    &p,
                                    l.pick("复制名称", "Copy name"),
                                ))
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(name.clone()))
                                }),
                        ),
                )
                .child(note(&p, item.description.clone()).when(!open, |b| b.truncate()))
                .when(open, |v| v.child(options))
        }))
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn registry_skips_incomplete_records() {
        let items = super::listings(
            &serde_json::json!({"servers":[{},{"server":{"name":"org/item","version":"2"}}]}),
        )
        .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "org/item");
        assert!(super::listings(&serde_json::json!({})).is_err());
    }
}
