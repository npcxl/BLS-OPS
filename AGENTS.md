# Project development guidance

## macOS 原生界面规则

- Mac 端新旧样式冲突时优先使用新版共享样式。已接入新版分段控件的页面不再套用旧标签栏、权限卡片的背景和圆角规则。保留已有 AppKit 原生控件，检查浅色和深色下实际生效的样式。

- macOS 优先使用 AppKit、SwiftUI、WebKit 或 Tauri 的系统控件，保留系统默认外观和交互。只设置必要的布局和可访问性属性，不额外绘制背景、边框、阴影、渐变、圆角或动画。
- 短操作反馈使用系统控件，任务通知走现有通知中心通道。不要自绘仿系统通知，也不要让复制等普通操作触发通知权限申请。
- 原生控件无法保留业务交互或当前系统不支持时，回退到现有共享组件。平台差异集中在 macOS 适配层，保持 Windows 行为不变。

## 项目速览与代码导航

BLS-OPS 是面向 Windows 和 macOS 的桌面运维工作台。前端使用 React 19、TypeScript、Vite 和 Zustand，桌面宿主使用 Tauri 2 和 Rust。普通工作台提供 SSH 终端、远程文件、数据库、监控和部署等功能，超能模式通过对话发起运维任务。以下路径相对于仓库根目录。

### 从界面追到后端

- **窗口和模式切换** 从 `src/main.tsx` 和 `src/App.tsx` 开始。主窗口进入超能模式时，普通 `Workbench` 保持挂载，以保留 SSH 会话、数据库标签和分屏。排查重复连接时注意入口有意省略了 React StrictMode，开发环境重复执行副作用会触发真实连接和断开。独立 SQL 窗口另有渲染分支。
- **标签和分屏** 在 `src/workbench/` 下按 `Workspace.tsx` → `WorkbenchPane.tsx` → `TabContent.tsx` 追踪。功能界面在 `views/`，跨组件状态在 `src/stores/`。终端连接生命周期可从 `views/terminal/use-terminal-session.ts` 开始。界面文案同步检查 `src/i18n/locales/zh-CN/` 和 `src/i18n/locales/en/`。
- **前后端接口** 从 `src/api/ops-api.ts` 找到实际调用的命令名，对照 `src/api/types/` 和 `src-tauri/src/commands/` 中的 Rust 参数与返回值。新增命令时检查 `src-tauri/src/commands.rs` 的导出和 `src-tauri/src/lib.rs` 的 `generate_handler!` 注册。共享运行状态见 `src-tauri/src/state.rs`。
- **数据持久化** 在 `src-tauri/src/` 下，`db/` 管理应用自身的 SQLite 数据，`database/` 处理用户连接的数据库。修改本地表结构时检查 `db/schema.rs` 的 `SCHEMA_VERSION` 和 `migrate`，覆盖新建与旧库升级。凭据表只保存密钥引用，密钥读写走 Rust 侧 `keyring.rs`。

### 超能模式排查入口

前端以下路径相对于 `src/workbench/views/terminal/extreme-core/`，后端相对于 `src-tauri/src/`。

1. **发送与执行** 从 `ExtremeCoreView.tsx` 和 `view/use-ask.ts` 跟到 `opsApi.aiAgentRun`。对应的 Rust 命令是 `commands/agent.rs` 的 `agent_start`。多轮循环在 `agent/runner.rs`，工具协议和命令构造分别在 `agent/protocol.rs` 和 `agent/tools.rs`。
2. **进度与恢复** `agent_start` 返回初始快照，任务继续在后端运行。`agent-event` 可能早于启动调用返回，保留先监听再启动的顺序。排查丢消息、重复卡片或任务串线时，按 `taskId` 对照 `view/use-agent-stream.ts`、`view/agent-events.ts`、`agent-run.ts`、`agent_snapshot` 和后端 `agent/state.rs`。
3. **服务操作** 列表和详情分别从 `ServiceListCard.tsx`、`ServiceDetailPane.tsx` 进入。检查 `commands/services_extreme.rs` 的 `extreme_service_action_prepare`、`extreme_service_action_execute` 和 `extreme_service_reverify`。对话中的服务发现另查 `agent/services.rs`。修改共享行为时同时验证对话、列表和详情入口。
4. **操作反馈** 前台对话的短提示和声音从 `operation-feedback.ts` 进入，分别由 `OperationFeedback.tsx` 和 `operation-sound.ts` 处理。只在实时事件发生时触发，恢复历史和切换对话时不要重放。后台通知另见 `src/desktop-notification/`。用 `test/operation-feedback.test.tsx` 和 `../test/extreme-core-chat.test.tsx` 的「查看所有服务」场景验证。
5. **操作自动纠错** 从 `view/use-ask.ts` 跟到 `recovery-memory.ts` 和后端 `commands/extreme.rs` 的 `extreme_memory_context`。仅在同一服务器、匹配请求下参考已验证的改法，保留原有审批和执行流程。测试见 `test/recovery-memory.test.ts`。
6. **MCP 连接** 市场模板见 `mcp-catalog.ts`，已保存实例的启动参数兼容处理见后端 `mcp.rs`。连接失败的摘要和可展开日志在 `view/ExtremeMcpPage.tsx`。

