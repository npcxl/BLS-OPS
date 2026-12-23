//! 运行中的 Agent 任务注册表。
//!
//! 它解决两件事：
//! 1. **跨 WebView 生命周期**：循环跑在 Rust 侧，前端收起 / 重进 / 刷新都不会
//!    中断；重进时用 [`AgentRegistry::snapshot`] 把卡片恢复到当前进度。
//! 2. **审批握手**：写 / 危险操作挂起在这里等 `agent_approve`，命令本身还没
//!    发出去 —— 用户不点，服务器就不会变。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use super::protocol::{
    AgentOutcome, AgentPlan, AgentStep, PendingApproval, PendingQuestion, QuestionAnswer,
    MAX_TOTAL_SECONDS,
};
use super::runner::PruneReport;
use crate::deployment::ai::model::AiCancel;

/// 已结束的任务快照保留这么久，供前端重进时恢复（之后连同内存一起释放）。
const RETAIN: Duration = Duration::from_secs(10 * 60);

/// 非终态快照超过这么久没有任何进展 → 判定"执行循环已经不在"。
///
/// 比任务总上限（[`MAX_TOTAL_SECONDS`]，30 分钟）再多两分钟：正常循环最迟在
/// 总上限处结束并写终态，之后还停在 `running / waiting` 只能是异常退出
/// （panic、future 被丢弃、WebView 重载打断收尾）留下的僵尸句柄。
const STALE_AFTER_MS: i64 = (MAX_TOTAL_SECONDS as i64 + 120) * 1000;

/// 本任务累计用量：**每次模型请求相加**（同一段历史会在多次请求里重复计入）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    /// 已经发生的模型请求次数。
    pub requests: usize,
    /// 每次请求实际带入的输入 token 之和。
    pub input_tokens: usize,
    /// 每次请求返回的正文 + 工具参数 token 之和。
    pub output_tokens: usize,
    /// Group per request model and source. Older snapshots only contain estimates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by_model: Vec<ModelUsage>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUsage {
    pub model: String,
    pub estimated: bool,
    pub requests: usize,
    pub input_tokens: usize,
    pub output_tokens: usize,
}

impl TokenUsage {
    pub(super) fn record(&mut self, model: &str, input: usize, output: usize, estimated: bool) {
        if self.requests > 0 && self.by_model.is_empty() {
            self.by_model.push(ModelUsage {
                model: String::new(),
                estimated: true,
                requests: self.requests,
                input_tokens: self.input_tokens,
                output_tokens: self.output_tokens,
            });
        }
        let row = match self
            .by_model
            .iter_mut()
            .find(|r| r.model == model && r.estimated == estimated)
        {
            Some(row) => row,
            None => {
                self.by_model.push(ModelUsage {
                    model: model.to_owned(),
                    estimated,
                    ..Default::default()
                });
                self.by_model.last_mut().unwrap()
            }
        };
        row.requests = row.requests.saturating_add(1);
        row.input_tokens = row.input_tokens.saturating_add(input);
        row.output_tokens = row.output_tokens.saturating_add(output);
        self.requests = self.requests.saturating_add(1);
        self.input_tokens = self.input_tokens.saturating_add(input);
        self.output_tokens = self.output_tokens.saturating_add(output);
    }
}

/// 最近一次请求的构成（按角色归类）。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextBreakdown {
    /// 系统提示（协议 / 强度 / 范围 / 环境）。
    pub system: usize,
    /// 用户与助手的对话历史。
    pub history: usize,
    /// 工具调用与结果。
    pub tools: usize,
}

/// 当前运行的自动压缩记录。只把计数发给界面，摘要本身留在任务内。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactionStats {
    pub trigger: usize,
    pub count: usize,
    pub last_before: usize,
    pub last_after: usize,
}

/// 最近一轮的上下文用量（裁剪后**真正发给模型**的估算 token）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextUsage {
    /// 本次请求的输入预算（tokens）。
    pub budget: usize,
    /// 裁剪后实际占用（保守估算，见 `estimate_text_tokens`）。
    pub used: usize,
    /// 这一轮用了哪几级降级、各处理了多少。
    pub report: PruneReport,
    pub compaction: CompactionStats,
    /// 本任务累计（跨多次请求相加）。
    pub cumulative: TokenUsage,
    /// 最近一次请求的构成。
    pub breakdown: ContextBreakdown,
    /// 用户目标：最后一条真人用户消息的首行（截断）。
    pub goal: String,
    /// 本任务累计执行的工具调用数。
    pub tool_calls: usize,
}

