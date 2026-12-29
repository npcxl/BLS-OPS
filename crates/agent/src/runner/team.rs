//! A bounded batch borrows its parent's client, target, policy and lifetime.
//! No detached tasks, child privilege changes or implicit retries.
use super::*;
use futures_util::{stream::FuturesUnordered, StreamExt};
use rust_ops_common::redact::redact_str;
use serde_json::{json, Value};
use std::collections::HashSet;
pub(super) const NAME: &str = "parallel_inspections";

/// A direct full-access request stays on the main executor. An inspection
/// worker is deliberately a separate, read-only role even on the same host.
pub(super) fn requested(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let phrases = [
        "并行",
        "并发检查",
        "并发核查",
        "分头",
        "子代理",
        "多代理",
        "子智能体",
        "分配子任务",
        "分派子任务",
        "parallel",
        "subagent",
        "sub-agent",
        "delegate",
    ];
    lower
        .split(['。', '，', ',', ';', '；', '\n'])
        .any(|clause| {
            let clause = clause.trim();
            !clause.starts_with(['>', '\x60'])
                && ![
                    "不要",
                    "不用",
                    "不需要",
                    "无需",
                    "别用",
                    "禁止",
                    "do not",
                    "don't",
                    "no ",
                ]
                .iter()
                .any(|s| clause.contains(s))
                && phrases.iter().any(|s| clause.contains(s))
        })
}

pub(super) fn extend(schema: &mut Value, targets: Vec<&str>, cluster: bool) {
    let mut names = if cluster { vec![] } else { vec!["current"] };
    let required = if cluster {
        vec!["task", "server"]
    } else {
        vec!["task"]
    };
    let default_hint = if cluster {
        "每项必须明确指定节点 server。"
    } else {
        "server 默认 current。"
    };
    names.extend(targets);
    if let Some(tools) = schema.as_array_mut() {
        tools.push(json!({"type":"function","function":{"name":NAME,
            "description":format!("并行分配 2 至 4 项独立核查。只读仅限子任务，写入和缺口核实由主任务按原权限完成，不要重复分派。role 是专业分工，不授予权限。{default_hint}跨机只能选本轮明确授权且已连接的枚举值，未列出时要说明缺口，禁止自行连接或通过其他主机代查。核实实测证据，不共享历史。"),
            "parameters":{"type":"object","properties":{"tasks":{"type":"array","items":{
                "type":"object","properties":{"task":{"type":"string"},"role":{"type":"string"},"server":{"type":"string","enum":names}},
                "required":required,"additionalProperties":false
            },"minItems":2,"maxItems":4}},"required":["tasks"],"additionalProperties":false}}}))
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    task: String,
    #[serde(default = "default_role")]
    role: String,
    #[serde(default = "default_target")]
    server: String,
}
fn default_role() -> String {
    "核查".into()
}
fn default_target() -> String {
    "current".into()
}
fn field(text: &str, limit: usize) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= limit
        && !text
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        && redact_str(text) == text
        && rust_ops_common::opskey::mask(text) == text
}

fn assignments(raw: &str) -> Option<Vec<Assignment>> {
    let value: Value = serde_json::from_str(raw).ok()?;
    if value.as_object()?.len() != 1 {
        return None;
    }
    let tasks = value.get("tasks")?.as_array()?;
    if !(2..=4).contains(&tasks.len()) {
        return None;
    }
    let mut seen = HashSet::new();
    tasks
        .iter()
        .map(|v| {
            let mut item: Assignment = match v.as_str() {
                Some(text) => Assignment {
                    task: text.into(),
                    role: default_role(),
                    server: default_target(),
                },
                None => serde_json::from_value(v.clone()).ok()?,
            };
            item.task = item.task.trim().into();
            item.role = item.role.trim().into();
            (field(&item.task, 600)
                && field(&item.role, 32)
                && field(&item.server, 80)
                && seen.insert((
                    item.server.clone(),
                    item.role.to_lowercase(),
                    item.task.to_lowercase(),
                )))
            .then_some(item)
        })
        .collect()
}

