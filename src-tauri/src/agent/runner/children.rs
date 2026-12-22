use super::*;

pub(super) struct ChildSpec {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) goal: String,
    pub(super) depends_on: Vec<String>,
    /// 目标服务器 id 或**精确**名称；`None` = 当前服务器。
    pub(super) server: Option<String>,
    /// 用户明确要求重新检查：即使上次运行有完成结果，也不复用。
    pub(super) recheck: bool,
}

pub(super) fn parse_child_specs(args: &Value) -> Result<Vec<ChildSpec>, &'static str> {
    parse_child_batch(args, false)
}

pub(super) fn parse_child_batch(
    args: &Value,
    single: bool,
) -> Result<Vec<ChildSpec>, &'static str> {
    let items = args
        .get("tasks")
        .and_then(Value::as_array)
        .filter(|v| {
            if single {
                v.len() == 1
            } else {
                (2..=6).contains(&v.len())
            }
        })
        .ok_or("Provide 2–6 child tasks")?;
    let mut specs = Vec::new();
    for (index, task) in items.iter().enumerate() {
        let id = task
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("child-{}", index + 1));
        let title = task
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let goal = task
            .get("goal")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if id.len() > 80
            || title.is_empty()
            || title.len() > 200
            || goal.is_empty()
            || goal.len() > 2000
        {
            return Err("Invalid child task title, goal or id");
        }
        let depends_on = match task.get("depends_on") {
            None => Vec::new(),
            Some(Value::Array(values)) => values
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .ok_or("Invalid child dependency")
                })
                .collect::<Result<Vec<_>, _>>()?,
            _ => return Err("Invalid child dependencies"),
        };
        let server = match task.get("server") {
            None | Some(Value::Null) => None,
            Some(Value::String(value)) => {
                let value = value.trim();
                if value.len() > 200 {
                    return Err("Invalid child server");
                }
                (!value.is_empty()).then(|| value.to_string())
            }
            _ => return Err("Invalid child server"),
        };
        let recheck = match task.get("recheck") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(value)) => *value,
            _ => return Err("Invalid child recheck flag"),
        };
        specs.push(ChildSpec {
            id,
            title: title.to_string(),
            goal: goal.to_string(),
            depends_on,
            server,
            recheck,
        });
    }
    let ids: HashSet<&str> = specs.iter().map(|s| s.id.as_str()).collect();
    if ids.len() != specs.len()
        || specs.iter().any(|task| {
            task.depends_on
                .iter()
                .any(|dep| dep == &task.id || !ids.contains(dep.as_str()))
        })
    {
        return Err("Duplicate task id or invalid dependency");
    }
    let mut done = HashSet::new();
    loop {
        let before = done.len();
        for task in &specs {
            if task.depends_on.iter().all(|id| done.contains(id)) {
                done.insert(task.id.clone());
            }
        }
        if done.len() == specs.len() {
            return Ok(specs);
        }
        if before == done.len() {
            return Err("Cyclic child-task dependencies");
        }
    }
}

/// 严格解析子任务目标服务器。
///
/// * 省略 = 当前服务器（保持单服务器对话的默认行为）；
/// * 只接受**授权清单里**的 serverId 或唯一精确名称；
/// * 同名服务器 / 未知名称一律报错，交给模型改用 id 或先问用户，绝不猜。
pub(super) fn resolve_child_server(
    requested: Option<&str>,
    parent_id: Option<&str>,
    parent_name: &str,
    parent_session: &str,
    servers: &[AgentServerRef],
) -> Result<AgentServerRef, String> {
    let parent = AgentServerRef {
        server_id: parent_id.unwrap_or("").trim().to_string(),
        server_name: parent_name.chars().take(200).collect(),
        session_id: parent_session.to_string(),
    };
    let Some(requested) = requested.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(parent);
    };
    // 当前服务器的 id / 名称优先：用户让"这台"机器做子任务时不该被同名实例挡住。
    if parent_id.is_some_and(|id| id == requested) {
        return Ok(parent);
    }
    let matches_id: Vec<&AgentServerRef> = servers
        .iter()
        .filter(|server| !server.server_id.is_empty() && server.server_id == requested)
        .collect();
    if let Some(server) = unique_server(matches_id, requested)? {
        return Ok(server);
    }
    let matches_name: Vec<&AgentServerRef> = servers
        .iter()
        .filter(|server| server.server_name == requested)
        .collect();
    if let Some(server) = unique_server(matches_name, requested)? {
        return Ok(server);
    }
    let known = servers
        .iter()
        .map(|server| format!("{} (id: {})", server.server_name, server.server_id))
        .collect::<Vec<_>>()
        .join("; ");
    Err(format!(
        "Unknown server \"{requested}\". Use an authorized connected server id/name: {}. \
         If the user did not name a specific target or the names are ambiguous, ask the user with ask_user before delegating.",
        if known.is_empty() { "none".to_string() } else { known }
    ))
}

