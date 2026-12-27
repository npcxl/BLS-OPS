//! Foreground SFTP edits retain the exact folder handle and version shown in approval.
use super::*;
use anyhow::ensure;
use rust_ops_common::{
    file_diff::{diff_lines, DiffKind},
    ids::ToolCallId,
    redact::redact_str,
};
use tokio_util::sync::CancellationToken;

pub(super) fn search(input: &str, query: &str) -> String {
    let mut result = String::new();
    for (n, line) in input
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains(query))
    {
        if result.len() + line.len() > 10000 {
            result.push_str("…结果已截断");
            break;
        }
        result.push_str(&format!("{}: {line}\n", n + 1));
    }
    if result.is_empty() {
        "无匹配行".into()
    } else {
        redact_str(&result)
    }
}

fn replace_literal(before: &str, old: &str, text: &str) -> Result<String> {
    ensure!(
        !old.is_empty() && before.match_indices(old).take(2).count() == 1,
        "原文缺失或不唯一，请重新读取并提供更完整的上下文"
    );
    let updated = before.replacen(old, text, 1);
    ensure!(
        updated.len() as u64 <= rust_ops_ssh::MAX_EDIT_BYTES,
        "修改结果超过 128 KiB"
    );
    Ok(updated)
}

fn preview(path: &str, before: &str, after: &str, new: bool) -> String {
    let diff = diff_lines(before, after);
    let verb = if new { "新建" } else { "编辑" };
    let mut body = format!(
        "SFTP · {verb} {path}\n+{}  −{}",
        diff.additions, diff.deletions
    );
    if diff.too_large {
        body.push_str("\n变更过大，无法逐行展示。")
    }
    for line in diff.hunks.iter().flat_map(|h| h.lines.iter()) {
        let prefix = match line.kind {
            DiffKind::Del => "-",
            DiffKind::Add => "+",
            DiffKind::Context => continue,
        };
        if body.len() + line.text.len() > 16000 {
            body.push_str("\n…差异过长，预览已截断");
            break;
        }
        body.push_str(&format!("\n{prefix} {}", line.text.trim_end_matches('\r')));
    }
    if before != after && diff.additions + diff.deletions == 0 {
        body.push_str("\n换行符或文件结尾发生变化")
    }
    redact_str(&body)
}

impl ServerToolExecutor {
    pub(super) async fn edit_file(
        &self,
        id: ToolCallId,
        op: ToolInvocation,
        approval: Option<String>,
        cancel: &CancellationToken,
    ) -> Result<Option<String>> {
        let gate = self.gate.as_ref().context("仅限前台会话")?;
        let ToolInvocation::FileChange { path, old, text } = op else {
            anyhow::bail!("不是文件操作")
        };
        let (parent, name) = path.rsplit_once('/').context("请使用文件绝对路径")?;
        let parent = if parent.is_empty() { "/" } else { parent };
        ensure!(!cancel.is_cancelled(), "已取消");
        let (folder, entries) = self
            .service
            .sessions
            .browse_folder(&server_session_key(self.server_id), Some(parent.into()))
            .await?;
        ensure!(
            folder.path() == parent && folder.child_path(name)? == path,
            "实际路径不同，请使用真实路径"
        );
        let original = if old.is_some() {
            Some(folder.read_edit(name).await?)
        } else {
            ensure!(
                !entries.iter().any(|f| f.name == name),
                "目标已存在，请读取后使用 edit_file"
            );
            None
        };
        let before = original
            .as_ref()
            .and_then(|f| f.content.as_deref())
            .unwrap_or("");
        let after = match old {
            Some(old) => replace_literal(before, &old, &text)?,
            None => text,
        };
        if original.is_some() && before == after {
            return Ok(Some("内容一致，未写入".into()));
        }
        if let Some(reason) = approval {
            let display = ToolInvocation::RunCommand {
                command: preview(&path, before, &after, original.is_none()),
                timeout_seconds: 0,
            };
            let approved = tokio::select! {_=cancel.cancelled()=>false, ok=gate.ask(id,&display,reason,vec![])=>ok};
            if !approved {
                return Ok(None);
            }
        }
        ensure!(!cancel.is_cancelled(), "已取消");
        let result = if let Some(original) = original {
            match folder
                .save_edit(name, &original.version, &after, || {
                    ensure!(!cancel.is_cancelled(), "已取消");
                    Ok(())
                })
                .await?
            {
                rust_ops_ssh::EditResult::Conflict(_) => {
                    anyhow::bail!("文件已变化，未覆盖，请重新读取并核对")
                }
                rust_ops_ssh::EditResult::Saved { backup, .. } => {
                    format!("已编辑并验证 {path}，备份 {backup}")
                }
            }
        } else {
            folder.create_text(name, &after, cancel).await?;
            format!("已新建并回读验证 {path}")
        };
        Ok(Some(result))
    }
}

#[test]
fn literal_diff_rejects_ambiguity_and_search_reports_line_numbers() {
    assert!(replace_literal("a\na", "a", "b").is_err());
    assert_eq!(replace_literal("一\n二", "二", "三\n").unwrap(), "一\n三\n");
    let diff = preview("/opt/test", "old", "new", false);
    assert!(diff.contains("- old") && diff.contains("+ new"));
    assert_eq!(search("one\ntwo", "two"), "2: two\n");
}
