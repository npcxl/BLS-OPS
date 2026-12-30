//! Inline results follow the current user's request. All observations remain in
//! the transcript for the inspector, including when no card is shown.
use super::*;
use crate::resources::Snapshot;
use gpui::Div;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Presentation {
    pub deployment: bool,
    pub service: Option<String>,
    rows: Vec<usize>,
}

impl Presentation {
    pub(super) fn compute(
        request: &str,
        id: MessageId,
        steps: &[AgentToolStep],
        service_cards: &std::collections::HashMap<rust_ops_common::ids::ToolCallId, Snapshot>,
        history_cards: &[Snapshot],
    ) -> Self {
        let mut view = Self {
            // A request may end at a version check without a deployment.
            deployment: steps
                .iter()
                .any(|s| s.context.as_ref().is_some_and(|c| c.deployment.is_some())),
            ..Default::default()
        };
        for step in steps.iter().rev() {
            let Some(data) = service_cards.get(&step.step_id) else {
                continue;
            };
            if let Some(rows) = request_rows(request, data) {
                view.service = Some(step.step_id.to_string());
                view.rows = rows;
                return view;
            }
        }
        for (i, snapshot) in history_cards.iter().enumerate().rev() {
            if let Some(rows) = request_rows(request, snapshot) {
                view.service = Some(format!("archive-{id}-{i}"));
                view.rows = rows;
                break;
            }
        }
        view
    }
}

// Keep original row indices. The inspector and every action resolve these
// against the unfiltered snapshot, even when one named service was requested.
fn request_rows(prompt: &str, data: &Snapshot) -> Option<Vec<usize>> {
    use regex::Regex;
    use std::sync::LazyLock;
    static NO_CARD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"不要卡片|不要显示|别展示|不需要卡片|只要文字|不要列表|no cards|text only")
            .unwrap()
    });
    static IGNORE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"不看|(?:不用|不要|无需|不需要|别)(?:查|看|列|展|显)|do not show|don't show")
            .unwrap()
    });
    static QUERY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"查看|查询|显示|看看|看下|看一下|列出|列一下|检查|展示|哪些|是否运行|什么状态|运行情况|状态如何|状态怎么样|\b(show|list|inspect|status|check)\b").unwrap()
    });
    static LIST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?:服务|容器)(?:列表|清单|卡片)|(?:全部|所有)(?:的)?(?:托管|运行中|系统|docker|的|\s)*(?:服务(?:[^器]|$)|容器)|all (?:docker )?(?:services|containers)").unwrap()
    });
    static STATUS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:服务|容器|运行|健康)状态|(?:service|container) status").unwrap()
    });
    static DETAIL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"日志|的\s*git|代码|端口|磁盘|内存|占用|报错|排查|修复|升级|重启|更新|异常原因|\b(logs?|disk|restart|troubleshoot)\b").unwrap()
    });
    static GENERAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?:查看|查询|看看|看下|看一下|检查|展示|显示|有哪些|列出|列一下|服务器上?的?|^)(?:当前|所有|全部|运行中|系统|托管|的|一下|\s)*(?:(?:docker|systemd)\s*)?(?:服务|容器)(?:的?状态|运行情况|有哪些)?[吧呢？?]?$|\b(?:services|containers|docker|docker ps)$").unwrap()
    });
    let text = prompt.to_ascii_lowercase();
    if text.is_empty() || NO_CARD.is_match(&text) {
        return None;
    }
    let delivery = rust_ops_agent::delivery::requested(&text);
    for part in text
        .split(['。', '，', ',', '；', ';', '\n'])
        .map(str::trim)
    {
        if IGNORE.is_match(part) {
            continue;
        }
        let list = LIST.is_match(part);
        let explicit = list || STATUS.is_match(part);
        if !explicit && (!QUERY.is_match(part) || delivery || DETAIL.is_match(part)) {
            continue;
        }
        let docker =
            (part.contains("docker") || part.contains("容器") || part.contains("containers"))
                && !part.contains("systemd");
        if data.docker_only && !docker && list {
            continue;
        }
        let mut named = Vec::new();
        let mut containers = Vec::new();
        for (i, row) in data.items.iter().enumerate() {
            if docker && !data.docker_only {
                if !row.kind.eq_ignore_ascii_case("docker") && row.kind != "container" {
                    continue;
                }
                containers.push(i);
            }
            if list {
                continue;
            }
            let name = row.name.to_ascii_lowercase();
            let short = name.strip_suffix(".service").unwrap_or(&name);
            let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
            if !short.is_empty()
                && part.match_indices(short).any(|(at, _)| {
                    let tail = &part[at + short.len()..];
                    !part[..at].ends_with(word)
                        && !tail
                            .strip_prefix(".service")
                            .unwrap_or(tail)
                            .starts_with(word)
                })
            {
                named.push(i)
            }
        }
        if !named.is_empty() {
            return Some(named);
        }
        if list || GENERAL.is_match(part) {
            if docker && !data.docker_only && containers.is_empty() {
                continue;
            }
            return Some(containers);
        }
    }
    None
}

