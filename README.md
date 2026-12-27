<div align="center">

<h1>Ops Workbench</h1>

### BLS-OPS

**SSH 优雅的桌面运维工作台** —— 连上服务器之后，终端、监控、服务、文件、数据库都在同一个窗口里。

**An SSH-first desktop operations workbench** — terminal, monitoring, services, files and databases in one window.

[官网 Website](https://ops.xlcig.cn) ·
[English](https://ops.xlcig.cn/en/) ·
[下载 Download](#downloads) ·
[MIT](LICENSE)

</div>

---

<a id="downloads"></a>

## 选择客户端 · Downloads

| 客户端 / Client | 下载 / Download | 更新 / Updates |
| --- | --- | --- |
| Tauri 桌面版 · Windows x64 | [正式版 / Stable](https://github.com/npcxl/BLS-OPS/releases/latest) · `-setup.exe` / `.msi` | 应用内更新 / In-app updates |
| Windows Work 原生版 · x64 | [预览构建 / Preview builds](https://github.com/npcxl/BLS-OPS/actions/workflows/windows-work.yml?query=branch%3Awin-dev+is%3Asuccess) · ZIP | 手动解压 / Portable |
| macOS Work 原生版 · Apple Silicon + Intel | [通用包 / Universal](https://github.com/npcxl/BLS-OPS/tree/mac-dev/mac-build) · DMG / ZIP | 独立版本 / Separate builds |

三个客户端独立编号。Windows 原生预览版仅含 Work 模式。登录 GitHub，打开最近一次成功的构建，在 **Artifacts** 下载 Windows-Work-x64，解压并核对内层 ZIP 的 SHA-256。此预览版没有 Windows 代码签名。Mac 包由 macOS 维护者单独上传。

Each client has its own version. For the unsigned, Work-only Windows preview, sign in to GitHub and open the latest successful run. Download Windows-Work-x64 under **Artifacts**, extract it and verify the inner ZIP against its SHA-256 file. The macOS maintainer uploads Mac builds separately.

## 中文

基于 Tauri 2 + React + Rust，主要面向 Windows：安装包不到 15 MB，不需要额外装运行时。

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

到 [Tauri 正式版](https://github.com/npcxl/BLS-OPS/releases/latest) 下载 `*-setup.exe` 或 `*.msi` 双击安装即可，应用内置自动更新。
也可以从官网 [ops.xlcig.cn](https://ops.xlcig.cn) 进入下载页。

**官网与专题页**

- [BLS-OPS 官网](https://ops.xlcig.cn)：产品介绍、更新日志与下载
- [AI 运维助手（超能模式）](https://ops.xlcig.cn/ai-ops/)：一句话描述目标，确认后再执行
- [AI 运维的安全边界](https://ops.xlcig.cn/ai-ops-safety/)：AI 改配置前该确认什么
- [Windows SSH 客户端](https://ops.xlcig.cn/ssh-client/)：终端、SFTP 与数据库在同一个窗口
- [数据库客户端](https://ops.xlcig.cn/database/)：MySQL / PostgreSQL / Redis 一站管理
- [English site](https://ops.xlcig.cn/en/)

**开发**

```bash
pnpm install
pnpm tauri dev          # 前端热更 + Rust 增量编译
pnpm build && pnpm test # 类型检查 / 构建 / 单测
cargo test --lib --manifest-path src-tauri/Cargo.toml
```

Tauri 使用 `prod` 分支和 `vX.Y.Z` 标签。默认发布 Windows x64，Tauri macOS 兼容性检查和打包可手动勾选。先更新双语 `RELEASE_NOTES.md`，再运行 `.github/workflows/release.yml`。只有 Tauri 正式版更新 `latest.json`。

原生 Windows 客户端在 `win-dev` 开发。相关改动推送后自动测试、打包，手动运行 Windows Work 工作流也会构建 `win-dev`。本地在该分支用 PowerShell 7 运行 `./scripts/package-windows-work.ps1`，产物在 `target/windows-work/`。需要公开预览版时，先更新 `crates/app/WINDOWS_NOTES.md`，再推送与原生 Cargo 版本一致的 `win-work-v<版本号>` 标签。预览版不会替换最新正式版。

---

## English

Built on Tauri 2 + React + Rust, Windows-first: the installer is under 15 MB and needs no separate runtime.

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

Run the `*-setup.exe` or `*.msi` from the [stable Tauri release](https://github.com/npcxl/BLS-OPS/releases/latest). The app updates itself.
You can also start from the website: [ops.xlcig.cn](https://ops.xlcig.cn).

**Site and topic pages**

- [BLS-OPS website](https://ops.xlcig.cn/en/): product tour, changelog and downloads
- [AI ops assistant](https://ops.xlcig.cn/en/ai-ops/): describe the task, confirm, then run
- [Where AI ops has to stop](https://ops.xlcig.cn/en/ai-ops-safety/): what to confirm before an edit
- [Windows SSH client](https://ops.xlcig.cn/en/ssh-client/): terminal, SFTP and SQL in one window
- [Database client](https://ops.xlcig.cn/en/database/): MySQL / PostgreSQL / Redis

**Development**

```bash
pnpm install
pnpm tauri dev          # frontend HMR + incremental Rust build
pnpm build && pnpm test # typecheck / build / unit tests
cargo test --lib --manifest-path src-tauri/Cargo.toml
```

Tauri uses `prod` and `vX.Y.Z` tags. Windows x64 is the default. Tauri macOS checks and packaging are optional manual inputs. Update the bilingual `RELEASE_NOTES.md` before running `.github/workflows/release.yml`. Only a stable Tauri release updates `latest.json`.

Native Windows changes on `win-dev` trigger tests and packaging. Manual Windows Work runs also build `win-dev`. On that branch, run `./scripts/package-windows-work.ps1` with PowerShell 7 for a local build under `target/windows-work/`. For a public preview, update `crates/app/WINDOWS_NOTES.md` and push a `win-work-v<version>` tag matching the native Cargo version. Previews leave the latest stable release unchanged.

---

## License

MIT
