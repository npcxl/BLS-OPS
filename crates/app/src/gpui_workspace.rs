//! Workspace state and session-scoped draft controls.
use crate::{gpui_app::DesktopApp, gpui_inspector::FilesState, gpui_picker::Picker};
use gpui::{div, prelude::*, px, AnyElement, Context, Entity};
use rust_ops_common::ids::{ServerId, SessionId};
use rust_ops_ui::{
    icons::Icon,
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
    Cluster(SessionId),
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
                880.
            } else if viewport >= 1440. {
                816.
            } else {
                760.
            },
            inset: if viewport >= 1180. { 44. } else { 32. },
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
    pub work: crate::workflow::State,
    pub spaces: crate::spaces::Spaces,
    pub key_path: Option<std::path::PathBuf>,
    pub jump: Option<ServerId>,
    pub form_epoch: u64,
    pub reading: Reading,
    pub center_width: f32,
    pub anchors: HashMap<SessionId, (rust_ops_common::ids::MessageId, usize, gpui::Pixels)>,
    pub loading: Option<(SessionId, uuid::Uuid)>,
    pub ruler_hovered: bool,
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
    pub prefer_queue: std::collections::HashMap<SessionId, bool>,
    pub input_usage: HashMap<SessionId, (usize, bool, Option<u64>)>,
    pub interruptions: crate::checkpoint::Interruptions,
    pub model_retry: std::collections::HashMap<rust_ops_common::ids::MessageId, (usize, usize)>,
    pub model_wait: HashMap<rust_ops_common::ids::MessageId, std::time::Instant>,
    pub compacting: std::collections::HashSet<rust_ops_common::ids::MessageId>,
    pub has_draft: bool,
    pub replying_to: Option<(
        rust_ops_common::ids::MessageId,
        gpui::Entity<rust_ops_ui::text_input::TextInput>,
    )>,
    pub expanded_files: std::collections::HashSet<rust_ops_common::ids::ToolCallId>,
    pub expanded_steps: std::collections::HashSet<rust_ops_common::ids::ToolCallId>,
    pub evidence: crate::gpui_chat::evidence::View,
    pub show_output: HashMap<rust_ops_common::ids::ToolCallId, bool>,
    pub open_sections: HashMap<rust_ops_common::ids::ToolCallId, bool>,
    pub expanded_services: std::collections::HashSet<String>,
    pub service_pages: HashMap<String, ServicePage>,
    pub service_preview: Option<crate::gpui_chat::ServicePreview>,
    pub pictures: crate::attachments::viewer::Pictures,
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
    pub sidebar_scroll: gpui::ScrollHandle,
    pub sidebar_hovered: bool,
    pub chat_hovered: bool,
    pub files_hovered: bool,
    pub service_scroll: gpui::UniformListScrollHandle,
    pub service_query: Entity<TextInput>,
    pub card_query: Entity<TextInput>,
    pub card_search: Option<(rust_ops_common::ids::MessageId, String, String)>,
    pub service_owner: Option<(SessionId, ServerId)>,
    pub files: FilesState,
    pub editors: crate::gpui_editor::EditorBook,
    pub transfers: crate::gpui_transfers::Transfers,
    pub logs: crate::gpui_logs::LogTabs,
    pub attachments: HashMap<SessionId, crate::attachments::Files>,
    pub drafts: HashMap<SessionId, rust_ops_ui::text_area::Draft>,
    pub material_count: usize,
    pub long_draft: bool,
    pub started_at: std::time::Instant,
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
                        app.remeasure_message(i);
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
            spaces: Default::default(),
            work: crate::workflow::State::new(p, cx),
            native: crate::native::Native::new(p, cx),
            sidebar_scroll: gpui::ScrollHandle::new(),
            sidebar_hovered: false,
            chat_hovered: false,
            files_hovered: false,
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
            ruler_hovered: false,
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
            prefer_queue: Default::default(),
            pending: Default::default(),
            input_usage: Default::default(),
            interruptions: Default::default(),
            model_retry: Default::default(),
            model_wait: Default::default(),
            compacting: Default::default(),
            has_draft: false,
            expanded_files: Default::default(),
            expanded_steps: Default::default(),
            expanded_services: Default::default(),
            service_pages: Default::default(),
            service_preview: None,
            pictures: Default::default(),
            expanded_plans: Default::default(),
            outgoing_bubble: None,
            expanded_text: Default::default(),
            evidence: Default::default(),
            show_output: Default::default(),
            open_sections: Default::default(),
            reply_durations: Default::default(),
            create_after_save: false,
            folded_groups: Default::default(),
            files: FilesState::default(),
            editors: Default::default(),
            transfers: crate::gpui_transfers::Transfers::new(p, cx),
            logs: crate::gpui_logs::LogTabs::new(p, cx),
            attachments: HashMap::new(),
            drafts: HashMap::new(),
            material_count: 0,
            long_draft: false,
            started_at: std::time::Instant::now(),
            error: None,
        }
    }
}

