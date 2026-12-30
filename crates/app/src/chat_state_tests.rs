use super::*;
use rust_ops_common::events::EventBus;

fn test_store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = Store::new(dir.path().join("rust-ops.db"));
    store.init().expect("init");
    (dir, store)
}

#[test]
fn load_creates_first_session_and_prompt_uses_visible_history() {
    let (_dir, store) = test_store();
    let workspace = store.default_workspace().expect("workspace");
    let mut chat = ChatState::load(&store, workspace.id);
    assert_eq!(chat.sessions.len(), 1);
    assert!(chat.current_session.is_some());

    chat.append_user_message(&store, "你好").expect("append");
    assert_eq!(chat.messages.len(), 1);
    assert_eq!(chat.current_title, "你好");
    let turns = chat.prompt_turns();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0].role, "system");
    assert_eq!(turns[1].content, "你好");
}

#[test]
fn opskey_redacts_before_storing_chat_and_deriving_titles() {
    let (_dir, store) = test_store();
    let workspace = store.default_workspace().unwrap();
    let mut chat = ChatState::load(&store, workspace.id);
    let record = chat
        .stage_user_message("检查服务，密码是opskey-fixture-91")
        .unwrap();
    assert!(!record.content.contains("opskey-fixture-91"));
    store
        .append_request(record.id, record.session_id, &record.content, None)
        .unwrap();
    let reloaded = ChatState::load(&store, workspace.id);
    assert!(reloaded.current_title.contains("检查服务"));
    assert!(!reloaded.current_title.contains("opskey-fixture-91"));
    assert_eq!(
        reloaded.prompt_turns().last().unwrap().content,
        "检查服务，密码是[REDACTED]"
    );
}

#[test]
fn chat_events_stream_and_finalize_message() {
    let (_dir, store) = test_store();
    let workspace = store.default_workspace().expect("workspace");
    let mut chat = ChatState::load(&store, workspace.id);
    chat.append_user_message(&store, "hello").expect("append");
    let (message_id, session_id) = chat.begin_assistant_message("m".to_owned()).expect("begin");
    chat.register_reply(TaskId::new(), session_id, message_id);

    let bus = EventBus::new();
    let delta = bus.publish(AppEvent::ChatDelta {
        session_id,
        message_id,
        delta: "world".to_owned(),
    });
    assert!(chat.apply_event(&delta, &store));
    assert_eq!(chat.messages.last().expect("msg").content, "world");

    // Duplicate delivery of the same sequence must not append twice.
    assert!(chat.apply_event(&delta, &store));
    assert_eq!(chat.messages.last().expect("msg").content, "world");

    store
        .append_message_with_id(message_id, session_id, "assistant", "world!", "m")
        .expect("persist");
    let completed = bus.publish(AppEvent::ChatCompleted {
        session_id,
        message_id,
        outcome: ChatOutcome::Completed {
            persisted: false,
            content: "world!".to_owned(),
            model: "m".to_owned(),
        },
    });
    assert!(chat.apply_event(&completed, &store));
    assert!(!chat.any_active());
    assert_eq!(chat.messages.last().expect("msg").content, "world!");
    assert!(!chat.messages.last().expect("msg").streaming);
}

#[test]
fn cancelled_reply_keeps_partial_text_without_persisting() {
    let (_dir, store) = test_store();
    let workspace = store.default_workspace().expect("workspace");
    let mut chat = ChatState::load(&store, workspace.id);
    let (message_id, session_id) = chat.begin_assistant_message("m".to_owned()).expect("begin");
    chat.register_reply(TaskId::new(), session_id, message_id);
    let bus = EventBus::new();
    let cancelled = bus.publish(AppEvent::ChatCompleted {
        session_id,
        message_id,
        outcome: ChatOutcome::Cancelled {
            partial: "半句".to_owned(),
        },
    });
    assert!(chat.apply_event(&cancelled, &store));
    let message = chat.messages.last().expect("msg");
    assert_eq!(message.content, "半句");
    assert!(message.cancelled);
    assert!(!message.streaming);
    assert!(store
        .list_messages(session_id)
        .expect("messages")
        .is_empty());
}

