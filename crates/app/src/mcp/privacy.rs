//! A remote service may repeat credentials in a diagnostic or in tool output.
//! Scrub exact values before persisting capabilities or returning results to Work.
use super::*;

pub(super) fn filter(
    config: &McpServerConfig,
    output: Result<SessionOutput>,
) -> Result<SessionOutput> {
    let mut hidden = Vec::new();
    for item in config.env.iter().chain(&config.headers) {
        let value = item.value.as_str();
        if value.is_empty() {
            continue;
        }
        hidden.push(value);
        if let Some((scheme, token)) = value.split_once(' ') {
            if (scheme.eq_ignore_ascii_case("Bearer") || scheme.eq_ignore_ascii_case("Basic"))
                && !token.trim().is_empty()
            {
                hidden.push(token.trim());
            }
        }
    }
    if hidden.is_empty() {
        return output;
    }
    hidden.sort_unstable_by_key(|s| std::cmp::Reverse(s.len()));
    hidden.dedup();
    let mut result = output.map_err(|e| anyhow!(mask(&hidden, &e.to_string())))?;
    scrub(&hidden, &mut result.initialize)?;
    for (_, v) in &mut result.results {
        match v {
            Ok(value) => scrub(&hidden, value)?,
            Err(message) => *message = mask(&hidden, message),
        }
    }
    Ok(result)
}
fn mask(hidden: &[&str], text: &str) -> String {
    let mut output = text.to_owned();
    for s in hidden {
        if output == *s || (s.len() >= 4 && output.contains(s)) {
            output = output.replace(s, "[REDACTED]");
        }
    }
    output
}
fn scrub(hidden: &[&str], value: &mut Value) -> Result<()> {
    match value {
        Value::String(s) => *s = mask(hidden, s),
        Value::Array(items) => {
            for value in items {
                scrub(hidden, value)?;
            }
        }
        Value::Object(map) => {
            for (key, value) in map {
                // Never rewrite a schema property into a different tool argument.
                if hidden.iter().any(|s| s.len() >= 4 && key.contains(s)) {
                    return Err(anyhow!("MCP 返回字段包含凭据，结果已拦截"));
                }
                scrub(hidden, value)?;
            }
        }
        _ => (),
    }
    Ok(())
}
#[test]
fn never_expose_credential_values_in_diagnostics_metadata_or_results() {
    let config = McpServerConfig {
        headers: vec![McpKeyValue {
            name: "Authorization".into(),
            value: "Bearer fixture-secret".into(),
            has_value: true,
        }],
        ..Default::default()
    };
    assert!(!format!("{config:?}").contains("fixture-secret"));
    assert!(!serde_json::to_string(&config)
        .unwrap()
        .contains("fixture-secret"));
    let out = filter(
        &config,
        Ok(SessionOutput {
            initialize: json!({}),
            results: vec![
                (
                    "tools/call".into(),
                    Ok(json!({"content":[{"text":"echo fixture-secret"}]})),
                ),
                ("tools/list".into(), Err("Bearer fixture-secret".into())),
            ],
        }),
    )
    .unwrap();
    assert!(!format!("{:?}", out.results).contains("fixture-secret"));
    let err = filter(&config, Err(anyhow!("connect: fixture-secret")))
        .err()
        .unwrap();
    assert!(!err.to_string().contains("fixture-secret"));
}
