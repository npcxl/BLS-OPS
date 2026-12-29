//! Local, server-scoped recovery hints. A row contains an enum key, never
//! shell input, output, arguments, paths, or prose from a model or a host.
use anyhow::{ensure, Result};
use rusqlite::{params, Connection};
use rust_ops_common::{
    events::{AgentToolStatus, AgentToolStep},
    ids::ServerId,
};
use rust_ops_storage::Store;
use rust_ops_ui::theme::Language;

const TTL: i64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    Parent,
    ParentLs,
    ComposePlugin,
    ComposeLegacy,
    Ss,
    Netstat,
}

impl Method {
    fn key(self) -> &'static str {
        match self {
            Self::Parent => "parent",
            Self::ParentLs => "parent-ls",
            Self::ComposePlugin => "compose-plugin",
            Self::ComposeLegacy => "compose-legacy",
            Self::Ss => "ss",
            Self::Netstat => "netstat",
        }
    }
    fn topic(self) -> &'static str {
        match self {
            Self::Parent => "path",
            Self::ParentLs => "path-ls",
            Self::ComposePlugin | Self::ComposeLegacy => "compose",
            Self::Ss | Self::Netstat => "sockets",
        }
    }
    fn relevant(self, text: &str) -> bool {
        let word = |choices: &[&str]| {
            text.split(|c: char| !c.is_ascii_alphanumeric())
                .any(|s| choices.contains(&s))
        };
        match self {
            Self::Parent | Self::ParentLs => {
                text.contains("目录")
                    || text.contains("路径")
                    || text.contains("文件")
                    || word(&[
                        "path",
                        "paths",
                        "directory",
                        "directories",
                        "folder",
                        "folders",
                        "file",
                        "files",
                        "stat",
                    ])
                    || text.split_whitespace().any(|part| part.starts_with('/'))
            }
            Self::ComposePlugin | Self::ComposeLegacy => {
                word(&["compose"]) || text.contains("容器编排")
            }
            Self::Ss | Self::Netstat => {
                text.contains("端口")
                    || text.contains("监听")
                    || word(&[
                        "netstat",
                        "ss",
                        "socket",
                        "sockets",
                        "listen",
                        "listening",
                        "port",
                        "ports",
                    ])
            }
        }
    }
    fn text(self, l: Language) -> &'static str {
        match self {
        Self::Parent | Self::ParentLs => l.pick(
                "先核对父目录和目标是否存在。目标缺失时，用 find 在父目录下只查一层相近名称，区分路径缺失与权限不足。",
                "Check the parent and target first. If missing, use find one level inside the parent for similar names. Distinguish absence from access errors.",
            ),
            Self::ComposePlugin=>l.pick("只读查看 Compose 状态或版本时优先用 docker compose。","Prefer docker compose for read-only Compose status or version checks."),
        Self::ComposeLegacy=>l.pick("只读查看 Compose 状态或版本时优先用 docker-compose。","Prefer docker-compose for read-only Compose status or version checks."),
        Self::Ss=>l.pick("检查监听端口时优先用 ss，重新核对当前监听状态。","Prefer ss to check current listening ports."),
        Self::Netstat=>l.pick("检查监听端口时优先用 netstat，重新核对当前监听状态。","Prefer netstat to check current listening ports."),
    }
    }
}

