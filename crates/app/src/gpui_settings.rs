//! Native full-workspace settings, appearance and model provider management.
use crate::gpui_pages::{page_header, page_link, page_navigation};
use gpui::prelude::*;
use gpui::{div, px, relative, AnyElement, ClickEvent, Context, Div, Entity, FontWeight};
use rust_ops_ui::icons::{Icon, MotionIcon};

use rust_ops_ui::text_input::TextInput;
use rust_ops_ui::theme::{shortcut_label, Language, OpsPalette, ThemeMode};
use rust_ops_ui::widgets::{badge, button, h_line, ButtonKind};

use crate::gpui_app::{DesktopApp, SettingsTab};
use crate::gpui_panels::{empty_hint, meta_line, section_label, shortcut_row};

impl DesktopApp {
    pub(crate) fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let lang = self.lang();
        let (heading, tabs) = self.settings_tab.navigation(lang);
        let tab_title = self.settings_tab.label(lang);
        let nav = page_navigation(&p, heading)
            .h_auto()
            .min_h(relative(1.))
            .gap(px(4.))
            .children(tabs.iter().copied().map(|tab| {
                let (icon, label) = (tab.icon(), tab.label(lang));
                page_link(
                    format!("settings-tab-{tab:?}"),
                    &p,
                    icon,
                    self.settings_tab == tab,
                )
                .active(|s| s.opacity(0.68))
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.select_management_tab(tab, cx);
                }))
            }))
            .child(div().flex_1())
            .child(
                div()
                    .px(px(12.))
                    .text_size(p.text(12.))
                    .text_color(p.fg_subtle)
                    .child(format!("BLS-OPS  v{}", env!("CARGO_PKG_VERSION"))),
            );
        let body = match self.settings_tab {
            SettingsTab::Appearance => self.settings_appearance(&p, &lang, cx),
            SettingsTab::Model => self.settings_model(&p, &lang, cx),
            SettingsTab::Access => div().child(self.render_access(cx)),
            SettingsTab::Memory => self.memory_page(cx),
            SettingsTab::Market | SettingsTab::Connections => self.mcp_page(cx),
            SettingsTab::About => self.settings_about(&p, &lang, cx),
            tab => self.settings_detail(tab, cx),
        };

        let header = page_header(&p, tab_title).child(
            button(&p, ButtonKind::Ghost)
                .id("close-settings")
                .motion_icon(Icon::Close, 15., p.icon())
                .child(lang.pick("关闭", "Close"))
                .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_settings(w, cx))),
        );
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .id("management-nav")
                    .flex_none()
                    .h_full()
                    .overflow_y_scroll()
                    .child(nav),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(
                        div()
                            .id(format!("settings-body-{:?}", self.settings_tab))
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .px(px(28.))
                            .pb(px(28.))
                            .child(div().w_full().max_w(px(860.)).child(body)),
                    ),
            )
            .into_any_element()
    }

    fn settings_appearance(&self, p: &OpsPalette, lang: &Language, cx: &mut Context<Self>) -> Div {
        let theme_cards = div().flex().flex_row().gap(px(10.)).children(
            [
                (ThemeMode::System, lang.pick("跟随系统", "System")),
                (ThemeMode::Light, lang.pick("浅色", "Light")),
                (ThemeMode::Dark, lang.pick("深色", "Dark")),
            ]
            .into_iter()
            .map(|(mode, label)| {
                let selected = self.config.ui.theme == mode;
                let preview = match mode {
                    ThemeMode::Light => OpsPalette::light(),
                    ThemeMode::Dark => OpsPalette::dark(),
                    ThemeMode::System => {
                        if self.system_dark {
                            OpsPalette::dark()
                        } else {
                            OpsPalette::light()
                        }
                    }
                };
                div()
                    .id(format!("theme-card-{label}"))
                    .active(|s| s.opacity(0.68))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .p(px(8.))
                    .rounded_lg()
                    .border_1()
                    .border_color(if selected { p.fg } else { p.line })
                    .bg(if selected { p.surface2 } else { p.surface1 })
                    .cursor_pointer()
                    .hover(move |s| s.border_color(p.line_strong))
                    .child(
                        div()
                            .w_full()
                            .h(px(66.))
                            .rounded_md()
                            .bg(preview.content)
                            .border_1()
                            .border_color(preview.line)
                            .flex()
                            .flex_row()
                            .overflow_hidden()
                            .child(
                                div()
                                    .w(px(44.))
                                    .h_full()
                                    .bg(preview.app)
                                    .border_r_1()
                                    .border_color(preview.hairline)
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.))
                                    .p(px(7.))
                                    .child(
                                        div()
                                            .w(px(20.))
                                            .h(px(5.))
                                            .rounded(px(2.))
                                            .bg(preview.fg.opacity(0.55)),
                                    )
                                    .child(
                                        div()
                                            .w(px(26.))
                                            .h(px(4.))
                                            .rounded(px(2.))
                                            .bg(preview.fg.opacity(0.18)),
                                    )
                                    .child(
                                        div()
                                            .w(px(18.))
                                            .h(px(4.))
                                            .rounded(px(2.))
                                            .bg(preview.fg.opacity(0.18)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .p(px(9.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.))
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(5.))
                                            .rounded(px(2.))
                                            .bg(preview.fg.opacity(0.7)),
                                    )
                                    .child(
                                        div()
                                            .w(relative(0.7))
                                            .h(px(4.))
                                            .rounded(px(2.))
                                            .bg(preview.fg.opacity(0.22)),
                                    )
                                    .child(
                                        div()
                                            .w(relative(0.5))
                                            .h(px(4.))
                                            .rounded(px(2.))
                                            .bg(preview.fg.opacity(0.22)),
                                    )
                                    .child(
                                        div()
                                            .mt(px(4.))
                                            .px(px(6.))
                                            .py(px(2.))
                                            .rounded(px(3.))
                                            .bg(preview.accent)
                                            .w(px(28.))
                                            .h(px(8.)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(p.text(12.))
                                    .font_weight(if selected {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .child(label),
                            )
                            .child(div().size(px(7.)).rounded_full().bg(if selected {
                                p.ai
                            } else {
                                p.line
                            })),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.config.ui.theme = mode;
                        cx.notify();
                    }))
            }),
        );

        let lang_row = self.segmented_row(
            p,
            cx,
            "language",
            &[
                ("简体中文", self.config.ui.language == Language::Zh, 0),
                ("English", self.config.ui.language == Language::En, 1),
            ],
            |this, index| {
                this.config.ui.language = if index == 1 {
                    Language::En
                } else {
                    Language::Zh
                };
            },
        );
        let scale_row = self.segmented_row(
            p,
            cx,
            "font-scale",
            &[
                (
                    lang.pick("紧凑 90%", "Compact 90%"),
                    (self.config.ui.font_scale - 0.9).abs() < 0.025,
                    0,
                ),
                (
                    lang.pick("标准 100%", "Standard 100%"),
                    (self.config.ui.font_scale - 1.0).abs() < 0.025,
                    1,
                ),
                (
                    lang.pick("舒适 115%", "Comfortable 115%"),
                    (self.config.ui.font_scale - 1.15).abs() < 0.025,
                    2,
                ),
            ],
            |this, index| {
                this.config.ui.font_scale = match index {
                    0 => 0.9,
                    2 => 1.15,
                    _ => 1.0,
                };
            },
        );

        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(setting_block(
                p,
                lang.pick("主题", "Theme"),
                lang.pick(
                    "跟随系统设置，或固定使用浅色或深色主题。",
                    "Match your system or choose a light or dark theme.",
                ),
                theme_cards,
            ))
            .child(h_line(p.hairline))
            .child(setting_block(
                p,
                lang.pick("界面语言", "Language"),
                lang.pick(
                    "切换后立即生效，并在下次启动继续保留。",
                    "Applies immediately and is kept for the next launch.",
                ),
                lang_row,
            ))
            .child(setting_block(
                p,
                lang.pick("界面字号", "Font scale"),
                lang.pick(
                    "按比例缩放界面文字，适配高 DPI 显示器与阅读习惯。",
                    "Scales interface text for high-DPI displays and readability.",
                ),
                scale_row,
            ))
            .child(setting_block(p,lang.pick("工作区布局","Workspace layout"),
                lang.pick("展开对话和远程文件，恢复默认栏宽并收起左下角工作区。","Show chats and remote files, reset column widths and collapse the workspace shortcuts."),
                div().flex().child(button(p,ButtonKind::Secondary).id("restore-layout")
                    .child(lang.pick("恢复三栏布局","Restore three columns")).on_click(cx.listener(|a,_:&ClickEvent,w,cx|a.restore_workspace_layout(w,cx))))))
    }

    fn segmented_row(
        &self,
        p: &OpsPalette,
        cx: &mut Context<Self>,
        key: &'static str,
        options: &[(&'static str, bool, usize)],
        apply: fn(&mut Self, usize),
    ) -> Div {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .children(options.iter().map(|(label, selected, index)| {
                let selected = *selected;
                let index = *index;
                div()
                    .id(format!("segment-{key}-{index}"))
                    .active(|s| s.opacity(0.68))
                    .px(px(12.))
                    .py(px(6.))
                    .rounded_md()
                    .bg(if selected { p.accent } else { p.surface1 })
                    .border_1()
                    .border_color(if selected { p.accent } else { p.line })
                    .text_color(if selected { p.on_accent } else { p.fg_muted })
                    .text_size(p.text(12.))
                    .font_weight(if selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .cursor_pointer()
                    .hover(move |s| {
                        if selected {
                            s.bg(p.accent_hover)
                        } else {
                            s.bg(p.hover)
                        }
                    })
                    .child(*label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        apply(this, index);
                        cx.notify();
                    }))
            }))
    }

    fn settings_model(&self, p: &OpsPalette, lang: &Language, cx: &mut Context<Self>) -> Div {
        let effective_default = self.default_provider.as_ref().map(|record| record.id);
        let mut column = div().flex().flex_col().gap(px(10.));
        column = column.child(section_label(
            p,
            lang.pick("已保存的模型提供商", "Saved providers"),
        ));
        if self.providers.is_empty() {
            column = column.child(empty_hint(
                p,
                lang.pick(
                    "还没有配置模型提供商，填写下方表单即可添加。",
                    "No providers configured yet. Use the form below to add one.",
                ),
            ));
        }
        for provider in self.providers.clone() {
            let id = provider.id;
            let is_default = effective_default == Some(id);
            let actions = if self.pending_delete_provider == Some(id) {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .flex_none()
                    .child(
                        div()
                            .text_size(p.text(11.))
                            .text_color(p.danger)
                            .child(lang.pick("确认删除？", "Delete this?")),
                    )
                    .child(small_kind_button(
                        p,
                        cx,
                        ButtonKind::Danger,
                        format!("confirm-delete-{id}"),
                        lang.pick("确认删除", "Delete"),
                        move |this, window, cx| this.confirm_delete_provider(id, window, cx),
                    ))
                    .child(small_button(
                        p,
                        cx,
                        format!("cancel-delete-{id}"),
                        lang.pick("取消", "Cancel"),
                        move |this, _window, cx| this.cancel_delete_provider(cx),
                    ))
            } else {
                let mut group = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .flex_none();
                if !is_default {
                    group = group.child(small_button(
                        p,
                        cx,
                        format!("make-default-{}", id),
                        lang.pick("设为默认", "Set default"),
                        move |this, _window, cx| this.set_default_provider(id, cx),
                    ));
                }
                group
                    .child(small_button(
                        p,
                        cx,
                        format!("edit-provider-{}", id),
                        lang.pick("编辑", "Edit"),
                        move |this, window, cx| this.edit_provider(id, window, cx),
                    ))
                    .child(small_button(
                        p,
                        cx,
                        format!("delete-provider-{}", id),
                        lang.pick("删除", "Delete"),
                        move |this, _window, cx| this.request_delete_provider(id, cx),
                    ))
            };
            let row = div()
                .w_full()
                .px(px(12.))
                .py(px(10.))
                .rounded_lg()
                .bg(p.app)
                .border_1()
                .border_color(p.line)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .min_w(px(0.))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .text_size(p.text(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(provider.name.clone()),
                                )
                                .when(is_default, |this| {
                                    this.child(badge(p, lang.pick("默认", "Default"), p.success))
                                })
                                .when(provider.allow_insecure_http, |this| {
                                    this.child(badge(p, "HTTP", p.warning))
                                }),
                        )
                        .child(
                            div()
                                .text_size(p.text(11.))
                                .text_color(p.fg_subtle)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(format!("{} · {}", provider.base_url, provider.model)),
                        ),
                )
                .child(actions);
            column = column.child(row);
        }

        column = column.child(h_line(p.hairline)).child(section_label(
            p,
            if self.editing_provider.is_some() {
                lang.pick("编辑模型提供商", "Edit provider")
            } else {
                lang.pick("添加模型提供商", "Add provider")
            },
        ));
        if self.editing_provider.is_none() {
            column = column.child(self.provider_presets(cx));
        }
        column = column
            .child(label_input(
                p,
                lang.pick("名称", "Name"),
                self.form_name.clone(),
            ))
            .child(label_input(
                p,
                lang.pick("接口地址", "Base URL"),
                self.form_base_url.clone(),
            ))
            .child(label_input(
                p,
                lang.pick("模型", "Model"),
                self.form_model.clone(),
            ))
            .child(label_input(
                p,
                if self.editing_provider.is_some() {
                    lang.pick(
                        "API Key（留空保留已保存的 Key）",
                        "API key (leave empty to keep the saved key)",
                    )
                } else {
                    lang.pick("API Key", "API key")
                },
                self.form_api_key.clone(),
            ));

        if let Some(error) = &self.provider_error {
            column = column.child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded_md()
                    .bg(p.danger.opacity(0.08))
                    .border_1()
                    .border_color(p.danger.opacity(0.3))
                    .text_size(p.text(12.))
                    .text_color(p.danger)
                    .child(error.clone()),
            );
        }
        if let Some(notice) = &self.provider_notice {
            column = column.child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.success)
                    .child(notice.clone()),
            );
        }

        column
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        button(p, ButtonKind::Primary)
                            .id("save-provider")
                            .child(lang.pick("保存", "Save"))
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.save_provider(window, cx);
                            })),
                    )
                    .child(
                        button(p, ButtonKind::Secondary)
                            .id("test-provider")
                            .child(lang.pick("测试连接", "Test connection"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.test_provider(cx);
                            })),
                    )
                    .when(self.editing_provider.is_some(), |this| {
                        this.child(
                            button(p, ButtonKind::Ghost)
                                .id("reset-provider")
                                .child(lang.pick("取消编辑", "Cancel editing"))
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.reset_provider_form(window, cx);
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .text_size(p.text(11.))
                    .line_height(relative(1.5))
                    .text_color(p.fg_subtle)
                    .child(lang.pick(
                        "API Key 只写入系统凭据管理器，界面不回显，也不会保存到 SQLite。",
                        "API keys are stored only in the system credential manager, never echoed in the UI or saved to SQLite.",
                    )),
            )
    }

    fn settings_about(&self, p: &OpsPalette, lang: &Language, cx: &mut Context<Self>) -> Div {
        let renderer = if cfg!(target_os = "windows") {
            "GPUI · DirectX 11"
        } else if cfg!(target_os = "macos") {
            "GPUI · Metal"
        } else {
            "GPUI · GPU"
        };
        let mut column = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when_some(self.config.ui.import_report.as_ref(),|d,report| d
              .child(section_label(p, lang.pick("旧版 Work", "Previous Work data")))
              .child(div().text_color(p.fg_muted).text_size(p.text(12.)).child(if *lang==Language::Zh{report.summary()}else{report.english_summary()}))
              .child(div().text_color(p.fg_muted).text_size(p.text(12.)).child(lang.pick("密码和密钥仍在原系统凭据库中。定时任务和值守未启用。","Credentials remain in the original vault. No schedules or watches were enabled."))))
            .child(section_label(p, lang.pick("运行环境", "Runtime")))
            .child(meta_line(
                p,
                lang.pick("版本", "Version"),
                env!("CARGO_PKG_VERSION").to_owned(),
            ))
            .child(meta_line(
                p,
                lang.pick("平台", "Platform"),
                crate::platform::platform_summary(),
            ))
            .child(meta_line(
                p,
                lang.pick("界面渲染", "Renderer"),
                renderer.to_owned(),
            ))
            .child(meta_line(
                p,
                lang.pick("后台运行时", "Runtime"),
                format!(
                    "Tokio · {} {}",
                    self.runtime.worker_threads(),
                    lang.pick("线程", "threads")
                ),
            ))
            .child(meta_line(
                p,
                lang.pick("数据目录", "Data directory"),
                self.paths.data_dir().display().to_string(),
            ))
            .child(meta_line(
                p,
                lang.pick("数据库", "Database"),
                self.store.path().display().to_string(),
            ))
            .child(meta_line(
                p,
                lang.pick("日志目录", "Log directory"),
                self.paths.log_dir().display().to_string(),
            ))
            .child(h_line(p.hairline))
            .child(section_label(p, lang.pick("快捷键", "Shortcuts")));
        for (keys, zh, en) in [
            ("cmd-shift-p", "命令面板", "Command palette"),
            ("cmd-n", "新建对话", "New chat"),
            ("cmd-b", "切换侧边栏", "Toggle sidebar"),
            ("cmd-shift-b", "切换辅助面板", "Toggle auxiliary panel"),
            ("cmd-l", "聚焦输入框", "Focus composer"),
            ("cmd-,", "打开设置", "Open settings"),
            (
                "enter",
                "发送消息 / 保存提供商",
                "Send message / save provider",
            ),
            (
                "escape",
                "关闭弹层并返回输入框",
                "Close overlay and refocus composer",
            ),
        ] {
            column = column.child(shortcut_row(p, &shortcut_label(keys), lang.pick(zh, en)));
        }
        column = column.child(div().h(px(4.))).child(
            button(p, ButtonKind::Secondary)
                .id("about-self-check")
                .child(lang.pick("运行环境自检", "Run environment check"))
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.run_self_check(cx);
                })),
        );
        column.child(
            div()
                .pt(px(4.))
                .text_size(p.text(11.))
                .line_height(relative(1.5))
                .text_color(p.fg_subtle)
                .child(lang.pick(
                    "主窗口、对话、设置与辅助面板全部由 GPUI 绘制，无 WebView。",
                    "Window, chat, settings and auxiliary panels are all drawn by GPUI with no WebView.",
                )),
        )
    }
}

