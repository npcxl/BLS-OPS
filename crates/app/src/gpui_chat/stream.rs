//! Hot path for an append-only batch of text. Tool/plan/receipt changes and
//! final answers use the full builder, including after missed events.
use super::*;
use rust_ops_ui::markdown::{parse_blocks, MarkdownBlock};
use rust_ops_ui::markdown_gpui::PreparedMarkdown;
use timeline::Part;

pub(super) fn paths(parts: &[Part]) -> Arc<PathLinks> {
    Arc::new(PathLinks::new(
        parts
            .iter()
            .filter_map(|part| match part {
                Part::Text(blocks) => Some(blocks),
                _ => None,
            })
            .flatten(),
    ))
}

pub(super) fn compile_parts(parts: &[Part], paths: &PathLinks) -> Vec<Option<PreparedMarkdown>> {
    parts
        .iter()
        .map(|part| match part {
            Part::Text(blocks) => Some(PreparedMarkdown::compile(blocks, paths)),
            _ => None,
        })
        .collect()
}

// A blank line outside a fence closes a paragraph/table. The rest can still
// change shape with a single token (a list marker, table separator, etc).
fn update_blocks(blocks: &mut Vec<MarkdownBlock>, previous: &str, text: &str) {
    if !previous.contains("```") {
        if let Some(blank) = blocks
            .iter()
            .rposition(|b| matches!(b, MarkdownBlock::Blank))
        {
            let mut end = previous.len();
            for line in previous.rsplit('\n') {
                if line.trim().is_empty() {
                    blocks.truncate(blank + 1);
                    blocks.extend(parse_blocks(&text[end + 1..]));
                    return;
                }
                end = end.saturating_sub(line.len() + 1);
            }
        }
    }
    *blocks = parse_blocks(text);
}

impl RenderMessage {
    pub(super) fn append_delta(&mut self, message: &ChatMessageView) -> bool {
        if !self.streaming
            || !message.streaming
            || self.id != message.id
            || self.role != "assistant"
            || self.question.is_some()
            || !self.history_layout.segments.is_empty()
            || !self.history_layout.cards.is_empty()
            || !message.content.starts_with(self.content.as_ref())
        {
            return false;
        }
        let offset = message
            .steps
            .iter()
            .rev()
            .find(|s| visible_step(s))
            .map_or(0, |s| s.content_offset);
        let Some(before) = self.content.trim_start().get(offset..) else {
            return false;
        };
        let Some(after) = message.content.trim_start().get(offset..) else {
            return false;
        };
        let (before, after) = (before.trim(), after.trim());
        if before != after {
            let parts = Arc::make_mut(&mut self.parts);
            let appended_part = if before.is_empty() {
                parts.push(Part::Text(parse_blocks(after)));
                true
            } else if let Some(Part::Text(blocks)) = parts.last_mut() {
                update_blocks(blocks, before, after);
                false
            } else {
                return false;
            };
            let has_link = |s: &str| s.contains('/') || s.contains("www.");
            let paths_changed = has_link(before) || has_link(after);
            if paths_changed {
                self.paths = paths(parts);
            }
            let prepared = Arc::make_mut(&mut self.prepared);
            if let Some(Part::Text(blocks)) = parts.last() {
                let compiled = PreparedMarkdown::compile(blocks, &self.paths);
                if appended_part {
                    prepared.push(Some(compiled));
                } else if let Some(slot) = prepared.last_mut() {
                    *slot = Some(compiled);
                } else {
                    *prepared = compile_parts(parts, &self.paths);
                }
            }
        }
        self.content = Arc::from(message.content.as_str());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_common::ids::ToolCallId;
    fn source() -> ChatMessageView {
        let mut state = crate::chat_state::ChatState::default();
        state.current_session = Some(rust_ops_common::ids::SessionId::new());
        state.begin_assistant_message("fixture".into()).unwrap();
        state.messages.pop().unwrap()
    }

    #[test]
    fn incremental_markdown_matches_replay_at_every_character() {
        let mut m = source();
        let mut cached = build_render_message(&m);
        let text = "  要求\n\n  保持 缩进\n  \n# 标题\n\n|项目|值|\n|---|---|\n|A|1|\n\n> 引用\r\n\r\n正文\n\n```sh\necho a\n\necho b\n```\n\n/opt/ops/file";
        for c in text.chars() {
            m.content.push(c);
            assert!(cached.append_delta(&m));
            assert_eq!(
                cached.parts,
                build_render_message(&m).parts,
                "{:?}",
                m.content
            );
        }
        m.content = "rewritten".into();
        assert!(!cached.append_delta(&m));
    }

    #[test]
    fn corrected_history_receipt_updates_the_outcome_without_adding_a_row() {
        let mut m = source();
        m.streaming = false;
        m.steps.push(AgentToolStep {
            step_id: ToolCallId::new(),
            context: None,
            tool: "server_info".into(),
            summary: String::new(),
            output: String::new(),
            status: AgentToolStatus::Failed,
            elapsed_ms: None,
            content_offset: 0,
        });
        let before = build_render_message(&m);
        assert!(before.steps.is_empty());
        assert_eq!(before.finish, progress::Finish::Review);
        m.steps[0].status = AgentToolStatus::Succeeded;
        assert!(differs(&before, &m, ""));
        let after = build_render_message(&m);
        assert_eq!(after.finish, progress::Finish::Reply);
        assert!(!differs(&after, &m, ""));
    }

    #[test]
    fn a_hundred_calls_stay_shared_across_deltas_and_supplements() {
        let mut m = source();
        m.content = "查看日志".into();
        for _ in 0..100 {
            m.steps.push(AgentToolStep {
                step_id: ToolCallId::new(),
                context: None,
                tool: "read_file".into(),
                summary: "file".into(),
                status: AgentToolStatus::Succeeded,
                elapsed_ms: None,
                content_offset: m.content.len(),
                output: "a".repeat(8192),
            });
        }
        m.content.push_str("详见 /var/log/app.log");
        let mut receipt = m.steps[0].clone();
        receipt.step_id = ToolCallId::new();
        receipt.tool = steering::RECEIPT.into();
        receipt.output = "只查今天".into();
        receipt.content_offset = m.content.len();
        m.steps.push(receipt);
        let mut cached = build_render_message(&m);
        let steps = cached.steps.clone();
        let services = cached.service_cards.clone();
        for text in ["\n", "最近", " 3 条", "\n\n", "检查结束"] {
            m.content.push_str(text);
            assert!(cached.append_delta(&m));
            assert_eq!(cached.parts, build_render_message(&m).parts);
            assert!(Arc::ptr_eq(&cached.steps, &steps));
            assert!(Arc::ptr_eq(&cached.service_cards, &services));
        }
        m.streaming = false;
        assert!(!cached.append_delta(&m));
    }
}