/// 前端重进 / 轮询时看到的状态。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSnapshot {
    pub task_id: String,
    /// `running` / `waiting` / `success` / `failed` / `cancelled`。
    pub status: String,
    pub model: String,
    /// 终态时的模型正文（成功时有值）。
    pub content: String,
    pub error: Option<String>,
    /// 任务当前目录（每条命令执行后回读）。
    pub cwd: String,
    pub server: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    pub session_id: String,
    pub steps: Vec<AgentStep>,
    /// 正在等确认的那条操作（没有就是 `None`）。
    pub pending_approval: Option<PendingApproval>,
    /// 正在等用户回答的问题（没有就是 `None`）。
    pub pending_question: Option<PendingQuestion>,
    /// 最近一轮的上下文用量；还没请求过模型时为 `None`。
    pub context: Option<ContextUsage>,
    /// 验证结论：`verified` / `partial` / `needs_info`；没执行过步骤时为 `None`。
    pub outcome: Option<AgentOutcome>,
    /// 本轮的结构化计划（MAX 强制计划）；普通模式为 `None`。
    pub plan: Option<AgentPlan>,
    /// 本轮是否要求先提交计划（由用户选择的 MAX 决定，与供应商实际档位无关）。
    pub plan_required: bool,
    /// 实际发给供应商的思考强度（`max` 已按模型能力收敛，例如 high）。
    pub effort: Option<String>,
    /// 本轮已核验并展示的结构化服务列表（重进 / 恢复时回放）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub service_lists: Vec<super::services::ServiceListPayload>,
    /// 后端确认的当前运行阶段：`model_requesting` / `queued` / `executing` / `waiting`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_phase: Option<String>,
    pub updated_at: i64,
}

impl AgentSnapshot {
    pub fn new(task_id: &str, server: &str, session_id: &str, cwd: &str, model: &str) -> Self {
        Self {
            task_id: task_id.to_string(),
            status: "running".to_string(),
            model: model.to_string(),
            content: String::new(),
            error: None,
            cwd: cwd.to_string(),
            server: server.to_string(),
            server_id: None,
            session_id: session_id.to_string(),
            steps: Vec::new(),
            pending_approval: None,
            pending_question: None,
            context: None,
            outcome: None,
            plan: None,
            plan_required: false,
            effort: None,
            service_lists: Vec::new(),
            runtime_phase: None,
            updated_at: crate::db::AppDb::now(),
        }
    }

    pub fn terminal(&self) -> bool {
        matches!(self.status.as_str(), "success" | "failed" | "cancelled")
    }
}

/// 单个任务的运行句柄。
pub struct AgentHandle {
    children: Mutex<HashMap<String, std::sync::Weak<AgentHandle>>>,
    snapshot: Mutex<AgentSnapshot>,
    cancel: AiCancel,
    /// callId → 等待审批的回复通道。
    approvals: Mutex<HashMap<String, oneshot::Sender<bool>>>,
    /// questionId → 等待用户回答的通道。
    answers: Mutex<HashMap<String, oneshot::Sender<QuestionAnswer>>>,
    /**
     * 运行中用户补充的指令（「更新当前任务」）。
     *
     * 循环在 Rust 侧，前端不能直接改 `conversation`；这里只排队，由 `run_loop`
     * 在**下一步开始前**取走并作为一条 user 消息交给模型。取走即清空，
     * 同一条指令不会重复生效。
     */
    steers: Mutex<Vec<String>>,
    finished_at: Mutex<Option<Instant>>,
}

impl AgentHandle {
    pub(crate) fn new(snapshot: AgentSnapshot, cancel: AiCancel) -> Self {
        Self {
            children: Mutex::new(HashMap::new()),
            snapshot: Mutex::new(snapshot),
            cancel,
            approvals: Mutex::new(HashMap::new()),
            answers: Mutex::new(HashMap::new()),
            steers: Mutex::new(Vec::new()),
            finished_at: Mutex::new(None),
        }
    }

    pub(crate) fn register_child(&self, id: &str, child: &Arc<Self>) {
        let mut children = self.children.lock().unwrap_or_else(|e| e.into_inner());
        children.retain(|_, h| h.strong_count() > 0);
        children.insert(id.to_owned(), Arc::downgrade(child));
    }

