//! A local-only preview. No SSH session, submission, model or persistent history.
use super::*;
use rust_ops_agent::{rules::Origin, Decision, PermissionMode as Mode, ToolInvocation};
use rust_ops_ui::theme::Language;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Verdict {
    Allow,
    Ask,
    Deny,
    Investigate,
}
pub(crate) struct Trial {
    key: [u8; 32],
    rows: [(Verdict, Origin, Option<usize>); 3],
    explanation: Option<String>,
}
fn key(command: &str, policy: &Policy) -> [u8; 32] {
    Sha256::new()
        .chain_update(command.as_bytes())
        .chain_update([0])
        .chain_update(serde_json::to_vec(policy).unwrap_or_default())
        .finalize()
        .into()
}
impl Trial {
    fn check(command: String, policy: Policy) -> Self {
        let key = key(&command, &policy);
        let op = ToolInvocation::RunCommand {
            command,
            timeout_seconds: 30,
        };
        let mut explanation = None;
        let rows = [Mode::ReadOnly, Mode::Ask, Mode::Full].map(|mode| {
            let evaluation = policy.report(mode, &op);
            if mode == Mode::Full && matches!(evaluation.source, Origin::Severe | Origin::Uncertain)
            {
                explanation = Some(
                    rust_ops_common::opskey::mask(&rust_ops_common::redact::redact_str(
                        &evaluation.risk.reason,
                    ))
                    .chars()
                    .take(180)
                    .collect(),
                );
            }
            let verdict = if evaluation.needs_evidence(mode) {
                Verdict::Investigate
            } else {
                match evaluation.decision {
                    Decision::Allow => Verdict::Allow,
                    Decision::Deny(_) => Verdict::Deny,
                    Decision::Confirm(_) => Verdict::Ask,
                }
            };
            (verdict, evaluation.source, evaluation.rule_index)
        });
        Self {
            key,
            rows,
            explanation,
        }
    }
}
fn source(l: Language, origin: Origin) -> &'static str {
    match origin {
        Origin::Invalid => l.pick("含不可见控制字符", "Hidden control characters"),
        Origin::Read => l.pick("只读查询", "Read operation"),
        Origin::Mode => l.pick("按当前权限判断", "Access level"),
        Origin::Severe => l.pick("高影响操作", "High-impact operation"),
        Origin::Uncertain => l.pick(
            "影响未明，先核实目标和参数",
            "Check target and arguments first",
        ),
        Origin::External => l.pick("外部工具", "External tool"),
        Origin::Denied => l.pick("命中禁止执行规则", "Deny rule"),
        Origin::Ask => l.pick("命中始终询问规则", "Always ask rule"),
        Origin::Review => l.pick("要求写入前审阅", "Review before writes"),
        Origin::Protected => l.pick("涉及保护路径", "Protected path"),
        Origin::Allowed => l.pick("普通操作允许规则", "Allowed routine action"),
    }
}

/// Merged restrictions have the server entries first. Report the position as
/// it appears in the original settings field, never echo the rule or input.
fn rule_label(l: Language, origin: Origin, index: Option<usize>, local: Option<&Policy>) -> String {
    let label = source(l, origin);
    let Some(index) = index else {
        return label.to_owned();
    };
    let local_count = local.map_or(0, |p| match origin {
        Origin::Denied => p.deny.len(),
        Origin::Ask => p.ask.len(),
        Origin::Allowed => p.allow.len(),
        Origin::Protected => p.paths.len(),
        _ => 0,
    });
    let (scope, position) = if index < local_count {
        (l.pick("服务器", "Server"), index + 1)
    } else {
        (l.pick("全局", "Global"), index - local_count + 1)
    };
    format!("{label} · {scope} #{position}")
}

