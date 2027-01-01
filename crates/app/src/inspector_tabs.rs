//! Single row of opened panels and tools. A tab is a view, never an SSH session.
use crate::gpui_app::{AuxTab, DesktopApp};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context};
use rust_ops_common::ids::SessionId;
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    widgets::icon_button,
};
use std::collections::HashMap;

#[derive(Default)]
struct Tabs {
    // Keep buttons stationary while still returning to the most recent panel on close.
    node: Option<rust_ops_common::ids::ServerId>,
    order: Vec<AuxTab>,
    recent: Vec<AuxTab>,
}

#[derive(Default)]
pub(crate) struct OpenPanels(HashMap<SessionId, Tabs>);

impl OpenPanels {
    pub(crate) fn node(&self, session: SessionId) -> Option<rust_ops_common::ids::ServerId> {
        self.0.get(&session)?.node
    }
    pub(crate) fn set_node(&mut self, session: SessionId, node: rust_ops_common::ids::ServerId) {
        self.0.entry(session).or_default().node = Some(node);
    }
    pub fn show(&mut self, id: SessionId, tab: AuxTab) {
        let tabs = self.0.entry(id).or_default();
        if tab != AuxTab::Launcher {
            tabs.order.retain(|t| *t != AuxTab::Launcher);
            tabs.recent.retain(|t| *t != AuxTab::Launcher);
        }
        if !tabs.order.contains(&tab) {
            tabs.order.push(tab);
        }
        tabs.recent.retain(|v| *v != tab);
        tabs.recent.push(tab);
    }

    pub fn clear(&mut self, id: SessionId) {
        self.0.remove(&id);
    }

    pub fn last(&self, id: SessionId) -> Option<AuxTab> {
        self.0.get(&id)?.recent.last().copied()
    }

    fn close(&mut self, id: SessionId, tab: AuxTab) -> Option<AuxTab> {
        let tabs = self.0.get_mut(&id)?;
        tabs.order.retain(|v| *v != tab);
        tabs.recent.retain(|v| *v != tab);
        tabs.recent.last().copied()
    }

    fn visible(&self, id: Option<SessionId>, active: AuxTab, capacity: usize) -> Vec<AuxTab> {
        let Some(tabs) = id.and_then(|id| self.0.get(&id)) else {
            return vec![active];
        };
        let mut chosen = vec![active];
        chosen.extend(
            tabs.recent
                .iter()
                .rev()
                .copied()
                .filter(|v| *v != active)
                .take(capacity.saturating_sub(1)),
        );
        chosen.sort_by_key(|t| tabs.order.iter().position(|v| v == t).unwrap_or(usize::MAX));
        chosen
    }

    fn layout(
        &self,
        session: Option<SessionId>,
        active: AuxTab,
        width: f32,
        scale: f32,
        cluster: bool,
    ) -> TabLayout {
        let order = session
            .and_then(|id| self.0.get(&id))
            .map(|t| t.order.as_slice())
            .unwrap_or_default();
        let count = order.len() + usize::from(!order.contains(&active));
        // Reserve room for new tab, expand and close. Never hide the active panel.
        let available = (width - 98.).max(0.);
        let _ = cluster;
        let (cell, cap) = (112., 136.);
        let cell = cell * scale;
        let overflow = if count > (available / cell).max(1.) as usize {
            48.
        } else {
            0.
        };
        let space = (available - overflow).max(0.);
        let visible = self.visible(session, active, (space / cell).max(1.) as usize);
        let hidden = order
            .iter()
            .copied()
            .filter(|t| !visible.contains(t))
            .collect();
        let tab_width = (space / visible.len() as f32).min(cap * scale);
        TabLayout {
            visible,
            hidden,
            tab_width,
        }
    }
}

struct TabLayout {
    visible: Vec<AuxTab>,
    hidden: Vec<AuxTab>,
    tab_width: f32,
}

impl DesktopApp {
    pub(crate) fn inspector_label(&self, tab: AuxTab) -> (Icon, &'static str) {
        let l = self.lang();
        if tab == AuxTab::Services && self.selected_service().is_some() {
            (Icon::ServiceUnit, l.pick("服务详情", "Service details"))
        } else {
            tab.presentation(l)
        }
    }