    pub fn control_child(&self, id: &str, action: &str, text: &str) -> bool {
        if self.is_cancelled() || self.snapshot().terminal() {
            return false;
        }
        let Ok(children) = self.children.lock() else {
            return false;
        };
        let Some(child) = children.get(id).and_then(std::sync::Weak::upgrade) else {
            return false;
        };
        if child.is_cancelled() {
            return false;
        }
        let text = text.trim();
        match action {
            "stop" => {
                child.cancel().cancel();
                true
            }
            "steer" if !text.is_empty() && text.chars().count() <= 4000 => child.push_steer(text),
            _ => false,
        }
    }

    pub fn snapshot(&self) -> AgentSnapshot {
        self.snapshot
            .lock()
            .map(|snapshot| snapshot.clone())
            .unwrap_or_else(|poison| poison.into_inner().clone())
    }

    /// 压缩上下文时保留实时计划，不复制每一步的完整输出。
    pub(crate) fn current_plan(&self) -> Option<AgentPlan> {
        self.snapshot
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .plan
            .clone()
    }

    pub fn update<F: FnOnce(&mut AgentSnapshot)>(&self, change: F) {
        if let Ok(mut snapshot) = self.snapshot.lock() {
            change(&mut snapshot);
            snapshot.updated_at = crate::db::AppDb::now();
        }
    }

    /// 追加一步（新步骤开始时调用）。
    pub fn push_step(&self, step: AgentStep) {
        self.update(|snapshot| snapshot.steps.push(step));
    }

    /// 就地更新某一步。
    pub fn patch_step<F: FnOnce(&mut AgentStep)>(&self, index: u32, change: F) {
        self.update(|snapshot| {
            if let Some(step) = snapshot.steps.iter_mut().find(|step| step.index == index) {
                change(step);
            }
        });
    }

    pub fn step(&self, index: u32) -> Option<AgentStep> {
        self.snapshot()
            .steps
            .iter()
            .find(|step| step.index == index)
            .cloned()
    }

    pub fn set_cwd(&self, cwd: &str) {
        self.update(|snapshot| snapshot.cwd = cwd.to_string());
    }

    pub fn session_id(&self) -> String {
        self.snapshot().session_id
    }

    pub fn rebind_session(&self, session_id: String) {
        self.update(|snapshot| snapshot.session_id = session_id);
    }