fn preview_request(text: &str) -> Option<&str> {
    let rest = text.trim().strip_prefix("/policy")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

impl DesktopApp {
    /// Reserved local command. Consume this before both normal dispatch and
    /// in-flight supplements, so the sample can never turn into a remote job.
    pub(crate) fn open_policy_trial(&mut self, cx: &mut Context<Self>) -> bool {
        let raw = self.composer.read(cx).text();
        let Some(sample) = preview_request(&raw) else {
            return false;
        };
        if self.has_files()
            || !self.composer.read(cx).materials().is_empty()
            || self.cluster().is_some()
        {
            self.notify_error(self.lang().pick(
                "请在单台服务器或本地对话中单独试判命令，不附带文件。",
                "Preview a command alone in a single-server or local chat.",
            ));
            return true;
        }
        if sample.len() > 8192
            || sample.contains(['\r', '\n'])
            || rust_ops_common::redact::redact_str(sample) != sample
            || rust_ops_common::opskey::mask(sample) != sample
        {
            self.notify_error(self.lang().pick(
                "请使用不含凭据的单行命令，最多 8 KiB。",
                "Use one line without credentials, up to 8 KiB.",
            ));
            return true;
        }
        self.workspace.work.scope = self.work_id();
        self.open_settings(SettingsTab::Rules, cx);
        self.composer.update(cx, |c, cx| c.reset_text(cx));
        if !sample.is_empty() {
            self.workspace.work.fields[13].update(cx, |f, cx| f.prefill(sample.to_owned(), cx));
            self.start_policy_trial(cx);
        }
        true
    }
    fn start_policy_trial(&mut self, cx: &mut Context<Self>) {
        let text = self.workspace.work.fields[13]
            .read(cx)
            .text()
            .trim()
            .to_owned();
        if text.is_empty() || text.len() > 8192 || text.contains(['\n', '\r']) {
            self.notify_error(self.lang().pick(
                "请输入不超过 8 KiB 的单行命令。",
                "Enter one line up to 8 KiB.",
            ));
            return;
        }
        let Some(policy) = self.trial_policy() else {
            self.notify_error(
                self.lang()
                    .pick("请重新选择当前服务器。", "Reselect the current server."),
            );
            return;
        };
        let task = cx.background_spawn(async move { Trial::check(text, policy) });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |app, cx| {
                let field = app.workspace.work.fields[13].read(cx);
                if app
                    .trial_policy()
                    .is_some_and(|p| key(field.text().trim(), &p) == result.key)
                {
                    app.workspace.work.trial = Some(result);
                    cx.notify()
                }
            });
        })
        .detach();
    }
    fn trial_policy(&self) -> Option<Policy> {
        let scope = self.workspace.work.scope.as_deref();
        if scope.is_some() && self.work_id().as_deref() != scope {
            return None;
        }
        Some(self.config.ui.work.rules_for_identity(scope))
    }
    pub(super) fn policy_trial(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let input = self.workspace.work.fields[13].clone();
        let mut panel = div().flex().flex_col().gap(px(8.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(34.))
                        .flex()
                        .items_center()
                        .px(px(10.))
                        .rounded_md()
                        .bg(p.app)
                        .border_1()
                        .border_color(p.line)
                        .child(input.clone()),
                )
                .child(
                    button(&p, ButtonKind::Secondary)
                        .id("trial-command")
                        .child(l.pick("试判", "Preview"))
                        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.start_policy_trial(cx))),
                ),
        );
        if let Some(trial) = &self.workspace.work.trial {
            let current = input.read(cx).text().trim().to_owned();
            if self
                .trial_policy()
                .is_some_and(|p| key(&current, &p) == trial.key)
            {
                let names = [
                    l.pick("只读", "Read only"),
                    l.pick("按需确认", "Ask"),
                    l.pick("完全访问", "Full access"),
                ];
                let local = self
                    .workspace
                    .work
                    .scope
                    .as_ref()
                    .and_then(|key| self.config.ui.work.by_server.get(key))
                    .map(|v| &v.policy);
                for (mode, (v, origin, index)) in names.into_iter().zip(trial.rows) {
                    let (label, color) = match v {
                        Verdict::Allow => (l.pick("直接执行", "Allow"), p.success),
                        Verdict::Ask => (l.pick("需确认", "Confirm"), p.warning),
                        Verdict::Deny => (l.pick("禁止执行", "Blocked"), p.danger),
                        Verdict::Investigate => (l.pick("先核实", "Verify"), p.warning),
                    };
                    panel = panel.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(div().w(px(95.)).child(mode))
                            .child(div().w(px(75.)).text_color(color).child(label))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(p.text(12.))
                                    .text_color(p.fg_muted)
                                    .child(rule_label(l, origin, index, local)),
                            ),
                    );
                }
                if let Some(reason) = trial
                    .explanation
                    .as_ref()
                    .filter(|_| matches!(l, Language::Zh))
                {
                    panel = panel.child(
                        div()
                            .text_size(p.text(12.))
                            .text_color(p.fg_muted)
                            .child(reason.clone()),
                    );
                }
            }
        }
        crate::gpui_settings::setting_block(
            &p,
            l.pick("命令试判", "Command preview"),
            l.pick(
                "按已保存规则在本机判断，不连接服务器或执行命令。请勿粘贴凭据。",
                "Uses saved rules locally. No commands run and no server is contacted. Omit credentials.",
            ),
            panel,
        )
    }
}

#[test]
fn preview_points_back_to_the_saved_rule_without_echoing_its_text() {
    let local = Policy {
        deny: vec!["git push".into()],
        ..Default::default()
    };
    let mut policy = local.clone();
    policy.deny.extend(["touch".into(), "docker rm".into()]);
    for (cmd, expected) in [
        ("git -C /repo push", "服务器 #1"),
        ("docker rm test", "全局 #2"),
    ] {
        let t = Trial::check(cmd.into(), policy.clone());
        for (verdict, origin, index) in t.rows {
            assert_eq!(verdict, Verdict::Deny);
            let label = rule_label(Language::Zh, origin, index, Some(&local));
            assert!(label.ends_with(expected), "{label}");
            assert!(!label.contains(cmd));
        }
    }
}

#[test]
fn preview_uses_live_policy_without_dispatch() {
    assert_eq!(preview_request(" /policy git status "), Some("git status"));
    assert_eq!(preview_request("/policy"), Some(""));
    assert!(preview_request("/policy-file foo").is_none());
    assert!(preview_request("explain /policy").is_none());
    use Verdict::*;
    for (cmd, result) in [
        ("git status", [Allow, Allow, Allow]),
        ("docker restart web", [Deny, Ask, Allow]),
        ("systemctl stop web", [Deny, Ask, Ask]),
        ("newvendor status", [Deny, Investigate, Investigate]),
    ] {
        assert_eq!(
            Trial::check(cmd.into(), Policy::default())
                .rows
                .map(|x| x.0),
            result
        );
    }
    assert_eq!(
        Trial::check(
            "git status".into(),
            Policy {
                deny: vec!["git".into()],
                ..Default::default()
            }
        )
        .rows
        .map(|x| x.0),
        [Deny; 3]
    );
}
