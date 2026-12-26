//! 工具名 + 参数 → **唯一一份**命令文本。
//!
//! 这是 `safe.rs` 之外的第二个命令构造边界，理由与它不同：
//! `Capability` 是"固定动作 → 固定命令"，而 Agent 执行的是模型提出的任意
//! shell。因此这里不做白名单，而是做**风险定级 + 包装**：
//!
//! * `run_shell`   —— 原样执行，但先用 [`classify_shell`] 定级；
//! * `read_file`   —— `awk` 带行号读取，敏感文件升级为需确认；
//! * `list_dir`    —— `ls -la`；
//! * `write_file`  —— 先 `cp -a` 备份（失败即中止），再用 base64 写入，
//!                    避免内容里的引号 / 换行破坏命令。
//!
//! 所有路径都经 [`absolute_path`]（拒绝相对路径、控制字符与 `..` 段），
//! 拼进命令前一律经 [`shell_quote`]。

use std::time::Duration;

use serde_json::{json, Value};

use super::protocol::{Lang, ToolCall, ToolRisk, MAX_COMMAND_SECONDS};
use crate::safe::shell_quote;

/// 用户可见文案按界面语言二选一。
///
/// 只用于**界面会直接显示**的摘要 / 影响 / 错误；模型提示词有自己的
/// `Lang` 分支，不经过这里。
fn tr(lang: Lang, zh: impl Into<String>, en: impl Into<String>) -> String {
    match lang {
        Lang::Zh => zh.into(),
        Lang::En => en.into(),
    }
}

/// 多段影响说明的分隔符：英文用分号空格，中文用全角分号。
fn clause_sep(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "；",
        Lang::En => "; ",
    }
}

/// 命令尾部回读 cwd 的标记（前端会把它从输出里去掉）。
pub const PWD_MARKER: &str = "__BLS_PWD__";
/// `cd` 失败（目录已被删 / 无权限）。
pub const PWD_FAIL_MARKER: &str = "__BLS_CWD_FAIL__";
/// 写入前落下的备份路径。
pub const BACKUP_MARKER: &str = "__BLS_BACKUP__";
/// 备份失败：此时**不能**写入。
pub const BACKUP_FAIL_MARKER: &str = "__BLS_BACKUP_FAIL__";
/// 写入完成。
pub const WROTE_MARKER: &str = "__BLS_WROTE__";

/// 单文件写入的内容上限（base64 后约 175 KiB，远低于 sshd 的命令长度限制）。
const MAX_WRITE_BYTES: usize = 128 * 1024;

/// 备份文件后缀（与前端 `remote-write.ts` / `permissions.ts` 一致）。
pub const BACKUP_MARK: &str = ".bls-bak.";

/// 一条命令里最多采集几个写目标。
///
/// 一次 `cat > Dockerfile <<EOF … cat > compose.yaml <<EOF …` 常写 3~8 个文件；
/// 每个目标要两次 SSH 回读（前后各一次），封顶避免一条命令拖出几十次往返。
const MAX_SHELL_TARGETS: usize = 8;

/// 写前备份计划。路径可测（`stamp` 由调用方传入）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupPlan {
    pub path: String,
    pub command: String,
    pub rollback: String,
}

/// 备份策略（权限页里的两个开关 + 保留期限）。
///
/// 由 `runner` 在每次工具调用前从 `AgentInput` 传入；`plan_tool` 默认沿用
/// 旧行为（修改前备份、删除前备份、保留 30 天），测试与旧调用点无需改签名。
#[derive(Debug, Clone, Copy)]
pub struct BackupPolicy {
    pub before_write: bool,
    pub before_delete: bool,
    pub retention_days: u32,
}

impl Default for BackupPolicy {
    fn default() -> Self {
        Self {
            before_write: true,
            before_delete: true,
            retention_days: 30,
        }
    }
}

/// 这条命令里有没有"删除文件 / 目录"的动作。
///
/// 只用于选择策略与判断"必须备份成功才能继续"：`rm` / `rmdir` / `shred`
/// 与 `find … -delete` 都算删除。解析不了（引号不闭合）时按删除处理。
pub fn shell_has_delete(command: &str) -> bool {
    let segments = split_command_segments(command);
    segments.iter().any(|segment| {
        let first = segment
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches(|c| c == '\'' || c == '"');
        matches!(first, "rm" | "rmdir" | "shred" | "truncate" | "mv")
            || segment.contains(" -delete")
            || segment.contains(" -exec rm")
    })
}

