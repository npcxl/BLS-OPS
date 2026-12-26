/// 管道里出现归档命令时，必须让 shell 传播**其中一段**的失败。
///
/// `unzip -o dist.zip -d /var/www | tail -n 5` 的退出码是 `tail` 的：解压失败
/// （缺包 / 坏包 / 非零退出）也会被当成成功。bash / zsh 支持 `pipefail`，dash
/// 不支持 —— 所以用 `(set -o pipefail) 2>/dev/null` 先探测再启用，不能直接把
/// 失败写到 stderr 里吓用户。
fn archive_pipeline_needs_pipefail(command: &str) -> bool {
    if !command.contains('|') {
        return false;
    }
    let lower = command.to_ascii_lowercase();
    lower.contains("unzip") || lower.contains("tar ") || lower.trim_start().starts_with("tar ")
}

/// 把命令包进"切到 cwd → 执行 → 回读 pwd → 保留退出码"的外壳。
///
/// 不切目录就不知道模型现在在哪：`cd /var/www && ls` 之后下一条命令仍然要在
/// `/var/www` 里跑，所以每条都显式 `cd` 到上次回读到的目录。
pub fn wrap_with_cwd(cwd: &str, command: &str) -> String {
    let body = if archive_pipeline_needs_pipefail(command) {
        // 只对归档管道启用：其它管道（`grep -q` / `head`）的"没匹配到"是正常
        // 结果，全局打开 pipefail 会把探测步骤误判成失败。
        format!("if (set -o pipefail) 2>/dev/null; then set -o pipefail; fi\n{command}")
    } else {
        command.to_string()
    };
    format!(
        "if ! cd {cwd}; then printf '\\n{MISSING}\\n'; exit 98; fi\n{command}\n__bls_rc=$?\nprintf '\\n{PWD}%s\\n' \"$PWD\"\nexit $__bls_rc",
        cwd = shell_quote(cwd),
        MISSING = PWD_FAIL_MARKER,
        PWD = PWD_MARKER,
        command = body
    )
}

/// 被标记行处理过的输出。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkedOutput {
    pub stdout: String,
    /// 命令结束后的真实目录（没回读到就是 `None`）。
    pub cwd: Option<String>,
    pub backup: Option<String>,
    pub pwd_failed: bool,
    pub backup_failed: bool,
    pub wrote: bool,
}

/// 去掉命令尾部的标记行，并把它们解析出来。
pub fn strip_markers(stdout: &str) -> MarkedOutput {
    let mut out = MarkedOutput::default();
    let mut lines: Vec<&str> = Vec::new();
    for line in stdout.split('\n') {
        let trimmed = line.trim_end_matches('\r');
        if let Some(path) = trimmed.strip_prefix(PWD_MARKER) {
            let path = path.trim();
            if !path.is_empty() {
                out.cwd = Some(path.to_string());
            }
            continue;
        }
        if trimmed.trim() == PWD_FAIL_MARKER {
            out.pwd_failed = true;
            continue;
        }
        if let Some(path) = trimmed.strip_prefix(BACKUP_MARKER) {
            out.backup = Some(path.trim().to_string());
            continue;
        }
        if trimmed.trim() == BACKUP_FAIL_MARKER {
            out.backup_failed = true;
            continue;
        }
        if trimmed.starts_with(WROTE_MARKER) {
            out.wrote = true;
            continue;
        }
        lines.push(line);
    }
    // 标记前会多出一个空行：去掉尾部的空白行，结果里不留"每步以空行结尾"。
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    out.stdout = lines.join("\n");
    out
}

