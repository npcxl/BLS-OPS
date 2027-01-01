//! Selection and message actions stay scoped to the originating message.
use super::*;
impl DesktopApp {
    pub(crate) fn quote_draft(&self, text: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |input, cx| input.add_quote(text, cx));
        self.focus_composer(w, cx);
    }

    pub(crate) fn message_menu(
        &mut self,
        id: rust_ops_common::ids::MessageId,
        selection: String,
        whole: std::sync::Arc<str>,
        point: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let mut menu = Menu::at(point);
        let l = self.lang();
        menu.message = true;
        let partial = !selection.is_empty() && !whole.is_empty() && selection != whole.as_ref();
        let text = if selection.is_empty() {
            whole.to_string()
        } else {
            selection
        };
        let copy = text.clone();
        menu.add(
            Icon::Copy,
            l.pick("复制", "Copy"),
            Hint::Shortcut("cmd-c"),
            !copy.is_empty(),
            move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone())),
        );
        let link = if !text.chars().any(char::is_whitespace)
            && (text.starts_with("http://")
                || text.starts_with("https://")
                || text.starts_with("www."))
        {
            crate::browser::http_url(&text)
        } else {
            None
        };
        menu.add(
            Icon::Chat,
            l.pick("添加到对话", "Add to chat"),
            Hint::None,
            !text.is_empty(),
            move |a, w, cx| {
                a.quote_draft(&text, w, cx);
            },
        );
        if partial || link.is_some() {
            menu.separate();
        }
        if partial {
            menu.add(
                Icon::Copy,
                l.pick("复制整条消息", "Copy full message"),
                Hint::None,
                true,
                move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(whole.to_string())),
            );
        }
        if let Some(url) = link {
            menu.add(
                Icon::Globe,
                l.pick("在右侧打开", "Open in browser pane"),
                Hint::None,
                true,
                move |a, w, cx| a.open_web_page(&url, w, cx),
            );
        }
        if !partial && !self.chat.active_in_current() {
            if let Some(m) = self
                .chat
                .messages
                .iter()
                .find(|m| m.id == id && matches!(m.role.as_str(), "user" | "assistant"))
            {
                menu.separate();
                menu.add(
                    Icon::GitFork,
                    l.pick("从此处分支", "Fork from here"),
                    Hint::None,
                    m.error.is_none() && !m.cancelled,
                    move |a, w, cx| a.branch_at(id, false, w, cx),
                );
                if m.role == "assistant" {
                    menu.add(
                        Icon::Refresh,
                        l.pick("重新生成文本（新分支）", "Regenerate text in branch"),
                        Hint::None,
                        true,
                        move |a, w, cx| a.branch_at(id, true, w, cx),
                    );
                }
            }
        }
        self.show_menu(menu, cx);
    }
}
