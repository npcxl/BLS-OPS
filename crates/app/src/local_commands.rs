//! Local Work settings never need an AI key or an SSH session.
//! Only anchored requests affect preferences. Quoted examples are normal chat.
use crate::{
    config::UiConfig,
    gpui_app::{run_background, AuxTab, DesktopApp, SettingsTab},
    gpui_picker::Picker,
};
use gpui::{Context, Window};
use rust_ops_common::{ids::SessionId, redact::redact_str};
use rust_ops_storage::library::MemoryAction;
use rust_ops_ui::theme::{Language, ThemeMode};

fn strip<'a>(s: &'a str, prefix: &[&str]) -> Option<&'a str> {
    prefix.iter().find_map(|p| s.strip_prefix(p)).map(str::trim)
}
fn remember_request(raw: &str) -> Option<&str> {
    let t = raw.trim();
    let t = strip(t, &["请帮我", "帮我", "请"]).unwrap_or(t);
    let body = strip(
        t,
        &[
            "加入到长期记忆",
            "加入长期记忆",
            "加入到记忆",
            "加入记忆",
            "保存到记忆",
            "保存记忆",
            "添加记忆",
            "记住以下内容",
            "记住",
            "Remember ",
            "remember ",
        ],
    )?;
    if ["吗", "了", "什么", "的", "没有", "过"]
        .iter()
        .any(|s| body.starts_with(*s))
        || body.ends_with(['?', '？'])
    {
        return None;
    }
    Some(
        body.trim_start_matches(['：', ':', '，', ',', ' ', '\n', '\t'])
            .trim(),
    )
}
fn normalized(text: &str) -> String {
    let t = text.trim_end_matches(['。', '！', '!']).trim();
    strip(
        t,
        &[
            "请帮我",
            "帮我",
            "请",
            "Airlock，",
            "airlock，",
            "Work，",
            "work，",
        ],
    )
    .unwrap_or(t)
    .replace(' ', "")
}
fn toggle(t: &str) -> Option<(&str, bool)> {
    for (prefix, value) in [
        ("关闭", false),
        ("禁用", false),
        ("隐藏", false),
        ("开启", true),
        ("打开", true),
        ("启用", true),
        ("显示", true),
    ] {
        if let Some(label) = t.strip_prefix(prefix) {
            return Some((label, value));
        }
    }
    let key = t.strip_prefix('把').unwrap_or(t);
    for (suffix, value) in [
        ("打开", true),
        ("关掉", false),
        ("关闭", false),
        ("开启", true),
    ] {
        if let Some(label) = key.strip_suffix(suffix) {
            return Some((label, value));
        }
    }
    None
}
fn preference(ui: &mut UiConfig, id: SessionId, t: &str) -> Option<String> {
    let target = strip(
        t,
        &[
            "切换到",
            "切换为",
            "切换成",
            "改为",
            "改成",
            "设置为",
            "设置",
            "使用",
            "开启",
            "打开",
            "把主题改成",
            "把主题切换到",
            "将主题设为",
            "主题改为",
            "把语言改成",
            "把字号改成",
            "把字体改成",
        ],
    );
    if let Some(v) = target {
        match v {
            "深色主题" | "暗色模式" | "深色模式" | "深色" | "暗黑模式" => {
                ui.theme = ThemeMode::Dark
            }
            "浅色主题" | "浅色模式" | "亮色模式" | "浅色" => {
                ui.theme = ThemeMode::Light
            }
            "系统主题" | "主题跟随系统" | "跟随系统" => ui.theme = ThemeMode::System,
            "中文" | "简体中文" | "中文界面" => ui.language = Language::Zh,
            "英文" | "英语" | "英文界面" | "English" => ui.language = Language::En,
            "小号字体" | "小号" | "90%" => ui.font_scale = 0.9,
            "大号字体" | "大号" | "115%" => ui.font_scale = 1.15,
            "标准字体" | "默认字号" | "标准" | "100%" => ui.font_scale = 1.,
            "单轮对话" => {
                ui.single_turn.insert(id);
            }
            "多轮对话" => {
                ui.single_turn.remove(&id);
            }
            _ => return toggle_preference(ui, id, t),
        }
        return Some(format!("已切换为{v}。"));
    }
    if let Some(limit) = strip(
        t,
        &[
            "上下文改为",
            "把上下文改成",
            "上下文保留",
            "只保留最近",
            "对话保留最近",
        ],
    ) {
        let n = limit.trim_start_matches("最近").trim_end_matches('条');
        match n {
            "自动" => {
                ui.history_limit.remove(&id);
            }
            "4" | "12" | "24" => {
                ui.history_limit.insert(id, n.parse().ok()?);
            }
            _ => return Some("当前可选自动、最近 4 条、12 条或 24 条。未更改上下文。".into()),
        }
        ui.single_turn.remove(&id);
        return Some(format!("本对话上下文已调整为{limit}。"));
    }
    toggle_preference(ui, id, t)
}