impl timeline::Timeline<'_> {
    pub(super) fn presentation(&self) -> &Presentation {
        &self.message.presentation
    }

    pub(super) fn requested_services(
        &self,
        view: &Presentation,
        key: String,
        snapshot: &Snapshot,
        history: bool,
    ) -> Div {
        if view.rows.is_empty() {
            return self.services(key, snapshot, history);
        }
        let l = self.lang;
        let mut card = self.result_frame(
            Icon::Server,
            l.pick("服务状态", "Service status"),
            snapshot.label.clone(),
        );
        let expanded = self.app.workspace.expanded_services.contains(&key);
        let total = view.rows.len();
        for &i in view.rows.iter().take(if expanded { total } else { 6 }) {
            let Some(row) = snapshot.items.get(i) else {
                continue;
            };
            card = card.child(self.service_row(
                ServiceSurface::Chat(&key),
                i,
                row,
                snapshot.server,
                history,
                None,
            ));
        }
        if total > 6 {
            let label = if expanded {
                l.pick("收起", "Show less").to_owned()
            } else if l == Language::En {
                format!("Show all {total} services")
            } else {
                format!("展开全部 {total} 项")
            };
            card = card.child(
                button(self.p, ButtonKind::Ghost)
                    .id(format!("expand-matches-{key}"))
                    .child(label)
                    .on_click(self.expand_card(key)),
            );
        }
        card
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::Observed;
    #[test]
    fn large_inventories_keep_the_original_remote_identity() {
        let data = Snapshot {
            docker_only: false,
            server: rust_ops_common::ids::ServerId::new(),
            label: "fixture".into(),
            partial: false,
            count: 100,
            items: (0..100)
                .map(|i| Observed {
                    name: format!("zephyr-{i}.service"),
                    kind: "systemd".into(),
                    identity: format!("observed-{i}"),
                    ..Default::default()
                })
                .collect(),
        };
        let rows = request_rows("查看 zephyr-9 和 zephyr-99 服务状态", &data).unwrap();
        assert_eq!(rows, vec![9, 99]);
        assert_eq!(data.items[rows[1]].identity, "observed-99");
        assert_eq!(request_rows("查看所有服务", &data), Some(vec![]));
    }

    #[test]
    fn service_requests_keep_observed_indices_and_never_promote_background_probes() {
        let data = Snapshot {
            docker_only: false,
            server: rust_ops_common::ids::ServerId::new(),
            label: "dev".into(),
            partial: false,
            count: 3,
            items: [
                ("web", "Docker"),
                ("weblog", "Docker"),
                ("maple-sync.service", "systemd"),
            ]
            .map(|(name, kind)| Observed {
                name: name.into(),
                kind: kind.into(),
                ..Default::default()
            })
            .into(),
        };
        for prompt in [
            "查看ops服务的git，然后重新打包部署",
            "部署 web 服务",
            "检查服务器磁盘占用",
            "排查服务异常",
            "查看不存在的星云服务",
            "查看所有服务器",
            "查看 ops 服务的 git 状态再部署",
            "重启服务",
            "不用查看所有服务",
            "看看 web 的日志",
            "",
        ] {
            assert_eq!(request_rows(prompt, &data), None, "{prompt}");
        }
        assert_eq!(request_rows("查看所有服务", &data), Some(vec![]));
        assert_eq!(request_rows("查看服务器上有哪些服务", &data), Some(vec![]));
        assert_eq!(
            request_rows("检查服务器当前运行的所有托管服务", &data),
            Some(vec![])
        );
        assert_eq!(request_rows("查看所有docker服务", &data), Some(vec![0, 1]));
        assert_eq!(
            request_rows("帮我看看 maple-sync 服务", &data),
            Some(vec![2])
        );
        assert_eq!(request_rows("show web status", &data), Some(vec![0]));
        assert_eq!(
            request_rows("更新代码并部署，查看 web 服务状态", &data),
            Some(vec![0])
        );
    }
}
