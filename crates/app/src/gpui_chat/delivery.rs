//! One receipt per finished deployment turn. The purpose of an operation can
//! come from the agent, but execution and exit status only come from the runner.
use super::*;
use gpui::Div;
use rust_ops_common::events::DeploymentStage as Stage;
use rust_ops_common::ids::ServerId;

#[derive(Default)]
struct Receipt<'a> {
    server: Option<ServerId>,
    build: Option<&'a AgentToolStep>,
    publish: Option<&'a AgentToolStep>,
    verify: Option<&'a AgentToolStep>,
    rollback: Option<&'a AgentToolStep>,
    last: Option<&'a AgentToolStep>,
    count: usize,
    failures: usize,
}
impl<'a> Receipt<'a> {
    fn collect(steps: &'a [AgentToolStep]) -> Option<Self> {
        let mut result = Self::default();
        for s in steps {
            if !matches!(
                s.tool.as_str(),
                "run_command" | "write_file" | "edit_file" | "use_local_tool"
            ) {
                continue;
            }
            let context = s.context.as_ref();
            if let Some(host) = context.map(|c| c.server) {
                if result.server.is_some_and(|id| id != host) {
                    return None;
                }
                result.server = Some(host);
            }
            result.count += 1;
            result.last = Some(s);
            if s.status != AgentToolStatus::Succeeded {
                result.failures += 1
            }
            if s.tool != "run_command" {
                continue;
            }
            let Some(stage) = context.and_then(|c| c.deployment) else {
                continue;
            };
            match stage {
                Stage::Build => {
                    result.build = Some(s);
                    result.publish = None;
                    result.verify = None;
                    result.rollback = None;
                }
                Stage::Publish => {
                    result.publish = Some(s);
                    result.verify = None;
                    result.rollback = None;
                }
                Stage::Verify => result.verify = Some(s),
                Stage::Rollback => {
                    result.rollback = Some(s);
                    result.verify = None;
                }
            }
        }
        result.last?;
        Some(result)
    }

    fn passed(&self) -> bool {
        self.rollback.is_none()
            && self
                .publish
                .is_some_and(|s| s.status == AgentToolStatus::Succeeded)
            && self.verify.is_some_and(|s| {
                s.status == AgentToolStatus::Succeeded
                    && self.last.is_some_and(|last| last.step_id == s.step_id)
            })
    }

    fn summary(&self, l: Language, stopped: bool, interrupted: bool) -> (&'static str, bool) {
        use AgentToolStatus::*;
        let warn = |a, b| (l.pick(a, b), false);
        if stopped {
            return warn("已停止", "Stopped");
        }
        if interrupted {
            return warn("任务中断", "Interrupted");
        }
        let last = self.last.map(|s| s.status);
        if matches!(last, Some(Blocked | Unapproved | Running)) {
            return warn("操作未完成", "Incomplete");
        }
        if let Some(s) = self.rollback {
            return if s.status == Succeeded {
                if self.verify.is_some_and(|v| v.status == Failed) {
                    warn("回滚后核验失败", "Post-rollback check failed")
                } else {
                    warn("已执行回滚", "Rollback executed")
                }
            } else {
                warn("回滚未完成", "Rollback incomplete")
            };
        }
        if let Some(publish) = self.publish {
            if publish.status != Succeeded {
                return warn("发布未完成", "Publish incomplete");
            }
            match self.verify.map(|s| s.status) {
                Some(Succeeded) if self.passed() => {
                    return (
                        l.pick("发布与核验命令通过", "Publish and check passed"),
                        true,
                    )
                }
                Some(Failed) => return warn("发布后核验失败", "Post-deployment check failed"),
                _ => return warn("已执行发布 · 待核验", "Publish executed · unverified"),
            }
        }
        if self.build.is_some_and(|s| s.status == Failed) {
            return warn("构建失败", "Build failed");
        }
        if last == Some(Failed) {
            return warn("操作失败", "Operation failed");
        }
        warn("发布结果未核实", "Deployment unverified")
    }
}

pub(super) fn verified(steps: &[AgentToolStep]) -> bool {
    Receipt::collect(steps).is_some_and(|r| r.passed())
}

