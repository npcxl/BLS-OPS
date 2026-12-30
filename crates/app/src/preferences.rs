//! One modal and one set of destinations for direct, command and chat entry.
use crate::gpui_app::{
    DesktopApp,
    SettingsTab::{self, *},
};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, Div, FontWeight};
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    theme::Language,
    widgets::icon_button,
};

pub(crate) const SECTIONS: &[(&str, &str, &[SettingsTab])] = &[
    ("通用", "General", &[Appearance, Shortcuts, Network]),
    (
        "模型与 Agent",
        "Models & agent",
        &[Model, Workflow, Conversation, Execution],
    ),
    (
        "权限与安全",
        "Security",
        &[Access, Rules, Scope, OpsKey, Git, Recovery],
    ),
    (
        "记忆、技能与 MCP",
        "Customizations",
        &[Memory, MemoryOptions, Skills, Connections, Market, External],
    ),
    ("通知与告警", "Notifications", &[Notifications]),
    ("终端与文件", "Terminal & files", &[TerminalFiles]),
    (
        "隐私、数据与更新",
        "Privacy & updates",
        &[DataDeletion, Release, About],
    ),
];

pub(crate) fn aliases(tab: SettingsTab) -> &'static str {
    match tab {
        Workflow => "推理 规划 /plan 用量 成本 思考 planning thinking usage",
        Skills => "运行手册 工作流 自定义技能 runbook skills",
        Network => "网络 代理 proxy http socks5",
        Rules => "规则 审批 保护路径 deny allow ask policy",
        TerminalFiles => "终端 远程文件 粘贴 SFTP terminal",
        Appearance => "主题 外观 字体 语言 浅色 深色 界面风格 动效 春夏秋冬 新芽 晴海 暖枫 霜雪 language theme appearance font style motion spring summer autumn winter",
        Model => "API Key GPT OpenAI 接口 供应商",
        OpsKey => "凭据 密码 密钥 令牌 保管库 password vault credentials token",
        Git => "SSH repository 仓库 授权",
        Execution => "重连 auto reconnect 输出 后台任务",
        Notifications => "告警 提醒 通知渠道 Webhook",
        Access => "安全 只读 完全访问 确认",
        Scope => "主机 服务器 server",
        DataDeletion => {
            "诊断 日志 导出 diagnostic export 清除 删除数据 密码 私钥 服务器 对话 数据库 清理 delete remove data credentials chats"
        }
        Recovery => "文件变更",
        External => "MCP",
        Conversation => "历史 上下文 context history",
        Shortcuts => "键盘 热键 keyboard hotkeys",
        Release => "频道 channel preview 版本 更新 version updates",
        _ => "",
    }
}

fn matches(tab: SettingsTab, query: &str) -> bool {
    let fields = [
        tab.label(Language::Zh),
        tab.label(Language::En),
        aliases(tab),
    ];
    query
        .split_whitespace()
        .all(|word| fields.iter().any(|s| s.to_lowercase().contains(word)))
}

fn matches_section(zh: &str, en: &str, tab: SettingsTab, query: &str) -> bool {
    matches(tab, query) || zh.contains(query) || en.to_lowercase().contains(query)
}

pub(crate) fn first_match(query: &str) -> Option<SettingsTab> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return None;
    }
    if let Some(tab) = SECTIONS
        .iter()
        .flat_map(|(_, _, tabs)| tabs.iter().copied())
        .find(|&tab| matches(tab, &query))
    {
        return Some(tab);
    }
    SECTIONS.iter().find_map(|&(zh, en, tabs)| {
        tabs.iter()
            .copied()
            .find(|&tab| matches_section(zh, en, tab, &query))
    })
}

