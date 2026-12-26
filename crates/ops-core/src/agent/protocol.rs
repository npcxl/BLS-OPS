//! Agent 的协议层：纯数据结构 + 纯函数。
//!
//! 这里不碰网络、不碰 Tauri、不碰文件系统，因此每条规则都能用固定样本单测：
//! * 模型输出 → [`RawToolCall`]（工具块解析）；
//! * 回灌给模型前**按行脱敏**（`password|token|secret|key=`）并只保留尾部；
//! * 单条命令的输出上限与总输出上限（8 MiB 标 truncated）；
//! * 轮数 / 时间上限常量。

use serde::{Deserialize, Serialize};

use super::changes::FileChangeSummary;

/// 回灌给模型的单条结果上限（保留**尾部**：报错与结论通常在最后）。
pub const MODEL_OUTPUT_LIMIT: usize = 32 * 1024;

/// 单条命令 stdout / stderr **各自**落盘与展示的上限（与 `ssh::exec` 一致）。
pub const STEP_OUTPUT_LIMIT: usize = 8 * 1024 * 1024;

/// 单条命令的时间上限（10 分钟）。
pub const MAX_COMMAND_SECONDS: u64 = 10 * 60;

/// 单个任务的总时间上限（30 分钟）。
pub const MAX_TOTAL_SECONDS: u64 = 30 * 60;

/// 默认不按轮数停止。显式传入正数时按该任务的预算执行。
pub const MAX_ROUNDS: u32 = 0;

/// 等待用户确认写/危险操作的上限。
pub const APPROVAL_SECONDS: u64 = 5 * 60;

/// 风险等级。`read` 自动执行；`write` / `danger` 必须先经用户确认。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolRisk {
    Read,
    Write,
    Danger,
}

impl ToolRisk {
    pub fn as_str(self) -> &'static str {
        match self {
            ToolRisk::Read => "read",
            ToolRisk::Write => "write",
            ToolRisk::Danger => "danger",
        }
    }

    /// 需要用户点确认的风险。
    pub fn needs_approval(self) -> bool {
        !matches!(self, ToolRisk::Read)
    }

    /// 取两者中更危险的一档。
    pub fn max(self, other: ToolRisk) -> ToolRisk {
        let rank = |risk: ToolRisk| match risk {
            ToolRisk::Read => 0,
            ToolRisk::Write => 1,
            ToolRisk::Danger => 2,
        };
        if rank(other) > rank(self) {
            other
        } else {
            self
        }
    }
}

/// 任务结论的验证等级。
///
/// **不再用"模型回了句话"当成功**：部署 / 排障的结论必须能指回服务器上
/// 真实发生过的步骤。前端据此显示「已验证 / 部分完成 / 需要补充信息」。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentOutcome {
    /// `verified` / `partial` / `needs_info`。
    pub level: String,
    /// 一句话说明为什么是这个等级。
    pub reason: String,
    /// 支撑结论的证据（命令 / 路径 + 步骤序号），最多几条。
    pub evidence: Vec<String>,
}

impl AgentOutcome {
    pub fn verified(reason: impl Into<String>, evidence: Vec<String>) -> Self {
        Self {
            level: "verified".to_string(),
            reason: reason.into(),
            evidence,
        }
    }

    pub fn partial(reason: impl Into<String>, evidence: Vec<String>) -> Self {
        Self {
            level: "partial".to_string(),
            reason: reason.into(),
            evidence,
        }
    }

    pub fn needs_info(reason: impl Into<String>, evidence: Vec<String>) -> Self {
        Self {
            level: "needs_info".to_string(),
            reason: reason.into(),
            evidence,
        }
    }
}

/* ---------------- 执行计划（MAX 强制计划） ---------------- */

fn pending_state() -> String {
    "pending".to_string()
}

