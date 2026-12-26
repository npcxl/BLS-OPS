//! Zed-style command palette overlay: fuzzy search, keyboard navigation and
//! direct command execution.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, ClickEvent, Context, FontWeight};

use rust_ops_ui::theme::shortcut_label;
use rust_ops_ui::widgets::kbd;

use crate::gpui_app::DesktopApp;
use crate::gpui_commands::filter_commands;

const VISIBLE_ROWS: usize = 7;

impl DesktopApp {
    pub(crate) fn render_palette(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let lang = self.lang();
        let commands = self.palette_commands();
        let matches = filter_commands(&commands, &self.palette_query);
        let selected = if matches.is_empty() {
            0
        } else {
            self.palette_selected.min(matches.len() - 1)
        };

        let rows: Vec<AnyElement> = if matches.is_empty() {
            vec![div()
                .px(px(12.))
                .py(px(18.))
                .text_size(p.text(12.5))
                .text_color(p.fg_subtle)
                .child(lang.pick(
                    "没有匹配的命令，试试“主题”“新建”或服务器名称。",
                    "No matching commands. Try “theme”, “new” or a server name.",
                ))
                .into_any_element()]
        } else {
            let start = selected
                .saturating_sub(VISIBLE_ROWS / 2)
                .min(matches.len().saturating_sub(VISIBLE_ROWS));
            let end = (start + VISIBLE_ROWS).min(matches.len());
            matches[start..end]
                .iter()
                .enumerate()
                .map(|(offset, command_index)| {
                    let row_index = start + offset;
                    let command = &commands[*command_index];
                    let is_selected = row_index == selected;
                    let action = command.action.clone();
                    let mut right = div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .flex_none()
                        .child(
                            div()
                                .text_size(p.text(10.5))
                                .text_color(p.fg_subtle)
                                .child(command.category.clone()),
                        );
                    if let Some(shortcut) = command.shortcut {
                        right = right.child(kbd(&p, shortcut_label(shortcut)));
                    }
                    let row = div()
                        .id(gpui::SharedString::from(format!("palette-row-{row_index}")))
                        .w_full()
                        .h(px(50.))
                        .px(px(10.))
                        .rounded_md()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .cursor_pointer()
                        .bg(if is_selected {
                            p.accent_soft
                        } else {
                            p.surface1
                        })
                        .hover(move |s| s.bg(p.fg.opacity(if is_selected { 0.105 } else { 0.055 })))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .min_w(px(0.))
                                .child(
                                    div()
                                        .text_size(p.text(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.fg)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(command.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(p.text(11.))
                                        .text_color(p.fg_subtle)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(command.subtitle.clone()),
                                ),
                        )
                        .child(right)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            let action = action.clone();
                            this.close_palette(window, cx);
                            this.execute_command(action, window, cx);
                        }));
                    row.into_any_element()
                })
                .collect()
        };

        let panel =
            div()
                .relative()
                .occlude()
                .mt(px(84.))
                .w(px(640.))
                .max_w(px(720.))
                .flex()
                .flex_col()
                .rounded_lg()
                .bg(p.surface1)
                .border_1()
                .border_color(p.line_strong)
                .shadow_xl()
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.))
                        .px(px(14.))
                        .py(px(11.))
                        .border_b_1()
                        .border_color(p.hairline)
                        .child(
                            div()
                                .text_size(p.text(15.))
                                .text_color(p.fg_subtle)
                                .child("⌕"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .child(self.palette_input.clone()),
                        )
                        .child(kbd(&p, "Esc")),
                )
                .child(
                    div()
                        .id("palette-results")
                        .max_h(px(374.))
                        .overflow_y_scroll()
                        .px(px(6.))
                        .py(px(6.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .children(rows),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.))
                        .px(px(14.))
                        .py(px(8.))
                        .border_t_1()
                        .border_color(p.hairline)
                        .bg(p.app.opacity(0.55))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .text_size(p.text(11.))
                                .text_color(p.fg_subtle)
                                .child(kbd(&p, "↑"))
                                .child(kbd(&p, "↓"))
                                .child(lang.pick("选择", "Select"))
                                .child(kbd(&p, "Enter"))
                                .child(lang.pick("执行", "Run")),
                        )
                        .child(div().text_size(p.text(11.)).text_color(p.fg_subtle).child(
                            format!("{} {}", matches.len(), lang.pick("项结果", "results")),
                        )),
                );

        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_start()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(p.overlay)
                    .occlude()
                    .id("palette-backdrop")
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.close_palette(window, cx);
                    })),
            )
            .child(panel)
            .into_any_element()
    }
}