/// `write_file` 的命令体：按策略先备份（失败即中止），再 base64 写入。
fn write_command(
    target: &str,
    content: &str,
    stamp: u64,
    backup_before_write: bool,
    retention_days: u32,
) -> (String, Option<BackupPlan>) {
    use base64::Engine as _;
    let backup = backup_before_write.then(|| plan_write_backup(target, stamp));
    let encoded = base64::engine::general_purpose::STANDARD.encode(content.as_bytes());
    let backup_block = match &backup {
        Some(plan) => {
            let cleanup = backup_cleanup_command(target, retention_days)
                .map(|line| format!("{line}\n"))
                .unwrap_or_default();
            format!(
                "__bls_backup={backup_path}\n\
                 if [ -s \"$__bls_target\" ]; then\n\
                 \x20 if ! {copy}; then printf '\\n{backup_fail}\\n'; exit 97; fi\n\
                 \x20 printf '\\n{backup_marker}%s\\n' \"$__bls_backup\"\n\
                 elif [ -e \"$__bls_target\" ]; then\n\
                 \x20 if ! cp -a \"$__bls_target\" \"$__bls_backup\" || [ ! -e \"$__bls_backup\" ]; then printf '\\n{backup_fail}\\n'; exit 97; fi\n\
                 \x20 printf '\\n{backup_marker}%s\\n' \"$__bls_backup\"\n\
                 fi\n\
                 {cleanup}",
                backup_path = shell_quote(&plan.path),
                copy = plan.command,
                backup_fail = BACKUP_FAIL_MARKER,
                backup_marker = BACKUP_MARKER,
                cleanup = cleanup,
            )
        }
        None => String::new(),
    };
    let command = format!(
        "__bls_target={target}\n\
         {backup_block}\
         mkdir -p \"$(dirname \"$__bls_target\")\" || exit 95\n\
         if ! printf %s '{encoded}' | base64 -d > \"$__bls_target\"; then printf '\\n__BLS_WRITE_FAIL__\\n'; exit 96; fi\n\
         printf '\\n{wrote}%s\\n' \"$__bls_target\"",
        target = shell_quote(target),
        backup_block = backup_block,
        encoded = encoded,
        wrote = WROTE_MARKER,
    );
    (command, backup)
}

mod severe;
pub(super) use severe::access_service;

/// 影响特别严重、即使「完全权限」也必须二次确认的操作。
///
/// 日常运维（上传 / mkdir / unzip / 明确目录的配置修改 / 构建 / 部署）不在这里；
/// 这里只列不可恢复或可能直接失联的动作。返回给用户的是一句具体原因。
pub fn severe_operation_reason(planned: &PlannedTool) -> Option<String> {
    severe_operation_reason_lang(planned, Lang::Zh)
}

pub fn severe_operation_reason_lang(planned: &PlannedTool, lang: Lang) -> Option<String> {
    /*
     * MCP 工具的影响来自第三方声明，平台没有独立验证手段：
     * * 声明可写 / 声明与参数冲突 → 即便「完全权限」也要用户确认；
     * * 声明只读且无写入信号 → 按只读执行（仍会在调用前复查声明是否变化）。
     *
     * 这里不能用 `planned.call.risk` 反推：风险正是由这个函数参与决定的。
     */
    if let Some(binding) = planned.mcp.as_ref() {
        match binding.effect() {
            // 声明只读且无写入信号：不再拿 `MCP · 服务 · 工具` 这行展示文本
            // 去套 shell 的 `/etc` / 服务名规则，避免把只读调用误报成严重操作。
            crate::mcp::McpEffect::DeclaredReadOnly => return None,
            crate::mcp::McpEffect::Write => {
                return Some(tr(
                    lang,
                    "第三方 MCP 工具声明可能写入；Work 模式无法独立验证，执行前请核对",
                    "The third-party MCP tool declares a possible write; Work mode cannot verify it independently, so review it before running",
                ));
            }
            crate::mcp::McpEffect::Unknown => {
                return Some(tr(
                    lang,
                    "该 MCP 工具的只读声明与名称 / 参数冲突，影响未知，执行前请核对",
                    "This MCP tool's read-only claim conflicts with its name/parameters; the effect is unknown, so review it before running",
                ));
            }
        }
    }
    severe::reason(planned, lang)
}

/// 这次操作在当前权限模式下是否还需要用户确认。
///
/// 普通模式：所有写 / 危险操作都确认；
/// 完全权限：日常写入直接执行，只有 [`severe_operation_reason`] 命中的严重操作
/// 才二次确认。只读操作永远不确认。
pub fn requires_confirmation(planned: &PlannedTool, full_permissions: bool) -> bool {
    planned.call.risk.needs_approval()
        && (!full_permissions || severe_operation_reason(planned).is_some())
}