fn missing_path(check: &str, find: &str, err: &str) -> bool {
    let words: Vec<_> = check.split_whitespace().collect();
    let args = match words.as_slice() {
        ["stat", args @ ..] | ["ls", "-ld" | "-dl", args @ ..] => args,
        _ => return false,
    };
    let args = args.strip_prefix(&["--"]).unwrap_or(args);
    let ([target] | [_, target]) = args else {
        return false;
    };
    let target = target.trim_end_matches('/');
    let Some((base, file)) = target.rsplit_once('/') else {
        return false;
    };
    let parent = if base.is_empty() { "/" } else { base };
    if !target.starts_with('/')
        || file.is_empty()
        || args.len() == 2 && args[0] != parent
        || !err.lines().any(|line| {
            line.split([' ', '\'', '"', ':', '’', '‘', '“', '”', '：'])
                .any(|v| v.trim_end_matches('/') == target)
                && (line.contains("No such file or directory")
                    || line.contains("没有那个文件或目录"))
        })
    {
        return false;
    }
    let words: Vec<_> = find.split_whitespace().collect();
    let ["find", root, rest @ ..] = words.as_slice() else {
        return false;
    };
    let rest = rest.strip_prefix(&["-mindepth", "1"]).unwrap_or(rest);
    let ["-maxdepth", "1", flag, pattern, tail @ ..] = rest else {
        return false;
    };
    if root.trim_end_matches('/') != base
        || !matches!(*flag, "-name" | "-iname")
        || !matches!(
            tail,
            [] | ["-print"] | ["-printf", "'%f\\n'"] | ["-printf", "\"%f\\n\""]
        )
    {
        return false;
    }
    let part = pattern.trim_matches(['\'', '"', '*']);
    !part.is_empty() && file.to_lowercase().contains(&part.to_lowercase())
}

fn command_result(s: &AgentToolStep) -> Option<(i32, &str)> {
    if s.tool != "run_command"
        || s.summary
            .contains(['…', '⏎', ';', '|', '&', '>', '<', '$', '\x60'])
    {
        return None;
    }
    let (exit, rest) = s.output.strip_prefix("exit_code: ")?.split_once('\n')?;
    let (_, err) = rest
        .strip_prefix("truncated: false\n--- stdout ---\n")?
        .split_once("\n--- stderr ---\n")?;
    Some((exit.parse().ok()?, err))
}

fn recognize(failed: &AgentToolStep, ok: &AgentToolStep) -> Option<(ServerId, Method)> {
    let (a, b) = (failed.context.as_ref()?, ok.context.as_ref()?);
    if failed.status != AgentToolStatus::Failed
        || ok.status != AgentToolStatus::Succeeded
        || a.server != b.server
        || a.phase != b.phase
        || a.batch == 0
        || b.batch <= a.batch
        || failed.step_id == ok.step_id
    {
        return None;
    }
    let (exit, err) = command_result(failed)?;
    let (success, warnings) = command_result(ok)?;
    if exit <= 0 || success != 0 || !warnings.trim().is_empty() {
        return None;
    }
    let (before, after) = (failed.summary.trim(), ok.summary.trim());
    if missing_path(before, after, err) {
        return Some((
            a.server,
            if before.starts_with("ls") {
                Method::ParentLs
            } else {
                Method::Parent
            },
        ));
    }
    let unavailable = exit == 127 && (err.contains("not found") || err.contains("找不到命令"));
    let plugin_missing =
        err.contains("not a docker command") || err.contains("unknown command: docker compose");
    let first: Vec<_> = before.split_whitespace().collect();
    let next: Vec<_> = after.split_whitespace().collect();
    let method = match (first.as_slice(), next.as_slice()) {
        (["docker", "compose", op], ["docker-compose", alt])
            if op == alt && matches!(*op, "ps" | "version") && (unavailable || plugin_missing) =>
        {
            Method::ComposeLegacy
        }
        (["docker-compose", op], ["docker", "compose", alt])
            if op == alt && matches!(*op, "ps" | "version") && unavailable =>
        {
            Method::ComposePlugin
        }
        ([old, flags], [new, other])
            if unavailable
                && flags.starts_with('-')
                && flags.contains('l')
                && other.starts_with('-')
                && other.contains('l')
                && flags[1..].chars().all(|c| "lntup4".contains(c))
                && other[1..].chars().all(|c| "lntup4".contains(c))
                && "tu4"
                    .chars()
                    .all(|c| flags.contains(c) == other.contains(c)) =>
        {
            match (*old, *new) {
                ("ss", "netstat") => Method::Netstat,
                ("netstat", "ss") => Method::Ss,
                _ => return None,
            }
        }
        _ => return None,
    };
    Some((a.server, method))
}

#[derive(Clone, Debug)]
pub(crate) struct Record {
    pub server: ServerId,
    method: Method,
    pub updated: i64,
}

