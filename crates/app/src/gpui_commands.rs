//! Command palette catalog and pure search/filter logic.

use rust_ops_common::ids::{MessageId, ServerId, SessionId};
use rust_ops_storage::{ChatSessionRecord, ServerRecord};
use rust_ops_ui::theme::{Language, ThemeMode};

use crate::gpui_app::{AuxTab, SettingsTab};

/// Executable palette action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandAction {
    /// Start a new conversation.
    NewChat,
    TaskHistory,
    PickServer,
    /// Switch to a session.
    SelectSession(SessionId),
    SelectMessage(SessionId, MessageId),
    OpenJobs(crate::operations::Page),
    /// Toggle the left sidebar.
    ToggleSidebar,
    /// Toggle the right auxiliary panel.
    ToggleRightPanel,
    /// Show an auxiliary panel tab.
    ShowAux(AuxTab),
    /// Open settings on a specific tab.
    OpenSettings(SettingsTab),
    /// Reopen the command palette (no-op when already inside it).
    OpenPalette,
    /// Switch appearance mode.
    SetTheme(ThemeMode),
    /// Switch interface language.
    SetLanguage(Language),
    /// Run the environment self-check task.
    RunEnvironmentCheck,
    /// Cancel the active assistant reply.
    CancelReply,
    /// Cancel every background task.
    CancelAllTasks,
    /// Select and inspect a saved server.
    OpenServer(ServerId),
    /// Focus the composer input.
    FocusComposer,
}

/// One searchable palette entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandEntry {
    /// Action executed on confirmation.
    pub action: CommandAction,
    /// Primary label in the active language.
    pub title: String,
    /// Secondary description.
    pub subtitle: String,
    /// Group label.
    pub category: String,
    /// Extra search keywords (both Chinese and English).
    pub keywords: String,
    /// Raw keybinding string such as `cmd-shift-p`.
    pub shortcut: Option<&'static str>,
}

fn entry(
    lang: Language,
    action: CommandAction,
    zh: &str,
    en: &str,
    zh_sub: &str,
    en_sub: &str,
    zh_cat: &str,
    en_cat: &str,
    keywords: &str,
    shortcut: Option<&'static str>,
) -> CommandEntry {
    CommandEntry {
        action,
        title: lang.pick(zh, en).to_owned(),
        subtitle: lang.pick(zh_sub, en_sub).to_owned(),
        category: lang.pick(zh_cat, en_cat).to_owned(),
        keywords: keywords.to_owned(),
        shortcut,
    }
}