/// 生成备份计划（与前端 `planWriteBackup` 同一命名规则）。
///
/// 备份不只是 `cp`：写完之后立刻核对**存在、非空、内容一致**，任何一项不满足
/// 都按失败处理，由调用方阻止依赖这份备份的写入。
pub fn plan_write_backup(target: &str, stamp: u64) -> BackupPlan {
    let path = format!("{target}{BACKUP_MARK}{stamp}");
    BackupPlan {
        command: format!(
            "cp -a {src} {dst} && test -s {dst} && cmp -s {src} {dst}",
            src = shell_quote(target),
            dst = shell_quote(&path)
        ),
        rollback: format!("cp -a {} {}", shell_quote(&path), shell_quote(target)),
        path,
    }
}

/// 清理同目录下过期的本应用备份；`retention_days = 0` 表示永久保留。
///
/// 只删 `*.bls-bak.*` 且只清一层目录：用户自己的 `.bak` / `.old` 永远不碰。
fn backup_cleanup_command(target: &str, retention_days: u32) -> Option<String> {
    if retention_days == 0 {
        return None;
    }
    let (dir, base) = target
        .rsplit_once('/')
        .map(|(dir, base)| (if dir.is_empty() { "/" } else { dir }, base))
        .unwrap_or((".", target));
    Some(format!(
        "find {} -maxdepth 1 -type f -name {} -mtime +{} -delete 2>/dev/null || true",
        shell_quote(dir),
        shell_quote(&format!("{base}{BACKUP_MARK}*")),
        retention_days
    ))
}

/// 删除 / 覆盖前的备份脚本：先逐个 `cp -a`，任何一个失败都 `exit 97`。
///
/// 标记行由现有的 `strip_markers` 解析：界面据此显示「已备份」并给出路径。
fn shell_backup_script(targets: &[String], stamp: u64, retention_days: u32) -> String {
    let mut script = String::from("__bls_bfail=0\n");
    for target in targets {
        let backup = format!("{target}{BACKUP_MARK}{stamp}");
        script.push_str(&format!(
            "if [ -L {target} ]; then\n\
             \x20 if cp -a {target} {backup} && [ -L {backup} ]; then printf '\\n{marker}%s\\n' {backup}; \
             else printf '\\n{fail}\\n'; __bls_bfail=1; fi\n\
             elif [ -d {target} ]; then\n\
             \x20 if cp -a {target} {backup} && [ -d {backup} ]; then printf '\\n{marker}%s\\n' {backup}; \
             else printf '\\n{fail}\\n'; __bls_bfail=1; fi\n\
             elif [ -e {target} ]; then\n\
             \x20 if cp -a {target} {backup} && cmp -s {target} {backup}; then printf '\\n{marker}%s\\n' {backup}; \
             else printf '\\n{fail}\\n'; __bls_bfail=1; fi\n\
             fi\n",
            target = shell_quote(target),
            backup = shell_quote(&backup),
            marker = BACKUP_MARKER,
            fail = BACKUP_FAIL_MARKER,
        ));
    }
    script.push_str(
        "if [ \"$__bls_bfail\" -ne 0 ]; then \
         echo '备份失败，已取消执行（没有改动原文件）' >&2; exit 97; fi\n",
    );
    if retention_days > 0 {
        let mut seen = std::collections::HashSet::new();
        for target in targets {
            if let Some(cleanup) = backup_cleanup_command(target, retention_days) {
                if seen.insert(cleanup.clone()) {
                    script.push_str(&cleanup);
                    script.push('\n');
                }
            }
        }
    }
    script
}

/// 给模型的原生工具定义（OpenAI `tools` 格式）。
///
/// 有了它就不再依赖"模型肯不肯按我们的 `<tool>` 文本格式说话"：不支持/不遵守
/// 文本协议的模型会走 `tool_calls` 返回结构化调用。文本协议保留为兜底。
/// 本轮勾选了哪些内置能力；`None` = 旧客户端，全部放行。
///
/// 能力与工具是粗粒度映射：远程文件控制读写/解压；其余运维技能共用
/// `run_shell`（细分到"查日志还是看 Docker"由模型与权限决定，不能靠工具名区分）。
pub fn builtin_tool_allowed(name: &str, builtins: Option<&[String]>) -> bool {
    let allowed = tool_skills(name);
    allowed.is_empty()
        || builtins.is_none_or(|ids| ids.iter().any(|id| allowed.contains(&id.as_str())))
}

