use crate::{
    agent::{redact, spawn_agent, AgentInput, AgentTurn, PermissionMode},
    db::{self, AppDb},
    safe,
    state::AppState,
};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::time::Duration;

mod schedule;
const GRACE_MS: i64 = 300_000;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spec {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    additional: Vec<ExtraTarget>,
    #[serde(default)]
    schedule: schedule::Schedule,
    #[serde(default)]
    channels: Vec<String>,
    #[serde(default)]
    notify: String,
    workspace_id: String,
    server_id: String,
    kind: String,
    title: String,
    prompt: String,
    source: String,
    repo: String,
    git_ref: String,
    attachment_id: String,
    file_name: String,
    path: String,
    sha256: String,
    target: String,
    output: String,
    health: String,
    locale: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExtraTarget {
    server_id: String,
    workspace_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationPolicy {
    mode: String,
    protected_paths: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkAutomation {
    id: String,
    spec: Spec,
    revision: i64,
    status: String,
    due_at: i64,
    result: String,
    updated_at: i64,
    #[serde(skip)]
    binding: String,
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<WorkAutomation> {
    let spec: String = r.get("spec")?;
    let spec = serde_json::from_str(&spec).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(WorkAutomation {
        id: r.get("id")?,
        spec,
        revision: r.get("revision")?,
        status: r.get("status")?,
        due_at: r.get("due_at")?,
        result: r.get("result")?,
        updated_at: r.get("updated_at")?,
        binding: r.get("binding")?,
    })
}

fn load(conn: &Connection, id: &str) -> Result<WorkAutomation> {
    Ok(conn.query_row("SELECT * FROM work_automations WHERE id=?1", [id], row)?)
}

pub fn recover_work_automations(db: &AppDb) -> Result<()> {
    db.open()?.execute(
        "UPDATE work_automations SET status='unknown', revision=revision+1, updated_at=?1,
         result='上次执行中断，请核对服务器实际版本。不会自动重试。' WHERE status='running'",
        [AppDb::now()],
    )?;
    Ok(())
}

fn identity(conn: &Connection, spec: &Spec) -> Result<(String, String)> {
    let server = db::get_server(conn, &spec.server_id)?.context("服务器配置已删除")?;
    let binding = serde_json::to_string(&(
        server.id,
        server.host,
        server.port,
        server.username,
        server.credential_id,
        server.proxy_jump_id,
    ))?;
    Ok((binding, server.name))
}

fn validate(spec: &Spec, policy: &AutomationPolicy) -> Result<()> {
    ensure!(
        !spec.workspace_id.is_empty() && !spec.server_id.is_empty(),
        "请绑定服务器对话"
    );
    ensure!(!spec.title.trim().is_empty(), "请填写任务名称");
    if spec.kind == "check" {
        ensure!(!spec.prompt.trim().is_empty(), "请填写巡检内容");
        return Ok(());
    }
    ensure!(spec.kind == "deploy", "不支持的任务类型");
    ensure!(
        matches!(policy.mode.as_str(), "ask" | "full"),
        "只读模式下不能发布"
    );
    let target = safe::validate_abs_path(&spec.target, "发布目录")?;
    ensure!(
        ["/opt/", "/srv/", "/var/www/", "/home/", "/data/", "/www/"]
            .iter()
            .any(|root| target.starts_with(*root))
            && !target.contains("//")
            && !target.ends_with('/')
            && target.split('/').skip(1).all(|s| !s.starts_with('.'))
            && target.matches('/').count() >= 3,
        "请指定独立站点目录，如 /opt/my-app/dist"
    );
    ensure!(
        !policy
            .protected_paths
            .iter()
            .any(|p| safe::is_within(target, p) || safe::is_within(p, target)),
        "发布目录与受保护路径重叠，不能无人值守发布"
    );
    ensure!(
        spec.output == "."
            || (!spec.output.starts_with('/')
                && spec
                    .output
                    .split('/')
                    .all(|s| !s.is_empty() && !s.starts_with('.'))),
        "产物目录须为相对路径，根目录请填 ."
    );
    if !spec.health.is_empty() {
        let url = reqwest::Url::parse(&spec.health)?;
        ensure!(
            url.scheme() == "http"
                && url.host_str() == Some("127.0.0.1")
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "健康检查仅支持 http://127.0.0.1:端口/路径"
        );
    }
    if spec.source == "git" {
        safe::validate_repo_url(&spec.repo)?;
        safe::validate_git_ref(&spec.git_ref)?;
        ensure!(
            (spec.repo.starts_with("https://") && !spec.repo.contains('@'))
                || (spec.repo.starts_with("git@") && spec.repo.contains(':')),
            "请使用不带密钥的 HTTPS 或 git@ 仓库地址"
        );
    } else {
        ensure!(
            spec.source == "file"
                && !spec.attachment_id.is_empty()
                && [&spec.workspace_id, &spec.attachment_id].iter().all(|id| id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')))
                && spec.sha256.len() == 64
                && spec.sha256.bytes().all(|b| b.is_ascii_hexdigit())
                && spec.path.contains(&format!(
                    "/.bls-ops/staging/{}/{}/",
                    spec.workspace_id, spec.attachment_id
                ))
                && !spec.path.split('/').any(|s| s == ".." || s == "."),
            "需要本对话校验过的暂存文件"
        );
    }
    Ok(())
}

fn ipc<T>(result: Result<T>) -> Result<T, String> {
    result.map_err(|e| e.to_string())
}

pub fn work_automation_list(state: &AppState) -> Result<Vec<WorkAutomation>, String> {
    ipc((|| {
        let conn = state.db.open()?;
        let mut stmt = conn.prepare("SELECT * FROM work_automations ORDER BY
            CASE status WHEN 'running' THEN 0 WHEN 'scheduled' THEN 1 WHEN 'draft' THEN 2 ELSE 3 END,
            CASE WHEN status='scheduled' THEN due_at ELSE -updated_at END")?;
        let items = stmt
            .query_map([], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(items)
    })())
}

pub fn work_automation_save(
    state: &AppState,
    id: Option<String>,
    revision: i64,
    mut spec: Spec,
    due_at: i64,
    schedule: bool,
    policy: AutomationPolicy,
) -> Result<WorkAutomation, String> {
    ipc((|| {
        let mut conn = state.db.open()?;
        let tx = conn.transaction()?;
        let now = AppDb::now();
        let extra = std::mem::take(&mut spec.additional);
        ensure!(
            extra.is_empty() || (extra.len() <= 19 && spec.kind == "check" && id.is_none()),
            "只允许新建巡检时选择多台服务器"
        );
        if schedule {
            schedule::prepare(&mut spec, due_at, &tx)?;
        }
        let body = serde_json::to_string(&spec)?;
        ensure!(body.len() < 24000, "任务内容过长");
        for text in [&spec.title, &spec.prompt] {
            ensure!(
                redact(text) == *text
                    && !text.contains("PRIVATE KEY-----")
                    && !text
                        .split_whitespace()
                        .any(|part| part.split_once("://").is_some_and(|(_, rest)| rest
                            .split('/')
                            .next()
                            .is_some_and(|host| host.contains('@')))),
                "请移除密钥后再创建自动化任务"
            );
        }
        ensure!(
            !spec.repo.contains(['?', '#'])
                && (!spec.repo.contains('@')
                    || spec
                        .repo
                        .strip_prefix("git@")
                        .is_some_and(|s| !s.contains('@')))
                && !spec.health.contains(['?', '@', '#']),
            "请移除地址中的密钥和查询参数"
        );
        let (status, binding) = if schedule {
            ensure!(due_at > now, "请选择将来的执行时间");
            validate(&spec, &policy)?;
            ("scheduled", identity(&tx, &spec)?.0)
        } else {
            ("draft", String::new())
        };
        let id = if let Some(id) = id {
            let changed = tx.execute(
                "UPDATE work_automations SET server_id=?1,spec=?2,binding=?3,
                status=?4,due_at=?5,revision=revision+1,result='',updated_at=?6
                WHERE id=?7 AND revision=?8 AND status IN ('draft','scheduled','paused')",
                params![
                    spec.server_id,
                    body,
                    binding,
                    status,
                    due_at,
                    now,
                    id,
                    revision
                ],
            )?;
            ensure!(changed == 1, "任务状态已变化，请重新打开");
            id
        } else {
            let id = uuid::Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO work_automations
                (id,server_id,spec,binding,status,due_at,revision,result,updated_at)
                VALUES (?1,?2,?3,?4,?5,?6,1,'',?7)",
                params![id, spec.server_id, body, binding, status, due_at, now],
            )?;
            id
        };
        let mut unique = std::collections::HashSet::from([spec.server_id.clone()]);
        for target in extra {
            ensure!(
                !target.workspace_id.is_empty() && unique.insert(target.server_id.clone()),
                "重复或无效的目标服务器"
            );
            spec.server_id = target.server_id;
            spec.workspace_id = target.workspace_id;
            let binding = identity(&tx, &spec)?.0;
            tx.execute("INSERT INTO work_automations(id,server_id,spec,binding,status,due_at,revision,result,updated_at)
                VALUES (?1,?2,?3,?4,?5,?6,1,'',?7)",
                params![uuid::Uuid::new_v4().to_string(),spec.server_id,serde_json::to_string(&spec)?,binding,status,due_at,now])?;
        }
        let saved = load(&tx, &id)?;
        tx.commit()?;
        Ok(saved)
    })()).inspect(|_| state.changed("work-automation-changed"))
}

pub fn work_automation_change(
    state: &AppState,
    id: String,
    revision: i64,
    action: String,
) -> Result<(), String> {
    ipc((|| {
        let conn = state.db.open()?;
        let changed = match action.as_str() {
            "pause" => conn.execute(
                "UPDATE work_automations SET status='paused',revision=revision+1,
                updated_at=?3 WHERE id=?1 AND revision=?2 AND status='scheduled'",
                params![id, revision, AppDb::now()],
            )?,
            "delete" => conn.execute(
                "DELETE FROM work_automations WHERE id=?1 AND revision=?2 AND status!='running'",
                params![id, revision],
            )?,
            _ => anyhow::bail!("未知操作"),
        };
        ensure!(changed == 1, "任务状态已变化，请刷新");
        Ok(())
    })())
    .inspect(|_| state.changed("work-automation-changed"))
}

// The webview only supplies a live session and current policy. The approved
// source, destination and due time are always reloaded from the same revision.
fn claim(
    db: &AppDb,
    id: &str,
    revision: i64,
    session: &str,
    policy: &AutomationPolicy,
) -> Result<Option<(WorkAutomation, String)>> {
    let mut conn = db.open()?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let job = load(&tx, id)?;
    let now = AppDb::now();
    if job.status != "scheduled" || revision != job.revision || now < job.due_at {
        return Ok(None);
    }
    let check = || -> Result<String> {
        validate(&job.spec, policy)?;
        let (binding, name) = identity(&tx, &job.spec)?;
        ensure!(job.binding == binding, "服务器配置已变化，请重新确认");
        Ok(name)
    };
    let (status, detail, name) = if now - job.due_at > GRACE_MS {
        (
            "missed",
            "超过执行时间 5 分钟，未补跑".to_owned(),
            String::new(),
        )
    } else if session.is_empty() {
        return Ok(None);
    } else {
        match check() {
            Err(error) => ("blocked", error.to_string(), String::new()),
            Ok(name) => {
                let ready: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM ssh_sessions s
                    JOIN servers v ON s.server_id=v.id WHERE s.id=?1 AND s.server_id=?2 AND s.status='connected'
                    AND s.server_host=v.host AND s.server_port=v.port AND s.username=v.username)
                    AND NOT EXISTS(SELECT 1 FROM work_automations WHERE server_id=?2 AND status='running')",
                    params![session, job.spec.server_id], |r| r.get(0))?;
                if !ready {
                    return Ok(None);
                }
                ("running", String::new(), name)
            }
        }
    };
    tx.execute(
        "UPDATE work_automations SET status=?1,result=?2,updated_at=?3,revision=revision+1
        WHERE id=?4 AND revision=?5",
        params![status, detail, now, id, revision],
    )?;
    let claimed = load(&tx, id)?;
    if claimed.status != "running" {
        schedule::completed(&tx, &claimed)?;
    }
    tx.commit()?;
    Ok(Some((claimed, name)))
}

pub async fn work_automation_run(
    app: crate::host::Host,
    state: &AppState,
    id: String,
    revision: i64,
    session_id: String,
    policy: AutomationPolicy,
) -> Result<Option<WorkAutomation>, String> {
    let session = if !session_id.is_empty() && state.ssh.is_connected(&session_id).await {
        session_id.as_str()
    } else {
        ""
    };
    let Some((job, name)) = ipc(claim(&state.db, &id, revision, session, &policy))? else {
        return Ok(None);
    };
    if job.status != "running" {
        return Ok(Some(job));
    }
    let (status, detail) = if job.spec.kind == "check" {
        inspect(
            app,
            state.clone(),
            &job.spec,
            session,
            name,
            policy.protected_paths,
        )
        .await
    } else {
        match publish(&state, session, &job.spec).await {
            Ok(result) => result,
            Err(error) => (
                "unknown",
                format!("未收到可靠发布结果，请人工核对，勿重复执行。{error}"),
            ),
        }
    };
    ipc((|| {
        let mut db = state.db.open()?;
        let conn = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let detail = redact(&detail).chars().take(6000).collect::<String>();
        let changed = conn.execute(
            "UPDATE work_automations SET status=?1,result=?2,updated_at=?3,revision=revision+1
            WHERE id=?4 AND revision=?5 AND status='running'",
            params![status, detail, AppDb::now(), id, job.revision],
        )?;
        ensure!(changed == 1, "执行状态已变化");
        let done = load(&conn, &id)?;
        schedule::completed(&conn, &done)?;
        conn.commit()?;
        Ok(Some(done))
    })())
    .inspect(|_| state.changed("work-automation-changed"))
}

async fn inspect(
    app: crate::host::Host,
    state: AppState,
    spec: &Spec,
    session: &str,
    server: String,
    protected_paths: Vec<String>,
) -> (&'static str, String) {
    let task_id = format!("automation-{}", uuid::Uuid::new_v4());
    let input = AgentInput {
        task_id: task_id.clone(),
        session_id: session.to_owned(),
        server,
        server_id: Some(spec.server_id.clone()),
        workspace_id: Some(spec.workspace_id.clone()),
        cwd: ".".into(),
        messages: vec![AgentTurn {
            role: "user".into(),
            content: spec.prompt.clone(),
        }],
        provider_id: None,
        model: None,
        child_model: None,
        child_provider_id: None,
        retry_child: None,
        locale: Some(spec.locale.clone()),
        reply_language: None,
        reasoning_effort: None,
        context_budget: None,
        capability: None,
        carry_usage: None,
        allow_sudo: false,
        auto_approve_writes: false,
        permission_mode: PermissionMode::ReadOnly,
        backup_before_write: true,
        backup_before_delete: true,
        backup_retention_days: 30,
        mcp_tools: vec![],
        servers: vec![],
        enabled_builtins: None,
        db: Some(state.db.clone()),
        plan_required: false,
        carry_plan: None,
        max_rounds: Some(10),
        command_timeout_seconds: Some(60),
        approval_timeout_seconds: Some(30),
        protected_paths,
        child_run: true,
        carry_steps: vec![],
        turn_parts: Default::default(),
    };
    if let Err(error) = spawn_agent(app, state.clone(), input).await {
        return ("failed", error);
    }
    let Some(handle) = state.agents.get(&task_id) else {
        return ("unknown", "巡检状态不可用".into());
    };
    loop {
        handle.reap_if_stale();
        let snapshot = handle.snapshot();
        if snapshot.terminal() {
            return if snapshot.status == "success" {
                ("success", snapshot.content)
            } else {
                ("failed", snapshot.error.unwrap_or(snapshot.content))
            };
        }
        tokio::time::sleep(Duration::from_millis(800)).await;
    }
}

async fn publish(state: &AppState, session: &str, spec: &Spec) -> Result<(&'static str, String)> {
    #[derive(Deserialize)]
    struct Report {
        status: String,
        detail: String,
    }
    let input = serde_json::json!({
        "source":spec.source, "repo":spec.repo, "ref":spec.git_ref, "path":spec.path,
        "workspace":spec.workspace_id, "attachment":spec.attachment_id, "sha":spec.sha256,
        "output":spec.output, "target":spec.target, "health":spec.health,
    });
    let command = format!(
        "python3 -I -c {} {}",
        safe::shell_quote(include_str!("work_automation/release.py")),
        safe::shell_quote(&input.to_string())
    );
    let output = state
        .ssh
        .exec(session, &command, Duration::from_secs(600))
        .await?;
    if output.exit_code == Some(127) && output.stderr.contains("python3") {
        return Ok(("failed", "服务器未找到 Python 3，未切换版本。".into()));
    }
    ensure!(
        !output.truncated && output.exit_code == Some(0),
        "{}",
        output.stderr
    );
    let report: Report = serde_json::from_str(&output.stdout)?;
    let status = match report.status.as_str() {
        "success" => "success",
        "failed" => "failed",
        _ => "unknown",
    };
    Ok((status, report.detail))
}