    fn activate_panel(&mut self, tab: AuxTab, w: &mut gpui::Window, cx: &mut Context<Self>) {
        self.show_inspector(tab, cx);
        if tab == AuxTab::Browser {
            let address = &self.workspace.native.browser.address;
            w.focus(&address.read(cx).focus_handle_clone(), cx);
        }
    }

    pub(crate) fn workspace_tabs(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let session = self.chat.current_session;
        let TabLayout {
            visible,
            hidden,
            tab_width,
        } = self.workspace.panels.layout(
            session,
            self.aux_tab,
            width,
            p.scale,
            self.cluster().is_some(),
        );
        // Do not steal focus or reopen a closed tab when a write finishes.
        // Keep a direct shortcut if the tab is absent or in the overflow menu.
        let changes = if !visible.contains(&AuxTab::Changes) && self.aux_tab != AuxTab::Output {
            self.changed_paths().len()
        } else {
            0
        };
        let shortcut = changes > 0 && width >= 300.;
        let tab_width = if shortcut {
            let room = width - 98. - if hidden.is_empty() { 0. } else { 48. } - 52.;
            tab_width.min((room / visible.len() as f32).max(0.))
        } else {
            tab_width
        };
        let motion = self.motion_enabled(cx);
        let active_ix = visible.iter().position(|&t| t == self.aux_tab);
        let mut bar = div()
            .relative()
            .flex()
            .flex_1()
            .h_full()
            .min_w(px(0.))
            .items_center()
            .gap(px(2.));
        for &tab in &visible {
            let selected = tab == self.aux_tab;
            let (icon, label) = self.inspector_label(tab);
            let tooltip = if self.cluster().is_some() && Self::server_tab(tab) {
                self.servers
                    .iter()
                    .find(|s| Some(s.id) == self.panel_server())
                    .map_or_else(|| label.to_owned(), |s| format!("{} · {label}", s.name))
            } else {
                label.to_owned()
            };
            bar = bar.child(
                div()
                    .id(format!("panel-tab-{tab:?}"))
                    .w(px(tab_width))
                    .flex_none()
                    .h_full()
                    .relative()
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .tooltip(crate::gpui_chrome::hint(&p, &tooltip))
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .gap(px(5.))
                            .pl(px(8.))
                            .pr(px(if selected { 3. } else { 8. }))
                            .text_size(p.text(12.5))
                            .when(selected, |b| b.font_weight(gpui::FontWeight::MEDIUM))
                            .text_color(if selected { p.fg } else { p.fg_muted })
                            .hover(move |b| b.bg(p.hover))
                            .map(|b| {
                                if tab == AuxTab::Sql {
                                    b.child(self.sql_tab_icon(&p))
                                } else {
                                    b.child(
                                        icon.tinted(14., if selected { p.fg } else { p.fg_muted }),
                                    )
                                }
                            })
                            .child(div().min_w(px(0.)).truncate().child(label))
                            .when(selected, |b| {
                                b.child(
                                    icon_button(&p)
                                        .id("close-active-tab")
                                        .flex_none()
                                        .px(px(4.))
                                        .aria_label(l.pick("关闭当前标签", "Close current tab"))
                                        .tooltip(crate::gpui_chrome::hint(
                                            &p,
                                            l.pick("关闭当前标签", "Close current tab"),
                                        ))
                                        .motion_icon(Icon::Close, 12., p.icon())
                                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                            cx.stop_propagation();
                                            if session != a.chat.current_session || tab != a.aux_tab
                                            {
                                                return;
                                            }
                                            if let Some(id) = session {
                                                if tab == AuxTab::Browser
                                                    && a.close_browser_page(w, cx)
                                                {
                                                    return;
                                                }
                                                if tab == AuxTab::Output {
                                                    a.workspace.evidence = Default::default();
                                                }
                                                if tab == AuxTab::Services {
                                                    a.reset_service_filters(cx);
                                                }
                                                if tab == AuxTab::Logs {
                                                    a.workspace.logs.forget(id);
                                                }
                                                if let Some(next) =
                                                    a.workspace.panels.close(id, tab)
                                                {
                                                    a.show_inspector(next, cx);
                                                    return;
                                                }
                                            }
                                            a.workspace.expanded = false;
                                            a.config.ui.right_panel_visible = false;
                                            a.persist_config();
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .on_click(
                        cx.listener(move |a, _: &ClickEvent, w, cx| a.activate_panel(tab, w, cx)),
                    ),
            );
        }
        if let Some(ix) = active_ix {
            let indicator_left = ix as f32 * (tab_width + 2.) + 8.;
            let indicator_w = (tab_width - 16.).max(20.);
            bar = bar.child(rust_ops_ui::motion::SlidingUnderline::new(
                "inspector-tab-underline",
                indicator_left,
                indicator_w,
                p.accent,
                motion,
            ));
        }
        if shortcut {
            let server = self.panel_server();
            let label = l.pick("文件变更", "File changes");
            bar = bar.child(
                icon_button(&p)
                    .id("panel-changes")
                    .flex_none()
                    .w(px(48.))
                    .px(px(3.))
                    .gap(px(4.))
                    .justify_center()
                    .rounded(px(6.))
                    .bg(p.surface2)
                    .text_size(p.text(12.))
                    .aria_label(label)
                    .tooltip(crate::gpui_chrome::hint(&p, label))
                    .motion_icon(Icon::Diff, 14., p.icon())
                    .child(changes.to_string())
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        if a.chat.current_session == session && a.panel_server() == server {
                            a.show_inspector(AuxTab::Changes, cx)
                        }
                    })),
            );
        }
        if !hidden.is_empty() {
            let label = l.pick("切换其他已打开的标签", "Switch to another open tab");
            let more = hidden.clone();
            bar = bar.child(
                icon_button(&p)
                    .id("hidden-panel-tabs")
                    .flex_none()
                    .px(px(6.))
                    .gap(px(4.))
                    .rounded(px(6.))
                    .text_size(p.text(12.))
                    .bg(p.surface2)
                    .aria_label(label)
                    .tooltip(crate::gpui_chrome::hint(&p, label))
                    .child(more.len().to_string())
                    .child(Icon::Down.symbol(12., p.fg_muted))
                    .on_click(cx.listener(move |app, _: &ClickEvent, w, cx| {
                        if app.chat.current_session == session {
                            app.hidden_tabs_menu(&more, w.mouse_position(), cx);
                        }
                    })),
            );
        }
        bar = bar
            .child(
                icon_button(&p)
                    .id("pane-menu")
                    .flex_none()
                    .size(px(26.))
                    .px(px(0.))
                    .justify_center()
                    .rounded(px(6.))
                    .motion_icon(Icon::Plus, 14., p.icon())
                    .aria_label(l.pick("新标签页", "New tab"))
                    .tooltip(crate::gpui_chrome::hint(&p, l.pick("新标签页", "New tab")))
                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                        let input = a.workspace.native.launch_query.clone();
                        input.update(cx, |i, cx| i.reset_text(cx));
                        a.show_inspector(AuxTab::Launcher, cx);
                        w.focus(&input.read(cx).focus_handle_clone(), cx);
                    })),
            )
            .child(div().flex_1());
        bar.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AuxTab::*;
    #[test]
    fn overflow_preserves_tab_order_and_does_not_mix_sessions() {
        let mut panels = OpenPanels::default();
        let a = SessionId::new();
        let b = SessionId::new();
        for tab in [Files, Terminal, Browser, Monitor, Logs] {
            panels.show(a, tab);
        }
        panels.show(b, Sql);
        for scale in [0.85, 1., 1.35] {
            let small = panels.layout(Some(a), Logs, 300., scale, false);
            assert_eq!(small.visible, [Logs]);
            assert_eq!(small.hidden, [Files, Terminal, Browser, Monitor]);
            assert!(panels
                .layout(Some(a), Logs, 1200., scale, false)
                .hidden
                .is_empty());
            assert!(panels
                .layout(Some(b), Sql, 300., scale, false)
                .hidden
                .is_empty());
        }
        panels.show(a, Browser);
        let tabs = panels.layout(Some(a), Browser, 420., 1., false);
        assert_eq!(tabs.visible, [Browser, Logs]);
        assert_eq!(tabs.hidden, [Files, Terminal, Monitor]);
    }

    #[test]
    fn cluster_tools_stay_compact_and_preserve_the_active_tab() {
        let id = SessionId::new();
        let mut panels = OpenPanels::default();
        panels.show(id, Files);
        let normal = panels.layout(Some(id), Files, 380., 1., false);
        let cluster = panels.layout(Some(id), Files, 380., 1., true);
        assert_eq!(cluster.tab_width, normal.tab_width);
        panels.show(id, Terminal);
        let narrow = panels.layout(Some(id), Terminal, 240., 1.35, true);
        assert_eq!(narrow.visible, [Terminal]);
        assert_eq!(narrow.hidden, [Files]);
        assert!(narrow.tab_width <= 240. - 98. - 48.);
    }

    #[test]
    fn opened_panels_follow_the_chat_and_keep_the_active_view_at_narrow_widths() {
        let mut panels = OpenPanels::default();
        let (a, b) = (SessionId::new(), SessionId::new());
        for tab in [Files, Terminal, Monitor, Files] {
            panels.show(a, tab);
        }
        panels.show(b, Sql);
        assert_eq!(panels.visible(Some(a), Files, 1), [Files]);
        assert_eq!(
            panels.visible(Some(a), Files, 3),
            [Files, Terminal, Monitor]
        );
        assert_eq!(panels.visible(Some(a), Files, 2), [Files, Monitor]);
        assert_eq!(panels.close(a, Files), Some(Monitor));
        assert_eq!(panels.last(b), Some(Sql));
        panels.clear(a);
        assert_eq!(panels.last(a), None);
        assert_eq!(panels.close(b, Sql), None);
    }
}