/// Builds the full command list for the current application state.
pub fn build_commands(
    lang: Language,
    theme: ThemeMode,
    sessions: &[ChatSessionRecord],
    servers: &[ServerRecord],
    has_active_reply: bool,
) -> Vec<CommandEntry> {
    let mut commands = vec![
        entry(
            lang,
            CommandAction::NewChat,
            "新建对话",
            "New chat",
            "选择服务器，或仅对话",
            "Start a new conversation",
            "对话",
            "Chat",
            "new chat session 新建 会话 对话 新建任务",
            Some("cmd-n"),
        ),
        entry(
            lang,
            CommandAction::TaskHistory,
            "任务历史",
            "Task history",
            "按对话或服务器搜索任务",
            "Search tasks by server or chat",
            "对话",
            "Chat",
            "history 任务历史 搜索",
            None,
        ),
        entry(
            lang,
            CommandAction::PickServer,
            "选择服务器",
            "Choose server",
            "按名称、地址或分组查找",
            "Search by name, address or group",
            "服务器",
            "Servers",
            "server host 服务器 分组",
            None,
        ),
        entry(
            lang,
            CommandAction::ShowAux(AuxTab::Files),
            "远程文件",
            "Remote files",
            "浏览 SFTP 目录与文本",
            "Browse SFTP folders and text",
            "工作区",
            "Workspace",
            "files sftp 目录 文件",
            None,
        ),
        entry(
            lang,
            CommandAction::ShowAux(AuxTab::Logs),
            "实时日志",
            "Live logs",
            "查看服务、容器和文件的日志",
            "Follow service, container or file logs",
            "工作区",
            "Workspace",
            "logs journal docker tail 日志 实时",
            None,
        ),
        entry(
            lang,
            CommandAction::ShowAux(AuxTab::Output),
            "执行输出",
            "Tool output",
            "查看当前任务的工具结果",
            "Inspect this task's tool results",
            "工作区",
            "Workspace",
            "output 执行 输出",
            None,
        ),
        entry(
            lang,
            CommandAction::ShowAux(AuxTab::Access),
            "当前权限",
            "Permissions",
            "查看 Agent 的操作范围",
            "Inspect agent permissions",
            "工作区",
            "Workspace",
            "permissions 权限",
            None,
        ),
        entry(
            lang,
            CommandAction::ToggleSidebar,
            "切换侧边栏",
            "Toggle sidebar",
            "显示或隐藏服务器与会话列表",
            "Show or hide sessions and servers",
            "视图",
            "View",
            "sidebar 侧栏 侧边栏 会话 服务器",
            Some("cmd-b"),
        ),
        entry(
            lang,
            CommandAction::ToggleRightPanel,
            "切换辅助面板",
            "Toggle auxiliary panel",
            "显示或隐藏任务、服务器与系统面板",
            "Show or hide tasks, server and system panels",
            "视图",
            "View",
            "right panel 辅助 面板 任务 服务器",
            Some("cmd-shift-b"),
        ),
        entry(
            lang,
            CommandAction::ShowAux(AuxTab::Tasks),
            "显示任务面板",
            "Show tasks panel",
            "后台任务与通知",
            "Background tasks and notices",
            "视图",
            "View",
            "tasks notices 任务 通知 后台",
            Some("cmd-1"),
        ),
        entry(
            lang,
            CommandAction::ShowAux(AuxTab::Server),
            "显示服务器面板",
            "Show server panel",
            "查看已保存服务器的已核验字段",
            "Inspect saved server fields",
            "视图",
            "View",
            "server ssh 服务器 主机 连接",
            Some("cmd-2"),
        ),
        entry(
            lang,
            CommandAction::ShowAux(AuxTab::System),
            "显示系统面板",
            "Show system panel",
            "运行环境、数据目录与快捷键",
            "Runtime, data paths and shortcuts",
            "视图",
            "View",
            "system diagnostics 系统 诊断 环境 快捷键",
            Some("cmd-3"),
        ),
        entry(
            lang,
            CommandAction::OpenPalette,
            "打开命令面板",
            "Open command palette",
            "搜索并执行任意动作",
            "Search and run any action",
            "视图",
            "View",
            "command palette 命令 面板 搜索",
            Some("cmd-shift-p"),
        ),
        entry(
            lang,
            CommandAction::OpenSettings(SettingsTab::Appearance),
            "打开设置",
            "Open settings",
            "外观、主题与界面字号",
            "Appearance, theme and font scale",
            "设置",
            "Settings",
            "settings preferences 设置 外观 主题 字号",
            Some("cmd-,"),
        ),
        entry(
            lang,
            CommandAction::OpenSettings(SettingsTab::Model),
            "配置模型提供商",
            "Configure model providers",
            "接口地址、模型与 API Key",
            "Endpoint, model and API key",
            "设置",
            "Settings",
            "model provider api key openai 模型 提供商 密钥",
            None,
        ),
        entry(
            lang,
            CommandAction::OpenSettings(SettingsTab::About),
            "关于 Airlock",
            "About Airlock",
            "版本和运行环境",
            "Version and runtime",
            "设置",
            "Settings",
            "about version 关于 版本 环境",
            None,
        ),
        entry(
            lang,
            CommandAction::SetTheme(ThemeMode::Light),
            "使用浅色主题",
            "Use light theme",
            "明亮的纸白界面",
            "Bright paper-white interface",
            "外观",
            "Appearance",
            "theme light 主题 浅色 外观",
            None,
        ),
        entry(
            lang,
            CommandAction::SetTheme(ThemeMode::Dark),
            "使用深色主题",
            "Use dark theme",
            "近黑背景与柔和灰阶",
            "Near-black surfaces with quiet grays",
            "外观",
            "Appearance",
            "theme dark 主题 深色 外观",
            None,
        ),
        entry(
            lang,
            CommandAction::SetTheme(ThemeMode::System),
            "跟随系统主题",
            "Follow system theme",
            "由操作系统外观决定",
            "Match the operating system appearance",
            "外观",
            "Appearance",
            "theme system auto 主题 跟随系统 外观",
            None,
        ),
        entry(
            lang,
            CommandAction::SetLanguage(match lang {
                Language::Zh => Language::En,
                Language::En => Language::Zh,
            }),
            "切换为 English",
            "切换为简体中文",
            "切换界面语言",
            "Switch interface language",
            "外观",
            "Appearance",
            "language english chinese 语言 英文 中文",
            None,
        ),
        entry(
            lang,
            CommandAction::FocusComposer,
            "聚焦输入框",
            "Focus composer",
            "把光标移回对话输入框",
            "Move focus back to the chat composer",
            "对话",
            "Chat",
            "focus input composer 输入框 焦点 对话",
            Some("cmd-l"),
        ),
        entry(
            lang,
            CommandAction::RunEnvironmentCheck,
            "运行环境自检",
            "Run environment check",
            "检查数据目录、日志与后台运行时",
            "Verify data/log directories and runtime",
            "运维",
            "Operations",
            "self check diagnostics 环境 自检 诊断",
            None,
        ),
        entry(
            lang,
            CommandAction::CancelAllTasks,
            "取消全部后台任务",
            "Cancel all background tasks",
            "请求取消所有正在运行的任务",
            "Request cancellation of all running tasks",
            "运维",
            "Operations",
            "cancel stop tasks 取消 停止 后台任务",
            None,
        ),
    ];

    for (tab, aliases) in [
        (AuxTab::Attachments, "attachments upload file 附件 上传文件"),
        (AuxTab::Changes, "diff changes 文件变更 修改记录"),
        (
            AuxTab::Monitor,
            "monitor status cpu memory 实时监控 服务监控 资源 内存",
        ),
        (AuxTab::Docker, "docker containers 容器"),
        (
            AuxTab::Services,
            "services inventory 服务列表 服务清单 配置",
        ),
        (AuxTab::Terminal, "terminal ssh shell 终端"),
        (AuxTab::Sql, "database sql mysql redis 数据库 查询"),
        (AuxTab::Browser, "browser web url 浏览器 网页"),
        (AuxTab::Launcher, "new tab 新标签页"),
    ] {
        commands.push(entry(
            lang,
            CommandAction::ShowAux(tab),
            tab.presentation(Language::Zh).1,
            tab.presentation(Language::En).1,
            "在当前对话右侧打开",
            "Open alongside this chat",
            "工具",
            "Tools",
            aliases,
            None,
        ));
    }
    for (page, zh, en, aliases) in [
        (
            crate::operations::Page::Automation,
            "自动化任务",
            "Automations",
            "automation schedule 定时 发布 计划",
        ),
        (
            crate::operations::Page::Security,
            "安全中心",
            "Security",
            "security alerts watch 巡检 告警 值守",
        ),
    ] {
        commands.push(entry(
            lang,
            CommandAction::OpenJobs(page),
            zh,
            en,
            "查看任务与执行记录",
            "View jobs and run history",
            "工作区",
            "Workspace",
            aliases,
            None,
        ));
    }

    for &(zh, en, tabs) in crate::preferences::SECTIONS {
        for &tab in tabs {
            let action = CommandAction::OpenSettings(tab);
            if commands.iter().any(|item| item.action == action) {
                continue;
            }
            let keywords = format!(
                "settings 设置 {} {} {}",
                tab.label(Language::Zh),
                tab.label(Language::En),
                crate::preferences::aliases(tab)
            );
            commands.push(entry(
                lang,
                action,
                tab.label(Language::Zh),
                tab.label(Language::En),
                zh,
                en,
                "设置",
                "Settings",
                &keywords,
                None,
            ));
        }
    }

    if has_active_reply {
        commands.push(entry(
            lang,
            CommandAction::CancelReply,
            "停止当前回复",
            "Stop current reply",
            "保留已生成的部分内容，不写入历史",
            "Keep partial text without saving to history",
            "对话",
            "Chat",
            "stop cancel reply 停止 取消 回复",
            None,
        ));
    }

    let current_theme = lang.pick(
        match theme {
            ThemeMode::Light => "当前：浅色",
            ThemeMode::Dark => "当前：深色",
            ThemeMode::System => "当前：跟随系统",
        },
        match theme {
            ThemeMode::Light => "Current: light",
            ThemeMode::Dark => "Current: dark",
            ThemeMode::System => "Current: system",
        },
    );
    for command in &mut commands {
        if matches!(command.action, CommandAction::SetTheme(_)) {
            command.subtitle = format!("{current_theme} · {}", command.subtitle);
        }
    }

    for session in sessions {
        let title = crate::display::session_title(lang, &session.title);
        commands.push(entry(
            lang,
            CommandAction::SelectSession(session.id),
            &title,
            &title,
            "切换到该会话",
            "Switch to this conversation",
            "会话",
            "Sessions",
            "session chat 会话 对话 历史",
            None,
        ));
    }

    for server in servers {
        let detail = format!("{}@{}:{}", server.username, server.host, server.port);
        commands.push(entry(
            lang,
            CommandAction::OpenServer(server.id),
            &server.name,
            &server.name,
            &detail,
            &detail,
            "服务器",
            "Servers",
            &format!("server ssh 服务器 {}", server.group_name),
            None,
        ));
    }

    commands
}

