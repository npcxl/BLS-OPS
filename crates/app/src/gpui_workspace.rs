//! Workspace state and session-scoped draft controls.
use crate::{gpui_app::DesktopApp, gpui_inspector::FilesState, gpui_picker::Picker};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, Entity};
use rust_ops_common::ids::{ServerId, SessionId};
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    text_input::{TextInput, TextInputEvent},
    theme::OpsPalette,
    widgets::icon_button,
};
use std::{collections::HashMap, io::Read};

pub(crate) const GUTTER: f32 = 8.;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum TaskGroup {
    Server(ServerId),
    Database(uuid::Uuid),
    Local,
}

/// Per-card view state, shared with the right panel when opening a snapshot.
#[derive(Default, Clone)]
pub(crate) struct ServicePage {
    pub kind: String,
    pub status: String,
    pub expanded: bool,
}

/// Logical pixels. The window already handles DPI scaling.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Reading {
    pub max: f32,
    pub inset: f32,
}
impl Reading {
    pub fn new(viewport: f32) -> Self {
        Self {
            max: if viewport >= 1800. {
                960.
            } else if viewport >= 1440. {
                864.
            } else {
                800.
            },
            inset: if viewport >= 1180. { 32. } else { 16. },
        }
    }
    pub fn inner(self, canvas_width: f32) -> f32 {
        (canvas_width - 2. * self.inset).clamp(200., self.max)
    }
    pub fn outer(self) -> f32 {
        self.max + 2. * self.inset
    }
}

pub(crate) struct WorkspaceUi {
    pub key_path: Option<std::path::PathBuf>,
    pub jump: Option<ServerId>,
    pub form_epoch: u64,
    pub reading: Reading,
    pub center_width: f32,
    pub anchors: HashMap<SessionId, (rust_ops_common::ids::MessageId, gpui::Pixels)>,
    pub loading: Option<(SessionId, uuid::Uuid)>,
    pub native: crate::native::Native,
    pub notices: crate::gpui_notifications::NoticeUi,
    pub menu: Option<crate::gpui_menu::Menu>,
    pub picker: Option<Picker>,
    pub picker_nav: crate::gpui_picker::PickerNav,
    pub input: Entity<TextInput>,
    pub expanded: bool,
    pub pending: HashMap<SessionId, std::collections::VecDeque<crate::gpui_chat::pending::Pending>>,
    pub stopping: std::collections::HashSet<rust_ops_common::ids::MessageId>,
    pub steering: HashMap<
        rust_ops_common::ids::MessageId,
        (
            crate::gpui_chat::steering::Mailbox,
            crate::gpui_chat::pending::Scope,
        ),
    >,
    pub prefer_steer: std::collections::HashSet<SessionId>,
    pub dock: HashMap<SessionId, (crate::gpui_chat::Dock, bool)>,
    pub input_usage: HashMap<SessionId, (usize, bool, Option<u64>)>,
    pub interruptions: crate::checkpoint::Interruptions,
    pub model_retry: std::collections::HashMap<rust_ops_common::ids::MessageId, (usize, usize)>,
    pub compacting: std::collections::HashSet<rust_ops_common::ids::MessageId>,
    pub has_draft: bool,
    pub replying_to: Option<(
        rust_ops_common::ids::MessageId,
        gpui::Entity<rust_ops_ui::text_input::TextInput>,
    )>,
    pub expanded_steps: std::collections::HashSet<rust_ops_common::ids::ToolCallId>,
    pub evidence: crate::gpui_chat::evidence::View,
    pub show_output: std::collections::HashSet<rust_ops_common::ids::ToolCallId>,
    pub expanded_services: std::collections::HashSet<String>,
    pub service_pages: HashMap<String, ServicePage>,
    pub service_preview: Option<crate::gpui_chat::ServicePreview>,
    pub expanded_plans: std::collections::HashSet<rust_ops_common::ids::MessageId>,
    pub outgoing_bubble: Option<crate::gpui_chat::Entrance>,
    pub expanded_text: std::collections::HashSet<rust_ops_common::ids::MessageId>,
    pub reply_durations: HashMap<rust_ops_common::ids::MessageId, u64>,
    pub create_after_save: bool,
    pub folded_groups: std::collections::HashSet<TaskGroup>,
    pub memory: crate::gpui_memory::MemoryUi,
    pub mcp: crate::gpui_mcp::McpUi,
    pub panels: crate::inspector_tabs::OpenPanels,
    pub trail: crate::navigation::Trail,
    pub service_scroll: gpui::UniformListScrollHandle,
    pub service_query: Entity<TextInput>,
    pub card_query: Entity<TextInput>,
    pub card_search: Option<(rust_ops_common::ids::MessageId, String, String)>,
    pub service_owner: Option<(SessionId, ServerId)>,
    pub running_only: bool,
    pub files: FilesState,
    pub editors: crate::gpui_editor::EditorBook,
    pub transfers: crate::gpui_transfers::Transfers,
    pub logs: crate::gpui_logs::LogTabs,
    pub attachments: HashMap<SessionId, crate::attachments::Files>,
    pub drafts: HashMap<SessionId, rust_ops_ui::text_area::Draft>,
    pub material_count: usize,
    pub error: Option<String>,
}

