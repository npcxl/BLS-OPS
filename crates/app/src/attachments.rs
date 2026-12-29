//! Explicit server uploads and per-turn model inputs share one scoped draft.
mod input;
#[cfg(test)]
mod routing_tests;
pub(crate) mod sent;
pub(crate) mod viewer;
use input::{inspect, Part, MEDIA_LIMIT};
mod paste;
mod view;
use crate::{
    gpui_app::{run_background, DesktopApp},
    gpui_chat::pending::Scope,
    model::TaskStatus,
};
use gpui::{Context, PathPromptOptions, Window};
use rust_ops_common::ids::{MessageId, ServerId, SessionId, TaskId};
use std::path::PathBuf;
use uuid::Uuid;

const MAX_FILES: usize = 8;
const TEXT_LIMIT: usize = 64 * 1024;
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target(ServerId, String, u16, String);

enum FileState {
    Reading,
    Model(Part),
    Local(u64),
    Upload {
        task: TaskId,
        path: String,
        target: Target,
    },
    Remote {
        path: String,
        target: Target,
    },
    Error(String),
}
enum Origin {
    Upload(PathBuf),
    Inline(PathBuf),
    Clipboard {
        image: std::sync::Arc<gpui::Image>,
        staged: Option<paste::Staged>,
    },
    Server,
}
impl Origin {
    fn local(&self) -> Option<&PathBuf> {
        match self {
            Origin::Upload(path) | Origin::Inline(path) => Some(path),
            Origin::Clipboard { staged, .. } => staged.as_ref().map(|s| &s.path),
            Origin::Server => None,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Route {
    Chat,
    Server,
    Both,
}

impl Route {
    pub(crate) fn label(self, l: rust_ops_ui::theme::Language) -> &'static str {
        match self {
            Self::Chat => l.pick("仅对话", "Chat only"),
            Self::Server => l.pick("仅服务器", "Server only"),
            Self::Both => l.pick("对话和服务器", "Chat + server"),
        }
    }
}
struct Item {
    route: Route,
    // Retained across Local -> Upload -> Remote only for the dual destination.
    also: Option<Part>,
    key: Uuid,
    name: String,
    origin: Origin,
    state: FileState,
}
impl Item {
    fn part(&self) -> Option<&Part> {
        match &self.state {
            FileState::Model(p) => Some(p),
            _ if self.route == Route::Both => self.also.as_ref(),
            _ => None,
        }
    }
    fn adjustable(&self) -> bool {
        matches!(self.origin, Origin::Inline(_) | Origin::Clipboard { .. })
            && matches!(
                self.state,
                FileState::Local(_) | FileState::Model(_) | FileState::Error(_)
            )
    }
    fn switch(&mut self, route: Route) -> Option<Uuid> {
        if !self.adjustable() || self.route == route {
            return None;
        }
        self.key = Uuid::new_v4();
        self.route = route;
        self.also = None;
        self.state = FileState::Reading;
        Some(self.key)
    }
}
// Both attachment preparation and reconnect may finish after a user edit.
// Compare the actual composer, before expansion of numbered answers.
pub(crate) struct DeferredDraft {
    text: String,
    replying_to: Option<MessageId>,
    materials: usize,
}
impl DeferredDraft {
    pub(crate) fn capture(app: &DesktopApp, cx: &Context<DesktopApp>) -> Self {
        let input = app.composer.read(cx);
        Self {
            text: input.text(),
            replying_to: app.workspace.replying_to.as_ref().map(|(id, _)| *id),
            materials: input.materials().len(),
        }
    }
    fn matches(
        &self,
        text: &str,
        materials: usize,
        reply: Option<MessageId>,
        last: Option<MessageId>,
    ) -> bool {
        self.replying_to == reply
            && (reply.is_none() || reply == last)
            && self.materials == materials
            && self.text == text
    }
    pub(crate) fn still_current(&self, app: &DesktopApp, cx: &Context<DesktopApp>) -> bool {
        let input = app.composer.read(cx);
        self.matches(
            &input.text(),
            input.materials().len(),
            app.workspace.replying_to.as_ref().map(|(id, _)| *id),
            app.chat.messages.last().map(|m| m.id),
        )
    }
}

struct Intent {
    draft: DeferredDraft,
    scope: Scope,
}
#[derive(Default)]
pub(crate) struct Files {
    items: Vec<Item>,
    pub(crate) preview: Option<Uuid>,
    intent: Option<Intent>,
}
impl Files {
    pub(crate) fn preview_text(&self) -> Option<(&str, &str)> {
        let key = self.preview?;
        let item = self.items.iter().find(|i| i.key == key)?;
        match item.part()? {
            Part::Text(data) => Some((&item.name, data)),
            _ => None,
        }
    }

    fn add_remote(&mut self, target: Target, path: String) -> Result<(), &'static str> {
        if crate::publication::validate_path(&path).is_err()
            || rust_ops_common::redact::redact_str(&path) != path
        {
            return Err("文件路径无效或包含敏感信息，无法引用。");
        }
        if self.items.iter().any(|item| matches!(&item.state, FileState::Remote {path: p,target: t} if *t == target && *p == path)) {
            return Ok(());
        }
        if self.items.len() >= MAX_FILES {
            return Err("每次最多添加 8 个附件。");
        }
        self.intent = None;
        self.items.push(Item {
            key: Uuid::new_v4(),
            name: path.rsplit('/').next().unwrap_or_default().to_owned(),
            route: Route::Server,
            also: None,
            origin: Origin::Server,
            state: FileState::Remote { path, target },
        });
        Ok(())
    }
    fn busy(&self) -> bool {
        self.items
            .iter()
            .any(|i| matches!(i.state, FileState::Reading | FileState::Upload { .. }))
    }
    pub(crate) fn ready(&self) -> bool {
        !self.items.is_empty()
            && self.items.iter().all(|i| {
                matches!(i.state, FileState::Model(_) | FileState::Remote { .. })
                    && (i.route != Route::Both || i.also.is_some())
            })
    }
    pub(crate) fn chat_only(&self) -> bool {
        !self.items.is_empty() && self.items.iter().all(|i| i.route == Route::Chat)
    }
    pub(crate) fn has_model_input(&self) -> bool {
        self.items.iter().any(|i| i.part().is_some())
    }
    pub(crate) fn attach_to(&self, turns: &mut [rust_ops_ai::ChatTurn]) {
        if !self.ready() {
            return;
        }
        if let Some(user) = turns.last_mut().filter(|t| t.role == "user") {
            user.attach_files(
                self.items
                    .iter()
                    .filter_map(|item| match item.part()? {
                        Part::Media { file, .. } => Some(file.clone()),
                        Part::Text(_) => None,
                    })
                    .collect(),
            )
        }
    }
    fn compose(&self, target: Option<Target>) -> Result<String, &'static str> {
        self.compose_for_node(target, None)
    }
    fn compose_for_node(
        &self,
        target: Option<Target>,
        node: Option<usize>,
    ) -> Result<String, &'static str> {
        let mut texts = String::new();
        let mut paths = String::new();
        let mut media = String::new();
        for item in &self.items {
            match item.part() {
                Some(Part::Text(data)) => {
                    texts.push_str(&format!("\n\n--- 附件 · {} ---\n{data}", item.name))
                }
                Some(Part::Media { .. }) => {
                    media.push_str(&format!("\n\n[本轮对话附件 · {}]", item.name))
                }
                None if item.route == Route::Both => return Err("对话附件未就绪，请重试。"),
                None => {}
            }
            match &item.state {
                FileState::Model(_) => {}
                FileState::Remote {
                    target: owner,
                    path,
                } if target.as_ref() == Some(owner) => {
                    if let Some(index) = node {
                        paths.push_str(&format!(
                            "\n\n仅节点 s{} 上的服务器附件路径 {path}",
                            index + 1
                        ));
                    } else {
                        paths.push_str(&format!("\n\n服务器附件路径 {path}"));
                    }
                }
                FileState::Remote { .. } => {
                    return Err("附件属于其他服务器，请切回原服务器或移除引用。")
                }
                FileState::Local(_) => return Err("请先选择上传目录并确认上传，或移除该附件。"),
                _ => return Err("附件尚未就绪，请重试或移除。"),
            }
        }
        Ok(format!("{texts}{paths}{media}"))
    }
    fn settle(&mut self, key: Uuid, state: FileState) {
        let (text, media) = self
            .items
            .iter()
            .filter(|i| i.key != key)
            .filter_map(Item::part)
            .map(Part::budget)
            .fold((0, 0), |(a, b), (t, m)| (a + t, b + m));
        if let Some(item) = self.items.iter_mut().find(|i| i.key == key) {
            item.state = match state {
                FileState::Model(part) if text + part.budget().0 > TEXT_LIMIT => {
                    FileState::Error("文本附件合计超过 64 KiB，请精简或移除部分附件。".into())
                }
                FileState::Model(part) if media + part.budget().1 > MEDIA_LIMIT => {
                    FileState::Error("图片和 PDF 合计超过 20 MiB，请缩小或分批发送。".into())
                }
                FileState::Model(part) if item.route == Route::Both => {
                    let size = part.original_size();
                    item.also = Some(part);
                    FileState::Local(size)
                }
                state => state,
            };
        }
    }
}