#[test]
fn failed_reply_shows_inline_error_and_is_excluded_from_prompt() {
    let (_dir, store) = test_store();
    let workspace = store.default_workspace().expect("workspace");
    let mut chat = ChatState::load(&store, workspace.id);
    chat.append_user_message(&store, "检查磁盘")
        .expect("append");
    let (message_id, session_id) = chat.begin_assistant_message("m".to_owned()).expect("begin");
    chat.register_reply(TaskId::new(), session_id, message_id);
    let bus = EventBus::new();
    let delta = bus.publish(AppEvent::ChatDelta {
        session_id,
        message_id,
        delta: "已核对磁盘。".into(),
    });
    assert!(chat.apply_event(&delta, &store));
    let failed = bus.publish(AppEvent::ChatCompleted {
        session_id,
        message_id,
        outcome: ChatOutcome::Failed {
            message: "连接超时".to_owned(),
        },
    });
    assert!(chat.apply_event(&failed, &store));
    let message = chat.messages.last().expect("msg");
    assert_eq!(message.error.as_deref(), Some("连接超时"));
    assert_eq!(message.content, "已核对磁盘。");
    assert!(!message.streaming);
    assert!(chat
        .prompt_turns()
        .iter()
        .all(|turn| turn.role != "assistant"));
}

#[test]
fn sessions_stream_independently_and_preserve_text_across_switches() {
    let (_dir, store) = test_store();
    let workspace = store.default_workspace().expect("workspace");
    let mut chat = ChatState::load(&store, workspace.id);
    let first_session = chat.current_session.expect("first session");
    let (first_message, _) = chat
        .begin_assistant_message("m1".to_owned())
        .expect("begin 1");
    let task_one = TaskId::new();
    chat.register_reply(task_one, first_session, first_message);

    let second_session = chat.new_session(&store).expect("second session");
    chat.append_user_message(&store, "第二条会话")
        .expect("append second");
    let (second_message, _) = chat
        .begin_assistant_message("m2".to_owned())
        .expect("begin 2");
    let task_two = TaskId::new();
    chat.register_reply(task_two, second_session, second_message);

    let bus = EventBus::new();
    let delta_one = bus.publish(AppEvent::ChatDelta {
        session_id: first_session,
        message_id: first_message,
        delta: "来自会话一".to_owned(),
    });
    let delta_two = bus.publish(AppEvent::ChatDelta {
        session_id: second_session,
        message_id: second_message,
        delta: "来自会话二".to_owned(),
    });
    chat.apply_event(&delta_one, &store);
    chat.apply_event(&delta_two, &store);

    // Current session only shows its own stream.
    assert_eq!(chat.messages.last().expect("second").content, "来自会话二");
    assert!(chat.current_active().is_some());
    assert_eq!(chat.current_active().expect("active").task_id, task_two);

    chat.select_session(&store, first_session);
    assert_eq!(chat.messages.last().expect("first").content, "来自会话一");
    assert_eq!(
        chat.active_for(first_session)
            .expect("first active")
            .task_id,
        task_one
    );
    assert!(chat.active_in_other_session());

    // Completing the non-current session must not corrupt the current view.
    let complete_two = bus.publish(AppEvent::ChatCompleted {
        session_id: second_session,
        message_id: second_message,
        outcome: ChatOutcome::Completed {
            persisted: false,
            content: "会话二完整回复".to_owned(),
            model: "m2".to_owned(),
        },
    });
    chat.apply_event(&complete_two, &store);
    assert!(!chat.active_for(second_session).is_some());
    assert_eq!(chat.messages.last().expect("first").content, "来自会话一");
}

#[test]
fn lost_completion_event_after_resync_does_not_spin_forever() {
    let (_dir, store) = test_store();
    let workspace = store.default_workspace().expect("workspace");
    let mut chat = ChatState::load(&store, workspace.id);
    let session_id = chat.current_session.expect("session");
    let (message_id, _) = chat.begin_assistant_message("m".to_owned()).expect("begin");
    let dead_task = TaskId::new();
    chat.register_reply(dead_task, session_id, message_id);
    let snapshot = TaskSnapshot {
        as_of_seq: 10,
        active: Vec::new(),
    };
    let retired = chat.missing_receipts(&snapshot);
    assert!(chat.reconcile_receipt(&retired[0], load_receipt(&store, &retired[0])));
    assert_eq!(retired.len(), 1);
    assert_eq!(
        (retired[0].session_id, retired[0].message_id),
        (session_id, message_id)
    );
    assert!(chat.missing_receipts(&snapshot).is_empty());
    assert!(!chat.any_active());
    let message = chat.messages.last().expect("message");
    assert!(!message.streaming);
    assert!(message
        .error
        .as_deref()
        .is_some_and(|text| text.contains("状态未知")));

    // If the reply was persisted before the event was lost, resync shows
    // the real persisted reply instead of an error.
    let session_b = chat.new_session(&store).expect("session b");
    let (message_b, _) = chat
        .begin_assistant_message("m".to_owned())
        .expect("begin b");
    let task_b = TaskId::new();
    chat.register_reply(task_b, session_b, message_b);
    store
        .append_message_with_id(message_b, session_b, "assistant", "真实回复", "m")
        .expect("persist");
    let snapshot = TaskSnapshot {
        as_of_seq: 20,
        active: Vec::new(),
    };
    let retired = chat.missing_receipts(&snapshot);
    assert!(chat.reconcile_receipt(&retired[0], load_receipt(&store, &retired[0])));
    assert_eq!(retired.len(), 1);
    assert_eq!(
        (retired[0].session_id, retired[0].message_id),
        (session_b, message_b)
    );
    assert!(!chat.any_active());
    assert_eq!(chat.messages.last().expect("message b").content, "真实回复");
    assert!(chat.messages.last().expect("message b").error.is_none());
}

