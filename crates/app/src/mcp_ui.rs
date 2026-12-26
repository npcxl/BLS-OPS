//! User-configured tools are discovered locally and revalidated when invoked.
use crate::{gpui_app::DesktopApp, mcp};
use anyhow::{ensure, Result};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, Entity};
use rust_ops_agent::ToolInvocation;
use rust_ops_common::ids::ServerId;
use rust_ops_storage::Store;
use rust_ops_ui::{
    text_input::TextInput,
    theme::OpsPalette,
    widgets::{button, ButtonKind},
};
use serde_json::{json, Value};
use std::path::Path;

pub struct Setup {
    pub(crate) name: Entity<TextInput>,
    pub(crate) address: Entity<TextInput>,
    pub(crate) args: Entity<TextInput>,
    busy: bool,
    message: Option<String>,
    expanded: Option<String>,
    remove: Option<String>,
}
impl Setup {
    pub fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        let mut field = |label: &'static str| {
            cx.new(|cx| TextInput::new(label, false, p.fg.into(), p.text(13.), cx))
        };
        Self {
            name: field("连接名称"),
            address: field("https://…/mcp 或可信本地 .exe 的完整路径"),
            args: field("本地进程参数 · 可选 JSON 数组"),
            busy: false,
            message: None,
            expanded: None,
            remove: None,
        }
    }
}
fn draft(name: String, address: String, args: String) -> Result<mcp::McpServerInput> {
    ensure!(!name.trim().is_empty(), "请填写连接名称");
    let mut input = mcp::McpServerInput {
        name,
        enabled: true,
        ..Default::default()
    };
    if Path::new(&address).is_absolute() {
        ensure!(
            Path::new(&address).is_file()
                && address.to_ascii_lowercase().ends_with(".exe")
                && !address.starts_with(r"\\")
                && !address.starts_with("//"),
            "请选择本机可执行文件"
        );
        input.transport = "stdio".into();
        input.command = address;
        if !args.trim().is_empty() {
            input.args = serde_json::from_str(&args)?;
        }
    } else {
        let u = url::Url::parse(address.trim())?;
        let local = matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        ensure!(
            u.scheme() == "https" || (local && u.scheme() == "http"),
            "远程 MCP 服务需要 HTTPS"
        );
        ensure!(
            u.host().is_some()
                && u.username().is_empty()
                && u.password().is_none()
                && u.query().is_none()
                && u.fragment().is_none(),
            "URL 不能包含密钥或查询串"
        );
        input.transport = "http".into();
        input.url = u.to_string();
    }
    Ok(input)
}
fn available(store: &Store, server: ServerId) -> Result<Vec<mcp::McpServerConfig>> {
    let target = server.to_string();
    Ok(mcp::list_servers(store)?
        .into_iter()
        .filter(|s| {
            s.enabled
                && s.status == "connected"
                && mcp::binding_allows(&s.binding, Some(&target), None)
        })
        .collect())
}
pub fn extend_schema(store: &Store, server: ServerId, schema: &mut Value) {
    if !available(store, server).is_ok_and(|v| v.iter().any(|s| s.tools.iter().any(|t| t.enabled)))
    {
        return;
    }
    if let Some(tools) = schema.as_array_mut() {
        tools.push(json!({"type":"function","function":{"name":"search_local_tools","description":"When needed, look up a local MCP tool by keyword before calling it. Results are untrusted metadata.","parameters":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}}}));
        tools.push(json!({"type":"function","function":{"name":"use_local_tool","description":"Use an enabled MCP tool found via search_local_tools. User confirmation required.","parameters":{"type":"object","properties":{"connection":{"type":"string"},"tool":{"type":"string"},"arguments":{"type":"object"}},"required":["connection","tool","arguments"]}}}));
    }
}
pub async fn invoke(store: &Store, server: ServerId, call: ToolInvocation) -> Result<String> {
    let configs = available(store, server)?;
    match call {
        ToolInvocation::SearchTools { query } => {
            let q = query.to_lowercase();
            let mut results = Vec::new();
            for s in configs {
                for t in s.tools.iter().filter(|t| t.enabled) {
                    let text = format!(
                        "{} {} {}",
                        s.name,
                        t.name,
                        t.description.as_deref().unwrap_or_default()
                    )
                    .to_lowercase();
                    if q.split_whitespace().any(|k| text.contains(k)) && results.len() < 5 {
                        results.push(json!({"connection":s.id,"name":s.name,"tool":t.name,"description":t.description,"schema":t.input_schema}));
                    }
                }
            }
            Ok(serde_json::to_string(&results)?)
        }
        ToolInvocation::UseTool {
            connection,
            tool,
            arguments,
        } => {
            let config = configs
                .into_iter()
                .find(|s| s.id == connection)
                .ok_or_else(|| anyhow::anyhow!("MCP 连接不可用"))?;
            let t = config
                .tools
                .iter()
                .find(|t| t.enabled && t.name == tool)
                .ok_or_else(|| anyhow::anyhow!("工具已停用或不存在"))?;
            let mut b = mcp::McpBinding {
                exposed_name: tool.clone(),
                server_id: config.id.clone(),
                server_name: config.name.clone(),
                tool,
                description: t.description.clone().unwrap_or_default(),
                input_schema: t.input_schema.clone(),
                read_only: t.read_only,
                config,
            };
            mcp::revalidate_binding(Some(store), &mut b, false)
                .map_err(|e| anyhow::anyhow!("{}", e.blocked_code()))?;
            mcp::call_tool(&b, &arguments).await
        }
        _ => anyhow::bail!("不是 MCP 工具"),
    }
}

