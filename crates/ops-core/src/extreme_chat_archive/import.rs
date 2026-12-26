use super::*;

/// 解析 `user@host:port` / `user@host` / `host:port` / `host`（支持 `[ipv6]:port`）。
pub(super) fn parse_host_spec(raw: &str) -> Option<(Option<&str>, &str, Option<i64>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (user, rest) = match trimmed.rsplit_once('@') {
        Some((u, r)) if !u.trim().is_empty() && !r.trim().is_empty() => (Some(u.trim()), r.trim()),
        _ => (None, trimmed),
    };
    if let Some(bracket_end) = rest.strip_prefix('[').and_then(|s| s.find(']')) {
        let host = &rest[1..1 + bracket_end];
        let tail = &rest[2 + bracket_end..];
        let port = tail.strip_prefix(':').and_then(|p| p.parse::<i64>().ok());
        return (!host.is_empty()).then_some((user, host, port));
    }
    if let Some((h, p)) = rest.rsplit_once(':') {
        if !h.contains(':') {
            if let Ok(port) = p.parse::<i64>() {
                return (!h.is_empty()).then_some((user, h, Some(port)));
            }
        }
    }
    Some((user, rest, None))
}

pub(super) fn resolve_local_server_id(
    local: &LocalServers,
    orig_server_id: Option<&str>,
    ws_host: Option<&str>,
    match_by_host: bool,
) -> Option<String> {
    if let Some(sid) = orig_server_id.filter(|s| local.ids.contains(*s)) {
        return Some(sid.to_string());
    }
    if !match_by_host {
        return None;
    }
    let (want_user, want_host, want_port) = ws_host.and_then(parse_host_spec)?;
    let matches: Vec<&str> = local
        .entries
        .iter()
        .filter(|srv| {
            srv.host.eq_ignore_ascii_case(want_host)
                && want_user.is_none_or(|u| srv.username == u)
                && want_port.is_none_or(|p| srv.port == p)
        })
        .map(|srv| srv.id.as_str())
        .collect();
    // 严格唯一匹配：恰好命中 1 台时才自动绑定，避免多台同地址服务器误绑。
    if matches.len() == 1 {
        Some(matches[0].to_string())
    } else {
        None
    }
}

pub(super) fn append_imported_suffix(base: &str, suffix: &str) -> String {
    let trimmed = base.trim();
    if trimmed.is_empty() {
        return suffix.trim().to_string();
    }
    if trimmed.ends_with(suffix) || trimmed.ends_with("（导入）") || trimmed.ends_with("(Imported)")
    {
        return trimmed.to_string();
    }
    format!("{trimmed}{suffix}")
}

pub(super) fn remap_task_id(old_id: &str, map: &mut HashMap<String, String>) -> String {
    if let Some(existing) = map.get(old_id) {
        return existing.clone();
    }
    let fresh = format!("task-{}", Uuid::new_v4());
    map.insert(old_id.to_string(), fresh.clone());
    fresh
}

pub(super) fn remap_attachment_id(old_id: &str, map: &mut HashMap<String, String>) -> String {
    if let Some(existing) = map.get(old_id) {
        return existing.clone();
    }
    let fresh = format!("att-{}", Uuid::new_v4());
    map.insert(old_id.to_string(), fresh.clone());
    fresh
}

pub(super) fn normalize_imported_task_status(status: &str) -> String {
    match status {
        // 导入的历史任务不可能仍处于活跃执行中，收敛为 cancelled 避免误报运行态。
        "running" | "confirming" | "waiting" => "cancelled".to_string(),
        other => other.to_string(),
    }
}

pub(super) fn rewrite_json_task_id(raw: &str, old_task_id: &str, new_task_id: &str) -> String {
    if raw.trim().is_empty() || !raw.contains(old_task_id) {
        return raw.to_string();
    }
    let Ok(mut val) = serde_json::from_str::<Value>(raw) else {
        return raw.to_string();
    };
    fn walk(v: &mut Value, old_id: &str, new_id: &str) {
        match v {
            Value::Object(map) => {
                for (k, child) in map.iter_mut() {
                    if (k == "taskId" || k == "task_id") && child.as_str() == Some(old_id) {
                        *child = Value::String(new_id.to_string());
                    } else {
                        walk(child, old_id, new_id);
                    }
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    walk(item, old_id, new_id);
                }
            }
            _ => {}
        }
    }
    walk(&mut val, old_task_id, new_task_id);
    serde_json::to_string(&val).unwrap_or_else(|_| raw.to_string())
}