impl DesktopApp {
    pub(crate) fn bind_target(&mut self, target: Option<ServerId>, cx: &mut Context<Self>) {
        if self.cluster().is_some() {
            return;
        }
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
            self.retire_stale_turns(cx);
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
                if let Some((msg_ix, row_in_msg)) =
                    self.chat_rows.borrow().row_to_message(anchor.item_ix)
                {
                    if let Some(m) = self.chat.messages.get(msg_ix) {
                        self.workspace
                            .anchors
                            .insert(old, (m.id, row_in_msg, anchor.offset_in_item));
                    }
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
        self.workspace.expanded_files.clear();
        self.workspace.expanded_steps.clear();
        self.workspace.ruler_hovered = false;
        self.workspace.evidence = Default::default();
        self.workspace.show_output.clear();
        self.workspace.open_sections.clear();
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
        side: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.chat.current_session.is_none() {
            return div().into_any_element();
        }
        let db_access = self.database_access();
        let access_label = self.access_label();
        let (access_icon, ink) = match db_access.as_ref() {
            Some(crate::data_tools::db_chat::Access::Off) => (Icon::WifiOff, p.fg_muted),
            Some(crate::data_tools::db_chat::Access::On(_)) => (Icon::Database, p.fg_muted),
            None => match self.access() {
                rust_ops_agent::PermissionMode::Full => (Icon::Unlock, p.warning),
                rust_ops_agent::PermissionMode::Ask => (Icon::ShieldAlert, p.accent),
                rust_ops_agent::PermissionMode::ReadOnly => (Icon::ShieldBan, p.fg_muted),
            },
        };
        let label_ink = if (self.selected_server.is_some() || self.cluster().is_some())
            && db_access.is_none()
            && self.access() == rust_ops_agent::PermissionMode::Full
        {
            p.warning
        } else {
            p.fg_muted
        };
        div()
            .flex()
            .items_center()
            .flex_none()
            .gap(px(2.))
            .when(
                self.selected_server.is_some() || self.cluster().is_some() || db_access.is_some(),
                |v| {
                    let opened = self.dropdown_open(crate::gpui_menu::Dropdown::Access);
                    v.child(
                        self.dropdown_button(
                            crate::gpui_menu::Dropdown::Access,
                            icon_button(p)
                                .id("permission-mode")
                                .h(px(side))
                                .rounded_full()
                                .justify_center()
                                .p(px(0.))
                                .when(compact, |b| b.w(px(side)))
                                .when(!compact, |b| b.px(px(6.)))
                                .gap(px(4.))
                                .whitespace_nowrap()
                                .text_size(p.text(13.))
                                .text_color(label_ink)
                                .when(opened, |d| d.bg(p.active))
                                .child(access_icon.tinted(14., ink))
                                .when(!compact, |el| {
                                    el.child(access_label).child(
                                        if opened { Icon::Up } else { Icon::Down }
                                            .tinted(10., label_ink),
                                    )
                                })
                                .tooltip(crate::gpui_chrome::hint(p, access_label))
                                .aria_label(access_label),
                            cx,
                        ),
                    )
                },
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
