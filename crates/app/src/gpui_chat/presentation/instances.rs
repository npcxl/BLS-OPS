//! A scoped card is a view of typed inventory rows, never of shell text or a model reply.
use super::{AgentToolStep, MessageId, Snapshot, IGNORE, NO_CARD};
use crate::resources::Observed;
use regex::Regex;
use rust_ops_common::ids::ToolCallId;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gpui_chat) struct Instances {
    pub key: String,
    pub data: Snapshot,
    pub history: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Scope {
    Host,
    Docker,
    Both,
}

pub(super) fn requested(text: &str) -> Option<Scope> {
    static PRODUCT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:^|[^a-z0-9_.-])nginx(?:$|[^a-z0-9_.-])").unwrap());
    static STATUS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"状态|运行情况|在跑|是否运行|几个|多少个|列表|清单|卡片|有哪些|哪些|列出|展示|\b(?:list|status|running|instances)\b").unwrap()
    });
    static VIEW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"查看|看看|查询|看下|看一下|看一眼|检查|显示|列一下|\b(?:show|inspect|check)\b")
            .unwrap()
    });
    static OTHER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"日志|配置|站点|报错|排查|异常原因|修复|升级|重启|停止|更新|证书|内存|磁盘|\b(?:logs?|config|sites?|restart|stop|troubleshoot)\b").unwrap()
    });
    if !text.contains("nginx") || NO_CARD.is_match(text) {
        return None;
    }
    let delivery = rust_ops_agent::delivery::requested(text);
    for part in text
        .split(['。', '，', ',', '；', ';', '\n'])
        .map(|s| s.trim().trim_end_matches('.'))
    {
        if !PRODUCT.is_match(part) || IGNORE.is_match(part) || OTHER.is_match(part) {
            continue;
        }
        let explicit = STATUS.is_match(part);
        if (!explicit && (delivery || !VIEW.is_match(part)))
            || (delivery && rust_ops_agent::delivery::requested(part))
        {
            continue;
        }
        let docker = part.contains("docker") || part.contains("容器") || part.contains("container");
        let host = part.contains("宿主") || part.contains("systemd") || part.contains("host");
        return Some(match (host, docker) {
            (true, false) => Scope::Host,
            (false, true) => Scope::Docker,
            _ => Scope::Both,
        });
    }
    None
}

pub(super) fn container(item: &Observed) -> bool {
    item.kind.eq_ignore_ascii_case("docker")
        || matches!(item.kind.as_str(), "container" | "compose")
}

fn engine(value: &str) -> bool {
    matches!(
        value,
        "nginx" | "openresty" | "tengine" | "nginx-unprivileged"
    )
}

fn matches_instance(item: &Observed) -> bool {
    if item.kind == "nginx_instance" {
        return true;
    }
    let name = item.name.to_ascii_lowercase();
    if container(item) {
        // Match the image repository, not a registry, tag, mount, or health message.
        let image = item.container_image().unwrap_or_default();
        let repo = image
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .split([':', '@'])
            .next()
            .unwrap_or_default();
        return engine(&repo.to_ascii_lowercase())
            || engine(&name)
            || name
                .rsplit_once(['-', '_'])
                .is_some_and(|(_, part)| engine(part));
    }
    match item.kind.as_str() {
        "systemd" => {
            let unit = name.strip_suffix(".service").unwrap_or(&name);
            engine(unit.split('@').next().unwrap_or_default())
        }
        "进程" | "process" => engine(&name),
        _ => false,
    }
}

impl Instances {
    // Keep source keys in the selection key. A newer observation must not
    // silently point an open detail or action at a different container.
    pub(super) fn select(
        scope: Scope,
        id: MessageId,
        steps: &[AgentToolStep],
        cards: &HashMap<ToolCallId, Snapshot>,
        history: &[Snapshot],
    ) -> Option<(String, Self)> {
        let mut live = steps.iter().rev().filter_map(|s| {
            let snapshot = cards.get(&s.step_id)?;
            (scope != Scope::Host || !snapshot.docker_only).then_some((s.step_id, snapshot))
        });
        let (anchor, latest, archived) = if let Some((step, snapshot)) = live.next() {
            (step.to_string(), snapshot, false)
        } else {
            if !cards.is_empty() {
                return None;
            }
            let (i, snapshot) = history
                .iter()
                .enumerate()
                .rev()
                .find(|(_, s)| s.items.iter().any(matches_instance))?;
            (format!("archive-{id}-{i}"), snapshot, true)
        };
        let mut key = format!("instances-{scope:?}-{anchor}");
        let mut items = Vec::new();
        let mut partial = latest.partial || latest.items.len() < latest.count;
        if scope != Scope::Docker {
            let host = if latest.docker_only {
                live.find(|(_, s)| !s.docker_only && s.server == latest.server)
                    .map(|(source, s)| {
                        key.push_str(&format!("-{source}"));
                        s
                    })
            } else {
                Some(latest)
            };
            if let Some(host) = host {
                partial |= host.partial || host.items.len() < host.count;
                items.extend(
                    host.items
                        .iter()
                        .filter(|row| !container(row) && matches_instance(row))
                        .cloned(),
                );
            } else {
                partial = true;
            }
        }
        if scope != Scope::Host {
            // The latest complete Docker list supersedes all earlier container
            // observations, including containers that no longer exist.
            items.extend(
                latest
                    .items
                    .iter()
                    .filter(|row| container(row) && matches_instance(row))
                    .cloned(),
            );
        }
        if items.is_empty() {
            return None;
        }
        Some((
            anchor,
            Self {
                key,
                history: archived,
                data: Snapshot {
                    docker_only: scope == Scope::Docker,
                    server: latest.server,
                    label: latest.label.clone(),
                    partial,
                    count: items.len(),
                    items,
                },
            },
        ))
    }
}
