//! Autonomous operations agent: permission model, generic read-only tools and
//! the multi-round model/tool execution loop.

mod context;
pub use context::prepare_input;
pub mod delivery;
pub mod permission;
pub mod plan;
pub mod question;
pub mod rules;
pub mod runner;
mod shell_policy;
pub mod tools;

pub use permission::{
    classify_command, evaluate_invocation, CommandRisk, Decision, PermissionMode, ToolRisk,
};
pub use runner::{run_agent, AgentError, AgentObserver, AgentReply, ToolExecutor, ToolOutcome};
pub use tools::{parse_tool_call, tool_schemas, ToolInvocation, MAX_COMMAND_TIMEOUT_SECS};