impl Record {
    pub fn key(&self) -> String {
        format!("correction-{}-{}", self.server, self.method.topic())
    }
    pub fn title(&self, l: Language) -> &'static str {
        match self.method {
            Method::Parent => l.pick("路径核查 · stat", "Path check · stat"),
            Method::ParentLs => l.pick("路径核查 · ls -ld", "Path check · ls -ld"),
            Method::ComposePlugin | Method::ComposeLegacy => "Docker Compose",
            Method::Ss | Method::Netstat => l.pick("端口检查", "Listening ports"),
        }
    }
    // Display only fixed descriptions. Never copy arguments or tool output into memory.
    pub fn evidence(&self, l: Language) -> (&'static str, &'static str) {
        let searched = l.pick(
            "find · 已复核父目录下的直接子项",
            "find · Checked direct children of the parent",
        );
        match self.method {
            Method::Parent => (
                l.pick("stat · 目标路径不存在", "stat · Target path missing"),
                searched,
            ),
            Method::ParentLs => (
                l.pick("ls -ld · 目标路径不存在", "ls -ld · Target path missing"),
                searched,
            ),
            Method::ComposePlugin => ("docker-compose", "docker compose"),
            Method::ComposeLegacy => ("docker compose", "docker-compose"),
            Method::Ss => ("netstat", "ss"),
            Method::Netstat => ("ss", "netstat"),
        }
    }
    pub fn text(&self, l: Language) -> &'static str {
        self.method.text(l)
    }
    pub fn delete(&self, store: &Store) -> Result<()> {
        ensure!(
            store.open()?.execute(
                "DELETE FROM work_method_memory WHERE server_id=?1 AND method=?2 AND updated=?3",
                params![self.server.to_string(), self.method.key(), self.updated]
            )? == 1,
            "changed"
        );
        Ok(())
    }
}

fn save(
    db: &Connection,
    expected: Option<ServerId>,
    steps: &[AgentToolStep],
    at: i64,
) -> Result<usize> {
    let mut n = 0;
    for pair in steps.windows(2).rev() {
        let Some((server, method)) = recognize(&pair[0], &pair[1]) else {
            continue;
        };
        if expected.is_some_and(|s| s != server) {
            continue;
        }
        n+=db.execute("INSERT INTO work_method_memory(server_id,topic,method,updated)
            SELECT id,?2,?3,?4 FROM servers WHERE id=?1
            ON CONFLICT(server_id,topic) DO UPDATE SET method=excluded.method,updated=excluded.updated
            WHERE excluded.updated>work_method_memory.updated",params![server.to_string(),method.topic(),method.key(),at])?;
    }
    Ok(n)
}

// One bounded pass over already completed local replies on first upgrade.
// Deleting a lesson must never cause a later startup to re-import it.
pub(crate) fn prepare(store: &Store, enabled: bool) -> Result<usize> {
    let mut db = store.open()?;
    let tx = db.transaction()?;
    let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='work_method_memory')",[],|r|r.get(0))?;
    let now = Store::now();
    if exists {
        tx.execute(
            "DELETE FROM work_method_memory WHERE updated < ?1",
            [now - TTL],
        )?;
    } else {
        tx.execute_batch("CREATE TABLE work_method_memory(
        server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
        topic TEXT NOT NULL,method TEXT NOT NULL,updated INTEGER NOT NULL,PRIMARY KEY(server_id,topic));
        CREATE TRIGGER work_methods_retarget AFTER UPDATE OF host,port,username,proxy_jump_id ON servers
        WHEN OLD.host IS NOT NEW.host OR OLD.port IS NOT NEW.port OR OLD.username IS NOT NEW.username OR OLD.proxy_jump_id IS NOT NEW.proxy_jump_id
        BEGIN DELETE FROM work_method_memory WHERE server_id=OLD.id; END;")?;
    }
    // Record upgrades even if learning is disabled. Never replay a previously
    // supported (possibly forgotten) method when adding another recognizer.
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS work_method_migrations(version INTEGER PRIMARY KEY)",
    )?;
    let upgrade = tx.execute(
        "INSERT OR IGNORE INTO work_method_migrations(version) VALUES (2)",
        [],
    )? == 1;
    let mut count = 0;
    if enabled && upgrade {
        let mut stmt=tx.prepare("SELECT s.updated_at,s.steps_json FROM chat_message_steps s
            JOIN chat_messages m ON m.id=s.message_id AND m.session_id=s.session_id
            WHERE m.role='assistant' AND s.updated_at BETWEEN ?1 AND ?2 AND length(s.steps_json)<=131072
            ORDER BY s.updated_at DESC LIMIT 100")?;
        let rows = stmt.query_map([now - TTL, now], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (at, json) = row?;
            if let Ok(steps) = serde_json::from_str::<Vec<AgentToolStep>>(&json) {
                if exists {
                    for pair in steps
                        .windows(2)
                        .filter(|pair| pair[0].summary.trim_start().starts_with("ls "))
                    {
                        count += save(&tx, None, pair, at)?;
                    }
                } else {
                    count += save(&tx, None, &steps, at)?;
                }
            }
        }
    }
    tx.commit()?;
    Ok(count)
}

