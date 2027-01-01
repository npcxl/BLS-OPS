//! Management routes share a sidebar and consistent detail rows.
use crate::{
    gpui_app::{AuxTab, DesktopApp, SettingsTab},
    gpui_panels::{meta_line, section_label},
};
use gpui::{div, prelude::*, px, ClickEvent, Context, Div, FontWeight};
use rust_ops_ui::{
    icons::Icon,
    theme::{Language, OpsPalette},
    widgets::{button, ButtonKind},
};
use SettingsTab::*;

impl SettingsTab {
    pub(crate) fn label(self, l: Language) -> &'static str {
        match self {
            Skills => l.pick("技能", "Skills"),
            Workflow => l.pick("策略与用量", "Agent & usage"),
            TerminalFiles => l.pick("终端与远程文件", "Terminal & files"),
            Rules => l.pick("命令与路径规则", "Command & path rules"),
            Network => l.pick("网络与代理", "Network & proxy"),
            OpsKey => "OPSKey",
            Git => l.pick("Git 密钥", "Git credentials"),
            Shortcuts => l.pick("快捷键", "Shortcuts"),
            Memory => l.pick("已保存的记忆", "Saved memories"),
            MemoryOptions => l.pick("记忆设置", "Memory settings"),
            Market => l.pick("MCP 市场", "MCP marketplace"),
            Connections => l.pick("MCP 连接", "MCP connections"),
            Access => l.pick("执行权限", "Execution permissions"),
            External => l.pick("外部工具", "External tools"),
            Scope => l.pick("应用范围", "Scope"),
            DataDeletion => l.pick("数据删除与诊断", "Delete data & diagnostics"),
            Recovery => l.pick("恢复与备份", "Recovery & backups"),
            Model => l.pick("模型与供应商", "Models & providers"),
            Conversation => l.pick("对话与上下文", "Chat & context"),
            Execution => l.pick("执行与计划", "Execution & plans"),
            Notifications => l.pick("通知", "Notifications"),
            Appearance => l.pick("界面", "Interface"),
            Release => l.pick("版本更新", "Updates"),
            About => l.pick("关于", "About"),
        }
    }
    pub(crate) fn icon(self) -> Icon {
        match self {
            TerminalFiles => Icon::Terminal,
            Workflow => Icon::Workflow,
            Skills => Icon::Sparkles,
            Network => Icon::Proxy,
            Rules => Icon::Scale,
            OpsKey => Icon::KeyRound,
            Git => Icon::Git,
            Shortcuts => Icon::Keyboard,
            Memory => Icon::Memory,
            MemoryOptions => Icon::Settings,
            Market => Icon::Modules,
            Connections | External => Icon::Plug,
            Access => Icon::ShieldAlert,
            Scope => Icon::Server,
            DataDeletion => Icon::Trash,
            Recovery => Icon::Archive,
            Model => Icon::Model,
            Conversation => Icon::Chat,
            Execution => Icon::Compass,
            Notifications => Icon::Bell,
            Appearance => Icon::Palette,
            Release => Icon::ArrowUpCircle,
            About => Icon::Info,
        }
    }
}

pub(crate) fn note(p: &OpsPalette, text: impl Into<String>) -> Div {
    div()
        .text_size(p.text(13.))
        .line_height(gpui::relative(1.55))
        .text_color(p.fg_subtle)
        .child(text.into())
}

