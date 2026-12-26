use super::*;

/// 回填**人工合并**标注：`merges` 是 (child_path, parent_path) 列表（路径均为
/// canonical）。被并入的子目录保留在候选列表里但打上 `merged_into`，前端不再
/// 单独成行 —— 人工决定持久化在数据库里，每次扫描重新标注，**绝不覆盖**。
///
/// 注意：自动合并（[`merge_candidates`]，嵌套单模块仓库）与人工合并是两层；
/// 人工合并发生在自动合并与 canonicalize 之后，以 canonical path 为钥匙。
pub fn apply_manual_merges(candidates: &mut [ProjectCandidate], merges: &[(String, String)]) {
    if merges.is_empty() {
        return;
    }
    for candidate in candidates.iter_mut() {
        if let Some((_, parent)) = merges.iter().find(|(child, _)| child == &candidate.path) {
            candidate.merged_into = Some(parent.clone());
        }
    }
}

#[derive(Clone, Default)]
pub struct ScanRegistry {
    pub tasks: Arc<Mutex<HashMap<String, ProjectScanStatus>>>,
    pub results: Arc<Mutex<HashMap<String, ProjectScanResult>>>,
    pub active_by_server: Arc<Mutex<HashMap<String, String>>>,
    pub cancel: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    /// 每台服务器最近一次**成功**的扫描结果。项目级部署准备检查按
    /// (server_id, path) 从这里取候选，不必重新扫一遍。
    pub last_by_server: Arc<Mutex<HashMap<String, ProjectScanResult>>>,
}
impl ScanRegistry {
    pub async fn start(&self, status: ProjectScanStatus) -> Result<Arc<AtomicBool>, String> {
        let mut active = self.active_by_server.lock().await;
        if active.contains_key(&status.server_id) {
            return Err("该服务器已有扫描任务正在运行".into());
        }
        let token = Arc::new(AtomicBool::new(false));
        active.insert(status.server_id.clone(), status.id.clone());
        self.cancel
            .lock()
            .await
            .insert(status.id.clone(), token.clone());
        self.tasks.lock().await.insert(status.id.clone(), status);
        Ok(token)
    }
    pub async fn cancel(&self, id: &str) -> bool {
        if let Some(token) = self.cancel.lock().await.get(id) {
            token.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    }
    /// 记录该服务器最近一次成功结果，供项目级部署准备检查复用。
    pub async fn remember(&self, server: &str, result: ProjectScanResult) {
        self.last_by_server
            .lock()
            .await
            .insert(server.to_string(), result);
    }

    /// 取该服务器最近一次成功扫描中某个路径的候选。
    pub async fn candidate_for(
        &self,
        server: &str,
        path: &str,
    ) -> Option<(
        ProjectCandidate,
        crate::capability_probe::ServerCapabilityProfile,
    )> {
        let results = self.last_by_server.lock().await;
        let result = results.get(server)?;
        let candidate = result
            .candidates
            .iter()
            .find(|candidate| candidate.path == path)?
            .clone();
        Some((candidate, result.capability.clone()?))
    }

    pub async fn finish(&self, id: &str, server: &str, state: ScanState, error: Option<String>) {
        self.active_by_server.lock().await.remove(server);
        self.cancel.lock().await.remove(id);
        if let Some(s) = self.tasks.lock().await.get_mut(id) {
            s.state = state;
            s.error = error;
            s.finished_at = Some(chrono_like_now());
        }
    }
}
pub fn chrono_like_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs() as i64
}

#[cfg(test)]
mod tests {
    use super::super::*;

    fn input(path: &str, markers: &[&str]) -> CandidateInput {
        CandidateInput {
            path: path.to_string(),
            name: path.rsplit('/').next().unwrap_or("项目").to_string(),
            server_id: "srv-1".to_string(),
            markers: markers.iter().map(|m| m.to_string()).collect(),
            source: "test".to_string(),
            runtime_links: Vec::new(),
            instances: Vec::new(),
            modules: Vec::new(),
            env_names: Vec::new(),
            ports: Vec::new(),
            review: ReviewState::Pending,
        }
    }