    pub fn cancel(&self) -> &AiCancel {
        &self.cancel
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// 登记一次审批等待；返回的接收端被 drop 时按"拒绝"处理。
    pub fn wait_approval(&self, call_id: &str) -> oneshot::Receiver<bool> {
        let (sender, receiver) = oneshot::channel();
        if let Ok(mut approvals) = self.approvals.lock() {
            approvals.insert(call_id.to_string(), sender);
        }
        receiver
    }

    pub fn resolve_approval(&self, call_id: &str, allow: bool) -> bool {
        let sender = self
            .approvals
            .lock()
            .ok()
            .and_then(|mut approvals| approvals.remove(call_id));
        match sender {
            Some(sender) => sender.send(allow).is_ok(),
            None => false,
        }
    }

    pub fn forget_approval(&self, call_id: &str) {
        if let Ok(mut approvals) = self.approvals.lock() {
            approvals.remove(call_id);
        }
    }

    /// 登记一次“等待用户回答”；返回的接收端被 drop 时按超时处理。
    pub fn wait_answer(&self, question_id: &str) -> oneshot::Receiver<QuestionAnswer> {
        let (sender, receiver) = oneshot::channel();
        if let Ok(mut answers) = self.answers.lock() {
            answers.insert(question_id.to_string(), sender);
        }
        receiver
    }

    /// 提交回答。只认第一次：问题已回答 / 已超时后返回 false。
    pub fn resolve_answer(&self, question_id: &str, answer: QuestionAnswer) -> bool {
        let sender = self
            .answers
            .lock()
            .ok()
            .and_then(|mut answers| answers.remove(question_id));
        match sender {
            Some(sender) => sender.send(answer).is_ok(),
            None => false,
        }
    }

    pub fn forget_answer(&self, question_id: &str) {
        if let Ok(mut answers) = self.answers.lock() {
            answers.remove(question_id);
        }
    }

    /// 当前挂起的问题（带完整选项，命令层据此校验回答）。
    pub fn pending_question(&self) -> Option<PendingQuestion> {
        self.snapshot().pending_question
    }

    /// A steer cannot answer a question or supersede an open approval.
    /// The runner registers its receiver before publishing a decision card.
    pub fn push_steer(&self, text: &str) -> bool {
        let text = text.trim();
        if text.is_empty() {
            return false;
        }
        /*
         * 先锁补充队列、再看结束标记；`mark_finished` 按**同样顺序**加锁。
         * 这样不会出现"检查时还在跑、入队时已经结束"的窗口：要么被收下并由
         * 循环消费，要么明确拒绝（前端提示重发），不会静默丢在队列里。
         */
        let Ok(mut queue) = self.steers.lock() else {
            return false;
        };
        let finished = self
            .finished_at
            .lock()
            .map(|slot| slot.is_some())
            .unwrap_or(true);
        if finished
            || self.is_cancelled()
            || self
                .approvals
                .lock()
                .map_or(true, |pending| !pending.is_empty())
            || self
                .answers
                .lock()
                .map_or(true, |pending| !pending.is_empty())
        {
            return false;
        }
        queue.push(text.to_string());
        true
    }

    /// 取走全部待生效指令（取走即清空）。
    pub fn take_steers(&self) -> Vec<String> {
        self.steers
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default()
    }

    /// 是否有待生效指令（执行器在每条命令前用它决定"还要不要继续按旧计划跑"）。
    pub fn has_steers(&self) -> bool {
        self.steers
            .lock()
            .map(|queue| !queue.is_empty())
            .unwrap_or(false)
    }

    /// 有等待中的审批时返回它的 callId（快照里 `waiting` 状态用得上）。
    pub fn pending_approval(&self) -> Option<String> {
        self.approvals
            .lock()
            .ok()
            .and_then(|approvals| approvals.keys().next().cloned())
    }

    pub fn mark_finished(&self) {
        // 与 `push_steer` 同一把锁：先封住补充队列，再记结束时间。
        let _queue = self.steers.lock();
        if let Ok(mut slot) = self.finished_at.lock() {
            *slot = Some(Instant::now());
        }
    }

    /**
     * 非终态但已经超过总时长上限没有任何进展：收敛成 `failed`。
     *
     * 这种句柄**不可能**再推进（循环已经不在），但前端重进时看到 `running`
     * 会显示一个停不掉的「执行中」。这里按"失联"收尾，让界面能正常结束。
     * 返回是否真的收敛过。
     */
    pub fn reap_if_stale(&self) -> bool {
        let now = crate::db::AppDb::now();
        let mut reaped = false;
        if let Ok(mut snapshot) = self.snapshot.lock() {
            if !snapshot.terminal() && now.saturating_sub(snapshot.updated_at) > STALE_AFTER_MS {
                snapshot.status = "failed".to_string();
                snapshot.error = Some(
                    "任务失联：超过任务总时长上限没有进展，已停止跟踪。\
                     服务器上已经发出的命令可能仍在执行，请先核对再重试。"
                        .to_string(),
                );
                snapshot.pending_approval = None;
                snapshot.pending_question = None;
                snapshot.updated_at = now;
                reaped = true;
            }
        }
        if reaped {
            self.mark_finished();
        }
        reaped
    }

    /**
     * 用户强制结束：不再等后端确认，直接收敛成 `cancelled`。
     *
     * 只能停掉"跟踪"，无法撤回已经发到服务器上的命令 —— 原因写在 `error`
     * 里，界面必须原样告诉用户，不能显示成一个干净的「已停止」。
     */
    pub fn abandon(&self, reason: &str) -> AgentSnapshot {
        self.cancel.cancel();
        self.update(|snapshot| {
            snapshot.pending_approval = None;
            snapshot.pending_question = None;
            if !snapshot.terminal() {
                snapshot.status = "cancelled".to_string();
                snapshot.error = Some(reason.to_string());
            }
        });
        self.mark_finished();
        self.snapshot()
    }

    fn expired(&self) -> bool {
        self.finished_at
            .lock()
            .ok()
            .and_then(|slot| *slot)
            .is_some_and(|at| at.elapsed() > RETAIN)
    }
}

/// 全部运行中的任务。
#[derive(Clone, Default)]
pub struct AgentRegistry {
    runs: Arc<Mutex<HashMap<String, Arc<AgentHandle>>>>,
}

impl AgentRegistry {
    /// 登记一个新任务。同一个 taskId 还在跑时返回 `None`（不允许并行两份）。
    pub fn register(&self, snapshot: AgentSnapshot, cancel: AiCancel) -> Option<Arc<AgentHandle>> {
        let mut runs = self.runs.lock().ok()?;
        runs.retain(|_, handle| !handle.expired());
        if let Some(existing) = runs.get(&snapshot.task_id) {
            if !existing.snapshot().terminal() {
                return None;
            }
        }
        let handle = Arc::new(AgentHandle::new(snapshot, cancel));
        runs.insert(handle.snapshot().task_id, handle.clone());
        Some(handle)
    }

