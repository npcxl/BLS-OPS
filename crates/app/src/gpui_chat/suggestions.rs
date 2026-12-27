//! Optional local completions. Only insert text, never send or change the target.
use super::*;
impl DesktopApp {
    pub(super) fn suggestions(
        &self,
        p: &OpsPalette,
        l: &Language,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let query = self.composer.read(cx).completion()?.to_owned();
        let filter = query[1..].to_lowercase();
        let mut rows = Vec::new();
        let target = self.file_target();
        let gen = self.workspace.files.generation;
        if query.starts_with('/') {
            for (label,value) in [
                (l.pick("自动化","Schedule"),"/自动化 "),
                (l.pick("安全值守","Security"),"/值守 "),
                (l.pick("发布","Publish"),"/发布 "),
                (l.pick("记忆","Remember"),l.pick("加入记忆 ","remember ")),
                (l.pick("服务清单","Services"),l.pick("查看所有服务及异常状态，仅读取。","List services and anomalies. Read only.")),
                (l.pick("排查日志","Inspect logs"),l.pick("只读检查最近的错误日志，按影响分组，列出证据和建议。","Check recent logs without changes. Group errors by impact and suggest next steps.")),
                (l.pick("MCP 市场","MCP Market"),"打开 MCP 市场"),
            ] {
                if label.to_lowercase().contains(&filter)||value.to_lowercase().contains(&filter) {
                    rows.push((label.to_string(),value.to_string()));
                }
            }
        } else {
            let files = &self.workspace.files;
            if target.is_none() || target != files.target || files.pending {
                return None;
            }
            for f in files
                .entries
                .iter()
                .filter(|f| {
                    !f.name.chars().any(char::is_control) && f.name.to_lowercase().contains(&filter)
                })
                .take(5)
            {
                rows.push((
                    f.name.clone(),
                    format!("{} ", serde_json::to_string(&f.path).ok()?),
                ));
            }
        }
        if rows.is_empty() {
            return None;
        }
        let mut bar = div()
            .id("composer-choices")
            .flex()
            .flex_wrap()
            .overflow_y_scroll()
            .max_h(px(96.))
            .px(px(10.))
            .pt(px(6.))
            .gap(px(4.));
        for (i, (label, value)) in rows.into_iter().enumerate() {
            let q = query.clone();
            bar = bar.child(
                button(p, ButtonKind::Secondary)
                    .id(("composer-choice", i))
                    .max_w(px(210.))
                    .child(div().min_w(px(0.)).truncate().child(label))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        if q.starts_with('@')
                            && (target != a.file_target() || gen != a.workspace.files.generation)
                        {
                            return;
                        }
                        a.composer
                            .update(cx, |input, cx| input.complete(&q, &value, w, cx));
                        a.focus_composer(w, cx)
                    })),
            );
        }
        Some(bar.into_any_element())
    }
}
