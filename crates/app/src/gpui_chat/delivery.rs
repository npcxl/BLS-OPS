//! One receipt per finished deployment turn. The purpose of an operation can
//! come from the agent, but execution and exit status only come from the runner.
use super::*;
use gpui::Div;
use rust_ops_common::events::DeploymentStage as Stage;
use rust_ops_common::ids::{ServerId, ToolCallId};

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
        let receipt = Receipt::collect(&m.steps)?;
        let host = receipt
            .server
            .and_then(|id| self.app.servers.iter().find(|s| s.id == id))
            .map(|s| s.name.as_str());
        let owner = self.owner.clone();
        let msg = m.id;
        Some(receipt.render(
            self.p,
            self.lang,
            host,
            receipt.summary(self.lang, m.cancelled, m.error.is_some()),
            msg,
            move |step, cx| {
                let _ = owner.update(cx, |a, cx| a.inspect_turn(msg, step, false, cx));
            },
        ))
    }
}

impl<'a> Receipt<'a> {
    // Show only recorded stages for the current attempt. A rollback precedes
    // any post-rollback check, and a fresh publish invalidates both.
    fn stages(&self) -> impl Iterator<Item = (Stage, &'a AgentToolStep)> {
        [
            (Stage::Build, self.build),
            (Stage::Publish, self.publish),
            (Stage::Rollback, self.rollback),
            (Stage::Verify, self.verify),
        ]
        .into_iter()
        .filter_map(|(stage, step)| Some((stage, step?)))
    }

    fn metadata(
        &self,
        p: &OpsPalette,
        l: Language,
        host: Option<&str>,
        msg: MessageId,
        passed: bool,
    ) -> Div {
        let title = l.pick("部署结果", "Deployment");
        let meta = match host.filter(|n| !n.trim().is_empty()) {
            Some(name) => format!("{title} · {name}"),
            None => title.to_owned(),
        };
        let mut counts = if l == Language::En {
            format!("{} actions", self.count)
        } else {
            format!("{} 项操作", self.count)
        };
        if !passed && self.failures > 0 {
            counts.push_str(&if l == Language::En {
                format!(" · {} unsuccessful", self.failures)
            } else {
                format!(" · {} 项未成功", self.failures)
            });
        }
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(10.))
            .text_color(p.fg_muted)
            .text_size(p.text(12.))
            .line_height(p.text(17.))
            .child(
                div()
                    .min_w_0()
                    .max_w_full()
                    .truncate()
                    .id(format!("deployment-target-{msg}"))
                    .tooltip(crate::gpui_chrome::hint(p, &meta))
                    .child(meta),
            )
            .child(div().text_color(p.fg_subtle).child(counts))
    }

    fn render(
        &self,
        p: &OpsPalette,
        l: Language,
        host: Option<&str>,
        (status, passed): (&'static str, bool),
        msg: MessageId,
        inspect: impl Fn(Option<ToolCallId>, &mut App) + Clone + 'static,
    ) -> Div {
        let (icon, color) = if passed {
            (Icon::CheckCircle, p.success)
        } else if self
            .last
            .is_some_and(|s| s.status == AgentToolStatus::Failed)
        {
            (Icon::XCircle, p.danger)
        } else if self
            .rollback
            .is_some_and(|s| s.status == AgentToolStatus::Succeeded)
        {
            (Icon::Rollback, p.warning)
        } else {
            (Icon::AlertTriangle, p.warning)
        };
        let open_step = inspect.clone();
        let header = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .flex_none()
                    .size(p.text(32.))
                    .rounded_full()
                    .bg(color.opacity(0.11))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon.symbol(18. * p.scale, color)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(p.text(14.))
                            .line_height(p.text(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(status),
                    )
                    .child(self.metadata(p, l, host, msg, passed)),
            )
            .child(
                button(p, ButtonKind::Ghost)
                    .id(format!("deployment-{msg}"))
                    .flex_none()
                    .px(px(6.))
                    .gap(px(3.))
                    .text_size(p.text(12.5))
                    .child(l.pick("执行记录", "Operations"))
                    .child(Icon::Next.symbol(12. * p.scale, p.fg_muted))
                    .on_click(move |_: &ClickEvent, _, cx: &mut App| inspect(None, cx)),
            );
        let card = div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.fg.opacity(if p.dark { 0.055 } else { 0.036 }))
            .p(px(12.))
            .gap(px(10.))
            .text_color(p.fg)
            .child(header);
        let mut stages = self.stages().peekable();
        if stages.peek().is_none() {
            return card;
        }
        card.child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_wrap()
                .gap(px(7.))
                .children(
                    stages.map(|(stage, step)| stage_button(p, l, stage, step, open_step.clone())),
                ),
        )
    }
}