pub(crate) const WORKSPACE_TOOLS: [AuxTab; 11] = [
    AuxTab::Overview,
    AuxTab::Terminal,
    AuxTab::Files,
    AuxTab::Changes,
    AuxTab::Output,
    AuxTab::Monitor,
    AuxTab::Services,
    AuxTab::Docker,
    AuxTab::Sql,
    AuxTab::Logs,
    AuxTab::Browser,
];

const COMMON: [AuxTab; 12] = [
    AuxTab::Terminal,
    AuxTab::Files,
    AuxTab::Browser,
    AuxTab::Logs,
    AuxTab::Changes,
    AuxTab::Output,
    AuxTab::Monitor,
    AuxTab::Services,
    AuxTab::Docker,
    AuxTab::Sql,
    AuxTab::Attachments,
    AuxTab::Access,
];

fn web_input(s: &str) -> bool {
    ["http://", "https://", "www."].iter().any(|prefix| {
        s.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    })
}

// Bare hosts are a fallback. A loaded remote file such as "site.conf" must
// still be discoverable without unexpectedly sending its name to a browser.
fn bare_host(s: &str) -> bool {
    const FILE_SUFFIXES: &[&str] = &[
        "yaml", "yml", "conf", "ini", "toml", "json", "env", "log", "xml", "txt", "csv", "html",
        "css", "js", "zip", "tar", "gz", "sql", "pem", "key", "sh", "md", "bak",
    ];
    if s.starts_with(['/', '.'])
        || s.contains(['@', '\\'])
        || s.contains(char::is_whitespace)
        || s.contains("://")
    {
        return false;
    }
    let Ok(url) = url::Url::parse(&format!("https://{s}")) else {
        return false;
    };
    match url.host() {
        Some(url::Host::Domain(name)) => {
            name == "localhost"
                || name.rsplit_once('.').is_some_and(|(host, tld)| {
                    !host.is_empty()
                        && !FILE_SUFFIXES.contains(&tld)
                        && tld.len() >= 2
                        && (tld.starts_with("xn--") || tld.bytes().all(|c| c.is_ascii_alphabetic()))
                })
        }
        Some(url::Host::Ipv4(_)) => s.contains('.'),
        Some(url::Host::Ipv6(_)) => true,
        None => false,
    }
}

