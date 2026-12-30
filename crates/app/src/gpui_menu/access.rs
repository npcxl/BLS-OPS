//! Explanations for the composer picker. Decisions stay in the existing
//! permission and database handlers.
use rust_ops_agent::PermissionMode;
use rust_ops_ui::theme::Language;

pub(super) fn server_description(l: Language, mode: PermissionMode, review: bool) -> &'static str {
    match mode {
        PermissionMode::ReadOnly => l.pick(
            "可查看文件、日志和服务状态。不能修改配置、部署或重启服务。",
            "Inspect files, logs and service status. Changes, deployments and restarts are blocked.",
        ),
        PermissionMode::Ask => l.pick(
            "查看和诊断可直接执行。写入文件、部署或重启服务前，默认先征得你的同意。",
            "Inspections run directly. By default, file edits, deployments and restarts need your approval.",
        ),
        PermissionMode::Full if review => l.pick(
            "已开启强制审阅，计划和写入仍需你确认。关机、清空磁盘等高危操作也会询问。",
            "Review is enabled. Plans, writes and high-risk actions such as shutdown or disk erasure still need approval.",
        ),
        PermissionMode::Full => l.pick(
            "日常写入、部署和重启可直接执行。关机、清空磁盘等高危操作仍需确认。影响不明时会先核实。",
            "Routine edits, deployments and restarts run directly. Shutdown and disk erasure need approval. Unclear risks require review.",
        ),
    }
}

pub(super) fn database_description(l: Language, enabled: bool) -> &'static str {
    if enabled {
        l.pick(
            "本对话可查看表结构、键类型和统计信息。不能读取业务数据行或键值，也不能写入。",
            "Inspect schema, key types and statistics in this chat. Row data, key values and writes are off limits.",
        )
    } else {
        l.pick(
            "仅根据对话内容回答，不连接或查询已绑定的数据库。",
            "Answer from the conversation without connecting to or querying the linked database.",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mandatory_review_only_changes_full_access_explanation() {
        for language in [Language::Zh, Language::En] {
            for mode in [
                PermissionMode::ReadOnly,
                PermissionMode::Ask,
                PermissionMode::Full,
            ] {
                let regular = server_description(language, mode, false);
                let review = server_description(language, mode, true);
                assert_eq!(regular != review, mode == PermissionMode::Full);
            }
            assert_ne!(
                database_description(language, true),
                database_description(language, false)
            );
        }
    }
}
