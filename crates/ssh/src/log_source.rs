//! Shared with the migration source. No desktop runtime is required here.
use serde::{Deserialize, Serialize};

/// 日志来源：与前端 `LogSource` 一一对应。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LogSource {
    /// 直接写文件。
    File { path: String, label: String },
    /// systemd 服务。
    Journal { unit: String, label: String },
    /// Docker 容器。
    Docker { container: String, label: String },
    /// Kubernetes Pod（`kubectl logs -f`）。
    K8s {
        pod: String,
        #[serde(default)]
        namespace: Option<String>,
        #[serde(default)]
        container: Option<String>,
        label: String,
    },
}

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Build a bounded, quoted read-only log request for the selected source.
pub fn follow_command(source: &LogSource, lines: u32) -> Result<String, String> {
    let lines = lines.clamp(1, 5000);
    let tail = match source {
        LogSource::File { path, .. } => {
            if !path.starts_with('/') || path.contains("..") {
                return Err("日志路径必须是绝对路径，且不能包含 ..".to_string());
            }
            format!("tail -n {lines} -F {}", quote(path))
        }
        LogSource::Journal { unit, .. } => {
            if unit.is_empty() || unit.starts_with('-') {
                return Err("systemd 服务名不合法".to_string());
            }
            format!("journalctl -u {} -n {lines} -f --no-pager", quote(unit))
        }
        LogSource::Docker { container, .. } => {
            if container.is_empty() || container.starts_with('-') {
                return Err("容器名不合法".to_string());
            }
            format!("docker logs --tail {lines} -f {}", quote(container))
        }
        LogSource::K8s {
            pod,
            namespace,
            container,
            ..
        } => {
            if pod.is_empty() || pod.starts_with('-') {
                return Err("Pod 名不合法".to_string());
            }
            let mut extra = String::new();
            if let Some(namespace) = namespace.as_deref().filter(|value| !value.is_empty()) {
                if namespace.starts_with('-') {
                    return Err("命名空间不合法".to_string());
                }
                extra.push_str(&format!(" -n {}", quote(namespace)));
            }
            if let Some(container) = container.as_deref().filter(|value| !value.is_empty()) {
                if container.starts_with('-') {
                    return Err("容器名不合法".to_string());
                }
                extra.push_str(&format!(" -c {}", quote(container)));
            }
            format!(
                "sh -c 'if command -v kubectl >/dev/null 2>&1 && kubectl config current-context >/dev/null 2>&1; then exec kubectl \"$@\"; elif command -v k3s >/dev/null 2>&1; then exec k3s kubectl \"$@\"; else exec kubectl \"$@\"; fi' _ logs --tail {lines} -f{extra} {}",
                quote(pod)
            )
        }
    };
    Ok(tail)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_absolute_files_and_quoted_arguments() {
        let file = |path: &str| LogSource::File {
            path: path.into(),
            label: String::new(),
        };
        assert!(follow_command(&file("../example"), 200).is_err());
        assert_eq!(
            follow_command(&file("/opt/app's log"), 9999).unwrap(),
            r"tail -n 5000 -F '/opt/app'\''s log'"
        );
        assert!(follow_command(
            &LogSource::Journal {
                unit: "-bad".into(),
                label: String::new()
            },
            25
        )
        .is_err());
        assert_eq!(
            follow_command(
                &LogSource::Docker {
                    container: "abc".into(),
                    label: String::new()
                },
                0
            )
            .unwrap(),
            "docker logs --tail 1 -f 'abc'"
        );
    }
}