impl DesktopApp {
    fn launch_files(&self, query: &str) -> Vec<String> {
        let files = &self.workspace.files;
        if query.is_empty()
            || files.pending
            || files.target.is_none()
            || files.target != self.file_target()
        {
            return vec![];
        }
        let q = query.to_lowercase();
        files
            .entries
            .iter()
            .filter(|f| {
                if q.is_ascii() {
                    f.name
                        .as_bytes()
                        .windows(q.len())
                        .any(|part| part.eq_ignore_ascii_case(q.as_bytes()))
                } else {
                    f.name.to_lowercase().contains(&q)
                }
            })
            .take(6)
            .map(|f| f.path.clone())
            .collect()
    }
    pub(crate) fn submit_launcher(&mut self, w: &mut gpui::Window, cx: &mut Context<Self>) {
        let query = self.workspace.native.launch_query.read(cx).text();
        let text = query.trim();
        if text.is_empty() {
            return;
        }
        if text.starts_with('/') {
            self.reveal_reply_path(text, cx);
        } else if web_input(text) {
            self.open_web_page(text, w, cx);
        } else {
            let paths = self.launch_files(text);
            if let [path] = paths.as_slice() {
                self.reveal_reply_path(path, cx);
            } else if paths.is_empty() && bare_host(text) {
                self.open_web_page(text, w, cx);
            } else if paths.is_empty() {
                self.notify_error(self.lang().pick(
                    "请从当前目录选择文件，或输入绝对路径、完整网址。",
                    "Choose a file, an absolute path or a full URL.",
                ));
            }
        }
    }
    pub(crate) fn launcher(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let input = &self.workspace.native.launch_query;
        let query = input.read(cx).text();
        let text = if self.workspace.native.launch_search.is_some() {
            ""
        } else {
            query.trim()
        };
        let mut body = div()
            .w_full()
            .min_h_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(14.))
            .px(px(5.))
            .pt(px(24.))
            .pb(px(16.))
            .child(
                crate::browser::address_field(input, cx)
                    .w_full()
                    .rounded_full()
                    .border_1()
                    .border_color(p.hairline)
                    .bg(p.surface1)
                    .shadow_sm()
                    .px(px(14.))
                    .h(px(44.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(Icon::Search.symbol(16., p.fg_muted))
                    .child(div().flex_1().min_w(px(0.)).child(input.clone())),
            );
        if !text.is_empty() {
            let direct = web_input(text) || text.starts_with('/');
            let paths = if direct {
                Vec::new()
            } else {
                self.launch_files(text)
            };
            if direct || (paths.is_empty() && bare_host(text)) {
                body = body.child(
                    rust_ops_ui::widgets::button(&p, rust_ops_ui::widgets::ButtonKind::Secondary)
                        .id("launch-go")
                        .child(if text.starts_with('/') {
                            l.pick("定位远程文件", "Locate remote file")
                        } else {
                            l.pick("打开网页", "Open web page")
                        })
                        .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.submit_launcher(w, cx))),
                );
            } else {
                if paths.is_empty() {
                    body = body.child(div().text_size(p.text(12.)).text_color(p.fg_muted).child(
                        l.pick(
                            "当前已加载目录无匹配。也可输入绝对路径或 https:// 网址。",
                            "No match in the loaded folder. Try an absolute path or https:// URL.",
                        ),
                    ));
                }
                let owner = self.file_target();
                let generation = self.workspace.files.generation;
                for (i, path) in paths.into_iter().enumerate() {
                    body = body.child(
                        div()
                            .id(format!("launch-path-{i}"))
                            .w_full()
                            .truncate()
                            .rounded_md()
                            .cursor_pointer()
                            .p(px(6.))
                            .hover(move |d| d.bg(p.hover))
                            .child(path.clone())
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                if owner == a.file_target()
                                    && generation == a.workspace.files.generation
                                {
                                    a.reveal_reply_path(&path, cx)
                                }
                            })),
                    );
                }
            }
        }
        body = body.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .mt(px(6.))
                .text_color(p.fg_muted)
                .child(l.pick("常用", "Quick access"))
                .child(
                    icon_button(&p)
                        .id("launch-more")
                        .aria_label(l.pick("更多工具", "More tools"))
                        .motion_icon(Icon::More, 16., p.icon())
                        .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                            a.workspace_menu_at(w.mouse_position(), cx)
                        })),
                ),
        );
        let mut cards = div().flex().flex_col().gap(px(8.));
        for group in COMMON.chunks(2) {
            let mut row = div().flex().w_full().gap(px(8.));
            for &tab in group {
                let (icon, label) = tab.presentation(l);
                row = row.child(
                    div()
                        .id(format!("launch-{tab:?}"))
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .items_start()
                        .justify_center()
                        .gap(px(9.))
                        .rounded(px(14.))
                        .p(px(15.))
                        .min_h(px(84.))
                        .bg(p.surface2)
                        .text_size(p.text(13.))
                        .cursor_pointer()
                        .hover(move |d| d.bg(p.hover))
                        .active(move |d| d.bg(p.accent_soft))
                        .child(icon.symbol(16., p.fg))
                        .child(label)
                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                            a.activate_panel(tab, w, cx)
                        })),
                );
            }
            cards = cards.child(row);
        }
        body.child(cards).into_any_element()
    }
}

