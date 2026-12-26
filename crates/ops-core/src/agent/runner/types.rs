use super::*;

/// 一条命令**边跑边回显**的总上限（超过后只由结束事件给完整输出）。
pub(super) const LIVE_OUTPUT_LIMIT: usize = 256 * 1024;
/// 等用户回答问题的上限（比审批长：用户可能离开一会儿）。
pub(super) const QUESTION_SECONDS: u64 = 10 * 60;
/// 单个只读子任务的墙钟上限。超时后结果可能不确定，只能报"未验证"。
#[cfg(not(test))]
pub(super) const CHILD_TIMEOUT: Duration = Duration::from_secs(180);
#[cfg(test)]
pub(super) const CHILD_TIMEOUT: Duration = Duration::from_secs(1);
/// 文本协议没有 call id：用它给问题生成稳定且唯一的 id。
pub(super) static QUESTION_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 事件名（前端 `src/lib/events.ts` 里是同一个字符串）。
pub const AGENT_EVENT: &str = "agent-event";

/// 多模态消息片段（与前端 `AgentContentPart` 对应）。
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentContentPart {
    Text {
        text: String,
    },
    ImageUrl {
        url: String,
        #[serde(default)]
        label: Option<String>,
    },
    VideoUrl {
        url: String,
        #[serde(default, rename = "mimeType")]
        mime_type: Option<String>,
        #[serde(default)]
        label: Option<String>,
    },
}

/// 一轮对话消息（前端只传角色与文本）。
#[derive(Debug, Clone)]
pub struct AgentTurn {
    pub role: String,
    pub content: String,
}

/// 三档操作权限。与旧的 `allow_sudo` / `auto_approve_writes` 布尔字段并存：
/// 新客户端传 `permission_mode`，旧客户端按布尔推断。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionMode {
    /// 只读：只执行 Read 工具；写 / 危险操作直接拒绝，不产生审批。
    ReadOnly,
    /// 按需确认：写 / 危险操作逐条审批。
    Ask,
    /// 完全访问：写 / 改 / 删直接执行；严重操作仍审批。
    Full,
}

/// 执行器对一条操作的统一裁决：允许 / 需要确认 / 拦截。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionDecision {
    Allow,
    Confirm,
    Block,
}

/// 三档权限 + 风险 + 严重操作的唯一判定入口。
pub fn permission_decision(
    mode: PermissionMode,
    planned: &PlannedTool,
    auto_approve_writes: bool,
) -> PermissionDecision {
    let needs = planned.call.risk.needs_approval();
    if mode.is_read_only() && needs {
        return PermissionDecision::Block;
    }
    let full = mode == PermissionMode::Full || auto_approve_writes;
    if requires_confirmation(planned, full) {
        PermissionDecision::Confirm
    } else {
        PermissionDecision::Allow
    }
}

pub(super) fn normalize_posix_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for segment in trimmed.split('/') {
        match segment {
            "" | "." => continue,
            ".." => {
                parts.pop();
            }
            seg => parts.push(seg),
        }
    }
    if parts.is_empty() {
        Some("/".to_string())
    } else {
        Some(format!("/{}", parts.join("/")))
    }
}

pub(super) fn path_matches_protected(candidate: &str, protected: &str) -> bool {
    let Some(cand) = normalize_posix_path(candidate) else {
        return false;
    };
    let Some(prot) = normalize_posix_path(protected) else {
        return false;
    };
    if prot == "/" {
        return true;
    }
    cand == prot || cand.starts_with(&format!("{prot}/"))
}

/// 检查一次写 / 删操作是否命中用户配置的受保护路径（含子路径）。
pub(crate) fn matched_protected_path(
    protected_paths: &[String],
    planned: &PlannedTool,
    base_cwd: &str,
) -> Option<String> {
    if protected_paths.is_empty() {
        return None;
    }
    let mut candidates: Vec<String> = Vec::new();
    if let Some(path) = planned.path.as_deref() {
        if path.starts_with('/') {
            candidates.push(path.to_string());
        } else if !path.trim().is_empty() {
            candidates.push(format!("{}/{}", base_cwd.trim_end_matches('/'), path));
        }
    }
    for target in super::super::tools::shell_write_targets(&planned.display, base_cwd) {
        candidates.push(target);
    }
    for raw_prot in protected_paths {
        let Some(prot) = normalize_posix_path(raw_prot) else {
            continue;
        };
        if candidates
            .iter()
            .any(|cand| path_matches_protected(cand, &prot))
        {
            return Some(prot);
        }
    }
    None
}

impl PermissionMode {
    pub fn from_wire(value: Option<&str>, auto_approve_writes: bool) -> Self {
        match value.map(str::trim) {
            Some("readonly") | Some("read_only") | Some("read-only") => Self::ReadOnly,
            Some("full") => Self::Full,
            Some("ask") => Self::Ask,
            _ if auto_approve_writes => Self::Full,
            _ => Self::Ask,
        }
    }

    pub fn is_read_only(self) -> bool {
        matches!(self, Self::ReadOnly)
    }

    pub fn is_full(self) -> bool {
        matches!(self, Self::Full)
    }

    /// 稳定的线上取值：写进操作审计，不随 `Debug` 措辞变化。
    pub fn as_wire(self) -> &'static str {
        match self {
            Self::ReadOnly => "readonly",
            Self::Ask => "ask",
            Self::Full => "full",
        }
    }
}

