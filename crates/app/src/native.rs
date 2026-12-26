//! Work is the only Windows entry point. Tool targets follow the active conversation.
use crate::{
    browser::Browser,
    data_tools::DataTools,
    gpui_app::DesktopApp,
    operations::{Jobs, Page},
    terminal::Terminals,
};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, FontWeight, Window};
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    theme::OpsPalette,
    widgets::icon_button,
};

pub(crate) struct Native {
    pub git: crate::work_git::Form,
    pub updates: crate::work_update::Updates,
    pub alerts: crate::alerts::Alerts,
    pub health: crate::reconnect::Health,
    pub catalog: crate::catalog::Catalog,
    pub approvals: crate::approval::Inbox,
    pub page: Option<Page>,
    pub terminals: Terminals,
    pub data: DataTools,
    pub jobs: Jobs,
    pub browser: Browser,
}
impl Native {
    pub fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        Self {
            git: crate::work_git::Form::new(p, cx),
            updates: Default::default(),
            alerts: crate::alerts::Alerts::new(p, cx),
            health: Default::default(),
            catalog: Default::default(),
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
        let target = self.file_target();
        if self.workspace.service_owner != target {
            self.workspace.service_owner = target;
            self.reset_service_filters(cx);
        }
        self.restore_chat_focus(w, cx);
        self.sync_connected_send(w, cx);
        self.sync_file_send(w, cx);
        self.sync_pending(w, cx);
        self.init_job_loop(cx);
        self.sync_browser(w);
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
            .mt(px(14.))
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(3.))
            .mb(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(9.))
                    .h(px(39.))
                    .child(
                        icon_button(&p)
                            .id("new-chat")
                            .text_size(p.text(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(l.pick("新聊天", "New chat"))
                            .motion_icon(Icon::Compose, 15., p.icon())
                            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.new_chat(w, cx))),
                    )
                    .child(
                        icon_button(&p)
                            .id("toggle-sidebar")
                            .motion_icon(Icon::LeftPanel, 14., p.icon())
                            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                a.execute_command(
                                    crate::gpui_commands::CommandAction::ToggleSidebar,
                                    w,
                                    cx,
                                )
                            })),
                    ),
            );
        for (key, icon, page, label) in [
            (
                "automations",
                Icon::Tasks,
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
            let count = self.workspace.native.jobs.count(page);
            top = top.child(
                div()
                    .id(key)
                    .flex()
                    .h(px(35.))
                    .items_center()
                    .rounded(px(8.))
                    .px(px(12.))
                    .gap(px(9.))
                    .cursor_pointer()
                    .when(self.workspace.native.page == Some(page), |el| {
                        el.bg(p.active)
                    })
                    .hover(move |el| el.bg(p.hover))
                    .motion_icon(icon, 15., p.icon())
                    .child(div().flex_1().child(label))
                    .when(count > 0, |b| {
                        b.child(
                            div()
                                .rounded_full()
                                .text_size(p.text(11.))
                                .px(px(7.))
                                .py(px(2.))
                                .bg(p.hover)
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