fn stage_button(
    p: &OpsPalette,
    l: Language,
    stage: Stage,
    step: &AgentToolStep,
    open: impl Fn(Option<ToolCallId>, &mut App) + 'static,
) -> impl IntoElement {
    let key = step.step_id;
    let (icon, label) = match stage {
        Stage::Build => (Icon::Boxes, l.pick("构建", "Build")),
        Stage::Publish => (Icon::Deploy, l.pick("发布", "Publish")),
        Stage::Rollback => (Icon::Rollback, l.pick("回滚", "Rollback")),
        Stage::Verify => (Icon::CheckCircle, l.pick("核验", "Verify")),
    };
    let (tone, state) = timeline::status(step, false, false, p, l);
    let ok = step.status == AgentToolStatus::Succeeded;
    let elapsed = step.elapsed_ms.map(timeline::elapsed);
    let hint = format!(
        "{} · {label} · {state}{}",
        l.pick("查看执行详情", "View execution details"),
        elapsed
            .as_ref()
            .map(|s| format!(" · {s}"))
            .unwrap_or_default()
    );
    // Long shell arguments belong to the output inspector. Give the
    // whole stage a click target and let it wrap as one unit.
    button(p, ButtonKind::Ghost)
        .id(format!("deployment-step-{key}"))
        .aria_label(hint.clone())
        .tooltip(crate::gpui_chrome::hint(p, &hint))
        .flex_basis(p.text(if l == Language::En { 172. } else { 144. }))
        .flex_grow_1()
        .min_w_0()
        .rounded(px(8.))
        .bg(p.content)
        .px(px(10.))
        .py(px(8.))
        .gap(px(7.))
        .text_size(p.text(13.))
        .text_color(p.fg)
        .child(icon.symbol(15. * p.scale, p.fg_muted))
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::MEDIUM)
                .child(label),
        )
        .child(div().flex_1().min_w_0())
        .when(ok, |d| {
            d.when_some(elapsed, |d, time| {
                d.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(p.fg_subtle)
                        .text_size(p.text(12.))
                        .child(time),
                )
            })
            .child(Icon::CheckCircle.symbol(15. * p.scale, tone))
        })
        .when(!ok, |d| {
            d.child(
                div()
                    .min_w_0()
                    .text_size(p.text(12.))
                    .text_color(tone)
                    .font_weight(FontWeight::MEDIUM)
                    .child(state),
            )
        })
        .on_click(move |_: &ClickEvent, _, cx: &mut App| open(Some(key), cx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_common::events::StepContext;

    fn command(server: ServerId, stage: Option<Stage>, status: AgentToolStatus) -> AgentToolStep {
        AgentToolStep {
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
        }
    }

    #[test]
    fn stage_links_follow_retries_and_post_rollback_checks() {
        use AgentToolStatus::*;
        use Stage::*;
        let server = ServerId::new();
        let mut steps = vec![command(server, None, Succeeded)];
        let links = |steps: &[AgentToolStep]| {
            Receipt::collect(steps)
                .unwrap()
                .stages()
                .map(|(stage, step)| (stage, step.step_id))
                .collect::<Vec<_>>()
        };
        assert!(links(&steps).is_empty());
        for (stage, status) in [
            (Build, Succeeded),
            (Publish, Succeeded),
            (Verify, Failed),
            (Rollback, Succeeded),
            (Verify, Succeeded),
        ] {
            steps.push(command(server, Some(stage), status));
        }
        assert_eq!(
            links(&steps),
            [
                (Build, steps[1].step_id),
                (Publish, steps[2].step_id),
                (Rollback, steps[4].step_id),
                (Verify, steps[5].step_id),
            ]
        );
        steps.push(command(server, Some(Publish), Blocked));
        assert_eq!(
            links(&steps),
            [(Build, steps[1].step_id), (Publish, steps[6].step_id)]
        );
        steps.push(command(server, Some(Build), Failed));
        assert_eq!(links(&steps), [(Build, steps[7].step_id)]);
    }

    #[test]
    fn verification_is_bound_to_the_latest_publish_and_host() {
        use AgentToolStatus::*;
        use Stage::*;
        let server = ServerId::new();
        let step = |stage, status| command(server, stage, status);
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
