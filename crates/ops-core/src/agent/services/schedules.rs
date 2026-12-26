use super::*;
#[allow(clippy::too_many_arguments)]
pub(super) async fn discover(
    mgr: &SshSessionManager,
    registry: &ServiceRegistry,
    workspace_id: Option<&str>,
    server_id: Option<&str>,
    server_name: &str,
    session_id: &str,
    permission_mode: PermissionMode,
    now: i64,
    kind_filter: &str,
    text_filter: &str,
    matches_filter: &(impl Fn(&str) -> bool + Sync),
    out: &mut Vec<ServiceListItem>,
) {
    // 12. systemd Timers（定时任务单元：过滤系统内置维护定时器，聚焦业务定时任务）
    if matches!(kind_filter, "timer" | "cron") || (kind_filter == "all" && !text_filter.is_empty())
    {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "command -v systemctl >/dev/null 2>&1 && systemctl list-units --type=timer --all --no-legend --no-pager 2>/dev/null",
                Duration::from_secs(6),
            )
            .await
        {
            for line in res.stdout.lines().take(50) {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() < 4 {
                    continue;
                }
                let unit = cols[0].trim_start_matches('●').trim();
                if !unit.ends_with(".timer") {
                    continue;
                }
                if is_os_plumbing_timer(unit) && text_filter.is_empty() {
                    continue;
                }
                let active = cols[2];
                let sub = cols[3];
                let desc = if cols.len() > 4 { cols[4..].join(" ") } else { String::new() };
                let activates = Some(unit.trim_end_matches(".timer").to_string() + ".service");
                let summary = if desc.is_empty() {
                    format!("Timer · {}", activates.as_deref().unwrap_or(""))
                } else {
                    desc
                };
                if !matches_filter(&format!("timer {unit} {summary}")) {
                    continue;
                }
                let status = map_systemd_status(active, sub);
                let target = ServiceTarget::SystemdTimer {
                    timer: unit.to_string(),
                    activates,
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::SystemdTimer,
                    name: unit.to_string(),
                    status,
                    status_text: format!("{active} ({sub})"),
                    summary,
                    target,
                    actions,
                    verified_at: now,
                    from_history: false,
config_paths: Vec::new(),
ports: Vec::new(),
evidence: Vec::new(),
managed_label: None,
                });
            }
        }
    }

    // 13. Cron Jobs（按需查询 `cron` / `timer` 或关键词命中时枚举 /etc/cron.d 与当前用户 crontab，只读）
    if matches!(kind_filter, "cron" | "timer") {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "crontab -l 2>/dev/null; echo '__BLS_CROND__'; for f in /etc/cron.d/*; do [ -f \"$f\" ] && echo \"__FILE__:$f\" && cat \"$f\" 2>/dev/null; done",
                Duration::from_secs(6),
            )
            .await
        {
            let (user_raw, crond_raw) = res.stdout.split_once("__BLS_CROND__").unwrap_or((&res.stdout, ""));
            let mut cron_count = 0usize;
            for (idx, (schedule, cmd_text)) in parse_cron_entries(user_raw, false).into_iter().enumerate() {
                if cron_count >= 30 {
                    break;
                }
                let name = format!("crontab #{}", idx + 1);
                let summary = format!("{schedule} · {cmd_text}");
                if !matches_filter(&format!("cron {name} {summary}")) {
                    continue;
                }
                let target = ServiceTarget::Cron {
                    name: name.clone(),
                    schedule,
                    source_path: None,
                };
                let actions = compute_service_actions(&target, ServiceStatus::Enabled, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Cron,
                    name,
                    status: ServiceStatus::Enabled,
                    status_text: "已启用".to_string(),
                    summary,
                    target,
                    actions,
                    verified_at: now,
                    from_history: false,
config_paths: Vec::new(),
ports: Vec::new(),
evidence: Vec::new(),
managed_label: None,
                });
                cron_count += 1;
            }
            let mut current_file: Option<String> = None;
            let mut file_buf = String::new();
            let flush_crond = |file: &str,
                               buf: &str,
                               cron_count: &mut usize,
                               out: &mut Vec<ServiceListItem>| {
                let base = file.rsplit('/').next().unwrap_or(file);
                for (idx, (schedule, cmd_text)) in parse_cron_entries(buf, true).into_iter().enumerate() {
                    if *cron_count >= 40 {
                        break;
                    }
                    let name = if idx == 0 {
                        base.to_string()
                    } else {
                        format!("{base} #{}", idx + 1)
                    };
                    let summary = format!("{schedule} · {cmd_text}");
                    if !matches_filter(&format!("cron {name} {file} {summary}")) {
                        continue;
                    }
                    let target = ServiceTarget::Cron {
                        name: name.clone(),
                        schedule,
                        source_path: Some(file.to_string()),
                    };
                    let actions =
                        compute_service_actions(&target, ServiceStatus::Enabled, permission_mode, true, true);
                    out.push(ServiceListItem {
                        service_id: registry.next_id("svc"),
                        workspace_id: workspace_id.map(str::to_string),
                        server_id: server_id.map(str::to_string),
                        server_name: server_name.to_string(),
                        session_id: session_id.to_string(),
                        kind: ServiceKind::Cron,
                        name,
                        status: ServiceStatus::Enabled,
                        status_text: "已启用".to_string(),
                        summary,
                        target,
                        actions,
                        verified_at: now,
                        from_history: false,
config_paths: Vec::new(),
ports: Vec::new(),
evidence: Vec::new(),
managed_label: None,
                    });
                    *cron_count += 1;
                }
            };
            for line in crond_raw.lines() {
                if let Some(path) = line.strip_prefix("__FILE__:") {
                    if let Some(prev) = current_file.take() {
                        flush_crond(&prev, &file_buf, &mut cron_count, out);
                        file_buf.clear();
                    }
                    current_file = Some(path.trim().to_string());
                } else if current_file.is_some() {
                    file_buf.push_str(line);
                    file_buf.push('\n');
                }
            }
            if let Some(prev) = current_file.take() {
                flush_crond(&prev, &file_buf, &mut cron_count, out);
            }
        }
    }
}
