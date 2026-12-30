//! Controls are bound to a verified observation and its original SSH transport.
use super::*;
use crate::workflow::PanelPolicy;
use rust_ops_agent::{rules::Policy, Decision, PermissionMode, ToolInvocation};
use rust_ops_common::redact::redact_str;
use rust_ops_ssh::{LogConnection, LogSource};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Start,
    Restart,
    Stop,
    Reload,
}
impl Action {
    fn verb(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Restart => "restart",
            Self::Stop => "stop",
            Self::Reload => "reload",
        }
    }
    fn label(self, l: Language) -> &'static str {
        match self {
            Self::Start => l.pick("启动", "Start"),
            Self::Restart => l.pick("重启", "Restart"),
            Self::Stop => l.pick("停止", "Stop"),
            Self::Reload => l.pick("重载", "Reload"),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    status: String,
    reload: bool,
    health: String,
}
impl State {
    fn actions(&self) -> Vec<Action> {
        match self.status.as_str() {
            "running" | "active" => {
                let mut options = vec![Action::Restart, Action::Stop];
                if self.reload {
                    options.push(Action::Reload);
                }
                options
            }
            "inactive" | "failed" | "created" | "exited" => vec![Action::Start],
            _ => vec![],
        }
    }
    fn verified(&self, action: Action) -> bool {
        if action == Action::Stop {
            matches!(self.status.as_str(), "inactive" | "exited")
        } else {
            matches!(self.status.as_str(), "running" | "active")
                && matches!(self.health.as_str(), "" | "healthy")
        }
    }
    fn summary(&self) -> String {
        if self.health.is_empty() {
            self.status.clone()
        } else {
            format!("{} · {}", self.status, self.health)
        }
    }
}
fn probe_command(key: &Identity) -> Option<String> {
    let (_, kind, id, name) = key;
    match kind.as_str(){
        "Docker" if id.len()==64 && id.bytes().all(|b|b.is_ascii_hexdigit()) => Some(format!("docker container inspect --format '{{{{.Id}}}}|{{{{.Name}}}}|{{{{.State.Status}}}}|{{{{if .State.Health}}}}{{{{.State.Health.Status}}}}{{{{end}}}}' {id}")),
        "systemd" if name==id && files::valid_unit(id) => Some(format!("systemctl show --no-pager -p Id -p LoadState -p ActiveState -p CanReload -- '{id}'")),
        _=>None,
    }
}
fn parse(key: &Identity, output: &str) -> Option<State> {
    probe_command(key)?;
    if key.1 == "Docker" {
        let fields: Vec<_> = output.trim().split('|').collect();
        if fields.len() != 4 || fields[0] != key.2 || fields[1].strip_prefix('/')? != key.3 {
            return None;
        }
        Some(State {
            status: fields[2].into(),
            reload: false,
            health: fields[3].into(),
        })
    } else {
        let field = |k: &str| output.lines().find_map(|s| s.strip_prefix(k));
        if field("Id=")? != key.2 || field("LoadState=")? != "loaded" {
            return None;
        }
        Some(State {
            status: field("ActiveState=")?.into(),
            reload: field("CanReload=") == Some("yes"),
            health: String::new(),
        })
    }
}
fn command(key: &Identity, state: &State, action: Action) -> Option<String> {
    probe_command(key)?;
    if !state.actions().contains(&action) {
        return None;
    }
    let verb = action.verb();
    Some(if key.1 == "Docker" {
        format!("docker {verb} {}", key.2)
    } else {
        format!("systemctl {verb} -- '{}'", key.2)
    })
}
fn decision(rules: &Policy, access: PermissionMode, cmd: &str) -> Decision {
    rules.evaluate(
        access,
        &ToolInvocation::RunCommand {
            command: cmd.into(),
            timeout_seconds: 45,
        },
    )
}
fn combine(left: Decision, right: Decision) -> Decision {
    match (left, right) {
        (Decision::Deny(reason), _) | (_, Decision::Deny(reason)) => Decision::Deny(reason),
        (Decision::Confirm(reason), _) | (_, Decision::Confirm(reason)) => {
            Decision::Confirm(reason)
        }
        _ => Decision::Allow,
    }
}
fn probe_policy(rules: &Policy, key: &Identity) -> Decision {
    probe_command(key).map_or(Decision::Allow, |cmd| rules.inspection(&cmd))
}
pub(super) fn discovery_policy(rules: &Policy, key: &Identity) -> Decision {
    let files = files::command(key).map_or(Decision::Allow, |cmd| rules.inspection(&cmd));
    combine(files, probe_policy(rules, key))
}
fn control_policy(policy: &PanelPolicy, key: &Identity, cmd: &str) -> Decision {
    combine(
        decision(&policy.rules, policy.mode, cmd),
        probe_policy(&policy.rules, key),
    )
}
struct Pending {
    action: Action,
    policy: PanelPolicy,
    reason: String,
}
async fn inspect(connection: &LogConnection, key: &Identity) -> Option<State> {
    let r = connection
        .exec_pinned(&probe_command(key)?, Duration::from_secs(8))
        .await
        .ok()?;
    if r.exit_code != Some(0) || r.truncated {
        return None;
    }
    parse(key, &r.stdout)
}
pub(super) struct Controls {
    connection: LogConnection,
    state: Option<State>,
    pending: Option<Pending>,
    busy: bool,
    result: Option<(bool, String)>,
}
impl Controls {
    pub(super) async fn load(connection: LogConnection, key: &Identity) -> Option<Self> {
        let state = inspect(&connection, key).await?;
        Some(Self {
            connection,
            state: Some(state),
            pending: None,
            busy: false,
            result: None,
        })
    }
    pub(super) fn busy(&self) -> bool {
        self.busy
    }
}
async fn perform(
    connection: LogConnection,
    key: Identity,
    initial: State,
    action: Action,
    l: Language,
) -> (Option<State>, bool, String) {
    let Some(cmd) = command(&key, &initial, action) else {
        return (
            None,
            false,
            l.pick("目标无效，未执行", "Invalid target, skipped").into(),
        );
    };
    let result = connection.exec_pinned(&cmd, Duration::from_secs(45)).await;
    let (success, execution) = match result {
        Ok(r) if r.exit_code == Some(0) => {
            (true, l.pick("执行成功", "Command completed").to_owned())
        }
        Ok(r) => (
            false,
            format!(
                "{} {:?} · {}",
                l.pick("执行未成功", "Command failed"),
                r.exit_code,
                redact_str(&r.stderr).chars().take(180).collect::<String>()
            ),
        ),
        Err(_) => (
            false,
            l.pick(
                "执行结果未知，请勿重复提交",
                "Execution unknown. Check before retrying.",
            )
            .into(),
        ),
    };
    let current = inspect(&connection, &key).await;
    let verified = current.as_ref().is_some_and(|s| s.verified(action));
    let check = if verified {
        l.pick("状态符合预期", "State verified")
    } else {
        l.pick("状态未确认", "State unverified")
    };
    (
        current,
        success && verified,
        format!("{execution} · {check}"),
    )
}
impl DesktopApp {
    fn dispatch_control(
        &mut self,
        request: Uuid,
        action: Action,
        confirm: bool,
        cx: &mut Context<Self>,
    ) {
        let owner = self.file_target();
        let Some(policy) = owner.and_then(|owner| self.panel_policy(owner)) else {
            self.notify_error("无法核实服务所属服务器与当前权限，请刷新后重试。");
            return;
        };
        let l = self.lang();
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let data = &mut self.workspace.native.data;
        let Some(panel) = data
            .config_files
            .as_mut()
            .filter(|p| p.matches(owner, request))
        else {
            return;
        };
        let Some(c) = panel.controls.as_mut().filter(|c| !c.busy) else {
            return;
        };
        let Some(initial) = c.state.clone() else {
            return;
        };
        let key = panel.key.clone();
        let Some(cmd) = command(&key, &initial, action) else {
            return;
        };
        let prior = c.pending.take();
        if confirm && !prior.is_some_and(|p| p.action == action && p.policy == policy) {
            c.result = Some((
                false,
                l.pick(
                    "权限或目标已变化，请重新核对。",
                    "Permissions or target changed. Review again.",
                )
                .into(),
            ));
            cx.notify();
            return;
        }
        match control_policy(&policy, &key, &cmd) {
            Decision::Deny(reason) => {
                c.result = Some((false, reason));
                cx.notify();
                return;
            }
            Decision::Confirm(reason) if !confirm => {
                c.pending = Some(Pending {
                    action,
                    policy,
                    reason,
                });
                c.result = None;
                cx.notify();
                return;
            }
            _ => {}
        }
        let target = (key.0, key.1.clone(), key.2.clone());
        if !data.active_service_actions.insert(target.clone()) {
            self.notify_error(l.pick(
                "此服务已有操作正在执行，请稍后核验。",
                "A service operation is already running. Recheck later.",
            ));
            return;
        }
        c.result = None;
        c.busy = true;
        let name = key.3.clone();
        let connection = c.connection.clone();
        let check = rt.spawn({
            let connection = connection.clone();
            let key = key.clone();
            async move { inspect(&connection, &key).await }
        });
        cx.spawn(async move |weak, cx| {
            let latest = check.await.ok().flatten();
            // State lookup can take seconds. Never execute using a decision made
            // before a user changed the target or tightened their policy.
            let current = weak
                .update(cx, |app, _| {
                    app.workspace
                        .native
                        .data
                        .config_files
                        .as_ref()
                        .is_some_and(|panel| {
                            panel.matches(app.file_target(), request) && panel.key == key
                        })
                        && app.panel_policy(policy.owner).is_some_and(|live| {
                            live == policy
                                && match control_policy(&live, &key, &cmd) {
                                    Decision::Allow => true,
                                    Decision::Confirm(_) => confirm,
                                    Decision::Deny(_) => false,
                                }
                        })
                })
                .unwrap_or(false);
            let (state, ok, msg) = if !current || latest.as_ref() != Some(&initial) {
                (
                    latest,
                    false,
                    l.pick(
                        "目标、权限或状态已变化，未执行。请刷新。",
                        "Target, permissions or state changed. Not executed. Refresh first.",
                    )
                    .into(),
                )
            } else {
                rt.spawn(perform(connection, key, initial, action, l))
                    .await
                    .unwrap_or_else(|_| (None, false, l.pick("结果未知", "Outcome unknown").into()))
            };
            let _ = weak.update(cx, |a, cx| {
                a.workspace
                    .native
                    .data
                    .active_service_actions
                    .remove(&target);
                let current = a.file_target();
                if let Some(control) = a
                    .workspace
                    .native
                    .data
                    .config_files
                    .as_mut()
                    .filter(|p| p.matches(current, request))
                    .and_then(|p| p.controls.as_mut())
                {
                    control.busy = false;
                    control.state = state;
                    control.result = Some((ok, msg.clone()));
                    if a.aux_tab == crate::gpui_app::AuxTab::Docker {
                        a.poll_docker(true, cx);
                    } else if a.workspace.service_preview.is_none() {
                        a.sample_services(cx);
                    }
                }
                use rust_ops_common::events::NoticeLevel;
                a.runtime.events().notify(
                    if ok {
                        NoticeLevel::Success
                    } else {
                        NoticeLevel::Error
                    },
                    format!("{name} · {} · {msg}", action.label(l)),
                );
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn service_controls(
        &self,
        view: &ConfigPanel,
        controls: &Controls,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        let l = self.lang();
        let request = view.request;
        let access = self.access();
        let mut block = div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .pb(px(9.))
            .border_b_1()
            .border_color(p.hairline);
        if let Some((ok, text)) = &controls.result {
            block = block.child(
                div()
                    .text_color(if *ok { p.success } else { p.warning })
                    .child(text.clone()),
            );
        }
        if controls.busy {
            return block.child(l.pick("正在执行并核验状态…", "Executing and checking state…"));
        }
        let Some(state) = &controls.state else {
            return block;
        };
        block = block.child(div().font_weight(FontWeight::MEDIUM).child(format!(
            "{} · {}",
            l.pick("实时状态", "Live state"),
            state.summary()
        )));
        let mut bar = div().flex().flex_wrap().gap(px(5.));
        if let Some(pending) = controls
            .pending
            .as_ref()
            .filter(|pending| self.panel_policy(view.owner).as_ref() == Some(&pending.policy))
        {
            let action = pending.action;
            if let Some(cmd) = command(&view.key, state, action) {
                block = block
                    .child(div().text_color(p.warning).child(format!(
                        "{} · {}",
                        view.key.3,
                        l.pick("此操作可能中断服务", "Service may be interrupted")
                    )))
                    .child(div().text_color(p.warning).child(pending.reason.clone()))
                    .child(div().font(mono_font()).child(cmd));
                bar = bar
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id("service-cancel")
                            .child(l.pick("取消", "Cancel"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                if let Some(c) = a
                                    .workspace
                                    .native
                                    .data
                                    .config_files
                                    .as_mut()
                                    .filter(|v| v.request == request)
                                    .and_then(|p| p.controls.as_mut())
                                {
                                    c.pending = None;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        button(&p, ButtonKind::Primary)
                            .id("service-confirm")
                            .child(l.pick("确认执行", "Confirm"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.dispatch_control(request, action, true, cx)
                            })),
                    );
                return block.child(bar);
            }
        }
        let target = view.key.clone();
        bar = bar.child(
            button(&p, ButtonKind::Secondary)
                .id("service-log")
                .child(l.pick("实时日志", "Logs"))
                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                    let owner = a.file_target();
                    if !a
                        .workspace
                        .native
                        .data
                        .config_files
                        .as_ref()
                        .is_some_and(|p| p.matches(owner, request))
                    {
                        return;
                    }
                    let label = target.3.clone();
                    let source = if target.1 == "Docker" {
                        LogSource::Docker {
                            container: target.2.clone(),
                            label,
                        }
                    } else {
                        LogSource::Journal {
                            unit: target.2.clone(),
                            label,
                        }
                    };
                    a.request_logs(Some(source), cx);
                    a.show_inspector(crate::gpui_app::AuxTab::Logs, cx);
                })),
        );
        if access != PermissionMode::ReadOnly {
            for action in state.actions() {
                bar = bar.child(
                    button(&p, ButtonKind::Secondary)
                        .id(format!("service-{}", action.verb()))
                        .child(action.label(l))
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            a.dispatch_control(request, action, false, cx)
                        })),
                );
            }
        } else {
            bar = bar.child(
                button(&p, ButtonKind::Ghost)
                    .id("service-access")
                    .child(l.pick("只读 · 权限设置", "Read only · Permissions"))
                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                        a.show_inspector(crate::gpui_app::AuxTab::Access, cx)
                    })),
            );
        }
        block.child(bar)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_permissions_and_health_are_independent() {
        let id = "a".repeat(64);
        let key = (ServerId::new(), "Docker".into(), id.clone(), "test".into());
        assert!(parse(&key, &format!("{id}|/wrong|running|")).is_none());
        let state = parse(&key, &format!("{id}|/test|running|starting")).unwrap();
        assert!(!state.verified(Action::Restart));
        let cmd = command(&key, &state, Action::Restart).unwrap();
        assert_eq!(cmd, format!("docker restart {id}"));
        assert!(matches!(
            decision(&Policy::default(), PermissionMode::ReadOnly, &cmd),
            Decision::Deny(_)
        ));
        assert!(matches!(
            decision(&Policy::default(), PermissionMode::Ask, &cmd),
            Decision::Confirm(_)
        ));
        assert!(command(&key, &state, Action::Reload).is_none());
    }
    #[test]
    fn access_sensitive_actions_keep_approval_in_full_mode() {
        for cmd in [
            "systemctl stop -- 'sshd.service'",
            "systemctl restart -- 'NetworkManager.service'",
            "docker restart app; systemctl stop ssh.service",
        ] {
            assert!(matches!(
                decision(&Policy::default(), PermissionMode::Full, cmd),
                Decision::Confirm(_)
            ));
        }
        assert_eq!(
            decision(
                &Policy::default(),
                PermissionMode::Full,
                "docker restart app"
            ),
            Decision::Allow
        );
        assert_eq!(
            decision(
                &Policy::default(),
                PermissionMode::ReadOnly,
                "systemctl status sshd.service"
            ),
            Decision::Allow
        );
    }
    #[test]
    fn custom_rules_protect_controls_and_followup_probes() {
        let mut rules = Policy::default();
        let key = (
            ServerId::new(),
            "Docker".into(),
            "a".repeat(64),
            "demo".into(),
        );
        let cmd = format!("docker restart {}", key.2);
        rules.ask.push("docker restart".into());
        assert!(matches!(
            decision(&rules, PermissionMode::Full, &cmd),
            Decision::Confirm(_)
        ));
        rules.deny.push("docker restart".into());
        assert!(matches!(
            decision(&rules, PermissionMode::Full, &cmd),
            Decision::Deny(_)
        ));
        rules.ask.push("docker container inspect".into());
        assert!(matches!(
            discovery_policy(&rules, &key),
            Decision::Confirm(_)
        ));
        rules.deny.push("docker container inspect".into());
        assert!(matches!(
            combine(Decision::Confirm(String::new()), probe_policy(&rules, &key)),
            Decision::Deny(_)
        ));
    }
    #[test]
    fn unknown_units_need_verified_identity_and_reload_support() {
        let key = (
            ServerId::new(),
            "systemd".into(),
            "custom.service".into(),
            "custom.service".into(),
        );
        let state = parse(
            &key,
            "Id=custom.service\nLoadState=loaded\nActiveState=active\nCanReload=no",
        )
        .unwrap();
        assert!(command(&key, &state, Action::Reload).is_none());
        assert!(command(&key, &state, Action::Stop).is_some());
        for id in ["bad';id.service", "--all.service", "../abc.service"] {
            assert!(probe_command(&(key.0, key.1.clone(), id.into(), id.into())).is_none());
        }
    }
}