    pub fn get(&self, task_id: &str) -> Option<Arc<AgentHandle>> {
        let handle = self
            .runs
            .lock()
            .ok()
            .and_then(|runs| runs.get(task_id).cloned())?;
        // 顺带收敛失联句柄：`agent_resume` / `extreme_task_delete` 都通过它
        // 判断"还在执行"，不收敛就会永远拒绝恢复、也永远删不掉。
        handle.reap_if_stale();
        Some(handle)
    }

    pub fn snapshot(&self, task_id: &str) -> Option<AgentSnapshot> {
        self.get(task_id).map(|handle| handle.snapshot())
    }

    /// 强制结束（用户明确选择，不再等后端确认）。没有句柄时返回 `None`。
    pub fn abandon(&self, task_id: &str, reason: &str) -> Option<AgentSnapshot> {
        let handle = self.get(task_id)?;
        Some(handle.abandon(reason))
    }

    /// 结束：保留句柄供快照查询，但标记完成时间（超时后清掉）。
    pub fn finish(&self, task_id: &str) {
        if let Some(handle) = self.get(task_id) {
            handle.mark_finished();
            handle.update(|snapshot| {
                // 结束了就不该再有"等你确认 / 回答"：否则重进会画出点不动的卡片。
                snapshot.pending_approval = None;
                snapshot.pending_question = None;
                if !snapshot.terminal() {
                    snapshot.status = "cancelled".to_string();
                }
            });
        }
    }

    pub fn remove(&self, task_id: &str) {
        if let Ok(mut runs) = self.runs.lock() {
            runs.remove(task_id);
        }
    }

    pub fn rebind_server_session(
        &self,
        server_id: Option<&str>,
        server: &str,
        session_id: &str,
    ) -> usize {
        let Ok(runs) = self.runs.lock() else {
            return 0;
        };
        let mut count = 0usize;
        for handle in runs.values() {
            let snap = handle.snapshot();
            if snap.terminal() || snap.session_id == session_id {
                continue;
            }
            let matches_server = match (server_id, snap.server_id.as_deref()) {
                (Some(expected), Some(actual)) => expected == actual,
                _ => snap.server == server,
            };
            if matches_server {
                handle.rebind_session(session_id.to_string());
                count += 1;
            }
        }
        count
    }

