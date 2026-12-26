//! Only publish bounded, redacted tool facts on the owning parent step.
//! Model deltas, private reasoning and raw output chunks never enter this feed.
use super::{protocol::redact, AgentEvent};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildRun {
    pub id: String,
    pub model: String,
    pub goal: String,
    pub depends_on: Vec<String>,
    pub activity: Vec<Activity>,
    pub revision: u32,
    #[serde(default)]
    pub partial: bool,
    pub unapplied: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub index: Option<u32>,
    pub tool: String,
    pub state: String,
    pub title: String,
    pub excerpt: String,
    pub elapsed_ms: u64,
}

fn clip(s: &str, limit: usize) -> String {
    redact(s).chars().take(limit).collect()
}

impl ChildRun {
    pub fn new(id: String, model: String, goal: &str, deps: &[String]) -> Self {
        Self {
            id,
            model,
            goal: clip(goal, 2000),
            depends_on: deps.to_vec(),
            activity: Vec::new(),
            revision: 0,
            partial: false,
            unapplied: false,
        }
    }

    pub fn record(&mut self, event: &AgentEvent) -> bool {
        let item = match event.kind.as_str() {
            "tool_started" | "tool_finished" => {
                if event.step_index.is_none() {
                    return false;
                }
                let output = event
                    .stderr
                    .as_deref()
                    .filter(|v| !v.is_empty())
                    .or(event.stdout.as_deref())
                    .unwrap_or_default();
                Activity {
                    index: event.step_index,
                    tool: event.tool.clone().unwrap_or_default(),
                    state: event.state.clone().unwrap_or_default(),
                    title: clip(
                        event
                            .summary
                            .as_deref()
                            .filter(|v| !v.is_empty())
                            .or(event.command.as_deref())
                            .unwrap_or_default(),
                        200,
                    ),
                    excerpt: clip(output, 400),
                    elapsed_ms: event.elapsed_ms.unwrap_or_default(),
                }
            }
            "steer_applied" => Activity {
                index: None,
                tool: "steer".into(),
                state: "applied".into(),
                title: clip(event.content.as_deref().unwrap_or_default(), 400),
                excerpt: String::new(),
                elapsed_ms: 0,
            },
            _ => return false,
        };
        if let Some(slot) = self
            .activity
            .iter_mut()
            .find(|a| item.index.is_some() && a.index == item.index)
        {
            if slot.state != "running" {
                return false;
            }
            *slot = item;
        } else {
            if self.activity.len() >= 24 {
                self.activity.remove(0);
            }
            self.activity.push(item);
        }
        self.revision += 1;
        true
    }
}
