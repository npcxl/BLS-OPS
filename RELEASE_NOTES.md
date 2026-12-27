## 中文

### 任务执行与协作
- 默认取消 Agent 轮数上限，并拦截连续重复的只读调用；会话与子任务可单独指定模型，子任务支持单独停止、只读重试和部分完成结果汇总。
- 新增授权 Git 仓库操作（克隆、拉取、推送与分支核对）与计划步骤替代恢复；审批卡片首屏显示命令预览，执行中重复发送会被拦截并提示。
- 失败任务重试只针对当前对话并先检查连接状态；重连退避与断连后草稿保留更稳定，完全访问模式下不可静态解析命令的影响说明也更清晰。

### 数据库运维与安全值守
- 支持在对话中进行数据库运维，包含查询审批、结果预览、历史记录和监听状态，并隔离不同任务的上下文与审批。
- 自动化任务可在对话中预览和修改，确认后再保存或排期，时间识别与批量值守更可靠。
- 新增 OpenResty 来源 IP 采集和独立值守节点；值守采集支持手动重试、日志活跃时间、安全事件分析与邮件通知。

### 附件、文件与模型选择
- 附件上传显示进度和当前文件，发送等待所选文件上传完成；失败时保留草稿并说明原因。上下文按当前附件和终端状态筛选材料，长输出保留摘要并标注截断；修复普通终端标签页未自动附带终端输出的问题。
- 文件编辑和预览支持多语言语法高亮，保存后保留编辑器和保存状态。
- 快速模型选择支持搜索、前 10 条快捷列表和固定的“全部模型与配置”入口；上下文用量明细区分当前占用、本轮未发送、材料和本任务累计。

### macOS 原生体验
- BLS Work 会在对话顶栏省略过长的标题，悬停可查看全文。打开右栏时，标题会随可用宽度缩短，给服务器状态和操作按钮留出空间。
- MCP 市场支持搜索和查看工具详情。可从市场配置连接，也可在「MCP 连接」中导入 JSON 或手动添加。修复了切换终端标签时可能出现的尺寸错误。
- 工作台接入 AppKit 原生外壳、工具栏、菜单和侧栏，技能与 MCP 菜单、确认弹窗、更新弹窗、通知和复制反馈改用系统原生控件。
- 设置、菜单栏审批、全局搜索和系统面板接入原生入口，日期、开关、分段与下拉菜单采用原生交互，并优化毛玻璃圆角与配色。
- 内容区分段与标签页保持跨平台一致；启动首帧前初始化工具栏，修复窗口尺寸跳变、终端字体与自动化表单布局问题。

## English

### Agent execution and collaboration
- The default agent round limit is removed, with protection against identical repeated read-only calls. Sessions and subtasks can use their own models, and subtasks support individual stop, read-only retry, and partial-evidence summaries.
- Added authorized Git repository operations (clone, pull, push, and branch checks) plus plan-step fallback recovery. Approval cards show a command preview up front, and repeated sends while a message is sending are blocked with a notice.
- Retrying a failed task now only targets the current conversation and checks the connection first. Reconnect backoff and draft preservation on disconnect are more reliable, and unparsed command impact notes state more clearly when impact cannot be determined under full access.

### Databases and security monitoring
- Conversational database operations now include query approval, result previews, history, and watch state, with context and approvals isolated per task.
- Automation tasks can be previewed and edited in chat, then confirmed before saving or scheduling, with more reliable time parsing and batch monitoring.
- Added OpenResty source IP collection and standalone watch nodes. Collection supports manual retry, log activity timestamps, security event analysis, and email notifications.

### Attachments, files, and model selection
- Attachment uploads show progress and the current file, and sending waits for selected uploads. Failures keep the draft and explain why. Context selects materials from current attachments and terminal state, with long outputs excerpted and marked as truncated; fixed automatic terminal output attachment on regular terminal tabs.
- File editing and preview support multi-language syntax highlighting, and saving keeps the editor open with save status.
- Quick model selection adds search, a top-10 list, and a pinned all-models and settings entry. Context usage details separate current usage, unsent context this round, materials, and task totals.

### Native macOS experience
- BLS Work now shortens long conversation titles in the header. Hover to read the full title. Opening the inspector leaves room for server status and actions by shortening the title as needed.
- Search the MCP marketplace and view tool details, then configure a connection there or import JSON or add one manually in MCP Connections. Fixed a sizing error when switching terminal tabs.
- The workbench uses AppKit native shell, toolbar, menus, and sidebar, with native skill and MCP menus, confirmation dialogs, update dialogs, notifications, and copy HUD feedback.
- Added native entry points for settings, menu bar approvals, global search, and system panels, with native date, switch, segmented, and pop-up menu controls plus refined glass corners and colors.
- Content segmented controls and tabs stay consistent across platforms; toolbars initialize before the first frame to prevent size jumps, alongside terminal font and automation form layout fixes.
