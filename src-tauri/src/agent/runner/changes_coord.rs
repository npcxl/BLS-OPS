use super::*;

// ---------------------------------------------------------------------------
// 文件变更：预览 → 版本核对 → 写入 → 回读
//
// 事实来源只有两个：**服务器上读到的内容**与**这次工具调用提交的内容**。
// 模型回复里的文件名 / 行数 / Markdown Diff 一律不采信。
// ---------------------------------------------------------------------------

pub(super) fn emit_change(io: &dyn AgentIo, task_id: &str, summary: FileChangeSummary) {
    let mut event = AgentEvent::new(task_id, "file_change");
    event.change_id = Some(summary.id.clone());
    event.change = Some(summary);
    io.emit(event);
}

pub(super) fn change_draft(
    input: &AgentInput,
    planned: &PlannedTool,
    step_index: u32,
    call_id: &str,
    id: &str,
    path: &str,
) -> ChangeDraft {
    ChangeDraft {
        id: id.to_string(),
        task_id: input.task_id.clone(),
        call_id: call_id.to_string(),
        step_index,
        workspace_id: input.workspace_id.clone(),
        server_id: input.server_id.clone(),
        server: input.server.clone(),
        tool: planned.call.name.clone(),
        path: path.to_string(),
    }
}

/// 落一条"拟修改"：`before` 是刚读到的服务器原文，`proposed` 是这次提交的新内容。
pub(super) fn store_preview(
    registry: &ChangeRegistry,
    draft: ChangeDraft,
    before: FileSnapshot,
    proposed: &str,
    planned: &PlannedTool,
) -> String {
    let id = draft.id.clone();
    // 提交内容同样过一遍脱敏：Diff 里不能出现明文密码 / 私钥。
    let (sanitized, touched) = sanitize(proposed);
    let touched = touched || before.redacted;
    // 规范路径（符号链接已解析）：文件头显示的就是服务器上真正被读的那个文件。
    let canonical = before.path.clone();
    registry.create(draft, "proposed", "proposed");
    registry.update(&id, |record| {
        if !canonical.is_empty() {
            record.path = canonical.clone();
        }
        record.before = Some(before);
        record.proposed = sanitized;
        record.redacted = touched;
        record.backup_path = planned.backup_path.clone();
        // 列表要显示 +N / -N：内容定下来时算一次，别在每次列表查询里重算。
        record.recount();
    });
    id
}

/// 写文件前的预览。返回 `None` = 当前 IO 不支持快照，不生成变更记录。
pub(super) async fn create_preview(
    io: &dyn AgentIo,
    input: &AgentInput,
    planned: &PlannedTool,
    step_index: u32,
    call_id: &str,
) -> Option<String> {
    let path = planned.path.as_deref()?;
    let content = planned.write_content.as_deref()?;
    let registry = io.changes();
    let id = uuid::Uuid::new_v4().to_string();
    match io.read_snapshot(&input.session_id, path).await {
        Ok(None) => return None,
        Ok(Some(snapshot)) => {
            store_preview(
                &registry,
                change_draft(input, planned, step_index, call_id, &id, path),
                snapshot,
                content,
                planned,
            );
        }
        Err(reason) => {
            // 读不到原文：**不生成 Diff**，但把原因如实记下来。
            let (sanitized, _) = sanitize(content);
            registry.create(
                change_draft(input, planned, step_index, call_id, &id, path),
                "unavailable",
                "none",
            );
            let en = matches!(Lang::from_locale(input.locale.as_deref()), Lang::En);
            registry.update(&id, |record| {
                record.proposed = sanitized;
                record.backup_path = planned.backup_path.clone();
                record.note = Some(if en {
                    format!("Could not read the file before the change: {reason}")
                } else {
                    format!("未能读取修改前的文件：{reason}")
                });
            });
        }
    }
    let summary = registry.get(&id)?;
    emit_change(io, &input.task_id, summary);
    Some(id)
}

