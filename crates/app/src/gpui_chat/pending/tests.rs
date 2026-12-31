use super::*;
fn queued(after: MessageId, text: &str) -> Pending {
    let scope = Scope {
        targets: vec![],
        cluster: None,
        server: None,
        database: None,
        database_access: None,
        single: false,
        history: None,
        model: Some((ProviderId::new(), "model".into(), "url".into(), 1)),
        mode: PermissionMode::ReadOnly,
    };
    Pending::new(after, scope, text.to_string().into(), None)
}
#[test]
fn long_text_queues_intact_without_steering_or_uploading() {
    let text = format!("  {}\n尾部  ", "中文".repeat(1200));
    let mut item = queued(MessageId::new(), &text);
    let mailbox = Mailbox::default();
    item.offer(&mailbox);
    assert!(item.message_file && item.files.is_none());
    assert!(item.offered.is_none() && mailbox.receive().is_empty());
    assert_eq!(item.draft.text(), text);
    item.set_draft("短消息".to_owned().into());
    assert!(item.can_append());
    item.set_draft(text.into());
    assert!(!item.can_append());
}

#[test]
fn queued_text_cannot_inherit_a_new_database_grant() {
    use crate::data_tools::db_chat::Access;
    let id = Uuid::new_v4();
    let mut original = queued(MessageId::new(), "inspect").scope;
    original.database = Some(id);
    original.database_access = Some(Access::Off);
    let mut granted = original.clone();
    let profile = |db| {
        serde_json::from_value(serde_json::json!({
            "id": id, "engine":"MySQL", "host":"db.invalid", "port":3306, "database":db,
            "user":"sample", "path":null, "protected":false
        }))
        .unwrap()
    };
    granted.database_access = Some(Access::On(profile("a")));
    assert!(original != granted);
    let mut changed = granted.clone();
    changed.database_access = Some(Access::On(profile("b")));
    assert!(changed != granted);
    assert!(granted.clone() == granted);
}

#[test]
fn cancel_distinguishes_withdrawal_from_a_runner_that_already_received_it() {
    let b = Mailbox::default();
    let mut first = queued(MessageId::new(), "one");
    let mut second = queued(MessageId::new(), "two");
    first.offer(&b);
    second.offer(&b);
    assert!(second.cancel());
    assert_eq!(b.receive(), ["one"]);
    assert!(!first.cancel());
    assert!(b.receive().is_empty());
}

#[test]
fn missing_receipt_retires_only_this_turn_and_late_success_cannot_replay() {
    let a = MessageId::new();
    let b = MessageId::new();
    let inbox = Mailbox::default();
    let mut q = VecDeque::from([
        queued(a, "received"),
        queued(a, "missed"),
        queued(b, "other"),
    ]);
    q[0].offer(&inbox);
    assert_eq!(inbox.receive(), ["received"]);
    q[1].offer(&inbox);
    release(&mut q, a, Some(Pause::MissingReceipt));
    release(&mut q, a, None);
    assert_eq!(q.len(), 2);
    assert!(q[0].needs_review());
    assert!(q[0].state == State::Paused(Pause::MissingReceipt));
    assert!(!q[0].requeue_supplement());
    assert!(q[1].state == State::Waiting);
    assert!(inbox.receive().is_empty());
}

#[test]
fn stop_wins_over_a_late_success_and_preserves_unread_text() {
    let a = MessageId::new();
    let b = MessageId::new();
    let inbox = Mailbox::default();
    let mut q = VecDeque::from([queued(a, "first"), queued(a, "second"), queued(b, "other")]);
    q[1].offer(&inbox);
    release(&mut q, a, Some(Pause::StopRequested));
    release(&mut q, a, None);
    assert!(inbox.receive().is_empty());
    assert_eq!(q[1].draft.text(), "second");
    assert!(q[0].needs_review() && q[1].needs_review());
    assert!(q[0].state == State::Paused(Pause::Interrupted));
    assert!(q[1].state == State::Paused(Pause::Interrupted));
    assert!(q[2].state == State::Waiting);
}
#[test]
fn cancel_all_also_invalidates_deferred_sends() {
    let a = MessageId::new();
    let mut q = VecDeque::from([queued(a, "first"), queued(a, "second"), queued(a, "third")]);
    q[0].state = State::Scheduled;
    q[1].state = State::Ready;
    q[2].state = State::Expired;
    pause_dispatch(&mut q);
    assert!(q.iter().all(Pending::needs_review));
    assert!(q[2].state == State::Expired);
}

