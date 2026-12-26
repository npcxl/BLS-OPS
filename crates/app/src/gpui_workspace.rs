//! Workspace state and session-scoped draft controls.
use crate::{
    gpui_app::{AuxTab, DesktopApp},
    gpui_inspector::FilesState,
    gpui_picker::Picker,
};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, Entity, PathPromptOptions};
use rust_ops_common::ids::{ServerId, SessionId};
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    text_input::{TextInput, TextInputEvent},
    theme::OpsPalette,
    widgets::icon_button,
};
use std::{collections::HashMap, io::Read};

pub(crate) const RAIL_WIDTH: f32 = 52.;
pub(crate) const GUTTER: f32 = 8.;
pub(crate) const FRAME_WIDTH: f32 = RAIL_WIDTH + 2. * GUTTER;

pub(crate) struct WorkspaceUi {
    pub native: crate::native::Native,
    pub notices: crate::gpui_notifications::NoticeUi,
    pub menu: Option<crate::gpui_menu::Menu>,
    pub picker: Option<Picker>,
    pub input: Entity<TextInput>,
    pub expanded: bool,
    pub pending: HashMap<SessionId, crate::gpui_chat::pending::Pending>,
    pub input_usage: HashMap<SessionId, usize>,
    pub compacting: std::collections::HashSet<rust_ops_common::ids::MessageId>,
    pub has_draft: bool,
    pub expanded_steps: std::collections::HashSet<rust_ops_common::ids::ToolCallId>,
    pub show_output: std::collections::HashSet<rust_ops_common::ids::ToolCallId>,
    pub expanded_services: std::collections::HashSet<String>,
    pub expanded_plans: std::collections::HashSet<rust_ops_common::ids::MessageId>,
    pub expanded_text: std::collections::HashSet<rust_ops_common::ids::MessageId>,
    pub reply_durations: HashMap<rust_ops_common::ids::MessageId, u64>,
    pub create_after_save: bool,
    pub task_target: Option<ServerId>,
    pub folded_servers: std::collections::HashSet<Option<ServerId>>,
    pub memory: crate::gpui_memory::MemoryUi,
    pub mcp: crate::gpui_mcp::McpUi,
    pub task_query: Entity<TextInput>,
    pub running_only: bool,
    pub files: FilesState,
    pub editors: crate::gpui_editor::EditorBook,
    pub transfers: crate::gpui_transfers::Transfers,
    pub logs: crate::gpui_logs::LogTabs,
    pub attachments: HashMap<SessionId, (String, String)>,
    pub drafts: HashMap<SessionId, String>,
    pub error: Option<String>,
}