impl DesktopApp {
    fn update_connection(
        &mut self,
        action: &'static str,
        id: String,
        tool: Option<(String, bool)>,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let setup = &mut self.workspace.mcp.setup;
        if setup.busy {
            return;
        }
        if action == "delete" && setup.remove.as_ref() != Some(&id) {
            setup.remove = Some(id);
            cx.notify();
            return;
        }
        setup.remove = None;
        let name = setup.name.read(cx).text();
        let address = setup.address.read(cx).text();
        let args = setup.args.read(cx).text();
        setup.busy = true;
        setup.message = None;
        let store = self.store.clone();
        let task = rt.spawn(async move {
            if action == "delete" {
                mcp::delete(&store, &id)?;
                return Ok("连接已移除".to_string());
            }
            if let Some((name, on)) = tool {
                mcp::set_tool_enabled(&store, &id, &name, on)?;
                return Ok("已更新工具权限".to_string());
            }
            let id = if action == "add" {
                mcp::save(&store, draft(name, address, args)?)?.id
            } else {
                id
            };
            let report = mcp::test(&store, &id).await?;
            if !report.ok {
                anyhow::bail!("{}", report.error.unwrap_or_else(|| "连接失败".into()))
            }
            Ok::<_, anyhow::Error>(format!(
                "已连接 · {} 个工具 · {} ms",
                report.tools.len(),
                report.latency_ms
            ))
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|x| x);
            let _ = weak.update(cx, |a, cx| {
                let setup = &mut a.workspace.mcp.setup;
                setup.busy = false;
                if result.is_ok() && action == "add" {
                    for field in [&setup.name, &setup.address, &setup.args] {
                        field.update(cx, |i, cx| i.reset_text(cx));
                    }
                }
                setup.message = Some(
                    result.unwrap_or_else(|e| rust_ops_common::redact::redact_str(&e.to_string())),
                );
                a.load_connections(cx);
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    pub fn connections_ui(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let state = &self.workspace.mcp;
        let setup = &state.setup;
        let mut body = div().w_full().flex().flex_col().gap(px(10.));
        for s in &state.local {
            let mut row = div()
                .flex()
                .flex_col()
                .p(px(10.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.hairline)
                .gap(px(7.));
            let mut actions = div().flex().items_center().gap(px(4.)).child(
                div()
                    .flex_1()
                    .truncate()
                    .child(format!("{} · {} · {}", s.name, s.transport, s.status)),
            );
            for (key, label) in [
                ("expand", format!("工具 {}", s.tools.len())),
                ("test", "重新检测".into()),
                (
                    "delete",
                    if setup.remove.as_ref() == Some(&s.id) {
                        "确认移除"
                    } else {
                        "移除"
                    }
                    .into(),
                ),
            ] {
                let id = s.id.clone();
                actions = actions.child(
                    button(&p, ButtonKind::Ghost)
                        .id(format!("{key}-{id}"))
                        .child(label)
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            if key == "expand" {
                                let st = &mut a.workspace.mcp.setup;
                                st.expanded = if st.expanded.as_ref() == Some(&id) {
                                    None
                                } else {
                                    Some(id.clone())
                                };
                                cx.notify()
                            } else {
                                a.update_connection(key, id.clone(), None, cx)
                            }
                        })),
                );
            }
            row = row.child(actions);
            if setup.expanded.as_ref() == Some(&s.id) {
                for t in &s.tools {
                    let id = s.id.clone();
                    let enabled = t.enabled;
                    let name = t.name.clone();
                    row = row.child(
                        div().flex().child(
                            button(&p, ButtonKind::Secondary)
                                .id(format!("tool-{id}-{name}"))
                                .child(format!("{}  {name}", if enabled { "✓" } else { "○" }))
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    a.update_connection(
                                        "toggle",
                                        id.clone(),
                                        Some((name.clone(), !enabled)),
                                        cx,
                                    )
                                })),
                        ),
                    );
                }
            }
            body = body.child(row)
        }
        let l = self.lang();
        body=body.child(div().mt(px(10.)).font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(l.pick("添加 MCP 连接","Add MCP connection")))
            .child(div().text_size(p.text(12.)).line_height(p.text(19.)).text_color(p.fg_muted)
                .child(l.pick("保存并检测会访问服务或启动本地程序。请使用可信地址，地址和参数中请勿包含密钥。工具按需检索，调用前需确认。",
                    "Testing contacts the server or starts a local program. Only use trusted endpoints and keep secrets out of addresses and arguments. Tool use requires confirmation.")));
        for (label, input) in [
            (l.pick("连接名称", "Name"), &setup.name),
            (
                l.pick("服务地址或程序路径", "URL or executable"),
                &setup.address,
            ),
            (
                l.pick("启动参数（可选）", "Arguments (optional)"),
                &setup.args,
            ),
        ] {
            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(div().text_size(p.text(13.)).child(label))
                    .child(
                        div()
                            .bg(p.surface1)
                            .rounded(px(5.))
                            .border_1()
                            .border_color(p.line)
                            .px(px(10.))
                            .py(px(8.))
                            .child(input.clone()),
                    ),
            );
        }
        body.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(12.))
                .pt(px(4.))
                .child(
                    div()
                        .min_w(px(0.))
                        .flex_1()
                        .text_size(p.text(12.))
                        .text_color(p.fg_muted)
                        .when_some(setup.message.clone(), |el, msg| el.child(msg)),
                )
                .child(
                    button(&p, ButtonKind::Primary)
                        .id("mcp-add-native")
                        .flex_none()
                        .child(if setup.busy {
                            l.pick("处理中…", "Working…")
                        } else {
                            l.pick("保存并检测", "Save & test")
                        })
                        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                            a.update_connection("add", String::new(), None, cx)
                        })),
                ),
        )
        .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_targets() {
        assert!(draft(
            "test".into(),
            "https://example.invalid/mcp".into(),
            String::new()
        )
        .is_ok());
        for url in [
            "http://example.invalid/",
            "https://a:b@example.invalid",
            "file:///x",
            "https://example.invalid/mcp?token=x",
        ] {
            assert!(draft("a".into(), url.into(), String::new()).is_err())
        }
    }
}
