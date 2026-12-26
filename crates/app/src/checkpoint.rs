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
            context: None,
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

    #[test]
    fn requests_keep_the_sent_mode_and_a_missing_reply_does_not_replay() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("test.db"));
        store.init().unwrap();
        let w = store.default_workspace().unwrap();
        let s = store.create_session(w.id, None).unwrap();
        store
            .append_message(s.id, "user", "unanswered", "")
            .unwrap();
        let id = MessageId::new();
        store
            .append_request(id, s.id, "new question", Some("full"))
            .unwrap();
        save(
            &store,
            s.id,
            MessageId::new(),
            "demo",
            &[],
            Some("test error"),
        );
        save(&store, s.id, MessageId::new(), "demo", &[], None);
        let chat = ChatState::load(&store, w.id);
        assert_eq!(chat.messages.len(), 4);
        assert_eq!(chat.messages[0].sent_access, None);
        assert_eq!(
            chat.messages[1].sent_access,
            Some(rust_ops_agent::PermissionMode::Full)
        );
        assert_eq!(chat.messages[2].error.as_deref(), Some("test error"));
        assert!(chat.messages[3].cancelled);
        for turns in [
            chat.prompt_turns(),
            ChatState::prompt_turns_for(&store, s.id),
        ] {
            assert_eq!(turns.len(), 2);
            assert_eq!(turns[1].content, "new question");
        }
        let other = store.create_session(w.id, None).unwrap();
        assert!(store.request_labels(other.id).unwrap().is_empty());
    }
}