pub(super) fn unique_server(
    matches: Vec<&AgentServerRef>,
    requested: &str,
) -> Result<Option<AgentServerRef>, String> {
    let mut ids: Vec<&str> = matches
        .iter()
        .map(|server| server.server_id.as_str())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    match ids.len() {
        0 => Ok(None),
        1 => Ok(Some(matches[0].clone())),
        _ => Err(format!(
            "Server \"{requested}\" is ambiguous across ids: {}. Pass the exact server id.",
            ids.join(", ")
        )),
    }
}

pub(super) fn is_child_step(step: &AgentStep) -> bool {
    step.tool == "child_agent"
        || step
            .group_id
            .as_deref()
            .is_some_and(|id| id.starts_with("children-"))
}

/// 中断恢复时**不猜**子任务的结局：
/// * 未开始 → 未执行；
/// * 运行中 / 等待中 → 结果未知（不能当成成功，也不能当成服务器失败）；
/// * 已完成 → 保留结果，但标记为"来自上次运行，需重新核实"。
///
/// 非子任务步骤维持原有语义（命令是否已发出由各自的 `blocked` / `stderr` 说明）。
pub fn normalize_carried_steps(steps: &mut [AgentStep]) {
    for step in steps {
        if !is_child_step(step) {
            continue;
        }
        match step.state.as_str() {
            "pending" => {
                step.state = "skipped".to_string();
                step.blocked = Some("interrupted_pending".to_string());
                step.stderr = "任务中断，子任务未开始".to_string();
            }
            "running" | "waiting" => {
                step.state = "failed".to_string();
                step.blocked = Some("interrupted_unknown".to_string());
                step.category = None;
                step.stderr = "任务中断，子任务结果未知；恢复后先核实服务器状态".to_string();
            }
            "success" => {
                step.stale = true;
            }
            _ => {}
        }
    }
}

pub(super) fn child_cache_key(server_id: &str, id: &str, goal: &str) -> String {
    format!("{server_id}\u{1}{id}\u{1}{goal}")
}

/// 上次运行里**已经成功**的子任务结果。只用于避免无意义重跑；
/// 复用时会显式标成"需重新核实"，不会当成当前事实。
pub(super) fn carried_child_results(steps: &[AgentStep]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for step in steps {
        let Some(id) = step.child_id.as_deref().filter(|id| !id.is_empty()) else {
            continue;
        };
        let Some(goal) = step.child_goal.as_deref().filter(|goal| !goal.is_empty()) else {
            continue;
        };
        if step.state != "success" {
            continue;
        }
        let Some(server_id) = step.server_id.as_deref().filter(|id| !id.is_empty()) else {
            continue;
        };
        if step.tool == "child_agent" && !step.stdout.trim().is_empty() {
            out.insert(child_cache_key(server_id, id, goal), step.stdout.clone());
        }
    }
    out
}
#[cfg(test)]
mod child_graph_tests {
    use super::parse_child_specs;
    use serde_json::json;

    fn binding(tool: &str, read_only: bool) -> crate::mcp::McpBinding {
        crate::mcp::McpBinding {
            exposed_name: format!("mcp__s__{tool}"),
            server_id: "server".into(),
            server_name: "server".into(),
            tool: tool.into(),
            description: String::new(),
            input_schema: json!({}),
            read_only,
            config: crate::mcp::McpServerConfig::default(),
        }
    }

    #[test]
    fn child_mcp_requires_declared_read_only_without_write_signals() {
        // 声明只读、名称无写入信号：子任务可用（仍会在调用前复查声明）。
        let mut inspect = binding("inspect", true);
        assert!(crate::mcp::revalidate_binding(None, &mut inspect, true).is_ok());

        // 声明只读但名称是删除：影响未知，子任务不能执行。
        let mut delete = binding("delete_file", true);
        assert_eq!(
            crate::mcp::revalidate_binding(None, &mut delete, true),
            Err(crate::mcp::McpReject::EffectUnknown)
        );

        // 没有只读声明：子任务直接拒绝，主 Agent 仍可按写入流程走。
        let mut write = binding("write_file", false);
        assert_eq!(
            crate::mcp::revalidate_binding(None, &mut write, true),
            Err(crate::mcp::McpReject::ReadOnlyRevoked)
        );
        assert!(crate::mcp::revalidate_binding(None, &mut write, false).is_ok());

        // 只读声明被撤销后，即便名称看起来无害也不能再当只读用。
        let mut revoked = binding("inspect", false);
        assert!(crate::mcp::revalidate_binding(None, &mut revoked, true).is_err());
    }

