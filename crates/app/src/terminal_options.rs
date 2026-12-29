//! Per-install terminal preferences. No shell input, selection or WebView text is stored.
use crate::{
    gpui_app::DesktopApp,
    gpui_management::{note, switch},
};
use gpui::{div, prelude::*, px, ClickEvent, Context, Div, FontWeight};
use rust_ops_ui::{
    theme::mono_font,
    widgets::{button, ButtonKind},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct TerminalOptions {
    family: u8,
    font_size: u8,
    history: usize,
    warning_lines: usize,
    pub(crate) copy_selection: bool,
    preview_kib: u64,
    pub(crate) force_lf: bool,
    // Retain older installations' data for downgrade compatibility only.
    #[serde(rename = "browser_origins", skip_serializing_if = "Vec::is_empty")]
    legacy_browser_origins: Vec<String>,
}
impl Default for TerminalOptions {
    fn default() -> Self {
        Self {
            family: 0,
            font_size: 13,
            history: 10_000,
            warning_lines: 2,
            copy_selection: false,
            preview_kib: 128,
            force_lf: false,
            legacy_browser_origins: vec![],
        }
    }
}
impl TerminalOptions {
    pub(crate) fn font(&self) -> gpui::Font {
        let mut font = mono_font();
        if let Some(name) = match self.family {
            1 => Some("Consolas"),
            2 => Some("Lucida Console"),
            3 => Some("Courier New"),
            _ => None,
        } {
            font.family = name.into()
        }
        font
    }
    pub(crate) fn size(&self) -> f32 {
        self.font_size.clamp(11, 20) as f32
    }
    pub(crate) fn lines(&self) -> usize {
        self.history.clamp(500, 20_000)
    }
    pub(crate) fn warn(&self, text: &str, bracketed: bool) -> bool {
        // Only a shell which negotiated bracketed paste may receive multiple
        // lines without review. Otherwise each newline can run a command.
        text.contains('\n')
            && (!bracketed || text.split('\n').count() >= self.warning_lines.clamp(2, 10))
    }
    pub(crate) fn preview_limit(&self) -> u64 {
        (self.preview_kib.clamp(16, 128) * 1024).min(rust_ops_ssh::MAX_EDIT_BYTES)
    }
}
impl DesktopApp {
    pub(crate) fn terminal_settings(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let opts = &self.config.ui.terminal_options;
        let group = |label: &'static str| {
            div()
                .mt(px(8.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(label)
        };
        let choices = |key: &'static str,
                       label: &'static str,
                       values: &[(usize, &'static str)],
                       selected: usize,
                       update: fn(&mut TerminalOptions, usize)| {
            let mut row = div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(6.))
                .child(div().flex_1().min_w(px(128.)).child(label));
            for &(value, title) in values {
                row = row.child(
                    button(
                        &p,
                        if selected == value {
                            ButtonKind::Primary
                        } else {
                            ButtonKind::Secondary
                        },
                    )
                    .id(format!("terminal-option-{key}-{value}"))
                    .child(title)
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        update(&mut a.config.ui.terminal_options, value);
                        if key == "history" {
                            a.workspace
                                .native
                                .terminals
                                .history(a.config.ui.terminal_options.lines())
                        }
                        a.persist_config();
                        cx.notify()
                    })),
                );
            }
            row
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .text_size(p.text(13.))
            .child(group(l.pick("SSH 终端", "SSH terminal")))
            .child(choices(
                "font",
                l.pick("字体", "Font"),
                &[
                    (0, l.pick("系统默认", "Default")),
                    (1, "Consolas"),
                    (2, "Lucida Console"),
                    (3, "Courier New"),
                ],
                opts.family as usize,
                |o, v| o.family = v as u8,
            ))
            .child(choices(
                "size",
                l.pick("字号", "Text size"),
                &[
                    (11, "11"),
                    (12, "12"),
                    (13, "13"),
                    (14, "14"),
                    (16, "16"),
                    (18, "18"),
                    (20, "20"),
                ],
                opts.size() as usize,
                |o, v| o.font_size = v as u8,
            ))
            .child(
                div()
                    .rounded_md()
                    .bg(p.hover)
                    .p(px(12.))
                    .font(opts.font())
                    .text_size(p.text(opts.size()))
                    .child("ops@host  ~  $  0123456789  ·  服务状态"),
            )
            .child(choices(
                "history",
                l.pick("回滚行数", "History lines"),
                &[
                    (500, "500"),
                    (2000, "2,000"),
                    (5000, "5,000"),
                    (10000, "10,000"),
                    (20000, "20,000"),
                ],
                opts.lines(),
                |o, v| o.history = v,
            ))
            .child(note(
                &p,
                l.pick(
                    "调低上限会立即丢弃超出的终端历史。",
                    "Reducing the limit immediately drops older lines.",
                ),
            ))
            .child(choices(
                "paste",
                l.pick("粘贴前提醒", "Warn on paste"),
                &[
                    (2, l.pick("2 行", "2 lines")),
                    (5, l.pick("5 行", "5 lines")),
                    (10, l.pick("10 行", "10 lines")),
                ],
                opts.warning_lines,
                |o, v| o.warning_lines = v,
            ))
            .child(note(
                &p,
                l.pick(
                    "未启用括号粘贴的 Shell 始终确认多行粘贴。",
                    "Always confirm multiline pastes without bracketed paste support.",
                ),
            ))
            .child(
                switch(
                    &p,
                    "pty-copy-selection",
                    l.pick("选中自动复制", "Copy on selection"),
                    l.pick(
                        "在终端松开鼠标时复制选区到系统剪贴板。",
                        "Copy selected text to the clipboard on mouse release.",
                    ),
                    opts.copy_selection,
                )
                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                    let v = &mut a.config.ui.terminal_options.copy_selection;
                    *v = !*v;
                    a.persist_config();
                    cx.notify()
                })),
            )
            .child(group(l.pick("远程文件", "Remote files")))
            .child(choices(
                "preview",
                l.pick("SFTP 预览上限", "SFTP preview limit"),
                &[
                    (16, "16 KiB"),
                    (32, "32 KiB"),
                    (64, "64 KiB"),
                    (128, "128 KiB"),
                ],
                (opts.preview_limit() / 1024) as usize,
                |o, v| o.preview_kib = v as u64,
            ))
            .child(
                switch(
                    &p,
                    "sftp-preserve",
                    l.pick("保留原文件换行符", "Keep original line endings"),
                    l.pick(
                        "关闭后，新打开的文件在编辑保存时统一使用 LF。",
                        "When off, edits in newly opened files use LF on save.",
                    ),
                    !opts.force_lf,
                )
                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                    let v = &mut a.config.ui.terminal_options.force_lf;
                    *v = !*v;
                    a.persist_config();
                    cx.notify()
                })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conservative_defaults_and_limits() {
        let mut o: TerminalOptions = serde_json::from_str("{}").unwrap();
        assert!(o.warn("a\n", true));
        o.warning_lines = 5;
        assert!(o.warn("a\nb", false));
        assert!(!o.warn("a\nb", true));
        assert!(o.warn("a\nb\nc\nd\n", true));
        o.preview_kib = u64::MAX;
        assert_eq!(o.preview_limit(), rust_ops_ssh::MAX_EDIT_BYTES);
        assert!(!o.copy_selection && !o.force_lf && o.legacy_browser_origins.is_empty());
    }
}
