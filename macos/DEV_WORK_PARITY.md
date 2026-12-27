# 原生 Work 与 React Work 逐项核对

更新于 2026-12-27。参考为 `origin/dev` 的 `28575e97a3cf`，目标为 `mac-dev` 的 `1290b7e1c62e` 加当前工作树。范围仅限 macOS Work。按用户要求保留任务列表和底部设置，取消原版最左导航列及 Work / OPS 切换。此次未修改 React、Windows 或 Rust 源码。

**本轮通过下表所列检查，整套 Work 仍有未验收项。** “窗口”表示运行 SwiftUI 或 AppKit 窗口并检查界面，“回环”表示使用隔离 SSH 服务、测试模型和本机数据库调用真实应用接口，“单测”包括纯逻辑和临时数据库测试。参考测试通过只证明 React 基线成立。

## 功能与证据

参考文件相对 `src/workbench/views/terminal/extreme-core/`，原生文件相对 `macos/Sources/Work/`。

| 功能 | React 依据 | 本轮原生改动及验证 |
|---|---|---|
| 输入框与任务工具 | ComposerPanel.tsx、test/database-workspace.test.tsx | Composer、WorkLayout、Shortcuts。模型后紧跟唯一的任务工具按钮。权限回到右侧，数据库对话隐藏服务器 MCP 命令。历史与产物单独打开。服务窗口对照，数据库查询回环。 |
| 回复中断与恢复 | reply-authority.ts、reply-recovery.ts | ReplyRecovery、Workspace、TurnTimeline。完成时用终态全文补回缺失的前文，过期快照不回滚已收到的文字。失败保留已有正文并独立展示原因，停止提示去重。测试覆盖响应限流、过期快照、停止占位、复制与续跑条件。 |
| 提问、审批、取消、继续 | view/use-ask.ts、view/use-composer-dispatch.ts | Conversation、LiveWorkTests。已有提问和审批重新验证。取消后输入“继续上次未完成的任务”，符合条件的任务复用原任务 ID。回环检查总轮数、排队、拒绝及数据库审批。 |
| 本地操作入口 | local-actions/intent.ts、local-actions/WorkActions.tsx | WorkIntent、NewTask、WorkPreferences。输入框识别新建任务与连接、打开管理页和检查器、搜索历史、置顶、清空与删除。已测试无模型、离线入口及不应拦截的普通请求。清空和删除仍走确认。 |
| 输入框修改设置 | local-actions/settings.ts | WorkPreferenceReview、SettingsModal。识别最大执行轮数、超时、主题、语言、字号、运行中发送方式等已支持选项，显示原值和目标值。变更前校验任务归属与旧值。窗口及单测覆盖多项确认、非法参数和过期表单。 |
| 记忆 | memory-intent.ts、view/use-ask.ts | WorkRequestContext、RequestContext。支持明确的全局偏好写入、去重、关闭记忆时提示。按参考端规则，指定服务器或本对话的自动写入请求给出未保存提示，防止写入全局。本地操作回执不传入模型上下文。真实临时数据库验证。 |
| Git 授权 | git-grant-request.ts、use-git-grant-request.tsx | GitSuggestion、Settings。根据用户请求预填唯一仓库和远端私钥路径，多条候选不猜测，排除公钥与 known_hosts，切换方式清空令牌，SSH 用户名固定为 git。测试表单与参数，未访问外部私有仓库。 |
| 终端引用 | chat-context.ts、view/use-ask.ts | WorkRequestContext、MessageInput、InspectorInstances。会话上下文自动读取 32 行，手动引用 120 行。读取前后核对终端、会话、服务器及连接。回环用真实 PTY 写入、回读并关闭。 |
| MCP 选择与权限 | mcp-tools.ts、view/use-mcp-capabilities.ts、view/ExtremePermissionsPage.tsx | McpSelection、Management、Settings。按工作区和服务器保存显式选择。校验连接状态、绑定范围、单工具启用和重名后缀。权限页汇总可调用工具和只读数。发送前列表失败或工具变化时停止并提示。测试隔离、编号、队列策略和本地 stdio 发现。升级后请核对旧版全局勾选，未把旧全局列表自动授权给所有会话。 |
| 自动化巡检 | automation/request.ts、automation/schedule.ts、automation/ScheduleOptions.tsx | AutomationRequest、ScheduleOptions、WorkManagement。常用中文定时请求先进入可编辑预览，支持单次、间隔、工作日、日周月、截止日期、后续三次预览、多服务器、新建草稿及结果通知。临时库验证两台服务器独立任务、修订冲突、暂停、删除、缺少渠道时拒绝排期。 |
| 定时静态发布 | automation/AutomationEditor.tsx、automation/html-package.ts、attachments/staging.ts | ReleasePackage、WorkManagement。Git、ZIP 和 HTML 单页共用二次确认。HTML 用本机 zip 创建单文件归档，支持本机草稿，文件排期前分块暂存并核对 SHA-256。本机回读 ZIP 内容，验证 Git 排期写入和只读拒绝。未实测远端暂存和站点切换。 |
| 安全值守 | security/WatchRetry.tsx、security/WatchTasks.tsx | WatchCoverage、WorkManagement。区分等待 SSH、正在采集、过期、时间异常、无检查对象和日志证据不足。支持仅检查一次、按当前服务器重试和本地回执。测试覆盖间隔边界、粘贴内容不触发重试、空值守列表。未在生产机创建值守任务。 |
| 通知渠道 | security/NotificationPanel.tsx、security/MailPanel.tsx | NotificationChannels。完成六种渠道的配置入口、可用渠道选择、状态变更、投递记录、测试发送确认及 SMTP 文本预览。自动化和值守复用渠道选择器。临时库读取渠道和真实邮件预览，检查测试与删除请求不携带草稿密码。未向外发送通知。 |
| 服务卡片与右栏 | ServiceListCard.tsx、ServiceDetailPane.tsx | 复核现有实现。使用相同 9 个服务及摘要，两端都默认展示 6 行，搜索 orbit 后剩余 1 行并保留筛选打开详情。回环另验重新连接、定位配置路径、符号链接、编辑、保存和冲突。未调用真实服务重启。 |
| 选区、回到底部、时间轴、核验依据 | 聊天逐轮渲染及已有交互测试 | 复跑 TranscriptTests、TranscriptIconTests。检查跨消息选区、控件光标、图标行高、滚动锚点、右栏边界、详情及核验输出展开收回。保留已有实现。 |

