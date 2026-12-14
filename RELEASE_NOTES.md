## 中文

### 写操作审计与恢复
- 中断或重启后继续执行时，会先读取后端的写操作记录；已经发出但结果未知的操作必须先做只读核实，不会自动重放。
- 每次写入都会记录目标、权限模式、审批、状态、备份与证据，任务历史可按操作 ID 查看完整链路。
- 对话备份导出会一并携带写操作审计记录，导入后仍能按任务对应。

### 脱敏
- 命令输出、MCP 返回、实时日志、粘贴引用、附件文本与对话快照统一脱敏，密钥与私钥正文不会进入历史、导出或界面。
- 审计记录里的命令参数同样脱敏。

### 执行与验收
- 写后验收能正确识别服务状态查询与文件核对，减少「已执行但未验证」的误判。
- 修复服务器断线重连后服务详情仍复用旧会话导致无法加载的问题，并在断连时支持直接重连。
- 修复数据库工作台 MySQL/MariaDB 执行 `UPDATE` / `INSERT` / `DELETE` / DDL 语句时未返回执行结果与影响行数的问题，以及连接失败时残留表头的问题。
- 修复备份校验、流式输出与相关回归测试。

## English

### Write operation audit and recovery
- Continuing an interrupted or restarted task now reads the backend's write records first; operations that were sent but have an unknown outcome must be verified with read-only checks and are never replayed automatically.
- Every write records its target, permission mode, approval, status, backup and evidence, and task history shows the full chain by operation ID.
- Conversation exports carry the write-operation audit records, and imports keep them linked to their tasks.

### Redaction
- Command output, MCP results, live logs, pasted references, attachment text and conversation snapshots are redacted consistently; secret values and private-key bodies no longer reach history, exports or the UI.
- Command arguments in audit records are redacted as well.

### Execution and verification
- Post-write verification now recognizes service status checks and file checks correctly, reducing false "executed but unverified" results.
- Fix service details reusing stale SSH sessions after disconnect/reconnect and allow reconnecting directly when disconnected.
- Fix MySQL/MariaDB `UPDATE` / `INSERT` / `DELETE` / DDL queries returning no execution result or affected-row count in the database workbench, and hide stale table headers when disconnected.
- Fix backup validation, streaming output and related regression tests.
