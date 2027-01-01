//! Discover host paths for a single observed service. No environment dump,
//! container exec, shell interpolation of paths, or implicit file previews.
use super::Identity;
use crate::server_service::{server_session_key, ServerService};
use rust_ops_common::redact::redact_str;
use rust_ops_ssh::{KIND_DIRECTORY, KIND_FILE};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Source {
    Compose,
    Unit,
    Override,
    Argument,
    Bind,
    Volume,
    Project,
    WorkingDirectory,
    Executable,
}
#[derive(Clone, Debug)]
pub(super) struct Entry {
    pub path: String,
    pub source: Source,
    pub destination: Option<String>,
    pub folder: bool,
    pub verified: bool,
}
#[derive(Default, Debug, Clone)]
pub(super) struct Details {
    pub entries: Vec<Entry>,
    pub ports: Vec<String>,
    pub partial: bool,
    pub container_dir: Option<String>,
}
const LIMIT: usize = 24;
pub(crate) fn allowed(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    path.starts_with('/')
        && path.len() > 1
        && path.len() <= 1024
        && !path.contains(['\\', '\u{fffd}'])
        && !path.chars().any(char::is_control)
        && !path.split('/').any(|c| matches!(c, "." | ".."))
        && ![
            "/proc/",
            "/dev/",
            "/sys/",
            "/.ssh/",
            "/.aws/",
            "/.gnupg/",
            "/.kube/",
            "/.docker/",
            "/.env",
            "secret",
            "credential",
            "password",
            "passwd",
            "/shadow",
            "token",
            "id_rsa",
            "id_ed25519",
            "private_key",
            "/run/secrets",
        ]
        .iter()
        .any(|s| lower.contains(s))
        && ![".key", ".pem", ".pfx", ".p12", ".env", ".kdbx"]
            .iter()
            .any(|s| lower.ends_with(s))
        && redact_str(path) == path
}
fn config_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    matches!(
        lower.rsplit_once('.').map(|p| p.1),
        Some(
            "cnf"
                | "conf"
                | "ini"
                | "yaml"
                | "yml"
                | "json"
                | "toml"
                | "cfg"
                | "properties"
                | "xml"
                | "service"
                | "config"
        )
    )
}
impl Entry {
    pub fn previewable(&self) -> bool {
        self.verified
            && !matches!(
                self.source,
                Source::Volume | Source::Executable | Source::WorkingDirectory | Source::Project
            )
            && !self.folder
            && (config_file(&self.path)
                || matches!(
                    self.source,
                    Source::Unit | Source::Override | Source::Compose | Source::Argument
                )
                || self.destination.as_deref().is_some_and(config_file))
    }
}
impl Details {
    fn add(&mut self, path: &str, source: Source, destination: Option<&str>) {
        if !allowed(path) || destination.is_some_and(|s| !allowed(s)) {
            self.partial = true;
            return;
        }
        if self
            .entries
            .iter()
            .any(|e| e.path == path && e.destination.as_deref() == destination)
        {
            return;
        }
        if self.entries.len() >= LIMIT {
            self.partial = true;
            return;
        }
        self.entries.push(Entry {
            path: path.into(),
            source,
            destination: destination.map(String::from),
            folder: false,
            verified: false,
        });
    }
}
// Extract only explicit, absolute config arguments. Never send the entire command line to the UI.
const FLAGS: &str = r#"if test -r "/proc/$pid/cmdline"; then
awk 'BEGIN{RS="\0"} {if(prev && /^\//)print "Config=" $0;prev=($0=="--config"||$0=="--config-file"||$0=="-c"||$0=="-f"); if(/^--config(-file)?=\//){sub(/^[^=]*=/,"");print "Config=" $0}}' "/proc/$pid/cmdline"
fi
for field in cwd exe; do
    path=$(readlink "/proc/$pid/$field" 2>/dev/null) || continue
    case "$field" in
        cwd) printf 'WorkingDirectory=%s\n' "$path" ;;
        exe) printf 'Executable=%s\n' "$path" ;;
    esac
