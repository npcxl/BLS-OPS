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
    prepare_run_input(m, schema, None)
}
pub(crate) fn prepare_run_input(
    m: &mut Vec<ChatTurn>,
    schema: Option<&serde_json::Value>,
    goal: Option<&str>,
) -> (usize, bool) {
    let before = m.iter().map(size).sum::<usize>();
    // Large parameter schemas compete with history for the same prompt budget.
    let encoded = schema.map(|s| s.to_string());
    let schema_bytes = encoded.as_ref().map_or(0, String::len);
    let budget = rust_ops_ai::run_options::budget(HISTORY_BYTES);
    compact_to(m, budget.saturating_sub(schema_bytes).max(budget / 2), goal);
    let after = m.iter().map(size).sum::<usize>();
    let mut tokens = 0;
    let mut count = |text: &str| {
        let non_ascii = text.chars().filter(|c| !c.is_ascii()).count();
        let ascii = text.bytes().filter(u8::is_ascii).count();
        tokens += non_ascii + ascii.div_ceil(4);
    };
    if let Some(tools) = encoded {
        count(&tools);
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

#[cfg(test)]
fn compact(m: &mut Vec<ChatTurn>) {
    compact_to(m, HISTORY_BYTES, None)
}

// Replace only an older, byte-identical read and only within an uninterrupted
// sequence of reads. Keep IDs and roles intact for provider tool replay.
fn slim_reads(m: &mut [ChatTurn]) {
    let mut next = None;
    for i in (1..m.len()).rev() {
        let Some(calls) = m[i - 1].tool_calls.as_ref() else {
            if m[i].role != "assistant" || m[i].tool_calls.is_none() {
                next = None;
            }
            continue;
        };
        let [call] = calls.as_slice() else {
            next = None;
            continue;
        };
        if !matches!(
            call.name.as_str(),
            "read_file" | "list_dir" | "grep_search" | "server_info"
        ) || m[i].role != "tool"
            || m[i].tool_call_id.as_ref() != Some(&call.id)
            || m[i].content.len() < 512
            || m[i].content.starts_with("ERROR:")
        {
            next = None;
            continue;
        }
        let same = next.is_some_and(|j: usize| {
            let later = &m[j - 1].tool_calls.as_ref().unwrap()[0];
            call.name == later.name
                && call.arguments == later.arguments
                && m[i].content == m[j].content
        });
        if same {
            m[i].content = "重复只读结果，内容与后一次相同，详见后一次读取。".into();
        } else {
            next = Some(i);
        }
    }
}
fn compact_to(m: &mut Vec<ChatTurn>, budget: usize, original: Option<&str>) {
    if m.iter().map(size).sum::<usize>() <= budget {
        return;
    }
    slim_reads(m);
    if m.iter().map(size).sum::<usize>() <= budget {
        return;
    }
    let Some(user) = m.iter().rposition(|turn| turn.role == "user") else {
        return;
    };
    // Supplements arrive as additional user turns. Keep both the original
    // request that started this run and the newest correction verbatim.
    let goal = original
        .and_then(|s| m.iter().rposition(|t| t.role == "user" && t.content == s))
        .or_else(|| {
            m.iter()
                .position(|t| t.tool_calls.is_some())
                .and_then(|start| m[..start].iter().rposition(|t| t.role == "user"))
        })
        .unwrap_or(user);
    let recent = m
        .iter()
        .rposition(|t| t.tool_calls.is_some())
        .unwrap_or(user)
        .max(user);
    let mut bytes = 0;
    let mut keep = recent;
    // Keep only whole groups, so each retained tool response has its assistant message.
    for i in (1..m.len()).rev() {
        if i == user || i == goal {
            continue;
        }
        bytes += size(&m[i]);
        if bytes > budget / 2 {
            break;
        }
        if m[i].role != "tool" {
            keep = i;
        }
    }
    // A previous answer often holds the only record of the working method,
    // deployed revision and outstanding checks. Keep it as assistant data,
    // outside the rolling excerpts of this run's tool outputs. Index 1 can
    // already be our own recap and must not be pinned on the next pass.
    let previous = original.and_then(|_| {
        (2..goal)
            .rev()
            .find(|&i| m[i].role == "assistant" && m[i].tool_calls.is_none())
    });
    let mut recap_budget = 6000usize;
    let mut history = Vec::new();
    let mut tail = Vec::new();
    for (i, turn) in m.drain(..).enumerate() {
        if i == 0 {
            tail.push(turn);
            continue;
        }
        if i >= keep || i == user || i == goal {
            tail.push(turn);
            continue;
        }
        if Some(i) == previous {
            let mut reply = turn;
            let limit = 4096.min(budget / 4);
            if reply.content.len() > limit {
                let text = &reply.content;
                let mut head = limit / 6;
                while !text.is_char_boundary(head) {
                    head -= 1;
                }
                let mut last = text.len() - limit + head + '…'.len_utf8();
                while !text.is_char_boundary(last) {
                    last += 1;
                }
                reply.content = format!("{}…{}", &text[..head], &text[last..]);
            }
            recap_budget = recap_budget.min(budget / 3).saturating_sub(size(&reply));
            tail.push(reply);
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
            if total > recap_budget {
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
    fn long_turn_keeps_task_and_correction_without_losing_tool_pairing() {
        let mut m = vec![
            ChatTurn::new("system", "rules"),
            ChatTurn::new("user", "only inspect site A"),
        ];
        for i in 0..12 {
            m.extend(round(i));
        }
        m.push(ChatTurn::new("user", "also check its log"));
        m.extend(round(13));
        compact(&mut m);
        for i in 14..28 {
            m.extend(round(i));
            prepare_run_input(&mut m, None, Some("only inspect site A"));
        }
        for text in ["only inspect site A", "also check its log"] {
            assert_eq!(
                m.iter()
                    .filter(|t| t.role == "user" && t.content == text)
                    .count(),
                1
            );
        }
        assert_eq!(m.last().unwrap().tool_call_id.as_deref(), Some("27"));
    }
    #[test]
    fn repeated_goals_keep_recent_method_across_long_tool_loops_and_new_instructions() {
        let mut m = vec![
            ChatTurn::new("system", "rules"),
            ChatTurn::new("user", "update site"),
            ChatTurn::new(
                "assistant",
                format!("{}\n上轮使用容器构建，仍需核实域名。", "记录".repeat(12000)),
            ),
            ChatTurn::new("user", "update site"),
        ];
        for i in 1..=40 {
            if i == 14 {
                m.push(ChatTurn::new("user", "only compare versions now"));
            }
            m.extend(round(i));
            prepare_run_input(&mut m, None, Some("update site"));
            let prior: Vec<_> = m
                .iter()
                .filter(|t| t.content.contains("上轮使用容器构建"))
                .collect();
            assert_eq!(prior.len(), 1);
            assert_eq!(prior[0].role, "assistant");
            assert!(prior[0].content.len() <= 4096);
            assert!(m.iter().map(size).sum::<usize>() < HISTORY_BYTES);
        }
        assert_eq!(
            m.iter()
                .filter(|t| t.role == "user")
                .map(|t| t.content.as_str())
                .collect::<Vec<_>>(),
            ["update site", "only compare versions now"]
        );
    }

    #[test]
    fn repeated_reads_keep_all_call_ids_and_latest_data() {
        let mut a = round(1);
        let mut b = round(2);
        for item in [&mut a, &mut b] {
            item[0].tool_calls.as_mut().unwrap()[0].name = "read_file".into();
        }
        let mut m = [a, b].concat();
        slim_reads(&mut m);
        assert!(m[1].content.contains("重复只读"));
        assert_eq!(m[1].tool_call_id.as_deref(), Some("1"));
        assert_eq!(m[3].content, "汉字".repeat(3000));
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
