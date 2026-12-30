//! One title-bar search field with a keyboard-navigable results flyout.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, ClickEvent, Context, FontWeight};
use std::time::Instant;

use rust_ops_ui::theme::shortcut_label;
use rust_ops_ui::widgets::kbd;

use crate::gpui_app::DesktopApp;
use crate::gpui_commands::CommandAction;
use rust_ops_ui::icons::Icon;
use rust_ops_ui::widgets::icon_button;

mod messages;
pub(crate) use messages::MessageSearch;

const SEARCH_WIDTH: f32 = 448.;

fn search_bounds(viewport: f32, left_edge: f32, right_edge: f32, active: bool) -> (f32, f32) {
    let margin = 12.;
    let span = (viewport - left_edge - right_edge - margin * 2.).max(140.);
    let width = if active {
        span.min(SEARCH_WIDTH)
    } else {
        (viewport * 0.24).clamp(200., 336.).min(span)
    };
    let min_left = left_edge + margin;
    let max_left = (viewport - right_edge - margin - width).max(min_left);
    let left = ((viewport - width) * 0.5).clamp(min_left, max_left).round();
    (left, width)
}

#[cfg(test)]
fn search_width(viewport: f32, active: bool) -> f32 {
    search_bounds(viewport, 272., 156., active).1
}

fn expansion(open: bool, transition: Option<(Instant, f32)>, now: Instant) -> f32 {
    let end = if open { 1. } else { 0. };
    let Some((started, from)) = transition else {
        return end;
    };
    let t = (now.saturating_duration_since(started).as_secs_f32() / 0.15).min(1.);
    end + (from - end) * (1. - t).powi(3)
}