/// 工具名 + 参数 → 可执行计划（风险、超时、影响、备份都定好）。
///
/// 默认备份策略沿用旧行为；运行中的任务用 [`plan_tool_with_backup`] 传入
/// 权限页里的真实开关。
pub fn plan_tool(name: &str, args: &Value, cwd: &str, stamp: u64) -> Result<PlannedTool, String> {
    plan_tool_with_backup(name, args, cwd, stamp, &BackupPolicy::default())
}

pub fn plan_tool_with_backup(
    name: &str,
    args: &Value,
    cwd: &str,
    stamp: u64,
    backup: &BackupPolicy,
) -> Result<PlannedTool, String> {
    plan_tool_for_locale(name, args, cwd, stamp, backup, Lang::Zh)
}

/// 界面语言版本的规划：摘要 / 影响 / 错误按 `lang` 生成。
///
/// 工具身份（命令、路径、风险、备份）与语言无关，不会被翻译影响。
pub fn plan_tool_for_locale(
    name: &str,
    args: &Value,
    cwd: &str,
    stamp: u64,
    backup: &BackupPolicy,
    lang: Lang,
) -> Result<PlannedTool, String> {
    let tool = name.trim();
    /// 无法可靠解析的片段（只有 `run_shell` 会有）。
    let mut unknown: Option<String> = None;
    /// 模型自述（目的 / 预期 / 只读还是改动）。
    let mut declared: Option<DeclaredOp> = None;
    let (call_name, risk, command, display, summary, timeout, path, impact, rollback, backup_path) =
        match tool {
            "run_shell" | "shell" => {
                // 模型偶尔给 CRLF：`\r` 会变成命令的一部分（bash 把它当普通字符），
                // 统一成 `\n` 再执行。
                let raw = string_arg(args, "command")?
                    .replace("\r\n", "\n")
                    .replace('\r', "\n");
                let raw = raw.trim().to_string();
                if raw.is_empty() {
                    return Err(tr(lang, "command 不能为空", "command must not be empty"));
                }
                if raw.len() > 32 * 1024 {
                    return Err(tr(
                        lang,
                        "单条命令过长（上限 32 KB）",
                        "command is too long (limit 32 KB)",
                    ));
                }
                if raw.contains('\0') {
                    return Err(tr(
                        lang,
                        "command 不能包含空字符",
                        "command must not contain NUL characters",
                    ));
                }
                let cwd = match args.get("cwd").and_then(Value::as_str) {
                    Some(value) => absolute_path(value, "cwd")?,
                    None => cwd.to_string(),
                };
                let classification = classify_shell_detail(&raw);
                let risk = classification.risk;
                let archive = parse_archive_operation(&raw, &cwd);
                /*
                 * 看不懂的命令：**如实说看不懂**。
                 *
                 * 风险按写处理，是否确认由实际权限决定。摘要不能写成"将修改 …"——
                 * 那是在替用户断言一件我们并不知道的事。归档命令解析成功时
                 * 以归档动作为准（它是确定的）。
                 */
                let parsed_unknown = classification.unknown.clone().filter(|_| archive.is_none());
                let mut impact = match &parsed_unknown {
                    Some(_) => Some(tr(
                        lang,
                        "影响无法判断：命令中有部分内容无法静态解析，将按当前权限处理",
                        "Impact cannot be determined: parts of the command could not be parsed. The current permission policy applies.",
                    )),
                    None => archive
                        .as_ref()
                        .map(|op| op.impact_lang(lang))
                        .or_else(|| describe_impact_lang(&raw, risk, lang)),
                };
                let summary = match &parsed_unknown {
                    Some(fragment) => Some(tr(
                        lang,
                        format!("无法判断 `{fragment}` 的全部影响（按写入处理）"),
                        format!(
                            "Cannot determine the full effect of `{fragment}` (treated as a write)"
                        ),
                    )),
                    None => archive
                        .as_ref()
                        .map(|op| op.summary_lang(lang))
                        .or_else(|| describe_operation_lang(&raw, risk, None, lang)),
                };
                unknown = parsed_unknown;
                /*
                 * 模型自述：**只影响话术与冲突反馈**，不改变风险判定。
                 *
                 * 写了 purpose 就把它补进影响说明 —— 确认卡上既能看到平台的
                 * 判定（"删除文件"），也能看到 AI 说这一步要做什么。
                 */
                declared = declared_op(args);
                if let Some(purpose) = declared.as_ref().and_then(|item| item.purpose.as_deref()) {
                    if risk != ToolRisk::Read {
                        let expect = declared.as_ref().and_then(|item| item.expect.as_deref());
                        let line = match expect {
                            Some(expect) => tr(
                                lang,
                                format!("这一步要做：{purpose}（预期：{expect}）"),
                                format!("This step: {purpose} (expected: {expect})"),
                            ),
                            None => tr(
                                lang,
                                format!("这一步要做：{purpose}"),
                                format!("This step: {purpose}"),
                            ),
                        };
                        impact = Some(match impact {
                            Some(text) if !text.is_empty() => {
                                format!("{line}{}{text}", clause_sep(lang))
                            }
                            _ => line,
                        });
                    }
                }
                /*
                 * shell 的写 / 删也按策略备份：用已校验的写目标（含 rm / sed -i /
                 * 重定向），`cp -a` 失败就 exit 97，原命令不会执行。
                 * 删除目标解析不出来时宁可不跑 —— 删掉之后就没有原文件可备份了。
                 */
                let mut script = raw.clone();
                let mut backup_path = None;
                if risk != ToolRisk::Read && shell_may_write(&raw) {
                    let deletes = shell_has_delete(&raw);
                    let need = if deletes {
                        backup.before_delete
                    } else {
                        backup.before_write
                    };
                    if need {
                        let targets = shell_write_targets(&raw, &cwd);
                        if targets.is_empty() {
                            if deletes {
                                return Err(tr(
                                    lang,
                                    "删除前需要备份，但无法确定要删除的路径：请改成明确的绝对路径，或在权限页关闭「删除前备份」。",
                                    "Backup-before-delete is on, but the deleted path cannot be determined: use explicit absolute paths, or turn off \"Back up before delete\" on the Permissions page.",
                                ));
                            }
                            let note = tr(
                                lang,
                                "未能确定目标文件，本次未创建备份",
                                "The target file could not be determined, so no backup was created",
                            );
                            impact = Some(match impact {
                                Some(text) if !text.is_empty() => {
                                    format!("{text}{}{note}", clause_sep(lang))
                                }
                                _ => note,
                            });
                        } else {
                            let prefix =
                                shell_backup_script(&targets, stamp, backup.retention_days);
                            script = format!("{prefix}{raw}");
                            backup_path = Some(format!("{}{}{}", targets[0], BACKUP_MARK, stamp));
                        }
                    }
                }
                let wrapped = wrap_with_cwd(&cwd, &script);
                (
                    "run_shell",
                    risk,
                    wrapped,
                    raw,
                    summary,
                    MAX_COMMAND_SECONDS,
                    None,
                    impact,
                    None,
                    backup_path,
                )
            }
            "read_file" | "read" => {
                let path = absolute_path(&string_arg(args, "path")?, "path")?;
                let offset = args
                    .get("offset")
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
                    .max(1);
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(300)
                    .clamp(1, 2000);
                let end = offset.saturating_add(limit - 1);
                let risk = if is_sensitive_path(&path) {
                    ToolRisk::Write
                } else {
                    ToolRisk::Read
                };
                let impact = (risk != ToolRisk::Read).then(|| {
                    tr(
                        lang,
                        "这个文件通常包含凭据或私钥，内容会发给模型",
                        "This file usually contains credentials or a private key; its content is sent to the model",
                    )
                });
                let summary = describe_operation_lang("", risk, Some(&path), lang);
                let command = format!(
                    "awk 'NR>={offset} && NR<={end} {{printf \"%6d\\t%s\\n\", NR, $0}}' {path}",
                    path = shell_quote(&path)
                );
                (
                    "read_file",
                    risk,
                    command.clone(),
                    command,
                    summary,
                    30,
                    Some(path),
                    impact,
                    None,
                    None,
                )
            }
            "git_repository" => {
                let op = crate::git_access::Operation::parse(args, lang)?;
                let display = op.display();
                let summary = match op.action.as_str() {
                    "clone" => tr(lang, "克隆 Git 仓库", "Clone Git repository"),
                    "pull" => tr(lang, "拉取 Git 更新", "Pull Git changes"),
                    "push" => tr(lang, "推送 Git 提交", "Push Git commit"),
                    _ => tr(lang, "查看远端分支", "List remote branches"),
                };
                let impact = match op.action.as_str() {
                    "clone" => Some(tr(
                        lang,
                        "在服务器上新建仓库目录",
                        "Create a new checkout on the server",
                    )),
                    "pull" => Some(tr(
                        lang,
                        "只快进更新干净的工作区",
                        "Fast-forward a clean working tree only",
                    )),
                    "push" => Some(tr(
                        lang,
                        "将指定提交推送到远端同名分支，不强制覆盖",
                        "Push this commit to the matching upstream branch without forcing",
                    )),
                    _ => None,
                };
                (
                    "git_repository",
                    op.risk(),
                    display.clone(),
                    display,
                    Some(summary),
                    120,
                    (!op.path.is_empty()).then_some(op.path),
                    impact,
                    None,
                    None,
                )
            }
            "list_dir" | "ls" => {
                let path = absolute_path(&string_arg(args, "path")?, "path")?;
                let command = format!("ls -la {}", shell_quote(&path));
                (
                    "list_dir",
                    ToolRisk::Read,
                    command.clone(),
                    command,
                    None,
                    30,
                    Some(path),
                    None,
                    None,
                    None,
                )
            }
            "write_file" | "write" => {
                let path = absolute_path(&string_arg(args, "path")?, "path")?;
                let content = string_arg(args, "content")?;
                if content.len() > MAX_WRITE_BYTES {
                    return Err(tr(
                        lang,
                        format!(
                            "content 过大（上限 {} KB）；大文件请用 run_shell 分块写入",
                            MAX_WRITE_BYTES / 1024
                        ),
                        format!(
                            "content is too large (limit {} KB); write large files in chunks with run_shell",
                            MAX_WRITE_BYTES / 1024
                        ),
                    ));
                }
                let risk = if is_system_path(&path) {
                    ToolRisk::Danger
                } else {
                    ToolRisk::Write
                };
                let (command, backup) = write_command(
                    &path,
                    &content,
                    stamp,
                    backup.before_write,
                    backup.retention_days,
                );
                let backup_note = match &backup {
                    Some(_) => tr(
                        lang,
                        "如有原文件，将先备份再覆盖",
                        "If the file exists, it is backed up before being overwritten",
                    ),
                    None => tr(
                        lang,
                        "此操作未备份：未启用备份（权限页已关闭修改前备份）",
                        "No backup for this write: backup-before-write is off on the Permissions page",
                    ),
                };
                let impact = if risk == ToolRisk::Danger {
                    Some(tr(
                        lang,
                        format!("会覆盖系统目录下的文件 {path}（{backup_note}）"),
                        format!("Overwrites {path} under a system directory ({backup_note})"),
                    ))
                } else {
                    Some(tr(
                        lang,
                        format!("会覆盖 {path}（{backup_note}）"),
                        format!("Overwrites {path} ({backup_note})"),
                    ))
                };
                let rollback = backup.as_ref().map(|plan| plan.rollback.clone());
                let backup_path = backup.as_ref().map(|plan| plan.path.clone());
                let summary = describe_operation_lang("", risk, Some(&path), lang);
                (
                    "write_file",
                    risk,
                    command,
                    tr(lang, format!("写入 {path}"), format!("Write {path}")),
                    summary,
                    60,
                    Some(path),
                    impact,
                    rollback,
                    backup_path,
                )
            }
            other => {
                return Err(tr(
                    lang,
                    format!("未知工具：{other}"),
                    format!("Unknown tool: {other}"),
                ))
            }
        };

    let mut call_args = args.clone();
    if call_name == "run_shell" && call_args.get("cwd").and_then(Value::as_str).is_none() {
        call_args["cwd"] = serde_json::Value::String(cwd.to_owned());
    }
    Ok(PlannedTool {
        call: ToolCall {
            id: String::new(),
            name: call_name.to_string(),
            args: call_args,
            risk,
        },
        command,
        display,
        summary,
        timeout: Duration::from_secs(timeout),
        path,
        impact,
        rollback,
        backup_path,
        unknown,
        declared,
        // 与 `write_command` 用的是**同一份参数**：预览里的新内容不是模型口述，
        // 而是这次调用真正提交的正文。
        write_content: (call_name == "write_file").then(|| {
            args.get("content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        }),
        mcp: None,
    })
}
