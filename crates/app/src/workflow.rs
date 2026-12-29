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
mod usage;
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
    always_review: bool,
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
        ]
        .into_iter()
        .map(|name| cx.new(|cx| TextInput::new(name, false, p.fg.into(), p.text(13.), cx)))
        .collect();
        Self {
            fields,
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
const LEVELS_ZH: [&str; 5] = ["默认", "低", "中", "高", "极高"];
const LEVELS_EN: [&str; 5] = ["Auto", "Low", "Med", "High", "Max"];
pub(crate) fn depth_label(depth: u8, l: rust_ops_ui::theme::Language) -> &'static str {
    let i = depth.min(4) as usize;
    match l {
        rust_ops_ui::theme::Language::En => LEVELS_EN[i],
        rust_ops_ui::theme::Language::Zh => LEVELS_ZH[i],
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
        let mut v = self.active_work().policy;
        let global = &self.config.ui.work.policy;
        if self
            .work_id()
            .is_some_and(|id| self.config.ui.work.by_server.contains_key(&id))
        {
            v.deny.extend(global.deny.clone());
            v.ask.extend(global.ask.clone());
            v.paths.extend(global.paths.clone());
            v.review |= global.review;
        }
        v
    }
    pub(crate) fn requires_review(&self) -> bool {
        self.config.ui.work.always_review || self.active_work().always_review
    }
    pub(crate) fn thinking_depth(&self) -> u8 {
        self.active_work().depth.min(4)
    }

    pub(crate) fn choose_depth(&mut self, depth: u8, cx: &mut Context<Self>) {
        if depth > 4 || self.thinking_depth() == depth {
            return;
        }
        if let Some(work) = self
            .work_id()
            .and_then(|id| self.config.ui.work.by_server.get_mut(&id))
        {
            work.depth = depth;
        } else {
            self.config.ui.work.depth = depth;
        }
        self.persist_config();
        cx.notify();
    }

    pub(crate) fn run_options(&self, id: MessageId) -> rust_ops_ai::run_options::Options {
        let v = self.active_work();
        let shared = self.workspace.work.report.clone();
        let other = shared.clone();
        let provider = self
            .chat_provider()
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let model = self.active_model_key();
        let budget = history_budget(
            v.budget,
            model
                .as_ref()
                .and_then(|m| self.config.ui.work.model_budgets.get(m))
                .copied(),
        );
        let percent = if v.threshold == 0 {
            100
        } else {
            v.threshold.clamp(50, 100)
        };
        rust_ops_ai::run_options::Options {
            effort: v.depth,
            inspector: v.inspector,
            history_bytes: budget * 1024 * percent / 100,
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
