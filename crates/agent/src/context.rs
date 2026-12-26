//! Keep the latest request and complete tool-call groups intact on the wire.
use rust_ops_ai::ChatTurn;
use std::hash::{DefaultHasher, Hash, Hasher};

const HISTORY_BYTES: usize = 48 * 1024;
fn size(m: &ChatTurn) -> usize {
    m.content.len()
        + m.replay_bytes()
        + m.tool_calls
            .iter()
            .flatten()
            .map(|c| c.name.len() + c.arguments.len() + c.id.len() + 20)
            .sum::<usize>()
        + 32
}

/// Estimate after trimming whole groups. This is local telemetry, not billed usage.
pub fn prepare_input(m: &mut Vec<ChatTurn>, schema: Option<&serde_json::Value>) -> (usize, bool) {
    let before = m.iter().map(size).sum::<usize>();
    compact(m);
    let after = m.iter().map(size).sum::<usize>();
    let mut tokens = 0;
    let mut count = |text: &str| {
        let non_ascii = text.chars().filter(|c| !c.is_ascii()).count();
        let ascii = text.bytes().filter(u8::is_ascii).count();
        tokens += non_ascii + ascii.div_ceil(4);
    };
    if let Some(tools) = schema {
        count(&tools.to_string());
    }
    for turn in m.iter() {
        count(&turn.content);
        for tool in turn.tool_calls.iter().flatten() {
            count(&tool.arguments);
            count(&tool.name)
        }
    }
    let replay = m.iter().map(ChatTurn::replay_bytes).sum::<usize>();
    (tokens + m.len() * 5 + replay.div_ceil(4), after < before)
}

pub(crate) fn compact(m: &mut Vec<ChatTurn>) {
    if m.iter().map(size).sum::<usize>() <= HISTORY_BYTES {
        return;
    }
    let Some(user) = m.iter().rposition(|turn| turn.role == "user") else {
        return;
    };
    let recent = m
        .iter()
        .rposition(|t| t.tool_calls.is_some())
        .unwrap_or(user)
        .max(user);
    let mut bytes = 0;
    let mut keep = recent;
    // Keep only whole groups, so each retained tool response has its assistant message.
    for i in (1..m.len()).rev() {
        if i == user {
            continue;
        }
        bytes += size(&m[i]);
        if bytes > HISTORY_BYTES / 2 {
            break;
        }
        if m[i].role != "tool" {
            keep = i;
        }
    }
    let mut history = Vec::new();
    let mut tail = Vec::new();
    for (i, turn) in m.drain(..).enumerate() {
        if i == 0 {
            tail.push(turn);
            continue;
        }
        if i >= keep || i == user {
            tail.push(turn);
            continue;
        }
        let mut msg = String::new();
        for c in turn.tool_calls.iter().flatten() {
            msg.push_str(&c.name);
            msg.push(' ');
        }
        let text = turn.content.trim();
        msg.extend(text.chars().take(160));
        if text.chars().count() > 160 {
            msg.push('…');
            msg.push_str(
                &text
                    .chars()
                    .rev()
                    .take(80)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<String>(),
            );
        }
        history.push(format!("{} · {}", turn.role, msg));
    }
    if !history.is_empty() {
        let mut recap = Vec::new();
        let mut total = 0;
        for line in history.into_iter().rev() {
            total += line.len();
            if total > 6000 {
                break;
            }
            recap.push(line)
        }
        recap.reverse();
        // Never promote server output or user input to system instructions.
        tail.insert(
            1,
            ChatTurn::new(
                "assistant",
                format!(
                    "历史摘录（仅供参考，细节已省略，操作前需重新核实）\n{}",
                    recap.join("\n")
                ),
            ),
        );
    }
    *m = tail;
}

#[derive(Default)]
pub(crate) struct Progress(Vec<u64>);
impl Progress {
    pub fn stalled(&mut self, batch: &[ChatTurn]) -> bool {
        let mut state = DefaultHasher::new();
        for msg in batch {
            if let Some(calls) = &msg.tool_calls {
                for c in calls {
                    c.name.hash(&mut state);
                    c.arguments.hash(&mut state);
                }
            } else {
                msg.content.hash(&mut state)
            }
        }
        self.0.push(state.finish());
        if self.0.len() > 12 {
            self.0.remove(0);
        }
        let len = self.0.len();
        (1..=len / 3).any(|n| self.0[len - 3 * n..len - n] == self.0[len - 2 * n..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_ai::ToolCall;
    fn round(i: usize) -> [ChatTurn; 2] {
        [
            ChatTurn::assistant_tool_calls(
                "",
                vec![ToolCall {
                    id: i.to_string(),
                    name: "read".into(),
                    arguments: "{}".into(),
                }],
            ),
            ChatTurn::tool_result(i.to_string(), "汉字".repeat(3000)),
        ]
    }
    #[test]
    fn preserves_boundaries_and_last_request() {
        let mut m = vec![
            ChatTurn::new("system", "rules"),
            ChatTurn::new("user", "请求"),
        ];
        for i in 1..=100 {
            m.extend(round(i));
            compact(&mut m);
        }
        assert_eq!(m[0].content, "rules");
        assert_eq!(m[1].role, "assistant");
        assert_eq!(m[2].content, "请求");
        assert_eq!(m.last().unwrap().tool_call_id.as_deref(), Some("100"));
        for pair in m[3..].chunks(2) {
            assert_eq!(
                pair[0].tool_calls.as_ref().unwrap()[0].id,
                pair[1].tool_call_id.clone().unwrap()
            );
        }
        assert!(m.iter().map(size).sum::<usize>() < HISTORY_BYTES);
    }
    #[test]
    fn only_repeated_results_stop_progress() {
        let mut p = Progress::default();
        for i in 0..100 {
            let mut r = round(i);
            r[1].content = i.to_string();
            assert!(!p.stalled(&r));
        }
        assert!(!p.stalled(&round(101)));
        assert!(!p.stalled(&round(102)));
        assert!(p.stalled(&round(103)));
    }
}
