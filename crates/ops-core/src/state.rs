use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use crate::{
    database::{DatabaseManager, RedisManager},
    db::AppDb,
    deployment::ai::model::AiReviewRegistry,
    deployment::artifact::tasks::TaskRegistry,
    deployment::run::{EnvironmentLocks, RunRegistry},
    dirsize::DirectorySizeRegistry,
    editor_sync::SyncRegistry,
    monitor::MonitorRegistry,
    project_discovery::ScanRegistry,
    ssh::SshSessionManager,
};

#[derive(Clone)]
pub struct AppState {
    pub events: Option<Arc<dyn crate::host::EventSink>>,
    pub db: Arc<AppDb>,
    pub ssh: SshSessionManager,
    /// Rate baselines for monitoring, one per session. Disconnecting a session
    /// forgets it so a reconnect measures from scratch.
    pub monitor: MonitorRegistry,
    pub project_scans: ScanRegistry,
    /// On-demand directory-size computations, one per session + path.
    pub dir_sizes: Arc<DirectorySizeRegistry>,
    /// 本地编辑器同步会话（编辑器保存 → SFTP 回传）。
    pub editor_syncs: SyncRegistry,
    /// P5.1 制品导入任务（指纹 / 安全扫描 / 识别），内存态 + 可取消。
    pub artifact_imports: TaskRegistry,
    /// P5.3 部署运行（取消位 + 本次运行已批准的节点）。
    pub runs: RunRegistry,
    /// P5.3 环境锁：**禁止两个部署同时改同一个环境**。
    pub env_locks: EnvironmentLocks,
    /// P5.5 AI 复核任务（取消位；任务状态本身在数据库里）。
    pub ai_reviews: AiReviewRegistry,
    /// 超能 Agent 的运行中任务（循环跑在这里，不随 WebView 卸载而中断）。
    pub agents: crate::agent::AgentRegistry,
    /// 服务器文件变更记录：预览 / 实际回读的**当时快照**与 Diff。
    ///
    /// 内存态、按 taskId / workspaceId 归属；重启后清空（历史 Diff 不会随服务器
    /// 再次修改而变，但也不跨进程持久化）。
    pub changes: crate::agent::ChangeRegistry,
    /// 超能模式已核验服务注册表与单次确认/执行令牌。
    pub service_registry: crate::agent::ServiceRegistry,
    /// 命令检索的收藏/使用快照：避免每次按键都开库查两张表。
    pub command_search: crate::command_center::CommandSearchCache,
    /// 文件传输任务中心（上传 / 下载队列，内存态 + 可取消）。
    pub transfers: Arc<crate::transfer::TransferCenter>,
    /// 数据库工作台：连接运行时、隧道、会话、查询与导出。
    pub database: DatabaseManager,
    /// Redis 引擎：与 SQL 管线平行的键值会话与订阅任务。
    pub redis: RedisManager,
    /// 用户通过系统保存对话框明确选过的导出目标；前端不能自行传任意路径。
    pub export_paths: Arc<Mutex<HashSet<String>>>,
    /// Manual and scheduled retries share the same live poll per watch.
    pub watch_polls: Arc<Mutex<HashSet<String>>>,
}

impl AppState {
    pub fn with_events(mut self, sink: Arc<dyn crate::host::EventSink>) -> Self {
        self.events = Some(sink);
        self
    }

    pub(crate) fn changed(&self, topic: &str) {
        if let Some(events) = &self.events {
            let _ = events.emit(topic, serde_json::Value::Null);
        }
    }

    pub fn new(db: AppDb) -> Self {
        Self {
            events: None,
            db: Arc::new(db),
            ssh: SshSessionManager::default(),
            monitor: MonitorRegistry::default(),
            project_scans: ScanRegistry::default(),
            dir_sizes: Arc::new(DirectorySizeRegistry::default()),
            editor_syncs: SyncRegistry::default(),
            artifact_imports: TaskRegistry::default(),
            runs: RunRegistry::default(),
            env_locks: EnvironmentLocks::default(),
            ai_reviews: AiReviewRegistry::default(),
            agents: crate::agent::AgentRegistry::default(),
            changes: crate::agent::ChangeRegistry::default(),
            service_registry: crate::agent::ServiceRegistry::default(),
            command_search: crate::command_center::CommandSearchCache::default(),
            transfers: Arc::new(crate::transfer::TransferCenter::new()),
            database: DatabaseManager::default(),
            redis: RedisManager::default(),
            export_paths: Arc::new(Mutex::new(HashSet::new())),
            watch_polls: Arc::default(),
        }
    }
}