impl WorkspaceUi {
    pub fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        let card_query = cx.new(|cx| TextInput::new("", false, p.fg.into(), p.text(12.), cx));
        cx.subscribe(&card_query, |app, input, event: &TextInputEvent, cx| {
            if matches!(event, TextInputEvent::Changed) {
                if let Some((id, key, terms)) = &mut app.workspace.card_search {
                    let value = input.read(cx).text().trim().to_lowercase();
                    if *terms == value {
                        return;
                    }
                    *terms = value;
                    // Match the panel: text narrows the currently selected type and status.
                    if let Some(page) = app.workspace.service_pages.get_mut(key) {
                        page.expanded = false;
                    }
                    if let Some(i) = app.chat.messages.iter().position(|m| m.id == *id) {
                        app.chat_list.pause_following_tail();
                        app.chat_list.remeasure_items(i..i + 1);
                    }
                    cx.notify();
                }
            }
        })
        .detach();
        let service_query = cx.new(|cx| TextInput::new("", false, p.fg.into(), p.text(13.), cx));
        cx.subscribe(&service_query, |app, _, event: &TextInputEvent, cx| {
            if matches!(event, TextInputEvent::Changed) {
                app.workspace
                    .service_scroll
                    .scroll_to_item(0, gpui::ScrollStrategy::Nearest);
                if app.workspace.service_preview.is_none()
                    && !app.workspace.service_query.read(cx).is_empty()
                {
                    app.workspace.native.data.reset_service_selection();
                } else {
                    app.workspace.native.data.limit = 0;
                }
                cx.notify()
            }
        })
        .detach();
        Self {
            native: crate::native::Native::new(p, cx),
            service_scroll: gpui::UniformListScrollHandle::new(),
            service_query,
            card_query,
            card_search: None,
            key_path: None,
            jump: None,
            form_epoch: 0,
            reading: Reading::new(1440.),
            center_width: 0.,
            anchors: Default::default(),
            loading: None,
            service_owner: None,
            replying_to: None,
            panels: Default::default(),
            trail: Default::default(),
            memory: crate::gpui_memory::MemoryUi::new(p, cx),
            mcp: crate::gpui_mcp::McpUi::new(p, cx),
            notices: Default::default(),
            menu: None,
            picker: None,
            picker_nav: Default::default(),
            input: cx.new(|cx| TextInput::new("", false, p.fg.into(), p.text(14.), cx)),
            expanded: false,
            stopping: Default::default(),
            steering: Default::default(),
            prefer_steer: Default::default(),
            dock: Default::default(),
            pending: Default::default(),
            input_usage: Default::default(),
            interruptions: Default::default(),
            model_retry: Default::default(),
            compacting: Default::default(),
            has_draft: false,
            expanded_steps: Default::default(),
            expanded_services: Default::default(),
            service_pages: Default::default(),
            service_preview: None,
            expanded_plans: Default::default(),
            outgoing_bubble: None,
            expanded_text: Default::default(),
            evidence: Default::default(),
            show_output: Default::default(),
            reply_durations: Default::default(),
            create_after_save: false,
            folded_groups: Default::default(),
            running_only: false,
            files: FilesState::default(),
            editors: Default::default(),
            transfers: crate::gpui_transfers::Transfers::new(p, cx),
            logs: crate::gpui_logs::LogTabs::new(p, cx),
            attachments: HashMap::new(),
            drafts: HashMap::new(),
            material_count: 0,
            error: None,
        }
    }
}

impl DesktopApp {
    pub(crate) fn bind_target(&mut self, target: Option<ServerId>, cx: &mut Context<Self>) {
        if self.selected_server != target {
            self.reset_service_filters(cx);
            self.workspace.native.health.cancel_send();
            if let Some(session) = self.chat.current_session {
                self.cancel_send_intent(session);
                self.workspace.logs.forget(session);
            }
            self.server_error = None;
            self.server_notice = None;
            self.pending_delete_server = None;
            self.workspace.files.clear();
        }
        self.selected_server = target;
        if let Some(session) = self.chat.current_session {
            if let Some(id) = target {
                self.config.ui.database_targets.remove(&session);
                self.config.ui.targets.insert(session, id);
            } else {
                self.config.ui.targets.remove(&session);
            }
            self.persist_config();
        }
    }

