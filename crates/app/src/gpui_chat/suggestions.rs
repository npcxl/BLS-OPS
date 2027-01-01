//! Suggestions insert an inspectable draft only. Re-resolve the selected row at click time.
use super::*;
use gpui::{KeystrokeEvent, Window};
#[derive(Clone, PartialEq)]
struct Entry(String, String, String);

impl Entry {
    fn icon(&self, p: &OpsPalette) -> AnyElement {
        let glyph = match self.0.as_str() {
            "内置技能" => skill_icon(&self.1),
            "技能" => Icon::Sparkles,
            "工作流" => match self.2.trim() {
                "/compact" => Icon::Shrink,
                "/fork" => Icon::GitFork,
                "/regenerate" => Icon::GitBranch,
                "/cron" | "/自动化" => Icon::CalendarClock,
                "/workspace" => Icon::Home,
                "/rewind" => Icon::Rollback,
                "/policy" => Icon::Scale,
                "/plan" => Icon::Lightbulb,
                "/grill-me" => Icon::HelpCircle,
                "/值守" => Icon::ScanSearch,
                "/发布" => Icon::Deploy,
                "/opskey" => Icon::KeyRound,
                "打开 MCP 市场" => Icon::Modules,
                "加入记忆" => Icon::Memory,
                _ => Icon::Workflow,
            },
            "MCP" => Icon::Plug,
            "服务器" => Icon::Server,
            "数据库" => Icon::Database,
            "记忆" => Icon::Memory,
            "远程目录" => Icon::Folder,
            "远程文件" => return crate::file_icons::file(&self.1, 15., p),
            "服务" => Icon::ServiceUnit,
            "终端 · 最近 50 行" => Icon::Terminal,
            "当前网页 · 引用摘要" => Icon::Globe,
            _ => Icon::Chat,
        };
        glyph.tinted(15., p.fg_muted)
    }
}