// 与授权过滤共用一份映射。技能标记只用于展示，绝不据此放行工具。
fn tool_skills(name: &str) -> &'static [&'static str] {
    match name {
        "run_shell" | "shell" | "discover_services" | "show_service_list" => &[
            "inspect",
            "security",
            "logs",
            "docker",
            "nginx",
            "systemd",
            "dns",
            "database",
            "cluster",
            "git",
            "release",
            "resources",
            "timers",
            "backups",
            "apps",
            "latency",
        ],
        "git_repository" => &["git"],
        "read_file" | "list_dir" => &["files", "security"],
        "write_file" | "unarchive" => &["files"],
        _ => &[],
    }
}

pub(super) fn call_skill(name: &str, args: &Value, builtins: Option<&[String]>) -> Option<String> {
    let selected = builtins?;
    let allowed = tool_skills(name);
    let id = match args.get("skillId") {
        Some(value) => value.as_str()?,
        None => match name {
            "read_file" | "write_file" | "list_dir" | "unarchive" => "files",
            "git_repository" => "git",
            "discover_services" | "show_service_list" => "inspect",
            _ => return None,
        },
    };
    (allowed.contains(&id) && selected.iter().any(|item| item == id)).then(|| id.to_owned())
}

/// 按本轮勾选过滤内置工具 schema（MCP 工具不动，它们有独立的启用状态）。
pub fn filter_tool_schemas(mut schemas: Value, builtins: Option<&[String]>) -> Value {
    if let Value::Array(items) = &mut schemas {
        items.retain(|item| {
            item.pointer("/function/name")
                .and_then(Value::as_str)
                .map(|name| builtin_tool_allowed(name, builtins))
                .unwrap_or(true)
        });
        if let Some(selected) = builtins {
            for item in items {
                let name = item
                    .pointer("/function/name")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let allowed = tool_skills(name);
                // Dedicated tools already have a local default label in call_skill.
                if name != "run_shell" && name != "shell" {
                    continue;
                }
                let ids: Vec<_> = selected
                    .iter()
                    .filter(|id| allowed.contains(&id.as_str()))
                    .collect();
                if let Some(props) = item.pointer_mut("/function/parameters/properties") {
                    props["skillId"] = json!({
                        "type": "string",
                        "enum": ids,
                        "description": "Optional display label only."
                    });
                }
            }
        }
    }
    schemas
}

pub fn tool_schemas(plan_required: bool) -> Value {
    tool_schemas_lang(plan_required, Lang::Zh)
}

