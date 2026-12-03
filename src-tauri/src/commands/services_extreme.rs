//! 超能模式服务列表的操作与详情 IPC：
//! * `extreme_service_reverify`       —— 对历史/失活服务只读复查并重新绑定实时连接
//! * `extreme_service_action_prepare` —— 类型化请求 → 后端重新解析目标 + 权限判定 + 确认卡/执行令牌
//! * `extreme_service_action_execute` —— 执行经批准的固定适配器动作 + 执行后只读复查
//! * `extreme_service_detail`         —— 按需读取 `service-detail.v1`（严格脱敏）

use serde::Deserialize;
use tauri::{AppHandle, Emitter as _, State};

use crate::agent::{
    build_adapter_action, execute_adapter_plan, fetch_service_detail_live, reverify_service_live,
    Lang, PermissionMode, ServiceActionApproval, ServiceActionDecision, ServiceActionKind,
    ServiceActionResult, ServiceDetailPayload, ServiceListItem, ToolRisk, APPROVAL_SECONDS,
};
use crate::commands::record_audit;
use crate::ops_error::{OpsError, OpsResult};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceReverifyRequest {
    pub service: ServiceListItem,
    pub session_id: String,
    #[serde(default)]
    pub permission_mode: Option<String>,
    #[serde(default)]
    pub auto_approve_writes: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceActionPrepareRequest {
    pub service_id: String,
    #[serde(default, rename = "service")]
    pub _service: Option<ServiceListItem>,
    pub action: ServiceActionKind,
    #[serde(default)]
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub server_id: Option<String>,
    pub session_id: String,
    #[serde(default)]
    pub permission_mode: Option<String>,
    #[serde(default)]
    pub auto_approve_writes: bool,
    #[serde(default)]
    pub locale: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceActionExecuteRequest {
    #[serde(default)]
    pub approval_id: Option<String>,
    #[serde(default)]
    pub execution_token: Option<String>,
    pub service_id: String,
    pub action: ServiceActionKind,
    #[serde(default, rename = "sessionId")]
    pub _session_id: String,
    pub approved: bool,
    #[serde(default)]
    pub permission_mode: Option<String>,
    #[serde(default)]
    pub auto_approve_writes: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceDetailRequest {
    pub service_id: String,
    #[serde(default)]
    pub service: Option<ServiceListItem>,
    pub session_id: String,
}

fn lang_from_locale(locale: Option<&str>) -> Lang {
    if locale
        .map(|v| v.to_ascii_lowercase().starts_with("en"))
        .unwrap_or(false)
    {
        Lang::En
    } else {
        Lang::Zh
    }
}

#[tauri::command]
pub async fn extreme_service_reverify(
    state: State<'_, AppState>,
    request: ServiceReverifyRequest,
) -> OpsResult<ServiceListItem> {
    let mode = PermissionMode::from_wire(
        request.permission_mode.as_deref(),
        request.auto_approve_writes,
    );
    reverify_service_live(
        &state.ssh,
        &state.service_registry,
        &request.service,
        &request.session_id,
        mode,
    )
    .await
    .map_err(|msg| OpsError::new("service", msg))
}

#[tauri::command]
pub async fn extreme_service_action_prepare(
    state: State<'_, AppState>,
    request: ServiceActionPrepareRequest,
) -> OpsResult<ServiceActionDecision> {
    let lang = lang_from_locale(request.locale.as_deref());
    let mode = PermissionMode::from_wire(
        request.permission_mode.as_deref(),
        request.auto_approve_writes,
    );

    // 1. 解析后端核验过的真实服务身份；历史记录或未在当前注册表中的记录必须先重新核验。
    let Some(registered) = state.service_registry.get(&request.service_id) else {
        return Ok(ServiceActionDecision::Blocked {
            reason: "history_unverified".to_string(),
            message: match lang {
                Lang::Zh => "该服务记录来自历史或尚未在当前会话核验，请先点击「重新核验」。".to_string(),
                Lang::En => "This service record is from history or unverified; re-verify it before running write actions.".to_string(),
            },
        });
    };

    // 2. 校验工作区与服务器归属，防止同名服务跨服务器误操作。
    if let (Some(req_ws), Some(reg_ws)) = (
        request.workspace_id.as_deref(),
        registered.workspace_id.as_deref(),
    ) {
        if !req_ws.is_empty() && !reg_ws.is_empty() && req_ws != reg_ws {
            return Ok(ServiceActionDecision::Blocked {
                reason: "ownership_mismatch".to_string(),
                message: "服务归属与当前对话不一致，已拒绝执行。".to_string(),
            });
        }
    }
    if let (Some(req_srv), Some(reg_srv)) = (
        request.server_id.as_deref(),
        registered.server_id.as_deref(),
    ) {
        if !req_srv.is_empty() && !reg_srv.is_empty() && req_srv != reg_srv {
            return Ok(ServiceActionDecision::Blocked {
                reason: "server_mismatch".to_string(),
                message: "服务所属服务器与当前目标不匹配，已拒绝执行。".to_string(),
            });
        }
    }

    // 3. 校验原连接仍存活且匹配。
    let target_session = if registered.session_id.is_empty() {
        request.session_id.clone()
    } else {
        registered.session_id.clone()
    };
    if !state.ssh.is_connected(&target_session).await {
        return Ok(ServiceActionDecision::Blocked {
            reason: "disconnected".to_string(),
            message: match lang {
                Lang::Zh => format!(
                    "服务器 {} 的原连接已失效，请重新连接并核验该服务后再操作。",
                    registered.server_name
                ),
                Lang::En => format!(
                    "Connection to {} is no longer active; reconnect and re-verify before acting.",
                    registered.server_name
                ),
            },
        });
    }

    // 4. 权限模式门控：只读模式禁止所有写操作。
    if request.action.is_mutating() && mode.is_read_only() {
        return Ok(ServiceActionDecision::Blocked {
            reason: "read_only".to_string(),
            message: match lang {
                Lang::Zh => {
                    "当前处于只读模式，仅允许查看详情与只读检查，改动操作已受限。".to_string()
                }
                Lang::En => {
                    "Read-only mode is active; mutating service actions are restricted.".to_string()
                }
            },
        });
    }

    // 5. 由固定适配器编译命令（禁止任何模型自由命令）。
    let plan = match build_adapter_action(&registered.target, request.action, lang) {
        Ok(p) => p,
        Err(reason) => {
            return Ok(ServiceActionDecision::Blocked {
                reason: "unsupported".to_string(),
                message: reason,
            });
        }
    };

    // 6. 决定是否走审批卡：
    //    - Read 操作直接放行；
    //    - Ask 模式所有写/危险操作必须确认；
    //    - Full 模式常规 write 直接放行，danger（如停止服务 / 关键系统服务）仍需确认！
    let needs_confirm = match mode {
        PermissionMode::ReadOnly => false, // 已在上面拦下 mutating
        PermissionMode::Ask => request.action.is_mutating(),
        PermissionMode::Full => plan.risk == ToolRisk::Danger,
    };

    if needs_confirm {
        let approval_id = state.service_registry.next_id("svc_apr");
        let deadline = crate::db::AppDb::now() + (APPROVAL_SECONDS as i64) * 1000;
        let approval = ServiceActionApproval {
            approval_id: approval_id.clone(),
            service_id: registered.service_id.clone(),
            service_name: registered.name.clone(),
            service_kind: registered.kind,
            server: registered.server_name.clone(),
            server_id: registered.server_id.clone(),
            session_id: target_session,
            action: request.action,
            risk: plan.risk.as_str().to_string(),
            command: plan.display_command.clone(),
            summary: plan.summary.clone(),
            impact: plan.impact.clone(),
            deadline,
        };
        state.service_registry.store_approval(
            approval.clone(),
            registered.target.clone(),
            plan,
            registered,
        );
        return Ok(ServiceActionDecision::Confirm { approval });
    }

    let token = state.service_registry.next_id("svc_exec");
    let summary = plan.summary.clone();
    state.service_registry.store_ready_token(
        token.clone(),
        registered.service_id.clone(),
        target_session,
        request.action,
        registered.target.clone(),
        plan,
        registered,
    );
    Ok(ServiceActionDecision::Ready {
        execution_token: token,
        summary,
    })
}

#[tauri::command]
pub async fn extreme_service_action_execute(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ServiceActionExecuteRequest,
) -> OpsResult<ServiceActionResult> {
    let mode = PermissionMode::from_wire(
        request.permission_mode.as_deref(),
        request.auto_approve_writes,
    );

    if let Some(approval_id) = request.approval_id.as_deref() {
        let Some((approval, _target, plan, item)) =
            state.service_registry.take_approval(approval_id)
        else {
            return Ok(ServiceActionResult {
                state: "failed".to_string(),
                message: "该确认请求已处理或已过期，未重复执行。".to_string(),
                updated_item: None,
                detail_invalidated: false,
            });
        };
        if approval.service_id != request.service_id || approval.action != request.action {
            return Err(OpsError::new("service", "确认请求与目标服务或操作不匹配"));
        }
        if !request.approved {
            record_audit(
                &state,
                "extreme_service_action_denied",
                item.server_id.as_deref(),
                Some(&item.server_name),
                &format!("{} ({:?})", item.name, approval.action),
            );
            return Ok(ServiceActionResult {
                state: "denied".to_string(),
                message: format!("已拒绝：{}", plan.summary),
                updated_item: None,
                detail_invalidated: false,
            });
        }
        let result = execute_adapter_plan(
            &state.ssh,
            &state.service_registry,
            &approval.session_id,
            &plan,
            &item,
            mode,
        )
        .await;
        record_audit(
            &state,
            "extreme_service_action",
            item.server_id.as_deref(),
            Some(&item.server_name),
            &format!("{} => {}", plan.summary, result.state),
        );
        emit_changed_event(&app, &approval.session_id, &item);
        return Ok(result);
    }

    if let Some(token) = request.execution_token.as_deref() {
        let Some((svc_id, sess_id, action, _target, plan, item)) =
            state.service_registry.take_ready_token(token)
        else {
            return Ok(ServiceActionResult {
                state: "failed".to_string(),
                message: "执行令牌无效或已使用，未重复执行。".to_string(),
                updated_item: None,
                detail_invalidated: false,
            });
        };
        if svc_id != request.service_id || action != request.action {
            return Err(OpsError::new("service", "服务标识或操作与执行令牌不匹配"));
        }
        let result = execute_adapter_plan(
            &state.ssh,
            &state.service_registry,
            &sess_id,
            &plan,
            &item,
            mode,
        )
        .await;
        record_audit(
            &state,
            "extreme_service_action",
            item.server_id.as_deref(),
            Some(&item.server_name),
            &format!("{} => {}", plan.summary, result.state),
        );
        emit_changed_event(&app, &sess_id, &item);
        return Ok(result);
    }

    Err(OpsError::new("service", "缺少有效的确认标识或执行令牌"))
}

fn emit_changed_event(app: &AppHandle, session_id: &str, item: &ServiceListItem) {
    match item.kind {
        crate::agent::ServiceKind::Docker | crate::agent::ServiceKind::Compose => {
            let _ = app.emit(&format!("docker-changed-{session_id}"), ());
        }
        crate::agent::ServiceKind::Systemd => {
            let _ = app.emit(&format!("services-changed-{session_id}"), ());
        }
        crate::agent::ServiceKind::NginxInstance | crate::agent::ServiceKind::NginxSite => {
            let _ = app.emit(&format!("nginx-changed-{session_id}"), ());
        }
        _ => {}
    }
}

#[tauri::command]
pub async fn extreme_service_detail(
    state: State<'_, AppState>,
    request: ServiceDetailRequest,
) -> OpsResult<ServiceDetailPayload> {
    let item = state
        .service_registry
        .get(&request.service_id)
        .or(request.service)
        .ok_or_else(|| OpsError::new("service", "未找到对应的服务记录"))?;
    let target_session =
        if !item.session_id.is_empty() && state.ssh.is_connected(&item.session_id).await {
            item.session_id.clone()
        } else {
            request.session_id
        };
    fetch_service_detail_live(&state.ssh, &item, &target_session)
        .await
        .map_err(|msg| OpsError::new("service", msg))
}
