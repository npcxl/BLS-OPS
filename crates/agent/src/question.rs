//! A clarification ends a turn without running any other calls in the same batch.
use rust_ops_common::{
    events::{AgentToolStatus, AgentToolStep},
    ids::ToolCallId,
    redact::redact_str,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Interactive tool. Answers are ordinary user input, never execution approvals.
pub const NAME: &str = "ask_user";

/// Choices are untrusted text and are never dispatched as commands.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Question {
    /// The one unresolved decision.
    pub question: String,
    /// Optional suggested replies.
    #[serde(default)]
    pub options: Vec<String>,
}
pub(super) fn extend(schema: &mut Value) {
    if let Some(tools) = schema.as_array_mut() {
        tools.push(json!({"type":"function","function":{"name":NAME,
            "description":"目标、范围或处理方式不明确时，只问一个简短问题。有明确备选项时提供 options，自由输入时省略。不能索取凭据、推断权限或代替审批。",
            "parameters":{"type":"object","properties":{"question":{"type":"string"},"options":{"type":"array","items":{"type":"string"},"maxItems":5}},"required":["question"]}}}));
    }
}
impl Question {
    /// Parse both streamed and persisted payloads with the same limits.
    pub fn parse(raw: &str) -> Option<Self> {
        if raw.len() > 5000 {
            return None;
        }
        let mut q: Self = serde_json::from_str(raw).ok()?;
        fn clean(s: &str, max: usize) -> bool {
            !s.is_empty()
                && s.chars().count() <= max
                && !s.chars().any(char::is_control)
                && redact_str(s) == s
        }
        q.question = q.question.trim().to_owned();
        if !clean(&q.question, 320) || q.options.len() > 5 {
            return None;
        }
        let mut seen = std::collections::HashSet::new();
        for choice in &mut q.options {
            *choice = choice.trim().to_owned();
            if !clean(choice, 120) || !seen.insert(choice.to_lowercase()) {
                return None;
            }
        }
        Some(q)
    }
    /// Include the decision in the transcript for context restoration.
    pub fn transcript(&self) -> String {
        let mut s = self.question.clone();
        for (i, text) in self.options.iter().enumerate() {
            s.push_str(&format!("\n{}. {}", i + 1, text))
        }
        s
    }
    pub(super) fn step(&self) -> AgentToolStep {
        AgentToolStep {
            context: None,
            step_id: ToolCallId::new(),
            tool: NAME.into(),
            summary: self.question.clone(),
            output: json!(self).to_string(),
            status: AgentToolStatus::Succeeded,
            content_offset: 0,
            elapsed_ms: None,
        }
    }
    /// Never construct an interactive card from generated Markdown.
    pub fn from_steps(steps: &[AgentToolStep]) -> Option<Self> {
        let step = steps.last()?;
        if step.tool != NAME || step.status != AgentToolStatus::Succeeded {
            return None;
        }
        Self::parse(&step.output)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn question_is_persistable_and_does_not_allow_executable_metadata() {
        let q =
            Question::parse(r#"{"question":"发布到哪个目录？","options":["新目录","现有目录"]}"#)
                .unwrap();
        assert_eq!(q.transcript(), "发布到哪个目录？\n1. 新目录\n2. 现有目录");
        assert_eq!(Question::from_steps(&[q.step()]), Some(q));
        for s in [
            r#"{"question":"   "}"#,
            r#"{"question":"q","options":["a"," a"]}"#,
            r#"{"question":"q","action":"send"}"#,
        ] {
            assert!(Question::parse(s).is_none());
        }
    }
}
