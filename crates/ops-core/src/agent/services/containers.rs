//! Read the container list once, then resolve Compose metadata and host paths in batches.
use super::*;
use crate::docker::ContainerInfo;

pub(super) fn compose_files(files: &[String], base: Option<&str>) -> Vec<String> {
    let mut paths = Vec::new();
    // Older cards can contain the entire comma-separated label in a single array element.
    for raw in files {
        for file in crate::docker::compose_file_names(raw) {
            let path = compose_config_path(&file, base).unwrap_or(file);
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    paths
}

fn compose_target(json: &Value) -> Option<ServiceTarget> {
    let labels = json.pointer("/Config/Labels")?.as_object()?;
    let label = |key: &str| labels.get(key)?.as_str().filter(|s| !s.is_empty());
    let wd = label("com.docker.compose.project.working_dir");
    let files = label("com.docker.compose.project.config_files")
        .map(|raw| compose_files(&[raw.to_string()], wd))
        .unwrap_or_default();
    Some(ServiceTarget::Compose {
        project: label("com.docker.compose.project")?.to_string(),
        service: label("com.docker.compose.service")?.to_string(),
        container_id: Some(json.get("Id")?.as_str()?.to_string()),
        working_dir: wd.map(str::to_string),
        config_files: files,
    })
}

pub(super) async fn list(mgr: &SshSessionManager, session: &str) -> Vec<ContainerInfo> {
    // No image inventory or live stats are needed to populate the service list.
    run_on_linux(mgr, session, &Capability::DockerPs)
        .await
        .map(|output| crate::docker::parse_ps(&output))
        .unwrap_or_default()
}

#[derive(Default)]
pub(super) struct Metadata {
    compose: HashMap<String, ServiceTarget>,
    existing: HashSet<String>,
}

impl Metadata {
    pub(super) fn target(&self, container: &ContainerInfo) -> ServiceTarget {
        self.compose
            .get(&container.id)
            .cloned()
            .unwrap_or_else(|| ServiceTarget::Docker {
                container_id: container.id.clone(),
                container_name: container.name.clone(),
                image: Some(container.image.clone()),
            })
    }

    pub(super) fn paths(&self, target: &ServiceTarget) -> Vec<String> {
        if let ServiceTarget::Compose { config_files, .. } = target {
            return config_files
                .iter()
                .filter(|p| self.existing.contains(*p))
                .cloned()
                .collect();
        }
        Vec::new()
    }
}

pub(super) async fn metadata(
    mgr: &SshSessionManager,
    session: &str,
    containers: &[ContainerInfo],
) -> Metadata {
    let mut result = Metadata::default();
    let mut candidates = Vec::new();
    for chunk in containers.chunks(20) {
        let ids: Vec<_> = chunk.iter().map(|c| c.id.clone()).collect();
        let Ok(raw) = run_on_linux(
            mgr,
            session,
            &Capability::DockerInspectMany { containers: ids },
        )
        .await
        else {
            continue;
        };
        for line in raw.lines() {
            let Ok(json) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            let Some(target) = compose_target(&json) else {
                continue;
            };
            if let ServiceTarget::Compose {
                container_id: Some(id),
                config_files,
                ..
            } = &target
            {
                if !chunk.iter().any(|c| c.id == *id) {
                    continue;
                }
                for path in config_files.iter().take(8) {
                    if let Some(path) = sanitize_candidate_config_path(path) {
                        if !candidates.contains(&path) {
                            candidates.push(path);
                        }
                    }
                }
                result.compose.insert(id.clone(), target);
            }
        }
    }
    for batch in candidates.chunks(48) {
        result
            .existing
            .extend(existing_config_paths(mgr, session, batch).await);
    }
    result
}

pub(super) fn ports(container: &ContainerInfo) -> Vec<String> {
    container
        .ports
        .split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(super) fn evidence(target: &ServiceTarget) -> Vec<String> {
    let mut sources = vec!["docker ps -a".to_owned()];
    if matches!(target, ServiceTarget::Compose { .. }) {
        sources.push("docker inspect".to_owned());
    }
    sources
}

pub(super) fn is_container(input: &ReportedServiceInput) -> bool {
    let kind = input
        .target
        .as_ref()
        .and_then(|t| t.r#type.as_deref())
        .or(input.kind.as_deref())
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    matches!(
        kind.as_str(),
        "docker" | "compose" | "docker_compose" | "docker-compose"
    )
}

// A display label alone is never an execution target. Resolve an explicitly reported
// container against this session's live inventory, rejecting conflicting hints.
pub(super) fn matches(input: &ReportedServiceInput, container: &ContainerInfo) -> bool {
    if !is_container(input) {
        return false;
    }
    let target = input.target.as_ref();
    let name = target
        .and_then(|t| t.container_name.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if name.is_some_and(|s| s.trim_start_matches('/') != container.name) {
        return false;
    }
    if let Some(id) = target
        .and_then(|t| t.container_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return container.id == id
            || container.name == id
            || (id.len() >= 12
                && id.chars().all(|c| c.is_ascii_hexdigit())
                && container.id.starts_with(id));
    }
    name.unwrap_or(input.name.trim()).trim_start_matches('/') == container.name
}

pub(super) fn resolve<'a>(
    input: &ReportedServiceInput,
    containers: &'a [ContainerInfo],
    metadata: &Metadata,
) -> Option<(&'a ContainerInfo, ServiceTarget)> {
    let mut items = containers.iter().filter(|c| matches(input, c));
    let container = items.next()?;
    if items.next().is_some() {
        return None;
    }
    let target = metadata.target(container);
    if let Some(hint) = &input.target {
        if hint.project.is_some() || hint.service.is_some() {
            let ServiceTarget::Compose {
                project, service, ..
            } = &target
            else {
                return None;
            };
            if hint.project.as_ref().is_some_and(|p| p != project)
                || hint.service.as_ref().is_some_and(|s| s != service)
            {
                return None;
            }
        }
    }
    Some((container, target))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_labels_and_historical_paths_are_split_resolved_and_deduplicated() {
        let files = "/opt/app/docker-compose.yml, ./override.yml, /opt/app/docker-compose.yml";
        let target = compose_target(&serde_json::json!({
            "Id": "abc", "Config": { "Labels": {
                "com.docker.compose.project": "app", "com.docker.compose.service": "web",
                "com.docker.compose.project.working_dir": "/opt/app",
                "com.docker.compose.project.config_files": files
            }}
        }))
        .unwrap();
        let ServiceTarget::Compose { config_files, .. } = &target else {
            panic!()
        };
        assert_eq!(
            config_files,
            &["/opt/app/docker-compose.yml", "/opt/app/override.yml"]
        );
        assert_eq!(
            compose_files(&[files.into()], Some("/opt/app")),
            *config_files
        );
        let mut meta = Metadata::default();
        meta.existing.insert("/opt/app/override.yml".into());
        assert_eq!(meta.paths(&target), vec!["/opt/app/override.yml"]);
    }

    #[test]
    fn only_exact_live_container_matches_are_bound() {
        let containers = vec![ContainerInfo {
            name: "web".into(),
            id: "123456789abcdef".into(),
            ports: "8080->80/tcp, 443/tcp".into(),
            ..Default::default()
        }];
        let meta = Metadata::default();
        let mut report: ReportedServiceInput =
            serde_json::from_str(r#"{"name":"web","kind":"docker"}"#).unwrap();
        let (container, _) = resolve(&report, &containers, &meta).unwrap();
        assert_eq!(ports(container), vec!["8080->80/tcp", "443/tcp"]);
        report.kind = Some("unknown".into());
        assert!(resolve(&report, &containers, &meta).is_none());
        report.kind = Some("compose".into());
        report.target = Some(ReportedServiceTargetInput {
            project: Some("other".into()),
            ..Default::default()
        });
        assert!(resolve(&report, &containers, &meta).is_none());
        report.target = Some(ReportedServiceTargetInput {
            container_id: Some("wrong".into()),
            ..Default::default()
        });
        assert!(resolve(&report, &containers, &meta).is_none());
    }
}