#[test]
fn preview_does_not_change_the_queued_content() {
    let text = format!("  给我\n{}", "消息".repeat(1024));
    let item = queued(MessageId::new(), &text);
    assert!(item.preview.starts_with("给我 消息"));
    assert!(item.preview.ends_with('…'));
    assert_eq!(item.preview.chars().count(), 121);
    assert_eq!(item.draft.text(), text);
}

#[test]
fn ordered_queue_rebinds_only_to_the_next_owned_turn() {
    let a = MessageId::new();
    let b = MessageId::new();
    let mut q = VecDeque::from([queued(a, "one"), queued(a, "two")]);
    release(&mut q, b, None);
    assert!(q.iter().all(|p| p.state == State::Waiting));
    release(&mut q, a, None);
    assert_eq!(q.pop_front().unwrap().draft.text(), "one");
    advance(&mut q, a, b);
    release(&mut q, a, None);
    assert!(q[0].state == State::Waiting);
    release(&mut q, b, Some(Pause::Interrupted));
    release(&mut q, b, None);
    assert!(q[0].state == State::Paused(Pause::Interrupted));
    assert_eq!(q[0].draft.text(), "two");
}
#[test]
fn clean_finish_queues_only_the_unconsumed_supplement() {
    let a = MessageId::new();
    let b = Mailbox::default();
    let mut q = VecDeque::from([queued(a, "accepted"), queued(a, "missed")]);
    q[0].offer(&b);
    assert_eq!(b.receive(), ["accepted"]);
    q[1].offer(&b);
    release(&mut q, a, None);
    assert_eq!(q.len(), 1);
    assert!(q[0].state == State::Ready);
    assert_eq!(q[0].draft.text(), "missed");
    assert!(b.receive().is_empty());
}
#[test]
fn interrupted_run_keeps_unconsumed_supplement_paused() {
    let b = Mailbox::default();
    let after = MessageId::new();
    let mut q = VecDeque::from([queued(after, "stop")]);
    q[0].offer(&b);
    release(&mut q, after, Some(Pause::Interrupted));
    assert!(q[0].state == State::Paused(Pause::Interrupted));
    assert!(b.receive().is_empty());
}
#[test]
fn expired_supplement_waits_for_explicit_send() {
    let b = Mailbox::default();
    let mut p = queued(MessageId::new(), "clarification");
    p.offer(&b);
    assert!(!p.requeue_supplement());
    p.offered.as_mut().unwrap().1 -= Duration::from_secs(61);
    assert!(p.settle(false));
    assert!(b.receive().is_empty());
    let after = p.after;
    let mut q = VecDeque::from([p]);
    release(&mut q, after, None);
    assert!(q[0].state == State::Expired);
    assert!(q[0].requeue_supplement());
}
#[test]
fn change_of_target_or_authority_invalidates_scope() {
    let p = queued(MessageId::new(), "test");
    let mut scope = p.scope.clone();
    scope.mode = PermissionMode::Full;
    assert!(scope != p.scope);
    scope = p.scope.clone();
    scope.server = Some((ServerId::new(), "other".into(), 22, "ops".into()));
    assert!(scope != p.scope);
}

#[test]
fn queued_plan_cannot_become_a_supplement_to_a_running_turn() {
    let mailbox = Mailbox::default();
    let mut planned = queued(MessageId::new(), "先规划再发布");
    planned.offer(&mailbox);
    assert!(planned.offered.is_none());
    assert!(mailbox.receive().is_empty());
    let mut ordinary = queued(planned.after, "只看今天的日志");
    ordinary.offer(&mailbox);
    assert_eq!(mailbox.receive(), vec!["只看今天的日志"]);
}

