//! Work controls: persisted preferences, identity-bound overrides and per-turn telemetry.
use crate::{
    gpui_app::{DesktopApp, SettingsTab},
    gpui_management::{note, switch},
};
use gpui::{div, prelude::*, px, ClickEvent, Context, Div, Entity};
use rust_ops_agent::rules::Policy;
use rust_ops_common::ids::MessageId;
use rust_ops_ui::{
    text_input::TextInput,
    theme::OpsPalette,
    widgets::{button, ButtonKind},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, Mutex},
};
mod extras;
mod intent;
pub(crate) use intent::requests_plan;
mod preferences;
mod target;
mod usage;
pub(crate) use target::PanelPolicy;
use usage::history_budget;
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(crate) struct Options {
    pub model_budgets: BTreeMap<String, usize>,
    pub rates: BTreeMap<String, [f64; 3]>,
    pub exit_on_close: bool,
    pub ctrl_enter: bool,
    pub compact: bool,
    pub awake: bool,
    /// Suppress approval notifications without changing the execution policy.
    pub quiet_review: bool,
    pub always_review: bool,
    pub proxy: String,
    pub bypass: String,
    pub depth: u8,
    pub budget: usize,
    pub threshold: usize,
    pub inspector: String,
    pub policy: Policy,
    pub by_server: HashMap<String, Override>,
    pub skills: BTreeMap<String, String>,
    pub usage: BTreeMap<String, [u64; 3]>,
    pub preview: bool,
    pub keys: BTreeMap<String, String>,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(crate) struct Override {
    pub(crate) always_review: bool,
    depth: u8,
    pub(crate) policy: Policy,
    budget: usize,
    threshold: usize,
    inspector: String,
}
#[derive(Default)]
struct Report {
    notes: HashMap<MessageId, String>,
    usage: Vec<(String, [u64; 3])>,
}
pub(crate) struct State {
    pub(super) trial: Option<preferences::Trial>,
    fields: Vec<Entity<TextInput>>,
    pub cursor: usize,
    pub suggesting: bool,
    pub dismissed: Option<String>,
    report: Arc<Mutex<Report>>,
    pub expanded: HashSet<MessageId>,
    pub binding: Option<String>,
    pub scope: Option<String>,
    pub interrupted: HashSet<rust_ops_common::ids::SessionId>,
}
impl State {
    pub fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        let fields = [
            "https://proxy.example.org:8080",
            "example.org, 10.0.0.0/8",
            "docker rm, systemctl stop",
            "systemctl restart",
            "docker ps, kubectl get",
            "/srv/production/*.conf",
            "模型 ID（同一供应商）",
            "例：发版核查",
            "只读核对 Git 状态和最近发布记录",
            "48",
            "85",
            "留空继承预算",
            "输入、缓存输入、输出，如 2,0.5,6",
            "输入命令，只在本机判断，不执行",
        ]
        .into_iter()
        .map(|name| cx.new(|cx| TextInput::new(name, false, p.fg.into(), p.text(13.), cx)))
        .collect();
        Self {
            fields,
            trial: None,
            cursor: 0,
            suggesting: false,
            dismissed: None,
            report: Default::default(),
            expanded: Default::default(),
            binding: None,
            scope: None,
            interrupted: Default::default(),
        }
    }
}
impl Override {
    fn model_options(self, model_budget: Option<usize>) -> rust_ops_ai::run_options::Options {
        let budget = history_budget(self.budget, model_budget);
        let percent = if self.threshold == 0 {
            100
        } else {
            self.threshold.clamp(50, 100)
        };
        // Keep legacy depth settings round-trippable, but let each model choose its own effort.
        rust_ops_ai::run_options::Options {
            inspector: self.inspector,
            history_bytes: budget * 1024 * percent / 100,
            ..Default::default()
        }
    }
}

