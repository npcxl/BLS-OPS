//! Host routing for one conversation. No implicit default on a cluster.
use super::ToolExecutor;
use rust_ops_ai::ToolCall;
use rust_ops_common::events::StepContext;
use serde_json::{json, Value};

pub(super) fn scope(schema: &mut Value, nodes: &[&str]) {
    for tool in schema.as_array_mut().into_iter().flatten() {
        let params = &mut tool["function"]["parameters"];
        params["properties"]["node"] = json!({
            "type":"string","enum": nodes,
            "description":"本次操作的唯一集群节点。按本轮节点表选择，不可省略。"
        });
        if !params["required"].is_array() {
            params["required"] = json!([]);
        }
        if let Some(required) = params["required"].as_array_mut() {
            required.push(json!("node"));
        }
    }
}

pub(super) fn route<'a>(
    root: &'a dyn ToolExecutor,
    call: &mut ToolCall,
) -> Option<(&'a dyn ToolExecutor, Option<StepContext>)> {
    if !root.cluster_mode() {
        return Some((root, None));
    }
    // External integrations, browser snapshots and local tools have their own
    // target scopes. Never reuse a single-host binding on behalf of a group.
    if matches!(
        call.name.as_str(),
        "search_local_tools" | "use_local_tool" | "browser_snapshot"
    ) {
        return None;
    }
    #[derive(serde::Deserialize)]
    struct Route {
        node: String,
    }
    // A typed parse also rejects duplicate node fields.
    let Route { node } = serde_json::from_str(&call.arguments).ok()?;
    let target = root.inspection_target(&node)?;
    let server = target.inspection_id()?;
    let mut params: Value = serde_json::from_str(&call.arguments).ok()?;
    params.as_object_mut()?.remove("node");
    call.arguments = params.to_string();
    Some((
        target,
        Some(StepContext {
            server,
            read_only: None,
            phase: None,
            deployment: None,
            skill_id: None,
            batch: 0,
        }),
    ))
}