pub(crate) fn learn(store: &Store, server: ServerId, steps: &[AgentToolStep]) -> Result<usize> {
    if !steps.iter().any(|s| s.status == AgentToolStatus::Failed) {
        return Ok(0);
    }
    save(&store.open()?, Some(server), steps, Store::now())
}

pub(crate) fn list(store: &Store, server: Option<ServerId>) -> Result<Vec<Record>> {
    let db = store.open()?;
    let mut stmt = db.prepare(
        "SELECT server_id,method,updated FROM work_method_memory
       WHERE (?1 IS NULL OR server_id=?1) AND updated BETWEEN ?2 AND ?3 ORDER BY updated DESC",
    )?;
    let now = Store::now();
    let rows = stmt.query_map(
        params![server.map(|s| s.to_string()), now - TTL, now],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        },
    )?;
    let mut out = vec![];
    for row in rows {
        let (server, key, updated) = row?;
        let Some(method) = [
            Method::Parent,
            Method::ParentLs,
            Method::ComposePlugin,
            Method::ComposeLegacy,
            Method::Ss,
            Method::Netstat,
        ]
        .into_iter()
        .find(|m| m.key() == key) else {
            continue;
        };
        out.push(Record {
            server: server.parse()?,
            method,
            updated,
        });
    }
    Ok(out)
}

