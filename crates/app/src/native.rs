//! Work is the only Windows entry point. Tool targets follow the active conversation.
use crate::{
    browser::Browser,
    data_tools::DataTools,
    gpui_app::DesktopApp,
    operations::{Jobs, Page},
    terminal::Terminals,
};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, Window};
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    theme::OpsPalette,
};

pub(crate) struct Native {
    pub opskey: crate::opskey::Vault,
    pub git: crate::work_git::Form,
    pub updates: crate::work_update::Updates,
    pub alerts: crate::alerts::Alerts,
    pub health: crate::reconnect::Health,
    pub catalog: crate::catalog::Catalog,
    pub cluster: crate::cluster::Selection,
    pub approvals: crate::approval::Inbox,
    pub page: Option<Page>,
    pub terminals: Terminals,
    pub data: DataTools,
    pub jobs: Jobs,
    pub browser: Browser,
    pub launch_search: Option<gpui::Task<()>>,
    pub launch_query: gpui::Entity<rust_ops_ui::text_input::TextInput>,
}
impl Native {
    pub fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        use rust_ops_ui::text_input::{TextInput, TextInputEvent};
        let launch_query = cx.new(|cx| {
            TextInput::new(
                "搜索当前目录、输入路径或 URL",
                false,
                p.fg.into(),
                p.text(13.),
                cx,
            )
        });
        cx.subscribe(
            &launch_query,
            |app, _, event: &TextInputEvent, cx| match event {
                TextInputEvent::Submit => cx.dispatch_action(&crate::gpui_app::SubmitInput),
                TextInputEvent::Changed => {
                    // TextInput paints keystrokes itself. Coalesce directory searches
                    // and workbench updates, but submit always reads the live text.
                    app.workspace.native.launch_search = Some(cx.spawn(async move |weak, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(110))
                            .await;
                        let _ = weak.update(cx, |app, cx| {
                            app.workspace.native.launch_search = None;
                            if app.aux_tab == crate::gpui_app::AuxTab::Launcher {
                                cx.notify();
                            }
                        });
                    }));
                }
            },
        )
        .detach();
        Self {
            launch_search: None,
            launch_query,
            opskey: crate::opskey::Vault::new(p, cx),
            git: crate::work_git::Form::new(p, cx),
            updates: Default::default(),
            alerts: crate::alerts::Alerts::new(p, cx),
            health: Default::default(),
            catalog: Default::default(),
            cluster: Default::default(),
            approvals: crate::approval::Inbox::new(cx),
            page: None,
            terminals: Terminals::default(),
            data: DataTools::new(p, cx),
            jobs: Jobs::new(p, cx),
            browser: Browser::new(p, cx),
        }
    }
}
impl DesktopApp {
    pub(crate) fn sync_native(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.flush_usage();
        // An SSH transition invalidates live controls in invalidate_samples, not
        // the row selected in the conversation. Preserve it for the reconnect.
        let target = self.chat.current_session.zip(self.selected_server);
        if self.workspace.service_owner != target {
            self.workspace.service_owner = target;
            self.reset_service_filters(cx);
        }
        self.restore_chat_focus(w, cx);
        self.sync_connected_send(w, cx);
        self.sync_file_send(w, cx);
        self.sync_pending(w, cx);
        self.init_job_loop(cx);
        self.sync_browser(w, cx);
        self.init_editor(w, cx);
    }
    pub(crate) fn return_to_chat(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.workspace.native.page = None;
        self.leave_page(w, cx);
        cx.notify()
    }
    pub(crate) fn sidebar_navigation(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let mut top = div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(2.))
            .mt(px(2.))
            .mb(px(10.))
            .child(
                div()
                    .id("new-chat")
                    .flex()
                    .items_center()
                    .h(px(36.))
                    .px(px(10.))
                    .mb(px(5.))
                    .gap(px(8.))
                    .rounded(px(8.))
                    .bg(p.surface1)
                    .border_1()
                    .border_color(p.line)
                    .cursor_pointer()
                    .hover(move |s| s.border_color(p.line_strong).bg(p.surface1))
                    .active(move |s| s.bg(p.active))
                    .motion_icon(
                        Icon::Plus,
                        16.,
                        rust_ops_ui::icons::IconInk::solid(p.accent),
                    )
                    .text_size(p.text(13.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(p.fg)
                    .child(l.pick("新建对话", "New chat"))
                    .child(div().flex_1())
                    .child(
                        div()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(6.))
                            .bg(p.surface2)
                            .text_color(p.fg_subtle)
                            .text_size(p.text(10.5))
                            .child(rust_ops_ui::theme::shortcut_label("ctrl-n")),
                    )
                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.new_chat(w, cx))),
            );
        for (key, icon, page, label) in [
            (
                "automations",
                Icon::CalendarClock,
                Page::Automation,
                l.pick("自动化任务", "Automations"),
            ),
            (
                "security",
                Icon::Shield,
                Page::Security,
                l.pick("安全中心", "Security"),
            ),
        ] {
            let active = self.workspace.native.page == Some(page);
            let count = self.workspace.native.jobs.count(page);
            top = top.child(
                div()
                    .id(key)
                    .relative()
                    .flex()
                    .h(px(32.))
                    .items_center()
                    .rounded(px(8.))
                    .px(px(10.))
                    .gap(px(9.))
                    .text_size(p.text(13.))
                    .text_color(if active { p.fg } else { p.fg_muted })
                    .when(active, |el| {
                        el.bg(p.active).font_weight(gpui::FontWeight::MEDIUM)
                    })
                    .cursor_pointer()
                    .hover(move |el| {
                        el.bg(if active { p.active } else { p.hover })
                            .text_color(p.fg)
                    })
                    .motion_icon(icon, 16., p.nav_icon(active))
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .when(count > 0, |b| {
                        b.child(
                            div()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded_full()
                                .bg(p.fg.opacity(0.06))
                                .text_size(p.text(11.))
                                .text_color(p.fg_muted)
                                .child(count.to_string()),
                        )
                    })
                    .on_click(cx.listener(move |app, _: &ClickEvent, w, cx| {
                        app.workspace.native.jobs.editing = None;
                        app.workspace.native.page = if app.workspace.native.page == Some(page) {
                            app.focus_composer(w, cx);
                            None
                        } else {
                            Some(page)
                        };
                        cx.notify()
                    })),
            )
        }
        top.into_any_element()
    }
}