fn workers<'a>(
    tasks: &[Assignment],
    executor: &'a dyn ToolExecutor,
) -> Option<Vec<&'a dyn ToolExecutor>> {
    let allowed = executor.inspection_names();
    tasks
        .iter()
        .map(|t| {
            if t.server == "current" && !executor.cluster_mode() {
                Some(executor)
            } else if allowed.contains(&t.server.as_str()) {
                executor.inspection_target(&t.server)
            } else {
                None
            }
        })
        .collect()
}
fn safe_summary(text: &str, limit: usize) -> String {
    tail_truncate(&rust_ops_common::opskey::mask(&redact_str(text)), limit)
}
#[derive(Default)]
struct Evidence {
    passed: usize,
    rejected: usize,
    output: Vec<String>,
    timeline: Vec<String>,
    omitted: usize,
    index: usize,
    live: Option<tokio::sync::mpsc::Sender<(usize, String)>>,
}
impl Evidence {
    fn timeline(&self) -> String {
        if self.omitted == 0 {
            self.timeline.join("\n")
        } else {
            format!(
                "先前 {} 步已折叠\n{}",
                self.omitted,
                self.timeline.join("\n")
            )
        }
    }
}
impl AgentObserver for Evidence {
    fn on_delta(&mut self, _: &str) {}
    fn on_step(&mut self, step: &AgentToolStep) {
        let state = match step.status {
            AgentToolStatus::Running => "进行中",
            AgentToolStatus::Succeeded => {
                if step.tool != "server_info" {
                    self.passed += 1;
                }
                "完成"
            }
            AgentToolStatus::Blocked | AgentToolStatus::Unapproved | AgentToolStatus::Failed => {
                self.rejected += 1;
                if step.status == AgentToolStatus::Failed {
                    "失败"
                } else {
                    "受限"
                }
            }
        };
        let summary = safe_summary(&step.summary, 180);
        let value = safe_summary(&step.output, 400);
        let row = format!("{state} · {summary}\n{value}");
        let progress = if step.status == AgentToolStatus::Running {
            format!("{}\n{row}", self.timeline())
        } else {
            if self.timeline.len() >= 20 {
                self.timeline.remove(0);
                self.omitted += 1;
            }
            self.timeline.push(row);
            // Keep UI detail separate from the parent model's limited context.
            if step.tool != "server_info" {
                if self.output.len() == 4 {
                    self.output.remove(0);
                }
                self.output.push(format!("{state} · {summary} · {value}"));
            }
            self.timeline()
        };
        if let Some(tx) = &self.live {
            let _ = tx.try_send((self.index, progress));
        }
    }
}