pub(super) enum PreviewCheck {
    /// 版本没变，可以按用户确认的那一份执行。
    Verified,
    /// 文件在确认前被外部改过：旧预览作废，已按当前内容生成新预览。
    Regenerated { change_id: String, call_id: String },
    /// 连版本都核对不了：不放行。
    Failed(String),
}

/// 用户确认后、真正写入前再核对一次文件版本。
pub(super) async fn verify_preview(
    io: &dyn AgentIo,
    input: &AgentInput,
    planned: &PlannedTool,
    change_id: &str,
    attempt: u32,
) -> PreviewCheck {
    let registry = io.changes();
    let Some(record) = registry.record(change_id) else {
        return PreviewCheck::Verified;
    };
    let Some(path) = planned.path.as_deref() else {
        return PreviewCheck::Verified;
    };
    // 预览本来就没读到原文：没有可核对的基准，不在这里拦。
    let Some(before) = record.before.clone() else {
        return PreviewCheck::Verified;
    };
    let current = match io.read_snapshot(&input.session_id, path).await {
        Ok(None) => return PreviewCheck::Verified,
        Ok(Some(snapshot)) => snapshot,
        Err(reason) => {
            return PreviewCheck::Failed(match Lang::from_locale(input.locale.as_deref()) {
                Lang::Zh => format!(
                    "确认前无法重新核对文件版本：{reason}。这一步没有执行，请重新发起修改"
                ),
                Lang::En => format!(
                    "Could not re-check the file version before confirmation: {reason}. This step did not run; start the change again"
                ),
            })
        }
    };
    if before.exists == current.exists && before.sha == current.sha {
        return PreviewCheck::Verified;
    }

    // 旧确认只能用于它当时看到的那一版：作废并生成新预览。
    registry.update(change_id, |item| {
        item.status = "stale".to_string();
        item.note = Some(ui(
            Lang::from_locale(input.locale.as_deref()),
            "文件在确认前被外部修改，这份预览已作废",
            "The file changed externally before confirmation; this preview is void",
        ));
    });
    if let Some(summary) = registry.get(change_id) {
        emit_change(io, &input.task_id, summary);
    }

    let new_id = uuid::Uuid::new_v4().to_string();
    let new_call = format!("{}-r{}", record.call_id, attempt + 1);
    store_preview(
        &registry,
        change_draft(input, planned, record.step_index, &new_call, &new_id, path),
        current,
        &record.proposed,
        planned,
    );
    if let Some(summary) = registry.get(&new_id) {
        emit_change(io, &input.task_id, summary);
    }
    PreviewCheck::Regenerated {
        change_id: new_id,
        call_id: new_call,
    }
}