#[test]
fn agent_steps_update_in_place_and_survive_reload() {
    use rust_ops_common::events::{AgentToolStatus, AgentToolStep};
    use rust_ops_common::ids::ToolCallId;

    let (_dir, store) = test_store();
    let workspace = store.default_workspace().expect("workspace");
    let mut chat = ChatState::load(&store, workspace.id);
    chat.append_user_message(&store, "检查服务")
        .expect("append");
    let (message_id, session_id) = chat.begin_assistant_message("m".to_owned()).expect("begin");
    chat.register_reply(TaskId::new(), session_id, message_id);
    let bus = EventBus::new();
    let step_id = ToolCallId::new();
    let running = bus.publish(AppEvent::AgentStep {
        session_id,
        message_id,
        step: AgentToolStep {
            context: None,
            content_offset: 0,
            elapsed_ms: None,
            step_id,
            tool: "run_command".to_owned(),
            summary: "ps aux".to_owned(),
            status: AgentToolStatus::Running,
            output: String::new(),
        },
    });
    chat.apply_event(&running, &store);
    let finished = bus.publish(AppEvent::AgentStep {
        session_id,
        message_id,
        step: AgentToolStep {
            context: None,
            content_offset: 0,
            elapsed_ms: None,
            step_id,
            tool: "run_command".to_owned(),
            summary: "ps aux".to_owned(),
            status: AgentToolStatus::Succeeded,
            output: "exit_code: 0".to_owned(),
        },
    });
    chat.apply_event(&finished, &store);
    // Duplicate delivery must be ignored.
    chat.apply_event(&finished, &store);
    let message = chat
        .messages
        .iter()
        .find(|item| item.id == message_id)
        .expect("message");
    assert_eq!(message.steps.len(), 1);
    assert_eq!(message.steps[0].status, AgentToolStatus::Succeeded);
    assert_eq!(message.steps[0].output, "exit_code: 0");
    let steps = message.steps.clone();

    let completed = bus.publish(AppEvent::ChatCompleted {
        session_id,
        message_id,
        outcome: ChatOutcome::Completed {
            persisted: false,
            content: "检查完成".to_owned(),
            model: "m".to_owned(),
        },
    });
    chat.apply_event(&completed, &store);
    store
        .append_message_with_id(message_id, session_id, "assistant", "检查完成", "m")
        .expect("persist");
    store
        .save_message_steps(message_id, session_id, &steps)
        .expect("persist steps");

    let reloaded = ChatState::load(&store, workspace.id);
    let message = reloaded
        .messages
        .iter()
        .find(|item| item.id == message_id)
        .expect("reloaded message");
    assert_eq!(message.content, "检查完成");
    assert_eq!(message.steps, steps);
}

#[test]
fn discarded_placeholder_is_removed() {
    let (_dir, store) = test_store();
    let workspace = store.default_workspace().expect("workspace");
    let mut chat = ChatState::load(&store, workspace.id);
    let (message_id, session_id) = chat.begin_assistant_message("m".to_owned()).expect("begin");
    chat.discard_reply(session_id, message_id);
    assert!(chat.messages.is_empty());
    assert!(!chat.any_active());
}

#[test]
fn persisted_replies_release_large_drafts_but_unsaved_receipts_survive_switches() {
    let (_dir, store) = test_store();
    let w = store.default_workspace().unwrap();
    let mut chat = ChatState::load(&store, w.id);
    let bus = EventBus::new();
    for persisted in [true, false] {
        let (id, session) = chat.begin_assistant_message("m".into()).unwrap();
        chat.register_reply(TaskId::new(), session, id);
        let body = "日志".repeat(4_096);
        if persisted {
            store
                .append_message_with_id(id, session, "assistant", &body, "m")
                .unwrap();
        }
        let event = bus.publish(AppEvent::ChatCompleted {
            session_id: session,
            message_id: id,
            outcome: ChatOutcome::Completed {
                content: body.clone(),
                model: "m".into(),
                persisted,
            },
        });
        chat.apply_event(&event, &store);
        assert_eq!(chat.ephemeral.contains_key(&(session, id)), !persisted);
        chat.select_session(&store, session);
        assert_eq!(
            chat.messages
                .iter()
                .filter(|m| m.id == id && m.content == body)
                .count(),
            1
        );
    }
}