#[test]
fn ordinary_text_appends_by_default_and_queue_is_an_opt_out() {
    assert!(should_append(false, false, false, false));
    assert!(!should_append(true, false, false, false));
    assert!(should_append(true, true, false, false));
    assert!(!should_append(false, true, true, false));
    assert!(!should_append(false, true, false, true));
}

#[test]
fn a_response_alone_does_not_release_the_next_queued_request() {
    let mut step = AgentToolStep {
        context: None,
        step_id: rust_ops_common::ids::ToolCallId::new(),
        content_offset: 0,
        elapsed_ms: None,
        status: AgentToolStatus::Succeeded,
        tool: "run_command".into(),
        summary: "run".into(),
        output: String::new(),
    };
    assert!(!pauses_queue(&[]));
    assert!(!pauses_queue(std::slice::from_ref(&step)));
    for state in [
        AgentToolStatus::Failed,
        AgentToolStatus::Blocked,
        AgentToolStatus::Unapproved,
        AgentToolStatus::Running,
    ] {
        step.status = state;
        assert!(pauses_queue(std::slice::from_ref(&step)));
    }
    step.tool = rust_ops_agent::plan::NAME.into();
    step.status = AgentToolStatus::Succeeded;
    step.output = r#"{"phases":[{"title":"Review","status":"pending"}]}"#.into();
    assert!(pauses_queue(&[step]));
}

#[test]
fn unrecorded_request_keeps_the_draft_and_is_never_replayed() {
    let id = MessageId::new();
    let original = queued(id, "  第一行\n第二行  ");
    let item = Pending::unsaved(id, original.scope, original.draft, Some(Default::default()));
    let mut q = VecDeque::from([item, queued(id, "later")]);
    release(&mut q, id, Some(Pause::Failed));
    release(&mut q, id, None);
    assert_eq!(q[0].draft.text(), "  第一行\n第二行  ");
    assert!(q[0].files.is_some() && q[0].needs_review());
    assert!(q[1].needs_review());
    q[0].files = None;
    assert!(!q[0].can_append() && !q[0].requeue_supplement());
}

impl DesktopApp {
    pub(crate) fn check_failed_write(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let session = self.chat.current_session.unwrap();
        anyhow::ensure!(self.chat.current_active().is_none());
        anyhow::ensure!(self.chat.messages.is_empty() && self.render_messages.borrow().is_empty());
        let item = &self.workspace.pending[&session][0];
        anyhow::ensure!(item.state == State::Paused(Pause::NotSaved));
        let id = item.id;
        anyhow::ensure!(self.composer.read(cx).text() == "next draft");
        self.queue_action(session, id, Action::Restore, w, cx);
        anyhow::ensure!(self.composer.read(cx).text() == "next draft");
        self.composer.update(cx, |i, cx| i.clear(w, cx));
        self.workspace.has_draft = false;
        self.queue_action(session, id, Action::Restore, w, cx);
        anyhow::ensure!(self.composer.read(cx).text() == "first draft");
        anyhow::ensure!(self.workspace.attachments.contains_key(&session));
        anyhow::ensure!(self.workspace.pending[&session].is_empty());
        Ok(())
    }
}

#[test]
fn new_inventory_questions_queue_without_changing_explicit_steering() {
    for query in [
        "查看我的k8s服务",
        "查看nginx服务",
        "帮我查看所有Docker服务",
        "Show nginx status",
        "然后再看看 Redis 服务",
    ] {
        assert!(queue_selected(None, query), "{query}");
        assert!(!queue_selected(Some(false), query));
        assert!(!should_append(
            queue_selected(None, query),
            false,
            false,
            false
        ));
        assert!(should_append(
            queue_selected(None, query),
            true,
            false,
            false
        ));
    }
    for update in [
        "只看运行中的容器",
        "改为查看nginx服务",
        "不要查看服务",
        "更新到网站",
        "查看服务器内存",
        "",
    ] {
        assert!(!queue_selected(None, update), "{update}");
        assert!(queue_selected(Some(true), update));
    }
}
