//! User-initiated previews. Only discovered entries on an enabled, in-scope
//! connection may be read. Writes and ambiguous tools stay in the Agent flow.
use super::*;

pub async fn preview_capability(
    db: &AppDb,
    id: &str,
    method: &str,
    target: &str,
    args: Value,
    server_id: Option<&str>,
    workspace_id: Option<&str>,
) -> Result<Value> {
    let config = load_config(db, id)?;
    if !config.enabled
        || config.status != "connected"
        || !binding_allows(&config.binding, server_id, workspace_id)
    {
        return Err(anyhow!("MCP connection unavailable in this workspace"));
    }
    if !args.is_object() || serde_json::to_vec(&args)?.len() > 64 * 1024 {
        return Err(anyhow!("Expected a JSON object of at most 64 KiB"));
    }
    let params = match method {
        "resources/read" if config.resources.iter().any(|item| item.uri == target) => {
            json!({"uri":target})
        }
        "prompts/get" if config.prompts.iter().any(|item| item.name == target) => {
            if !args.as_object().unwrap().values().all(Value::is_string) {
                return Err(anyhow!("Prompt arguments must be strings"));
            }
            json!({"name":target,"arguments":args})
        }
        "tools/call"
            if config.tools.iter().any(|tool| {
                tool.name == target && tool.enabled && tool.effect() == McpEffect::DeclaredReadOnly
            }) =>
        {
            json!({"name":target,"arguments":args})
        }
        _ => {
            return Err(anyhow!(
                "Entry unavailable or requires the Agent approval flow"
            ))
        }
    };
    let output = session(
        &config,
        |_| vec![(method.to_owned(), params.clone())],
        TOOL_TIMEOUT,
    )
    .await?;
    let result = output
        .results
        .into_iter()
        .find(|(key, _)| key == method)
        .ok_or_else(|| anyhow!("No MCP result"))?
        .1
        .map_err(|err| anyhow!(err))?;
    if serde_json::to_vec(&result)?.len() > 8 * 1024 * 1024 {
        return Err(anyhow!("Preview exceeds 8 MiB"));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_scope_needs_both_ids() {
        let mut scope = McpScope {
            scope: "onlyWorkspace".into(),
            server_id: Some("a".into()),
            workspace_id: Some("w".into()),
        };
        assert!(binding_allows(&scope, Some("a"), Some("w")));
        assert!(!binding_allows(&scope, Some("b"), Some("w")));
        assert!(!binding_allows(&scope, Some("a"), None));
        scope.scope = "onlyServer".into();
        assert!(binding_allows(&scope, Some("a"), None));
        assert!(!binding_allows(&scope, None, Some("w")));
    }
}