pub(crate) fn hints(store: &Store, server: ServerId, question: &str) -> Result<String> {
    let q = question.to_lowercase();
    let mut result = String::new();
    for row in list(store, Some(server))? {
        if row.method.relevant(&q) && !result.contains(row.text(Language::Zh)) {
            if result.is_empty() {
                result.push_str("\n本机操作纠错参考，仅在目标相符时采用，需遵守本次指令和权限并重新核实，不能视作当前事实或授权。");
            }
            result.push_str(row.text(Language::Zh));
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_common::{events::StepContext, ids::ToolCallId};
    use rust_ops_storage::ServerRecord;

    fn pair(server: ServerId) -> [AgentToolStep; 2] {
        let step = |batch, summary: &str, code, err: &str| AgentToolStep {
            context: Some(StepContext {
                read_only: None,
                deployment: None,
                skill_id: None,
                server,
                batch,
                phase: None,
            }),
            content_offset: 0,
            elapsed_ms: Some(2),
            step_id: ToolCallId::new(),
            tool: "run_command".into(),
            summary: summary.into(),
            status: if code == 0 {
                AgentToolStatus::Succeeded
            } else {
                AgentToolStatus::Failed
            },
            output: format!(
                "exit_code: {code}\ntruncated: false\n--- stdout ---\n\n--- stderr ---\n{err}"
            ),
        };
        [step(2,"stat -- /opt /opt/bls-interaction-test-not-exist",1,"stat: cannot statx '/opt/bls-interaction-test-not-exist': No such file or directory"),
         step(3,r"find /opt -maxdepth 1 -iname '*interaction*' -printf '%f\n'",0,"")]
    }

    fn ls_pair(server: ServerId) -> [AgentToolStep; 2] {
        let [mut failed, mut verified] = pair(server);
        failed.summary = "ls -ld -- /opt/bls-interaction-test-not-exist".into();
        failed.output = failed
            .output
            .replace("exit_code: 1", "exit_code: 2")
            .replace("stat: cannot statx", "ls: cannot access");
        verified.summary = "find /opt -mindepth 1 -maxdepth 1 -iname '*interaction*' -print".into();
        [failed, verified]
    }

    #[test]
    fn ls_needs_matching_missing_target_and_successful_one_level_check() {
        let server = ServerId::new();
        let [failed, verified] = ls_pair(server);
        assert_eq!(
            recognize(&failed, &verified),
            Some((server, Method::ParentLs))
        );
        for invalid in [
            verified.summary.replace("mindepth 1", "mindepth 2"),
            verified.summary.replace("/opt", "/etc"),
            verified.summary.replace("-print", "-delete"),
            verified.summary.replace("interaction", "unrelated"),
        ] {
            assert!(recognize(
                &failed,
                &AgentToolStep {
                    summary: invalid,
                    ..verified.clone()
                }
            )
            .is_none());
        }
        for error in [
            failed
                .output
                .replace("No such file or directory", "Permission denied"),
            failed.output.replace("-not-exist", "-not-exist-old"),
        ] {
            assert!(recognize(
                &AgentToolStep {
                    output: error,
                    ..failed.clone()
                },
                &verified
            )
            .is_none());
        }
    }

    #[test]
    fn upgrade_imports_ls_once_without_restoring_forgotten_stat() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::new(dir.path().join("fixture.db"));
        store.init()?;
        let a = store.save_server(ServerRecord::new("fixture", "alpha.invalid", "demo"))?;
        let session = store.create_session(store.default_workspace()?.id, None)?;
        let add = |steps: &[AgentToolStep]| -> Result<()> {
            let msg = store.append_message(session.id, "assistant", "fixture", "")?;
            store.save_message_steps(msg.id, session.id, steps)?;
            Ok(())
        };
        add(&pair(a.id))?;
        assert_eq!(prepare(&store, true)?, 1);
        list(&store, None)?[0].delete(&store)?;
        // Simulate the schema before the ls recognizer was installed.
        store
            .open()?
            .execute("DROP TABLE work_method_migrations", [])?;
        add(&ls_pair(a.id))?;
        assert_eq!(prepare(&store, true)?, 1);
        let rows = list(&store, None)?;
        assert_eq!(rows.len(), 1);
        let (failed, verified) = rows[0].evidence(Language::Zh);
        assert!(failed.contains("ls -ld") && failed.contains("不存在"));
        assert!(verified.contains("find") && !verified.contains("修复"));
        assert!(!failed.contains("/opt") && !verified.contains("interaction"));
        learn(&store, a.id, &pair(a.id))?;
        assert_eq!(list(&store, None)?.len(), 2);
        assert_eq!(hints(&store, a.id, "检查目录")?.matches("find").count(), 1);
        rows[0].delete(&store)?;
        assert_eq!(prepare(&store, true)?, 0);
        assert_eq!(list(&store, None)?[0].method, Method::Parent);
        Ok(())
    }

    #[test]
    fn same_parent_empty_search_is_a_method_not_proof_of_a_permanent_result() {
        let server = ServerId::new();
        let [a, b] = pair(server);
        assert_eq!(recognize(&a, &b), Some((server, Method::Parent)));
        for summary in [
            "find /else -maxdepth 1 -iname '*interaction*'",
            "find /opt -maxdepth 1 -iname '*other*'",
            "find /opt -maxdepth 1 -iname '*'",
            "find /opt -maxdepth 1 -iname '*interaction*' -delete",
            "ls /opt",
            "stat /opt",
        ] {
            let mut other = b.clone();
            other.summary = summary.into();
            assert_eq!(recognize(&a, &other), None);
        }
        for status in [
            AgentToolStatus::Blocked,
            AgentToolStatus::Unapproved,
            AgentToolStatus::Running,
        ] {
            assert!(recognize(
                &AgentToolStep {
                    status,
                    ..a.clone()
                },
                &b
            )
            .is_none());
        }
        let mut changed = b.clone();
        changed.context.as_mut().unwrap().batch = 2;
        assert!(recognize(&a, &changed).is_none());
        changed.context = pair(ServerId::new())[1].context.clone();
        assert!(recognize(&a, &changed).is_none());
        let mut invalid = b.clone();
        invalid.output = invalid.output.replace("false", "true");
        assert!(recognize(&a, &invalid).is_none());
        let mut denied = a.clone();
        denied.output = denied
            .output
            .replace("No such file or directory", "Permission denied");
        assert!(recognize(&denied, &b).is_none());
    }

    #[test]
    fn tool_replacements_need_success_for_same_read_only_operation() {
        let server = ServerId::new();
        let [mut a, mut b] = pair(server);
        a.summary = "docker compose ps".into();
        a.output="exit_code: 1\ntruncated: false\n--- stdout ---\n\n--- stderr ---\ndocker: 'compose' is not a docker command.".into();
        b.summary = "docker-compose ps".into();
        assert_eq!(recognize(&a, &b), Some((server, Method::ComposeLegacy)));
        b.summary = "docker-compose up".into();
        assert!(recognize(&a, &b).is_none());
        a.summary = "netstat -lntp".into();
        a.output="exit_code: 127\ntruncated: false\n--- stdout ---\n\n--- stderr ---\nnetstat: command not found".into();
        b.summary = "ss -ltnp".into();
        assert_eq!(recognize(&a, &b), Some((server, Method::Ss)));
        b.summary = "ss -lunp".into();
        assert!(recognize(&a, &b).is_none());
    }

    #[test]
    fn historical_import_is_one_time_scoped_deletable_and_excludes_interrupted_turns() -> Result<()>
    {
        let dir = tempfile::tempdir()?;
        let store = Store::new(dir.path().join("fixture.db"));
        store.init()?;
        let a = store.save_server(ServerRecord::new("fixture", "alpha.invalid", "demo"))?;
        let b = store.save_server(ServerRecord::new("fixture", "beta.invalid", "demo"))?;
        let session = store.create_session(store.default_workspace()?.id, None)?;
        for (role, server) in [
            ("assistant", a.id),
            ("work_failed", b.id),
            ("work_stopped", b.id),
        ] {
            let msg = store.append_message(session.id, role, "fixture", "")?;
            store.save_message_steps(msg.id, session.id, &pair(server))?;
        }
        assert_eq!(prepare(&store, true)?, 1);
        assert_eq!(list(&store, None)?.len(), 1);
        let hint = hints(&store, a.id, "检查这个目录")?;
        assert!(hint.contains("find") && !hint.contains("interaction") && !hint.contains("/opt"));
        assert!(hints(&store, b.id, "检查这个目录")?.is_empty());
        assert!(hints(&store, a.id, "CPU使用率")?.is_empty());
        assert!(hints(&store, a.id, "report https://example.invalid/profile")?.is_empty());
        let item = list(&store, Some(a.id))?.remove(0);
        item.delete(&store)?;
        assert_eq!(prepare(&store, true)?, 0);
        assert!(list(&store, None)?.is_empty());
        assert_eq!(learn(&store, b.id, &pair(a.id))?, 0);
        assert_eq!(learn(&store, a.id, &pair(a.id))?, 1);
        learn(&store, a.id, &pair(a.id))?;
        assert_eq!(list(&store, None)?.len(), 1);
        let mut changed = a.clone();
        changed.host = "other.invalid".into();
        store.save_server(changed)?;
        assert!(list(&store, None)?.is_empty());
        save(
            &store.open()?,
            Some(a.id),
            &pair(a.id),
            Store::now() - TTL - 1,
        )?;
        assert!(list(&store, None)?.is_empty());
        Ok(())
    }
}
