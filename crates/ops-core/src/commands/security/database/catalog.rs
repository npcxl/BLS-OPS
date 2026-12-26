use super::*;
use crate::database::capability::DriverFamily;
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub(super) struct Metric {
    pub key: String,
    pub group: String,
    pub title: String,
    pub unit: String,
    pub limit: Option<f64>,
}

pub(super) type Values = BTreeMap<String, f64>;
pub(super) type Rules = BTreeMap<String, Option<f64>>;

pub(super) fn catalog(family: DriverFamily) -> Vec<Metric> {
    let mut metrics = Vec::new();
    let mut add = |group: &str, key: &str, title: &str, unit: &str, limit: Option<f64>| {
        metrics.push(Metric {
            key: key.into(),
            group: group.into(),
            title: title.into(),
            unit: unit.into(),
            limit,
        })
    };
    add("连接与可用性", "latency", "连接耗时", "ms", Some(1500.0));
    if matches!(family, DriverFamily::MySql | DriverFamily::Postgres) {
        add("连接与可用性", "connections", "当前连接数", "", None);
        add("连接与可用性", "utilization", "连接占用率", "%", Some(85.0));
        add("访问来源", "clientSessions", "按来源统计连接", "", None);
        add(
            "会话与慢查询",
            "runningSlow",
            "运行至少 30 秒的请求",
            "",
            Some(1.0),
        );
        add(
            "会话与慢查询",
            "repeatRate",
            "单一指纹最高执行频率",
            "次/s",
            Some(20.0),
        );
        add("会话与慢查询", "active", "活跃会话", "", None);
        add("会话与慢查询", "longest", "最长活跃请求", "s", Some(30.0));
        add("事务与锁", "waits", "锁等待数", "", Some(1.0));
        add("事务与锁", "transaction", "最长事务", "s", Some(120.0));
        add("事务与锁", "deadlocks", "累计死锁", "", None);
        add("容量与对象", "size", "当前库大小", "MiB", None);
        add("容量与对象", "tables", "可见表数量", "", None);
        add("缓存与 I/O", "miss", "缓存未命中率", "%", None);
        add("安全与权限", "admins", "高权限账号数", "", None);
    }
    if matches!(family, DriverFamily::MySql) {
        add("连接与可用性", "uptime", "运行时长", "s", None);
        add("会话与慢查询", "newSlow", "本轮新增慢查询", "", Some(1.0));
        add("会话与慢查询", "slow", "累计慢查询", "", None);
        add("吞吐与负载", "queries", "累计请求数", "", None);
        add("吞吐与负载", "inbound", "累计接收", "MiB", None);
        add("吞吐与负载", "outbound", "累计发送", "MiB", None);
        add("缓存与 I/O", "dirty", "脏页比例", "%", Some(75.0));
        add("缓存与 I/O", "diskTemps", "累计磁盘临时表", "", None);
        add("安全与权限", "aborted", "累计连接失败", "", None);
        add("安全与权限", "errors", "累计拒绝访问", "", None);
        add("安全与权限", "anonymous", "匿名账号数", "", Some(1.0));
        add("复制与持久性", "replicas", "复制通道数", "", None);
        add("复制与持久性", "lag", "最大复制延迟", "s", Some(60.0));
        add("复制与持久性", "broken", "异常复制通道", "", Some(1.0));
        add("复制与持久性", "binaryLog", "二进制日志", "bool", None);
        add("复制与持久性", "readonly", "实例只读", "bool", None);
    }
    if matches!(family, DriverFamily::Postgres) {
        add("连接与可用性", "uptime", "运行时长", "s", None);
        add("会话与慢查询", "idleTx", "事务中空闲会话", "", Some(5.0));
        add("吞吐与负载", "commits", "累计提交", "", None);
        add("吞吐与负载", "rollbacks", "累计回滚", "", None);
        add("吞吐与负载", "reads", "累计返回行", "", None);
        add("吞吐与负载", "writes", "累计变更行", "", None);
        add("缓存与 I/O", "temp", "累计临时文件", "MiB", None);
        add("容量与对象", "deadTuples", "估计死元组数", "", None);
        add("容量与对象", "invalidIndexes", "无效索引数", "", Some(1.0));
        add("安全与权限", "noTls", "当前库非 TLS 客户端", "", None);
        add("复制与持久性", "replicas", "直连副本数", "", None);
        add("复制与持久性", "walLag", "最大回放差距", "MiB", Some(256.0));
        add("复制与持久性", "inactiveSlots", "非活跃复制槽", "", None);
        add("复制与持久性", "archiveErrors", "累计归档失败", "", None);
        add("复制与持久性", "standby", "恢复模式", "bool", None);
    }
    if matches!(family, DriverFamily::Redis) {
        add("连接与可用性", "uptime", "运行时长", "s", None);
        add("连接与可用性", "connections", "当前连接数", "", None);
        add("连接与可用性", "utilization", "连接占用率", "%", Some(85.0));
        add("会话与慢查询", "blocked", "阻塞客户端", "", Some(10.0));
        add("会话与慢查询", "slowLog", "慢日志条数", "", None);
        add("吞吐与负载", "ops", "每秒操作", "ops/s", None);
        add("吞吐与负载", "input", "接收速率", "KiB/s", None);
        add("吞吐与负载", "output", "发送速率", "KiB/s", None);
        add("吞吐与负载", "errorReplies", "累计错误响应", "", None);
        add("缓存与 I/O", "miss", "缓存未命中率", "%", None);
        add("缓存与 I/O", "evictions", "累计淘汰键", "", None);
        add("容量与对象", "memory", "已用内存", "MiB", None);
        add("容量与对象", "memPct", "内存上限占用率", "%", Some(85.0));
        add("容量与对象", "fragmentation", "内存碎片比", "×", None);
        add("容量与对象", "keys", "当前库键数量", "", None);
        add("安全与权限", "denied", "累计 ACL 认证失败", "", None);
        add("安全与权限", "rejected", "累计拒绝连接", "", None);
        add("复制与持久性", "replicas", "直连副本数", "", None);
        add(
            "复制与持久性",
            "disconnected",
            "主从链路中断",
            "bool",
            Some(1.0),
        );
        add("复制与持久性", "rdb", "最近快照失败", "bool", Some(1.0));
        add("复制与持久性", "aof", "AOF 写入失败", "bool", Some(1.0));
        add("复制与持久性", "lastSave", "距上次保存", "s", None);
        add("复制与持久性", "changes", "未保存变更", "", None);
    }
    if matches!(family, DriverFamily::Sqlite) {
        add("容量与对象", "size", "当前库大小", "MiB", None);
        add("容量与对象", "free", "空闲页比例", "%", None);
        add("容量与对象", "tables", "用户表数量", "", None);
        add("容量与对象", "indexes", "索引数量", "", None);
        add("容量与对象", "views", "视图数量", "", None);
        add("容量与对象", "triggers", "触发器数量", "", None);
        add("缓存与 I/O", "page", "页大小", "B", None);
        add("缓存与 I/O", "walSize", "WAL 文件大小", "MiB", Some(512.0));
        add("复制与持久性", "wal", "WAL 模式", "bool", None);
        add("复制与持久性", "schema", "结构版本", "", None);
        add("复制与持久性", "version", "应用数据版本", "", None);
    }
    metrics
}