/// 计划中的一步。
///
/// 标题 / 预期动作 / 验证条件由模型提出；`state` / `evidence` **只能**由真实
/// 工具事件推进，模型自己说"完成了"不会改这里（与步骤状态同一原则）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    pub id: String,
    /// Non-executable parent objective. Only leaf IDs accept tool receipts.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub phase: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_for: Option<String>,
    pub title: String,
    /// 预期动作：要看什么 / 要改什么。
    pub action: String,
    /// 验证条件：怎样算这一步完成。
    pub verify: String,
    /// `probe` / `action` / `answer`：纯聊天用 `answer`，整轮成功时自动完成。
    #[serde(default)]
    pub kind: String,
    /// `pending` / `running` / `waiting` / `done` / `failed` / `skipped`。
    #[serde(default = "pending_state")]
    pub state: String,
    /// 执行器给出的一行证据（真实输出首行），不是模型描述。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
    #[serde(default)]
    pub superseded: bool,
}

/// 本轮任务的结构化计划。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentPlan {
    /// 一句话复述任务理解。
    #[serde(default)]
    pub understanding: String,
    /// 行动摘要（计划卡副标题）。
    #[serde(default)]
    pub summary: String,
    /// 需要用户确认的前提（只展示，不额外弹确认）。
    #[serde(default)]
    pub prerequisites: Vec<String>,
    #[serde(default)]
    pub steps: Vec<PlanStep>,
    /// 第几版计划：修订一次 +1（前端据此保持卡片位置、不重放动画）。
    #[serde(default)]
    pub revision: u32,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

impl AgentPlan {
    pub fn step(&self, id: &str) -> Option<&PlanStep> {
        self.steps
            .iter()
            .find(|step| step.id == id && !step.superseded)
    }

    /// 一次**真实**工具结果该把某一步推进到哪。
    ///
    /// 规则只认执行器拿到的事实，不认模型自己的说法：
    /// * 失败 → `failed`（成功过不算数，下一步重试才会重新推进）；
    /// * `probe` / 未分类步骤：成功即 `done`；
    /// * `action`（写入）步骤：
    ///   - **只读命令成功不能完成它** —— 那是探测 / 验证，不是写入。只有当这
    ///     一步已经有写入成功（`verifying`）时，只读命令才是"按 verify 条件
    ///     核对"的证据，此时才算 `done`；
    ///   - 写入成功 → `verifying`：等该步骤要求的验证，绝不直接算完成；
    ///   - `verify` 为空（旧计划）才允许写入成功即完成。
    pub fn next_step_state(
        &self,
        id: &str,
        succeeded: bool,
        read_only: bool,
    ) -> Option<&'static str> {
        let step = self.step(id)?;
        if !succeeded {
            return Some("failed");
        }
        if step.kind != "action" {
            return Some("done");
        }
        if read_only {
            return Some(if matches!(step.state.as_str(), "verifying" | "done") {
                "done"
            } else {
                // 探测成功 ≠ 写入完成；保持原状（不新建步骤、不伪造进度）。
                "pending"
            });
        }
        Some(if step.verify.trim().is_empty() {
            "done"
        } else {
            "verifying"
        })
    }

    /// 带状态的一行摘要：拼进系统提示词，让模型看到真实进度。
    pub fn brief(&self) -> String {
        let steps = self
            .steps
            .iter()
            .filter(|step| !step.superseded)
            .map(|step| {
                let parent = if step.phase.is_empty() {
                    String::new()
                } else {
                    format!("{} / ", step.phase)
                };
                format!("- {} [{}] {parent}{}", step.id, step.state, step.title)
            })
            .collect::<Vec<_>>()
            .join("\n");
        let summary = if self.summary.trim().is_empty() {
            self.understanding.trim().to_string()
        } else {
            self.summary.trim().to_string()
        };
        format!("rev {} · {}\n{}", self.revision, summary, steps)
    }
}

/// 模型通过 `submit_plan` 提交的草稿。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanDraft {
    #[serde(default)]
    pub understanding: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub prerequisites: Vec<String>,
    pub steps: Vec<PlanStepDraft>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStepDraft {
    pub id: String,
    #[serde(default)]
    pub phase: String,
    #[serde(default, alias = "fallback_for")]
    pub fallback_for: Option<String>,
    pub title: String,
    pub action: String,
    pub verify: String,
    #[serde(default)]
    pub kind: String,
}

