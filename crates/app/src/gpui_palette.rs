//! One title-bar search field with a keyboard-navigable results flyout.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, ClickEvent, Context, FontWeight};

use rust_ops_ui::theme::shortcut_label;
use rust_ops_ui::widgets::kbd;

use crate::gpui_app::DesktopApp;
use crate::gpui_commands::{filter_commands, CommandAction};
use rust_ops_ui::icons::Icon;
use rust_ops_ui::widgets::icon_button;

fn search_width(viewport: f32, active: bool) -> f32 {
    let max = (viewport - 704.).max(160.);
    if active {
        max.min(564.)
    } else {
        (viewport * 0.34).clamp(220., 480.).min(max)
    }
}

fn command_icon(action: &CommandAction, lang: rust_ops_ui::theme::Language) -> Icon {
    use CommandAction::*;
    match action {
        NewChat => Icon::Plus,
        TaskHistory => Icon::History,
        PickServer | OpenServer(_) => Icon::Server,
        SelectSession(_) | FocusComposer => Icon::Chat,
        ToggleSidebar => Icon::LeftPanel,
        ToggleRightPanel => Icon::RightPanel,
        ShowAux(tab) => tab.presentation(lang).0,
        OpenSettings(tab) => tab.icon(),
        OpenPalette => Icon::Search,
        SetTheme(_) => Icon::Sun,
        SetLanguage(_) => Icon::Languages,
        RunEnvironmentCheck => Icon::Pulse,
        CancelReply | CancelAllTasks => Icon::Close,
    }
}

const VISIBLE_ROWS: usize = 7;

impl DesktopApp {
    pub(crate) fn title_search(&self, window: &gpui::Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let viewport = f32::from(window.viewport_size().width);
        let width = search_width(viewport, self.palette_open);
        let label = l.pick(
            "搜索命令、会话或服务器",
            "Search commands, chats or servers",
        );
        let field = div()
            .id("open-palette")
            // Keep the native caption drag hitbox behind the whole field out of hit testing.
            .occlude()
            .absolute()
            .left(px((viewport - width).round() / 2.))
            .top(px(8.))
            .w(px(width))
            .h(px(32.))
            .px(px(11.))
            .rounded(px(5.))
            .flex()
            .items_center()
            .gap(px(10.))
            .bg(p.surface1)
            .border_1()
            .border_color(p.line)
            .text_size(p.text(13.))
            .text_color(p.fg_muted)
            .cursor_text()
            .aria_label(label)
            .child(Icon::Search.symbol(
                14.,
                if self.palette_open {
                    p.accent
                } else {
                    p.fg_muted
                },
            ));
        if self.palette_open {
            field
                .child(
                    div()
                        .min_w(px(0.))
                        .flex_1()
                        .child(self.palette_input.clone()),
                )
                .child(
                    icon_button(&p)
                        .id("dismiss-search")
                        .px(px(4.))
                        .py(px(3.))
                        .aria_label(l.pick("关闭搜索", "Close search"))
                        .child(Icon::Close.symbol(12., p.fg_muted))
                        .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.close_palette(w, cx))),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(3.))
                        .right(px(3.))
                        .bottom(px(-1.))
                        .rounded_full()
                        .h(px(2.))
                        .bg(p.accent),
                )
                .into_any_element()
        } else {
            field
                .hover(move |s| s.border_color(p.line_strong))
                .child(div().min_w(px(0.)).flex_1().truncate().child(label))
                .when(width > 350., |b| {
                    b.child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(p.fg_subtle)
                            .child(shortcut_label("ctrl-shift-p")),
                    )
                })
                .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.open_palette(w, cx)))
                .into_any_element()
        }
    }

    pub(crate) fn render_palette(&self, viewport: f32, cx: &mut Context<Self>) -> AnyElement {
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
                                .text_size(p.text(12.))
                                .text_color(p.fg_subtle)
                                .child(command.category.clone()),
                        );
                    if let Some(shortcut) = command.shortcut {
                        right = right.child(kbd(&p, shortcut_label(shortcut)));
                    }
                    let row = div()
                        .id(gpui::SharedString::from(format!("palette-row-{row_index}")))
                        .w_full()
                        .h(px(52.))
                        .relative()
                        .px(px(10.))
                        .rounded_md()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .cursor_pointer()
                        .bg(if is_selected { p.active } else { p.surface1 })
                        .when(is_selected, |r| {
                            r.child(rust_ops_ui::widgets::selection_bar(&p))
                        })
                        .child(
                            command_icon(&action, lang)
                                .symbol(16., if is_selected { p.ai } else { p.fg_muted }),
                        )
                        .hover(move |s| s.bg(p.fg.opacity(if is_selected { 0.105 } else { 0.055 })))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .gap(px(1.))
                                .min_w(px(0.))
                                .child(
                                    div()
                                        .text_size(p.text(14.))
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

        let width = search_width(viewport, true).max(488.).min(viewport - 24.);
        let panel =
            div()
                .relative()
                .occlude()
                .w(px(width))
                .flex()
                .flex_col()
                .rounded(px(8.))
                .bg(p.surface1)
                .border_1()
                .border_color(p.line)
                .shadow_lg()
                .overflow_hidden()
                .child(
                    div()
                        .id("palette-results")
                        .max_h(px(390.))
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

#[cfg(test)]
mod tests {
    use super::search_width;
    #[test]
    fn centered_search_reserves_space_for_window_controls() {
        for width in [980., 1080., 1280., 1440., 1920.] {
            let active = search_width(width, true);
            assert!(active >= search_width(width, false));
            assert!((width - active) * 0.5 >= 352.);
        }
    }
}