fn setting_block(p: &OpsPalette, title: &str, hint: &str, control: Div) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .text_size(p.text(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_owned()),
        )
        .child(
            div()
                .text_size(p.text(12.))
                .line_height(relative(1.5))
                .text_color(p.fg_muted)
                .child(hint.to_owned()),
        )
        .child(control)
}

fn label_input(p: &OpsPalette, label: &str, input: Entity<TextInput>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(p.text(11.))
                .text_color(p.fg_muted)
                .child(label.to_owned()),
        )
        .child(
            div()
                .w_full()
                .h(px(34.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded_md()
                .bg(p.app)
                .border_1()
                .border_color(p.line)
                .child(input),
        )
}

fn small_button<F>(
    p: &OpsPalette,
    cx: &mut Context<DesktopApp>,
    id: String,
    label: &str,
    action: F,
) -> impl gpui::IntoElement
where
    F: Fn(&mut DesktopApp, &mut gpui::Window, &mut Context<DesktopApp>) + 'static,
{
    small_kind_button(p, cx, ButtonKind::Secondary, id, label, action)
}

fn small_kind_button<F>(
    p: &OpsPalette,
    cx: &mut Context<DesktopApp>,
    kind: ButtonKind,
    id: String,
    label: &str,
    action: F,
) -> impl gpui::IntoElement
where
    F: Fn(&mut DesktopApp, &mut gpui::Window, &mut Context<DesktopApp>) + 'static,
{
    let label = label.to_owned();
    button(p, kind)
        .id(id)
        .px(px(8.))
        .py(px(3.))
        .text_size(p.text(11.5))
        .child(label)
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            action(this, window, cx);
        }))
}