/// 计划步骤上限：够覆盖排查 + 部署，又不至于把卡片变成一堵墙。
pub const MAX_PLAN_STEPS: usize = 12;

fn clip_chars(value: &str, limit: usize) -> String {
    let value = value.trim();
    if value.chars().count() <= limit {
        return value.to_string();
    }
    let mut out = String::new();
    for (index, ch) in value.chars().enumerate() {
        if index >= limit {
            break;
        }
        out.push(ch);
    }
    out.push('…');
    out
}

/// 稳定且可引用的步骤 id：不允许空白与控制字符，避免和工具参数对不上。
fn valid_plan_id(id: &str) -> bool {
    let id = id.trim();
    !id.is_empty()
        && id.chars().count() <= 40
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | ':'))
}

/// 草稿 → 计划（合并上一版）。
///
/// * 同 id 的步骤保留已完成 / 失败 / 进行中的状态与证据（**已有完成记录保留**）；
/// * 上一版里已经完成、这一版没再提的步骤追加在末尾，不会被修订"抹掉"；
/// * 其余字段按这一版覆盖，`revision` +1。
pub fn merge_plan(
    current: Option<&AgentPlan>,
    draft: PlanDraft,
    now: i64,
) -> Result<AgentPlan, String> {
    if draft.steps.is_empty() {
        return Err("计划至少需要一步".to_string());
    }
    if draft.steps.len() > MAX_PLAN_STEPS {
        return Err(format!("计划最多 {MAX_PLAN_STEPS} 步"));
    }
    let mut seen: Vec<String> = Vec::new();
    let mut steps: Vec<PlanStep> = Vec::new();
    let mut replaced = Vec::new();
    for item in &draft.steps {
        let id = item.id.trim().to_string();
        if !valid_plan_id(&id) {
            return Err(format!(
                "步骤 id「{id}」不合法：只能是字母 / 数字 / - _ . :，且不超过 40 个字符"
            ));
        }
        if seen.iter().any(|known| known == &id) {
            return Err(format!("步骤 id「{id}」重复了"));
        }
        seen.push(id.clone());
        let title = clip_chars(&item.title, 120);
        let action = clip_chars(&item.action, 300);
        let verify = clip_chars(&item.verify, 300);
        if title.is_empty() || action.is_empty() || verify.is_empty() {
            return Err(format!("步骤「{id}」必须同时有 title / action / verify"));
        }
        let previous = current.and_then(|plan| plan.step(&id));
        if current.is_some_and(|plan| {
            plan.steps
                .iter()
                .any(|s| s.fallback_for.as_ref() == Some(&id))
        }) {
            return Err(format!("步骤 {id} 已被替代，请使用当前计划中的 id"));
        }
        let mut phase = clip_chars(&item.phase, 80);
        let mut fallback_for = None;
        if let Some(old) = previous {
            if !old.phase.is_empty() {
                phase = old.phase.clone();
            }
            fallback_for = old.fallback_for.clone();
        }
        if let Some(source) = item
            .fallback_for
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if previous.is_some() {
                if fallback_for.as_deref() != Some(source) {
                    return Err("替代方案需要新的步骤 id".into());
                }
            } else {
                let old = current
                    .and_then(|plan| plan.step(source))
                    .filter(|old| old.state == "failed")
                    .ok_or_else(|| {
                        format!("fallbackFor 必须指向本计划中实际失败的步骤：{source}")
                    })?;
                if current.is_some_and(|plan| plan.steps.iter().any(|s| s.id == id))
                    || replaced.contains(&old.id)
                {
                    return Err("请为失败步骤提供一个新的替代方案，使用唯一 id".into());
                }
                if old.kind == "action" && item.kind.trim() != "action" {
                    return Err("替代写入仍须执行并验证写入，不能用查询代替".into());
                }
                phase = if old.phase.is_empty() {
                    old.title.clone()
                } else {
                    old.phase.clone()
                };
                fallback_for = Some(old.id.clone());
                replaced.push(old.id.clone());
            }
        }
        let kind = match item.kind.trim().to_ascii_lowercase().as_str() {
            "probe" | "action" | "answer" => item.kind.trim().to_ascii_lowercase(),
            _ => previous.map(|step| step.kind.clone()).unwrap_or_default(),
        };
        let unchanged = previous
            .filter(|step| step.action == action && step.verify == verify && step.kind == kind);
        steps.push(PlanStep {
            id,
            phase,
            fallback_for,
            title,
            action,
            verify,
            kind,
            state: unchanged
                .map(|step| step.state.clone())
                .filter(|state| !state.trim().is_empty())
                .unwrap_or_else(pending_state),
            evidence: unchanged.and_then(|step| step.evidence.clone()),
            superseded: false,
        });
    }
    // 修订时不再重提、但已经跑完的步骤：保留记录，不假装它没发生过。
    if let Some(plan) = current {
        if !replaced.is_empty() {
            // A recovery is local to its goal. Preserve sibling order, progress
            // and evidence even if the model sent only the replacement.
            let mut next = Vec::new();
            for old in plan.steps.iter().filter(|s| !s.superseded) {
                if replaced.contains(&old.id) {
                    steps.retain(|s| s.id != old.id);
                    let index = steps
                        .iter()
                        .position(|s| s.fallback_for.as_ref() == Some(&old.id))
                        .ok_or("替代步骤不能相互引用")?;
                    next.push(steps.remove(index));
                    seen.retain(|id| id != &old.id);
                } else if let Some(index) = steps.iter().position(|s| s.id == old.id) {
                    next.push(steps.remove(index));
                } else {
                    seen.push(old.id.clone());
                    next.push(old.clone());
                }
            }
            next.append(&mut steps);
            if next.len() > MAX_PLAN_STEPS {
                return Err(format!("计划最多 {MAX_PLAN_STEPS} 步"));
            }
            steps = next;
        }
        for step in &plan.steps {
            if seen.iter().any(|id| id == &step.id) {
                continue;
            }
            if matches!(step.state.as_str(), "done" | "failed") {
                let mut historical = step.clone();
                historical.superseded = true;
                steps.push(historical);
            }
        }
    }
    let prerequisites = draft
        .prerequisites
        .iter()
        .map(|item| clip_chars(item, 200))
        .filter(|item| !item.is_empty())
        .take(8)
        .collect::<Vec<_>>();
    let prior = current.filter(|_| !replaced.is_empty());
    let keep = |s: &str, old: Option<&str>| {
        if s.trim().is_empty() {
            old.unwrap_or_default().to_string()
        } else {
            clip_chars(s, 500)
        }
    };
    Ok(AgentPlan {
        understanding: keep(
            &draft.understanding,
            prior.map(|p| p.understanding.as_str()),
        ),
        summary: keep(&draft.summary, prior.map(|p| p.summary.as_str())),
        prerequisites: if prerequisites.is_empty() {
            prior.map(|p| p.prerequisites.clone()).unwrap_or_default()
        } else {
            prerequisites
        },
        steps,
        revision: current.map(|plan| plan.revision).unwrap_or(0) + 1,
        created_at: current
            .map(|plan| plan.created_at)
            .filter(|at| *at > 0)
            .unwrap_or(now),
        updated_at: now,
    })
}

