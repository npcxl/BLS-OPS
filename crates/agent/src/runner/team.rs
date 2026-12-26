//! A bounded batch borrows its parent's client, target, policy and lifetime.
//! No detached tasks, child privilege changes or implicit retries.
use super::*;
use futures_util::{stream::FuturesUnordered, StreamExt};
use rust_ops_common::redact::redact_str;
use serde_json::{json, Value};
use std::collections::HashSet;
pub(super) const NAME: &str = "parallel_inspections";

pub(super) fn extend(schema: &mut Value) {
    if let Some(tools) = schema.as_array_mut() {
        tools.push(json!({"type":"function","function":{"name":NAME,
            "description":"仅复杂任务有独立调查目标或用户要求子代理时使用。并行分配 2 至 4 项简短的只读调查。同一服务器，不共享历史。核对各项实际证据，缺口由主任务补查。简单任务直接调用工具。",
            "parameters":{"type":"object","properties":{"tasks":{"type":"array","items":{"type":"string"},"minItems":2,"maxItems":4}},"required":["tasks"]}}}))
    }
}

fn assignments(raw: &str) -> Option<Vec<String>> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let tasks = value.get("tasks")?.as_array()?;
    if !(2..=4).contains(&tasks.len()) {
        return None;
    }
    let mut seen = HashSet::new();
    tasks
        .iter()
        .map(|v| {
            let text = v.as_str()?.trim();
            (!text.is_empty()
                && text.chars().count() <= 600
                && redact_str(text) == text
                && seen.insert(text.to_lowercase()))
            .then(|| text.to_owned())
        })
        .collect()
}
#[derive(Default)]
struct Evidence {
    passed: usize,
    rejected: usize,
    output: Vec<String>,
}
impl AgentObserver for Evidence {
    fn on_delta(&mut self, _: &str) {}
    fn on_step(&mut self, step: &AgentToolStep) {
        match step.status {
            AgentToolStatus::Running => return,
            AgentToolStatus::Succeeded if step.tool != "server_info" => self.passed += 1,
            AgentToolStatus::Succeeded => return,
            AgentToolStatus::Blocked | AgentToolStatus::Unapproved | AgentToolStatus::Failed => {
                self.rejected += 1
            }
        }
        if self.output.len() == 4 {
            self.output.remove(0);
        }
        self.output.push(format!(
            "{} · {}",
            redact_str(&step.summary),
            tail_truncate(&redact_str(&step.output), 400)
        ))
    }
}

pub(super) async fn inspect(
    client: &OpenAiClient,
    executor: &dyn ToolExecutor,
    raw: &str,
    cancel: &CancellationToken,
    observer: &mut dyn AgentObserver,
) -> Result<String, AgentError> {
    let Some(tasks) = assignments(raw) else {
        return Ok("ERROR: 请提供 2 至 4 个不同的只读目标，每项最多 600 字且不含凭据。".into());
    };
    let mut pending = FuturesUnordered::new();
    let mut output = vec![Value::Null; tasks.len()];
    let mut active = Vec::new();
    for (idx, task) in tasks.into_iter().enumerate() {
        let step = AgentToolStep {
            context: None,
            content_offset: 0,
            elapsed_ms: None,
            step_id: ToolCallId::new(),
            tool: NAME.into(),
            summary: format!("子任务 {} · {}", idx + 1, task),
            status: AgentToolStatus::Running,
            output: String::new(),
        };
        observer.on_step(&step);
        active.push(step);
        pending.push(async move{
            let mut evidence=Evidence::default();
            let turns=vec![ChatTurn::new("user",format!("你负责一次独立只读核查。只核实指定目标，报告实测依据和缺口，不安排任务、不做修改。目标如下。\n{task}"))];
            let child=Box::pin(run_loop(client,executor,PermissionMode::ReadOnly,turns,cancel,&mut evidence,Scope::Inspector));
            let answer=tokio::time::timeout(std::time::Duration::from_secs(240),child).await;
            let (ok,message)=match answer{
                Ok(Ok(reply)) if evidence.passed>0 && !reply.content.trim().is_empty() =>(true,tail_truncate(&redact_str(&reply.content),1500)),
                Ok(Ok(_))=>(false,"未取得可核实的工具结果或报告".into()),
                Ok(Err(AgentError::Ai(e)))=>(false,e.user_message()),
                Ok(Err(e))=>(false,e.to_string()),
                Err(_)=>(false,"只读调查超时".into()),
            };
            (idx,ok,message,evidence)
        });
    }
    while !pending.is_empty() {
        let result = tokio::select! {
            biased;
            _=cancel.cancelled()=>{
                for step in &mut active{
                    if step.status==AgentToolStatus::Running{
                        step.status=AgentToolStatus::Failed;
                        step.output="已取消".into();
                        observer.on_step(step)
                    }
                }
                return Err(AiError::Cancelled.into())
            }
            result=pending.next()=>result
        };
        let Some((idx, ok, message, evidence)) = result else {
            break;
        };
        let step = &mut active[idx];
        let detail = match (ok, evidence.passed, evidence.rejected) {
            (true, _, 0) => "已核查",
            (true, _, _) => "部分受限",
            (false, 0, _) => "未完成",
            (false, _, _) => "仅取得部分证据",
        };
        step.status = if ok {
            AgentToolStatus::Succeeded
        } else {
            AgentToolStatus::Failed
        };
        step.summary.push_str(&format!(" · {detail}"));
        step.output = format!(
            "{} 项成功 · {} 项失败\n{}\n{}",
            evidence.passed,
            evidence.rejected,
            evidence.output.join("\n"),
            redact_str(&message)
        );
        observer.on_step(step);
        output[idx] = json!({"task":idx+1,"state":detail,"report":redact_str(&message),"evidence":evidence.output});
    }
    Ok(Value::Array(output).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_assignments_only() {
        for input in [
            r#"{"tasks":["one"]}"#,
            r#"{"tasks":["1","1"]}"#,
            r#"{"tasks":["one","password=abc"]}"#,
            r#"{"tasks":["a","b","c","d","e"]}"#,
        ] {
            assert!(assignments(input).is_none());
        }
        assert!(assignments(r#"{"tasks":["检查服务","检查磁盘"]}"#).is_some());
    }
}