/// 工具清单：描述按**界面语言**生成。
///
/// 这些 description 是模型看到的第一手说明；英文界面下仍给中文，模型很容易
/// 顺着中文描述写计划标题与解释，界面就会出现中英混杂。
pub fn tool_schemas_lang(plan_required: bool, lang: Lang) -> Value {
    let path = |description: String| {
        json!({
            "type": "string",
            "description": description
        })
    };
    let mut tools = json!([
        {
            "type": "function",
            "function": {
                "name": "run_shell",
                "description": tr(
                    lang,
                    "在服务器当前目录执行 shell 命令，按实际影响检查权限。只读查询不写入，变更后核验结果。",
                    "Run a shell command in the current server directory. Policy checks actual effects. Keep queries read-only and verify changes.",
                ),
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": tr(lang, "要执行的完整命令（可以用 ; && || 串起来）", "The full command to run (you may chain with ; && ||)") },
                        "cwd": path(tr(lang, "可选：在哪个绝对路径下执行，默认沿用任务当前目录", "Optional: an absolute directory to run in; defaults to the task's current directory")),
                        /*
                         * 模型自述（可选）：平台据此**校验**声明与实测是否一致，
                         * 也把「这一步要做什么」显示给用户。风险判定始终以后端
                         * 解析为准，声明只影响话术与冲突反馈。
                         */
                        "purpose": {
                            "type": "string",
                            "description": tr(
                                lang,
                                "一句话说明这一步要达成什么（例如「列出两个备份的文件清单并比较哈希」）。会显示在操作过程与确认卡上。",
                                "One line on what this step is for (e.g. \"list both backups and compare their hashes\"). Shown in the run log and the approval card.",
                            )
                        },
                        "intent": {
                            "type": "string",
                            "enum": ["read", "change"],
                            "description": tr(
                                lang,
                                "你认为这条命令会做什么：read = 只读查询，change = 会写入 / 重启 / 删除。与你实际给的命令不一致时，Work 模式会把冲突回给你，不静默执行。",
                                "What you think this command does: read = query only, change = writes / restarts / deletes. If it conflicts with the actual command, Work mode sends the conflict back instead of running it silently.",
                            )
                        },
                        "expect": {
                            "type": "string",
                            "description": tr(
                                lang,
                                "可选：预期影响或会改到的对象（例如「只覆盖 /srv/app/index.html」）。",
                                "Optional: expected effect or what exactly changes (e.g. \"only overwrites /srv/app/index.html\").",
                            )
                        },
                    },
                    "required": ["command"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "read_file",
                "description": tr(
                    lang,
                    "读取服务器上的一个文本文件，返回带行号的内容。敏感文件（/etc/shadow、私钥、.env 等）在普通权限下需要用户确认。",
                    "Read a text file on the server and return it with line numbers. Sensitive files (/etc/shadow, private keys, .env...) need user approval under normal permissions.",
                ),
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": path(tr(lang, "文件的绝对路径", "Absolute path of the file")),
                        "offset": { "type": "integer", "description": tr(lang, "起始行号（从 1 开始，默认 1）", "First line number (1-based, default 1)") },
                        "limit": { "type": "integer", "description": tr(lang, "最多读取多少行（默认 300，上限 2000）", "Maximum number of lines (default 300, max 2000)") }
                    },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "list_dir",
                "description": tr(lang, "列出一个目录的内容（ls -la，含隐藏文件与权限）。", "List a directory with ls -la, including hidden files and permissions."),
                "parameters": {
                    "type": "object",
                    "properties": { "path": path(tr(lang, "目录的绝对路径", "Absolute path of the directory")) },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "write_file",
                "description": tr(
                    lang,
                    "写入或覆盖一个文本文件。是否写前备份由权限页及用户在对话中的要求决定（启用时会在同目录留一份带 .bls-bak. 标记的副本并返回路径）。内容上限 128 KB。",
                    "Write or overwrite a text file. Whether to back up first follows the Permissions policy and any user override in the conversation (when enabled, a .bls-bak. copy is saved in the same directory). Content limit: 128 KB.",
                ),
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": path(tr(lang, "目标文件的绝对路径", "Absolute path of the target file")),
                        "content": { "type": "string", "description": tr(lang, "完整的文件内容（覆盖写，不是追加）", "The complete file content (overwrite, not append)") }
                    },
                    "required": ["path", "content"]
                }
            }
        }
    ]);

    /*
     * `ask_user` 是控制工具：让用户在单选 / 多选里做决定，不执行命令、不占步骤。
     * 放在 `step` 注入之后，避免被要求带计划步骤。
     */
    if let Some(list) = tools.as_array_mut() {
        let at = if plan_required { 1 } else { 0 };
        list.insert(
            at,
            json!({
                "type": "function",
                "function": {
                    "name": "show_service_list",
                    "description": tr(
                        lang,
                        "展示结构化服务卡片（service-list.v1）。既可传入本轮 discover_services 返回的 serviceIds，也可直接提交 AI 通过通用工具（run_shell / read_file / list_dir）自主探索确认的通用 services 列表（支持任意未预置服务，含渐进式结果、配置路径、端口与验证来源；后端会核验目标与文件存在性）。不要编造命令、URL、审批状态或权限；展示成功后正文不要再用 Markdown 表格重复列同一批服务。",
                        "Display structured interactive service cards (service-list.v1). Accepts verified serviceIds from discover_services AND/OR generic services discovered autonomously via run_shell / read_file / list_dir (for any service, including unadapted daemons, with progressive status, configPaths, ports, and evidence; backend verifies targets and file existence). Never invent commands, URLs, approval states or permissions; do not repeat the same services in a Markdown table after success.",
                    ),
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "type": {
                                "type": "string",
                                "enum": ["service-list.v1"],
                                "description": tr(lang, "固定为 service-list.v1", "Must be service-list.v1")
                            },
                            "title": {
                                "type": "string",
                                "description": tr(lang, "服务列表标题（例如「当前服务器的服务」）", "Title of the service list (e.g. \"Services on this server\")")
                            },
                            "serviceIds": {
                                "type": "array",
                                "items": { "type": "string" },
                                "description": tr(lang, "可选：本轮 discover_services 返回的已核验 serviceId 列表", "Optional: verified serviceId list returned by discover_services in this run")
                            },
                            "services": {
                                "type": "array",
                                "description": tr(
                                    lang,
                                    "可选：AI 通过通用工具实际查到的通用服务条目（适用于未预置服务或渐进式调查结果；仅填写本轮实际查到的事实）",
                                    "Optional: generic service entries verified via general tools in this run (for unadapted services or progressive findings; include only verified facts)"
                                ),
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "name": { "type": "string" },
                                        "kind": { "type": "string", "description": "systemd / docker / k8s / supervisor / pm2 / process / unknown" },
                                        "status": { "type": "string", "description": "running / stopped / failed / degraded / detected / unknown" },
                                        "statusText": { "type": "string" },
                                        "summary": { "type": "string" },
                                        "target": {
                                            "type": "object",
                                            "properties": {
                                                "type": { "type": "string", "description": "systemd / docker / k8s / supervisor / pm2 / process / unknown" },
                                                "unit": { "type": "string" },
                                                "containerId": { "type": "string" },
                                                "containerName": { "type": "string" },
                                                "context": { "type": "string" },
                                                "namespace": { "type": "string" },
                                                "resourceKind": { "type": "string" },
                                                "resourceName": { "type": "string" },
                                                "program": { "type": "string" },
                                                "appName": { "type": "string" },
                                                "identifier": { "type": "string" },
                                                "detail": { "type": "string" }
                                            }
                                        },
                                        "configPaths": { "type": "array", "items": { "type": "string" } },
                                        "ports": { "type": "array", "items": { "type": "string" } },
                                        "evidence": { "type": "array", "items": { "type": "string" } }
                                    },
                                    "required": ["name"]
                                }
                            }
                        },
                        "required": ["type", "title"]
                    }
                }
            }),
        );
        list.insert(
            at,
            json!({
                "type": "function",
                "function": {
                    "name": "discover_services",
                    "description": tr(
                        lang,
                        "快速只读探测常见服务管理器（Docker、Compose、Podman、Swarm、systemd、OpenRC、K8s/k3s、Helm、Nginx、Caddy、Apache、HAProxy、Traefik、Supervisor、PM2、Cron），返回后端核验过的 serviceId 与摘要。若目标服务未被本工具覆盖，可直接使用 run_shell / read_file / list_dir 自主调查进程、端口、启动参数与配置，再用 show_service_list 的 services 字段展示结构化卡片。",
                        "Fast read-only discovery for common service managers (Docker, Compose, Podman, Swarm, systemd, OpenRC, K8s/k3s, Helm, Nginx, Caddy, Apache, HAProxy, Traefik, Supervisor, PM2, Cron), returning backend-verified serviceIds. For any service not covered here, investigate autonomously with run_shell / read_file / list_dir and present cards via show_service_list(services: [...]).",
                    ),
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "kind": {
                                "type": "string",
                                "enum": ["all", "docker", "compose", "podman", "swarm", "systemd", "openrc", "nginx", "caddy", "apache", "haproxy", "traefik", "k8s", "helm", "supervisor", "pm2", "cron"],
                                "description": tr(lang, "可选：按服务管理器类型过滤，默认 all；查具体服务名（如 mysql/redis/caddy）请用 all + filter", "Optional manager filter; defaults to all. To find a specific service (e.g. mysql/redis/caddy), use all + filter")
                            },
                            "filter": {
                                "type": "string",
                                "description": tr(lang, "可选：按服务名或关键字过滤（如 mysql、redis、caddy、nginx）", "Optional service name or keyword filter (e.g. mysql, redis, caddy, nginx)")
                            }
                        },
                        "required": []
                    }
                }
            }),
        );
        list.insert(
            at,
            json!({
                "type": "function",
                "function": {
                    "name": "ask_user",
                    "description": tr(
                        lang,
                        "向用户提出一个需要决定的问题，并暂停当前任务等待回答。当缺少关键选择、前提需要用户确认、或不同方案需要用户拍板时使用；不要用普通正文假装提问。任务会一直等到用户提交选择后继续。",
                        "Ask the user a decision question and pause the task until it is answered. Use it when a critical choice is missing, a premise needs confirmation, or the user must pick between plans; never ask inside normal prose. The task resumes after the user submits an answer.",
                    ),
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "question": { "type": "string", "description": tr(lang, "要问用户的问题，一句话说清楚需要决定什么", "The question for the user; state the decision in one sentence") },
                            "kind": {
                                "type": "string",
                                "enum": ["single", "multi"],
                                "description": tr(lang, "single=单选；multi=多选", "single = one choice; multi = multiple choices")
                            },
                            "options": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "id": { "type": "string", "description": tr(lang, "稳定选项 id，回答时回传", "Stable option id, returned with the answer") },
                                        "label": { "type": "string", "description": tr(lang, "用户看到的选项名称", "Option label shown to the user") }
                                    },
                                    "required": ["id", "label"]
                                },
                                "description": tr(lang, "预设选项；仅允许自定义时可留空", "Preset options; may be empty when only a custom answer is allowed")
                            },
                            "allowCustom": {
                                "type": "boolean",
                                "description": tr(lang, "是否允许用户填写预设选项之外的内容", "Whether the user may enter an answer outside the presets")
                            }
                        },
                        "required": ["question", "kind", "options", "allowCustom"]
                    }
                }
            }),
        );
    }

    if plan_required {
        /*
         * 强制计划：每个工具都必须声明它属于哪一步；`submit_plan` 放在最前面，
         * 模型第一眼就能看到"先提交计划"。
         */
        if let Some(list) = tools.as_array_mut() {
            for tool in list.iter_mut() {
                // 控制工具不属于计划步骤，不注入 step。
                let name = tool.pointer("/function/name").and_then(Value::as_str);
                if matches!(name, Some("ask_user")) {
                    continue;
                }
                let supports_verification = matches!(name, Some("run_shell" | "read_file"));
                let params = &mut tool["function"]["parameters"];
                params["properties"]["step"] = json!({
                    "type": "string",
                    "description": tr(
                        lang,
                        "这一步属于计划的哪一步（必填，值为 submit_plan 里的步骤 id）",
                        "Which plan step this call belongs to (required; a step id from submit_plan)"
                    )
                });
                if let Some(required) = params["required"].as_array_mut() {
                    required.push(json!("step"));
                }
                if supports_verification {
                    params["properties"]["verifies"] = json!({
                        "type": "string",
                        "description": tr(lang,
                            "仅限只读验收：若本调用属于独立验收步骤，填写本次实际核对的动作步骤 id。",
                            "Read-only verification only: ID of the action step this separate check actually verifies.")
                    });
                }
            }
            list.insert(
                0,
                json!({
                    "type": "function",
                    "function": {
                        "name": "submit_plan",
                        "description": tr(
                            lang,
                            "提交或更新本轮执行计划。必须在第一次调用其他工具之前调用；探查后可以再次提交以充实计划，已完成的步骤会保留。计划步骤只登记计划，不授予执行权限，也不会额外弹确认。",
                            "Submit or update this turn's execution plan. It must be called before any other tool; after probing you may submit again to refine it, and completed steps are preserved. Registering a plan grants no execution permission and adds no confirmation.",
                        ),
                        "parameters": {
                            "type": "object",
                            "properties": {
                                "understanding": { "type": "string", "description": tr(lang, "一句话复述任务理解", "One sentence restating the task") },
                                "summary": { "type": "string", "description": tr(lang, "执行前用一句话说明实施方式、关键依赖和验收标准", "Before execution, summarize the approach, dependencies and acceptance criteria in one sentence") },
                                "prerequisites": {
                                    "type": "array",
                                    "items": { "type": "string" },
                                    "description": tr(lang, "需要用户确认的前提（只展示，不额外弹确认）", "Premises needing user confirmation (display only; no extra dialog)")
                                },
                                "steps": {
                                    "type": "array",
                                    "minItems": 1,
                                    "items": {
                                        "type": "object",
                                        "properties": {
                                            "id": { "type": "string", "description": tr(lang, "稳定 id，例如 s1", "Stable id, e.g. s1") },
                                            "phase": { "type": "string", "description": tr(lang, "所属主计划标题。同一目标下的子步骤复用同一标题", "Stable parent objective shared by steps of the same phase") },
                                            "fallbackFor": { "type": "string", "description": tr(lang, "仅改用替代方案时填写原失败步骤 id，新步骤沿用其主计划", "Only for a replacement. Reference a failed step id in this plan and use a fresh id for the alternative") },
                                            "title": { "type": "string", "description": tr(lang, "用户能看懂的一步标题", "A step title the user can understand") },
                                            "action": { "type": "string", "description": tr(lang, "预期动作：要看什么 / 要改什么", "Expected action: what to inspect or change") },
                                            "verify": { "type": "string", "description": tr(lang, "验证条件：怎样算这一步完成", "Verification: how completion is proven") },
                                            "kind": {
                                                "type": "string",
                                                "enum": ["probe", "action", "answer"],
                                                "description": tr(lang, "probe=只读探查；action=会改服务器；answer=纯聊天的一步回答", "probe = read-only inspection; action = changes the server; answer = a single chat answer")
                                            }
                                        },
                                        "required": ["id", "title", "action", "verify"]
                                    }
                                }
                            },
                            "required": ["steps"]
                        }
                    }
                }),
            );
        }
    }
    tools
}