impl timeline::Timeline<'_> {
    pub(super) fn deployment_card(&self) -> Option<Div> {
        let m = self.message;
        let p = self.p;
        let l = self.lang;
        let receipt = Receipt::collect(&m.steps)?;
        let (status, passed) = receipt.summary(l, m.cancelled, m.error.is_some());
        let color = if passed { p.success } else { p.warning };
        let host = receipt
            .server
            .and_then(|id| self.app.servers.iter().find(|s| s.id == id))
            .map(|s| s.name.as_str());
        let title = match host {
            Some(name) => format!("{} · {name}", l.pick("部署结果", "Deployment")),
            None => l.pick("部署结果", "Deployment").to_owned(),
        };
        let detail = if l == Language::En {
            format!("{} actions", receipt.count)
        } else {
            format!("{} 项操作", receipt.count)
        };
        let mut card = self.result_frame(Icon::Server, &title, detail).child(
            self.result_row()
                .child(if passed { Icon::Check } else { Icon::Info }.tinted(14., color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(color)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(status),
                )
                .when(!passed && receipt.failures > 0, |d| {
                    d.child(div().text_color(p.fg_muted).child(if l == Language::En {
                        format!("{} unsuccessful", receipt.failures)
                    } else {
                        format!("{} 项未成功", receipt.failures)
                    }))
                })
                .child(self.details_link_for_turn()),
        );
        for (label, step) in [
            (l.pick("构建", "Build"), receipt.build),
            (l.pick("发布", "Publish"), receipt.publish),
            (l.pick("回滚", "Rollback"), receipt.rollback),
            (l.pick("核验", "Check"), receipt.verify),
        ] {
            let Some(step) = step else { continue };
            let (tone, state) = timeline::status(step, false, false, p, l);
            card = card.child(
                self.result_row()
                    .child(div().text_color(p.fg_muted).child(label))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(step.summary.clone()),
                    )
                    .child(div().text_color(tone).child(state))
                    .child(self.details_link(step, "")),
            );
        }
        Some(card)
    }

    fn details_link_for_turn(&self) -> impl IntoElement {
        let owner = self.owner.clone();
        let msg = self.message.id;
        button(self.p, ButtonKind::Ghost)
            .id(format!("deployment-{msg}"))
            .text_color(self.p.accent)
            .child(self.lang.pick("执行记录", "Operations"))
            .child(Icon::Next.symbol(12., self.p.accent))
            .on_click(move |_: &ClickEvent, _, cx: &mut App| {
                let _ = owner.update(cx, |a, cx| a.inspect_turn(msg, None, false, cx));
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_common::{events::StepContext, ids::ToolCallId};
    #[test]
    fn verification_is_bound_to_the_latest_publish_and_host() {
        use AgentToolStatus::*;
        use Stage::*;
        let server = ServerId::new();
        let step = |stage, status| AgentToolStep {
            step_id: ToolCallId::new(),
            tool: "run_command".into(),
            status,
            context: Some(StepContext {
                read_only: None,
                server,
                batch: 1,
                skill_id: None,
                phase: None,
                deployment: stage,
            }),
            summary: "deploy".into(),
            output: "success".into(),
            content_offset: 0,
            elapsed_ms: None,
        };
        let mut steps = vec![step(None, Succeeded), step(Some(Verify), Succeeded)];
        let passed = |s: &[AgentToolStep]| {
            Receipt::collect(s)
                .unwrap()
                .summary(Language::En, false, false)
                .1
        };
        assert!(!passed(&steps));
        steps.push(step(Some(Publish), Succeeded));
        assert!(!passed(&steps));
        steps.push(step(Some(Verify), Failed));
        assert!(!passed(&steps));
        steps.push(step(Some(Verify), Succeeded));
        assert!(passed(&steps));
        assert!(
            !Receipt::collect(&steps)
                .unwrap()
                .summary(Language::En, true, false)
                .1
        );
        steps.push(step(Some(Rollback), Succeeded));
        assert!(!passed(&steps));
        steps.push(step(Some(Publish), Blocked));
        assert!(!passed(&steps));
        steps[0].context.as_mut().unwrap().server = ServerId::new();
        assert!(Receipt::collect(&steps).is_none());
    }
}
