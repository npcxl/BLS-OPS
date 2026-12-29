<div align="center">

<h1>Airlock</h1>

**Windows 和 macOS 原生客户端使用 Airlock。需要在 Work 对话与 OPS 工作台间切换，请选择 AirlockOps。**

Airlock is the native Work client for Windows and macOS. AirlockOps includes both Work and the OPS workspace.

[官网 Website](https://airlockops.com) ·
[English](https://airlockops.com/en/) ·
[下载 Download](#downloads) ·
[MIT](LICENSE)

</div>

<a id="downloads"></a>

## 选择客户端 · Downloads

| 客户端 / Client | 下载 / Download | 开发分支 / Branch |
| --- | --- | --- |
| Airlock · Windows x64 | [原生安装包 / Native installer](https://github.com/npcxl/BLS-OPS/releases?q=win-work-v) · [便携版 / Portable ZIP](https://github.com/npcxl/BLS-OPS/actions/workflows/windows-work.yml?query=branch%3Awin-dev+is%3Asuccess) | `win-dev` |
| Airlock · macOS Universal | [Apple Silicon + Intel](https://github.com/npcxl/BLS-OPS/tree/mac-dev/mac-build) · DMG / ZIP | `mac-dev` |
| AirlockOps · Windows x64 | [Tauri 正式版 / Stable release](https://github.com/npcxl/BLS-OPS/releases/latest) · NSIS / MSI | `dev` |

三个客户端独立更新。旧版安装包可能仍显示 BLS-OPS Work、BLS Work 或 Ops Workbench。升级时请选择同一客户端。Windows 原生版和 AirlockOps 使用不同的更新清单。

Each client updates separately. Earlier installers may still be named BLS-OPS Work, BLS Work or Ops Workbench. Choose the same edition when upgrading. Airlock for Windows and AirlockOps use separate update feeds.

本分支使用 Rust 和 GPUI。有关原生安装包和更新过渡的说明见 [Windows 升级说明](scripts/airlock-windows.md)。

## Airlock Windows 原生版 · 开发分支操作

| 想做什么 | 操作与范围 |
| --- | --- |
| 切换工作区 | 输入 `/workspace` 新建、重命名或切换工作区。对话按工作区分开，服务器和模型共用。切换前请等当前工作区内的任务与队列结束。 |
| 另试一种回答 | 右键历史消息创建分支，或输入 `/fork`。在助手回复上选重新生成，或输入 `/regenerate`，会从对应提问前另开分支，仅生成文本。带附件的提问需要重新选择附件。 |
| 减少历史用量 | `/compact` 在本机提取已完成对话的要点，后续发送保留新消息和当前会话的历史条数限制，原文仍在。 |
| 先审阅计划 | 默认按当前权限直接执行。在服务器对话中以「先规划」或 `/plan` 开头，仅本次任务先核实并提交计划。批准后仍按原权限执行，强制审阅规则始终生效。 |
| 澄清需求 | 在服务器对话中输入 `/grill-me` 加任务说明。完全访问下也可以只问问题，这一轮不会执行命令。 |
| 恢复编辑 | 输入 `/rewind` 查看本次打开期间当前对话和服务器仍在跟踪的编辑器备份。核对差异后再恢复。终端命令和数据库操作不在恢复范围内。 |
| 定时巡检 | 输入 `/cron 0 9 * * 1-5 磁盘巡检` 查看工作日早九点的任务草稿。客户端按本机时间调度，保存启用后生效。定时发布只执行一次。 |
| 编辑与排错 | 在文件或 SQL 编辑器使用 `Ctrl+I` 查看改写建议，采纳后仍是草稿。SQL 执行计划仅支持只读查询。主配置 `nginx.conf` 可选远程预检，服务不会自动重载。 |

## AirlockOps · 中文

AirlockOps 使用 Tauri 2、React 和 Rust，提供 SSH 终端、服务监控、远程文件和数据库工具。

**能做什么**

- **真实 SSH 终端**：xterm.js，支持密码 / 私钥 / 私钥加口令 / ProxyJump 双跳，断线重连；原位命令补全（300+ 常用命令，拼错一步也能纠）。
- **服务器监控**：CPU / 内存 / 磁盘 / 网络 / 负载 / 进程 / NVIDIA GPU，30 分钟趋势，明细可下钻。
- **服务与日志**：systemd 服务启停与自启管理；journald 按单元、级别查询并跟随。
- **远程文件**：SFTP 上传（含拖拽）、重命名、删除、在线编辑，跟随终端 `cd`。
- **数据库工作台**：MySQL / MariaDB / PostgreSQL / SQLite / Redis；查询分页、结果可直接改行、导出 CSV、结构编辑。
- **命令智能中心**：内置知识库 + 风险分级，只读命令直接跑，中风险二次确认。
- **部署**：项目步骤编排、一键执行、实时日志、历史回看。
- **安全**：远程命令由 Rust 侧白名单模板生成，前端不传命令字符串；凭据只存系统 Keyring；首次连接校验 Host Key；CSP 默认开启。

**安装**

到 [AirlockOps 正式版](https://github.com/npcxl/BLS-OPS/releases/latest) 下载 `*.exe` 或 `*.msi` 双击安装即可，应用内置自动更新。
也可以从官网 [airlockops.com](https://airlockops.com) 进入下载页。

**官网与专题页**

- [AirlockOps 官网](https://airlockops.com)：产品介绍、更新日志与下载
- [AI 运维助手（超能模式）](https://airlockops.com/ai-ops/)：一句话描述目标，确认后再执行
- [AI 运维的安全边界](https://airlockops.com/ai-ops-safety/)：AI 改配置前该确认什么
- [Windows SSH 客户端](https://airlockops.com/ssh-client/)：终端、SFTP 与数据库在同一个窗口
- [数据库客户端](https://airlockops.com/database/)：MySQL / PostgreSQL / Redis 一站管理
- [English site](https://airlockops.com/en/)

**开发**

```bash
pnpm install
pnpm tauri dev          # 前端热更 + Rust 增量编译
pnpm build && pnpm test # 类型检查 / 构建 / 单测
cargo test --lib --manifest-path src-tauri/Cargo.toml
```

CI 见 `.github/workflows/ci.yml`（frontend / backend / database 三个 job），发布由 tag 触发 `.github/workflows/release.yml`。

---

## AirlockOps · English

AirlockOps uses Tauri 2, React and Rust for SSH terminals, monitoring, remote files and database tools.

**What it does**

- **Real SSH terminal** — xterm.js, password / private key / key + passphrase / ProxyJump, auto-reconnect, inline completion for 300+ commands with one-edit typo correction.
- **Server monitoring** — CPU, memory, disk, network, load, processes and NVIDIA GPUs with 30-minute trends and drill-down tables.
- **Services & logs** — manage systemd units and autostart; query and follow journald by unit and level.
- **Remote files** — SFTP upload (including drag & drop), rename, delete and inline editing, tracking the terminal's `cd`.
- **Database workbench** — MySQL, MariaDB, PostgreSQL, SQLite and Redis: paged query results, in-place row editing, CSV export and schema editing.
- **Command center** — a built-in knowledge base with risk tiers: read-only commands run directly, medium-risk ones ask for confirmation.
- **Deployments** — compose project steps, run them with live logs and browse past runs.
- **Security** — remote commands are generated from Rust-side whitelisted templates, the frontend never sends command strings; credentials live in the OS keyring; host keys are verified on first connect; CSP is on by default.

**Install**

Grab the `*.exe` or `*.msi` from [AirlockOps releases](https://github.com/npcxl/BLS-OPS/releases/latest) and run it — the app updates itself.
You can also start from the website: [airlockops.com](https://airlockops.com).

**Site and topic pages**

- [AirlockOps website](https://airlockops.com/en/): product tour, changelog and downloads
- [AI ops assistant](https://airlockops.com/en/ai-ops/): describe the task, confirm, then run
- [Where AI ops has to stop](https://airlockops.com/en/ai-ops-safety/): what to confirm before an edit
- [Windows SSH client](https://airlockops.com/en/ssh-client/): terminal, SFTP and SQL in one window
- [Database client](https://airlockops.com/en/database/): MySQL / PostgreSQL / Redis

**Development**

```bash
pnpm install
pnpm tauri dev          # frontend HMR + incremental Rust build
pnpm build && pnpm test # typecheck / build / unit tests
cargo test --lib --manifest-path src-tauri/Cargo.toml
```

CI lives in `.github/workflows/ci.yml` (frontend / backend / database jobs); releases are cut by pushing a tag, see `.github/workflows/release.yml`.

---

## License

MIT