pub(super) fn rewrite_part(
    part: &mut Value,
    new_ws_id: &str,
    resolved_server_id: Option<&str>,
    task_map: &mut HashMap<String, String>,
    reassigned: bool,
    original_server_id: Option<&str>,
) {
    let Some(obj) = part.as_object_mut() else {
        return;
    };
    let kind = obj
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mapped_task_id = obj
        .get("taskId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|old| remap_task_id(old, task_map));

    if let Some(ref tid) = mapped_task_id {
        obj.insert("taskId".to_string(), Value::String(tid.clone()));
    }

    match kind.as_str() {
        "step" => {
            if let (Some(tid), Some(step_index)) = (
                mapped_task_id.as_deref(),
                obj.get("stepIndex").and_then(Value::as_i64),
            ) {
                obj.insert(
                    "id".to_string(),
                    Value::String(format!("step-{tid}-{step_index}")),
                );
            } else {
                obj.insert(
                    "id".to_string(),
                    Value::String(format!("step-{}", Uuid::new_v4())),
                );
            }
        }
        "plan" => {
            obj.insert(
                "id".to_string(),
                Value::String(format!("plan-{}", Uuid::new_v4())),
            );
        }
        "question" => {
            obj.insert(
                "id".to_string(),
                Value::String(format!("q-{}", Uuid::new_v4())),
            );
            if matches!(
                obj.get("status").and_then(Value::as_str),
                Some("pending" | "submitting")
            ) {
                obj.insert("status".to_string(), Value::String("expired".to_string()));
            }
            if let Some(q) = obj.get_mut("question").and_then(Value::as_object_mut) {
                q.insert(
                    "questionId".to_string(),
                    Value::String(format!("q-{}", Uuid::new_v4())),
                );
                q.insert(
                    "workspaceId".to_string(),
                    Value::String(new_ws_id.to_string()),
                );
                if let Some(sid) = resolved_server_id {
                    q.insert("serverId".to_string(), Value::String(sid.to_string()));
                } else {
                    q.insert("serverId".to_string(), Value::Null);
                }
                if let Some(ref tid) = mapped_task_id {
                    q.insert("taskId".to_string(), Value::String(tid.clone()));
                } else if let Some(old) = q
                    .get("taskId")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                {
                    let tid = remap_task_id(&old, task_map);
                    q.insert("taskId".to_string(), Value::String(tid));
                }
            }
        }
        "service-list" => {
            obj.insert(
                "id".to_string(),
                Value::String(format!("svclist-{}", Uuid::new_v4())),
            );
            if let Some(list) = obj.get_mut("list").and_then(Value::as_object_mut) {
                list.insert(
                    "listId".to_string(),
                    Value::String(format!("svclist-{}", Uuid::new_v4())),
                );
                list.insert(
                    "workspaceId".to_string(),
                    Value::String(new_ws_id.to_string()),
                );
                list.insert("sessionId".to_string(), Value::String(String::new()));
                if let Some(sid) = resolved_server_id {
                    list.insert("serverId".to_string(), Value::String(sid.to_string()));
                } else {
                    list.insert("serverId".to_string(), Value::Null);
                }
                if let Some(ref tid) = mapped_task_id {
                    list.insert("taskId".to_string(), Value::String(tid.clone()));
                } else if let Some(old) = list
                    .get("taskId")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                {
                    let tid = remap_task_id(&old, task_map);
                    list.insert("taskId".to_string(), Value::String(tid));
                }
                if let Some(items) = list.get_mut("items").and_then(Value::as_array_mut) {
                    for item in items {
                        if let Some(item_obj) = item.as_object_mut() {
                            item_obj.insert(
                                "serviceId".to_string(),
                                Value::String(format!("svc-{}", Uuid::new_v4())),
                            );
                            item_obj.insert(
                                "workspaceId".to_string(),
                                Value::String(new_ws_id.to_string()),
                            );
                            item_obj.insert("sessionId".to_string(), Value::String(String::new()));
                            item_obj.insert("fromHistory".to_string(), Value::Bool(true));
                            let source_matches = original_server_id.is_some()
                                && item_obj.get("serverId").and_then(Value::as_str)
                                    == original_server_id;
                            if reassigned || (original_server_id.is_some() && !source_matches) {
                                if let Some(target) = item_obj.remove("target") {
                                    item_obj.insert("historicalTarget".into(), target);
                                }
                                if let Some(actions) = item_obj.remove("actions") {
                                    item_obj.insert("historicalActions".into(), actions);
                                }
                                if let Some(paths) = item_obj.remove("configPaths") {
                                    item_obj.insert("historicalConfigPaths".into(), paths);
                                }
                                if let Some(ports) = item_obj.remove("ports") {
                                    item_obj.insert("historicalPorts".into(), ports);
                                }
                                item_obj.insert(
                                    "target".into(),
                                    serde_json::json!({"kind":"unknown", "identifier":""}),
                                );
                                item_obj.insert("actions".into(), serde_json::json!([]));
                            }
                            if let Some(sid) = resolved_server_id {
                                item_obj
                                    .insert("serverId".to_string(), Value::String(sid.to_string()));
                            } else {
                                item_obj.insert("serverId".to_string(), Value::Null);
                            }
                        }
                    }
                }
            }
        }
        _ => {
            obj.insert(
                "id".to_string(),
                Value::String(format!("part-{}", Uuid::new_v4())),
            );
        }
    }
}

pub(super) fn rewrite_workspace_for_import(
    mut ws: Value,
    local_servers: &LocalServers,
    options: &ExtremeChatImportOptions,
    pinned_updated_at: Option<i64>,
    ws_map: &mut HashMap<String, String>,
    task_map: &mut HashMap<String, String>,
    reassigned: bool,
) -> Option<(String, i64, Value)> {
    let base_title = options
        .mark_imported_title
        .then(|| extract_workspace_title(&ws));
    let obj = ws.as_object_mut()?;
    let old_ws_id = obj
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let new_ws_id = Uuid::new_v4().to_string();
    ws_map.insert(old_ws_id, new_ws_id.clone());

    let original_server_id = obj
        .remove("__archiveOriginalServerId")
        .and_then(|value| value.as_str().map(str::to_string));
    let ws_host = obj.get("host").and_then(Value::as_str).map(str::to_string);
    let resolved_server_id = resolve_local_server_id(
        local_servers,
        obj.get("serverId").and_then(Value::as_str),
        ws_host.as_deref(),
        options.match_server_by_host,
    );

    obj.insert("id".to_string(), Value::String(new_ws_id.clone()));
    obj.insert(
        "serverId".to_string(),
        resolved_server_id
            .as_ref()
            .map(|s| Value::String(s.clone()))
            .unwrap_or(Value::Null),
    );
    obj.insert("sessionId".to_string(), Value::String(String::new()));
    obj.remove("context");

    if let Some(title) = base_title {
        let suffix = options
            .title_suffix
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("（导入）");
        obj.insert(
            "title".to_string(),
            Value::String(append_imported_suffix(&title, suffix)),
        );
    }

    let mut att_map: HashMap<String, String> = HashMap::new();
    if let Some(messages) = obj.get_mut("messages").and_then(Value::as_array_mut) {
        for msg in messages {
            let Some(msg_obj) = msg.as_object_mut() else {
                continue;
            };
            msg_obj.insert(
                "id".to_string(),
                Value::String(format!("msg-{}", Uuid::new_v4())),
            );
            msg_obj.remove("tools");

            if let Some(old_tid) = msg_obj
                .get("taskId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
            {
                let new_tid = remap_task_id(&old_tid, task_map);
                msg_obj.insert("taskId".to_string(), Value::String(new_tid));
            }

            if let Some(att_ids) = msg_obj
                .get_mut("attachmentIds")
                .and_then(Value::as_array_mut)
            {
                for item in att_ids {
                    if let Some(old_aid) = item.as_str().map(str::to_string) {
                        *item = Value::String(remap_attachment_id(&old_aid, &mut att_map));
                    }
                }
            }
            if let Some(snaps) = msg_obj
                .get_mut("attachmentSnapshot")
                .and_then(Value::as_array_mut)
            {
                for snap in snaps {
                    if let Some(snap_obj) = snap.as_object_mut() {
                        if let Some(old_aid) = snap_obj
                            .get("id")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                        {
                            let new_aid = remap_attachment_id(&old_aid, &mut att_map);
                            snap_obj.insert("id".to_string(), Value::String(new_aid));
                        }
                    }
                }
            }
            if let Some(parts) = msg_obj.get_mut("parts").and_then(Value::as_array_mut) {
                for part in parts {
                    rewrite_part(
                        part,
                        &new_ws_id,
                        resolved_server_id.as_deref(),
                        task_map,
                        reassigned,
                        original_server_id.as_deref(),
                    );
                }
            }
        }
    } else {
        obj.insert("messages".to_string(), Value::Array(Vec::new()));
    }

    if !obj.contains_key("folders") {
        obj.insert("folders".to_string(), Value::Array(Vec::new()));
    }
    if !obj.contains_key("draft") {
        obj.insert("draft".to_string(), Value::String(String::new()));
    }
    if !obj.contains_key("serverKey") {
        obj.insert("serverKey".to_string(), Value::String("[]".to_string()));
    }
    if !obj.contains_key("server") {
        obj.insert("server".to_string(), Value::String(String::new()));
    }
    if !obj.contains_key("host") {
        obj.insert("host".to_string(), Value::Null);
    }

    let updated_at = pinned_updated_at.unwrap_or_else(|| {
        obj.get("updatedAt")
            .and_then(Value::as_i64)
            .filter(|t| *t > 0)
            .unwrap_or_else(now_ms)
    });
    obj.insert("updatedAt".to_string(), Value::Number(updated_at.into()));

    Some((
        new_ws_id,
        updated_at,
        Value::Object(Map::from_iter(obj.clone())),
    ))
}

/// 导入对话备份：为所有对话与关联任务重新分配全新 ID，以**新增**方式原子写入数据库，
/// 绝不覆盖或修改已有历史。
pub fn import_chats(conn: &mut Connection, path: &Path) -> Result<ExtremeChatImportResult, String> {
    import_chats_with_options(conn, path, None, &ExtremeChatImportOptions::default())
}

pub fn import_chats_with_mapping(
    conn: &mut Connection,
    path: &Path,
    assignments: Option<HashMap<String, String>>,
) -> Result<ExtremeChatImportResult, String> {
    import_chats_with_options(
        conn,
        path,
        assignments,
        &ExtremeChatImportOptions::default(),
    )
}

pub fn import_chats_with_options(
    conn: &mut Connection,
    path: &Path,
    assignments: Option<HashMap<String, String>>,
    options: &ExtremeChatImportOptions,
) -> Result<ExtremeChatImportResult, String> {
    let (mut envelope, _bytes) = read_archive_file(path)?;
    let mode = envelope.server_mode.as_deref();
    if !matches!(mode, None | Some("included") | Some("assign")) {
        return Err("不支持的备份服务器关联方式".into());
    }
    if mode.is_some() {
        let mut ids = HashSet::new();
        for ws in &envelope.workspaces {
            let id = ws
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .ok_or("备份中的对话缺少标识")?;
            if !ids.insert(id.to_string()) {
                return Err("备份中的对话标识重复".into());
            }
        }
    }
    let source_server_by_workspace: HashMap<String, String> = envelope
        .workspaces
        .iter()
        .filter_map(|ws| {
            Some((
                ws.get("id")?.as_str()?.to_string(),
                ws.get("serverId")?.as_str()?.to_string(),
            ))
        })
        .collect();
    let tx = conn
        .transaction()
        .map_err(|error| format!("开启数据库事务失败：{error}"))?;
    if mode == Some("assign") {
        let assignments = assignments.ok_or("请为每条对话选择服务器")?;
        for ws in &mut envelope.workspaces {
            let obj = ws.as_object_mut().ok_or("备份中的对话格式无效")?;
            let id = obj
                .get("id")
                .and_then(Value::as_str)
                .ok_or("备份中的对话缺少标识")?;
            let server_id = assignments.get(id).ok_or("请为每条对话选择服务器")?;
            let server = crate::db::get_server(&tx, server_id)
                .map_err(|e| e.to_string())?
                .ok_or("所选服务器不存在")?;
            obj.insert("serverId".into(), Value::String(server.id));
            obj.insert("server".into(), Value::String(server.name.clone()));
            obj.insert(
                "host".into(),
                Value::String(format!(
                    "{}@{}:{}",
                    server.username, server.host, server.port
                )),
            );
            obj.insert(
                "serverKey".into(),
                Value::String(
                    serde_json::json!([
                        server.name,
                        format!("{}@{}:{}", server.username, server.host, server.port)
                    ])
                    .to_string(),
                ),
            );
        }
    }
    if mode == Some("included") {
        let map = extreme_chat_archive_servers::create_servers_with_options(
            &tx,
            &envelope.servers,
            options.match_server_by_host,
        )?;
        for ws in &mut envelope.workspaces {
            let obj = ws.as_object_mut().ok_or("备份中的对话格式无效")?;
            let old = obj
                .get("serverId")
                .and_then(Value::as_str)
                .ok_or("备份中的对话缺少服务器关联")?;
            let original = old.to_string();
            let new = map.get(&original).ok_or("备份缺少对话关联的服务器配置")?;
            let local = crate::db::get_server(&tx, new)
                .map_err(|e| e.to_string())?
                .ok_or("导入的服务器配置不存在")?;
            let host = format!("{}@{}:{}", local.username, local.host, local.port);
            obj.insert("__archiveOriginalServerId".into(), Value::String(original));
            obj.insert("serverId".into(), Value::String(new.clone()));
            obj.insert("server".into(), Value::String(local.name.clone()));
            obj.insert("host".into(), Value::String(host.clone()));
            obj.insert(
                "serverKey".into(),
                Value::String(serde_json::json!([local.name, host]).to_string()),
            );
        }
    }
    let local_servers = load_local_servers(&tx);

    let mut ws_map: HashMap<String, String> = HashMap::new();
    let mut task_map: HashMap<String, String> = HashMap::new();
    let mut rewritten_workspaces: Vec<(String, i64, Value)> = Vec::new();
    let pin_base_ms = options.pin_to_top.then(now_ms);

    for (idx, ws) in envelope.workspaces.into_iter().enumerate() {
        let pinned_updated_at = pin_base_ms.map(|base| base.saturating_sub(idx as i64));
        if let Some(entry) = rewrite_workspace_for_import(
            ws,
            &local_servers,
            options,
            pinned_updated_at,
            &mut ws_map,
            &mut task_map,
            mode == Some("assign"),
        ) {
            rewritten_workspaces.push(entry);
        }
    }

    if rewritten_workspaces.is_empty() {
        return Err("备份文件中没有有效的对话记录".into());
    }

    for (new_ws_id, updated_at, ws_val) in &rewritten_workspaces {
        let payload = serde_json::to_string(ws_val)
            .map_err(|error| format!("序列化导入对话失败：{error}"))?;
        tx.execute(
            "INSERT INTO extreme_workspaces (id, payload_json, updated_at) VALUES (?1, ?2, ?3)",
            params![new_ws_id, payload, updated_at],
        )
        .map_err(|error| format!("写入导入对话失败：{error}"))?;
    }

    let workspace_servers: HashMap<String, String> = rewritten_workspaces
        .iter()
        .filter_map(|(id, _, value)| {
            value
                .get("serverId")
                .and_then(Value::as_str)
                .map(|server| (id.clone(), server.to_string()))
        })
        .collect();
    let mut imported_tasks = 0usize;
    for task in &envelope.tasks {
        let new_task_id = remap_task_id(&task.id, &mut task_map);
        let new_ws_id = task
            .workspace_id
            .as_deref()
            .and_then(|old| ws_map.get(old))
            .cloned();
        let same_source = task
            .workspace_id
            .as_ref()
            .and_then(|id| source_server_by_workspace.get(id))
            .zip(task.server_id.as_ref())
            .is_some_and(|(workspace_server, task_server)| workspace_server == task_server);
        let resolved_server_id =
            if mode == Some("assign") || (mode == Some("included") && same_source) {
                new_ws_id
                    .as_ref()
                    .and_then(|id| workspace_servers.get(id))
                    .cloned()
            } else if mode == Some("included") {
                None
            } else {
                task.server_id
                    .as_deref()
                    .filter(|sid| local_servers.ids.contains(*sid))
                    .map(str::to_string)
                    .or_else(|| {
                        if options.match_server_by_host && same_source {
                            new_ws_id
                                .as_ref()
                                .and_then(|id| workspace_servers.get(id))
                                .cloned()
                        } else {
                            None
                        }
                    })
            };
        let status = normalize_imported_task_status(&task.status);
        let plan_json = rewrite_json_task_id(&task.plan_json, &task.id, &new_task_id);
        let outcome_json = rewrite_json_task_id(&task.outcome_json, &task.id, &new_task_id);
        let changes_json = task
            .changes_json
            .as_deref()
            .map(|raw| rewrite_json_task_id(raw, &task.id, &new_task_id));

        tx.execute(
            "INSERT INTO extreme_tasks (id, kind, server, server_id, workspace_id, session_id, status, name, goal, risk, summary, plan_json, outcome_json, cwd, changes_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                new_task_id,
                task.kind,
                task.server,
                resolved_server_id,
                new_ws_id,
                status,
                task.name,
                task.goal,
                task.risk,
                task.summary,
                plan_json,
                outcome_json,
                task.cwd,
                changes_json,
                task.created_at,
            ],
        )
        .map_err(|error| format!("写入导入任务失败：{error}"))?;
        /*
         * 审计链跟着任务走：重新分配 operation_id，但保留目标、审批、状态、
         * 备份与证据，导入后的历史仍能按 id 串起来。
         */
        for operation in &task.operations {
            let new_ws = operation
                .workspace_id
                .as_deref()
                .and_then(|old| ws_map.get(old))
                .cloned()
                .or_else(|| new_ws_id.clone());
            let op_server = resolved_server_id
                .clone()
                .or_else(|| Some(operation.server_id.clone()).filter(|id| !id.is_empty()))
                .or_else(|| task.server_id.clone())
                .unwrap_or_else(|| task.server.clone());
            tx.execute(
                "INSERT INTO agent_operations (id, workspace_id, task_id, server_id, account, \
                 target_kind, target_key, intent_json, approval_json, status, backup_ref, \
                 evidence_json, created_at, updated_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    crate::agent::new_operation_id(),
                    new_ws,
                    new_task_id,
                    op_server,
                    operation.account,
                    operation.target_kind,
                    operation.target_key,
                    operation.intent_json,
                    operation.approval_json,
                    operation.status,
                    operation.backup_ref,
                    operation.evidence_json,
                    operation.created_at,
                    operation.updated_at,
                ],
            )
            .map_err(|error| format!("写入导入操作记录失败：{error}"))?;
        }
        imported_tasks += 1;
    }

    tx.commit()
        .map_err(|error| format!("提交导入事务失败：{error}"))?;

    let workspaces: Vec<Value> = rewritten_workspaces
        .into_iter()
        .map(|(_, _, val)| val)
        .collect();
    let imported_messages = count_messages(&workspaces);

    Ok(ExtremeChatImportResult {
        imported_workspaces: workspaces.len(),
        imported_messages,
        imported_tasks,
        workspaces,
    })
}