    /// 构造一个带服务身份的运行时关联（模拟收集器识别出的实例）。
    fn link_with_service(name: &str, service_id: Option<&str>) -> RuntimeLink {
        RuntimeLink {
            kind: RuntimeKind::Docker,
            name: name.to_string(),
            status: Some("running".into()),
            ports: Vec::new(),
            source: "deployment_instance".into(),
            runtime: InstanceRuntime::Container,
            service: service_id.map(|id| DetectedService {
                id: id.to_string(),
                label: id.to_string(),
                group: crate::service_catalog::identify_image(id)
                    .map(|identity| identity.group)
                    .unwrap_or(crate::service_catalog::ServiceGroup::Application),
            }),
        }
    }

    /// 目录名里带 node_modules / target 这类依赖目录的，永远不是项目根目录。
    #[test]
    fn dependency_directories_are_never_candidates() {
        assert!(score_candidate(
            input("/srv/app/node_modules/left-pad", &["package.json"]),
            "0"
        )
        .is_none());
        assert!(score_candidate(input("/srv/app/target/debug", &["cargo.toml"]), "0").is_none());
        // 远程 IDE 自己写的 server 目录里也有 package.json —— 那不是用户的代码。
        assert!(score_candidate(
            input(
                "/root/.vscode-server/extensions/ms-python.python",
                &["package.json"]
            ),
            "0"
        )
        .is_none());
        assert!(score_candidate(
            input("/root/.cursor-server/bin/abc", &["package.json"]),
            "0"
        )
        .is_none());
    }

    /// 一个普通的 Node 项目（package.json + src，没有 .git、没有部署配置）
    /// 必须留下来当"待确认"，不能被总分阈值直接过滤掉。
    #[test]
    fn a_plain_node_project_survives_scoring() {
        let candidate = score_candidate(input("/srv/api", &["package.json", "src"]), "0")
            .expect("普通 Node 项目不能被丢弃");
        assert_eq!(candidate.project_type, "Node.js");
        assert_eq!(candidate.confidence, ConfidenceLevel::Possible);
        assert!(candidate.score >= 20, "score = {}", candidate.score);
    }

    /// 只有一个 package.json 的目录也是项目：低置信度展示，而不是消失。
    #[test]
    fn a_lone_manifest_is_a_low_confidence_candidate() {
        let candidate =
            score_candidate(input("/srv/bare", &["package.json"]), "0").expect("单个清单也应展示");
        assert_eq!(candidate.confidence, ConfidenceLevel::Possible);
    }

    /// 标志在入口被统一转小写，规则表必须同样小写 —— 否则 "Cargo.toml" 这类
    /// 磁盘上的真实大小写永远匹配不到。
    #[test]
    fn markers_match_regardless_of_the_case_on_disk() {
        let candidate = score_candidate(
            input("/srv/rust-app", &["Cargo.toml", "Cargo.lock", "src"]),
            "0",
        )
        .expect("大小写混合的标志必须能匹配");
        assert_eq!(candidate.project_type, "Rust");
        // Cargo.lock 属于"完整性"证据，说明小写规则生效了。
        assert!(
            candidate.evidence.iter().any(|e| e.kind == "integrity"),
            "{:?}",
            candidate.evidence
        );
    }

    /// .sln / .csproj 的前缀是项目名称，只能按后缀识别。
    #[test]
    fn dotnet_projects_are_recognised_by_suffix() {
        for marker in ["MyApp.sln", "MyApp.csproj", "MyApp.fsproj"] {
            let candidate = score_candidate(input("/srv/dotnet", &[marker]), "0")
                .unwrap_or_else(|| panic!("{marker} 必须被识别"));
            assert_eq!(candidate.project_type, ".NET");
        }
    }

    /// 只有目录名而没有项目标志、也没有运行实例的，不是项目。
    #[test]
    fn a_bare_source_directory_is_not_a_project() {
        assert!(score_candidate(input("/var/tmp/src", &["src", "app"]), "0").is_none());
        assert!(score_candidate(input("/var/tmp/docs", &["readme.md"]), "0").is_none());
    }