/// 一条已解析、已定级的工具调用。
#[derive(Debug, Clone)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: serde_json::Value,
    pub risk: ToolRisk,
}

/// 执行结果（会进事件、快照与回灌文本）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResult {
    pub id: String,
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    /// 命令结束后**服务器上真实的**工作目录（尾部 `pwd` 的回读值）。
    pub cwd: String,
    pub truncated: bool,
    /// `write_file` 覆盖已有文件时落下的备份绝对路径。
    pub backup_path: Option<String>,
}

/// 一条步骤的类别。
///
/// 用户需要知道的是"服务器上发生了什么"：
/// * `internal` —— 平台把命令退回模型改写 / 参数不合法：**没有执行**，
///   也不是服务器失败。前端默认收纳成一条内部调整，不刷红色失败卡。
/// * `executed` —— 工具真的跑过；成功还是失败看 `state` 与退出码。
/// * `denied` —— 权限、审批或安全边界拦下，或用户拒绝。
///
/// 旧记录没有这个字段（`None`）：前端按"真实执行"保守展示，绝不隐藏。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepCategory {
    Internal,
    Executed,
    Denied,
}

impl StepCategory {
    /// 从持久化的历史记录还原类别（`plan_json` 里的字符串）。
    ///
    /// 认不出就返回 `None`：旧记录没有类别时必须按"真实执行"保守展示，
    /// 不能靠猜把一次真实失败隐藏成内部纠错。
    pub fn from_code(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "internal" => Some(StepCategory::Internal),
            "executed" => Some(StepCategory::Executed),
            "denied" => Some(StepCategory::Denied),
            _ => None,
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// 一条工具步骤的快照（前端据此渲染任务卡）。
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgentStep {
    pub index: u32,
    pub call_id: String,
    pub tool: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_id: Option<String>,
    /// 读/写/列目录涉及的文件路径（前端用来生成标题）。
    pub path: Option<String>,
    pub risk: String,
    /// `running` / `success` / `failed` / `waiting` / `skipped`。
    pub state: String,
    /// 用户可读的命令（模型给的那一条，没有 `cd` 包装与内部标记）。
    pub command: String,
    /// 实际执行脚本：只在确认卡的"调试"里展示，首屏不出现。
    pub script: Option<String>,
    /// 一句话操作摘要（例如「更新 Nginx 配置」）。
    pub summary: Option<String>,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub cwd: String,
    pub truncated: bool,
    pub backup_path: Option<String>,
    pub rollback: Option<String>,
    /// 危险操作的影响说明（确认框里展示）。
    pub impact: Option<String>,
    /// 这条步骤对应的**文件变更记录**（只有 `write_file` 会带）。
    ///
    /// 只是一个标识：正文 Diff 按需从变更注册表取，不塞进步骤事件。
    pub change_id: Option<String>,
    pub elapsed_ms: u64,
    /// Child-agent usage by source, separate from the parent's context window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_usage: Option<super::state::TokenUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_run: Option<super::child_activity::ChildRun>,
    /// 子任务绑定的服务器（展示名 / 配置 id / 当时的 SSH 会话）；主 Agent 自己的步骤为空。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// 子任务在**父任务里的稳定 id**（模型给的 `id`，不是随机 call id）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_id: Option<String>,
    /// 子任务目标原文：恢复时只有 id + goal + server 都一致才允许复用结果。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_goal: Option<String>,
    /// 依赖的子任务 id（恢复时保留依赖关系，便于展示与判定）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub child_depends_on: Vec<String>,
    /// 结果来自中断前、服务器状态可能已经变化：界面显示「需重新核实」。
    #[serde(default, skip_serializing_if = "is_false")]
    pub stale: bool,
    /// 这一步属于计划的哪一步（MAX 强制计划；普通模式为空）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_step_id: Option<String>,
    /// 操作组 id：同一个目的连续执行的命令共用，前端据此只显示一次说明。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    /// 这一步的类别（见 [`StepCategory`]）；旧记录没有时前端保守展示。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<StepCategory>,
    /// 没有执行的结构化原因（只有 `internal` / `denied` 带）。
    ///
    /// 代码而不是句子：界面按当前语言写一句可行动的话（例如
    /// `read_only` → 「当前是只读模式，写操作未执行」），完整原因仍留在
    /// `stderr` 里供展开诊断。旧记录没有时只说「未执行」，不猜原因。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
}

/// 推给前端的事件。
///
/// 一次工具执行对应三个事件（名字与协议文档一致）：
/// `tool_started`（含风险与影响）→ `tool_output`（增量 stdout/stderr）→
/// `tool_finished`（完整结果 + 退出码 + cwd + 备份路径）。
///
/// 事件名固定为 `agent-event`；`taskId` 让前端把增量落到**同一张任务卡**上
/// （切服务器 / 收起面板后仍然对得上）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEvent {
    pub task_id: String,
    /// `tool_started` / `tool_output` / `tool_finished` / `approval_required` /
    /// `finished` / `failed` / `cancelled`。
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_index: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risk: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stdout: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stderr: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rollback: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub impact: Option<String>,
    /// 文件变更记录的标识（审批卡与执行结果据此打开 Diff）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_id: Option<String>,
    /// 变更摘要（`file_change` 事件带；正文不在这里）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<FileChangeSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// 当前任务已计算的上下文与累计用量。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<super::state::ContextUsage>,
    /// 终态时的验证结论（只有 `finished` 且执行过步骤时带）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<AgentOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub child_usage: Option<super::state::TokenUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_run: Option<super::child_activity::ChildRun>,
    /// 子任务所属服务器（主 Agent 步骤为空）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub child_id: Option<String>,
    /// 结果来自中断前、需要重新核实。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale: Option<bool>,
    /// 等待确认的截止时刻（毫秒时间戳）。只有 `approval_required` 带：
    /// 界面据此显示倒计时，重进后也不会从 5 分钟重新起算。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deadline: Option<i64>,
    /// 完整计划（`plan_updated` 带）：前端据此更新计划卡与步骤状态。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<AgentPlan>,
    /// 这条命令属于计划里的哪一步（与 `AgentStep.plan_step_id` 同值）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_step_id: Option<String>,
    /// 操作组 id：说明与工具事件共享它，前端按它去重。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    /// 步骤类别（见 [`StepCategory`]）：实时事件与快照用同一套分类。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<StepCategory>,
    /// 没有执行的结构化原因（与 `AgentStep.blocked` 同值）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
    /// 执行前说明（只有操作组的第一条 `tool_started` 带）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// `question_required` / `question_answered`：AI 向用户提出的结构化问题。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<PendingQuestion>,
    /// `question_answered`：用户提交的选项 ID 与自定义文字。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<QuestionAnswer>,
    /// `service_list`：经后端核验的结构化服务列表（`service-list.v1`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_list: Option<super::services::ServiceListPayload>,
    /// 后端确认的当前运行阶段：`model_requesting` / `queued` / `executing` / `waiting`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_phase: Option<String>,
}

impl AgentEvent {
    pub fn new(task_id: &str, kind: &str) -> Self {
        Self {
            task_id: task_id.to_string(),
            kind: kind.to_string(),
            phase: None,
            step_index: None,
            call_id: None,
            tool: None,
            skill_id: None,
            path: None,
            risk: None,
            state: None,
            command: None,
            script: None,
            summary: None,
            stdout: None,
            stderr: None,
            exit_code: None,
            cwd: None,
            truncated: None,
            backup_path: None,
            rollback: None,
            impact: None,
            change_id: None,
            change: None,
            content: None,
            model: None,
            context: None,
            outcome: None,
            message: None,
            elapsed_ms: None,
            child_usage: None,
            child_run: None,
            server: None,
            server_id: None,
            session_id: None,
            child_id: None,
            stale: None,
            deadline: None,
            plan: None,
            plan_step_id: None,
            group_id: None,
            category: None,
            blocked: None,
            note: None,
            question: None,
            answer: None,
            service_list: None,
            runtime_phase: None,
        }
    }