/// 写入之后：**重新回读**服务器文件，用 before 与 actualAfter 生成实际 Diff。
pub(super) async fn finish_change(
    io: &dyn AgentIo,
    input: &AgentInput,
    change_id: &str,
    planned: &PlannedTool,
    write_ok: bool,
    failure: Option<&str>,
    backup: Option<&str>,
) {
    let registry = io.changes();
    let Some(record) = registry.record(change_id) else {
        return;
    };
    let backup_path = backup
        .map(str::to_string)
        .or_else(|| planned.backup_path.clone());
    // `cp` 的标记只在备份真的成功后才打印：有标记 = 备份确实存在。
    let backup_verified = backup.is_some();
    // 变更面板的说明文字也跟界面语言走（英文界面下不该冒出中文 note）。
    let en = matches!(Lang::from_locale(input.locale.as_deref()), Lang::En);

    if !write_ok {
        registry.update(change_id, |record| {
            record.status = "write_failed".to_string();
            record.note = Some(match failure {
                Some(reason) if !reason.trim().is_empty() => {
                    if en {
                        format!(
                            "Write failed: {}; the server file was not changed.",
                            reason.trim()
                        )
                    } else {
                        format!(
                            "写入失败：{}；服务器上的文件没有被这次写入改动",
                            reason.trim()
                        )
                    }
                }
                _ => {
                    if en {
                        "Write failed: the server file was not changed.".to_string()
                    } else {
                        "写入失败：服务器上的文件没有被这次写入改动".to_string()
                    }
                }
            });
            record.backup_path = backup_path.clone();
            record.backup_verified = backup_verified;
        });
        if let Some(summary) = registry.get(change_id) {
            emit_change(io, &input.task_id, summary);
        }
        return;
    }

    // 原文没读到（预览就已经是 unavailable）：写入可能成功了，但没有基准就
    // 不能生成"全新增"的假 Diff，保持"未采集"并写明原因。
    if record.before.is_none() {
        registry.update(change_id, |item| {
            item.stage = "none".to_string();
            item.status = "unavailable".to_string();
            item.note = Some(
                if en {
                    "Could not read the file before the write, so the actual change cannot be proven (the write may have applied — verify with Remote files)."
                } else {
                    "未能读取修改前的内容，无法证明实际改动了什么（写入可能已生效，请用远程文件核对）"
                }
                    .to_string(),
            );
            item.backup_path = backup_path.clone();
            item.backup_verified = backup_verified;
        });
        if let Some(summary) = registry.get(change_id) {
            emit_change(io, &input.task_id, summary);
        }
        return;
    }

    let Some(path) = planned.path.as_deref() else {
        return;
    };
    match io.read_snapshot(&input.session_id, path).await {
        Ok(Some(snapshot)) if snapshot.exists => {
            let before = record.before.clone();
            let unchanged = before.is_some_and(|item| item.exists && item.sha == snapshot.sha);
            registry.update(change_id, |record| {
                record.stage = "actual".to_string();
                record.status = if unchanged { "unchanged" } else { "written" }.to_string();
                record.actual = Some(snapshot);
                record.backup_path = backup_path.clone();
                record.backup_verified = backup_verified;
                record.note = unchanged.then(|| {
                    if en {
                        "Write finished, but the read-back matched the file as it already was."
                    } else {
                        "回读内容与写入前一致：这次没有产生改动"
                    }
                    .to_string()
                });
                record.recount();
            });
        }
        Ok(Some(_)) => {
            registry.update(change_id, |record| {
                record.stage = "none".to_string();
                record.status = "readback_failed".to_string();
                record.note = Some(
                    if en {
                        "Target file missing after the write: the server content cannot be proven."
                    } else {
                        "写入后目标文件不存在：无法证明服务器上的实际内容"
                    }
                    .to_string(),
                );
                record.backup_path = backup_path.clone();
                record.backup_verified = backup_verified;
            });
        }
        Ok(None) => {
            registry.update(change_id, |record| {
                record.stage = "none".to_string();
                record.status = "unavailable".to_string();
                record.note = Some(if en {
                    "Read-back is not supported in this environment; actual content cannot be proven."
                } else {
                    "当前环境不支持回读，无法证明实际内容"
                }
                    .to_string());
                record.backup_path = backup_path.clone();
                record.backup_verified = backup_verified;
            });
        }
        Err(reason) => {
            registry.update(change_id, |record| {
                record.stage = "none".to_string();
                record.status = "readback_failed".to_string();
                record.note = Some(if en {
                    format!("Write was sent, but read-back failed: {reason}")
                } else {
                    format!("写入已发送，但回读失败：{reason}")
                });
                record.backup_path = backup_path.clone();
                record.backup_verified = backup_verified;
            });
        }
    }
    if let Some(summary) = registry.get(change_id) {
        emit_change(io, &input.task_id, summary);
    }
}