    pub(crate) fn switch_task(&mut self, id: SessionId, cx: &mut Context<Self>) {
        self.workspace.native.page = None;
        if let Some(old) = self.chat.current_session {
            if old == id {
                return;
            }
            if !self.chat_list.is_following_tail() {
                let anchor = self.chat_list.logical_scroll_top();
                if let Some(m) = self.chat.messages.get(anchor.item_ix) {
                    self.workspace
                        .anchors
                        .insert(old, (m.id, anchor.offset_in_item));
                }
            } else {
                self.workspace.anchors.remove(&old);
            }
            self.workspace.loading = None;
            self.workspace.trail.record(old);
            self.workspace.native.health.cancel_send();
            self.cancel_send_intent(old);
            self.workspace
                .drafts
                .insert(old, self.composer.read(cx).draft());
        }
        self.workspace
            .native
            .launch_query
            .update(cx, |q, cx| q.reset_text(cx));
        let text = self.workspace.drafts.remove(&id).unwrap_or_default();
        self.composer
            .update(cx, |input, cx| input.load_draft(text, cx));
        self.workspace.files.clear();
        self.workspace.expanded_steps.clear();
        self.workspace.evidence = Default::default();
        self.workspace.show_output.clear();
        self.workspace.outgoing_bubble = None;
        self.workspace.expanded_text.clear();
        self.message_search.clear_jump();
        self.workspace.replying_to = None;
        self.workspace.expanded_services.clear();
        self.workspace.service_pages.clear();
        self.reset_service_filters(cx);
        self.workspace.card_search = None;
        self.workspace
            .card_query
            .update(cx, |i, cx| i.reset_text(cx));
        self.workspace.expanded_plans.clear();
        self.workspace.error = None;
        self.workspace.logs.clear_filter(cx);
        self.selected_server = self
            .config
            .ui
            .targets
            .get(&id)
            .copied()
            .filter(|id| self.servers.iter().any(|s| s.id == *id));
        self.server_form_visible = false;
        self.pending_delete_server = None;
        self.server_error = None;
        self.server_notice = None;
        self.chat.begin_select_session(id);
        if let Some(tab) = self.workspace.panels.last(id) {
            self.aux_tab = tab;
        } else if self.config.ui.database_targets.contains_key(&id) {
            self.aux_tab = crate::gpui_app::AuxTab::Sql;
        }
        self.config.ui.last_chat = Some(id);
        self.persist_config();
        self.refresh_inspector(cx);
    }

