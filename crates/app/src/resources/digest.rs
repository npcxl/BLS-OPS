//! Keep the local service inventory separate from the evidence sent to the model.
use super::{Observed, Snapshot};
use rust_ops_agent::ToolOutcome;
use serde_json::json;
use std::collections::BTreeMap;

impl Observed {
    /// The inventory command emits ID, name, state, image and status, in order.
    /// Archived free text and unrelated evidence cannot establish an image.
    pub(crate) fn container_image(&self) -> Option<&str> {
        if self.identity.is_empty()
            || !(self.kind.eq_ignore_ascii_case("docker") || self.kind == "container")
        {
            return None;
        }
        let mut fields = self.evidence.split_whitespace();
        if fields.next()? != self.identity
            || fields.next()? != self.name
            || fields.next()? != self.state
        {
            return None;
        }
        fields.next()
    }

    pub(crate) fn attention(&self) -> bool {
        matches!(
            self.state.as_str(),
            "failed" | "restarting" | "dead" | "unhealthy" | "error"
        ) || (self.kind.eq_ignore_ascii_case("docker") && self.evidence.contains("(unhealthy)"))
    }

    pub(crate) fn stopped(&self) -> bool {
        self.state == "stopped" || (self.state == "exited" && self.kind != "systemd")
    }

    pub(crate) fn display_state(&self) -> &str {
        if self.state == "running" && self.attention() {
            "unhealthy"
        } else if self.kind == "systemd" && self.state == "exited" {
            "active (exited)"
        } else {
            &self.state
        }
    }

    /// Strip repeated keys and column padding only for output from the typed collector.
    pub(crate) fn description(&self) -> String {
        if self.identity.is_empty() {
            return self.evidence.lines().next().unwrap_or_default().to_owned();
        }
        let fields: Vec<_> = self.evidence.split_whitespace().collect();
        let skip = match self.kind.as_str() {
            "systemd" if fields.first() == Some(&self.identity.as_str()) => 4,
            "Docker" | "docker" | "container"
                if fields.first() == Some(&self.identity.as_str()) =>
            {
                3
            }
            "进程" => return format!("PID {}", self.identity),
            _ => 0,
        };
        fields.get(skip..).unwrap_or_default().join(" ")
    }
}

impl Snapshot {
    pub(super) fn outcome(&self) -> anyhow::Result<ToolOutcome> {
        let mut groups = BTreeMap::<&str, BTreeMap<&str, usize>>::new();
        let mut notable = Vec::new();
        let mut bytes = 0;
        let mut omitted = 0;
        for row in &self.items {
            *groups
                .entry(&row.kind)
                .or_default()
                .entry(row.display_state())
                .or_default() += 1;
            if !row.attention() && !row.stopped() && row.kind != "Docker" && self.items.len() > 12 {
                continue;
            }
            let sample = json!([row.kind, row.name, row.display_state(), row.description()]);
            let size = sample.to_string().len();
            if bytes + size > 6000 {
                omitted += 1;
                continue;
            }
            bytes += size;
            notable.push(sample);
        }
        let report = json!({
            "scope":if self.docker_only{"docker"}else{"services"},"observed":self.count,"partial":self.partial,"counts":groups,
            "details":notable,"omitted_details":omitted,
            "display":"仅用户明确要求看服务时才显示清单，不要假设有卡片。details 仅是重点行，按类型、名称、状态、描述排列。仅补充关键异常、影响或下一步，不要复述表格、逐条清单或为了重复统计再执行同一检查。需要核实细节时继续调查。"
        });
        let mut outcome = ToolOutcome::success(report.to_string());
        outcome.service_card = Some(serde_json::to_string(self)?);
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::build_snapshot;
    use rust_ops_common::ids::ServerId;

    #[test]
    fn image_is_bound_to_the_collected_container() {
        let raw = format!("::containers\n{:064x}\tgateway\trunning\tregistry.local/nginx:stable\tUp 2 hours\t80/tcp", 4);
        let mut snapshot = build_snapshot(ServerId::new(), "dev".into(), &raw, false).unwrap();
        let item = &mut snapshot.items[0];
        assert_eq!(item.container_image(), Some("registry.local/nginx:stable"));
        item.identity = "unrelated".into();
        assert_eq!(item.container_image(), None);
    }

    #[test]
    fn complete_card_and_small_prompt_share_one_inspection() -> anyhow::Result<()> {
        let mut raw = (0..217)
            .map(|i| format!("demo-{i}.service     loaded    active   running    Custom daemon"))
            .collect::<Vec<_>>()
            .join("\n");
        raw.push_str("\ncustom.service loaded failed failed Custom daemon\n::containers\n");
        for i in 0..9 {
            let state = if i < 3 { "exited" } else { "running" };
            raw.push_str(&format!("{i:064x}\tbox-{i}\t{state}\tapp:v1\tstatus\n"));
        }
        let result = build_snapshot(ServerId::new(), "test".into(), &raw, false)?.outcome()?;
        let card: Snapshot = serde_json::from_str(&result.service_card.unwrap())?;
        assert_eq!(
            (card.count, card.items.len(), card.partial),
            (227, 227, false)
        );
        assert_eq!(card.items[0].name, "custom.service");
        assert_eq!(card.items[0].description(), "Custom daemon");
        assert!(card.items.iter().any(|r| r.name == "demo-216.service"));
        let prompt: serde_json::Value = serde_json::from_str(&result.content)?;
        assert_eq!(prompt["counts"]["Docker"]["exited"], 3);
        assert_eq!(prompt["counts"]["systemd"]["failed"], 1);
        assert!(!result.content.contains("demo-216.service"));
        assert!(result.content.len() < 3500);
        Ok(())
    }
}
