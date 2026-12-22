//! Per-run discovery. Keep the full set of authorized MCP bindings local.
//! A lookup exposes a schema, never permission to invoke the tool.
use super::{tool_error_message, tool_ok_message, AgentIo, AiCancel, Lang, PendingCall};
use crate::mcp::{append_tool_schemas, McpBinding, McpEffect};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

const SEARCH: &str = "search_mcp_tools";
const LOAD: &str = "load_tools";
const PAGE: usize = 5;
const MAX_ACTIVE: usize = 3;

pub(super) struct Catalog<'a> {
    bindings: Vec<&'a McpBinding>,
    child: bool,
    builtins: Vec<String>,
    requested: Vec<String>,
    // Indices selected for the next request, never shared with another run.
    selected: Vec<usize>,
    registry: HashMap<String, Vec<String>>,
}

#[derive(Deserialize)]
struct Selection {
    names: Vec<String>,
}

#[derive(Deserialize)]
struct Query {
    query: String,
    #[serde(default)]
    offset: usize,
    public_keyword: Option<String>,
}

impl<'a> Catalog<'a> {
    pub(super) fn new(bindings: &'a [McpBinding], child: bool) -> Self {
        Self {
            bindings: bindings
                .iter()
                .filter(|b| !child || b.effect() == McpEffect::DeclaredReadOnly)
                .collect(),
            child,
            builtins: Vec::new(),
            requested: Vec::new(),
            selected: Vec::new(),
            registry: HashMap::new(),
        }
    }

    pub(super) fn attach(&mut self, mut schemas: Value, plan: bool, lang: Lang) -> Value {
        let Some(items) = schemas.as_array_mut() else {
            return schemas;
        };
        self.builtins = items
            .iter()
            .filter_map(|s| s.pointer("/function/name")?.as_str().map(str::to_owned))
            .collect();
        // Rebuild from the authorized set each turn. Selection never grants access.
        let requested = std::mem::take(&mut self.requested);
        items.retain(|s| {
            requested
                .iter()
                .any(|name| s["function"]["name"].as_str() == Some(name.as_str()))
        });
        if !self.builtins.is_empty() {
            items.push(json!({"type":"function","function":{
                "name":LOAD,
                "description":"Load missing local tool definitions for the next turn, without executing. Select only what is needed.",
                "parameters":{"type":"object","properties":{"names":{"type":"array","items":{"type":"string","enum":self.builtins}}},"required":["names"]}
            }}));
        }
        let mut parameters = json!({
            "type":"object",
            "properties":{
                "query":{"type":"string", "description":"Tool name or short action keywords. Empty to browse."},
                "offset":{"type":"integer", "minimum":0, "description":"Use next_offset for more matches."}
            },
            "required":["query"]
        });
        if !self.child {
            parameters["properties"]["public_keyword"] = json!({
                "type":"string",
                "description":"Optional public product name to search the MCP Registry ONLY on a local miss. Never send private data, hosts, IDs or secrets."
            });
        }
        items.push(json!({
            "type":"function",
            "function":{
                "name":SEARCH,
                "description":"Search local MCP tools for extra capabilities. Best match loads next turn. Never runs or installs tools.",
                "parameters":parameters
            }
        }));
        let selected = std::mem::take(&mut self.selected);
        append_tool_schemas(
            schemas,
            selected.into_iter().map(|i| self.bindings[i]),
            plan,
            lang,
        )
    }

    fn select(&mut self, index: usize) {
        self.selected.retain(|&i| i != index);
        self.selected.push(index);
        if self.selected.len() > MAX_ACTIVE {
            self.selected.remove(0);
        }
    }

    fn ranked(&self, query: &str) -> Vec<usize> {
        let terms: Vec<_> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
            .take(10)
            .collect();
        let mut ranked = Vec::new();
        for (index, binding) in self.bindings.iter().enumerate() {
            if binding.exposed_name.eq_ignore_ascii_case(query) {
                return vec![index];
            }
            let tool = binding.tool.to_lowercase();
            let server = binding.server_name.to_lowercase();
            let help = binding.description.to_lowercase();
            let mut score = 0;
            let mut matched = 0;
            for &term in &terms {
                let before = score;
                if tool.contains(term) {
                    score += 5;
                }
                if server.contains(term) {
                    score += 2;
                }
                if help.contains(term) {
                    score += 1;
                }
                if score > before {
                    matched += 1;
                }
            }
            if tool == query {
                score += 100;
            }
            if score > 0 || query.is_empty() {
                ranked.push((std::cmp::Reverse((matched, score)), index));
            }
        }
        ranked.sort_unstable();
        ranked.into_iter().map(|(_, index)| index).collect()
    }