    /// 模型正文增量：边生成边推给界面，落在同一条回复气泡上。
    pub fn text_delta(task_id: &str, delta: &str) -> Self {
        Self {
            content: Some(delta.to_string()),
            ..Self::new(task_id, "text_delta")
        }
    }

    pub fn from_step(task_id: &str, kind: &str, step: &AgentStep) -> Self {
        let runtime_phase = match kind {
            "tool_started" => Some("executing".to_string()),
            "approval_required" => Some("waiting".to_string()),
            _ => None,
        };
        Self {
            step_index: Some(step.index),
            call_id: Some(step.call_id.clone()),
            tool: Some(step.tool.clone()),
            skill_id: step.skill_id.clone(),
            path: step.path.clone(),
            risk: Some(step.risk.clone()),
            state: Some(step.state.clone()),
            command: Some(step.command.clone()),
            runtime_phase,
            script: step.script.clone(),
            summary: step.summary.clone(),
            // 终态事件带上**完整**输出：增量分块只是"边收边长"的观感，真正的
            // 权威值在这里（输出很短时也不会有分块事件）。
            stdout: if step.stdout.is_empty() {
                None
            } else {
                Some(step.stdout.clone())
            },
            stderr: if step.stderr.is_empty() {
                None
            } else {
                Some(step.stderr.clone())
            },
            exit_code: step.exit_code,
            cwd: Some(step.cwd.clone()),
            truncated: Some(step.truncated),
            backup_path: step.backup_path.clone(),
            rollback: step.rollback.clone(),
            impact: step.impact.clone(),
            change_id: step.change_id.clone(),
            elapsed_ms: Some(step.elapsed_ms),
            child_usage: step.child_usage.clone(),
            child_run: step.child_run.clone(),
            server: step.server.clone(),
            server_id: step.server_id.clone(),
            session_id: step.session_id.clone(),
            child_id: step.child_id.clone(),
            stale: step.stale.then_some(true),
            plan_step_id: step.plan_step_id.clone(),
            group_id: step.group_id.clone(),
            // 分类跟着步骤走：实时事件、快照与历史恢复看到的是同一个值。
            category: step.category,
            blocked: step.blocked.clone(),
            ..Self::new(task_id, kind)
        }
    }
}

include!("protocol/questions.rs");

include!("protocol/text.rs");
mod guidance;
pub use guidance::{plan_guidance, preamble_guidance};
/// 当前计划状态（拼进系统提示词，让模型看到真实进度而不是自己记的）。
pub fn plan_status_block(plan: &AgentPlan, lang: Lang) -> String {
    match lang {
        Lang::Zh => format!(
            "\n【当前计划】\n{}\n只能推进计划里的步骤；前提变化时先用 submit_plan 更新计划，再执行新增步骤。\n",
            plan.brief()
        ),
        Lang::En => format!(
            "\n[Current plan]\n{}\nOnly advance steps in this plan; when a premise changes, update it with submit_plan before executing new steps.\n",
            plan.brief()
        ),
    }
}

/// 执行前说明的兜底文案：模型直接调用工具、正文为空时由执行器生成。
///
/// 内容来自**已校验**的工具目标与用途（`summary` / 路径 / 命令首行），
/// 不需要为了补一句话再调用一次模型。
pub fn preamble_text(
    lang: Lang,
    summary: Option<&str>,
    tool: &str,
    path: Option<&str>,
    command: &str,
) -> String {
    let summary = summary.map(str::trim).filter(|text| !text.is_empty());
    /*
     * 只说明"现在在做什么"，**不追加**"确认结果后再继续"这类固定尾巴：
     * 每个操作组都补一遍同样的收尾句，读起来像模板广播，也没有新信息。
     * 英文界面：操作摘要由 `describe_operation` 以中文生成，不能直接拼进
     * 英文句子；改用路径 / 命令本身（本来就与语言无关）。
     */
    if let (Lang::Zh, Some(summary)) = (lang, summary) {
        return format!("先{summary}");
    }
    let path = path.unwrap_or("");
    match (lang, tool) {
        (Lang::Zh, "read_file") => format!("先读取 {path}"),
        (Lang::Zh, "list_dir") => format!("先查看目录 {path}"),
        (Lang::Zh, "write_file") => format!("先写入 {path}（写前会自动备份）"),
        (Lang::Zh, _) => {
            let line = command
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or("");
            let line = clip_chars(line, 90);
            if line.is_empty() {
                "先执行这一步".to_string()
            } else {
                format!("先执行 {line}")
            }
        }
        (Lang::En, "read_file") => format!("Reading {path} first"),
        (Lang::En, "list_dir") => format!("Inspecting {path} first"),
        (Lang::En, "write_file") => {
            format!("Writing {path} first (a backup is created before the write)")
        }
        (Lang::En, _) => {
            let line = command
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or("");
            let line = clip_chars(line, 90);
            if line.is_empty() {
                "Running this step first".to_string()
            } else {
                format!("Running {line} first")
            }
        }
    }
}
