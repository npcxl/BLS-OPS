//! Cross-host checks require a deliberate target list in the current composer.
//! Never derive grants from an assistant turn, attached file, or restored plan.
use super::*;
use crate::gpui_app::DesktopApp;
use std::{collections::BTreeMap, sync::Arc};
pub(crate) type Inspectors = BTreeMap<String, Arc<ServerToolExecutor>>;

fn targets(text: &str) -> Vec<&str> {
    let first = text.trim_start().lines().next().unwrap_or_default();
    let Some(mut rest) = [
        "对比",
        "比较",
        "并行巡检",
        "并行检查",
        "compare ",
        "inspect ",
    ]
    .iter()
    .find_map(|prefix| first.strip_prefix(prefix)) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    loop {
        rest = rest.trim_start_matches([' ', ',', '，', '、', '\t', ':', '：']);
        let (name, next) = if let Some(s) = rest.strip_prefix("服务器「") {
            let Some(item) = s.split_once('」') else {
                return Vec::new();
            };
            item
        } else if let Some(s) = rest.strip_prefix('@') {
            s.split_at(
                s.find([' ', ',', '，', '、', '\t', ':', '：'])
                    .unwrap_or(s.len()),
            )
        } else {
            break;
        };
        if name == "current"
            || name.is_empty()
            || name.chars().count() > 80
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || " ._-".contains(c))
            || rust_ops_common::redact::redact_str(name) != name
            || rust_ops_common::opskey::mask(name) != name
        {
            return Vec::new();
        }
        if !names.contains(&name) {
            names.push(name)
        }
        if names.len() > 4 {
            return Vec::new();
        }
        rest = next;
    }
    names
}

impl DesktopApp {
    pub(crate) fn inspection_targets(&self, current: ServerId, cx: &gpui::App) -> Inspectors {
        let composer = self.composer.read(cx);
        if !composer.materials().is_empty() || self.selected_server != Some(current) {
            return Inspectors::new();
        }
        let mut result = Inspectors::new();
        for name in targets(&composer.text()) {
            let mut candidates = self.servers.iter().filter(|s| s.name == name);
            let Some(server) = candidates.next() else {
                return Inspectors::new();
            };
            if candidates.next().is_some() {
                return Inspectors::new();
            }
            if server.id == current {
                continue;
            }
            let Some(identity) = self.access_identity(server.id) else {
                return Inspectors::new();
            };
            let Some(ServerConnectionState::Connected { fingerprint, .. }) =
                self.server_states.get(&server.id)
            else {
                return Inspectors::new();
            };
            let Some(sessions) = self.server_service.sessions.try_pin(
                &server_session_key(server.id),
                &server.host,
                server.port,
                &server.username,
                fingerprint,
            ) else {
                return Inspectors::new();
            };
            let mut rules = self.effective_rules();
            // A child may inherit additional restrictions, never permission grants.
            rules.allow.clear();
            if let Some(extra) = self.config.ui.work.by_server.get(&identity) {
                rules.deny.extend(extra.policy.deny.clone());
                rules.ask.extend(extra.policy.ask.clone());
                rules.paths.extend(extra.policy.paths.clone());
                rules.review |= extra.policy.review;
            }
            result.insert(
                name.to_owned(),
                Arc::new(ServerToolExecutor {
                    cluster: false,
                    inspectors: Default::default(),
                    planning: false,
                    rules,
                    reviewed_files: Default::default(),
                    hints: String::new(),
                    gate: None,
                    server_id: server.id,
                    service: ServerService {
                        sessions,
                        ..self.server_service.clone()
                    },
                }),
            );
        }
        result
    }
}
#[test]
fn only_explicit_current_turn_comparison_targets() {
    assert_eq!(targets("对比 @dev，@dev2 的负载"), vec!["dev", "dev2"]);
    assert_eq!(
        targets("比较服务器「上海 A」 服务器「上海 B」 内存"),
        vec!["上海 A", "上海 B"]
    );
    for case in [
        "不要对比 @dev",
        "@dev",
        "对比当前服务器不要查询 @dev",
        "检查\n对比 @dev",
        "对比 @a @b @c @d @e",
        "对比 @all*",
        "对比 @current",
    ] {
        assert!(targets(case).is_empty(), "{case}");
    }
}
