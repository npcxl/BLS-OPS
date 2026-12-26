//! Presentation boundaries are separate from plan IDs, approvals and execution outcomes.
use super::{Lang, ToolRisk};

// Legacy records without these boundaries use the same display limit in step-progress.ts.
const MAX_ACTIONS: usize = 8;

#[derive(Default)]
pub(super) struct Stages {
    current: Option<String>,
    step: Option<String>,
    read: Option<bool>,
    count: usize,
    consecutive: usize,
    review: bool,
}

impl Stages {
    pub(super) fn boundary(&mut self) {
        self.current = None;
    }

    pub(super) fn record(&mut self, step: Option<&str>, risk: ToolRisk, index: u32) -> String {
        let read = risk == ToolRisk::Read;
        if step != self.step.as_deref() {
            self.step = step.map(str::to_owned);
            self.consecutive = 0;
            self.review = false;
            self.boundary();
        }
        self.consecutive += 1;
        // A single reminder on the next model turn. Never reject a call, manufacture
        // a plan, or add a round solely to obtain a progress update.
        if self.consecutive == 6 {
            self.review = true;
        }
        if self.count >= MAX_ACTIONS || self.read != Some(read) {
            self.boundary();
        }
        if self.current.is_none() {
            self.count = 0;
            self.read = Some(read);
            self.current = Some(match step {
                Some(id) if index == 0 => format!("p-{id}"),
                _ => format!("stage-{index}"),
            });
        }
        self.count += 1;
        self.current.clone().unwrap_or_default()
    }

    pub(super) fn take_review(&mut self) -> bool {
        std::mem::take(&mut self.review)
    }
}

pub(super) fn guidance(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "计划开始前先评估目标、依赖、风险和验收方式。多阶段工作先用 submit_plan，在 summary 简述实施方案。按独立成果分为少量主计划 phase，每个主计划下列出可验收的子步骤，共用相同 phase 标题；每个子步骤用稳定 id，相关命令沿用该 step，独立验收用 verifies。不要把命令逐条列成计划。遇到失败先核对原因，原方法重试沿用原 id；确需换方法时用 submit_plan 提交新 id 和 fallbackFor（原失败步骤 id），沿用原目标和验收条件，其他步骤保留。权限拒绝、目标不明或有新风险时先停下澄清，不能换方法绕过限制。正文只在开始、切换目标、有重要发现或改变方案时用一句话说明当前做法，不逐条播报工具。",
        Lang::En => "Before planning, assess objectives, dependencies, risks and acceptance criteria. For multi-stage work, first call submit_plan with a concise approach in summary. Group verifiable steps under a few stable phase titles. Reuse each leaf step id for related commands. Link checks via verifies. Diagnose failures before retrying the same step. When an alternative is needed, submit a fresh id with fallbackFor pointing to the failed step, preserving the goal and verification criteria. Other steps stay in place. Never work around a denied operation. Clarify ambiguous targets or new risks. Give a short update at the start, changes of objective or approach, and important findings, not per tool call.",
    }
}

pub(super) fn review(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "阶段复核：已连续多次调用工具。若证据已足够，请直接总结。若还有多个目标，先用 submit_plan 登记或更新剩余阶段，使用对应 step。核对已有结果，避免重复执行。",
        Lang::En => "Stage review: several tool calls have been made. If evidence is sufficient, summarize now. If multiple goals remain, use submit_plan to register or update the remaining stages and use the matching step. Check prior results to avoid repeating operations.",
    }
}
