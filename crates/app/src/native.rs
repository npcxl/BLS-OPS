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
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(3.))
            .mt(px(2.))
            .mb(px(15.))
            .child(
                div()
                    .id("new-chat")
                    .flex()
                    .items_center()
                    .h(px(32.))
                    .px(px(10.))
                    .mx(px(2.))
                    .mb(px(2.))
                    .gap(px(8.))
                    .rounded(px(9.))
                    .bg(p.content)
                    .border_1()
                    .border_color(p.hairline)
                    .shadow_sm()
                    .cursor_pointer()
                    .hover(move |s| s.border_color(p.line_strong))
                    .active(move |s| s.bg(p.active))
                    .child(Icon::Plus.tinted(15., p.fg_muted))
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(p.text(13.))
                    .child(l.pick("新建对话", "New chat"))
                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.new_chat(w, cx))),
            );
        for (key, icon, page, label) in [
            (
                "automations",
                Icon::Clock,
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
                    .h(px(32.))
                    .items_center()
                    .rounded(px(8.))
                    .px(px(11.))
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
                                .text_size(p.text(11.))
                                .text_color(p.fg_subtle)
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