fn toggle_preference(ui: &mut UiConfig, id: SessionId, t: &str) -> Option<String> {
    let (setting, yes) = toggle(t)?;
    match setting {
        "自动重连" | "断线重连" | "服务器自动重连" => ui.disable_reconnect = !yes,
        "桌面通知" | "系统通知" => ui.desktop_notifications = yes,
        "通知声音" | "通知音效" => ui.mute_notifications = !yes,
        "静音" => ui.mute_notifications = yes,
        "成功通知" | "完成通知" => ui.hide_success = !yes,
        "失败通知" | "错误通知" => ui.hide_errors = !yes,
        "应用内提示" | "横幅通知" => ui.hide_banners = !yes,
        "任务角标" | "任务徽标" => ui.hide_task_badge = !yes,
        "回复时间" | "时间戳" => ui.hide_timestamps = !yes,
        "对话记忆" | "自动引用记忆" => ui.disable_chat_recall = !yes,
        "记忆预览" | "记忆内容预览" => ui.hide_memory_preview = !yes,
        "执行输出" | "展开执行输出" => ui.compact_steps = !yes,
        "首页快捷提问" | "快捷提问" => ui.hide_suggestions = !yes,
        "左侧栏" | "侧边栏" => ui.sidebar_visible = yes,
        "右侧栏" | "右侧面板" => ui.right_panel_visible = yes,
        "任务列表" => ui.tasks_collapsed = !yes,
        "对话历史" | "多轮对话" | "上下文" => {
            if yes {
                ui.single_turn.remove(&id);
            } else {
                ui.single_turn.insert(id);
            }
        }
        _ => return None,
    }
    Some(format!(
        "已{}{}。",
        if yes { "开启" } else { "关闭" },
        setting
    ))
}

fn destination(text: &str) -> Option<SettingsTab> {
    use SettingsTab::*;
    let name = strip(
        text,
        &[
            "打开", "进入", "前往", "配置", "查看", "管理", "添加", "修改",
        ],
    )?;
    Some(match name {
        "设置" | "外观" | "界面与动效" | "主题设置" => Appearance,
        "模型" | "模型设置" | "模型与供应商" | "供应商" | "APIKey" | "模型密钥" => {
            Model
        }
        "执行与计划" | "执行设置" => Execution,
        "上下文设置" | "对话与上下文" | "对话设置" => Conversation,
        "通知设置" | "通知中心" | "通知" | "通知渠道" | "外部告警" => {
            Notifications
        }
        "记忆" | "已保存的记忆" | "本地记忆" => Memory,
        "记忆设置" => MemoryOptions,
        "MCP市场" | "工具市场" => Market,
        "MCP" | "本地连接" | "MCP连接" => Connections,
        "权限" | "完全访问" | "权限设置" | "执行权限" => Access,
        "命令试判" | "命令与路径规则" | "命令规则" => Rules,
        "恢复与备份" | "备份设置" => Recovery,
        "应用范围" => Scope,
        "外部工具" => External,
        "密码库" | "密钥库" | "本地凭据" => OpsKey,
        s if s.eq_ignore_ascii_case("opskey") => OpsKey,
        "Git密钥" | "git密钥" | "Git授权" | "git授权" | "仓库授权" => Git,
        "快捷键" | "快捷键设置" => Shortcuts,
        "更新" | "版本更新" => Release,
        "关于" | "关于Airlock" | "关于Work" => About,
        _ => return None,
    })
}