## 打包前复验

- 使用同一条长对话标题检查 980、390 和 320 点宽度的原生顶栏，另测 620 点宽的断线状态。修复前长标题将顶栏从 40 点撑到 72 点。修复后这些场景都保持 40 点。标题最多占 280 点，超过后从末尾省略，悬停仍显示完整标题。
- SwiftPM 和 Xcode 各运行同一组 127 项测试，125 项通过，2 项按环境跳过，0 失败。用本地 SSH 和模型回环单独补跑 `testNativeSession` 通过。`testConfiguredEndpoint` 未连接外部服务运行。
- 以 Release 配置构建 0.1.51，保留 `mac-build` 中的原文件名。解压 ZIP、挂载 DMG 后校验主程序一致性、签名和 arm64 / x86_64 架构。在 Apple Silicon Mac 上从 DMG 启动，使用独立数据目录验证数据库初始化和主窗口。未在 Intel Mac 上实测。使用临时签名，未公证。

## 早期对照测试

| 运行方式 | 结果 |
|---|---|
| 在独立 dev 源码目录运行 Vitest，包含 extreme-core、terminal/test/extreme-core-*、stores/test/extreme-*、GitKeySettings 和数据库任务栏 | 134 个文件，1,306 项通过 |
| SwiftPM 全量测试 | 122 项，120 通过，2 项环境测试跳过，0 失败 |
| Xcode macOS arm64 全量测试 | 与 SwiftPM 相同的 122 项，120 通过，2 跳过，0 失败。两套运行器不重复计数 |
| ssh_e2e 的 native::swift_workspace | 单独执行上面跳过的 testNativeSession，最终通过。测试中有两次在断线详情阶段未通过，增加窗口初始布局和一次主线程让出后连续通过，未据此认定消除所有重连竞态 |
| 外部服务器 testConfiguredEndpoint | 未运行。没有读取真实密钥、联系生产服务器或调用外部模型 |
| 界面证据 | Mac 上运行 dev 前端，使用 WebKit 和仓库演示 IPC。补充服务详情测试响应以提供可用数据。原生端使用真实 AppKit 测试窗口。保存两段录屏、四组对照图、新增表单浅深色截图与回环联调截图 |
| 独立本机构建 | Xcode Debug、Apple Silicon、临时签名，验证签名及不含 XCTest 插件。未制作通用分发包、签名公证或上传 |

参考端和原生端的内容区域均以 1310 × 820 为测试基准，原生窗口录屏额外包含系统标题栏。参考端保留完整导航，原生端按照用户要求简化左侧导航。测试服务名称、状态与摘要一致，模型名、步骤、窗口装饰和布局宽度并不完全相同。录屏由程序驱动，未覆盖所有真实鼠标与键盘路径。

## 尚待验收

- 尚未按相同数据逐页录制整个 Work。已对照录制服务卡片流程，其他模块采用单测、回环或单端窗口截图。
- 自动化的多轮自然语言修改、复杂日期组合、跨会话附件复用、投递失败重试及远端发布回滚仍需逐项对照。测试中没有运行站点替换。
- 数据库值守的完整新建与指标配置、MCP 市场安装与多种外部鉴权、第三方通知到达、跨机器跳板连接和真实模型的长时间恢复均未完成双端验收。
- SMTP 预览显示由 Rust 生成的邮件主题及正文文本，未嵌入 HTML 页面。SwiftPM 日志有 macOS 联系人系统服务连接告警，没有导致断言失败。