done"#;
pub(super) fn valid_unit(id: &str) -> bool {
    id.ends_with(".service")
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.@-:+\\".contains(&c))
}
pub(super) fn command((_, kind, id, name): &Identity) -> Option<String> {
    match kind.as_str(){
        "Docker" if id.len()==64 && id.bytes().all(|c|c.is_ascii_hexdigit())=>{
            // Only selected labels, host mappings and configured port bindings.
            let format=concat!(
                "[{{json .Id}},{{json .Name}},",
                r#"{{json (index .Config.Labels "com.docker.compose.project.config_files")}},"#,
                r#"{{json (index .Config.Labels "com.docker.compose.project.working_dir")}},"#,
                "{{json .Mounts}},{{json .HostConfig.PortBindings}},{{json .Config.WorkingDir}}]"
            );
            Some(format!("docker container inspect --format '{format}' {id}"))
        }
        "systemd" if id==name && valid_unit(id) => {
            Some(format!(r#"export LC_ALL=C
meta=$(systemctl show --no-pager -p Id -p FragmentPath -p DropInPaths -p WorkingDirectory -p MainPID -- '{id}') || exit 1
printf '%s\n' "$meta"
pid=$(printf '%s\n' "$meta" | awk -F= '/^MainPID=[1-9][0-9]*$/{{print $2}}')
if test -n "$pid"; then
{FLAGS}
fi"#))
        }
        "进程" if id.parse::<u32>().is_ok_and(|n|n>0 && n.to_string()==*id)=>{
            Some(format!("pid={id}\ncomm=$(cat /proc/$pid/comm) || exit 1\nprintf 'Id=%s\\n' \"$comm\"\n{FLAGS}"))
        }
        _=>None
    }
}
#[derive(serde::Deserialize)]
struct ContainerMetadata(
    String,
    String,
    Option<String>,
    Option<String>,
    Option<Vec<serde_json::Value>>,
    serde_json::Value,
    #[serde(default)] Option<String>,
);

fn compose_paths(d: &mut Details, files: Option<&str>, project: Option<&str>) {
    let wd = project.filter(|v| allowed(v));
    for path in files
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if path.starts_with('/') {
            d.add(path, Source::Compose, None)
        } else if let Some(root) = wd {
            d.add(
                &format!(
                    "{}/{}",
                    root.trim_end_matches('/'),
                    path.strip_prefix("./").unwrap_or(path)
                ),
                Source::Compose,
                None,
            )
        } else {
            d.partial = true
        }
    }
    if let Some(wd) = wd {
        d.add(wd, Source::Project, None)
    }
}

// Keep labels separate from evidence. Unverified inventory paths are for display only.
pub(super) fn inventory_paths(files: &str, project: &str) -> Vec<String> {
    let mut details = Details::default();
    compose_paths(&mut details, Some(files), Some(project));
    details.entries.into_iter().map(|e| e.path).collect()
}

fn docker(raw: &str, key: &Identity) -> Option<Details> {
    let ContainerMetadata(id, name, files, project, mounts, ports, container_dir) =
        serde_json::from_str(raw.trim()).ok()?;
    if id != key.2 || name.trim_start_matches('/') != key.3 {
        return None;
    }
    let mut d = Details::default();
    d.container_dir = container_dir.filter(|s| allowed(s));
    compose_paths(&mut d, files.as_deref(), project.as_deref());
    for m in mounts.unwrap_or_default() {
        let source = match m["Type"].as_str() {
            Some("bind") => Source::Bind,
            Some("volume") => Source::Volume,
            _ => continue,
        };
        if let (Some(path), Some(dest)) = (m["Source"].as_str(), m["Destination"].as_str()) {
            d.add(path, source, Some(dest));
        }
    }
    if let Some(map) = ports.as_object() {
        for (dest, bindings) in map.iter().take(20) {
            if !dest.split_once('/').is_some_and(|(p, t)| {
                p.parse::<u16>().is_ok() && matches!(t, "tcp" | "udp" | "sctp")
            }) {
                continue;
            }
            for item in bindings.as_array().into_iter().flatten().take(4) {
                if let Some(port) = item["HostPort"]
                    .as_str()
                    .and_then(|s| s.parse::<u16>().ok())
                {
                    let ip = item["HostIp"]
                        .as_str()
                        .and_then(|s| s.parse::<std::net::IpAddr>().ok());
                    let host = ip.map_or_else(
                        || port.to_string(),
                        |ip| std::net::SocketAddr::new(ip, port).to_string(),
                    );
                    d.ports.push(format!("{host} → {dest}"));
                }
            }
        }
    }
    Some(d)
}
fn parse(raw: &str, key: &Identity) -> Option<Details> {
    if key.1 == "Docker" {
        return docker(raw, key);
    }
    let mut d = Details::default();
    if raw.lines().find_map(|s| s.strip_prefix("Id=")) != Some(key.3.as_str()) {
        return None;
    }
    for line in raw.lines() {
        if let Some(path) = line.strip_prefix("FragmentPath=").filter(|s| !s.is_empty()) {
            d.add(path, Source::Unit, None)
        }
        if let Some(paths) = line.strip_prefix("DropInPaths=") {
            for path in paths.split_whitespace() {
                d.add(path, Source::Override, None)
            }
        }
        for (tag, source) in [
            ("WorkingDirectory=", Source::WorkingDirectory),
            ("Executable=", Source::Executable),
        ] {
            if let Some(path) = line
                .strip_prefix(tag)
                .filter(|s| s.starts_with('/') && *s != "/")
            {
                d.add(path, source, None)
            }
        }
        if let Some(path) = line.strip_prefix("Config=") {
            if config_file(path) {
                d.add(path, Source::Argument, None)
            }
        }
    }
    Some(d)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DiscoveryError {
    Unsupported,
    Connection,
    ReadFailed,
    Incomplete,
    Identity,
    TimedOut,
    Interrupted,
}

fn discovery_result(
    r: rust_ops_ssh::ExecOutput,
    key: &Identity,
) -> Result<Details, DiscoveryError> {
    if r.truncated || r.exit_code.is_none() {
        return Err(DiscoveryError::Incomplete);
    }
    if r.exit_code != Some(0) {
        return Err(DiscoveryError::ReadFailed);
    }
    let mut d = parse(&r.stdout, key).ok_or(DiscoveryError::Identity)?;
    d.partial |= !r.stderr.trim().is_empty();
    Ok(d)
}

pub(super) async fn discover(
    connection: &rust_ops_ssh::LogConnection,
    key: &Identity,
) -> Result<Details, DiscoveryError> {
    let cmd = command(key).ok_or(DiscoveryError::Unsupported)?;
    let r = connection
        .exec_pinned(&cmd, Duration::from_secs(10))
        .await
        .map_err(|_| DiscoveryError::ReadFailed)?;
    discovery_result(r, key)
}
pub(super) async fn verify(ssh: &ServerService, key: &Identity, d: &mut Details) {
    let session = server_session_key(key.0);
    let mut found = vec![];
    for entry in &mut d.entries {
        let Ok(meta) = ssh.sessions.describe_path(&session, &entry.path).await else {
            d.partial = true;
            continue;
        };
        if !allowed(&meta.path) || !matches!(meta.kind.as_str(), KIND_DIRECTORY | KIND_FILE) {
            d.partial = true;
            continue;
        }
        entry.verified = true;
        entry.path = meta.path;
        entry.folder = meta.kind == KIND_DIRECTORY;
        if !entry.folder || entry.source != Source::Bind || found.len() >= 12 {
            continue;
        }
        let dest = entry.destination.as_deref().unwrap_or("");
        if ![dest, &entry.path]
            .iter()
            .any(|s| s.contains("conf") || s.starts_with("/etc/"))
        {
            continue;
        }
        if let Ok((_, files)) = ssh.list_dir(key.0, Some(entry.path.clone())).await {
            for file in files
                .into_iter()
                .filter(|f| f.kind == KIND_FILE && config_file(&f.path) && allowed(&f.path))
            {
                if found.len() >= 12 {
                    d.partial = true;
                    break;
                }
                found.push(file.path);
            }
        } else {
            d.partial = true
        }
    }
    for path in found {
        if d.entries.len() >= LIMIT {
            d.partial = true;
            break;
        }
        if !d.entries.iter().any(|e| e.path == path) {
            d.entries.push(Entry {
                path,
                source: Source::Bind,
                destination: None,
                folder: false,
                verified: true,
            });
        }
    }
    d.entries.sort_by_key(|e| (!e.previewable(), !e.verified));
}

pub(super) async fn preview(ssh: &ServerService, key: &Identity, entry: &Entry) -> Option<String> {
    if !entry.previewable() || !allowed(&entry.path) {
        return None;
    }
    let file = ssh.read_file(key.0, &entry.path, 128 * 1024).await.ok()?;
    if file.path != entry.path || file.binary {
        return None;
    }
    Some(mask(&file.content?))
}

// Preview only known non-secret directives. Unknown values, free text,
// environment blocks, continuations and credentials stay out of the panel and clipboard.
fn mask(raw: &str) -> String {
    let mut lines = Vec::new();
    let mut hidden = false;
    let mut private = false;
    let mut hidden_indent = None;
    for line in raw.lines().take(240) {
        let s = line.trim();
        if s.contains("-----BEGIN ") {
            private = true
        }
        if private {
            if s.contains("-----END ") {
                private = false
            }
            if !hidden {
                lines.push("•••".to_owned())
            }
            hidden = true;
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if hidden_indent.is_some_and(|v| indent > v) {
            continue;
        }
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        hidden_indent = None;
        let key = s
            .split(['=', ':', ' ', '\t'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let block = matches!(
            key.as_str(),
            "environment"
                | "env"
                | "env_file"
                | "secrets"
                | "credentials"
                | "password"
                | "token"
                | "labels"
                | "args"
                | "command"
                | "entrypoint"
        ) || s.ends_with(['|', '>']);
        if block {
            hidden_indent = Some(indent)
        }
        let section = matches!(
            s,
            "[Unit]"
                | "[Install]"
                | "[Service]"
                | "[Socket]"
                | "[Timer]"
                | "[mysqld]"
                | "[client]"
                | "[mysql]"
                | "[server]"
                | "[global]"
        );
        let safe = matches!(
            key.as_str(),
            "services"
                | "image"
                | "container_name"
                | "restart"
                | "restartsec"
                | "type"
                | "wantedby"
                | "after"
                | "requires"
                | "wants"
                | "workingdirectory"
                | "port"
                | "ports"
                | "listen"
                | "server_name"
                | "root"
                | "index"
                | "user"
                | "group"
                | "bind-address"
                | "max_connections"
                | "worker_processes"
                | "timeout"
                | "enabled"
                | "volumes"
                | "networks"
                | "network_mode"
                | "version"
                | "datadir"
                | "charset"
                | "character-set-server"
        );
        if section
            || (safe
                && !block
                && !s.contains(['$', '\\', '#', '@', '|', '{', '}'])
                && !s.trim_end_matches(';').contains(';')
                && redact_str(s) == s)
        {
            lines.push(line.chars().take(300).collect());
            hidden = false;
        } else {
            if !hidden {
                lines.push("•••".to_owned())
            }
            hidden = true;
        }
    }
    if raw.lines().nth(240).is_some() {
        lines.push("…".to_owned())
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_common::ids::ServerId;
    #[test]
    fn docker_host_paths_stay_distinct_from_container_paths() {
        let key = (
            ServerId::new(),
            "Docker".into(),
            "a".repeat(64),
            "db".into(),
        );
        let result = serde_json::json!([key.2,"/db","./compose.yml,../invalid.yaml","/opt/stack",[
           {"Type":"bind","Source":"/opt/x/my.cnf","Destination":"/etc/mysql/my.cnf"},
           {"Type":"volume","Source":"/var/lib/volume","Destination":"/data"},
           {"Type":"bind","Source":"/opt/.env","Destination":"/env"}
        ],{"3306/tcp":[{"HostIp":"127.0.0.1","HostPort":"13306"}]}])
        .to_string();
        let d = parse(&result, &key).unwrap();
        assert!(d.partial);
        assert_eq!(d.entries.len(), 4);
        assert_eq!(d.entries[3].source, Source::Volume);
        assert_eq!(d.entries[3].destination.as_deref(), Some("/data"));
        assert!(!d.entries[3].previewable());
        assert_eq!(d.entries[0].path, "/opt/stack/compose.yml");
        assert_eq!(d.entries[2].path, "/opt/x/my.cnf");
        assert_eq!(
            d.entries[2].destination.as_deref(),
            Some("/etc/mysql/my.cnf")
        );
        assert!(!d.entries[2].previewable());
        assert_eq!(d.ports, ["127.0.0.1:13306 → 3306/tcp"]);
        assert!(parse(&result.replace("/db", "/wrong"), &key).is_none());
        assert!(!command(&key).unwrap().contains(".Env"));
    }
    #[test]
    fn partial_failed_and_mismatched_checks_are_not_empty_successes() {
        let key = (
            ServerId::new(),
            "systemd".into(),
            "demo.service".into(),
            "demo.service".into(),
        );
        let check = |exit_code, truncated, stdout: &str| {
            discovery_result(
                rust_ops_ssh::ExecOutput {
                    stdout: stdout.to_owned(),
                    stderr: String::new(),
                    exit_code,
                    truncated,
                },
                &key,
            )
        };
        assert_eq!(
            check(None, false, "").unwrap_err(),
            DiscoveryError::Incomplete
        );
        assert_eq!(
            check(Some(0), true, "Id=demo.service").unwrap_err(),
            DiscoveryError::Incomplete
        );
        assert_eq!(
            check(Some(1), false, "").unwrap_err(),
            DiscoveryError::ReadFailed
        );
        assert_eq!(
            check(Some(0), false, "Id=other.service").unwrap_err(),
            DiscoveryError::Identity
        );
        assert!(check(Some(0), false, "Id=demo.service")
            .unwrap()
            .entries
            .is_empty());
    }

    #[test]
    fn custom_unit_requires_exact_identity() {
        let unit = "my-custom@10.service";
        let mut key = (
            ServerId::new(),
            "systemd".into(),
            unit.to_owned(),
            unit.to_owned(),
        );
        let data="Id=my-custom@10.service\nFragmentPath=/usr/lib/systemd/system/custom.service\nDropInPaths=/etc/sample.d/override.conf\nConfig=/etc/my-app.conf\nWorkingDirectory=/srv/app\nExecutable=/usr/bin/app";
        assert_eq!(parse(data, &key).unwrap().entries.len(), 5);
        assert!(command(&key).is_some());
        key.3 = "unknown'; test.service".into();
        key.2 = key.3.clone();
        assert!(command(&key).is_none() && parse(data, &key).is_none());
        assert!(!allowed("/etc/../etc/private.key"));
        assert!(!allowed("/home/demo/.ssh/config"));
    }
    #[test]
    fn mask_hides_environment_private_keys_and_unknown_fields() {
        let masked=mask("services:\n  db:\n    image: mysql:8\n    environment:\n      USER: private\n      PORT: private\n      DB_PASSWORD: private\n    restart: always\nEnvironment=private\n-----BEGIN PRIVATE KEY-----\nUser=private\n-----END PRIVATE KEY-----\nUnknown=private");
        assert!(!masked.contains("private"));
        assert!(masked.contains("mysql:8") && masked.contains("restart: always"));
    }
}
