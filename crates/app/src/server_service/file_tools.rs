//! Foreground SFTP edits retain the exact folder handle and version shown in approval.
use super::*;
use anyhow::ensure;
use rust_ops_common::{
    file_diff::{diff_lines, DiffKind},
    ids::ToolCallId,
    redact::redact_str,
};
use tokio_util::sync::CancellationToken;

use crate::approval::FilePreview;
use rust_ops_ssh::{RemoteFileContent, TransferFolder};

/// Held only by one run. The original folder and version stay bound until commit.
pub(crate) type ReviewedFiles =
    std::sync::Mutex<std::collections::HashMap<ToolCallId, Option<Prepared>>>;
pub(crate) struct Prepared {
    op: ToolInvocation,
    folder: TransferFolder,
    name: String,
    original: Option<RemoteFileContent>,
    after: String,
}
impl Prepared {
    fn path(&self) -> &str {
        let ToolInvocation::FileChange { path, .. } = &self.op else {
            unreachable!()
        };
        path
    }
    fn before(&self) -> &str {
        self.original
            .as_ref()
            .and_then(|f| f.content.as_deref())
            .unwrap_or("")
    }
    fn unchanged(&self) -> bool {
        self.original.is_some() && self.before() == self.after
    }
    fn preview(&self, id: ToolCallId) -> FilePreview {
        preview(
            id,
            self.path(),
            self.before(),
            &self.after,
            self.original.is_none(),
        )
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

fn preview(id: ToolCallId, path: &str, before: &str, after: &str, new: bool) -> FilePreview {
    let diff = diff_lines(before, after);
    let mut lines = Vec::new();
    let mut partial = diff.too_large;
    let mut size = 0;
    // Never render fragments from a key block in isolation.
    let unsafe_body = [before, after]
        .into_iter()
        .any(|s| s.contains("PRIVATE KEY-----"));
    if unsafe_body {
        partial = true;
        lines.push("含私钥，未展示差异正文。".into());
    } else {
        for line in diff.hunks.iter().flat_map(|h| &h.lines) {
            let (prefix, number) = match line.kind {
                DiffKind::Add => ("+", line.new_no),
                DiffKind::Del => ("-", line.old_no),
                DiffKind::Context => continue,
            };
            size += line.text.len();
            if lines.len() >= 160 || size > 16000 {
                partial = true;
                break;
            }
            let safe = rust_ops_common::opskey::mask(&redact_str(line.text.trim_end_matches('\r')));
            let safe = safe.replace(
                |c: char| {
                    (c.is_control() && c != '\t')
                        || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                },
                "�",
            );
            lines.push(format!(
                "{prefix} {:>4}  {safe}",
                number.unwrap_or_default()
            ));
        }
    }
    if before != after && !partial && lines.is_empty() {
        lines.push("换行符或文件结尾发生变化".into());
    }
    let action = if new { "新建" } else { "编辑" };
    FilePreview {
        id,
        title: format!("{action} {}", redact_str(path)),
        lines,
        added: diff.additions,
        removed: diff.deletions,
        partial,
    }
}

impl ServerToolExecutor {
    async fn prepare_edit(
        &self,
        op: ToolInvocation,
        cancel: &CancellationToken,
    ) -> Result<Prepared> {
        let ToolInvocation::FileChange { path, old, text } = &op else {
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
            folder.path() == parent && folder.child_path(name)? == *path,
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
            Some(old) => replace_literal(before, old, text)?,
            None => text.clone(),
        };
        ensure!(
            after.len() as u64 <= rust_ops_ssh::MAX_EDIT_BYTES,
            "文件内容过长"
        );
        ensure!(
            !after
                .chars()
                .any(|c| matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')),
            "文件中有双向控制字符，无法安全预览"
        );
        Ok(Prepared {
            name: name.to_owned(),
            op,
            folder,
            original,
            after,
        })
    }

    pub(super) async fn edit_file(
        &self,
        id: ToolCallId,
        op: ToolInvocation,
        approval: Option<String>,
        remaining: Vec<(ToolCallId, ToolInvocation)>,
        cancel: &CancellationToken,
    ) -> Result<Option<String>> {
        let gate = self.gate.as_ref().context("仅限前台会话")?;
        let existing = self
            .reviewed_files
            .lock()
            .map_err(|_| anyhow!("审阅失效"))?
            .remove(&id);
        let current = match existing {
            Some(Some(edit)) => {
                ensure!(
                    edit.op == op && approval.is_some(),
                    "审阅目标已变化，请重新检查"
                );
                edit
            }
            Some(None) => return Ok(None),
            None => {
                let first = self.prepare_edit(op, cancel).await?;
                if first.unchanged() {
                    return Ok(Some("内容一致，未写入".into()));
                }
                if let Some(reason) = approval {
                    let mut previews = vec![first.preview(id)];
                    let mut pending = Vec::<(ToolCallId, Prepared)>::new();
                    if !previews[0].partial {
                        for (other, next) in remaining {
                            // Repeated paths are sequential patches, never siblings in a single review.
                            let ToolInvocation::FileChange { ref path, .. } = next else {
                                break;
                            };
                            if path == first.path()
                                || pending.iter().any(|(_, entry)| entry.path() == path)
                            {
                                break;
                            }
                            let Ok(edit) = self.prepare_edit(next, cancel).await else {
                                break;
                            };
                            if edit.unchanged() {
                                break;
                            }
                            let preview = edit.preview(other);
                            if preview.partial {
                                break;
                            }
                            previews.push(preview);
                            pending.push((other, edit));
                        }
                    }
                    let allowed = tokio::select! {
                        _=cancel.cancelled()=>return Ok(None),
                        ids=gate.files(id,previews,reason)=>ids
                    };
                    let mut cache = self
                        .reviewed_files
                        .lock()
                        .map_err(|_| anyhow!("审阅失效"))?;
                    for (key, item) in pending {
                        cache.insert(key, allowed.contains(&key).then_some(item));
                    }
                    if !allowed.contains(&id) {
                        return Ok(None);
                    }
                }
                first
            }
        };
        ensure!(!cancel.is_cancelled(), "已取消");
        let path = current.path().to_owned();
        let Prepared {
            folder,
            name,
            original,
            after,
            ..
        } = current;
        let result = if let Some(original) = original {
            match folder
                .save_edit(&name, &original.version, &after, || {
                    ensure!(!cancel.is_cancelled(), "已取消");
                    Ok(())
                })
                .await?
            {
                rust_ops_ssh::EditResult::Conflict(_) => {
                    anyhow::bail!("文件已变化，未覆盖，请重新读取并核对")
                }
                rust_ops_ssh::EditResult::Saved { file, backup } => {
                    gate.applied(folder, file, backup.clone(), original.version.sha256)
                        .await;
                    format!("已编辑并验证 {path}，备份 {backup}")
                }
            }
        } else {
            folder.create_text(&name, &after, cancel).await?;
            format!("已新建并回读验证 {path}")
        };
        Ok(Some(result))
    }
}

#[test]
fn literal_diff_rejects_ambiguity_and_redacts_secret_lines() {
    assert!(replace_literal("a\na", "a", "b").is_err());
    assert_eq!(replace_literal("一\n二", "二", "三\n").unwrap(), "一\n三\n");
    let diff = preview(ToolCallId::new(), "/opt/test", "old", "new", false);
    assert_eq!((diff.added, diff.removed, diff.lines.len()), (1, 1, 2));
    let diff = preview(
        ToolCallId::new(),
        "/test",
        "",
        "password=example-test-value",
        true,
    );
    assert!(!diff.lines.join("").contains("example-test-value"));
}
