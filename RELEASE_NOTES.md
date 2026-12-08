## 中文

### 超能对话
- 纯文字回复不再显示「正在整理结果」，收尾更平滑，不再出现空转闪烁。
- 消息时间轴、流式正文与补充指令的状态更准确，长对话里不再错位。
- 命令输出与执行步骤的展示重新整理，长输出、失败原因与可复制内容更清楚。
- 粘贴长文本、长引用与终端长输出自动转为会话内 `.txt` 文本片段，悬停可预览前 5 行，不混入服务器附件列表，且在当前轮与历史多轮中均可被 AI 完整读取。

### 服务与工作区
- 服务列表、服务详情与筛选在窄窗口和长名称下保持可用，溢出内容不再挤压操作区。
- 服务发现结果统一为结构化卡片，可继续查看详情、复核状态并发起后续操作。

### 对话备份与恢复
- 设置里新增「恢复与备份」菜单，导出与导入不再混在对话设置中。
- 导出对话支持多选，可只导出勾选的会话。
- 备份文件补充服务器信息，导入后的对话仍能对应到原来的服务器。

### 连接与反馈
- 支持用表单草稿测试连接与临时私钥认证，失败原因更具体。
- 统一软件内通知、复制反馈与面板标签，保留重试和查看详情等操作。

### 界面与语言
- 英文界面补齐超能模式的中文残留（管理页、任务列表、服务面板等）。
- 改进 macOS 桌面菜单与部分动画细节。

### 稳定性
- 修复补充指令的流式归属、附件队列与结束阶段的部分竞态。
- 修复日志断流、计划字段与操作对象归属相关的显示问题。

## English

### Extreme conversations
- Plain-text replies no longer show "organizing results", so the end of a run no longer flickers with an idle indicator.
- Message timeline, streaming text and follow-up instruction states are more accurate in long conversations.
- Command output and execution steps are reorganized so long output, failure reasons and copyable content are easier to read.
- Long pasted text, long quotes and long terminal output are automatically converted into in-chat `.txt` text snippets with 5-line hover previews, kept separate from server upload attachments, and passed cleanly to the AI across both current and follow-up turns.

### Services and workspace
- Service list, service details and filters stay usable with narrow windows and long names; overflowing content no longer squeezes the action area.
- Discovery results share one structured card, so you can open details, re-check state and continue investigations in place.

### Conversation backup and restore
- Settings now has a dedicated Backup & restore menu; export and import are no longer mixed into conversation settings.
- Export supports selecting individual conversations instead of only the current one or all of them.
- Archives now carry server information, so imported conversations still map to their original servers.

### Connections and feedback
- Test connections from form drafts and with temporary private keys; failures now explain the cause more precisely.
- Unified in-app notifications, copy feedback and pane tabs while keeping actions such as retry and view details.

### Interface and language
- Fill in Chinese strings that were still showing in the English interface (management pages, task list, service panel and more).
- Improve the macOS desktop menu and some animation details.

### Stability
- Fix races around follow-up instruction streaming, attachment queues and run completion.
- Fix display issues related to log stream interruptions, plan fields and which target an action belongs to.
