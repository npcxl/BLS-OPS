//! Registry data is untrusted. Only build argument vectors for known transports.
//! Never execute arbitrary runtimeArguments, shell strings or links from a listing.
use anyhow::{bail, ensure, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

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
fn locate(exe: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|p| p.is_absolute() && !p.to_string_lossy().starts_with(r"\\"))
        .map(|p| p.join(exe))
        .find(|p| p.is_file())
}
/// Resolve on the worker before saving. Pin the executable path so a change of
/// working directory cannot replace it between testing and using the tool.
pub(crate) fn resolve(address: &str, args: &mut Vec<String>) -> Result<String> {
    let path = Path::new(address);
    let exe = if path.is_absolute() {
        ensure!(
            !address.starts_with(r"\\") && !address.starts_with("//") && path.is_file(),
            "请选择本机可执行文件"
        );
        match path
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_lowercase()
            .as_str()
        {
            "exe" => path.to_path_buf(),
            "cmd" | "bat" => {
                ensure!(
                    address
                        .chars()
                        .all(|c| c.is_alphanumeric() || r":\-._ ".contains(c))
                        && args.iter().all(|v| v
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"/:-_=.@".contains(&b))),
                    "批处理参数包含特殊字符，请改用 .exe"
                );
                args.splice(
                    ..0,
                    ["/d".into(), "/v:off".into(), "/c".into(), address.into()],
                );
                PathBuf::from(
                    std::env::var_os("SystemRoot")
                        .ok_or_else(|| anyhow::anyhow!("未找到 Windows"))?,
                )
                .join("System32/cmd.exe")
            }
            _ => bail!("需要 .exe、.cmd 或 .bat 文件；Python 脚本请用 python 和参数启动"),
        }
    } else {
        let runtime = match address {
            "npx" | "node" => "node.exe",
            "python" | "python3" => "python.exe",
            "uvx" => "uvx.exe",
            "uv" => "uv.exe",
            "docker" => "docker.exe",
            "bun" => "bun.exe",
            _ => bail!("请填写本机程序路径、npx、node、uvx、python 或 HTTPS 地址"),
        };
        let exe = locate(runtime).ok_or_else(|| {
            anyhow::anyhow!("未找到 {runtime}，请安装对应运行环境，重启应用后重试")
        })?;
        if address == "npx" {
            let cli = exe.with_file_name("node_modules/npm/bin/npx-cli.js");
            ensure!(cli.is_file(), "未找到 npx，请检查 Node.js 的 npm 安装");
            args.insert(0, cli.to_string_lossy().into_owned());
        }
        exe
    };
    ensure!(exe.is_absolute() && exe.is_file(), "没有可用的本地运行环境");
    Ok(exe.to_string_lossy().into_owned())
}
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
