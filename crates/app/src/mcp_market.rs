//! Registry data is untrusted. Only build argument vectors for known transports.
//! Never execute arbitrary runtimeArguments, shell strings or links from a listing.

use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Install {
    pub address: String,
    pub args: Vec<String>,
    pub required: Vec<String>,
}

fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}
fn names(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["isRequired"] == true)
        .filter_map(|r| r["name"].as_str())
        .filter(|s| safe_name(s))
        .take(16)
        .map(str::to_owned)
        .collect()
}
fn remote(r: &Value) -> Option<Install> {
    let url = r["url"].as_str()?;
    if r["type"] != "streamable-http"
        || url.contains(['{', '}', '\\'])
        || url.len() > 1024
        || url.chars().any(|c| c.is_control())
    {
        return None;
    }
    let u = url::Url::parse(url).ok()?;
    let host = u.host_str()?;
    if u.scheme() != "https"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
        || host == "localhost"
        || !host.contains('.')
        || host.parse::<std::net::IpAddr>().is_ok()
    {
        return None;
    }
    Some(Install {
        address: u.to_string(),
        args: vec![],
        required: names(&r["headers"]),
    })
}
fn package(p: &Value) -> Option<Install> {
    if p["transport"]["type"]
        .as_str()
        .is_some_and(|t| t != "stdio")
        || ["runtimeArguments", "packageArguments"]
            .iter()
            .any(|k| p[k].as_array().is_some_and(|a| !a.is_empty()))
    {
        return None;
    }
    let id = p["identifier"].as_str()?;
    let ver = p["version"].as_str().unwrap_or_default();
    if id.len() > 240 || (!ver.is_empty() && !safe_name(ver)) {
        return None;
    }
    let spec = |sep: &str| {
        if ver.is_empty() {
            id.to_string()
        } else {
            format!("{id}{sep}{ver}")
        }
    };
    let (command, args) = match p["registryType"].as_str()? {
        "npm"
            if safe_name(id)
                || id
                    .strip_prefix('@')
                    .and_then(|s| s.split_once('/'))
                    .is_some_and(|(a, b)| safe_name(a) && safe_name(b)) =>
        {
            ("npx", vec!["-y".into(), spec("@")])
        }
        "pypi" if safe_name(id) => ("uvx", vec![spec("==")]),
        "oci" if id.split('/').all(safe_name) => (
            "docker",
            vec!["run".into(), "-i".into(), "--rm".into(), spec(":")],
        ),
        _ => return None,
    };
    Some(Install {
        address: command.into(),
        args,
        required: names(&p["environmentVariables"]),
    })
}
pub(crate) fn choices(server: &Value) -> Vec<Install> {
    let mut result = vec![];
    for item in server["remotes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(remote)
        .chain(
            server["packages"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(package),
        )
        .take(8)
    {
        if !result.contains(&item) {
            result.push(item)
        }
    }
    result
}

mod runtime;
pub(crate) use runtime::{child_path, configure_args, resolve, scan, Detected};
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn registry_only_uses_structured_transports() {
        let opts = choices(
            &json!({"remotes":[{"type":"sse","url":"https://a.example.org"},{"type":"streamable-http","url":"https://api.example.org/mcp"},{"type":"streamable-http","url":"https://127.0.0.1/api"}],"packages":[
                {"registryType":"npm","identifier":"@acme/git","version":"1.0.2"},
                {"registryType":"npm","identifier":"--package=x"},
                {"registryType":"npm","identifier":"test;exit"},
                {"registryType":"pypi","identifier":"test-mcp","version":"1.2"},
                {"registryType":"oci","identifier":"example/test","version":"1"},
                {"registryType":"npm","identifier":"test","runtimeArguments":[{"value":"danger"}]}
            ]}),
        );
        assert_eq!(opts.len(), 4);
        assert_eq!(opts[1].args, ["-y", "@acme/git@1.0.2"]);
        assert_eq!(opts[2].args, ["test-mcp==1.2"]);
        assert_eq!(opts[3].args, ["run", "-i", "--rm", "example/test:1"]);
    }
}
