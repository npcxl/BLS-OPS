//! Optional public objectives for direct Work. Never a review receipt, permission
//! source or instruction to run anything. A tool must reference its own objective.
use rust_ops_common::redact::redact_str;
use serde::Deserialize;
use serde_json::{json, Value};

pub(super) const NAME: &str = "submit_plan";
pub(super) const REVIEW: &str = "\n阶段复核：先核对已收到的结果。证据充分就直接总结，否则在正文用一句话交代发现和下一步，再继续未完成的目标。不要重复已完成的操作。";

fn accepts_step(name: &str) -> bool {
    matches!(
        name,
        "run_command" | "read_file" | "list_dir" | "grep_search" | "write_file" | "edit_file"
    )
}

pub(super) fn extend(schema: &mut Value) {
    let Some(tools) = schema.as_array_mut() else {
        return;
    };
    for tool in &mut *tools {
        let f = &mut tool["function"];
        if f["name"].as_str().is_some_and(accepts_step) {
            f["parameters"]["properties"]["step"] = json!({
                "type":"string","description":"已有任务大纲时填写所属目标 id，同一目标下的多次调用沿用同一 id。"
            });
        }
    }
    tools.push(json!({"type":"function","function":{
        "name":NAME,
        "description":"仅限多阶段任务。按成果列出少量目标，summary 用一句面向用户的话说明做法，title 用简短动作短语。目标变化时可更新，保持 id 稳定。不要包含命令、参数、凭据或完成状态。不触发审批，不执行操作。",
        "parameters":{"type":"object","additionalProperties":false,
            "required":["summary","steps"],
            "properties":{"summary":{"type":"string","maxLength":120},
                "steps":{"type":"array","minItems":2,"maxItems":10,"items":{
                    "type":"object","additionalProperties":false,"required":["id","title"],
                    "properties":{"id":{"type":"string","maxLength":32},"title":{"type":"string","maxLength":60}}
                }}
            }}
    }}));
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct Outline {
    summary: String,
    steps: Vec<Goal>,
    // Keep the local display key stable across reordered outlines. Removed
    // goals no longer accept calls, but new goals cannot reuse their key.
    #[serde(skip)]
    slots: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Goal {
    id: String,
    title: String,
}

fn public_label(text: &str, max: usize) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= max
        && !text
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        && !text.contains(['\x60', '<', '>', '|', '$', '[', ']', '\\', '&', ';', '/'])
        && redact_str(text) == text
}

impl Outline {
    pub(super) fn submit(
        &mut self,
        raw: &str,
        prose: &mut String,
        observer: &mut dyn super::AgentObserver,
    ) -> &'static str {
        let parsed = (raw.len() <= 8192)
            .then(|| serde_json::from_str::<Self>(raw).ok())
            .flatten();
        let Some(mut next) = parsed.filter(|plan| {
            public_label(&plan.summary, 120)
                && (2..=10).contains(&plan.steps.len())
                && plan.steps.iter().enumerate().all(|(i, g)| {
                    (1..=32).contains(&g.id.len())
                        && g.id
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                        && public_label(&g.title, 60)
                        && !plan.steps[..i].iter().any(|p| p.id == g.id)
                })
        }) else {
            return "大纲无效。用简短纯文本和不重复的目标 id，或直接按原任务继续。";
        };
        // Use the model's own public sentence only for a silent opening.
        // Later updates go to the corresponding rows, not repeated plan cards.
        if prose.trim().is_empty() && self.steps.is_empty() {
            let intro = format!("{}\n\n", next.summary.trim());
            prose.push_str(&intro);
            observer.on_delta(&intro);
        }
        next.slots = std::mem::take(&mut self.slots);
        for goal in &next.steps {
            if !next.slots.contains(&goal.id) {
                next.slots.push(goal.id.clone());
            }
        }
        *self = next;
        "按原权限继续。相关调用填写对应 step，无需播报计划登记。"
    }

    pub(super) fn phase(&self, name: &str, args: &str) -> Option<(usize, &str)> {
        if self.steps.is_empty() || !accepts_step(name) {
            return None;
        }
        #[derive(Deserialize)]
        struct Link {
            step: String,
        }
        let link: Link = serde_json::from_str(args).ok()?;
        let goal = self.steps.iter().find(|g| g.id == link.step)?;
        let slot = self.slots.iter().position(|id| *id == goal.id)?;
        Some((slot, goal.title.trim()))
    }
}