/// 模型对这次调用的**自述**（可选，缺省时行为与以前完全一致）。
///
/// 平台只把它当"模型认为"：风险与权限始终由 [`classify_shell_detail`] 和
/// 用户选择的权限模式决定。两者冲突时先让模型自己改，而不是把矛盾甩给用户。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeclaredOp {
    /// 一句话操作目的（显示在操作过程与确认卡上）。
    pub purpose: Option<String>,
    /// 模型自认为的影响面 / 预期结果。
    pub expect: Option<String>,
    /// `read`（只读）或 `change`（会改服务器）；其他值视为未声明。
    pub intent: Option<String>,
}

impl DeclaredOp {
    /// 模型是否声明"这一步只读"。
    pub fn claims_read(&self) -> bool {
        self.intent.as_deref() == Some("read")
    }
}

/// 从工具参数里读模型的自述；三个字段都没写时返回 `None`。
fn declared_op(args: &Value) -> Option<DeclaredOp> {
    let text = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.chars().take(200).collect::<String>())
    };
    let declared = DeclaredOp {
        purpose: text("purpose"),
        expect: text("expect"),
        intent: text("intent")
            .map(|value| value.to_ascii_lowercase())
            .filter(|value| value == "read" || value == "change"),
    };
    (declared.purpose.is_some() || declared.expect.is_some() || declared.intent.is_some())
        .then_some(declared)
}