pub(super) async fn inspect(
    client: &OpenAiClient,
    executor: &dyn ToolExecutor,
    raw: &str,
    cancel: &CancellationToken,
    observer: &mut dyn AgentObserver,
) -> Result<(String, bool), AgentError> {
    let Some(tasks) = assignments(raw) else {
        return Ok((
            "ERROR: 请提供 2 至 4 个不同的只读目标，每项最多 600 字且不含凭据。".into(),
            false,
        ));
    };
    let Some(workers) = workers(&tasks, executor) else {
        if executor.cluster_mode() {
            return Ok((
                "ERROR: 整批未执行。每项核查必须指定本轮节点表中的 server。".into(),
                false,
            ));
        }
        return Ok(("ERROR: 目标不在本轮已连接的只读对比白名单内，整批未执行。请用户在输入框直接输入「对比 @服务器名 …」指定目标。".into(), false));
    };
    let (tx, mut rx) = tokio::sync::mpsc::channel(12);
    let mut pending = FuturesUnordered::new();
    let mut output = vec![Value::Null; tasks.len()];
    let mut incomplete = false;
    let mut active = Vec::new();
    for (idx, (item, executor)) in tasks.iter().zip(workers).enumerate() {
        let role = &item.role;
        let task = &item.task;
        let target = if item.server == "current" {
            "当前服务器"
        } else {
            &item.server
        };
        let step = AgentToolStep {
            context: executor
                .inspection_id()
                .map(|server| rust_ops_common::events::StepContext {
                    read_only: None,
                    server,
                    deployment: None,
                    skill_id: None,
                    batch: 0,
                    phase: None,
                }),
            content_offset: 0,
            elapsed_ms: None,
            step_id: ToolCallId::new(),
            tool: NAME.into(),
            summary: format!("子任务 {} · {role} · {target} · {}", idx + 1, task),
            status: AgentToolStatus::Running,
            output: String::new(),
        };
        observer.on_step(&step);
        active.push(step);
        let live = Some(tx.clone());
        pending.push(async move{
            let mut evidence=Evidence{index:idx,live,..Evidence::default()};
            let turns=vec![ChatTurn::new("user",format!("本次分工为「{role}」，绑定「{target}」。你负责一次独立只读核查。只核实指定目标，报告实测依据和缺口，不安排任务、不做修改。目标如下。\n{task}"))];
            let fast=client.inspector();
            let client=fast.as_ref().unwrap_or(client);
            let child=Box::pin(run_loop(client,executor,PermissionMode::ReadOnly,turns,cancel,&mut evidence,Scope::Inspector));
            let answer=tokio::time::timeout(std::time::Duration::from_secs(240),child).await;
            let (ok,message)=match answer{
                Ok(Ok(reply)) if evidence.passed>0 && !reply.content.trim().is_empty() =>(true,safe_summary(&reply.content,1500)),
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
                        step.output.push_str("\n已取消");
                        observer.on_step(step)
                    }
                }
                return Err(AiError::Cancelled.into())
            }
            Some((idx,progress))=rx.recv()=>{
                let step=&mut active[idx];
                if step.status==AgentToolStatus::Running{
                    step.output=progress;
                    observer.on_step(step);
                }
                continue
            }
            result=pending.next()=>result
        };
        let Some((idx, ok, message, evidence)) = result else {
            break;
        };
        let step = &mut active[idx];
        incomplete |= !ok || evidence.rejected > 0;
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
            evidence.timeline(),
            safe_summary(&message, 1500)
        );
        observer.on_step(step);
        output[idx] = json!({"task":idx+1,"role":tasks[idx].role,"server":tasks[idx].server,"state":detail,"report":safe_summary(&message,1500),"evidence":evidence.output});
    }
    Ok((Value::Array(output).to_string(), incomplete))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_access_delegation_needs_an_explicit_parallel_request() {
        assert!(!requested("拉取并构建，再更新网页"));
        assert!(!requested("不要并行检查，直接执行"));
        assert!(requested("请用子代理分头检查"));
        assert!(requested("Inspect in parallel"));
    }

    #[test]
    fn assignments_are_bound_to_exact_targets_and_roles() {
        let tasks=assignments(r#"{"tasks":[{"task":"磁盘","role":"存储"},{"task":"磁盘","role":"存储","server":"staging"}]}"#).unwrap();
        assert_eq!(tasks[0].server, "current");
        assert_eq!(tasks[1].server, "staging");
        assert_eq!(tasks[1].role, "存储");
        assert!(assignments(r#"{"tasks":[{"task":"磁盘","role":"x\ny"},"b"]}"#).is_none());
        assert!(assignments(r#"{"tasks":[{"task":"磁盘","target":"fake"},"b"]}"#).is_none());
    }
    struct Executor(Option<Box<Self>>);
    impl ToolExecutor for Executor {
        fn inspection_names(&self) -> Vec<&str> {
            vec!["staging"]
        }
        fn inspection_target(&self, name: &str) -> Option<&dyn ToolExecutor> {
            assert_eq!(name, "staging");
            Some(self.0.as_deref()?)
        }
        fn environment_summary(&self) -> String {
            if self.0.is_some() {
                "current".into()
            } else {
                "staging".into()
            }
        }
        fn execute<'a>(
            &'a self,
            _op: ToolInvocation,
        ) -> Pin<Box<dyn Future<Output = ToolOutcome> + Send + 'a>> {
            panic!("dispatch only")
        }
    }
    #[test]
    fn dispatch_cannot_fall_back_for_an_unknown_or_disconnected_host() {
        let host = Executor(Some(Box::new(Executor(None))));
        let mut tasks = assignments(r#"{"tasks":["a",{"task":"b","server":"staging"}]}"#).unwrap();
        let result = workers(&tasks, &host).unwrap();
        assert_eq!(result[0].environment_summary(), "current");
        assert_eq!(result[1].environment_summary(), "staging");
        assert!(workers(&tasks, &Executor(None)).is_none());
        tasks[1].server = "other".into();
        assert!(workers(&tasks, &host).is_none());
    }
    #[test]
    fn inspector_steps_are_live_redacted_and_do_not_inflate_model_context() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(2);
        let mut e = Evidence {
            live: Some(tx),
            index: 1,
            ..Default::default()
        };
        let mut step = AgentToolStep {
            context: None,
            elapsed_ms: None,
            content_offset: 0,
            step_id: ToolCallId::new(),
            tool: "run_command".into(),
            summary: "df".into(),
            output: "token=sample-secret".into(),
            status: AgentToolStatus::Running,
        };
        e.on_step(&step);
        let (i, text) = rx.try_recv().unwrap();
        assert_eq!(i, 1);
        assert!(text.contains("进行中") && !text.contains("sample-secret"));
        assert!(e.output.is_empty());
        step.status = AgentToolStatus::Succeeded;
        for _ in 0..6 {
            e.on_step(&step)
        }
        assert_eq!(e.timeline.len(), 6);
        assert_eq!(e.output.len(), 4);
    }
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