impl DesktopApp {
    fn attachment_target(&self) -> Option<Target> {
        let s = self
            .servers
            .iter()
            .find(|s| Some(s.id) == self.panel_server())?;
        Some(Target(s.id, s.host.clone(), s.port, s.username.clone()))
    }
    pub(crate) fn cancel_send_intent(&mut self, id: SessionId) {
        if let Some(files) = self.workspace.attachments.get_mut(&id) {
            files.intent = None
        }
    }
    pub(crate) fn draft_file_keys(&self, id: SessionId) -> Vec<Uuid> {
        self.workspace
            .attachments
            .get(&id)
            .map(|f| f.items.iter().map(|i| i.key).collect())
            .unwrap_or_default()
    }
    pub(crate) fn has_files(&self) -> bool {
        self.chat
            .current_session
            .and_then(|id| self.workspace.attachments.get(&id))
            .is_some_and(|f| !f.items.is_empty())
    }
    pub(crate) fn offline_chat_draft(&self, message_file: bool) -> bool {
        self.offline()
            && self
                .chat
                .current_session
                .and_then(|id| self.workspace.attachments.get(&id))
                .map_or(message_file, Files::chat_only)
    }
    pub(crate) fn has_model_input(&self) -> bool {
        self.chat
            .current_session
            .and_then(|id| self.workspace.attachments.get(&id))
            .is_some_and(Files::has_model_input)
    }
    pub(crate) fn waiting_for_files(&self) -> bool {
        self.chat
            .current_session
            .and_then(|s| self.workspace.attachments.get(&s))
            .is_some_and(|f| f.intent.is_some())
    }
    pub(crate) fn collect_attachments(
        &mut self,
        content: &mut String,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(id) = self.chat.current_session else {
            return true;
        };
        let Some(files) = self.workspace.attachments.get(&id) else {
            return true;
        };
        if files.busy() {
            let scope = self.send_scope();
            let draft = DeferredDraft::capture(self, cx);
            if let Some(files) = self.workspace.attachments.get_mut(&id) {
                files.intent = Some(Intent { draft, scope });
            }
            cx.notify();
            return false;
        }
        let target = self.attachment_target();
        let node = self.cluster().and_then(|g| {
            g.node_ids()
                .position(|id| Some(id) == target.as_ref().map(|t| t.0))
        });
        let composed = match node {
            Some(_) => files.compose_for_node(target, node),
            None => files.compose(target),
        };
        match composed {
            Ok(text) => {
                content.push_str(&text);
                true
            }
            Err(err) => {
                self.workspace.error = Some(err.into());
                cx.notify();
                false
            }
        }
    }
    pub(crate) fn attach_server_file(
        &mut self,
        owner: (SessionId, ServerId),
        path: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_target() != Some(owner) {
            return;
        }
        let Some(target) = self.attachment_target() else {
            return;
        };
        if let Err(reason) = self
            .workspace
            .attachments
            .entry(owner.0)
            .or_default()
            .add_remote(target, path)
        {
            self.notify_error(reason);
            return;
        }
        self.workspace.error = None;
        self.focus_composer(w, cx);
        cx.notify()
    }
    pub(crate) fn schedule_attachment(&self, id: SessionId) -> Result<Option<&str>, &'static str> {
        let Some(files) = self.workspace.attachments.get(&id) else {
            return Ok(None);
        };
        if let [Item {
            state: FileState::Remote { path, target },
            ..
        }] = files.items.as_slice()
        {
            if self.attachment_target().as_ref() == Some(target) {
                return Ok(Some(path));
            }
            return Err("请切回附件所属服务器后再安排发布。");
        }
        Err("请选择一个服务器文件，或先确认上传本地文件。")
    }
    // Uploads also finish while their owning chat is in the background.
    pub(crate) fn settle_uploads(&mut self) {
        for files in self.workspace.attachments.values_mut() {
            for item in &mut files.items {
                let FileState::Upload { task, path, target } = &item.state else {
                    continue;
                };
                let Some(t) = self.model.task(*task) else {
                    continue;
                };
                item.state = match &t.status {
                    TaskStatus::Running => continue,
                    TaskStatus::Succeeded => FileState::Remote {
                        path: path.clone(),
                        target: target.clone(),
                    },
                    TaskStatus::Failed { message } => {
                        FileState::Error(format!("上传失败 · {message}"))
                    }
                    TaskStatus::Cancelled => FileState::Error("已取消上传".into()),
                    TaskStatus::Unknown => {
                        FileState::Error("上传结果未知，请先核对远程文件".into())
                    }
                }
            }
        }
    }
    pub(crate) fn sync_file_send(&mut self, w: &Window, cx: &mut Context<Self>) {
        let Some(id) = self.chat.current_session else {
            return;
        };
        let Some(files) = self.workspace.attachments.get(&id) else {
            return;
        };
        let Some(current) = files.intent.as_ref() else {
            return;
        };
        if !current.draft.still_current(self, cx)
            || self.settings_open
            || self.workspace.picker.is_some()
            || self.workspace.native.page.is_some()
            || self.chat.active_for(id).is_some()
        {
            self.cancel_send_intent(id);
            return;
        }
        if files.busy()
            || self.palette_open
            || self.file_dialog_open()
            || self.workspace.menu.is_some()
        {
            return;
        }
        let Some(files) = self.workspace.attachments.get_mut(&id) else {
            return;
        };
        let Some(intent) = files.intent.take() else {
            return;
        };
        if !files.ready() {
            return;
        }
        let keys: Vec<_> = files.items.iter().map(|i| i.key).collect();
        cx.defer_in(w, move |a, w, cx| {
            if a.chat.current_session == Some(id)
                && a.send_scope() == intent.scope
                && intent.draft.still_current(a,cx)
                && !a.palette_open
                && !a.file_dialog_open()
                && a.workspace.menu.is_none()
                && !a.connecting()
                && !a.chat.active_in_current()
                && !a.settings_open
                && a.workspace.native.page.is_none()
                && a.workspace.picker.is_none()
                && a.workspace
                    .attachments
                    .get(&id)
                    .is_some_and(|f| f.ready() && f.items.iter().map(|i| i.key).eq(keys))
            {
                a.send_message(w, cx)
            } else {
                if a.chat.current_session == Some(id) {
                    a.notify_error(a.lang().pick("发送条件已变化，附件和草稿已保留，请核对后发送。","The send context changed. Review the draft and attachments before sending."));
                }
                cx.notify()
            }
        });
    }
    pub(crate) fn attach_server_drop(
        &mut self,
        paths: &gpui::ExternalPaths,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.chat.current_session {
            cx.stop_propagation();
            self.attach_paths(id, paths.paths().to_vec(), true, cx)
        }
    }
    pub(crate) fn attach_model_drop(
        &mut self,
        paths: &gpui::ExternalPaths,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.chat.current_session {
            self.attach_paths(id, paths.paths().to_vec(), false, cx)
        }
    }
    fn attach_paths(
        &mut self,
        id: SessionId,
        paths: Vec<PathBuf>,
        upload: bool,
        cx: &mut Context<Self>,
    ) {
        if self.chat.current_session != Some(id) || paths.is_empty() {
            return;
        }
        self.cancel_send_intent(id);
        let count = self
            .workspace
            .attachments
            .get(&id)
            .map_or(0, |f| f.items.len());
        if count + paths.len() > MAX_FILES {
            self.workspace.error = Some("每次最多添加 8 个附件。".into());
            cx.notify();
            return;
        }
        self.workspace.error = None;
        for file in paths {
            let list = self.workspace.attachments.entry(id).or_default();
            if list.items.iter().any(|i| {
                i.origin.local() == Some(&file) && matches!(i.origin, Origin::Upload(_)) == upload
            }) {
                continue;
            }
            let name = file
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let key = Uuid::new_v4();
            list.items.push(Item {
                key,
                name,
                route: if upload { Route::Server } else { Route::Chat },
                also: None,
                origin: if upload {
                    Origin::Upload(file)
                } else {
                    Origin::Inline(file)
                },
                state: FileState::Reading,
            });
            self.load_item(id, key, cx);
        }
        cx.notify();
    }
    pub(crate) fn switch_attachment(
        &mut self,
        id: SessionId,
        key: Uuid,
        route: Route,
        cx: &mut Context<Self>,
    ) {
        if self.chat.current_session != Some(id) {
            return;
        }
        let Some(files) = self.workspace.attachments.get_mut(&id) else {
            return;
        };
        let Some(next) = files
            .items
            .iter_mut()
            .find(|i| i.key == key)
            .and_then(|i| i.switch(route))
        else {
            return;
        };
        files.intent = None;
        files.preview = None;
        self.workspace.error = None;
        self.load_item(id, next, cx);
        cx.notify()
    }
    fn load_item(&mut self, id: SessionId, key: Uuid, cx: &mut Context<Self>) {
        let lang = self.lang();
        let Some(item) = self
            .workspace
            .attachments
            .get_mut(&id)
            .and_then(|fs| fs.items.iter_mut().find(|i| i.key == key))
        else {
            return;
        };
        item.also = None;
        item.state = FileState::Reading;
        if let Origin::Clipboard { image, staged } = &mut item.origin {
            // Switching back to chat drops the previous temporary server copy.
            *staged = None;
            let image = image.clone();
            let route = item.route;
            let name = item.name.clone();
            run_background(
                cx,
                async move { paste::prepare(&image, &name, route) },
                move |a, (state, staged), _| {
                    let Some(files) = a.workspace.attachments.get_mut(&id) else {
                        return;
                    };
                    files.settle(key, state);
                    if let Some(item) = files.items.iter_mut().find(|i| i.key == key) {
                        if matches!(item.state, FileState::Local(_)) {
                            if let Origin::Clipboard { staged: saved, .. } = &mut item.origin {
                                *saved = staged;
                            }
                        }
                    }
                },
            );
            return;
        }
        let Some(path) = item.origin.local().cloned() else {
            return;
        };
        let upload = item.route == Route::Server;
        run_background(
            cx,
            async move { inspect(&path, lang, upload) },
            move |a, res, _| {
                if let Some(files) = a.workspace.attachments.get_mut(&id) {
                    files.settle(key, res)
                }
            },
        )
    }
    pub(crate) fn choose_attachment(&mut self, upload: bool, cx: &mut Context<Self>) {
        let Some(id) = self.chat.current_session else {
            return;
        };
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(
                (if upload {
                    self.lang().pick("上传附件到服务器", "Upload to server")
                } else {
                    self.lang().pick("添加到对话", "Add to chat")
                })
                .into(),
            ),
        });
        cx.spawn(async move |weak, cx| {
            let result = picker.await;
            let _ = weak.update(cx, |a, cx| match result {
                Ok(Ok(Some(paths))) => a.attach_paths(id, paths, upload, cx),
                Ok(Ok(None)) => (),
                _ => a.notify_error("无法打开文件选择器"),
            });
        })
        .detach();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn text_state(text: String) -> FileState {
        FileState::Model(Part::Text(text))
    }
    fn item(state: FileState) -> Item {
        Item {
            key: Uuid::new_v4(),
            name: "test.zip".into(),
            route: Route::Server,
            also: None,
            origin: Origin::Upload(PathBuf::from("test.zip")),
            state,
        }
    }
    #[test]
    fn delayed_numbered_answer_stays_bound_to_the_original_draft_and_question() {
        let id = MessageId::new();
        let draft = DeferredDraft {
            text: "1".into(),
            replying_to: Some(id),
            materials: 0,
        };
        assert!(draft.matches("1", 0, Some(id), Some(id)));
        assert!(!draft.matches("1", 0, None, Some(id)));
        assert!(!draft.matches("1", 0, Some(id), Some(MessageId::new())));
        assert!(!draft.matches("2", 0, Some(id), Some(id)));
        assert!(!draft.matches("1", 1, Some(id), Some(id)));
        let quoted = DeferredDraft {
            text: "  引用\n".into(),
            replying_to: None,
            materials: 1,
        };
        assert!(quoted.matches("  引用\n", 1, None, None));
        assert!(!quoted.matches("引用", 1, None, None));
    }
    #[test]
    fn preview_only_uses_the_selected_text_snapshot() {
        let mut f = Files {
            items: vec![
                item(text_state("first".into())),
                item(text_state("second".into())),
                item(FileState::Local(100)),
            ],
            ..Default::default()
        };
        assert_eq!(f.preview_text(), None);
        f.preview = Some(f.items[1].key);
        assert_eq!(f.preview_text(), Some(("test.zip", "second")));
        f.items.remove(1);
        assert_eq!(f.preview_text(), None);
        f.preview = Some(f.items[1].key);
        assert_eq!(f.preview_text(), None);
    }

    #[test]
    fn remote_reference_is_scoped_and_deduplicated() {
        let mut f = Files::default();
        let target = Target(ServerId::new(), "demo".into(), 22, "test".into());
        for _ in 0..2 {
            f.add_remote(target.clone(), "/srv/配置/app.conf".into())
                .unwrap();
        }
        assert_eq!(f.items.len(), 1);
        assert_eq!(f.items[0].name, "app.conf");
        assert!(f.items[0].origin.local().is_none());
        assert!(f.ready() && f.intent.is_none());
        assert!(f.compose(None).is_err());
        assert!(f
            .compose_for_node(Some(target.clone()), Some(1))
            .unwrap()
            .contains("仅节点 s2"));
        assert_eq!(
            f.compose(Some(target.clone())).unwrap(),
            "\n\n服务器附件路径 /srv/配置/app.conf"
        );
        assert!(f.add_remote(target, "/tmp/a\nother".into()).is_err());
    }
    #[test]
    fn explicit_upload_keeps_small_text_as_a_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("index.html");
        std::fs::write(&path, "<html/>").unwrap();
        let l = rust_ops_ui::theme::Language::Zh;
        assert!(matches!(inspect(&path, l, true), FileState::Local(7)));
        assert!(matches!(
            inspect(&path, l, false),
            FileState::Model(Part::Text(_))
        ));
    }
    #[test]
    fn send_requires_all_files_and_same_server() {
        let target = Target(ServerId::new(), "a".into(), 22, "demo".into());
        let mut f = Files {
            items: vec![item(FileState::Reading), item(text_state("data".into()))],
            ..Default::default()
        };
        assert!(f.busy() && !f.ready());
        assert!(f.compose(Some(target.clone())).is_err());
        f.settle(
            f.items[0].key,
            FileState::Remote {
                path: "/srv/test.zip".into(),
                target: target.clone(),
            },
        );
        assert!(f.ready());
        let t = f.compose(Some(target.clone())).unwrap();
        assert!(t.contains("/srv/test.zip") && t.contains("data"));
        let mut changed = target;
        changed.3 = "other".into();
        assert!(f.compose(Some(changed)).is_err());
    }
    #[test]
    fn stale_results_cannot_reattach_or_bypass_size_budget() {
        let mut f = Files {
            items: vec![
                item(FileState::Reading),
                item(text_state("x".repeat(TEXT_LIMIT))),
            ],
            ..Default::default()
        };
        f.settle(Uuid::new_v4(), text_state("late".into()));
        assert!(f.busy());
        f.settle(f.items[0].key, text_state("a".into()));
        assert!(!f.ready());
        let tmp = tempfile::tempdir().unwrap();
        let key = tmp.path().join("config.txt");
        std::fs::write(&key, "-----BEGIN OPENSSH PRIVATE KEY-----").unwrap();
        assert!(matches!(
            inspect(&key, rust_ops_ui::theme::Language::Zh, true),
            FileState::Error(_)
        ));
    }
}
