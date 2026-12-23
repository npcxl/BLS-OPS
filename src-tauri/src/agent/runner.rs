//! 多轮编排：模型 → 工具调用 → 逐条执行 → 结果回灌 → 继续。
//!
//! 循环**跑在 Rust 侧**（`tauri::async_runtime::spawn`），因此收起超能面板、
//! 切回普通终端、甚至刷新 WebView 都不会打断正在跑的部署命令；前端只订阅
//! `agent-event` 渲染，并在需要确认时回一个 `agent_approve`。
//!
//! 默认不限轮数，可按任务设置轮数预算。单命令 [`MAX_COMMAND_SECONDS`] 秒、
//! 总计 [`MAX_TOTAL_SECONDS`] 秒；超限以 `failed` 结束并说明停在哪条命令。

mod approval;
mod authorize;
mod call_setup;
mod changes_coord;
mod children;
mod compaction;
mod context;
mod conversation;
mod execute;
pub(super) mod inventory;
mod investigation;
mod io;
mod mcp_catalog;
mod outcome;
mod parallel;
mod run;
mod spawn;
mod stages;
mod steps;
mod types;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter as _};
use tokio::sync::mpsc::UnboundedSender;

use super::changes::{
    parse_snapshot, sanitize, snapshot_command, ChangeDraft, ChangeRegistry, FileChangeSummary,
    FileSnapshot, StreamSanitizer,
};
use super::protocol::{
    looks_like_tool_call, merge_plan, parse_tool_calls, plan_status_block, preamble_text, redact,
    reply_language_rule, strip_tool_calls, tail_truncate, AgentEvent, AgentOutcome, AgentPlan,
    AgentStep, AskUserDraft, Lang, PendingApproval, PendingQuestion, PlanDraft, QuestionAnswer,
    QuestionOption, StepCategory, ToolCall, ToolRisk, APPROVAL_SECONDS, MAX_ROUNDS,
    MAX_TOTAL_SECONDS, MODEL_OUTPUT_LIMIT, STEP_OUTPUT_LIMIT,
};
use super::state::{AgentHandle, AgentSnapshot, ContextBreakdown, ContextUsage, TokenUsage};
use super::tools::{
    archive_error_hint_lang, archive_read_is_empty, builtin_tool_allowed, filter_tool_schemas,
    has_sudo, parse_archive_operation, plan_tool_for_locale, requires_confirmation,
    severe_operation_reason_lang, strip_markers, tool_schemas_lang, ArchiveOperation, BackupPolicy,
    PlannedTool,
};
use crate::deployment::ai::model::AiCancel;
use crate::deployment::ai::{AiProviderError, OpenAiCompatibleAdvisor, ToolReply};
use crate::ssh::utf8_stream::Utf8StreamDecoder;
use crate::ssh::{ExecChunk, ExecOutput};
use crate::state::AppState;
use tokio::sync::oneshot;

use changes_coord::{
    create_preview, emit_change, finish_change, record_shell_changes, record_uncollected,
    shell_baseline, verify_preview, PreviewCheck,
};
pub use children::normalize_carried_steps;
use children::{
    carried_child_results, child_cache_key, parse_child_batch, parse_child_specs,
    resolve_child_server, ChildSpec,
};
#[cfg(test)]
pub(crate) use context::prune_conversation;
pub use context::PruneReport;
use context::{
    acquire_resource, context_breakdown, conversation_tokens, conversation_units,
    estimate_text_tokens, first_line, last_human_text, operation_signature, resource_key, role_of,
    task_goal,
};
pub(crate) use context::{child_slot, estimate_tokens, is_query_only};
use conversation::conversation;
use io::{emit, ChildIo, LiveIo, PendingCall};
pub(crate) use io::{AgentIo, ChildModel, IoFuture};
pub(crate) use outcome::evaluate_outcome;
use outcome::evidence_matches;
pub(crate) use run::run_loop;
pub use spawn::spawn_agent;
use spawn::{ui, verify_session_server};
use steps::{
    bounce_step, describe_step, fail_step, fail_step_denied, finish_answer_plan, last_step_hint,
    mark_step_aborted, mcp_call_arguments, plan_ack_text, plan_required_message, plan_step_field,
    plan_step_message, prepare_question, question_answer_text, skip_step, skip_step_internal,
    start_step, sync_plan_step, tool_error_message, tool_ok_message, update_plan_step,
    visible_reply_text, wait_approval, wait_question, Decision, QuestionDecision,
};
pub(crate) use types::{matched_protected_path, StopReason};
pub use types::{
    permission_decision, AgentContentPart, AgentInput, AgentServerRef, AgentTurn,
    PermissionDecision, PermissionMode, AGENT_EVENT,
};
use types::{CHILD_TIMEOUT, LIVE_OUTPUT_LIMIT, QUESTION_SECONDS, QUESTION_SEQ};