impl DesktopApp {
    fn completions(&self, query: &str) -> Vec<Entry> {
        let mut rows = Vec::new();
        let filter = query[1..].to_lowercase();
        let mut add = |cat: &str, label: &str, value: String| {
            if rows.len() < 120
                && (filter.is_empty()
                    || label.to_lowercase().contains(&filter)
                    || cat.to_lowercase().contains(&filter)
                    || value.starts_with(&format!("/{filter}")))
            {
                rows.push(Entry(cat.to_owned(), label.to_owned(), value))
            }
        };
        if query.starts_with('/') {
            for (label, value) in [
                ("自动化", "/自动化 "),
                ("Cron 巡检", "/cron "),
                ("切换工作区", "/workspace"),
                ("从此处分支", "/fork"),
                ("在新分支重新生成文本", "/regenerate"),
                ("预览备份恢复", "/rewind"),
                ("压缩历史上下文", "/compact"),
                ("本地试判命令权限", "/policy "),
                ("本次先规划", "/plan "),
                ("先问清需求", "/grill-me "),
                ("安全值守", "/值守 "),
                ("发布", "/发布 "),
                ("记忆", "加入记忆 "),
                ("服务清单", "查看所有服务及异常状态，仅读取。"),
                (
                    "排查日志",
                    "只读检查最近的错误日志，按影响分组，列出证据和建议。",
                ),
                ("MCP 市场", "打开 MCP 市场"),
                ("OPSKey", "/opskey"),
            ] {
                add("工作流", label, value.to_string());
            }
            for (name, value) in &self.config.ui.work.skills {
                add("技能", name, value.clone())
            }
            for (name, guide) in rust_ops_agent::runner::builtin_skills() {
                add("内置技能", name, format!("【{name}】{guide} "))
            }
        } else {
            add("终端 · 最近 50 行", "terminal", String::new());
            add("当前网页 · 引用摘要", "browser", String::new());
            add(
                "记忆",
                "已保存的记忆",
                "请参考此目标的已保存记忆，区分记忆和当前事实。".into(),
            );
            add(
                "MCP",
                "搜索已连接的工具",
                "优先检索已授权的本地 MCP 工具。".into(),
            );
            let id = self.selected_server.map(|s| s.to_string());
            for m in self
                .workspace
                .memory
                .items
                .iter()
                .filter(|m| m.server_id.is_none() || m.server_id == id)
                .take(6)
            {
                add(
                    "记忆",
                    &m.title,
                    format!("引用记忆：{} ", rust_ops_common::opskey::mask(&m.content)),
                )
            }
            for s in self.servers.iter().take(12) {
                add("服务器", &s.name, format!("@{} ", s.name))
            }
            for db in self.config.ui.database_profiles.iter().take(8) {
                let name = db.group_label().1;
                add("数据库", &name, format!("数据库「{name}」 "))
            }
            let files = &self.workspace.files;
            if self.file_target().is_some() && self.file_target() == files.target && !files.pending
            {
                for f in files
                    .entries
                    .iter()
                    .filter(|f| !f.name.chars().any(char::is_control))
                {
                    if let Ok(path) = serde_json::to_string(&f.path) {
                        let category = if f.kind == rust_ops_ssh::KIND_DIRECTORY {
                            "远程目录"
                        } else {
                            "远程文件"
                        };
                        add(category, &f.name, format!("{path} "))
                    }
                }
            }
            for c in &self.workspace.mcp.local {
                add(
                    "MCP",
                    &c.name,
                    format!("请检索已授权的 MCP 连接「{}」的适用工具 ", c.name),
                )
            }
            let cache = self.render_messages.borrow();
            if let Some(snapshot) = cache
                .iter()
                .rev()
                .flat_map(|m| {
                    m.service_cards
                        .values()
                        .chain(m.history_layout.cards.iter())
                })
                .find(|s| Some(s.server) == self.selected_server)
            {
                for item in &snapshot.items {
                    add(
                        "服务",
                        &item.name,
                        format!("{} 服务「{}」 ", item.kind, item.name),
                    )
                }
            }
            for session in self.chat.sessions.iter().take(12) {
                add(
                    "会话标题",
                    &session.title,
                    format!("参考会话标题「{}」 ", session.title),
                )
            }
        }
        rows
    }
    fn apply_choice(&mut self, q: &str, entry: Entry, w: &mut Window, cx: &mut Context<Self>) {
        if self.composer.read(cx).completion() != Some(q) || !self.completions(q).contains(&entry) {
            return;
        }
        let Entry(_, label, mut value) = entry;
        if label == "terminal" && value.is_empty() {
            let Some(output) = self.terminal_reference() else {
                self.notify_error("当前会话没有可引用的终端输出。");
                return;
            };
            value = output;
        }
        let web = label == "browser" && value.is_empty();
        self.composer
            .update(cx, |i, cx| i.complete(q, &value, w, cx));
        if web {
            self.quote_browser(w, cx)
        }
        self.focus_composer(w, cx);
    }
    pub(crate) fn work_key(
        &mut self,
        event: &KeystrokeEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.workspace.menu.is_some() {
            return false;
        }
        if self.custom_key(event, w, cx) {
            cx.stop_propagation();
            return true;
        }
        if !self.decision_keys_enabled()
            || self.palette_open
            || !self.composer.read(cx).focus_handle_clone().is_focused(w)
            || self.composer.read(cx).composing()
        {
            return false;
        }
        let k = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        if k == "enter" && self.config.ui.work.ctrl_enter && m.control && !m.alt && !m.shift {
            self.send_message(w, cx)
        } else if !m.modified() && matches!(k, "up" | "down" | "tab" | "enter" | "escape") {
            let q = self.composer.read(cx).completion().map(str::to_string);
            let rows = q
                .as_ref()
                .filter(|s| {
                    self.workspace.work.dismissed.as_ref() != Some(*s) && s.as_str() != "/opskey"
                })
                .map(|q| self.completions(q))
                .unwrap_or_default();
            if !rows.is_empty() {
                let pos = self.workspace.work.cursor.min(rows.len() - 1);
                match k {
                    "escape" => self.workspace.work.dismissed = q,
                    "up" => self.workspace.work.cursor = (pos + rows.len() - 1) % rows.len(),
                    "down" => self.workspace.work.cursor = (pos + 1) % rows.len(),
                    _ => self.apply_choice(q.as_deref().unwrap(), rows[pos].clone(), w, cx),
                }
            } else if k == "enter" && self.config.ui.work.ctrl_enter {
                w.dispatch_action(Box::new(rust_ops_ui::text_area::InsertNewline), cx)
            } else {
                return false;
            }
        } else {
            return false;
        }
        cx.stop_propagation();
        cx.notify();
        true
    }
    pub(super) fn suggestions(
        &self,
        p: &OpsPalette,
        _: &Language,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let query = self.composer.read(cx).completion()?.to_owned();
        if self.workspace.work.dismissed.as_ref() == Some(&query) || query == "/opskey" {
            return None;
        }
        let rows = self.completions(&query);
        if rows.is_empty() {
            return None;
        }
        let pos = self.workspace.work.cursor.min(rows.len() - 1);
        let mut bar = div()
            .id("composer-choices")
            .occlude()
            .absolute()
            .bottom_full()
            .left(px(0.))
            .right(px(0.))
            .mb(px(8.))
            .rounded(px(10.))
            .border_1()
            .border_color(p.line_strong)
            .bg(p.surface1)
            .shadow(vec![gpui::BoxShadow::new(
                px(0.),
                px(4.),
                gpui::black().opacity(if p.dark { 0.30 } else { 0.10 }),
            )
            .blur_radius(px(16.))])
            .flex()
            .flex_col()
            .min_w(px(0.))
            .p(px(5.))
            .gap(px(2.));
        let start = pos.saturating_sub(3).min(rows.len().saturating_sub(5));
        let count = rows.len();
        for (i, entry) in rows.into_iter().enumerate().skip(start).take(5) {
            let q = query.clone();
            bar = bar.child(
                div()
                    .id(("completion", i))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .gap(px(8.))
                    .rounded_md()
                    .py(px(5.))
                    .px(px(8.))
                    .text_size(p.text(13.))
                    .when(i == pos, |d| d.bg(p.active))
                    .child(entry.icon(p))
                    .hover(move |s| s.bg(p.hover))
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .truncate()
                            .child(entry.1.clone()),
                    )
                    .child(
                        div()
                            .text_color(p.fg_muted)
                            .text_size(p.text(12.))
                            .child(entry.0.clone()),
                    )
                    .when(i == pos, |d| d.child(format!("{} / {count}  ↵", i + 1)))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.apply_choice(&q, entry.clone(), w, cx)
                    })),
            )
        }
        Some(bar.into_any_element())
    }
}