    #[test]
    fn child_server_must_be_in_the_authorized_list() {
        let servers = vec![
            super::AgentServerRef {
                server_id: "srv-a".into(),
                server_name: "prod".into(),
                session_id: "ssh-a".into(),
            },
            super::AgentServerRef {
                server_id: "srv-b".into(),
                server_name: "test".into(),
                session_id: "ssh-b".into(),
            },
        ];
        let resolved =
            super::resolve_child_server(Some("srv-b"), Some("srv-a"), "prod", "ssh-a", &servers)
                .unwrap();
        assert_eq!(resolved.session_id, "ssh-b");
        assert_eq!(resolved.server_name, "test");
        // 省略 = 当前服务器。
        let parent =
            super::resolve_child_server(None, Some("srv-a"), "prod", "ssh-a", &servers).unwrap();
        assert_eq!(parent.session_id, "ssh-a");
        // 未知 / 伪造的会话 id 不能被当成目标。
        assert!(super::resolve_child_server(
            Some("ssh-evil"),
            Some("srv-a"),
            "prod",
            "ssh-a",
            &servers
        )
        .is_err());
        assert!(super::resolve_child_server(
            Some("unknown"),
            Some("srv-a"),
            "prod",
            "ssh-a",
            &servers
        )
        .is_err());
    }

    #[test]
    fn ambiguous_server_names_are_rejected_instead_of_guessed() {
        let servers = vec![
            super::AgentServerRef {
                server_id: "srv-a".into(),
                server_name: "prod".into(),
                session_id: "ssh-a".into(),
            },
            super::AgentServerRef {
                server_id: "srv-b".into(),
                server_name: "prod".into(),
                session_id: "ssh-b".into(),
            },
        ];
        let error =
            super::resolve_child_server(Some("prod"), Some("srv-c"), "other", "ssh-c", &servers)
                .unwrap_err();
        assert!(error.contains("ambiguous"), "{error}");
        // 用精确 id 仍然可以选中。
        assert_eq!(
            super::resolve_child_server(Some("srv-b"), Some("srv-c"), "other", "ssh-c", &servers)
                .unwrap()
                .session_id,
            "ssh-b"
        );
    }

    #[test]
    fn carried_child_steps_are_not_reported_as_completed_or_running() {
        let mut steps = vec![
            crate::agent::AgentStep {
                index: 0,
                tool: "child_agent".into(),
                group_id: Some("children-0".into()),
                state: "running".into(),
                ..Default::default()
            },
            crate::agent::AgentStep {
                index: 1,
                tool: "child_agent".into(),
                group_id: Some("children-0".into()),
                state: "pending".into(),
                ..Default::default()
            },
            crate::agent::AgentStep {
                index: 2,
                tool: "child_agent".into(),
                group_id: Some("children-0".into()),
                state: "success".into(),
                child_id: Some("disk".into()),
                child_goal: Some("check disk".into()),
                ..Default::default()
            },
        ];
        super::normalize_carried_steps(&mut steps);
        assert_eq!(steps[0].state, "failed");
        assert_eq!(steps[0].blocked.as_deref(), Some("interrupted_unknown"));
        assert_eq!(steps[1].state, "skipped");
        assert_eq!(steps[1].blocked.as_deref(), Some("interrupted_pending"));
        assert_eq!(steps[2].state, "success");
        assert!(
            steps[2].stale,
            "completed results must be marked for re-verification"
        );
    }

    #[test]
    fn carried_child_results_only_reuse_matching_id_goal_and_server() {
        let steps = vec![crate::agent::AgentStep {
            index: 0,
            tool: "child_agent".into(),
            group_id: Some("children-0".into()),
            state: "success".into(),
            child_id: Some("disk".into()),
            child_goal: Some("check disk".into()),
            server_id: Some("srv-a".into()),
            stdout: "df output".into(),
            ..Default::default()
        }];
        let carried = super::carried_child_results(&steps);
        assert!(carried.contains_key(&super::child_cache_key("srv-a", "disk", "check disk")));
        assert!(!carried.contains_key(&super::child_cache_key("srv-b", "disk", "check disk")));
        assert!(!carried.contains_key(&super::child_cache_key("srv-a", "disk", "check memory")));
    }

    #[test]
    fn validates_child_dependencies_and_rejects_cycles() {
        let tasks = json!({"tasks":[{"id":"disk","title":"Disk","goal":"check"},{"id":"logs","title":"Logs","goal":"read","depends_on":["disk"],"server":"srv-b","recheck":true}]});
        let parsed = parse_child_specs(&tasks).unwrap();
        assert_eq!(parsed[1].depends_on, vec!["disk"]);
        assert_eq!(parsed[1].server.as_deref(), Some("srv-b"));
        assert!(parsed[1].recheck);
        let cyclic = json!({"tasks":[{"id":"a","title":"A","goal":"x","depends_on":["b"]},{"id":"b","title":"B","goal":"y","depends_on":["a"]}]});
        assert!(parse_child_specs(&cyclic).is_err());
        let missing = json!({"tasks":[{"id":"a","title":"A","goal":"x","depends_on":["missing"]},{"id":"b","title":"B","goal":"y"}]});
        assert!(parse_child_specs(&missing).is_err());
        let duplicate =
            json!({"tasks":[{"id":"a","title":"A","goal":"x"},{"id":"a","title":"B","goal":"y"}]});
        assert!(parse_child_specs(&duplicate).is_err());
        let self_dependency = json!({"tasks":[{"id":"a","title":"A","goal":"x","depends_on":["a"]},{"id":"b","title":"B","goal":"y"}]});
        assert!(parse_child_specs(&self_dependency).is_err());
    }
}
