//! Display observed Kubernetes Services. Shell output is never an action target.
//! Only the original tool receipt can be opened from this view.
use super::*;
use rust_ops_common::ids::ToolCallId;

pub(super) fn requested(text: &str) -> bool {
    static CLUSTER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:k8s|kubernetes|kubectl|k3s|集群)").unwrap());
    static SERVICE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"服务(?:[^器]|$)|\b(?:services?|svc)\b").unwrap());
    static VIEW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"查看|查询|看下|看看|看一下|检查|展示|列出|列一下|显示|哪些|列表|清单|状态|\b(show|list|inspect|check|get|status)\b").unwrap()
    });
    let text = text.to_ascii_lowercase();
    CLUSTER.is_match(&text)
        && SERVICE.is_match(&text)
        && VIEW.is_match(&text)
        && !IGNORE.is_match(&text)
        && !NO_CARD.is_match(&text)
        && !rust_ops_agent::delivery::requested(&text)
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Row {
    name: String,
    kind: String,
    address: String,
    ports: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Inventory {
    pub(super) step: ToolCallId,
    rows: Vec<Row>,
    partial: bool,
    empty: bool,
}

const PREVIEW: usize = 5;
const MAX_ROWS: usize = 50;

fn table(stdout: &str) -> (Vec<Row>, bool) {
    let mut ns = None;
    let mut rows = vec![];
    let mut partial = false;
    for line in stdout.lines() {
        let fields: Vec<_> = line.split_whitespace().take(9).collect();
        let offset = usize::from(fields.first() == Some(&"NAMESPACE"));
        if fields.get(offset..offset + 5)
            == Some(&["NAME", "TYPE", "CLUSTER-IP", "EXTERNAL-IP", "PORT(S)"][..])
        {
            ns = Some(offset);
            continue;
        }
        let Some(offset) = ns else { continue };
        if fields.is_empty()
            || fields.first() == Some(&"NAME")
            || fields.first() == Some(&"NAMESPACE")
        {
            ns = None;
            continue;
        }
        let Some([name, kind, ip, external, ports, ..]) = fields.get(offset..) else {
            partial = true;
            continue;
        };
        if rows.len() == MAX_ROWS {
            return (rows, true);
        }
        if !matches!(
            *kind,
            "ClusterIP" | "NodePort" | "LoadBalancer" | "ExternalName"
        ) {
            partial = true;
            continue;
        }
        let name = name
            .strip_prefix("service/")
            .or_else(|| name.strip_prefix("svc/"))
            .unwrap_or(name);
        if name.is_empty() || name.contains('/') {
            partial = true;
            continue;
        }
        rows.push(Row {
            name: if offset == 1 {
                format!("{}/{name}", fields[0])
            } else {
                name.to_owned()
            },
            kind: kind.to_string(),
            address: if *external == "<none>" {
                ip.to_string()
            } else {
                format!("{ip} · {external}")
            },
            ports: ports.to_string(),
        });
    }
    (rows, partial)
}

impl Inventory {
    pub(super) fn from_steps(steps: &[AgentToolStep]) -> Option<Self> {
        static GET: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?:^|[\s/;|&])kubectl\s+[^;|&]*?\bget\s+").unwrap());
        static TARGET: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?:^|[\s,])(?:services?|svc|all)\b").unwrap());
        let mut fallback = None;
        for s in steps.iter().rev() {
            if s.tool != "run_command"
                || s.status != AgentToolStatus::Succeeded
                || s.context.is_none()
            {
                continue;
            }
            let Some(get) = GET.find(&s.summary) else {
                continue;
            };
            let command = &s.summary[get.end()..];
            let content = s.output.replace("\r\n", "\n");
            let Some((meta, body)) = content.split_once("--- stdout ---\n") else {
                continue;
            };
            if !meta.lines().any(|l| l == "exit_code: 0") {
                continue;
            }
            let (stdout, stderr) = body.split_once("\n--- stderr ---").unwrap_or((body, ""));
            let (rows, partial) = table(stdout);
            let target = TARGET.is_match(command.split([';', '|', '&']).next().unwrap_or_default());
            if rows.is_empty() && !target {
                continue;
            }
            let partial =
                partial || meta.contains("truncated: true") || !body.contains("\n--- stderr ---");
            let empty = rows.is_empty()
                && !partial
                && [stdout, stderr]
                    .iter()
                    .any(|s| s.trim().starts_with("No resources found"));
            let data = Self {
                step: s.step_id,
                rows,
                partial,
                empty,
            };
            if !data.rows.is_empty() || empty {
                return Some(data);
            }
            fallback.get_or_insert(data);
        }
        fallback
    }

    pub(super) fn render(&self, t: &timeline::Timeline<'_>, step: &AgentToolStep) -> Div {
        let p = t.p;
        let l = t.lang;
        let key = format!("k8s-{}", self.step);
        let expanded = t.app.workspace.expanded_services.contains(&key);
        let host = step
            .context
            .as_ref()
            .and_then(|ctx| t.app.servers.iter().find(|s| s.id == ctx.server))
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let line = || {
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .px(px(9.))
                .py(px(5.))
        };
        let muted = || {
            div()
                .min_w_0()
                .truncate()
                .text_size(p.text(12.))
                .text_color(p.fg_muted)
        };
        let mut card = services::frame(p).child(
            line()
                .child(Icon::Kubernetes.symbol(22., p.ai))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(l.pick("Kubernetes 服务", "Kubernetes services")),
                )
                .child(muted().flex_1().child(host))
                .child(t.details_link(step, l.pick("执行记录", "Output"))),
        );
        if self.rows.is_empty() {
            let reason = if self.empty {
                l.pick(
                    "当前查询范围内未找到资源",
                    "No resources found in this scope",
                )
            } else {
                l.pick(
                    "未提取到完整服务列表，查看执行记录获取原始结果",
                    "No service table available. Open the command output for details.",
                )
            };
            return card.child(line().child(muted().child(reason)));
        }
        for row in self
            .rows
            .iter()
            .take(if expanded { MAX_ROWS } else { PREVIEW })
        {
            card = card.child(
                line()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(row.name.clone()),
                            )
                            .child(muted().child(format!("{} · {}", row.kind, row.address))),
                    )
                    .child(muted().max_w(relative(0.46)).child(row.ports.clone())),
            );
        }
        if self.rows.len() > PREVIEW {
            let label = if expanded {
                l.pick("收起", "Collapse").to_owned()
            } else {
                format!(
                    "{} {}",
                    l.pick("展开其余", "Show more"),
                    self.rows.len() - PREVIEW
                )
            };
            card = card.child(
                button(p, ButtonKind::Ghost)
                    .id(key.clone())
                    .child(label)
                    .on_click(t.expand_card(key)),
            );
        }
        if self.partial {
            card = card
                .child(line().child(muted().child(l.pick("仅展示部分结果", "Partial results"))));
        }
        card
    }
}

#[cfg(test)]
mod tests;