    /// 被部署实例明确关联的目录（WorkingDirectory / 挂载）即使标志很少也不能
    /// 被过滤：正在运行的实例本身就是最强证据。
    #[test]
    fn deployment_linked_directories_are_never_filtered_out() {
        let mut linked = input("/opt/deployed", &["src"]);
        linked.runtime_links.push(RuntimeLink {
            kind: RuntimeKind::Systemd,
            name: "my-app.service".into(),
            status: Some("active".into()),
            ports: vec![8080],
            source: "deployment_instance".into(),
            runtime: InstanceRuntime::Host,
            service: None,
        });
        let candidate = score_candidate(linked, "0").expect("被实例关联的目录必须保留");
        assert_eq!(candidate.category, CandidateCategory::Deployed);
        assert!(candidate.score >= 25, "score = {}", candidate.score);
    }

    /// MySQL / Redis 这类是**依赖**，不是要部署的项目。它们必须能被区分出来，
    /// 否则"要不要部署"的清单里会混进一堆数据库和缓存。
    #[test]
    fn databases_are_classified_as_infrastructure_not_projects() {
        let mut linked = input("/opt/mysql", &["docker-compose.yml"]);
        linked
            .runtime_links
            .push(link_with_service("mysql", Some("mysql")));
        let candidate = score_candidate(linked, "0").expect("仍要保留，只是性质不同");
        assert_eq!(candidate.project_kind, ProjectKind::Infrastructure);

        let mut linked = input("/opt/redis", &["docker-compose.yml"]);
        linked
            .runtime_links
            .push(link_with_service("redis", Some("redis")));
        let candidate = score_candidate(linked, "0").expect("仍要保留");
        assert_eq!(candidate.project_kind, ProjectKind::Infrastructure);
    }

    /// 项目性质由**源码身份**决定：有 package.json 就是业务应用，不会因为
    /// 关联的实例认不出服务就降级成"未确定"。
    #[test]
    fn source_identity_decides_project_kind() {
        let mut linked = input("/opt/app", &["package.json"]);
        linked
            .runtime_links
            .push(link_with_service("order-api", None));
        let candidate = score_candidate(linked, "0").expect("业务目录必须保留");
        assert_eq!(candidate.project_kind, ProjectKind::Application);
        assert_eq!(candidate.status, DiscoveryStatus::HighConfidence);
    }

    /// 操作系统自带目录下的 package.json 不是项目。
    #[test]
    fn operating_system_directories_are_never_candidates() {
        assert!(score_candidate(
            input("/usr/local/lib/node_modules/npm", &["package.json"]),
            "0"
        )
        .is_none());
        assert!(score_candidate(input("/var/lib/docker/overlay2/abc", &["src"]), "0").is_none());
        assert!(score_candidate(input("/usr/share/some-app", &["package.json"]), "0").is_none());
    }

    /// 配置文件必须随候选一起给出 —— UI 的"查看 Docker 配置 / Nginx 配置"
    /// 就是靠它跳到目录的。
    #[test]
    fn config_files_are_carried_through_to_the_candidate() {
        let mut linked = input("/srv/app", &["package.json"]);
        linked.runtime_links.push(link_with_service("app", None));
        linked.instances.push(CandidateInstance {
            id: "docker:abc123".into(),
            kind: "docker".into(),
            name: "app".into(),
            status: "running".into(),
            runtime: InstanceRuntime::Container,
            image: Some("registry.local/team/app:1.0".into()),
            service: None,
            ports: vec![8080],
            config_files: vec!["/srv/app/docker-compose.yml".into()],
            working_directories: vec!["/srv/app".into()],
            detail: "镜像 registry.local/team/app:1.0".into(),
        });
        let candidate = score_candidate(linked, "0").expect("必须保留");
        assert_eq!(
            candidate.config_files,
            vec!["/srv/app/docker-compose.yml".to_string()]
        );
        assert!(candidate
            .deploy_instances
            .first()
            .expect("实例详情必须带上")
            .has_config());
    }
}