#[test]
fn completion_during_history_load_and_late_recovery_cannot_replace_each_other() {
    let (_dir, store) = test_store();
    let w = store.default_workspace().unwrap();
    let mut chat = ChatState::load(&store, w.id);
    let (id, session) = chat.begin_assistant_message("m".into()).unwrap();
    chat.register_reply(TaskId::new(), session, id);
    let old = chat.active_for(session).unwrap().clone();
    chat.begin_select_session(session);
    store
        .append_message_with_id(id, session, "assistant", "最终答复", "m")
        .unwrap();
    assert!(store.reply_receipt(SessionId::new(), id).unwrap().is_none());
    let bus = EventBus::new();
    let event = bus.publish(AppEvent::ChatCompleted {
        session_id: session,
        message_id: id,
        outcome: ChatOutcome::Completed {
            content: "最终答复".into(),
            model: "m".into(),
            persisted: true,
        },
    });
    chat.apply_event(&event, &store);
    chat.apply_loaded_messages(session, Ok(vec![]));
    assert_eq!(chat.messages[0].content, "最终答复");
    assert!(chat.ephemeral.contains_key(&(session, id)));
    chat.select_session(&store, session);
    assert!(!chat.ephemeral.contains_key(&(session, id)));
    assert_eq!(chat.messages.len(), 1);
    let (next, _) = chat.begin_assistant_message("m".into()).unwrap();
    chat.register_reply(TaskId::new(), session, next);
    assert!(!chat.reconcile_receipt(&old, None));
    let stale = bus.publish(AppEvent::ChatCompleted {
        session_id: session,
        message_id: id,
        outcome: ChatOutcome::Failed {
            message: "late receipt".into(),
        },
    });
    assert!(chat.apply_event(&stale, &store));
    assert_eq!(chat.messages[0].content, "最终答复");
    assert_eq!(chat.messages[0].error, None);
    assert_eq!(chat.active_for(session).unwrap().message_id, next);
    assert_eq!(chat.messages.len(), 2);
}

#[test]
fn five_streams_remain_isolated_during_one_hundred_switches() {
    let (_dir, store) = test_store();
    let workspace = store.default_workspace().unwrap();
    let mut chat = ChatState::load(&store, workspace.id);
    let bus = EventBus::new();
    let mut live = Vec::new();
    for n in 0..5 {
        let session = chat.new_session(&store).unwrap();
        let (message, _) = chat.begin_assistant_message(format!("test-{n}")).unwrap();
        chat.register_reply(TaskId::new(), session, message);
        live.push((session, message, format!("会话{n} ")));
    }
    for n in 0..100 {
        let (id, msg, expected) = &live[n % live.len()];
        chat.begin_select_session(*id);
        for (session, message, token) in &live {
            let event = bus.publish(AppEvent::ChatDelta {
                session_id: *session,
                message_id: *message,
                delta: token.clone(),
            });
            chat.apply_event(&event, &store);
            chat.apply_event(&event, &store);
        }
        // A slow completion for the previous navigation arrives before this one.
        chat.apply_loaded_messages(live[(n + 4) % 5].0, Err("stale".into()));
        chat.apply_loaded_messages(*id, load_session_messages(&store, *id));
        assert!(chat.load_error.is_none());
        assert_eq!(chat.messages.len(), 1);
        assert_eq!(chat.messages[0].id, *msg);
        assert_eq!(chat.messages[0].content, expected.repeat(n + 1));
        assert_eq!(chat.current_active().unwrap().message_id, *msg);
    }
}

#[test]
fn preferred_session_load_uses_only_the_requested_workspace() {
    let (_dir, store) = test_store();
    let w = store.default_workspace().unwrap();
    let session = store.create_session(w.id, Some("first")).unwrap();
    store.create_session(w.id, Some("next")).unwrap();
    let chat = ChatState::load_preferred(&store, w.id, Some(session.id));
    assert_eq!(chat.current_session, Some(session.id));
    let foreign = SessionId::new();
    let chat = ChatState::load_preferred(&store, w.id, Some(foreign));
    assert_ne!(chat.current_session, Some(foreign));
}
