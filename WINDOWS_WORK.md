# Windows 原生 Work

在 BLS-OPS 的 `win-dev` 分支开发。启动直接进入 Work。Windows UI 由 Rust、Zed GPUI 和 GPUI Kit 绘制，交互终端使用 alacritty_terminal。仅内置网页标签页使用 WebView2。代码基于同一作者的 rust-ops 原型 `c017e51493197aac7f2e48045d4b04d625af13cb`，保留原 MIT 许可。

## 启动

在 Windows 上安装 Rust stable MSVC 工具链、Visual Studio C++ 构建工具和 Windows SDK。网页标签页需要 WebView2 Runtime。用 PowerShell 在仓库根目录运行以下命令。

```powershell
cargo run --locked --bin bls-ops-windows
```

已构建的开发版位于 `target\debug\bls-ops-windows.exe`。原 React、Tauri 和 macOS 的启动命令和文件保持原样。Windows 原生版与原应用的构建根目录、登录凭据和数据库分开。

- 首次打开使用空白数据。设置中可以添加模型和工具。服务器从新聊天的目标选择或右侧服务器面板添加，首次连接先核对主机指纹。
- 右侧可以打开服务器详情、终端、远程文件、服务、监控、日志、SQL、网页和执行记录。宽度不足时从面板标题或标签末尾展开工具菜单。连接中断后会尝试重连一次，可在设置的「执行与计划」关闭。不会重放上次运行的命令。
- 对话框的「＋」可以带着当前草稿新建巡检或安全值守，也可使用 `/自动化 检查磁盘空间`、`/值守 检查服务异常`。草稿须在任务页保存后才会进入计划。AI 巡检会把所需的检查结果发送给默认模型。
- `/发布 /srv/staging/index.html /srv/www/index.html` 打开一次性发布预览。只支持同一服务器上的两个已有 UTF-8 HTML 文件，各不超过 128 KiB。先核对基础结构及版本，再确认时间。执行前重新核对服务器、账户和文件指纹，保留备份，替换并用 SFTP 回读。两次重命名之间可能存在短暂窗口，不保证原子切换。网站 HTTP 验证、Git 构建和失败后网站级回滚尚未接入。
- 计划需要客户端运行且目标已连接。错过发布窗口、版本漂移或结果不确定时不自动重放。只读巡检和发布授权分开。
- SQL 支持 SQLite、MySQL、PostgreSQL 和 Redis 的查询子集。使用只读账号，外部连接使用 TLS。远程密码只用于本次查询。SQL 过滤不能代替服务器账号权限。

## 开发及验证

[Windows 开发规则](crates/AGENTS.md) · [应用入口](crates/app/src/lib.rs) · [Work 窗口](crates/app/src/root_view.rs) · [执行器](crates/agent/src/runner.rs)

```powershell
cargo fmt --all -- --check
cargo build --locked
cargo test --workspace --locked
```

默认数据目录是 `%APPDATA%\BLS-OPS-Windows`。隔离演示时，将本次进程的 `BLS_OPS_WINDOWS_DATA_DIR` 指向新的空目录。不要指向原应用的用户数据目录。模型和 SSH 密钥使用系统凭据库，隔离演示不应填写真实密钥。

## 当前验收边界

- 已用隔离数据在 Windows 启动，检查浅色、深色、三栏会话、工具菜单和任务表单。测试包括事件归属、权限判断、模型协议、上下文压缩、任务领取、文件冲突与备份、SQL 查询边界。
- 尚未连接用户真实服务器、外部数据库、在线模型或 MCP 服务做端到端验收。证书与密钥、跨屏 DPI、中文输入法组合输入、长时间断线恢复和大数据量交互需单独验收。
- 本开发版仍缺少原版完整的子代理编排、全部设置的自然语言操作、Git 发布、完整数据库管理、外部告警通道和正式更新链路。没有迁移旧版的任务、凭据和历史，也未对原版逐屏做像素比对。