fn command_icon(action: &CommandAction, lang: rust_ops_ui::theme::Language) -> Icon {
    use CommandAction::*;
    match action {
        NewChat => Icon::Plus,
        TaskHistory => Icon::History,
        PickServer | OpenServer(_) => Icon::Server,
        SelectMessage(..) | SelectSession(_) | FocusComposer => Icon::Chat,
        OpenJobs(crate::operations::Page::Automation) => Icon::Workflow,
        OpenJobs(crate::operations::Page::Security) => Icon::Shield,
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

fn row_height(scale: f32) -> f32 {
    (38. * scale).ceil() + 16.
}

fn page_size(height: f32, scale: f32) -> usize {
    (((height - 134.) / row_height(scale)) as usize).clamp(1, VISIBLE_ROWS)
}

// Arrow keys wrap. Page keys stop at the first and last results.
fn next_result(key: &str, current: usize, len: usize, page: usize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let current = current.min(last);
    Some(match key {
        "up" => current.checked_sub(1).unwrap_or(last),
        "down" => (current + 1) % len,
        "pageup" => current.saturating_sub(page),
        "pagedown" => (current + page).min(last),
        "home" => 0,
        "end" => last,
        _ => return None,
    })
}

// A wheel scroll may leave the keyboard selection outside the results viewport.
// Enter first reveals that row rather than invoking an unseen command.
fn result_visible(index: usize, row: f32, offset: f32, height: f32) -> bool {
    let top = index as f32 * row + offset;
    top >= -0.5 && top + row <= height + 0.5
}

impl DesktopApp {
    pub(crate) fn navigate_palette(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let boundary = matches!(key, "home" | "end");
        let jump = boundary && (mods.control || mods.platform) && !mods.alt && !mods.shift;
        if !jump && (mods.modified() || !matches!(key, "up" | "down" | "pageup" | "pagedown")) {
            return;
        }
        let count = self.palette_matches().1.len();
        let page = page_size(window.viewport_size().height.into(), self.palette().scale);
        if let Some(index) = next_result(key, self.palette_selected, count, page) {
            self.palette_selected = index;
            self.palette_scroll
                .scroll_to_item(index, gpui::ScrollStrategy::Nearest);
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(crate) fn confirm_palette(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let (commands, matches) = self.palette_matches();
        let selected = self.palette_selected;
        let Some(&index) = matches.get(selected) else {
            return;
        };
        let scroll = self.palette_scroll.0.borrow().base_handle.clone();
        if !result_visible(
            selected,
            row_height(self.palette().scale),
            scroll.offset().y.into(),
            scroll.bounds().size.height.into(),
        ) {
            self.palette_scroll
                .scroll_to_item(selected, gpui::ScrollStrategy::Nearest);
            cx.notify();
            return;
        }
        let action = commands[index].action.clone();
        self.close_palette(window, cx);
        self.execute_command(action, window, cx);
    }

    pub(crate) fn set_search_open(&mut self, open: bool, cx: &Context<Self>) {
        if self.palette_open != open {
            let now = Instant::now();
            let from = expansion(self.palette_open, self.palette_transition, now);
            self.palette_transition = (!cx.reduce_motion()).then_some((now, from));
            self.palette_open = open;
            if !open {
                self.message_search.clear_query();
            }
        }
    }

    pub(crate) fn title_search(
        &self,
        left_edge: f32,
        right_edge: f32,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let viewport = f32::from(window.viewport_size().width);
        let (rest_left, resting) = search_bounds(viewport, left_edge, right_edge, false);
        let (open_left, open_width) = search_bounds(viewport, left_edge, right_edge, true);
        let end = if self.palette_open { 1. } else { 0. };
        let t = if cx.reduce_motion() || !self.config.ui.interface_motion {
            end
        } else {
            expansion(self.palette_open, self.palette_transition, Instant::now())
        };
        if t != end {
            window.request_animation_frame();
        }
        let width = resting + (open_width - resting) * t;
        let left = (rest_left + (open_left - rest_left) * t).round();
        let label = l.pick(
            "搜索命令、消息或服务器",
            "Search commands, messages or servers",
        );
        let field = div()
            .id("open-palette")
            // Keep the native caption drag hitbox behind the whole field out of hit testing.
            .occlude()
            .absolute()
            .left(px(left))
            .top(px(7. - 1.5 * t))
            .w(px(width))
            .h(px(28. + 3. * t))
            .px(px(10.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .gap(px(7.))
            .bg(p.surface1)
            .border_1()
            .border_color(if self.palette_open {
                p.line_strong
            } else {
                p.hairline
            })
            .text_size(p.text(12.5))
            .text_color(p.fg_muted)
            .when(self.palette_open, |d| d.cursor_text())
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
                .cursor_pointer()
                .hover(move |s| s.bg(p.fg.opacity(0.105)).text_color(p.fg))
                .active(move |s| s.bg(p.fg.opacity(0.14)))
                .tooltip(crate::gpui_chrome::hint(&p, label))
                .child(div().min_w(px(0.)).flex_1().truncate().child(
                    if resting >= 295. * p.scale {
                        l.pick("搜索命令、消息或服务器", "Search commands or chats")
                    } else {
                        l.pick("搜索", "Search")
                    },
                ))
                .when(resting >= 188., |b| {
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

    pub(crate) fn render_palette(
        &self,
        sidebar: f32,
        viewport: f32,
        height: f32,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let lang = self.lang();
        let (commands, matches) = self.palette_matches();
        let selected = self.palette_selected;

        let count = matches.len();
        let row_height = row_height(p.scale);
        let visible = count.min(page_size(height, p.scale));
        let rows = if matches.is_empty() {
            div()
                .px(px(12.))
                .py(px(18.))
                .text_size(p.text(12.5))
                .text_color(p.fg_subtle)
                .child(self.message_search.status(lang).unwrap_or_else(|| {
                    lang.pick(
                        "没有匹配结果，试试更短的关键词。",
                        "No matches. Try a shorter keyword.",
                    )
                }))
                .into_any_element()
        } else {
            let owner = cx.weak_entity();
            // Render the visible range, but expose every match to the scroll view.
            gpui::uniform_list("palette-results", count, move |range, _, _| {
                range
                    .map(|row_index| {
                        let owner = owner.clone();
                        let command = &commands[matches[row_index]];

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
                            .aria_selected(is_selected)
                            .aria_label(command.title.clone())
                            .w_full()
                            .h(px(row_height - 2.))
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
                            .hover(move |s| {
                                s.bg(p.fg.opacity(if is_selected { 0.105 } else { 0.055 }))
                            })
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
                            .on_click(move |_: &ClickEvent, window, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.close_palette(window, cx);
                                    this.execute_command(action.clone(), window, cx);
                                });
                            });
                        div().w_full().h(px(row_height)).child(row)
                    })
                    .collect()
            })
            .w_full()
            .h(px(visible as f32 * row_height))
            .track_scroll(&self.palette_scroll)
            .into_any_element()
        };

        let (left_edge, right_edge) = crate::gpui_chrome::topbar_search_edges(sidebar, window);
        let (left, width) = search_bounds(viewport, left_edge, right_edge, true);
        let t = if cx.reduce_motion() || !self.config.ui.interface_motion {
            1.
        } else {
            expansion(true, self.palette_transition, Instant::now())
        };
        let panel = div()
            .absolute()
            .left(px(left))
            .top(px(2. - 5. * (1. - t)))
            .opacity(0.55 + 0.45 * t)
            .occlude()
            .w(px(width))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.surface1)
            .border_1()
            .border_color(p.line)
            .shadow_lg()
            .overflow_hidden()
            .child(div().w_full().p(px(6.)).child(rows))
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
                    .child(
                        div().text_size(p.text(11.)).text_color(p.fg_subtle).child(
                            self.message_search
                                .status(lang)
                                .filter(|_| count > 0)
                                .map(str::to_owned)
                                .unwrap_or_else(|| {
                                    format!("{} {}", count, lang.pick("项结果", "results"))
                                }),
                        ),
                    ),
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
    use super::*;
    #[test]
    fn enter_requires_a_visible_result_after_wheel_scrolling() {
        assert!(!result_visible(0, 54., -216., 378.));
        assert!(result_visible(4, 54., -216., 378.));
        assert!(result_visible(10, 54., -216., 378.));
        assert!(!result_visible(11, 54., -216., 378.));
        assert!(!result_visible(4, 54., -245., 378.));
        assert!(!result_visible(0, 54., 0., 0.));
    }

    #[test]
    fn navigation_reaches_every_match_and_clamps_pages() {
        assert_eq!(next_result("down", 6, 23, 7), Some(7));
        assert_eq!(next_result("up", 0, 23, 7), Some(22));
        assert_eq!(next_result("home", 8, 23, 7), Some(0));
        assert_eq!(next_result("end", 8, 23, 7), Some(22));
        assert_eq!(next_result("pagedown", 21, 23, 7), Some(22));
        assert_eq!(next_result("pageup", 4, 23, 7), Some(0));
        assert_eq!(next_result("down", 1, 0, 7), None);
        assert_eq!(page_size(820., 1.), 7);
        assert!(page_size(480., 1.35) < 7);
    }
    #[test]
    fn search_reverses_smoothly_and_settles() {
        let start = Instant::now();
        let middle = start + std::time::Duration::from_millis(70);
        let t = expansion(true, Some((start, 0.)), middle);
        assert!(t > 0. && t < 1.);
        assert_eq!(expansion(false, Some((middle, t)), middle), t);
        assert_eq!(
            expansion(
                false,
                Some((middle, t)),
                middle + std::time::Duration::from_millis(190)
            ),
            0.
        );
        assert_eq!(expansion(true, None, start), 1.);
        assert_eq!(expansion(false, None, start), 0.);
    }
    #[test]
    fn centered_search_reserves_space_for_window_controls() {
        for width in [860., 980., 1080., 1280., 1440., 1920.] {
            let (rest_left, rest) = search_bounds(width, 272., 156., false);
            let (active_left, active) = search_bounds(width, 272., 156., true);
            assert!(active >= rest);
            assert!(rest <= 336.);
            assert!(active <= 448.);
            assert!(rest_left >= 272. + 12. - 0.5);
            assert!(rest_left + rest <= width - 156. - 12. + 0.5);
            assert!(active_left >= 272. + 12. - 0.5);
            assert!(active_left + active <= width - 156. - 12. + 0.5);
        }
        assert!(search_width(1280., true) > search_width(1280., false));
    }
}
