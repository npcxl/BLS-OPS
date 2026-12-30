//! Structured, run-bound reviews. No text is parsed as a grant or a command.
use super::*;
use crate::file_changes::{Backup, Preview};
use gpui::{Div, Entity, FontWeight, Window};
use rust_ops_agent::plan::Plan;
use rust_ops_ssh::{RemoteFileContent, TransferFolder};
use rust_ops_ui::text_input::TextInput;
use std::collections::HashSet;

pub(crate) struct Applied {
    pub target: (SessionId, ServerId),
    pub folder: TransferFolder,
    pub file: RemoteFileContent,
    pub run: MessageId,
    pub backup: Option<Backup>,
    pub diff: Preview,
}
pub(crate) struct FilePreview {
    pub id: ToolCallId,
    pub title: String,
    pub path: String,
    pub diff: Preview,
}
pub(super) enum Review {
    Command { reusable: bool },
    Files(Vec<FilePreview>),
    Plan(Plan),
}
#[derive(Default, Debug)]
pub(super) struct Response {
    pub accepted: bool,
    notes: String,
    files: Vec<ToolCallId>,
}
impl Response {
    pub(super) fn approved() -> Self {
        Self {
            accepted: true,
            ..Self::default()
        }
    }
}

impl Gate {
    pub(crate) async fn plan(&self, id: ToolCallId, plan: Plan) -> Option<String> {
        self.submit(
            id,
            String::new(),
            "核对阶段，按需跳过或批注。审批计划不会提升执行权限。".into(),
            vec![],
            Review::Plan(plan),
        )
        .await
        .map(|r| r.notes)
    }
    pub(crate) async fn files(
        &self,
        id: ToolCallId,
        files: Vec<FilePreview>,
        reason: String,
    ) -> Vec<ToolCallId> {
        if files.first().is_none_or(|f| f.id != id) {
            return vec![];
        }
        self.submit(id, String::new(), reason, vec![], Review::Files(files))
            .await
            .map(|r| r.files)
            .unwrap_or_default()
    }
    pub(crate) async fn applied(
        &self,
        folder: TransferFolder,
        file: RemoteFileContent,
        backup: Option<Backup>,
        diff: Preview,
    ) {
        let _ = self
            .applied
            .send(Applied {
                target: (self.session, self.server),
                folder,
                file,
                run: self.run,
                backup,
                diff,
            })
            .await;
    }
}

#[derive(Default)]
pub(super) struct Selections {
    skipped: HashSet<usize>,
    notes: HashMap<usize, Entity<TextInput>>,
}

impl Inbox {
    pub(super) fn reap(&mut self) {
        self.pending.retain(Request::live);
        self.edits
            .retain(|id, _| self.pending.iter().any(|r| r.id == *id));
    }
    pub(super) fn skipped(&self, id: ToolCallId, index: usize) -> bool {
        self.edits
            .get(&id)
            .is_some_and(|e| e.skipped.contains(&index))
    }
    pub(super) fn count(&self, id: ToolCallId, total: usize) -> usize {
        total.saturating_sub(self.edits.get(&id).map_or(0, |e| e.skipped.len()))
    }
    pub(super) fn kept_phases(&self, id: ToolCallId, total: usize) -> usize {
        (0..total).filter(|i| !self.skipped(id, i * 16)).count()
    }
    pub(super) fn comment_count(&self, id: ToolCallId, cx: &gpui::App) -> usize {
        self.edits.get(&id).map_or(0, |e| {
            e.notes
                .values()
                .filter(|field| !field.read(cx).text().trim().is_empty())
                .count()
        })
    }
    pub(super) fn response(
        &self,
        id: ToolCallId,
        cx: &gpui::App,
    ) -> Result<Response, &'static str> {
        let req = self
            .pending
            .iter()
            .find(|r| r.id == id)
            .ok_or("请求已失效")?;
        let mut reply = Response::approved();
        match &req.review {
            Review::Command { .. } => (),
            Review::Files(files) => {
                reply.files = files
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !self.skipped(id, *i))
                    .map(|(_, f)| f.id)
                    .collect();
                if reply.files.is_empty() {
                    return Err("未选择任何文件。可点拒绝执行以取消整组变更。");
                }
            }
            Review::Plan(plan) => {
                let mut notes = vec![];
                let mut active = false;
                for (i, phase) in plan.phases.iter().enumerate() {
                    let parent = i * 16;
                    let omit = self.skipped(id, parent);
                    active |= !omit;
                    for (j, title) in std::iter::once(&phase.title)
                        .chain(phase.checks.iter().map(|c| &c.title))
                        .enumerate()
                    {
                        let index = parent + j;
                        let skip = omit || self.skipped(id, index);
                        let note = self
                            .edits
                            .get(&id)
                            .and_then(|s| s.notes.get(&index))
                            .map(|e| e.read(cx).text())
                            .unwrap_or_default();
                        if note.len() > 1200 {
                            return Err("单条批注过长，请精简。");
                        }
                        if !matches!(rust_ops_common::opskey::capture(&note), Ok(None))
                            || rust_ops_common::redact::redact_str(&note) != note
                        {
                            return Err("请移除批注中的凭据，在 OPSKey 中单独添加。");
                        }
                        if (skip && (j == 0 || !omit)) || !note.trim().is_empty() {
                            notes.push(serde_json::json!({"phase":i+1,"step":if j==0{None}else{Some(j)},"title":title,"skip":skip,"comment":note}));
                        }
                    }
                }
                if !active {
                    return Err("所有阶段都已跳过。可点停止计划以结束。");
                }
                reply.notes = serde_json::json!({"user_plan_review":notes}).to_string();
                if reply.notes.len() > 12000 {
                    return Err("批注过长，请精简后继续。");
                }
            }
        }
        Ok(reply)
    }
}

