mod ai;
mod database;
pub use database::*;
mod mail;
mod mail_view;
pub(crate) mod notify;
mod worker;

use crate::{
    db::{self, AppDb},
    safe,
    state::AppState,
};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
use tauri::{AppHandle, State};
use uuid::Uuid;

pub use mail::*;
pub use mail_view::*;
pub use notify::*;
pub use worker::start_security_workers;

macro_rules! asset {
    ($file:literal) => {
        include_str!(concat!("../../../../scripts/security/openresty/", $file))
    };
}

fn ipc<T>(r: Result<T>) -> Result<T, String> {
    r.map_err(|e| e.to_string())
}

fn uid() -> String {
    Uuid::new_v4().to_string()
}

fn identity(conn: &Connection, id: &str) -> Result<String> {
    let s = db::get_server(conn, id)?.context("服务器已删除")?;
    Ok(serde_json::to_string(&(
        s.id,
        s.host,
        s.port,
        s.username,
        s.credential_id,
        s.proxy_jump_id,
    ))?)
}

fn session_candidates(conn: &Connection, id: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT s.id FROM ssh_sessions s JOIN servers v ON v.id=s.server_id
         WHERE s.server_id=?1 AND s.server_host=v.host AND s.server_port=v.port AND s.username=v.username
         AND s.status='connected' ORDER BY s.connected_at DESC",
    )?;
    let rows = stmt.query_map([id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn session(conn: &Connection, id: &str) -> Result<String> {
    session_candidates(conn, id)?
        .into_iter()
        .next()
        .context("请先连接目标服务器")
}

fn audit(c: &Connection, id: &str, action: &str, detail: &str) -> Result<()> {
    c.execute(
        "INSERT INTO security_audit(server_id,at,action,detail) VALUES(?1,?2,?3,?4)",
        params![id, AppDb::now(), action, detail],
    )?;
    Ok(())
}

async fn remote(
    state: &AppState,
    sid: &str,
    script: &str,
    input: Value,
    seconds: u64,
) -> Result<Value> {
    let cmd = format!(
        "python3 -I -c {} {}",
        safe::shell_quote(script),
        safe::shell_quote(&input.to_string())
    );
    let output = state
        .ssh
        .exec(sid, &cmd, Duration::from_secs(seconds))
        .await
        .map_err(|_| anyhow::anyhow!("OPS 未收到 SSH 执行结果，服务器状态未确认"))?;
    ensure!(output.exit_code != Some(127), "需要远端 Python 3.8+");
    ensure!(
        output.exit_code == Some(0) && !output.truncated,
        "采集端未正常返回，请核对 Python 版本、权限与连接"
    );
    let v: Value = serde_json::from_str(&output.stdout).context("采集端返回格式异常")?;
    if let Some(error) = v.get("error") {
        anyhow::bail!(match error.as_str() {
            Some("missing_tool") => "缺少所需的管理工具，请检查 systemctl、docker、kubectl 或 k3s",
            Some("too_many_objects") => "返回对象过多，请缩小检查范围",
            Some("missing_target") => "未找到目标，请核实服务名、容器名或命名空间",
            Some("service_unavailable") => "无法确认服务状态，请检查工具权限、运行环境和连接",
            Some("log_missing") if input["source"] == "waf" => {
                "未找到 ModSecurity 审计日志。请核对 SecAuditLog 路径和审计日志是否已启用。容器部署请填写宿主机挂载路径。"
            }
            Some("log_missing") => "日志路径不存在，请检测可用日志或填写服务器上的实际路径。",
            Some("log_denied") =>
                "当前 SSH 账号无权读取日志或访问上级目录，请核对目录访问权限和文件读取权限。",
            Some("log_not_file") => "该路径不是普通日志文件，请选择具体的日志文件。",
            Some("log_unsafe") => "路径含链接或不受支持的字符，请填写允许目录内的真实文件路径。",
            _ => "采集失败，未能确认具体原因，请检查采集器和日志状态。",
        })
    }
    Ok(v)
}

fn plan(site: &str, apply: &str) -> Value {
    json!({"site":site,"apply":apply,"assets":{
        "ip-watch.lua":asset!("ip-watch.lua"),"http.conf":asset!("http.conf.example"),
        "server.conf":asset!("server.conf.example")
    }})
}

#[tauri::command]
pub fn security_export_node(input: WatchInput) -> Result<String, String> {
    ipc((|| {
        validate(&input)?;
        ensure!(!service_source(&input.source), "服务状态仅支持桌面端值守");
        let folder = dirs::download_dir()
            .or_else(dirs::document_dir)
            .context("没有可用的下载目录")?
            .join(format!("bls-watch-{}", uid()));
        std::fs::create_dir(&folder)?;
        let config = json!({"source":input.source,"path":input.path,"alias":"security-node",
            "mail":input.mail,"threshold":input.threshold,"heartbeat":""});
        for (name, contents) in [
            ("collect.py", asset!("collect.py")),
            ("watch_node.py", asset!("watch_node.py")),
            ("mail.html", asset!("mail.html")),
            ("mail_signals.json", asset!("mail_signals.json")),
            ("README.md", asset!("NODE.md")),
        ] {
            std::fs::write(folder.join(name), contents)?;
        }
        std::fs::write(folder.join("ops-works.png"), mail_view::LOGO)?;
        std::fs::write(
            folder.join("node.json"),
            serde_json::to_vec_pretty(&config)?,
        )?;
        Ok(folder.to_string_lossy().into_owned())
    })())
}

#[tauri::command]
pub async fn security_probe(
    state: State<'_, AppState>,
    server_id: String,
    site: String,
    logs_only: Option<bool>,
) -> Result<Value, String> {
    let sid = ipc(state.db.open().and_then(|c| session(&c, &server_id)))?;
    if logs_only.unwrap_or(false) {
        let mut logs = ipc(remote(
            &state,
            &sid,
            asset!("manage.py"),
            json!({"logsOnly":true}),
            12,
        )
        .await)?;
        logs["sessionId"] = json!(sid);
        return Ok(logs);
    }
    let mut preview = ipc(remote(&state, &sid, asset!("manage.py"), plan(&site, ""), 12).await)?;
    preview["sessionId"] = json!(sid);
    Ok(preview)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogAccessApproval {
    session_id: String,
    token: String,
    mode: String,
    protected_paths: Vec<String>,
    confirmed: bool,
}

fn check_log_change(path: &str, session: &str, approval: &LogAccessApproval) -> Result<()> {
    ensure!(
        approval.confirmed && matches!(approval.mode.as_str(), "ask" | "full"),
        "需要确认且当前权限允许写入"
    );
    ensure!(
        approval.session_id == session && approval.token.len() == 64,
        "连接已变化，请重新检查"
    );
    ensure!(
        !approval
            .protected_paths
            .iter()
            .any(|root| safe::is_within(path, root) || safe::is_within(root, path)),
        "目标包含受保护路径，拒绝自动变更"
    );
    Ok(())
}

#[tauri::command]
pub async fn security_log_access(
    state: State<'_, AppState>,
    server_id: String,
    source: String,
    path: String,
    approval: Option<LogAccessApproval>,
) -> Result<Value, String> {
    let sid = ipc(state.db.open().and_then(|c| session(&c, &server_id)))?;
    let mut input = json!({"source":source,"path":path});
    if let Some(a) = &approval {
        ipc(check_log_change(&path, &sid, a))?;
        input["token"] = json!(a.token);
        ipc(state.db.open().and_then(|c| {
            audit(
                &c,
                &server_id,
                "log_access",
                &format!("{path} · 已确认，等待复查"),
            )
        }))?;
    }
    let mut report = ipc(remote(&state, &sid, asset!("log_access.py"), input, 15).await)?;
    if let Some(note) = report["note"].as_str() {
        if approval.is_some() {
            ipc(state.db.open().and_then(|c| {
                audit(
                    &c,
                    &server_id,
                    "log_access",
                    &format!("{path} · 未确认成功"),
                )
            }))?;
        }
        return Err(note.to_owned());
    }
    if approval.is_some() {
        if report["done"] != true {
            return Err("未确认权限变更结果，请重新检测。".into());
        }
        ipc(state.db.open().and_then(|c| {
            audit(
                &c,
                &server_id,
                "log_access",
                &format!("{path} · 已复查可读"),
            )
        }))?;
    }
    report["sessionId"] = json!(sid);
    Ok(report)
}

#[cfg(test)]
mod log_access_tests {
    use super::*;

    #[test]
    fn log_repair_checks_confirmation_session_permission_and_protected_paths() {
        let mut a = LogAccessApproval {
            session_id: "session".into(),
            token: "a".repeat(64),
            mode: "ask".into(),
            protected_paths: vec![],
            confirmed: false,
        };
        let path = "/var/log/modsec_audit.log";
        assert!(check_log_change(path, "session", &a).is_err());
        a.confirmed = true;
        assert!(check_log_change(path, "session", &a).is_ok());
        assert!(check_log_change(path, "other", &a).is_err());
        a.mode = "readonly".into();
        assert!(check_log_change(path, "session", &a).is_err());
        a.mode = "full".into();
        a.protected_paths.push("/var/log".into());
        assert!(check_log_change(path, "session", &a).is_err());
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectorApproval {
    server_id: String,
    session_id: String,
    site: String,
    token: String,
    undo: bool,
    mode: String,
    protected_paths: Vec<String>,
    confirmed: bool,
}

#[tauri::command]
pub async fn security_apply(
    state: State<'_, AppState>,
    approval: CollectorApproval,
) -> Result<Value, String> {
    ipc(apply(&state, approval).await)
}

async fn apply(state: &AppState, a: CollectorApproval) -> Result<Value> {
    ensure!(
        a.confirmed && matches!(a.mode.as_str(), "ask" | "full") && a.token.len() == 64,
        "需要确认且当前权限允许写入"
    );
    let id = &a.server_id;
    ensure!(
        session(&state.db.open()?, id)? == a.session_id,
        "连接已变化，请重新预览"
    );
    let p = remote(
        state,
        &a.session_id,
        asset!("manage.py"),
        plan(&a.site, ""),
        12,
    )
    .await?;
    ensure!(
        p["token"].as_str() == Some(a.token.as_str()) && p["installed"] == a.undo,
        "预览已变化，请重新确认"
    );
    for path in p["changes"].as_array().context("缺少变更范围")? {
        let path = path.as_str().context("路径无效")?;
        ensure!(
            !a.protected_paths
                .iter()
                .any(|s| safe::is_within(path, s) || safe::is_within(s, path)),
            "目标包含受保护路径，拒绝自动变更"
        );
    }
    let action = if a.undo { "uninstall" } else { "install" };
    audit(
        &state.db.open()?,
        id,
        action,
        &format!("{} · {} · 待确认结果", a.site, a.token),
    )?;
    let result = remote(
        state,
        &a.session_id,
        asset!("manage.py"),
        plan(&a.site, &a.token),
        65,
    )
    .await;
    let conn = state.db.open()?;
    let v = match result {
        Ok(v) => v,
        Err(e) => {
            audit(&conn, id, action, "结果未知，请核对现场")?;
            return Err(e);
        }
    };
    if v["done"] != true || v["installed"] != !a.undo {
        let note = v["note"].as_str().unwrap_or("未确认变更结果");
        audit(&conn, id, action, note)?;
        anyhow::bail!("{}", note);
    }
    if a.undo {
        conn.execute("UPDATE security_watch SET enabled=0,revision=?2 WHERE server_id=?1 AND path='/var/log/bls-ops/ip-events.jsonl'",params![id,uid()])?;
    }
    audit(&conn, id, action, "已重载，已观察到新工作进程")?;
    Ok(v)
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct WatchInput {
    pub server_id: String,
    pub source: String,
    pub path: String,
    pub threshold: i64,
    pub ai: bool,
    pub mail: i64,
    #[serde(default)]
    pub channels: Option<Vec<String>>,
    #[serde(default)]
    pub create_only: bool,
}

fn service_source(source: &str) -> bool {
    matches!(
        source,
        "nginx" | "systemd" | "docker" | "kubernetes" | "nodes"
    )
}

fn collector(source: &str) -> &'static str {
    if service_source(source) {
        asset!("service_watch.py")
    } else {
        asset!("collect.py")
    }
}

fn validate_target(source: &str, path: &str) -> bool {
    let Some((kind, name)) = path.split_once(':') else {
        return false;
    };
    if kind != source || name.is_empty() {
        return false;
    }
    let safe_name = name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c));
    match source {
        "nginx" => matches!(name, "nginx.service" | "openresty.service"),
        "systemd" => {
            name.len() <= 119
                && name.ends_with(".service")
                && name.as_bytes()[0].is_ascii_alphanumeric()
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_.@-".contains(&c))
        }
        "docker" => name == "*" || (safe_name && name.len() <= 128),
        "nodes" => name == "*",
        "kubernetes" => {
            name == "*"
                || (safe_name
                    && name.len() <= 63
                    && !name.ends_with('-')
                    && name
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'))
        }
        _ => false,
    }
}

fn validate(w: &WatchInput) -> Result<()> {
    ensure!(
        (1..=10000).contains(&w.threshold) && (0..=3).contains(&w.mail),
        "告警参数无效"
    );
    if service_source(&w.source) {
        ensure!(validate_target(&w.source, &w.path), "服务目标无效");
        return Ok(());
    }
    ensure!(
        matches!(
            w.source.as_str(),
            "lua" | "access" | "auth" | "service" | "waf" | "audit" | "firewall"
        ),
        "来源类型无效"
    );
    let path = safe::validate_abs_path(&w.path, "日志路径")?;
    ensure!(
        [
            "/var/log/",
            "/usr/local/openresty/nginx/logs/",
            "/usr/local/nginx/logs/",
            "/www/wwwlogs/"
        ]
        .iter()
        .any(|s| path.starts_with(*s))
            && !path.contains("//")
            && path.len() < 512,
        "请选择系统或网关日志目录下的普通文件"
    );

    Ok(())
}

#[tauri::command]
pub async fn security_watch(
    state: State<'_, AppState>,
    input: WatchInput,
    once: bool,
) -> Result<Value, String> {
    ipc(watch(&state, input, once).await)
}

async fn watch(state: &AppState, w: WatchInput, once: bool) -> Result<Value> {
    validate(&w)?;
    let (sid, binding, model) = {
        let c = state.db.open()?;
        let model = if w.ai && !once {
            ai::binding(&c)?
        } else {
            String::new()
        };
        (
            session(&c, &w.server_id)?,
            identity(&c, &w.server_id)?,
            model,
        )
    };
    let report = remote(
        state,
        &sid,
        collector(&w.source),
        json!({"path":w.path,"source":w.source,"cursor":{},"once":once}),
        15,
    )
    .await?;
    let mut conn = state.db.open()?;
    let tx = conn.transaction()?;
    ensure!(
        binding == identity(&tx, &w.server_id)? && sid == session(&tx, &w.server_id)?,
        "目标已变化，请重试"
    );
    if once {
        let results = worker::samples(&report)?;
        audit(&tx, &w.server_id, "inspect", &w.path)?;
        tx.commit()?;
        return Ok(
            json!({"events":results,"invalid":report["invalid"],"gap":report["gap"],"checked":report["checked"].as_u64()}),
        );
    }
    let routes = if w.mail == 0 {
        vec![]
    } else {
        let ids = match &w.channels {
            Some(v) => v.clone(),
            None => vec![mail::config(&tx)?.context("请先配置通知渠道")?.1],
        };
        ensure!(!ids.is_empty(), "请选择通知渠道");
        notify::validate_routes(&tx, &ids)?;
        ids
    };
    let revision = uid();
    let prior:Option<(String,String,String,String,String)>=tx.query_row(
        "SELECT id,binding,source,cursor,revision FROM security_watch WHERE server_id=?1 AND path=?2",
        params![w.server_id,w.path],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional()?;
    let mut cursor = report["cursor"].to_string();
    let mut id = uid();
    if let Some((previous, old, kind, pos, _)) = prior {
        ensure!(!w.create_only, "这份日志已有值守任务，请直接编辑。");
        ensure!(
            old == binding && kind == w.source,
            "服务器身份或来源类型已变化，请先移除旧订阅"
        );
        if !service_source(&w.source) {
            cursor = pos;
        }
        id = previous;
    }
    tx.execute("INSERT INTO security_watch(id,server_id,binding,source,path,enabled,threshold,ai,mail,revision,cursor,last_read)
        VALUES(?1,?2,?3,?4,?5,1,?6,?7,?8,?9,?10,?11)
        ON CONFLICT(id) DO UPDATE SET enabled=1,threshold=excluded.threshold,ai=excluded.ai,
        mail=excluded.mail,revision=excluded.revision,last_attempt=0",
        params![id,w.server_id,binding,w.source,w.path,w.threshold,model,w.mail,revision,cursor,AppDb::now()])?;
    tx.execute(
        "UPDATE security_watch SET channels=?2 WHERE id=?1",
        params![id, serde_json::to_string(&routes)?],
    )?;
    tx.execute(
        "UPDATE notify_job SET status='cancelled' WHERE owner=?1 AND status='queued'
        AND channel NOT IN (SELECT value FROM json_each(?2))",
        params![id, serde_json::to_string(&routes)?],
    )?;
    if w.mail == 0 {
        mail::cancel(&tx, &id)?;
    }
    if !w.ai {
        tx.execute("UPDATE security_incident SET ai_state='' WHERE watch_id=?1 AND ai_state IN ('queued','running')",[&id])?;
    }
    audit(&tx, &w.server_id, "watch", &w.path)?;
    tx.commit()?;
    Ok(json!({"id":id}))
}

#[tauri::command]
pub fn security_action(
    state: State<'_, AppState>,
    id: String,
    action: String,
    revision: Option<String>,
) -> Result<(), String> {
    ipc((|| {
        let mut c = state.db.open()?;
        let t = c.transaction()?;
        let now = AppDb::now();
        if action == "retry" {
            worker::retry(
                &t,
                &state.watch_polls,
                &id,
                revision.as_deref().context("缺少值守版本")?,
            )?;
        } else if matches!(action.as_str(), "pause" | "remove") {
            let server: String = t.query_row(
                "SELECT server_id FROM security_watch WHERE id=?1",
                [&id],
                |r| r.get(0),
            )?;
            mail::cancel(&t, &id)?;
            t.execute("UPDATE security_incident SET ai_state='' WHERE watch_id=?1 AND ai_state IN ('queued','running')",[&id])?;
            if action == "remove" {
                t.execute("DELETE FROM security_watch WHERE id=?1", [&id])?;
            } else {
                t.execute(
                    "UPDATE security_watch SET enabled=0,revision=?2 WHERE id=?1",
                    params![id, uid()],
                )?;
            }
            audit(&t, &server, &action, &id)?;
        } else {
            let (server, watch): (String, String) = t.query_row(
                "SELECT server_id,watch_id FROM security_incident WHERE id=?1",
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            match action.as_str() {
                "ack" | "closed" | "false_positive" | "open" => {
                    t.execute(
                        "UPDATE security_incident SET status=?2,muted_until=0 WHERE id=?1",
                        params![id, action],
                    )?;
                    if matches!(action.as_str(), "closed" | "false_positive") {
                        t.execute("UPDATE security_outbox SET state='cancelled' WHERE incident_id=?1 AND state='queued'",[&id])?;
                        t.execute("UPDATE notify_job SET status='cancelled' WHERE event=?1 AND status='queued'",[&id])?;
                    }
                }
                "mute" | "unmute" => {
                    let until = if action == "mute" { now + 3600000 } else { 0 };
                    t.execute(
                        "UPDATE security_incident SET muted_until=?2 WHERE id=?1",
                        params![id, until],
                    )?;
                }
                "analyze" => {
                    let binding: String = t
                        .query_row(
                            "SELECT ai FROM security_watch WHERE id=?1 AND enabled=1",
                            [&watch],
                            |r| r.get(0),
                        )
                        .optional()?
                        .context("需先开启此来源的值守")?;
                    ensure!(
                        !binding.is_empty() && binding == ai::binding(&t)?,
                        "请在值守设置中授权当前模型"
                    );
                    t.execute("UPDATE security_incident SET ai_state='queued' WHERE id=?1 AND ai_state!='running'",[&id])?;
                }
                _ => anyhow::bail!("不支持的操作"),
            }
            audit(&t, &server, &action, &id)?;
        }
        t.commit()?;
        Ok(())
    })())
}

fn rows(c: &Connection, sql: &str) -> Result<Vec<Value>> {
    let mut stmt = c.prepare(sql)?;
    let values = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    values
        .into_iter()
        .map(|s| Ok(serde_json::from_str(&s)?))
        .collect()
}

fn watch_rows(c: &Connection) -> Result<Vec<Value>> {
    rows(c,"SELECT json_object('id',id,'serverId',server_id,'path',path,'source',source,
            'enabled',enabled,'threshold',threshold,'ai',ai!='','mail',mail,'lastRead',last_read,'issue',issue,
            'channels',json(channels),'lastEvent',last_event,'lastLogAt',json_extract(cursor,'$.lastLogAt'),
            'lastAttempt',last_attempt,
            'database',json(CASE WHEN source='database' THEN cursor END),'revision',revision,
            'wafReady',json_extract(cursor,'$.wafReady'),'checked',json_extract(cursor,'$.checked'),'faults',json_extract(cursor,'$.faults')) FROM security_watch ORDER BY enabled DESC,path")
}

#[tauri::command]
pub fn security_snapshot(state: State<'_, AppState>) -> Result<Value, String> {
    ipc((|| {
        let c = state.db.open()?;
        let mut watches = watch_rows(&c)?;
        {
            let active = state.watch_polls.lock().unwrap_or_else(|e| e.into_inner());
            for watch in &mut watches {
                watch["collecting"] =
                    json!(active.contains(watch["id"].as_str().unwrap_or_default()));
            }
        }
        let incidents=rows(&c,"SELECT json_object('id',i.id,'serverId',i.server_id,'watchId',i.watch_id,
            'signal',signal,'ip',address,'basis',basis,'site',site,'route',route,'severity',severity,'status',status,
            'count',count,'firstSeen',first_seen,'lastSeen',last_seen,'mutedUntil',muted_until,'evidence',json(evidence),
            'assessment',assessment,'aiState',ai_state,'baseline',baseline,
            'delivery',coalesce((SELECT status||' '||label||' '||reason FROM notify_job WHERE event=i.id ORDER BY updated DESC LIMIT 1),
              (SELECT state||' '||reason FROM security_outbox WHERE incident_id=i.id ORDER BY rowid DESC LIMIT 1),''))
            FROM security_incident i ORDER BY status IN ('closed','false_positive','recovered'),severity,last_seen DESC LIMIT 500")?;
        let history = rows(
            &c,
            "SELECT json_object('serverId',server_id,'time',at,'action',action,'detail',detail)
            FROM security_audit ORDER BY id DESC LIMIT 100",
        )?;
        let channels=rows(&c,"SELECT json_object('id',id,'kind',kind,'name',name,'enabled',enabled) FROM notify_channel ORDER BY created")?;
        let model = db::default_provider(&c)?.map(|m| format!("{} · {}", m.name, m.model));
        Ok(
            json!({"watches":watches,"incidents":incidents,"history":history,"mail":mail::config(&c)?.map(|v|v.0),"model":model,"channels":channels}),
        )
    })())
}
