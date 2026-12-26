/// 超能模式的服务器操作 Agent（工具协议、风险分级、多轮循环）。
pub mod agent;
/// 整机配置备份 / 恢复（服务器、分组、凭据元数据、指纹、项目、设置）。
pub mod backup;
/// First/second-layer server capability recognition — the P3 pipeline start.
pub mod capability_probe;
/// P4 Linux 命令智能中心：知识库、检索与安全执行（P4.0–P4.3）。
pub mod command_center;
pub mod commands;
/// 高性能数据库工作台（MySQL 原生协议、SSH 隧道、查询任务、CSV 导出）。
pub mod database;
/// 本地 SQLite 持久化。`pub` 是为了让 `tests/` 里的真实集成测试能用与
/// 生产完全相同的 schema/迁移，而不是在测试里手抄一份建表 SQL。
pub mod db;
/// P5.0 智能部署中心领域模型（应用/环境/服务/方案图/运行/版本）。
///
/// 只建模与校验，**不执行任何部署**：模型里没有任何自由文本命令字段，
/// 校验层拒绝一切含 shell 元字符的输入（见模块文档）。
pub mod deployment;
/// Fourth-layer deployment adapter registry.
pub mod deployment_adapter;
/// Round 1 of project discovery: enumerate real deployment instances.
pub mod deployment_collector;
/// On-demand directory-size calculation (SFTP `du` / recursive walk).
pub mod dirsize;
/// Container and image management over the live session (P3-1.3).
pub mod docker;
/// 编辑器历史版本（保存前把旧内容留在本机，支持查看与恢复）。
pub mod editor_history;
/// 本地编辑器同步（VS Code/Cursor 等编辑远程文件，保存自动回传服务器）。
pub mod editor_sync;
/// 服务器运行环境探测（Nginx 在宿主机 / Docker / Compose）。纯逻辑 + 只读采集。
pub mod env_probe;
/// 超能模式对话的压缩导出与安全导入（`.blschat`，含 SHA-256 校验与全量 ID 重分配）。
pub mod extreme_chat_archive;
mod extreme_chat_archive_servers;
#[cfg(test)]
mod extreme_chat_archive_tests;
pub mod git_access;
pub mod host;
/// journald log querying (P3-1.2).
pub mod journal;
pub mod keyring;
/// MCP 服务管理 + 最小客户端（stdio / HTTP JSON-RPC）。
pub mod mcp;
/// 本机 MCP 运行环境解析（uv / uvx / Node / npx / Docker），检测与启动共用。
pub mod mcp_runtime;
/// Public so the integration tests in `tests/` can drive the real monitoring
/// layer against an in-process SSH server.
pub mod monitor;
/// Nginx site and configuration management (P3-1.4).
pub mod nginx;
/// 命令层统一错误（stage / message / detail / retryable），前端 `toAppError` 直接消费。
pub mod ops_error;
pub mod output_adapter;
pub mod project_discovery;
/// 项目级部署准备检查（针对单个项目，而非全局可行性图谱）。纯逻辑，无 I/O。
pub mod project_readiness;
/// Shared helpers for running fixed commands on a session.
pub mod remote;
/// The security boundary: every management command is built here (P3-2.4).
pub mod safe;
/// 服务识别目录与宿主路径归属判定（P3 只读判定的单一事实来源：
/// 镜像 / 单元 / 端口 → 服务，路径 → 系统目录还是项目根）。纯判定，零 I/O。
pub mod service_catalog;
/// Public so the integration tests in `tests/` can drive the real SSH layer.
pub mod ssh;
pub mod state;
/// systemd service management (P3-1.1).
pub mod systemd;
/// 文件传输任务中心（上传 / 下载队列，可取消、可重试）。
pub mod transfer;
/// 远程回收站（删除先移动，可恢复）。
pub mod trash;
/// 实例业务分类器：应用服务 / 基础设施 / 系统组件 / 待归类 四个互斥集合。
/// 只在后端做判定，React 只展示结果。纯逻辑，零 I/O。
pub mod workload_class;