    /// 正在跑的任务数（测试用）。
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.runs.lock().map(|runs| runs.len()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> AgentSnapshot {
        AgentSnapshot::new("task-1", "prod", "ssh-1", "/root", "test-model")
    }

    #[test]
    fn same_task_cannot_run_twice() {
        let registry = AgentRegistry::default();
        let first = registry.register(snapshot(), AiCancel::new());
        assert!(first.is_some());
        let second = registry.register(snapshot(), AiCancel::new());
        assert!(second.is_none(), "同一个 taskId 不允许并行两份");
    }

    #[test]
    fn finished_task_allows_a_new_run_and_keeps_the_snapshot() {
        let registry = AgentRegistry::default();
        let handle = registry.register(snapshot(), AiCancel::new()).unwrap();
        handle.update(|snapshot| snapshot.status = "success".to_string());
        registry.finish("task-1");
        assert_eq!(registry.snapshot("task-1").unwrap().status, "success");
        assert!(registry.register(snapshot(), AiCancel::new()).is_some());
    }

    #[test]
    fn approval_handshake_resolves_once() {
        let handle = AgentHandle::new(snapshot(), AiCancel::new());
        let _receiver = handle.wait_approval("call-1");
        assert_eq!(handle.pending_approval().as_deref(), Some("call-1"));
        assert!(handle.resolve_approval("call-1", false));
        assert!(handle.pending_approval().is_none());
        // 第二次没有等待者，返回 false（不会误成功）。
        assert!(!handle.resolve_approval("call-1", true));
    }

    #[test]
    fn steer_preserves_pending_decisions() {
        let handle = AgentHandle::new(snapshot(), AiCancel::new());
        let mut receiver = handle.wait_approval("call-1");
        assert!(!handle.push_steer("approve"));
        assert_eq!(handle.pending_approval().as_deref(), Some("call-1"));
        assert!(handle.resolve_approval("call-1", false));
        assert!(matches!(receiver.try_recv(), Ok(false)));
        let _answer = handle.wait_answer("question");
        assert!(!handle.push_steer("1"));
        assert!(!handle.has_steers());
        handle.forget_answer("question");
        assert!(handle.push_steer("check the logs"));
        assert_eq!(handle.take_steers(), ["check the logs"]);
    }

    #[test]
    fn stale_running_task_is_reaped_so_it_can_run_again() {
        let registry = AgentRegistry::default();
        let handle = registry.register(snapshot(), AiCancel::new()).unwrap();
        // 超过总时长上限没有任何进展：循环已经不可能还在跑。
        // 直接改快照字段（`update` 会把 updated_at 刷新成"现在"）。
        handle.snapshot.lock().unwrap().updated_at =
            crate::db::AppDb::now() - STALE_AFTER_MS - 1000;
        let reaped = registry.snapshot("task-1").unwrap();
        assert_eq!(reaped.status, "failed");
        assert!(reaped.error.unwrap().contains("失联"));
        // 收敛之后同一个 taskId 允许重新启动；以前会永远卡在"还在执行"。
        assert!(registry.register(snapshot(), AiCancel::new()).is_some());
    }

    #[test]
    fn abandon_marks_a_running_task_cancelled() {
        let registry = AgentRegistry::default();
        registry.register(snapshot(), AiCancel::new()).unwrap();
        let snapshot = registry.abandon("task-1", "用户强制结束").unwrap();
        assert_eq!(snapshot.status, "cancelled");
        assert_eq!(snapshot.error.as_deref(), Some("用户强制结束"));
        assert!(snapshot.pending_approval.is_none());
    }

    #[test]
    fn abandon_without_a_handle_returns_none() {
        let registry = AgentRegistry::default();
        assert!(registry.abandon("missing", "用户强制结束").is_none());
    }

    #[test]
    fn empty_steer_is_ignored() {
        let handle = AgentHandle::new(snapshot(), AiCancel::new());
        handle.push_steer("   ");
        assert!(!handle.has_steers());
        assert!(handle.take_steers().is_empty());
    }

    #[test]
    fn a_finished_task_rejects_late_steers_instead_of_queueing_them() {
        let handle = AgentHandle::new(snapshot(), AiCancel::new());
        assert!(handle.push_steer("先看配置"));
        assert_eq!(handle.take_steers().len(), 1);
        handle.mark_finished();
        // 结束后再补：明确拒绝（前端据此提示重发），队列里不留东西。
        assert!(!handle.push_steer("再看端口"));
        assert!(!handle.has_steers());
    }

    #[test]
    fn concurrent_steer_and_finish_never_lose_an_accepted_steer() {
        use std::sync::Arc;

        for _ in 0..100 {
            let handle = Arc::new(AgentHandle::new(snapshot(), AiCancel::new()));
            let pusher = handle.clone();
            let pushing = std::thread::spawn(move || {
                let mut accepted = 0usize;
                for index in 0..20 {
                    if pusher.push_steer(&format!("补充 {index}")) {
                        accepted += 1;
                    }
                }
                accepted
            });
            // 与入队并发地结束：不能出现"返回已接收、队列里却没有"。
            handle.mark_finished();
            let accepted = pushing.join().unwrap();
            let queued = handle.take_steers().len();
            assert_eq!(
                accepted, queued,
                "accepted={accepted} queued={queued}：已接收的补充不能丢在竞态里"
            );
        }
    }

    #[test]
    fn patch_step_only_touches_its_own_index() {
        let handle = AgentHandle::new(snapshot(), AiCancel::new());
        handle.push_step(AgentStep {
            index: 0,
            state: "running".to_string(),
            ..Default::default()
        });
        handle.push_step(AgentStep {
            index: 1,
            state: "running".to_string(),
            ..Default::default()
        });
        handle.patch_step(1, |step| step.state = "success".to_string());
        let steps = handle.snapshot().steps;
        assert_eq!(steps[0].state, "running");
        assert_eq!(steps[1].state, "success");
    }
}