impl DesktopApp {
    fn review_checkbox(
        &self,
        id: ToolCallId,
        index: usize,
        panel: bool,
        small: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        use rust_ops_ui::icons::Icon;
        let p = self.palette();
        let l = self.lang();
        let skipped = self.workspace.native.approvals.skipped(id, index);
        let size = if small { 14. } else { 16. };
        div()
            .id(format!("toggle-{panel}-{id}-{index}"))
            .role(gpui::Role::Button)
            .aria_label(if skipped {
                l.pick("已跳过，点击恢复", "Skipped, click to include")
            } else {
                l.pick("已勾选，点击跳过", "Included, click to skip")
            })
            .flex_none()
            .size(px(size))
            .rounded(px(4.))
            .border_1()
            .border_color(if skipped { p.line_strong } else { p.accent })
            .bg(if skipped {
                p.content.opacity(0.)
            } else {
                p.accent
            })
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| {
                s.border_color(p.accent).bg(if skipped {
                    p.accent_soft
                } else {
                    p.accent_hover
                })
            })
            .when(!skipped, |d| {
                d.child(Icon::Check.tinted(if small { 10. } else { 11. }, p.on_accent))
            })
            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                if !a.approval_for(id) {
                    return;
                }
                let e = a.workspace.native.approvals.edits.entry(id).or_default();
                if !e.skipped.remove(&index) {
                    e.skipped.insert(index);
                }
                cx.notify();
            }))
    }
    fn add_plan_comment(
        &mut self,
        id: ToolCallId,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.approval_for(id) {
            return;
        }
        let p = self.palette();
        let label = self.lang().pick(
            "补充要求或修改意见（请勿填写凭据）",
            "Add note or feedback (no credentials)",
        );
        let field = self
            .workspace
            .native
            .approvals
            .edits
            .entry(id)
            .or_default()
            .notes
            .entry(index)
            .or_insert_with(|| {
                cx.new(|cx| TextInput::new(label, false, p.fg.into(), p.text(12.5), cx))
            });
        w.focus(&field.read(cx).focus_handle_clone(), cx);
        cx.notify()
    }
    fn remove_plan_comment(&mut self, id: ToolCallId, index: usize, cx: &mut Context<Self>) {
        if let Some(edits) = self.workspace.native.approvals.edits.get_mut(&id) {
            edits.notes.remove(&index);
            cx.notify();
        }
    }
    pub(super) fn plan_review(
        &self,
        id: ToolCallId,
        plan: &Plan,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use rust_ops_ui::icons::Icon;
        let p = self.palette();
        let l = self.lang();
        let mut body = div()
            .id(format!("plan-review-{id}"))
            .max_h(px(330.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(14.))
            .py(px(10.));
        for (i, phase) in plan.phases.iter().enumerate() {
            let parent = i * 16;
            let omit = self.workspace.native.approvals.skipped(id, parent);
            let mut card = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.))
                .rounded(px(9.))
                .border_1()
                .border_color(if omit {
                    p.hairline
                } else {
                    p.line.opacity(0.85)
                })
                .bg(if omit { p.fg.opacity(0.015) } else { p.content })
                .px(px(11.))
                .py(px(9.));
            let has_phase_note = self
                .workspace
                .native
                .approvals
                .edits
                .get(&id)
                .and_then(|s| s.notes.get(&parent))
                .is_some();
            let mut phase_row = div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(self.review_checkbox(id, parent, false, false, cx))
                .child(
                    div()
                        .flex_none()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded_full()
                        .bg(if omit { p.surface2 } else { p.accent_soft })
                        .text_size(p.text(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if omit { p.fg_subtle } else { p.accent })
                        .child(format!("{}", i + 1)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(p.text(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if omit { p.fg_subtle } else { p.fg })
                        .child(phase.title.clone()),
                )
                .when(omit, |r| {
                    r.child(
                        div()
                            .flex_none()
                            .text_size(p.text(11.))
                            .text_color(p.fg_subtle)
                            .child(l.pick("已跳过", "Skipped")),
                    )
                });
            if !omit {
                phase_row = phase_row.child(
                    button(&p, ButtonKind::Ghost)
                        .id(format!("comment-{id}-{parent}"))
                        .h(px(24.))
                        .px(px(7.))
                        .py(px(0.))
                        .rounded(px(6.))
                        .gap(px(4.))
                        .text_size(p.text(11.5))
                        .text_color(if has_phase_note { p.accent } else { p.fg_muted })
                        .child(Icon::Compose.tinted(
                            12.,
                            if has_phase_note {
                                p.accent
                            } else {
                                p.fg_subtle
                            },
                        ))
                        .child(l.pick("批注", "Comment"))
                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                            a.add_plan_comment(id, parent, w, cx)
                        })),
                );
            }
            card = card.child(phase_row);
            if let Some(field) = self
                .workspace
                .native
                .approvals
                .edits
                .get(&id)
                .and_then(|s| s.notes.get(&parent))
            {
                card = card.child(
                    div()
                        .ml(px(24.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(p.accent.opacity(0.35))
                        .bg(p.surface1)
                        .px(px(8.))
                        .py(px(5.))
                        .child(div().flex_1().min_w(px(0.)).child(field.clone()))
                        .child(
                            rust_ops_ui::widgets::icon_button(&p)
                                .id(format!("rm-comment-{id}-{parent}"))
                                .size(px(22.))
                                .p(px(0.))
                                .justify_center()
                                .rounded(px(5.))
                                .child(Icon::Close.tinted(12., p.fg_subtle))
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    a.remove_plan_comment(id, parent, cx)
                                })),
                        ),
                );
            }
            if !phase.checks.is_empty() && !omit {
                let mut checks_col = div()
                    .ml(px(7.))
                    .pl(px(14.))
                    .border_l_1()
                    .border_color(p.hairline)
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .pt(px(2.));
                for (c_idx, check) in phase.checks.iter().enumerate() {
                    let index = parent + c_idx + 1;
                    let skip = self.workspace.native.approvals.skipped(id, index);
                    let has_note = self
                        .workspace
                        .native
                        .approvals
                        .edits
                        .get(&id)
                        .and_then(|s| s.notes.get(&index))
                        .is_some();
                    checks_col = checks_col.child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(self.review_checkbox(id, index, false, true, cx))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .text_size(p.text(12.5))
                                    .text_color(if skip { p.fg_subtle } else { p.fg_muted })
                                    .child(check.title.clone()),
                            )
                            .when(!skip, |r| {
                                r.child(
                                    button(&p, ButtonKind::Ghost)
                                        .id(format!("comment-{id}-{index}"))
                                        .h(px(22.))
                                        .px(px(6.))
                                        .py(px(0.))
                                        .rounded(px(5.))
                                        .text_size(p.text(11.))
                                        .text_color(if has_note { p.accent } else { p.fg_subtle })
                                        .child(l.pick("批注", "Note"))
                                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                            a.add_plan_comment(id, index, w, cx)
                                        })),
                                )
                            }),
                    );
                    if let Some(field) = self
                        .workspace
                        .native
                        .approvals
                        .edits
                        .get(&id)
                        .and_then(|s| s.notes.get(&index))
                    {
                        checks_col = checks_col.child(
                            div()
                                .ml(px(21.))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .rounded(px(7.))
                                .border_1()
                                .border_color(p.accent.opacity(0.35))
                                .bg(p.surface1)
                                .px(px(8.))
                                .py(px(4.))
                                .child(div().flex_1().min_w(px(0.)).child(field.clone()))
                                .child(
                                    rust_ops_ui::widgets::icon_button(&p)
                                        .id(format!("rm-comment-{id}-{index}"))
                                        .size(px(20.))
                                        .p(px(0.))
                                        .justify_center()
                                        .rounded(px(5.))
                                        .child(Icon::Close.tinted(11., p.fg_subtle))
                                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                            a.remove_plan_comment(id, index, cx)
                                        })),
                                ),
                        );
                    }
                }
                card = card.child(checks_col);
            }
            body = body.child(card);
        }
        body.into_any_element()
    }

    pub(super) fn diff_review(
        &self,
        id: ToolCallId,
        files: &[FilePreview],
        panel: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let mut body = div()
            .id(format!("diffs-{panel}-{id}"))
            .max_h(px(if panel { 450. } else { 240. }))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(!panel, |d| d.px(px(14.)).py(px(10.)));
        for (index, file) in files.iter().enumerate() {
            let skipped = self.workspace.native.approvals.skipped(id, index);
            let mut section = div()
                .id(format!("diff-row-{panel}-{id}-{index}"))
                .rounded(px(8.))
                .border_1()
                .border_color(p.hairline)
                .bg(p.content)
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .px(px(10.))
                        .py(px(7.))
                        .bg(p.fg.opacity(0.02))
                        .child(self.review_checkbox(id, index, panel, true, cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .font(mono_font())
                                .text_size(p.text(12.))
                                .text_color(if skipped { p.fg_subtle } else { p.fg })
                                .child(file.title.clone()),
                        )
                        .when_some(
                            file.diff.counts.filter(|pair| *pair != (0, 0)),
                            |row, (added, removed)| {
                                row.child(
                                    div()
                                        .text_size(p.text(11.5))
                                        .text_color(p.success)
                                        .child(format!("+{added}")),
                                )
                                .child(
                                    div()
                                        .text_size(p.text(11.5))
                                        .text_color(p.danger)
                                        .child(format!("−{removed}")),
                                )
                            },
                        ),
                );
            if !skipped {
                let mut lines = div()
                    .flex()
                    .flex_col()
                    .border_t_1()
                    .border_color(p.hairline)
                    .py(px(4.));
                for line in &file.diff.lines {
                    let c = if line.starts_with('+') {
                        p.success
                    } else if line.starts_with('-') {
                        p.danger
                    } else {
                        p.fg_muted
                    };
                    lines = lines.child(
                        div()
                            .font(mono_font())
                            .text_size(p.text(11.5))
                            .px(px(10.))
                            .py(px(1.))
                            .text_color(c)
                            .when(line.starts_with('+') || line.starts_with('-'), |d| {
                                d.bg(c.opacity(0.08))
                            })
                            .child(line.clone()),
                    );
                }
                if let Some(note) = file.diff.note(l) {
                    lines = lines.child(
                        div()
                            .px(px(10.))
                            .pt(px(4.))
                            .text_size(p.text(11.5))
                            .text_color(p.warning)
                            .child(note),
                    );
                }
                section = section.child(lines);
            }
            body = body.child(section);
        }
        body.into_any_element()
    }
    fn current_file_review(&self) -> Option<(ToolCallId, &[FilePreview])> {
        let key = self.review_target()?;
        self.workspace
            .native
            .approvals
            .pending
            .iter()
            .find_map(|r| {
                if let Review::Files(files) = &r.review {
                    if (r.session, r.server) == key && r.live() {
                        return Some((r.id, files.as_slice()));
                    }
                }
                None
            })
    }
    pub(crate) fn pending_plan_review(&self) -> bool {
        let Some(key) = self.review_target() else {
            return false;
        };
        self.workspace.native.approvals.pending.iter().any(|r| {
            (r.session, r.server) == key && r.live() && matches!(r.review, Review::Plan(_))
        })
    }
    pub(crate) fn reviewing_paths(&self) -> impl Iterator<Item = &str> {
        self.current_file_review()
            .into_iter()
            .flat_map(|(_, files)| files.iter().map(|f| f.path.as_str()))
    }
    pub(crate) fn reviewing_file_panel(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (id, files) = self.current_file_review()?;
        let key = self.review_target()?;
        let p = self.palette();
        let l = self.lang();
        Some(
            div().child(self.diff_review(id, files, true, cx)).child(
                button(&p, ButtonKind::Primary)
                    .id("apply-picked-edits")
                    .child(format!(
                        "{} {}",
                        l.pick("允许选中项", "Apply selected"),
                        self.workspace.native.approvals.count(id, files.len())
                    ))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.decide_once(key, id, Decision::Approved, w, cx)
                    })),
            ),
        )
    }
}
