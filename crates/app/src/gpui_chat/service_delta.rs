//! Compare observations, never infer failure from a missing row or a reused PID.
use super::*;
use crate::resources::{Observed, Snapshot};
use std::collections::HashMap;

fn resource_key(item: &Observed) -> (&str, &str, &str) {
    (&item.kind, &item.identity, &item.name)
}

fn comparable(item: &Observed) -> bool {
    !item.identity.is_empty()
        && !item.name.is_empty()
        && !matches!(item.kind.as_str(), "进程" | "process" | "unknown" | "")
        && !matches!(item.display_state(), "unknown" | "")
}

fn changes(last: &Snapshot, now: &Snapshot) -> HashMap<usize, String> {
    let mut result = HashMap::new();
    if last.server != now.server || last.label != now.label {
        return result;
    }
    let mut seen = HashMap::new();
    for row in last.items.iter().filter(|r| comparable(r)) {
        seen.entry(resource_key(row))
            .and_modify(|s| *s = None)
            .or_insert(Some(row.display_state()));
    }
    let mut current = HashMap::new();
    for (i, item) in now.items.iter().enumerate().filter(|(_, r)| comparable(r)) {
        current
            .entry(resource_key(item))
            .and_modify(|v| *v = None)
            .or_insert(Some(i));
    }
    for (key, index) in current {
        let (Some(i), Some(Some(old))) = (index, seen.get(&key)) else {
            continue;
        };
        if *old != now.items[i].display_state() {
            result.insert(i, (*old).to_owned());
        }
    }
    result
}
impl timeline::Timeline<'_> {
    pub(super) fn changed_services(&self, now: &Snapshot) -> HashMap<usize, String> {
        let messages = self.app.render_messages.borrow();
        // Prefer the last completed observation from a previous reply in this task.
        for m in messages.iter().take(self.index).rev() {
            if m.streaming || m.service_cards.is_empty() {
                continue;
            }
            if let Some(old) = m
                .steps
                .iter()
                .rev()
                .filter_map(|s| m.service_cards.get(&s.step_id))
                .find(|s| s.server == now.server)
            {
                return changes(old, now);
            }
        }
        HashMap::new()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_common::ids::ServerId;
    #[test]
    fn changed_only_with_an_unambiguous_resource_and_target() {
        let row = Observed {
            name: "custom-worker".into(),
            kind: "unit".into(),
            identity: "node-15".into(),
            state: "failed".into(),
            evidence: String::new(),
            ..Default::default()
        };
        let old = Snapshot {
            docker_only: false,
            server: ServerId::new(),
            label: "test".into(),
            count: 1,
            items: vec![row],
            partial: false,
        };
        let mut now = old.clone();
        now.items[0].state = "running".into();
        assert_eq!(changes(&old, &now)[&0], "failed");
        let mut other = now.clone();
        other.server = ServerId::new();
        assert!(changes(&old, &other).is_empty());
        other = now.clone();
        other.items[0].identity = "node-27".into();
        assert!(changes(&old, &other).is_empty());
        other = now.clone();
        other.items.clear();
        other.partial = true;
        assert!(changes(&old, &other).is_empty());
        now.items.push(now.items[0].clone());
        assert!(changes(&old, &now).is_empty());
    }
}