/// Filters and ranks commands for a search query. Returns indices into
/// `commands`; an empty query keeps the original order.
pub fn filter_commands(commands: &[CommandEntry], query: &str) -> Vec<usize> {
    let normalized = query.trim().to_lowercase();
    if normalized.is_empty() {
        return (0..commands.len()).collect();
    }
    let tokens: Vec<&str> = normalized.split_whitespace().collect();
    let mut scored: Vec<(usize, i32)> = Vec::new();
    for (index, command) in commands.iter().enumerate() {
        let title = command.title.to_lowercase();
        let subtitle = command.subtitle.to_lowercase();
        let category = command.category.to_lowercase();
        let keywords = command.keywords.to_lowercase();
        let mut score = 0i32;
        let mut matched_all = true;
        for token in &tokens {
            let token_score = if title.starts_with(token) {
                40
            } else if title.contains(token) {
                24
            } else if category.starts_with(token) {
                18
            } else if subtitle.contains(token) {
                12
            } else if keywords.contains(token) {
                8
            } else {
                0
            };
            if token_score == 0 {
                matched_all = false;
                break;
            }
            score += token_score;
        }
        if matched_all {
            scored.push((index, score));
        }
    }
    scored.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    scored.into_iter().map(|(index, _)| index).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<CommandEntry> {
        build_commands(Language::Zh, ThemeMode::System, &[], &[], true)
    }

    #[test]
    fn native_work_actions_are_reachable_by_name() {
        let entries = sample();
        for (term, action) in [
            ("上传文件", CommandAction::ShowAux(AuxTab::Attachments)),
            ("monitor", CommandAction::ShowAux(AuxTab::Monitor)),
            ("实时监控", CommandAction::ShowAux(AuxTab::Monitor)),
            ("服务监控", CommandAction::ShowAux(AuxTab::Monitor)),
            ("browser", CommandAction::ShowAux(AuxTab::Browser)),
            (
                "自动化",
                CommandAction::OpenJobs(crate::operations::Page::Automation),
            ),
            (
                "安全中心",
                CommandAction::OpenJobs(crate::operations::Page::Security),
            ),
        ] {
            assert_eq!(
                filter_commands(&entries, term)
                    .iter()
                    .filter(|&&i| entries[i].action == action)
                    .count(),
                1
            );
        }
    }

    #[test]
    fn empty_query_keeps_all_commands_in_order() {
        let commands = sample();
        assert_eq!(
            filter_commands(&commands, "  "),
            (0..commands.len()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn filters_by_chinese_and_english_keywords() {
        let commands = sample();
        let by_zh = filter_commands(&commands, "设置");
        assert!(by_zh
            .iter()
            .any(|index| commands[*index].title.contains("设置")));
        let by_en = filter_commands(&commands, "theme");
        assert!(by_en.iter().all(|index| {
            let command = &commands[*index];
            command.title.to_lowercase().contains("主题") || command.keywords.contains("theme")
        }));
        assert!(!by_en.is_empty());
        let none = filter_commands(&commands, "不存在的命令xyz");
        assert!(none.is_empty());
    }

    #[test]
    fn active_reply_conditionally_adds_stop_command() {
        let with_active = build_commands(Language::En, ThemeMode::Dark, &[], &[], true);
        let without_active = build_commands(Language::En, ThemeMode::Dark, &[], &[], false);
        assert!(with_active
            .iter()
            .any(|item| item.action == CommandAction::CancelReply));
        assert!(!without_active
            .iter()
            .any(|item| item.action == CommandAction::CancelReply));
        assert_eq!(with_active.len(), without_active.len() + 1);
    }

    #[test]
    fn every_preferences_destination_has_one_direct_command() {
        let commands = sample();
        for &(_, _, tabs) in crate::preferences::SECTIONS {
            for &tab in tabs {
                assert_eq!(
                    commands
                        .iter()
                        .filter(|c| c.action == CommandAction::OpenSettings(tab))
                        .count(),
                    1
                );
            }
        }
        assert!(filter_commands(&commands, "Git 密钥")
            .iter()
            .any(|&i| commands[i].action == CommandAction::OpenSettings(SettingsTab::Git)));
    }

    #[test]
    fn english_commands_are_localized() {
        let english = build_commands(Language::En, ThemeMode::Light, &[], &[], false);
        assert!(english.iter().any(|item| item.title == "New chat"));
        assert!(english.iter().any(|item| item.title == "Open settings"));
    }
}
