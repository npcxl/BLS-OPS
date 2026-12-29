//! History labels describe a particular turn, never the permissions of the next request.
use super::*;
use gpui::Div;
use rust_ops_agent::PermissionMode;
fn local_day(t: i64) -> Option<chrono::NaiveDate> {
    Local
        .timestamp_millis_opt(t)
        .single()
        .map(|t| t.date_naive())
}
impl timeline::Timeline<'_> {
    pub(super) fn date_line(&self) -> Option<Div> {
        if self.app.config.ui.hide_timestamps {
            return None;
        }
        let day = local_day(self.message.created_at)?;
        let today = Local::now().date_naive();
        let prev = self
            .index
            .checked_sub(1)
            .and_then(|i| self.app.chat.messages.get(i));
        if prev.map_or(day == today, |m| local_day(m.created_at) == Some(day)) {
            return None;
        }
        let label = if day == today {
            self.lang.pick("今天", "Today").to_owned()
        } else if Some(day) == today.pred_opt() {
            self.lang.pick("昨天", "Yesterday").to_owned()
        } else {
            day.format("%Y/%m/%d").to_string()
        };
        let p = self.p;
        let line = || div().h(px(1.)).flex_1().bg(p.hairline);
        Some(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.))
                .mb(px(5.))
                .text_size(p.text(11.5))
                .text_color(p.fg_subtle)
                .child(line())
                .child(label)
                .child(line()),
        )
    }
    pub(super) fn sent_mode(&self) -> Option<PermissionMode> {
        let at = if self.message.is_user() {
            self.index
        } else {
            self.index.checked_sub(1)?
        };
        let m = self.app.chat.messages.get(at)?;
        if m.role != "user" {
            return None;
        }
        m.sent_access
    }
    pub(super) fn different_access(&self) -> Option<String> {
        let mode = self.sent_mode()?;
        if self.app.access_target().is_none() || mode == self.app.access() {
            return None;
        }
        self.access_at_send()
    }
    pub(super) fn access_at_send(&self) -> Option<String> {
        let l = self.lang;
        let label = match self.sent_mode()? {
            PermissionMode::Full => l.pick("完全访问", "Full access"),
            PermissionMode::Ask => l.pick("按需确认", "Ask"),
            PermissionMode::ReadOnly => l.pick("只读", "Read only"),
        };
        Some(format!(
            "{}{}  ·  ",
            l.pick("发送时为", "Sent with "),
            label
        ))
    }
}