/// 一条已规划好的工具执行。
#[derive(Debug, Clone)]
pub struct PlannedTool {
    pub call: ToolCall,
    /// 实际发给 SSH 的完整脚本（含 `cd` 包装、退出码回传与内部标记）。
    ///
    /// **只用于执行与调试**：确认卡首屏显示的是 `display` + `summary`。
    pub command: String,
    /// 用户可读的命令（模型给的那一条，没有 `cd` 包装和内部标记）。
    pub display: String,
    /// 一句话操作摘要（确认卡首屏第一行，例如「更新 Nginx 配置」）。
    pub summary: Option<String>,
    pub timeout: Duration,
    /// 涉及的文件（前端生成标题、确认框展示）。
    pub path: Option<String>,
    /// 危险操作的影响说明。
    pub impact: Option<String>,
    /// 无法可靠解析的命令片段（`run_shell` 才有）。
    ///
    /// `Some` = 这段命令我们看不懂：风险按写兜底要确认，但界面必须说
    /// 「无法判断」，不能描述成"已经确定要修改"。
    pub unknown: Option<String>,
    /// 模型对这次调用的自述（目的 / 预期 / 只读还是改动）；没写时为 `None`。
    pub declared: Option<DeclaredOp>,
    /// 有备份时的回滚命令。
    pub rollback: Option<String>,
    /// `write_file` 覆盖已有文件时预期的备份路径。
    pub backup_path: Option<String>,
    /// `write_file` 这次明确提交的完整新内容（变更记录的 `proposedAfter`）。
    ///
    /// 只用于生成预览与 Diff；命令体另行 base64 编码，两者来自同一份参数。
    pub write_content: Option<String>,
    /// MCP 工具绑定：有值时执行走 MCP 客户端，而不是 SSH 命令。
    pub mcp: Option<crate::mcp::McpBinding>,
}