#[test]
fn legacy_depth_does_not_override_model_defaults() {
    for depth in 0..=4 {
        let work = Override {
            depth,
            budget: 64,
            threshold: 75,
            inspector: "inspector".to_owned(),
            ..Default::default()
        };
        let options = work.model_options(Some(32));
        assert_eq!(options.effort, 0);
        assert_eq!(options.history_bytes, 24 * 1024);
        assert_eq!(options.inspector, "inspector");
    }
}

impl DesktopApp {
    fn active_model_key(&self) -> Option<String> {
        self.chat_provider()
            .map(|p| format!("{} · {}", p.name, p.model))
    }
    pub(crate) fn work_id(&self) -> Option<String> {
        self.selected_server.and_then(|id| self.access_identity(id))
    }
    fn defaults(&self) -> Override {
        let v = &self.config.ui.work;
        Override {
            always_review: v.always_review,
            depth: v.depth,
            policy: v.policy.clone(),
            budget: v.budget,
            threshold: v.threshold,
            inspector: v.inspector.clone(),
        }
    }
    fn active_work(&self) -> Override {
        self.work_id()
            .and_then(|id| self.config.ui.work.by_server.get(&id).cloned())
            .unwrap_or_else(|| self.defaults())
    }
    pub(crate) fn effective_rules(&self) -> Policy {
        self.config
            .ui
            .work
            .rules_for_identity(self.work_id().as_deref())
    }
    pub(crate) fn requires_review(&self) -> bool {
        self.config.ui.work.always_review || self.active_work().always_review
    }
    pub(crate) fn run_options(&self, id: MessageId) -> rust_ops_ai::run_options::Options {
        let v = self.active_work();
        let shared = self.workspace.work.report.clone();
        let other = shared.clone();
        let provider = self
            .chat_provider()
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let model_budget = self
            .active_model_key()
            .and_then(|key| self.config.ui.work.model_budgets.get(&key).copied());
        rust_ops_ai::run_options::Options {
            on_thinking: Some(Arc::new(move |s| {
                if let Ok(mut r) = shared.lock() {
                    if r.notes.len() > 100 && !r.notes.contains_key(&id) {
                        r.notes.clear()
                    }
                    let t = r.notes.entry(id).or_default();
                    if t.len() < 8192 && !(s == "模型正在分析…" && !t.is_empty()) {
                        t.extend(s.chars().take(2048))
                    }
                }
            })),
            on_usage: Some(Arc::new(move |model, u| {
                if let Ok(mut r) = other.lock() {
                    r.usage.push((
                        format!(
                            "{} · {provider} · {model}",
                            chrono::Local::now().format("%Y-%m-%d")
                        ),
                        [
                            u.prompt_tokens,
                            u.cached_tokens.unwrap_or_default(),
                            u.completion_tokens,
                        ],
                    ))
                }
            })),
            ..v.model_options(model_budget)
        }
    }
    pub(crate) fn flush_usage(&mut self) {
        let data = self
            .workspace
            .work
            .report
            .lock()
            .map(|mut r| std::mem::take(&mut r.usage))
            .unwrap_or_default();
        if data.is_empty() {
            return;
        }
        let usage = &mut self.config.ui.work.usage;
        for (key, n) in data {
            let sum = usage.entry(key).or_default();
            for i in 0..3 {
                sum[i] = sum[i].saturating_add(n[i]);
            }
        }
        while usage.len() > 1500 {
            usage.pop_first();
        }
        self.persist_config()
    }
    pub(crate) fn has_thinking_note(&self, id: MessageId) -> bool {
        self.workspace
            .work
            .report
            .lock()
            .ok()
            .is_some_and(|report| report.notes.contains_key(&id))
    }

    pub(crate) fn thinking_note(&self, id: MessageId) -> Option<String> {
        let text = self
            .workspace
            .work
            .report
            .lock()
            .ok()?
            .notes
            .get(&id)?
            .clone();
        Some(rust_ops_common::opskey::mask(&text))
    }
}