impl WorkspaceUi {
    pub fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        let task_query = cx.new(|cx| TextInput::new("", false, p.fg.into(), p.text(13.), cx));
        cx.subscribe(&task_query, |_, _, event: &TextInputEvent, cx| {
            if matches!(event, TextInputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        Self {
            native: crate::native::Native::new(p, cx),
            task_query,
            memory: crate::gpui_memory::MemoryUi::new(p, cx),
            mcp: crate::gpui_mcp::McpUi::new(p, cx),
            notices: Default::default(),
            menu: None,
            picker: None,
            input: cx.new(|cx| TextInput::new("", false, p.fg.into(), p.text(14.), cx)),
            expanded: false,
            pending: Default::default(),
            input_usage: Default::default(),
            compacting: Default::default(),
            has_draft: false,
            expanded_steps: Default::default(),
            expanded_services: Default::default(),
            expanded_plans: Default::default(),
            expanded_text: Default::default(),
            show_output: Default::default(),
            reply_durations: Default::default(),
            create_after_save: false,
            task_target: None,
            folded_servers: Default::default(),
            running_only: false,
            files: FilesState::default(),
            editors: Default::default(),
            transfers: crate::gpui_transfers::Transfers::new(p, cx),
            logs: crate::gpui_logs::LogTabs::new(p, cx),
            attachments: HashMap::new(),
            drafts: HashMap::new(),
            error: None,
        }
    }
}

impl DesktopApp {
    pub(crate) fn bind_target(&mut self, target: Option<ServerId>) {
        if self.selected_server != target {
            if let Some(session) = self.chat.current_session {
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
            self.workspace
                .drafts
                .insert(old, self.composer.read(cx).text());
        }
        let text = self.workspace.drafts.remove(&id).unwrap_or_default();
        self.composer
            .update(cx, |input, cx| input.restore_draft(text, cx));
        self.workspace.files.clear();
        self.workspace.expanded_steps.clear();
        self.workspace.show_output.clear();
        self.workspace.expanded_text.clear();
        self.workspace.expanded_services.clear();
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
        self.refresh_inspector(cx);
    }

    pub(crate) fn composer_notices(&self, p: &OpsPalette, cx: &mut Context<Self>) -> AnyElement {
        let Some(id) = self.chat.current_session else {
            return div().into_any_element();
        };
        let mut options = div().w_full().flex().flex_col().gap(px(4.));
        if let Some((name, text)) = self.workspace.attachments.get(&id) {
            options = options.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .bg(p.surface2)
                    .rounded_md()
                    .px(px(6.))
                    .child(Icon::File.tinted(15., p.fg_muted))
                    .child(div().flex_1().min_w(px(0.)).truncate().child(format!(
                        "{} · {} B",
                        name,
                        text.len()
                    )))
                    .child(
                        icon_button(p)
                            .id("clear-attachment")
                            .motion_icon(Icon::Close, 15., p.icon())
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.workspace.attachments.remove(&id);
                                cx.notify();
                            })),
                    ),
            );
        }
        if let Some(error) = &self.workspace.error {
            options = options.child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.danger)
                    .child(error.clone()),
            );
        }
        options.into_any_element()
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
        let label = if single {
            l.pick("仅本条", "This turn").to_owned()
        } else {
            budget
                .map(|n| format!("{n} {}", l.pick("条", "messages")))
                .unwrap_or_else(|| l.pick("当前会话 · 自动", "This chat · Auto").to_owned())
        };
        div()
            .flex()
            .items_center()
            .flex_none()
            .gap(px(4.))
            .child(
                icon_button(p)
                    .id("permission-mode")
                    .rounded(px(9.))
                    .motion_icon(Icon::Shield, 14., p.icon())
                    .when(!compact, |el| el.child(self.access_label()))
                    .tooltip(crate::gpui_chrome::hint(p, self.access_label()))
                    .on_click(
                        cx.listener(|a, _: &ClickEvent, _, cx| {
                            a.show_inspector(AuxTab::Access, cx)
                        }),
                    ),
            )
            .child(
                icon_button(p)
                    .id("context-mode")
                    .rounded_full()
                    .motion_icon(Icon::History, 14., p.icon())
                    .when(!compact, |el| el.child(label))
                    .tooltip(crate::gpui_chrome::hint(
                        p,
                        l.pick("上下文范围与消息数量", "Context and history"),
                    ))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.context_menu_at(id, w.mouse_position(), false, cx)
                    })),
            )
            .into_any_element()
    }

    pub(crate) fn attach_dropped_text(
        &mut self,
        paths: &gpui::ExternalPaths,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.chat.current_session else {
            return;
        };
        let l = self.lang();
        let [file] = paths.paths() else {
            self.workspace.error = Some(
                l.pick("请一次拖入一个文本文件", "Drop one text file at a time")
                    .to_owned(),
            );
            cx.notify();
            return;
        };
        self.read_text_attachment(id, file.clone(), cx);
    }

    fn read_text_attachment(
        &mut self,
        id: SessionId,
        file: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) {
        let l = self.lang();
        crate::gpui_app::run_background(
            cx,
            async move { read_attachment(&file, l) },
            move |a, result, _| {
                if a.chat.current_session != Some(id) {
                    return;
                }
                a.workspace.error = None;
                match result {
                    Ok(data) => {
                        a.workspace.attachments.insert(id, data);
                    }
                    Err(err) => a.workspace.error = Some(err),
                }
            },
        );
    }

    pub(crate) fn choose_attachment(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.chat.current_session else {
            return;
        };
        let lang = self.lang();
        let path = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                lang.pick(
                    "添加 UTF-8 文本 · 随消息发送",
                    "Attach UTF-8 text to next message",
                )
                .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            let file = match path.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => return,
                _ => {
                    let _ = this.update(cx, |app, cx| {
                        app.workspace.error = Some(
                            lang.pick("无法打开文件选择器", "Cannot open file picker")
                                .to_owned(),
                        );
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(file) = file else { return };
            let _ = this.update(cx, |app, cx| app.read_text_attachment(id, file, cx));
        })
        .detach();
    }
}

fn read_attachment(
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