    pub(crate) fn composer_options(
        &self,
        p: &OpsPalette,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let l = self.lang();
        let Some(id) = self.chat.current_session else {
            return div().into_any_element();
        };
        let single = self.config.ui.single_turn.contains(&id);
        let budget = self
            .config
            .ui
            .history_limit
            .get(&id)
            .copied()
            .filter(|n| matches!(n, 4 | 12 | 24));
        let scope = if single {
            l.pick("仅本条", "This turn").to_owned()
        } else if let Some(n) = budget {
            format!("{n} {}", l.pick("条", "messages"))
        } else {
            l.pick("当前会话 · 自动", "This chat · Auto").to_owned()
        };
        let estimate = self.workspace.input_usage.get(&id).copied();
        let details = estimate
            .map(|(n, measured, cached)| {
                let source = if measured {
                    l.pick(
                        "最近一次实际输入（含工具）",
                        "Last request input incl. tools",
                    )
                } else {
                    l.pick(
                        "最近一轮上下文与工具定义估算",
                        "Estimated context and tools",
                    )
                };
                let hit = cached
                    .map(|c| format!(" · {} {c}", l.pick("其中缓存命中", "of which cached")))
                    .unwrap_or_default();
                format!("{scope} · {source} {n} tokens{hit}")
            })
            .unwrap_or_else(|| scope.clone());
        let usage = match estimate {
            Some((n, measured, _)) => {
                let prefix = if measured { "" } else { "≈" };
                if n >= 1000 {
                    format!("{prefix}{:.1}K", n as f64 / 1000.)
                } else {
                    format!("{prefix}{n}")
                }
            }
            None if single || budget.is_some() => scope,
            None => String::new(),
        };
        let locked = matches!(self.access(), rust_ops_agent::PermissionMode::ReadOnly);
        let db_access = self.database_access();
        div()
            .flex()
            .items_center()
            .flex_none()
            .gap(px(3.))
            .when_some(db_access.as_ref(), |v, access| {
                let label = if matches!(access, crate::data_tools::db_chat::Access::On(_)) {
                    l.pick("数据库只读", "DB read-only")
                } else {
                    l.pick("数据库未授权", "DB access off")
                };
                v.child(
                    icon_button(p)
                        .id("database-permissions")
                        .px(px(6.))
                        .motion_icon(Icon::Disk, 14., p.icon())
                        .when(!compact, |v| v.child(label))
                        .aria_label(label)
                        .tooltip(crate::gpui_chrome::hint(p, label))
                        .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                            if let Some(profile) = a.bound_database() {
                                a.open_database_from_chat(Some(profile.group_label().0), w, cx);
                            }
                        })),
                )
            })
            .when(db_access.is_none(), |v| {
                v.child(
                    icon_button(p)
                        .id("permission-mode")
                        .rounded(px(4.))
                        .px(px(if compact { 5. } else { 8. }))
                        .when(
                            matches!(self.access(), rust_ops_agent::PermissionMode::Full),
                            |d| d.bg(p.warning.opacity(0.095)),
                        )
                        .motion_icon(
                            if locked { Icon::Lock } else { Icon::Shield },
                            14.,
                            p.icon(),
                        )
                        .when(!compact, |el| {
                            el.child(self.access_label())
                                .child(Icon::Down.tinted(10., p.fg_muted))
                        })
                        .aria_label(self.access_label())
                        .tooltip(crate::gpui_chrome::hint(p, self.access_label()))
                        .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                            a.access_menu_at(w.mouse_position(), cx)
                        })),
                )
            })
            .child(
                icon_button(p)
                    .id("context-mode")
                    .rounded_full()
                    .px(px(4.))
                    .text_size(p.text(11.5))
                    .child(Icon::ContextRing.tinted(
                        18.,
                        if estimate.is_some() {
                            p.ai
                        } else {
                            p.fg_subtle
                        },
                    ))
                    .aria_label(l.pick("上下文用量与范围", "Context usage and scope"))
                    .when(!usage.is_empty() && !compact, |el| el.child(usage))
                    .tooltip(crate::gpui_chrome::hint(p, &details))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.context_menu_at(id, w.mouse_position(), false, cx)
                    })),
            )
            .into_any_element()
    }
}
pub(crate) fn read_attachment(
    path: &std::path::Path,
    l: rust_ops_ui::theme::Language,
) -> Result<(String, String), String> {
    const LIMIT: u64 = 64 * 1024;
    let invalid = || {
        l.pick(
            "请选择不超过 64 KiB 的 UTF-8 文本文件",
            "Choose a UTF-8 text file up to 64 KiB",
        )
        .to_owned()
    };
    if !path.is_file() {
        return Err(invalid());
    }
    let mut data = String::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(LIMIT + 1)
        .read_to_string(&mut data)
        .map_err(|_| invalid())?;
    if data.len() > LIMIT as usize || data.contains('\0') || data.is_empty() {
        return Err(invalid());
    }
    Ok((
        path.file_name()
            .ok_or_else(invalid)?
            .to_string_lossy()
            .into_owned(),
        data,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::UiConfig;
    use rust_ops_ui::theme::Language;

    #[test]
    fn per_chat_preferences_restore_by_id_and_read_older_configs() {
        let mut ui: UiConfig = serde_json::from_str(r#"{"sidebar_width":250.0}"#).unwrap();
        assert!(ui.targets.is_empty());
        let a = SessionId::new();
        let b = SessionId::new();
        let first = ServerId::new();
        let second = ServerId::new();
        ui.targets.insert(a, first);
        ui.targets.insert(b, second);
        ui.pinned.insert(a);
        ui.single_turn.insert(b);
        let restored: UiConfig =
            serde_json::from_str(&serde_json::to_string(&ui).unwrap()).unwrap();
        assert_eq!(restored, ui);
        assert_eq!(restored.targets[&a], first);
        assert!(!restored.single_turn.contains(&a));
    }
    #[test]
    fn local_text_attachment_uses_basename_and_rejects_binary_or_oversized_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("运行记录.txt");
        std::fs::write(&path, "运行记录").unwrap();
        let (name, text) = read_attachment(&path, Language::Zh).unwrap();
        assert_eq!(name, "运行记录.txt");
        assert_eq!(text, "运行记录");
        for invalid in [vec![255], vec![0, 1], vec![b'x'; 65_537]] {
            std::fs::write(&path, invalid).unwrap();
            assert!(read_attachment(&path, Language::En).is_err());
        }
    }
}