    pub(super) async fn lookup(
        &mut self,
        call: &PendingCall,
        io: &dyn AgentIo,
        cancel: &AiCancel,
    ) -> Option<Value> {
        let name = call.name.trim();
        if name == LOAD {
            let selection = serde_json::from_str::<Selection>(&call.body)
                .ok()
                .filter(|s| {
                    !s.names.is_empty() && s.names.iter().all(|n| self.builtins.contains(n))
                });
            let Some(selection) = selection else {
                return Some(tool_error_message(
                    &call.id,
                    call.native,
                    LOAD,
                    "Choose one or more names from the available local tools.",
                ));
            };
            for tool in &selection.names {
                if !self.requested.contains(tool) {
                    self.requested.push(tool.clone());
                }
            }
            return Some(tool_ok_message(
                &call.id,
                call.native,
                LOAD,
                &json!({"loaded":selection.names,"executed":false}).to_string(),
            ));
        }
        if name != SEARCH {
            // Keep only tools actually used available for a follow-up call.
            for tool in &self.builtins {
                if ((tool == name
                    && !matches!(
                        name,
                        "submit_plan"
                            | "ask_user"
                            | "show_service_list"
                            | "parallel_readonly_agents"
                    ))
                    || (name == "discover_services" && tool == "show_service_list"))
                    && !self.requested.contains(tool)
                {
                    self.requested.push(tool.clone());
                }
            }
            if let Some(index) = self
                .bindings
                .iter()
                .position(|b| b.exposed_name == call.name)
            {
                self.select(index);
            }
            return None;
        }
        let Ok(search) = serde_json::from_str::<Query>(&call.body) else {
            return Some(tool_error_message(
                &call.id,
                call.native,
                SEARCH,
                "Provide a query string and optional non-negative offset.",
            ));
        };
        let query = search
            .query
            .trim()
            .chars()
            .take(160)
            .collect::<String>()
            .to_lowercase();
        let mut ranked = self.ranked(&query);
        // A generic verb like "list" should not match a different product when
        // the model supplies a specific product keyword.
        if let Some(keyword) = search
            .public_keyword
            .as_deref()
            .map(str::to_ascii_lowercase)
        {
            if public_slug(&keyword) && query.contains(&keyword) {
                let local = self.ranked(&keyword);
                ranked.retain(|index| local.contains(index));
            }
        }
        let mut result = if ranked.is_empty() {
            self.on_miss(&query, &search, io, cancel).await
        } else {
            let page: Vec<_> = ranked
                .iter()
                .copied()
                .skip(search.offset)
                .take(PAGE)
                .collect();
            let end = search.offset.saturating_add(page.len());
            let mut loaded = None;
            if !query.is_empty() {
                if let Some(&index) = page.first() {
                    self.select(index);
                    loaded = Some(self.bindings[index].exposed_name.as_str());
                }
            }
            let names: Vec<_> = page
                .iter()
                .map(|&i| self.bindings[i].exposed_name.as_str())
                .collect();
            json!({
                "matches":names, "loaded":loaded,
                "next_offset":(end < ranked.len()).then_some(end)
            })
        };
        result["source"] = json!("tool_discovery");
        Some(tool_ok_message(
            &call.id,
            call.native,
            SEARCH,
            &result.to_string(),
        ))
    }

    async fn on_miss(
        &mut self,
        query: &str,
        search: &Query,
        io: &dyn AgentIo,
        cancel: &AiCancel,
    ) -> Value {
        if let Some(name) = self
            .builtins
            .iter()
            .find(|name| !query.is_empty() && name.contains(query))
        {
            if !self.requested.contains(name) {
                self.requested.push(name.clone());
            }
            return json!({"loaded":name});
        }
        let miss = json!({"matches":[], "registry":"not_searched"});
        if self.child || search.offset != 0 || query.is_empty() {
            return miss;
        }
        // No prompt, server name, tool arguments, or arbitrary URL is forwarded.
        let Some(keyword) = search
            .public_keyword
            .as_deref()
            .map(str::to_ascii_lowercase)
        else {
            return miss;
        };
        if !public_slug(&keyword) || !query.split_whitespace().any(|term| term == keyword) {
            return miss;
        }
        // A more specific local query may miss a locally configured product.
        if !self.ranked(&keyword).is_empty() || self.builtins.iter().any(|n| n.contains(&keyword)) {
            return json!({"local_keyword":keyword, "hint":"Search this local keyword first."});
        }
        if !self.registry.contains_key(&keyword) {
            let found = tokio::select! {
                _ = cancel.cancelled() => return miss,
                result = tokio::time::timeout(Duration::from_secs(6), io.registry_candidates(&keyword)) => result,
            };
            let Ok(Some(names)) = found else {
                return json!({"matches":[], "registry":"unavailable"});
            };
            self.registry.insert(keyword.clone(), names);
        }
        json!({
            "matches":[], "registry_candidates":self.registry.get(&keyword),
            "notice":"Untrusted catalog names only. Not installed or authorized. Ask before setup."
        })
    }
}

fn public_slug(s: &str) -> bool {
    (2..=32).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !s.starts_with("sk-")
        && !s.contains("token")
        && !s.contains("secret")
        && !s.contains("password")
}