impl DesktopApp {
    pub(crate) fn local_command(
        &mut self,
        raw: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(id) = self.chat.current_session else {
            return false;
        };
        let remember = remember_request(raw);
        if let Some(body) = remember {
            if body.is_empty() {
                self.open_settings(SettingsTab::Memory, cx);
                return true;
            }
            if body.chars().count() > 800 || self.has_files() {
                self.notify_error("请单独发送要记住的文字，最多 800 字。");
                return true;
            }
            if redact_str(raw) != raw {
                self.notify_error("检测到凭据信息，未保存到对话或记忆。请使用对应的凭据设置。");
                return true;
            }
        } else if self.workspace.attachments.contains_key(&id) || raw.len() > 8192 {
            return false;
        }
        if self.conversation_command(raw, w, cx) {
            return true;
        }
        let t = normalized(raw);
        let clear = |a: &mut DesktopApp, w: &mut Window, cx: &mut Context<Self>| {
            a.composer.update(cx, |input, cx| input.clear(w, cx))
        };
        if matches!(
            t.as_str(),
            "开启数据库只读查询"
                | "启用数据库只读查询"
                | "关闭数据库只读查询"
                | "关闭数据库对话查询"
        ) {
            if let Some((session, profile)) = self.chat.current_session.zip(self.bound_database()) {
                clear(self, w, cx);
                self.choose_database_access(session, &profile, !t.starts_with("关闭"), cx);
                return true;
            }
        }
        if self.git_from_chat(raw, &t, w, cx) || self.notification_from_chat(&t, w, cx) {
            clear(self, w, cx);
            return true;
        }
        if let Some(tab) = destination(&t) {
            clear(self, w, cx);
            self.open_settings(tab, cx);
            return true;
        }
        let panel = match t.as_str() {
            "打开终端" => Some(AuxTab::Terminal),
            "打开远程文件" => Some(AuxTab::Files),
            "打开实时监控" | "打开服务监控" => Some(AuxTab::Monitor),
            "打开Docker" | "打开docker" | "打开容器面板" | "打开Docker容器" | "打开docker容器" => {
                Some(AuxTab::Docker)
            }
            "打开服务列表" => Some(AuxTab::Services),
            "打开浏览器" => Some(AuxTab::Browser),
            "打开实时日志" => Some(AuxTab::Logs),
            "打开SQL查询" | "打开数据库" | "管理数据库连接" => Some(AuxTab::Sql),
            "打开文件变更" => Some(AuxTab::Changes),
            "打开服务器详情" => Some(AuxTab::Server),
            _ => None,
        };
        if let Some(tab) = panel {
            clear(self, w, cx);
            self.show_inspector(tab, cx);
            return true;
        }
        if matches!(
            t.as_str(),
            "选择服务器" | "切换服务器" | "添加服务器" | "服务器管理"
        ) {
            clear(self, w, cx);
            self.open_picker(Picker::Servers, w, cx);
            return true;
        }
        if matches!(t.as_str(), "恢复默认模型" | "跟随默认模型" | "使用默认模型")
        {
            clear(self, w, cx);
            self.follow_default_model(cx);
            return true;
        }
        if let Some(name) = strip(
            &t,
            &[
                "切换模型到",
                "切换到模型",
                "当前对话使用模型",
                "本次对话使用模型",
            ],
        ) {
            let mut matches = Vec::new();
            for p in self.providers.iter().filter(|p| p.enabled) {
                if p.name.eq_ignore_ascii_case(name) {
                    matches.push((p.id, p.model.clone()));
                } else if let Some(model) = self
                    .workspace
                    .native
                    .catalog
                    .models(p)
                    .into_iter()
                    .find(|m| m.eq_ignore_ascii_case(name))
                {
                    matches.push((p.id, model));
                }
            }
            clear(self, w, cx);
            if let [(provider, model)] = matches.as_slice() {
                self.use_model(*provider, model.clone(), cx)
            } else {
                self.open_picker(Picker::Models, w, cx);
                self.workspace
                    .input
                    .update(cx, |i, cx| i.set_text(name.to_owned(), w, cx));
            }
            return true;
        }
        if let Some(name) = strip(&t, &["默认模型改为", "把默认模型改成"]) {
            let matches = self
                .providers
                .iter()
                .filter(|p| {
                    p.enabled
                        && (p.model.eq_ignore_ascii_case(name) || p.name.eq_ignore_ascii_case(name))
                })
                .map(|p| p.id)
                .collect::<Vec<_>>();
            clear(self, w, cx);
            if let [provider] = matches.as_slice() {
                self.set_default_provider(*provider, cx)
            } else {
                self.open_picker(Picker::Models, w, cx)
            }
            return true;
        }
        let databases = matches!(
            t.as_str(),
            "查看数据库列表"
                | "查看所有数据库"
                | "列出所有数据库连接"
                | "查看已保存的数据库连接"
                | "数据库列表"
                | "查看数据库连接"
                | "列出数据库连接"
                | "查看所有数据库连接"
                | "查看本地数据库连接"
                | "查看已保存的数据库"
        );
        let answer = if databases {
            Some((None, "本机保存的数据库连接".to_owned()))
        } else if let Some(body) = remember {
            let server = self.selected_server.map(|s| s.to_string());
            let scope = if server.is_some() {
                "当前服务器"
            } else {
                "全局"
            };
            let hint = if self.config.ui.disable_chat_recall {
                "自动引用已关闭。"
            } else {
                "相关对话会自动引用。"
            };
            let memory = MemoryAction::Remember {
                server,
                content: body.to_string(),
            };
            Some((
                Some(memory),
                format!(
                    "已保存到本机记忆 · {scope}。{hint}可在「设置 → 已保存的记忆」查看或删除。"
                ),
            ))
        } else if matches!(
            t.as_str(),
            "查看当前设置" | "我的设置" | "当前Work设置" | "当前Airlock设置"
        ) {
            let ui = &self.config.ui;
            let flag = |v| if v { "开" } else { "关" };
            Some((None,format!("当前权限为{}。自动重连{}，桌面通知{}，通知声音{}。当前对话{}，界面缩放 {:.0}%。",
                self.access_label(),flag(!ui.disable_reconnect),flag(ui.desktop_notifications),flag(!ui.mute_notifications),
                if ui.single_turn.contains(&id){"只发送本轮内容"}else{"使用历史上下文"},ui.font_scale*100.)))
        } else {
            preference(&mut self.config.ui, id, &t).map(|a| (None, a))
        };
        let Some((memory, answer)) = answer else {
            return false;
        };
        clear(self, w, cx);
        self.persist_config();
        let store = self.store.clone();
        let question = raw.to_owned();
        run_background(
            cx,
            async move {
                if let Some(action) = memory {
                    store.user_memories(action)?;
                }
                let a = store.append_message(id, "work_request", &question, "")?;
                let b = store.append_message(
                    id,
                    if databases {
                        "work_databases"
                    } else {
                        "work_response"
                    },
                    &answer,
                    "Airlock",
                )?;
                Ok::<_, anyhow::Error>([a, b])
            },
            move |app, result, _| match result {
                Ok(pair) if app.chat.current_session == Some(id) => {
                    for entry in pair {
                        if !app.chat.messages.iter().any(|m| m.id == entry.id) {
                            app.chat.messages.push(entry.into())
                        }
                    }
                    app.reset_chat_snapshot();
                    app.follow_output();
                }
                Err(e) => app.notify_error(e.to_string()),
                _ => {}
            },
        );
        cx.notify();
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_explicit_natural_memory_requests() {
        for s in [
            "加入记忆 我的ops服务是拉取git更新的。",
            "请帮我记住：我的ops服务是拉取git更新的。",
            "保存记忆: 我的ops服务是拉取git更新的。",
        ] {
            assert_eq!(remember_request(s), Some("我的ops服务是拉取git更新的。"));
        }
        for s in [
            "你记住了什么",
            "记住了吗？",
            "解释一下加入记忆",
            "记住的内容",
        ] {
            assert!(remember_request(s).is_none())
        }
    }
    #[test]
    fn ordinary_text_never_changes_settings() {
        let mut ui = UiConfig::default();
        let initial = ui.clone();
        let id = SessionId::new();
        for t in [
            "解释关闭自动重连有什么影响",
            "关闭服务器",
            "关闭自动重连然后关机",
            "打开完全访问",
            "帮我显示所有服务",
        ] {
            assert!(preference(&mut ui, id, &normalized(t)).is_none());
            assert_eq!(ui, initial);
        }
        assert!(preference(&mut ui, id, &normalized("请帮我关闭自动重连。")).is_some());
        assert!(ui.disable_reconnect);
        preference(&mut ui, id, "把上下文改成最近12条").unwrap();
        assert_eq!(ui.history_limit.get(&id), Some(&12));
        assert_eq!(destination("打开执行权限"), Some(SettingsTab::Access));
        assert_eq!(destination("打开命令试判"), Some(SettingsTab::Rules));
    }
}