#[test]
fn gpui_launcher_replaces_only_the_start_page() {
    let mut panels = OpenPanels::default();
    let id = SessionId::new();
    for tab in [
        AuxTab::Files,
        AuxTab::Launcher,
        AuxTab::Launcher,
        AuxTab::Terminal,
    ] {
        panels.show(id, tab);
    }
    assert_eq!(
        panels.visible(Some(id), AuxTab::Terminal, 3),
        [AuxTab::Files, AuxTab::Terminal]
    );
    assert_eq!(panels.close(id, AuxTab::Terminal), Some(AuxTab::Files));
    assert!(web_input("https://example.org"));
    assert!(!web_input("config.yaml"));
}

#[test]
fn changes_output_monitor_and_logs_are_distinct_in_both_tool_lists() {
    for tools in [COMMON.as_slice(), WORKSPACE_TOOLS.as_slice()] {
        for tab in [
            AuxTab::Monitor,
            AuxTab::Logs,
            AuxTab::Changes,
            AuxTab::Output,
        ] {
            assert_eq!(tools.iter().filter(|&&item| item == tab).count(), 1);
        }
    }
}

#[test]
fn gpui_launcher_tools_return_to_previous_tab() {
    let mut panels = OpenPanels::default();
    let id = SessionId::new();
    panels.show(id, AuxTab::Files);
    for tab in [
        AuxTab::Attachments,
        AuxTab::Access,
        AuxTab::Changes,
        AuxTab::Output,
        AuxTab::Monitor,
        AuxTab::Services,
    ] {
        assert!(COMMON.contains(&tab));
        panels.show(id, AuxTab::Launcher);
        panels.show(id, tab);
        assert_eq!(panels.visible(Some(id), tab, 3), [AuxTab::Files, tab]);
        assert_eq!(panels.close(id, tab), Some(AuxTab::Files));
    }
}

#[test]
fn launcher_recognizes_domains_and_keeps_local_paths_and_commands_out() {
    for host in [
        "example.com",
        "dev.example.org:8000/page",
        "127.0.0.1:3000",
        "localhost:8080",
        "[::1]:8080",
        "例子.测试",
    ] {
        assert!(bare_host(host), "{host}");
    }
    for input in [
        "",
        "README",
        "config.yaml",
        "site.conf",
        "index.html",
        ".env",
        "/etc/site.conf",
        "file:///tmp/example.com",
        "user@example.org",
        "example.com a",
        "100",
        "javascript:alert(1)",
    ] {
        assert!(!bare_host(input), "{input}");
    }
}