fn string_arg(args: &Value, key: &str) -> Result<String, String> {
    match args.get(key) {
        Some(Value::String(value)) => Ok(value.clone()),
        Some(_) => Err(format!("{key} 必须是字符串")),
        None => Err(format!("缺少参数 {key}")),
    }
}

/// 绝对路径 + 无控制字符 + 无 `..` 段。允许空格（拼命令前会转义）。
pub fn absolute_path(value: &str, field: &str) -> Result<String, String> {
    let value = value.trim();
    if !value.starts_with('/') {
        return Err(format!("{field} 必须是绝对路径"));
    }
    if value.contains('\0') || value.chars().any(char::is_control) {
        return Err(format!("{field} 不能包含控制字符"));
    }
    if value
        .split('/')
        .any(|segment| segment == ".." || segment == ".")
    {
        return Err(format!("{field} 不能包含 . 或 .. 路径段"));
    }
    if value.len() > 4096 {
        return Err(format!("{field} 过长"));
    }
    Ok(value.to_string())
}

/// 读取可能含凭据的文件：读也要先让用户确认。
pub fn is_sensitive_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.starts_with("/etc/shadow")
        || lower.starts_with("/etc/gshadow")
        || lower.starts_with("/etc/ssl/private")
        || lower.starts_with("/root/.ssh")
        || lower.contains("/.ssh/id_")
        || lower.ends_with("id_rsa")
        || lower.ends_with("id_ed25519")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
        || lower.contains("/.env")
        || lower.ends_with("/.env")
}

/// 系统目录：写这里的风险更高（会改变机器行为，而不只是业务文件）。
pub fn is_system_path(path: &str) -> bool {
    ["/etc/", "/boot/", "/usr/", "/lib/", "/bin/", "/sbin/"]
        .iter()
        .any(|prefix| path.starts_with(prefix))
        || path == "/etc"
}