/// 一次运行里**允许子任务选择**的服务器。
///
/// 只由命令层从"数据库里标记 connected 且当前 SSH 真的活着"的会话生成；
/// 模型不能凭名字创建一个不存在的目标。子任务必须落在其中一条上。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentServerRef {
    pub server_id: String,
    pub server_name: String,
    pub session_id: String,
}

/// 启动参数。
#[derive(Debug, Clone)]
pub struct AgentInput {
    pub task_id: String,
    pub session_id: String,
    pub server: String,
    /// 服务器配置 id / 对话 id：变更记录按它们归属，切换对话不会串。
    pub server_id: Option<String>,
    pub workspace_id: Option<String>,
    pub cwd: String,
    pub messages: Vec<AgentTurn>,
    /// 用户为这条会话选的模型；`None` = 用默认提供方。
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub child_model: Option<String>,
    pub child_provider_id: Option<String>,
    pub retry_child: Option<Value>,
    /**
     * 界面语言（`zh-CN` / `en`）；`None` = 按中文处理。
     *
     * 只决定系统提示词用哪种语言写，不改任何权限：切英文后模型不会
     * 再拿中文的"操作范围 / 工具协议"当默认约定。
     */
    pub locale: Option<String>,
    /// 回复语言覆盖（`zh` / `en`）；`None` = 跟随界面语言。
    pub reply_language: Option<String>,
    /// 思考强度（已由界面按模型能力选好）；`None` / `auto` = 供应商默认。
    pub reasoning_effort: Option<String>,
    /// 上下文输入预算（tokens）；`None` = 按模型窗口自动。
    pub context_budget: Option<u32>,
    /**
     * 用户在提供方设置里为这个模型声明的能力。
     *
     * `spawn_agent` 从库里的配置填进来（命令层不传）—— 于是"选档 / 算预算"
     * 与"界面菜单"用的是同一份依据，不会出现菜单能选、请求里被悄悄改掉。
     */
    pub capability: Option<crate::deployment::ai::CapabilityOverride>,
    /// 续跑（同一任务换一次 run_loop）时从上一段带过来的累计用量。
    pub carry_usage: Option<TokenUsage>,
    /// 允许 sudo（只读模式下恒为 false）。
    pub allow_sudo: bool,
    /// 「完全权限」下修改范围内的写入 / 修改 / 删除**都不再确认**。
    pub auto_approve_writes: bool,
    /// 三档权限（新客户端显式传；旧客户端由上面的布尔推断）。
    pub permission_mode: PermissionMode,
    /// 修改 / 覆盖前备份。
    pub backup_before_write: bool,
    /// 删除前备份。
    pub backup_before_delete: bool,
    /// 备份保留天数；0 = 永久。
    pub backup_retention_days: u32,
    /// 本轮启用的 MCP 工具（配置在启动时解析好，执行时仍逐次复查）。
    pub mcp_tools: Vec<crate::mcp::McpBinding>,
    /// 可委派的服务器清单（只包含当前真正连着的已授权会话）。
    pub servers: Vec<AgentServerRef>,
    /// 本轮勾选的内置技能；`None` = 旧客户端，全部放行。
    pub enabled_builtins: Option<Vec<String>>,
    /// 执行时复查 MCP 服务/工具是否仍启用（测试里可以为 None）。
    pub db: Option<std::sync::Arc<crate::db::AppDb>>,
    /**
     * 本轮是否强制先提交计划（用户选择 MAX）。
     *
     * 与 `reasoning_effort` **分开**：供应商最高档可能叫 high，但用户选的是
     * MAX 仍然要走计划门控。
     */
    pub plan_required: bool,
    /// 恢复 / 续跑时带到本轮的计划（用于系统提示词与快照恢复）。
    pub carry_plan: Option<AgentPlan>,
    /// 0 或缺省不按轮数停止。子调查和自动化任务各自传入独立预算。
    pub max_rounds: Option<u32>,
    /// 单条命令超时（秒）；`None` = 默认 [`MAX_COMMAND_SECONDS`]。
    pub command_timeout_seconds: Option<u64>,
    /// 审批等待超时（秒）；`None` = 默认 [`APPROVAL_SECONDS`]，`Some(0)` = 不超时。
    pub approval_timeout_seconds: Option<u64>,
    /// 受保护路径（POSIX 绝对路径前缀）：写入/删除命中时即使完全访问也强制确认。
    pub protected_paths: Vec<String>,
    /// Internal child runs are read-only and cannot delegate recursively.
    pub(crate) child_run: bool,
    /**
     * 恢复中断任务时带进来的历史步骤。
     *
     * 只用于两步：让快照/界面继续显示"已经做过什么"，以及让新的步骤序号从
     * 它们之后开始 —— 否则重进/恢复会把旧步骤按 index 覆盖掉。
     */
    pub carry_steps: Vec<AgentStep>,
    /// 按 `messages` 下标附带的多模态片段（图片 / 视频 / 分段文本）。
    pub turn_parts: HashMap<usize, Vec<AgentContentPart>>,
}

#[derive(Debug)]
pub(crate) enum StopReason {
    /// 用户点了停止：当前命令已经跑完，不再继续。
    Cancelled(String),
    /// 失败 / 超限 / 会话断开。
    Failed(String),
}
