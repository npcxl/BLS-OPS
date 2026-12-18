//! A model may use shell tools for an inventory without publishing a card.
//! Only use verified results from the same task and SSH target.
use super::super::services::{
    DiscoverServicesRequest, ServiceListItem, ServiceListPayload, SERVICE_LIST_SCHEMA,
};
use super::*;

pub(crate) fn requested(text: &str) -> Vec<&'static str> {
    let mut kinds = Vec::new();
    let text = text.to_lowercase();
    if [
        "不要列",
        "不需要列",
        "不要卡片",
        "仅文字",
        "no cards",
        "do not list",
        "don't list",
    ]
    .iter()
    .any(|x| text.contains(x))
    {
        return kinds;
    }
    // Detail-only queries must not trigger a broad inventory. A separate
    // request for logs or configuration does not cancel a preceding inventory.
    let normalized = text.replace("然后", "；").replace(" and then ", "；");
    for clause in normalized.split(['，', '。', '；', ';', '\n', ',', '！', '？']) {
        let has = |words: &[&str]| words.iter().any(|w| clause.contains(w));
        let explicit = has(&[
            "所有", "全部", "哪些", "清单", "列表", "list ", "all ", "which ",
        ]);
        let inspect = has(&[
            "查看", "查询", "看看", "列出", "检查", "inspect ", "show ", "check ",
        ]);
        let status = has(&[
            "运行情况",
            "运行状态",
            "服务状态",
            "服务清单",
            "服务列表",
            "service status",
            "running services",
        ]);
        let detail = has(&["日志", "配置", "log", "config", "错误", "error"]);
        if (!explicit && !inspect && !status)
            || (detail && !status && !has(&["服务列表", "服务清单"]))
            || has(&[
                "不要检查",
                "不要查看",
                "不用查",
                "不要查询",
                "不要探测",
                "do not check",
                "don't check",
            ])
        {
            continue;
        }
        let mut found = false;
        let categories: &[(&str, &[&str])] = &[
            ("docker", &["docker", "容器", "containers"]),
            ("systemd", &["systemd"]),
            ("k8s", &["kubernetes", "k8s", "pod ", "pods"]),
            ("nginx", &["nginx", "openresty"]),
        ];
        for &(kind, words) in categories {
            if has(words) {
                if !kinds.contains(&kind) {
                    kinds.push(kind);
                }
                found = true;
            }
        }
        if !found && (clause.replace("服务器", "").contains("服务") || has(&["services"])) {
            return vec!["all"];
        }
    }
    kinds
}

#[derive(Default)]
pub(super) struct Inventory {
    verified: HashMap<&'static str, Vec<ServiceListItem>>,
}

impl Inventory {
    pub fn remember(&mut self, req: &DiscoverServicesRequest, items: &[ServiceListItem]) {
        let (kind, filter) = super::super::services::resolve_discover_scope(
            req.kind.as_deref(),
            req.filter.as_deref(),
        );
        if filter.is_empty() && !items.is_empty() {
            self.verified.insert(kind, items.to_vec());
        }
    }

    pub async fn publish_missing(
        &mut self,
        handle: &AgentHandle,
        input: &AgentInput,
        io: &dyn AgentIo,
        request: &str,
        lang: Lang,
    ) {
        if input.child_run
            || handle.is_cancelled()
            || handle.has_steers()
            || !builtin_tool_allowed("discover_services", input.enabled_builtins.as_deref())
            || !builtin_tool_allowed("show_service_list", input.enabled_builtins.as_deref())
        {
            return;
        }
        let kinds = requested(request);
        if kinds.is_empty() {
            return;
        }
        let lower = request.to_lowercase();
        let other = [
            "所有服务器",
            "全部服务器",
            "每台服务器",
            "多台服务器",
            "all servers",
            "each server",
        ]
        .iter()
        .any(|phrase| lower.contains(phrase))
            || input.servers.iter().any(|server| {
                input.server_id.as_deref() != Some(server.server_id.as_str())
                    && ((!server.server_name.trim().is_empty()
                        && lower.contains(&server.server_name.to_lowercase()))
                        || (!server.server_id.trim().is_empty()
                            && request.contains(&server.server_id)))
            });
        if other || !io.connected(&input.session_id).await {
            return;
        }
        let mut seen = HashSet::new();
        let mut covered = Vec::new();
        for list in handle.snapshot().service_lists {
            for item in list.items {
                if item.session_id != input.session_id {
                    continue;
                }
                covered.push(item.kind);
                seen.insert((
                    item.kind as u8,
                    item.name,
                    serde_json::to_string(&item.target).unwrap_or_default(),
                ));
            }
        }
        let mut items = Vec::new();
        for kind in kinds {
            if handle.is_cancelled() || handle.has_steers() {
                return;
            }
            use super::super::services::ServiceKind::*;
            if match kind {
                "docker" => covered.contains(&Docker),
                "systemd" => covered.contains(&Systemd),
                "nginx" => covered.contains(&NginxInstance) || covered.contains(&NginxSite),
                "k8s" => covered.contains(&K8s),
                _ => !seen.is_empty(),
            } {
                continue;
            }
            let found = if let Some(existing) = self.verified.get(kind) {
                existing.clone()
            } else {
                let req = DiscoverServicesRequest {
                    kind: Some(kind.into()),
                    filter: None,
                };
                io.discover_services(
                    &input.task_id,
                    input.workspace_id.as_deref(),
                    input.server_id.as_deref(),
                    &input.server,
                    &input.session_id,
                    input.permission_mode,
                    &req,
                )
                .await
            };
            for item in found {
                if item.session_id == input.session_id
                    && item.server_id == input.server_id
                    && item.workspace_id == input.workspace_id
                    && !item.from_history
                    && seen.insert((
                        item.kind as u8,
                        item.name.clone(),
                        serde_json::to_string(&item.target).unwrap_or_default(),
                    ))
                {
                    items.push(item);
                }
            }
        }
        if items.is_empty() || handle.is_cancelled() || handle.has_steers() {
            return;
        }
        let payload = ServiceListPayload {
            schema_type: SERVICE_LIST_SCHEMA.to_string(),
            list_id: io.service_registry().next_id("svclist"),
            task_id: input.task_id.clone(),
            title: ui(lang, "当前服务器的服务", "Services on this server"),
            workspace_id: input.workspace_id.clone(),
            server_id: input.server_id.clone(),
            server_name: input.server.clone(),
            session_id: input.session_id.clone(),
            items,
            verified_at: crate::db::AppDb::now(),
        };
        handle.update(|snapshot| {
            snapshot.updated_at = payload.verified_at;
            snapshot.service_lists.push(payload.clone());
        });
        let mut event = AgentEvent::new(&input.task_id, "service_list");
        event.service_list = Some(payload);
        io.emit(event);
    }
}