/// 普通 shell 的写操作：没有明确目标与前后快照 → 如实标注"未采集文件差异"。
pub(super) fn record_uncollected(
    io: &dyn AgentIo,
    input: &AgentInput,
    planned: &PlannedTool,
    step_index: u32,
    call_id: &str,
) {
    let registry = io.changes();
    let id = uuid::Uuid::new_v4().to_string();
    let draft = change_draft(
        input,
        planned,
        step_index,
        call_id,
        &id,
        planned.path.as_deref().unwrap_or(""),
    );
    registry.create(draft, "uncollected", "none");
    let command: String = planned.display.chars().take(200).collect();
    let en = matches!(Lang::from_locale(input.locale.as_deref()), Lang::En);
    registry.update(&id, |record| {
        record.uncollected = true;
        record.note = Some(if en {
            format!(
                "A plain shell command has no reliable target/read-back snapshot, so no file diff was collected: {command}"
            )
        } else {
            format!(
                "普通 shell 命令无法可靠取得明确目标与前后快照，该操作未采集文件差异：{command}"
            )
        });
    });
    if let Some(summary) = registry.get(&id) {
        emit_change(io, &input.task_id, summary);
    }
}

/// `run_shell` 写操作的**可确定目标**：执行前各读一份快照。
///
/// 解析不出目标时返回空表，调用方退回"未采集差异"的占位记录。
pub(super) async fn shell_baseline(
    io: &dyn AgentIo,
    input: &AgentInput,
    planned: &PlannedTool,
    base_cwd: &str,
) -> Vec<(String, FileSnapshot)> {
    if planned.call.name != "run_shell" {
        return Vec::new();
    }
    let mut out = Vec::new();
    for path in super::super::tools::shell_write_targets(&planned.display, base_cwd) {
        if let Ok(Some(snapshot)) = io.read_snapshot(&input.session_id, &path).await {
            out.push((path, snapshot));
        }
    }
    out
}

/// 执行后回读 shell 目标，落成真实 Diff（`before` 来自执行前）。
pub(super) async fn record_shell_changes(
    io: &dyn AgentIo,
    input: &AgentInput,
    planned: &PlannedTool,
    step_index: u32,
    call_id: &str,
    baseline: Vec<(String, FileSnapshot)>,
    ok: bool,
    failure: Option<&str>,
) {
    if baseline.is_empty() {
        return;
    }
    let registry = io.changes();
    let en = matches!(Lang::from_locale(input.locale.as_deref()), Lang::En);
    for (path, before) in baseline {
        let readback = io.read_snapshot(&input.session_id, &path).await;
        let after = readback.as_ref().ok().and_then(|item| item.clone());
        let unchanged = after
            .as_ref()
            .is_some_and(|snapshot| snapshot.exists && before.exists && snapshot.sha == before.sha);
        let status = if !ok {
            "write_failed"
        } else if readback.is_err() {
            "readback_failed"
        } else if unchanged {
            "unchanged"
        } else {
            "written"
        };
        let id = uuid::Uuid::new_v4().to_string();
        registry.create(
            change_draft(input, planned, step_index, call_id, &id, &path),
            status,
            "actual",
        );
        registry.update(&id, |record| {
            record.before = Some(before.clone());
            match after.clone() {
                Some(snapshot) => record.actual = Some(snapshot),
                None => record.stage = "none".to_string(),
            }
            record.note = if !ok {
                Some(match (failure, en) {
                    (Some(line), false) => format!("命令执行失败：{line}"),
                    (None, false) => "命令执行失败".to_string(),
                    (Some(line), true) => format!("Command failed: {line}"),
                    (None, true) => "Command failed".to_string(),
                })
            } else if readback.is_err() {
                Some(
                    if en {
                        "Could not read the target back after writing, so the actual change cannot be proven"
                    } else {
                        "写入后无法回读目标文件，不能证明实际改动"
                    }
                    .to_string(),
                )
            } else if unchanged {
                Some(
                    if en {
                        "The read-back matched the pre-run state: this command produced no change"
                    } else {
                        "命令执行后回读与执行前一致：这次没有产生改动"
                    }
                    .to_string(),
                )
            } else {
                None
            };
            record.recount();
        });
        if let Some(summary) = registry.get(&id) {
            emit_change(io, &input.task_id, summary);
        }
    }
}