/// 命令里出现 sudo（默认禁用，需用户显式允许）。
///
/// 只认**命令位置**上的 sudo：`grep sudo /var/log/auth.log` 是在查日志，
/// 不是在提权。
pub fn has_sudo(command: &str) -> bool {
    command
        .split(['\n', ';', '|', '&'])
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .any(|segment| {
            segment
                .split_whitespace()
                .find(|token| !token.contains('='))
                // 段首残留引号：`'sudo apt …` 也是提权，不能因为多了个引号就放过。
                .map(|token| token.trim_start_matches(['\'', '"', '\\']))
                == Some("sudo")
        })
}

/// 按**未加引号**的 `;`、换行、管道与 `&` 拆成独立命令段。
///
/// 三件事必须分清，否则只读命令会被误判成写入：
/// * 引号里的分隔符是普通字符：`grep "a|b" file` 是一条命令，不是两条；
/// * `2>&1` / `>&2` 里的 `&` 是**文件描述符复制**，不是"后台执行"；
/// * `&>file` 是 bash 的写文件重定向，也不是分隔符（后面的 `>` 会按重定向判）。
///
/// 返回 `None` 表示**解析不确定**（引号没闭合、结尾是裸反斜杠）。调用方必须
/// 按"需要确认"处理 —— 看不懂的命令绝不能被当成只读自动执行。
fn split_segments(command: &str) -> Option<Vec<String>> {
    let mut segments: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut chars = command.chars().peekable();
    let mut quote: Option<char> = None;

    while let Some(ch) = chars.next() {
        if let Some(active) = quote {
            current.push(ch);
            // 双引号里 `\"` 是转义；单引号里没有转义，反斜杠是普通字符。
            if active == '"' && ch == '\\' {
                current.push(chars.next()?);
            } else if ch == active {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                current.push(ch);
            }
            '\\' => {
                current.push(ch);
                current.push(chars.next()?);
            }
            ';' | '\n' | '|' => push_segment(&mut segments, &mut current),
            '&' => {
                // `2>&1`：`&` 紧跟在 `>` 后面；`&>file`：`&` 后面紧跟 `>`。
                let fd_redirect = current.trim_end().ends_with('>') || chars.peek() == Some(&'>');
                if fd_redirect {
                    current.push('&');
                } else {
                    push_segment(&mut segments, &mut current);
                }
            }
            _ => current.push(ch),
        }
    }

    if quote.is_some() {
        return None;
    }
    push_segment(&mut segments, &mut current);
    Some(segments)
}

fn push_segment(out: &mut Vec<String>, current: &mut String) {
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        out.push(trimmed.to_string());
    }
    current.clear();
}

/// 去掉 `FOO=bar` 这类前置环境变量赋值，并剥掉词首引号 / 反斜杠。
///
/// 最后这一步是必须的：`sh -c '…sed 's/a/b/' …'` 这种**单引号内再出现单引号**的
/// 命令，切段后段首会残留一个 `'`，`first_word` 就成了 `'grep` —— 只读白名单
/// 全部失配，整条命令被当成"不认识的写操作"，再叠上 /etc 规则就成了
/// 「危险 · 修改系统配置」。命令是模型拼的，这种引号残留很常见。
fn first_word(segment: &str) -> &str {
    segment
        .split_whitespace()
        .find(|token| !token.contains('='))
        .map(|token| token.trim_start_matches(['\'', '"', '\\']))
        .unwrap_or("")
}

/// 取第一个词，返回 `(词, 剩下的原文)`。原文要保持原样（引号、空格都要留着，
/// 后面要按引号取 `sh -c '…'` 的正文）。
fn take_word(text: &str) -> (&str, &str) {
    let trimmed = text.trim_start();
    match trimmed.find(char::is_whitespace) {
        Some(at) => (&trimmed[..at], &trimmed[at..]),
        None => (trimmed, ""),
    }
}

/// 去掉包在整段外面的一层引号（`'…'` / `"…"`）。
fn unquote(text: &str) -> String {
    let trimmed = text.trim();
    for quote in ['\'', '"'] {
        if trimmed.len() >= 2 && trimmed.starts_with(quote) && trimmed.ends_with(quote) {
            return trimmed[1..trimmed.len() - 1].to_string();
        }
    }
    trimmed.to_string()
}

fn is_shell_word(word: &str) -> bool {
    matches!(
        word,
        "sh" | "bash" | "ash" | "dash" | "zsh" | "/bin/sh" | "/bin/bash" | "/bin/ash" | "/bin/dash"
    )
}

include!("tools/archive.rs");

include!("tools/classification.rs");

include!("tools/effects.rs");

include!("tools/targets.rs");

include!("tools/execution.rs");

include!("tools/tests.rs");