pub(crate) fn switch(
    p: &OpsPalette,
    id: &'static str,
    title: &str,
    help: &str,
    enabled: bool,
) -> gpui::Stateful<Div> {
    let glyph = match id {
        "interface-motion" => Some(Icon::Motion),
        "desktop_notifications" | "hide_banners" => {
            Some(if enabled { Icon::Bell } else { Icon::BellOff })
        }
        "mute_notifications" => Some(if enabled {
            Icon::Volume2
        } else {
            Icon::VolumeX
        }),
        _ => None,
    };
    div()
        .id(id)
        .role(gpui::Role::Switch)
        .aria_toggled(if enabled {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
        .aria_label(title.to_owned())
        .active(|s| s.opacity(0.68))
        .hover(move |s| s.bg(p.fg.opacity(0.026)))
        .w_full()
        .flex()
        .items_center()
        .gap(px(20.))
        .py(px(15.))
        .border_b_1()
        .border_color(p.hairline)
        .cursor_pointer()
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(p.text(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .when_some(glyph, |row, icon| row.child(icon.tinted(15., p.fg_muted)))
                        .child(title.to_owned()),
                )
                .when(!help.is_empty(), |label| label.child(note(p, help))),
        )
        .child(rust_ops_ui::motion::AnimatedSwitch::new(
            format!("toggle-switch-{id}"),
            enabled,
            p,
            true,
        ))
}

impl DesktopApp {
    pub(crate) fn select_management_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        if self.deletion.busy {
            return;
        }
        if tab != self.settings_tab {
            self.workspace.native.opskey.reset(cx);
            self.deletion = Default::default();
        }
        self.workspace.work.binding = None;
        self.settings_tab = tab;
        if matches!(tab, Rules | Workflow | Network | Skills) {
            self.load_work_fields(cx);
        }
        if tab == Notifications {
            self.workspace.notices.mark_read();
        }
        self.workspace.memory.removing = None;
        if tab == Memory {
            self.load_memories(cx);
        }
        if tab == OpsKey || tab == Connections || tab == Market || tab == External || tab == Access
        {
            self.load_connections(cx);
        }
        cx.notify();
    }

    pub(crate) fn settings_detail(&self, tab: SettingsTab, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let ui = &self.config.ui;
        let base = div().flex().flex_col().gap(px(12.)).w_full();
        let open = |label: &str, id: &'static str, tab: AuxTab| {
            let (icon, _) = tab.presentation(l);
            div()
                .id(id)
                .w_full()
                .min_h(px(44.))
                .px(px(10.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .gap(px(10.))
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover))
                .child(icon.tinted(16., p.fg_muted))
                .child(
                    div()
                        .flex_1()
                        .text_size(p.text(13.))
                        .text_color(p.fg)
                        .child(label.to_owned()),
                )
                .child(Icon::Next.tinted(14., p.fg_muted))
                .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                    this.leave_page(w, cx);
                    this.workspace.expanded = false;
                    this.show_inspector(tab, cx);
                }))
        };
        macro_rules! preference {
            ($field:ident,$title:expr,$help:expr) => {
                switch(&p, stringify!($field), $title, $help, !ui.$field).on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.config.ui.$field = !this.config.ui.$field;
                        this.persist_config();
                        cx.notify();
                    },
                ))
            };
        }
        match tab {
            Conversation => {
                let context = self.chat.current_session.map(|id| {
                    let enabled = !ui.single_turn.contains(&id);
                    let help = l.pick(
                        "关闭后，当前对话只发送本条消息。",
                        "When off, only the latest message is sent in this chat.",
                    );
                    switch(&p, "include-history", l.pick("使用当前会话上下文", "Include chat history"), help, enabled)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if !this.config.ui.single_turn.remove(&id) {
                                this.config.ui.single_turn.insert(id);
                            }
                            this.persist_config();
                            cx.notify();
                        }))
                });
                base.children(context)
                    .child(self.work_send_option(cx))
                    .child(preference!(hide_suggestions,
                        l.pick("首页快捷提问", "Welcome suggestions"),
                        l.pick("在输入框下显示常用任务。", "Show common tasks below the composer.")))
                    .child(preference!(hide_timestamps,
                        l.pick("回复时间", "Reply timestamps"),
                        l.pick("在模型名称旁显示回复时间。", "Display the time next to the model name.")))
            }
            Execution => base
                .child(self.auto_connect_switch(cx))
                .child(preference!(compact_steps,
                    l.pick("展开执行输出","Show step output"),
                    l.pick("收起后仍保留步骤状态，完整结果可在执行输出中查看。",
                       "Keep status visible and read the results in the output panel.")))
                .child(div().w_full().mt(px(6.)).flex().flex_col().gap(px(4.))
                    .child(note(&p,l.pick("在右侧面板打开","Open in side panel")))
                    .child(open(l.pick("执行输出","Execution output"),"see-steps",AuxTab::Output))
                    .child(open(l.pick("后台任务","Background tasks"),"see-tasks",AuxTab::Tasks))),
            Notifications => self.notification_settings(cx),
            MemoryOptions => base
                .child(preference!(disable_chat_recall,
                    l.pick("自动引用对话记忆","Recall chat notes"),
                    l.pick("说「加入记忆」保存。仅把少量相关内容发给当前模型，服务器记忆仅在该服务器上引用。","Say “Remember …” to save. Only relevant excerpts go to the model. Server notes stay scoped to their server.")))
                .child(preference!(disable_recovery_memory,
                    l.pick("操作自动纠错","Learn from successful retries"),
                    l.pick("同一服务器 30 天内优先参考已核实的只读排查方法。关闭后，新对话请求停止读取和保存，已有记录可手动删除。",
                        "Use verified read-only methods on the same server for 30 days. Disabling stops recall and learning for new requests. Saved entries can be deleted.")))
                .child(preference!(hide_memory_preview,
                    l.pick("显示记忆内容预览","Show memory previews"),
                    l.pick("关闭后列表只显示标题。",
                       "Turn off to show only titles in the list.")))
                .child(note(&p,
                    l.pick("自动纠错只保存方法类型，不保存命令和输出。从设置添加的记忆仍需选择「插入对话」。",
                       "Automatic corrections store method types only. Manual notes still require Insert into chat."))),
            Recovery => base
                .child(section_label(&p,
                    l.pick("远程文件","Remote files")))
                .child(note(&p,
                    l.pick("查看当前会话的草稿、差异和备份路径。",
                       "See drafts, diffs and available backup paths for this chat.")))
                .child(open(l.pick("文件变更","File changes"),"recovery-changes",AuxTab::Changes)),
            External => base
                .child(note(&p,
                    l.pick("可管理 HTTP 与本地 MCP 服务。会话按需查找工具，调用前需要确认。",
                       "Manage HTTP and local MCP services. Tool use requires confirmation.")))
                .child(div().flex().child(button(&p,ButtonKind::Secondary).id("connections-link").child(l.pick("查看本地连接","View local connections"))
                    .on_click(cx.listener(|this,_:&ClickEvent,_,cx|this.select_management_tab(Connections,cx)))))
                ,
            TerminalFiles=>self.terminal_settings(cx),
            Workflow|Network|Rules|Skills=>self.workflow_page(tab,cx),
            OpsKey=>self.opskey_page(cx),
            Git=>base.child(self.git_settings(cx)),
            Scope => base
                .child(meta_line(&p,
                    l.pick("当前任务","Task"),crate::display::session_title(l,&self.chat.current_title)))
                .child(meta_line(&p,
                    l.pick("服务器","Server"),self.servers.iter().find(|s|Some(s.id)==self.selected_server)
                    .map(|s|format!("{} · {}",s.name,s.host)).unwrap_or_else(||l.pick("未关联","None").into())))
                .child(meta_line(&p,
                    l.pick("Agent 权限","Agent access"),
                    self.access_label().into()))
                .child(open(l.pick("服务器详情","Server details"),"scope-server",AuxTab::Server)),
            Release => base
                .child(meta_line(&p,
                    l.pick("当前版本","Installed version"),env!("CARGO_PKG_VERSION").to_string()))
                .child(self.update_controls(cx))
                .when(!self.workspace.native.updates.available(), |page| page.child(release_notes(&p,l))),
            _ => base,
        }
    }
}

fn release_notes(p: &OpsPalette, l: Language) -> Div {
    let source = include_str!("../WINDOWS_NOTES.md");
    let section = source.split("## English").collect::<Vec<_>>();
    let body = section
        .get(usize::from(l == Language::En))
        .copied()
        .unwrap_or("")
        .trim_start_matches("## 中文")
        .trim();
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(note(
            p,
            l.pick("当前版本更新说明", "Installed release notes"),
        ))
        .child(rust_ops_ui::markdown_gpui::markdown_view(p, body))
}
