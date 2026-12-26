//! Interrupted replies retain operational evidence, never unfinished model prose.
use rust_ops_common::{
    events::AgentToolStep,
    ids::{MessageId, SessionId},
    redact::redact_str,
};
use rust_ops_storage::Store;

pub(crate) fn save(
    store: &Store,
    session: SessionId,
    id: MessageId,
    model: &str,
    steps: &[AgentToolStep],
    error: Option<&str>,
) {
    if !steps
        .iter()
        .any(|s| !matches!(s.tool.as_str(), "ask_user" | "update_plan"))
    {
        return;
    }
    let role = if error.is_some() {
        "work_failed"
    } else {
        "work_stopped"
    };
    if let Err(e) = store
        .append_message_with_id(id, session, role, &redact_str(error.unwrap_or("")), model)
        .and_then(|_| store.save_message_steps(id, session, steps))
    {
        log::warn!("未能保存操作记录 {}", redact_str(&e.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat_state::ChatState;
    use rust_ops_common::{events::AgentToolStatus, ids::ToolCallId};

    #[test]
    fn interrupted_operations_reopen_without_becoming_assistant_turns() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("test.db"));
        store.init().unwrap();
        let w = store.default_workspace().unwrap();
        let s = store.create_session(w.id, None).unwrap();
        store.append_message(s.id, "user", "检查磁盘", "").unwrap();
        let step = AgentToolStep {
            step_id: ToolCallId::new(),
            tool: "run_command".into(),
            summary: "检查".into(),
            output: "".into(),
            status: AgentToolStatus::Running,
            content_offset: 0,
            elapsed_ms: None,
        };
        for err in [None, Some("连接中断")] {
            save(
                &store,
                s.id,
                MessageId::new(),
                "demo",
                std::slice::from_ref(&step),
                err,
            );
        }
        let chat = ChatState::load(&store, w.id);
        assert_eq!(chat.messages.len(), 3);
        assert!(chat
            .messages
            .iter()
            .any(|m| m.cancelled && m.steps == [step.clone()]));
        assert!(chat
            .messages
            .iter()
            .any(|m| m.error.as_deref() == Some("连接中断") && m.content.is_empty()));
        assert_eq!(chat.prompt_turns().len(), 2);
        assert_eq!(ChatState::prompt_turns_for(&store, s.id).len(), 2);
    }
}