### 本地开发与验证

- 在仓库根目录使用 Node.js 20+ 和 `package.json` 的 `packageManager` 指定的 pnpm 版本，运行 `pnpm install --frozen-lockfile` 安装依赖。`pnpm dev` 只启动 Vite。验证原生窗口、IPC 或真实会话时使用 `pnpm tauri dev`，它会自动启动前端。
- 前端用 `pnpm exec vitest run <测试文件或目录>` 做定向验证，`pnpm test` 跑全套，`pnpm build` 执行 TypeScript 检查和 Vite 构建。Vitest 使用 happy-dom，桌面交互仍需在应用内验证。
- 在 `src-tauri/` 运行 `cargo fmt --all -- --check`、`cargo check --all-targets` 和 `cargo test --lib`。本地集成测试可用 `cargo test --test database_sqlite --test monitor_e2e --test p3_e2e --test ssh_e2e -- --test-threads=1`。外部数据库测试的服务依赖见 `.github/workflows/ci.yml`。
- 版本号以根目录 `package.json` 为准。需要升版时使用 `pnpm version:bump <patch|minor|major>`，用 `pnpm check:versions` 核对一致性。发布说明要求见下文。

## General-purpose operations agent

Design Extreme Mode as an adaptive, general-purpose operations agent. Users express goals in natural language. The agent should inspect the actual environment, choose appropriate tools, evaluate their results, and decide the next step. Do not make an agent's ability to investigate or manage a service depend on a hard-coded adapter for that product.

- Provide reusable tools for commands, file and directory access, changes with the configured backup policy, live output, networking, and task state. Preserve actual stdout, stderr, exit status, and execution outcomes for the model.
- Discover unfamiliar services from evidence such as processes, ports, service managers, containers, startup arguments, and configuration files. Continue investigating when information is missing. Clearly distinguish verified facts, inferences, and unknowns.
- Treat specialized Docker, Nginx, Kubernetes, and other adapters as optional enhancements for reliable structured data or specific APIs. Generic investigation and operations must remain available for services without an adapter. Avoid product-specific prompts or command lists as prerequisites for ordinary agent tasks.
- Render verified service discoveries through a shared structured service representation and a generic card. Include the server, service name, kind, observed state, confirmed target, relevant paths, and evidence when available. Do not fabricate fields, clickable paths, operation targets, or successful outcomes. Avoid duplicating the same service list in a separate Markdown table.
- Bind service actions to the correct server and a verified resource identity. When the execution method is unknown, let the agent investigate and use general tools before offering an action. Show execution and subsequent verification separately, including failures or unverified outcomes.
- Let the agent assess intent and choose actions, while the backend enforces the active permission and backup settings. Allow read-only inspection without repeated approvals. In ask mode, confirm changes according to the configured policy. In full-access mode, run ordinary operations directly and reserve confirmation for the configured severe-operation rules. When command impact is unclear, return a specific explanation so the agent can revise its approach; request user confirmation when the impact still cannot be resolved. Scope approval to the actual operation and target.
- Keep progress concise and truthful. Preserve task context, tool results, and real task state across the conversation. Let the agent adapt its plan to the evidence instead of forcing every request through a predetermined sequence.

When changing these features, preserve existing user data, task isolation, permission enforcement, and working specialized integrations. Validate changes through the normal conversation and service-card entry points, including an unfamiliar service that has no dedicated adapter.

## Cross-platform compatibility

All new and modified application features must support macOS as well as Windows. Check platform-specific behavior and existing abstractions before implementing changes, including filesystem paths and permissions, process execution, window and WebView behavior, keyboard shortcuts, scrolling, menus, and native integrations where relevant. Use platform-appropriate APIs and fallbacks rather than assuming Windows behavior. Preserve existing Windows functionality. Run relevant checks on the available platform, and clearly report when macOS behavior has not been verified on a Mac; do not claim cross-platform verification based only on Windows tests.

## Release notes

Before preparing or publishing a release, update the root `RELEASE_NOTES.md` with the changes actually included in that version. Write concise, user-facing Chinese and English descriptions with equivalent meaning; preserve the `## 中文` and `## English` section headings used by the application and release workflow. Verify the notes against the changes since the previous release, and do not describe unfinished or unverified work as released.

Keep GitHub Release notes and the updater manifest's `notes` field synchronized using the release workflow and `scripts/sync-release-notes.mjs`. Development displays this local file; production displays the published GitHub updater metadata. The update page displays only the relevant latest release and selects the language from the application's language setting. Preserve update signature verification and installation safeguards when changing this flow.

## File size and maintainability

New source code files must not exceed 1,000 physical lines, including blank lines and comments. Organize code into cohesive components and modules with clear responsibilities; split files before they become difficult to understand or maintain, even if they are below this limit. When extending an existing large file, prefer extracting related responsibilities into focused modules while preserving behavior and compatibility. Avoid splitting code arbitrarily or introducing unnecessary indirection solely to reduce line counts.
