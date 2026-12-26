//! Per-message actions and expandable tool details in the virtualized list.
use super::*;
use gpui::Div;
use rust_ops_ui::widgets::icon_button;

pub(super) fn footer(
    p: &OpsPalette,
    lang: Language,
    message: &RenderMessage,
    timestamps: bool,
    owner: gpui::WeakEntity<DesktopApp>,
    elapsed: Option<u64>,
) -> Div {
    let time = Local
        .timestamp_millis_opt(message.created_at)
        .single()
        .map(|v| v.format("%H:%M").to_string());
    let copy = message.content.clone();
    let quote = copy.clone();
    let mut row = div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(4.))
        .text_size(p.text(11.5))
        .text_color(p.fg_subtle);
    if !copy.is_empty() {
        row = row
            .child(
                icon_button(p)
                    .id(format!("copy-msg-{}", message.id))
                    .tooltip(crate::gpui_chrome::hint(p, lang.pick("复制", "Copy")))
                    .motion_icon(Icon::Copy, 13., p.icon())
                    .on_click(move |_: &ClickEvent, _, cx: &mut App| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.to_string()))
                    }),
            )
            .child(
                icon_button(p)
                    .id(format!("quote-msg-{}", message.id))
                    .tooltip(crate::gpui_chrome::hint(
                        p,
                        lang.pick("引用到输入框", "Quote in draft"),
                    ))
                    .child(
                        div()
                            .text_size(p.text(16.))
                            .font_weight(FontWeight::BOLD)
                            .child("❞"),
                    )
                    .on_click(move |_: &ClickEvent, w, cx| {
                        let _ = owner.update(cx, |a, cx| a.quote_draft(&quote, w, cx));
                    }),
            );
    }
    if !message.model.is_empty() {
        row = row.child(div().min_w(px(0.)).truncate().child(format!(
            "{}{}",
            lang.pick("模型：", "Model: "),
            message.model
        )));
    }
    if let Some(t) = time.filter(|_| timestamps) {
        row = row.child(format!(" ·  {t}"));
    }
    if message.cancelled {
        row = row.child(badge(p, lang.pick("已停止", "Stopped"), p.warning));
    }
    let line = || div().flex_1().h(px(1.)).bg(p.hairline);
    div()
        .flex()
        .flex_col()
        .w_full()
        .child(row)
        .when_some(elapsed, |col, secs| {
            let mut text = format!(
                "{} {} {}",
                lang.pick("已用时间", "Elapsed"),
                secs,
                lang.pick("秒", "s")
            );
            if !message.steps.is_empty() {
                text.push_str(&format!(
                    "  ·  {} {}",
                    message.steps.len(),
                    lang.pick("个操作", "actions")
                ));
            }
            col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .mt(px(10.))
                    .text_size(p.text(11.))
                    .text_color(p.fg_subtle)
                    .child(line())
                    .child(text)
                    .child(line()),
            )
        })
}

pub(super) fn steps(
    p: &OpsPalette,
    lang: Language,
    message: &RenderMessage,
    compact_steps: bool,
    expanded: bool,
    owner: gpui::WeakEntity<DesktopApp>,
) -> Div {
    let count = message.steps.len();
    let done = message
        .steps
        .iter()
        .filter(|s| s.status == AgentToolStatus::Succeeded)
        .count();
    let failed = message
        .steps
        .iter()
        .filter(|s| s.status == AgentToolStatus::Failed)
        .count();
    let running = count - done - failed;
    let id = message.id;
    let mut summary = format!("{} {}", done, lang.pick("项成功", "succeeded"));
    if failed > 0 {
        summary.push_str(&format!(" · {failed} {}", lang.pick("项失败", "failed")));
    }
    if running > 0 {
        summary.push_str(&format!(
            " · {running} {}",
            lang.pick("项执行中", "running")
        ));
    }
    let (mark, color) = if failed > 0 {
        ("!", p.danger)
    } else if running > 0 {
        ("…", p.ai)
    } else {
        ("✓", p.success)
    };
    let mut steps_column = div().w_full().flex().flex_col().gap(px(4.)).child(
        icon_button(p)
            .id(format!("steps-{id}"))
            .w_full()
            .h(px(30.))
            .child(div().text_color(color).child(mark))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.fg)
                    .child(format!("{count} {}", lang.pick("项操作", "actions"))),
            )
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_color(p.fg_subtle)
                    .child(format!(" ·  {summary}")),
            )
            .child(if expanded { Icon::Down } else { Icon::Next }.tinted(13., p.fg_subtle))
            .on_click(move |_: &ClickEvent, _, cx| {
                let _ = owner.update(cx, |a, cx| {
                    let toggles = &mut a.workspace.expanded_steps;
                    if !toggles.remove(&id) {
                        toggles.insert(id);
                    }
                    if let Some(i) = a.chat.messages.iter().position(|m| m.id == id) {
                        a.chat_list.remeasure_items(i..i + 1);
                    }
                    cx.notify();
                });
            }),
    );
    if expanded {
        for step in &message.steps {
            let (status_color, status_label) = match step.status {
                AgentToolStatus::Running => (p.ai, lang.pick("执行中", "Running")),
                AgentToolStatus::Succeeded => (p.success, lang.pick("完成", "Done")),
                AgentToolStatus::Failed => (p.danger, lang.pick("失败/拒绝", "Failed")),
            };
            let mut item = div()
                .w_full()
                .px(px(10.))
                .py(px(7.))
                .rounded_md()
                .bg(p.surface1)
                .border_1()
                .border_color(p.hairline)
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(div().size(px(6.)).rounded_full().bg(status_color))
                        .child(
                            div()
                                .text_size(p.text(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.fg)
                                .child(step.tool.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(p.text(12.))
                                .text_color(p.fg_muted)
                                .child(step.summary.clone()),
                        )
                        .child(
                            div()
                                .text_size(p.text(10.5))
                                .text_color(status_color)
                                .child(status_label.to_owned()),
                        ),
                );
            if !compact_steps && !step.output.is_empty() {
                item = item.child(
                    div()
                        .w_full()
                        .max_h(px(110.))
                        .overflow_hidden()
                        .px(px(7.))
                        .py(px(5.))
                        .rounded_sm()
                        .bg(p.code_bg)
                        .font(mono_font())
                        .text_size(p.text(10.5))
                        .line_height(relative(1.45))
                        .text_color(p.fg_muted)
                        .child(tail_lines(&step.output, 8)),
                );
            }
            steps_column = steps_column.child(item);
        }
    }
    steps_column
}