pub(crate) fn dialog_size(width: f32, height: f32) -> (f32, f32, f32) {
    let w = (width - 48.).min(1040.).max((width - 24.).min(620.));
    let h = (height - 44.).min(720.).max((height - 24.).min(420.));
    (w, h, if w < 840. { 172. } else { 208. })
}
impl DesktopApp {
    fn settings_navigation(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let query = self.settings_search.read(cx).text().trim().to_lowercase();
        let mut list = div()
            .id("settings-sections")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .px(px(9.))
            .pb(px(14.));
        let mut any = false;
        for &(zh, en, tabs) in SECTIONS {
            let visible = tabs
                .iter()
                .copied()
                .filter(|&t| matches_section(zh, en, t, &query))
                .collect::<Vec<_>>();
            if visible.is_empty() {
                continue;
            }
            any = true;
            let group = tabs.contains(&self.settings_tab);
            let tab = if group && visible.contains(&self.settings_tab) {
                self.settings_tab
            } else {
                visible[0]
            };
            {
                let active = group;
                let label = l.pick(zh, en);
                list = list.child(
                    div()
                        .id(format!("settings-tab-{tab:?}"))
                        .flex()
                        .items_center()
                        .w_full()
                        .min_h(px(34.))
                        .my(px(1.))
                        .px(px(9.))
                        .gap(px(9.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .aria_label(label)
                        .text_size(p.text(13.))
                        .text_color(if active { p.fg } else { p.fg_muted })
                        .when(active, |d| {
                            d.relative()
                                .bg(p.active)
                                .child(rust_ops_ui::widgets::selection_bar(&p))
                        })
                        .hover(move |s| s.bg(if active { p.active } else { p.hover }))
                        .child(
                            tabs[0]
                                .icon()
                                .symbol(16., if active { p.fg } else { p.fg_muted }),
                        )
                        .child(div().flex_1().min_w(px(0.)).truncate().child(label))
                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                            w.focus(&a.settings_focus, cx);
                            a.select_management_tab(tab, cx)
                        })),
                );
            }
        }
        if !any {
            list = list.child(
                div()
                    .p(px(12.))
                    .text_size(p.text(12.))
                    .text_color(p.fg_subtle)
                    .child(l.pick("没有匹配的设置", "No settings found")),
            )
        }
        div()
            .w(px(width))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .rounded_tl(px(12.))
            .rounded_bl(px(12.))
            .bg(p.app)
            .child(
                div()
                    .px(px(19.))
                    .pt(px(18.))
                    .pb(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(p.text(15.))
                    .child(l.pick("设置", "Settings")),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .mx(px(12.))
                    .px(px(8.))
                    .h(px(30.))
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(6.))
                    .bg(p.surface1)
                    .border_1()
                    .border_color(p.line)
                    .child(Icon::Search.symbol(14., p.fg_muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(self.settings_search.clone()),
                    )
                    .when(!query.is_empty(), |d| {
                        d.child(
                            icon_button(&p)
                                .id("reset-settings-query")
                                .px(px(1.))
                                .motion_icon(Icon::Close, 14., p.icon())
                                .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                    a.settings_search.update(cx, |i, cx| i.clear(w, cx))
                                })),
                        )
                    }),
            )
            .child(list)
    }

    pub(crate) fn render_settings(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (w, h, nav) = dialog_size(width, height);
        let p = self.palette();
        let l = self.lang();
        let pad_x = if w < 830. { 16. } else { 26. };
        let sub_nav = SECTIONS
            .iter()
            .find(|(_, _, ts)| ts.contains(&self.settings_tab))
            .filter(|(_, _, tabs)| tabs.len() > 1)
            .map(|(_, _, tabs)| {
                let mut bar = div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .px(px(pad_x))
                    .pb(px(10.))
                    .border_b_1()
                    .border_color(p.hairline);
                for &tab in *tabs {
                    let active = self.settings_tab == tab;
                    let label = tab.label(l);
                    bar = bar.child(
                        div()
                            .id(format!("sub-{tab:?}"))
                            .rounded(px(6.))
                            .px(px(10.))
                            .py(px(5.))
                            .text_size(p.text(12.5))
                            .cursor_pointer()
                            .text_color(if active { p.accent } else { p.fg_muted })
                            .when(active, |d| {
                                d.bg(p.accent_soft).font_weight(FontWeight::MEDIUM)
                            })
                            .hover(move |s| {
                                s.bg(if active { p.accent_soft } else { p.hover })
                                    .text_color(if active { p.accent } else { p.fg })
                            })
                            .child(label)
                            .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                w.focus(&a.settings_focus, cx);
                                a.select_management_tab(tab, cx)
                            })),
                    );
                }
                bar
            });
        let motion = self.motion_enabled(cx);
        let body = rust_ops_ui::motion::enter_slide(
            gpui::SharedString::from(format!("settings-body-enter-{:?}", self.settings_tab)),
            0.,
            4.,
            rust_ops_ui::motion::FAST,
            motion,
            div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .pt(px(if sub_nav.is_some() { 14. } else { 2. }))
                .child(self.settings_content(cx)),
        );
        let close = l.pick("关闭设置", "Close settings");
        let panel = div()
            .id("preferences-dialog")
            .track_focus(&self.settings_focus)
            .occlude()
            .role(gpui::Role::Dialog)
            .aria_label(l.pick("设置", "Settings"))
            .w(px(w))
            .h(px(h))
            .flex()
            .rounded(px(12.))
            .overflow_hidden()
            .shadow_xl()
            .bg(p.content)
            .border_1()
            .border_color(p.hairline)
            .child(self.settings_navigation(nav, cx))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(54.))
                            .flex_none()
                            .pl(px(pad_x))
                            .pr(px(14.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(p.text(18.))
                                    .child(self.settings_tab.label(l)),
                            )
                            .child(
                                icon_button(&p)
                                    .id("close-settings")
                                    .aria_label(close)
                                    .tooltip(crate::gpui_chrome::hint(&p, close))
                                    .motion_icon(Icon::Close, 16., p.icon())
                                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                        a.close_settings(w, cx)
                                    })),
                            ),
                    )
                    .when_some(sub_nav, |col, bar| col.child(bar))
                    .child(
                        div()
                            .id(format!(
                                "settings-body-{:?}-{}",
                                self.settings_tab,
                                self.deletion.reviewing()
                            ))
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .px(px(pad_x))
                            .pb(px(25.))
                            .child(body),
                    ),
            );
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(rust_ops_ui::motion::enter_fade(
                "preferences-backdrop-enter",
                rust_ops_ui::motion::FAST,
                motion,
                div().absolute().inset_0().child(
                    div()
                        .size_full()
                        .bg(gpui::rgba(0x080c164f))
                        .occlude()
                        .id("preferences-backdrop")
                        .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.close_settings(w, cx))),
                ),
            ))
            .child(rust_ops_ui::motion::enter_slide(
                "preferences-panel-enter",
                0.,
                8.,
                rust_ops_ui::motion::NORMAL,
                motion,
                div().child(panel),
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_are_unique_and_searchable_in_both_languages() {
        let mut seen = Vec::new();
        for (_, _, tabs) in SECTIONS {
            for &tab in *tabs {
                assert!(!seen.contains(&tab));
                assert!(matches(tab, &tab.label(Language::En).to_lowercase()));
                assert!(matches(
                    tab,
                    tab.label(Language::Zh).to_lowercase().as_str()
                ));
                seen.push(tab);
            }
        }
        assert_eq!(SECTIONS.len(), 7);
        assert_eq!(seen.len(), 24);
        assert_eq!(first_match("技能"), Some(Skills));
        assert_eq!(first_match("runbook"), Some(Skills));
        assert_eq!(first_match("opskey"), Some(OpsKey));
        assert_eq!(first_match("数据删除"), Some(DataDeletion));
        assert!(matches(Git, "ssh"));
        assert!(matches(Execution, "重连"));
        assert_eq!(first_match("秋 暖枫"), Some(Appearance));
        assert_eq!(first_match("winter"), Some(Appearance));
        assert_eq!(first_match("  SSH  "), Some(Git));
        assert_eq!(first_match("GPT key"), Some(Model));
        assert_eq!(first_match("   "), None);
        assert_eq!(first_match("no-such-setting"), None);
    }
    #[test]
    fn fits_the_available_window() {
        for (width, height) in [(920., 570.), (1440., 780.), (2200., 1210.)] {
            let (w, h, left) = dialog_size(width, height);
            assert!(w < width && h < height && w - left > 600.);
        }
    }
}
